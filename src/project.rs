//! JSON project persistence and legacy project migration.
//!
//! Store source paths, exact integer cut timestamps and rational timeline
//! rates rather than cached media metadata. Opening never rewrites the file.
use crate::{
    edit::{Clip, Edit, Source, validate_cut, validate_rate},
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

/// On-disk schema, kept separate from runtime media and undo history.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline_fps: Option<FrameRate>,
    #[serde(deserialize_with = "unique_sources")]
    sources: BTreeMap<String, PathBuf>,
    clips: Vec<Entry>,
}

/// Reject duplicate IDs instead of silently replacing an earlier source.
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
    // Rational text preserves fractional rates without floating-point rounding.
    rate: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    source: String,
    in_pts: i64,
    out_pts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    // Read only for legacy projects; new files store a timeline rate instead.
    speed_percent: Option<u16>,
}

/// Opens a project for editing, retaining unavailable sources for relinking.
///
/// # Errors
/// Returns an error for invalid project structure, incompatible resolved cuts,
/// failed migration of resolved clips, or cancellation.
pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Edit> {
    load(path, false, cancel)
}

/// Loads referenced source paths for later inspection by the export planner.
/// Unreferenced bin entries need not be available for command-line export.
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
    // Missing timeline FPS identifies a legacy populated project. Defer rate
    // migration until the original media and per-clip speeds are available.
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
        // GUI loading retains missing or unsupported sources as unresolved
        // records; the CLI leaves inspection to the planner.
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
        let record = Source {
            path,
            media: info,
            problem,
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
        if let Some(speeds) = &mut edit.sequence.legacy_speeds {
            speeds.insert(clip.id, entry.speed_percent.unwrap_or(100));
        }
        edit.sequence.clips.push(clip);
    }
    // Do not force migration or span validation while a referenced source
    // is unresolved. Relinking can restore the missing timing information.
    if edit
        .sequence
        .clips
        .iter()
        .all(|clip| edit.sources[&clip.source].media.is_some())
    {
        edit.sequence.migrate(&edit.sources)?;
        edit.sequence.spans(&edit.sources)?;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(edit)
}

/// Writes a new project file without replacing an existing destination.
pub fn save(path: &Path, edit: &Edit) -> Result<()> {
    write(path, edit, false)
}

/// Explicitly replaces a project file after staging the complete new document.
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
            // Paths below the project directory remain portable; other paths
            // keep their original location rather than inventing relative paths.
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
    // Stage beside the destination and sync before publishing, so an error
    // during serialization does not truncate the existing project.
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

    // PTS values above the exact integer range of f64 must round-trip unchanged.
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
