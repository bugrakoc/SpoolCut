//! Read and write the exact source cuts and timeline rate of a project.

use crate::{
    edit::{Clip, Edit, Source, validate_rate},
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
    #[serde(skip_serializing_if = "Option::is_none")]
    rate: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    source: String,
    in_pts: i64,
    out_pts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    speed_percent: Option<u16>,
}

pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Edit> {
    load(path, false, cancel)
}

pub fn open_for_cli(path: &Path, cancel: &AtomicBool) -> Result<Edit> {
    load(path, true, cancel)
}

fn load(path: &Path, cli: bool, cancel: &AtomicBool) -> Result<Edit> {
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    let data = std::fs::read(&path).map_err(|error| error.to_string())?;
    let project: Document = serde_json::from_slice(&data).map_err(|error| error.to_string())?;
    let explicit_fps = project.timeline_fps.is_some();
    let mut edit = Edit::default();
    if let Some(fps) = project.timeline_fps {
        let rate = fps
            .rate
            .as_deref()
            .map(|text| {
                if !text.contains('/') {
                    return Err("Expected project FPS numerator/denominator".into());
                }
                let rate = text.parse::<Time>()?;
                validate_rate(rate)?;
                Ok::<_, String>(rate)
            })
            .transpose()?;
        match fps.mode.as_str() {
            "manual" if rate.is_some() => edit.sequence.manual_rate = rate,
            "automatic" | "auto" if rate.is_some() != project.clips.is_empty() => {
                edit.sequence.automatic_rate = rate;
            }
            _ => return Err("Unsupported project FPS mode or assignment".into()),
        }
    } else if !project.clips.is_empty() {
        edit.sequence.legacy_speeds = Some(BTreeMap::new());
    }
    for entry in &project.clips {
        if entry.in_pts >= entry.out_pts {
            return Err("in_pts must be less than out_pts".into());
        }
        if !project.sources.contains_key(&entry.source) {
            return Err(format!("unknown source {}", entry.source));
        }
        if entry
            .speed_percent
            .is_some_and(|speed| !matches!(speed, 50 | 100 | 200))
        {
            return Err("speed_percent must be 50, 100 or 200".into());
        }
        if explicit_fps && entry.speed_percent.is_some() {
            return Err("timeline FPS projects cannot contain per-clip speed settings".into());
        }
    }
    let referenced: std::collections::HashSet<_> = project
        .clips
        .iter()
        .map(|entry| entry.source.as_str())
        .collect();
    for (id, source) in project.sources {
        if cancel.load(Ordering::Relaxed) {
            return Err("Operation cancelled".into());
        }
        if cli && !referenced.contains(id.as_str()) {
            continue;
        }
        let path = path
            .parent()
            .ok_or("Missing project directory")?
            .join(source);
        let (info, problem) = if cli {
            (None, None)
        } else {
            match media::inspect(&path, cancel) {
                Ok(info) if info.preview_only.is_none() => (Some(Arc::new(info)), None),
                Ok(info) => (None, info.preview_only),
                Err(error) if !cancel.load(Ordering::Relaxed) => (None, Some(error)),
                Err(error) => return Err(error),
            }
        };
        let mut record = Source::new(path, info, problem);
        if !cli {
            record.refresh();
        }
        edit.sources.insert(id, record);
    }
    for entry in project.clips {
        let clip = Clip {
            id: edit.id(),
            source: entry.source,
            start: entry.in_pts,
            end: entry.out_pts,
        };
        if let Some(speeds) = &mut edit.sequence.legacy_speeds {
            speeds.insert(clip.id, entry.speed_percent.unwrap_or(100));
        }
        edit.sequence.clips.push(clip);
    }
    if !cli {
        edit.sequence.resolve(&edit.sources)?;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(edit)
}

pub fn save(path: &Path, edit: &Edit) -> Result<()> {
    write(path, edit, false)
}

pub fn replace(path: &Path, edit: &Edit) -> Result<()> {
    write(path, edit, true)
}

fn write(path: &Path, edit: &Edit, replace: bool) -> Result<()> {
    if edit.sequence.legacy_speeds.is_some() {
        return Err(
            "Relink the original sources to resolve legacy timeline rates before saving".into(),
        );
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = std::path::absolute(parent).map_err(|error| error.to_string())?;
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
            speed_percent: None,
        })
        .collect();
    let rate = edit.sequence.rate(&edit.sources);
    if !edit.sequence.clips.is_empty() && rate.is_none() {
        return Err("Cannot save this project before resolving its timeline FPS".into());
    }
    let timeline_fps = Some(FrameRate {
        mode: if edit.sequence.manual_rate.is_some() {
            "manual"
        } else {
            "automatic"
        }
        .into(),
        rate: rate.map(|rate| rate.to_string()),
    });
    let document = Document {
        timeline_fps,
        sources,
        clips,
    };
    let mut stage = tempfile::Builder::new()
        .prefix(".spoolcut-project-")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut stage, &document).map_err(|e| e.to_string())?;
    stage
        .write_all(b"\n")
        .and_then(|_| stage.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if replace {
        stage.persist(path)
    } else {
        stage.persist_noclobber(path)
    }
    .map_err(|error| format!("Could not save project {}: {}", path.display(), error.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process;
    use std::{process::Command, time::Duration};

    /// Three closed GOPs with audio covering only the first. Inspection
    /// recovers safe video cuts, while selected-interval checks reject the
    /// full clip because retaining it would leave an audio coverage gap.
    #[test]
    fn checks_selected_audio_on_open_paste_rate_change_and_relink() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("test.spoolcut.json");
        let source = dir.path().join("short-audio.mp4");
        let missing = dir.path().join("moved.mp4");
        let cancel = AtomicBool::new(false);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let mut ffmpeg = Command::new(process::tool("ffmpeg"));
        ffmpeg
            .args(["-v", "error", "-i"])
            .arg(fixture)
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=duration=1.5:sample_rate=48000",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
            ])
            .arg(&source);
        process::run(ffmpeg, &cancel, Duration::from_secs(30), 4096).unwrap();
        let info = Arc::new(media::inspect(&source, &cancel).unwrap());
        assert!(info.preview_only.is_none());
        assert_eq!(info.boundaries, [0, 24000, 48000, 72000]);
        let entry = |id, end| serde_json::json!({"source": id, "in_pts": 0, "out_pts": end});
        let write = |clips: Vec<serde_json::Value>| {
            let value = serde_json::json!({
                "timeline_fps": {"mode": "automatic", "rate": "24/1"},
                "sources": {"short": &source, "missing": &missing},
                "clips": clips,
            });
            std::fs::write(&project, value.to_string()).unwrap();
        };
        let coverage =
            |error: String| assert!(error.contains("Selected audio does not cover"), "{error}");
        write(vec![entry("short", 72000)]);
        coverage(open(&project, &cancel).err().unwrap());

        write(vec![entry("short", 24000)]);
        let mut edit = open(&project, &cancel).unwrap();
        let clips = edit.sequence.clips.clone();
        let mut invalid = clips[0].clone();
        invalid.end = 72000;
        edit.clipboard = Some(invalid.clone());
        coverage(edit.paste(1).unwrap_err());
        edit.undo();
        assert_eq!(edit.sequence.clips, clips);

        // Model a committed sequence from a build that checked cut
        // boundaries without checking the selected audio interval.
        edit.sequence.clips[0] = invalid;
        coverage(edit.set_rate(Some(Time::integer(24))).unwrap_err());
        assert_eq!(edit.sequence.manual_rate, None);
        assert_eq!(edit.sequence.clips[0].end, 72000);

        write(vec![entry("short", 24000), entry("missing", 72000)]);
        let mut edit = open(&project, &cancel).unwrap();
        let original = edit.sequence.clips.clone();
        let replacement = Source::new(source, Some(info), None);
        coverage(edit.relink("missing", replacement.clone()).unwrap_err());
        assert_eq!(edit.sources["missing"].path, missing);
        assert_eq!(edit.sequence.clips, original);
        // Failed relinking leaves the unresolved project available for
        // saving or for removing the offending instance with one undo.
        let copy = dir.path().join("unresolved.spoolcut.json");
        save(&copy, &edit).unwrap();
        assert_eq!(open(&copy, &cancel).unwrap().sequence.clips, original);
        edit.select(Some(original[1].id));
        edit.remove().unwrap();
        coverage(edit.relink("missing", replacement).unwrap_err()); // historical interval
        edit.undo();
        assert_eq!(edit.sequence.clips, original);
    }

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
