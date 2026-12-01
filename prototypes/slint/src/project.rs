use crate::{
    edit::{Clip, Edit, Source, validate_cut},
    media,
    process::Result,
    timing::Time,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline_fps: Option<FrameRate>,
    #[serde(deserialize_with = "unique_sources")]
    sources: BTreeMap<String, PathBuf>,
    clips: Vec<Entry>,
}

fn unique_sources<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> std::result::Result<BTreeMap<String, PathBuf>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, PathBuf>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of unique source IDs to local paths")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut values: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut map = BTreeMap::new();
            while let Some((key, value)) = values.next_entry()? {
                if map.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("Duplicate source ID"));
                }
            }
            Ok(map)
        }
    }
    de.deserialize_map(Unique)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FrameRate {
    mode: String,
    rate: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    source: String,
    in_pts: i64,
    out_pts: i64,
}

pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Edit> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if path.metadata().map_err(|e| e.to_string())?.len() > 4_000_000 {
        return Err("Project exceeds 4 MB".into());
    }
    let data = std::fs::read(&path).map_err(|e| e.to_string())?;
    let project: Document = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    let mut edit = Edit::default();
    if let Some(fps) = project.timeline_fps {
        let rate = fps.rate.as_deref().map(str::parse).transpose()?;
        if rate.is_some_and(|rate| !(Time::ONE..=Time::integer(120)).contains(&rate)) {
            return Err("Unsupported project timeline rate".into());
        }
        match fps.mode.as_str() {
            "manual" if rate.is_some() => edit.sequence.manual_rate = rate,
            "automatic" | "auto" if rate.is_some() != project.clips.is_empty() => {
                edit.sequence.automatic_rate = rate;
            }
            _ => return Err("Unsupported project FPS mode".into()),
        }
    }
    if project
        .clips
        .iter()
        .any(|entry| entry.in_pts >= entry.out_pts || !project.sources.contains_key(&entry.source))
    {
        return Err("Project has invalid source cuts or unknown source IDs".into());
    }
    for (id, source) in project.sources {
        if cancel.load(Ordering::Relaxed) {
            return Err("Operation cancelled".into());
        }
        let path = path.parent().unwrap().join(source);
        let record = if path.is_file() {
            let media = media::inspect(&path, cancel)?;
            Source {
                path,
                media: Some(Arc::new(media)),
                problem: None,
            }
        } else {
            Source {
                path,
                media: None,
                problem: Some("Missing source. Select it in the bin and relink.".into()),
            }
        };
        edit.sources.insert(id, record);
    }
    for entry in project.clips {
        let clip = Clip {
            id: edit.id(),
            source: entry.source,
            start: entry.in_pts,
            end: entry.out_pts,
        };
        if let Some(media) = &edit.sources[&clip.source].media {
            validate_cut(&clip, media)?;
        }
        edit.sequence.clips.push(clip);
    }
    if edit.sequence.clips.is_empty() && edit.sequence.automatic_rate.is_some() {
        return Err("Empty timelines cannot store an assigned automatic FPS".into());
    }
    if edit
        .sequence
        .clips
        .iter()
        .all(|clip| edit.sources[&clip.source].media.is_some())
    {
        edit.sequence.spans(&edit.sources)?;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(edit)
}

pub fn save(path: &Path, edit: &Edit) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    let sources = edit
        .sources
        .iter()
        .map(|(id, source)| {
            let path = source.path.strip_prefix(&parent).unwrap_or(&source.path);
            (id.clone(), path.to_owned())
        })
        .collect();
    let clips = edit
        .sequence
        .clips
        .iter()
        .map(|clip| Entry {
            source: clip.source.clone(),
            in_pts: clip.start,
            out_pts: clip.end,
        })
        .collect();
    let rate = edit.sequence.rate(&edit.sources);
    let timeline_fps = if edit.sequence.manual_rate.is_some() {
        Some(FrameRate {
            mode: "manual".into(),
            rate: rate.map(|rate| rate.to_string()),
        })
    } else if rate.is_some() {
        Some(FrameRate {
            mode: "automatic".into(),
            rate: rate.map(|rate| rate.to_string()),
        })
    } else {
        None
    };
    let document = Document {
        timeline_fps,
        sources,
        clips,
    };
    let mut stage = tempfile::Builder::new()
        .prefix(".spoolcut-slint-project-")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut stage, &document).map_err(|e| e.to_string())?;
    stage
        .write_all(b"\n")
        .and_then(|_| stage.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    stage.persist_noclobber(path).map_err(|e| {
        format!(
            "Could not create new project {}: {}",
            path.display(),
            e.error
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_project_roundtrip_with_missing_source_and_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.json");
        let copy = dir.path().join("copy.json");
        let json = r#"{"timeline_fps":{"mode":"manual","rate":"30000/1001"},"sources":{"a":"missing clip.mp4"},"clips":[{"source":"a","in_pts":9007199254740993,"out_pts":9007199254740994}]}"#;
        std::fs::write(&original, json).unwrap();
        let edit = open(&original, &AtomicBool::new(false)).unwrap();
        assert_eq!(edit.sequence.clips[0].start, 9007199254740993);
        assert!(edit.sources["a"].media.is_none());
        assert!(save(&original, &edit).is_err());
        save(&copy, &edit).unwrap();
        let reloaded = open(&copy, &AtomicBool::new(false)).unwrap();
        assert_eq!(reloaded.sequence.clips, edit.sequence.clips);
        assert_eq!(reloaded.sequence.manual_rate, edit.sequence.manual_rate);
        assert!(
            std::fs::read_to_string(copy)
                .unwrap()
                .contains("\"missing clip.mp4\"")
        );
        assert_eq!(std::fs::read_to_string(original).unwrap(), json);
    }

    #[test]
    fn qt_automatic_fps_roundtrips_with_its_production_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("qt.spoolcut.json");
        let output = dir.path().join("prototype.spoolcut.json");
        let qt = r#"{"timeline_fps":{"mode":"automatic","rate":"24/1"},"sources":{"a":"moved.mp4"},"clips":[{"source":"a","in_pts":0,"out_pts":24000}]}"#;
        std::fs::write(&source, qt).unwrap();
        let project = open(&source, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            project.sequence.rate(&project.sources),
            Some(Time::integer(24))
        );
        save(&output, &project).unwrap();
        let saved = std::fs::read_to_string(&output).unwrap();
        let document: Document = serde_json::from_str(&saved).unwrap();
        assert_eq!(document.timeline_fps.unwrap().mode, "automatic");
        assert_eq!(document.clips[0].out_pts, 24000);
        assert_eq!(std::fs::read_to_string(source).unwrap(), qt);
    }

    #[test]
    fn rejects_duplicate_and_unknown_fields() {
        assert!(
            serde_json::from_str::<Document>(
                r#"{"sources":{"a":"first","a":"second"},"clips":[]}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Document>(r#"{"sources":{},"clips":[],"tracks":[]}"#).is_err()
        );
    }
}
