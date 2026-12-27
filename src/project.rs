//! Read and write the exact source cuts and timeline rate of a project.
//! JSON persistence and legacy migration preserve integer cut timestamps
//! and rational timeline rates. Opening never rewrites the file.
//!
//! Stored recovery state and prior source clocks support relinking;
//! runtime inspection data and undo history are not serialized.

use crate::{
    edit::{Clip, Edit, Source, validate_rate},
    media,
    process::Result,
    timing::Time,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Recognize desktop project arguments, including older JSON filenames.
pub fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("spoolcut") || ext.eq_ignore_ascii_case("json"))
}

/// Preserve explicit legacy filenames and dotted project titles.
pub fn save_name(mut path: PathBuf) -> PathBuf {
    if !is_project(&path) {
        path.as_mut_os_string().push(".spoolcut");
    }
    path
}

/// On-disk schema, kept separate from runtime media and undo history.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(skip_serializing_if = "Option::is_none")]
    playhead: Option<(i64, i64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline_fps: Option<FrameRate>,
    #[serde(deserialize_with = "unique_sources")]
    sources: BTreeMap<String, PathBuf>,
    /// Persist confirmed replacements by source ID, independently of the
    /// project path and the machine's file IDs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    changed_sources: BTreeMap<String, Option<SourceClock>>,
    #[serde(default, skip_serializing_if = "is_false")]
    recovering: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    markers: Vec<crate::edit::Marker>,
    clips: Vec<Entry>,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceClock {
    time_base: String,
    nominal_fps: Option<String>,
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
    // Legacy imports and their private snapshots retain per-clip speeds.
    speed_percent: Option<u16>,
}

/// Opens a project for editing, retaining unavailable sources for relinking.
///
/// # Errors
/// Returns an error for invalid project structure, failed sequence resolution
/// outside saved recovery mode, I/O errors or cancellation.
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
    decode(&path, project, cli, cancel)
}

/// Separate envelope for private snapshots. The title is display-only and
/// cannot supply a destination for Save. The digest detects accidental
/// corruption of cuts or paths even when the JSON still parses.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recovery {
    title: String,
    document: String,
    digest: Vec<u8>,
}

fn recovery(path: &Path) -> Result<(String, Document)> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let record: Recovery = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if Sha256::digest(record.document.as_bytes()).to_vec() != record.digest {
        return Err("Recovery checksum mismatch".into());
    }
    let document = serde_json::from_str(&record.document).map_err(|e| e.to_string())?;
    Ok((record.title, document))
}

/// Summarize a complete snapshot without probing its media.
pub fn recovery_description(path: &Path) -> Result<String> {
    let (title, doc) = recovery(path)?;
    Ok(format!(
        "{title} · {} clips · {} sources",
        doc.clips.len(),
        doc.sources.len()
    ))
}

/// Reuse project validation and missing-media handling after verifying integrity.
pub fn restore(path: &Path, cancel: &AtomicBool) -> Result<Edit> {
    let (_, document) = recovery(path)?;
    decode(path, document, false, cancel)
}

/// Interpret relative sources against the file that actually contained them.
fn decode(path: &Path, project: Document, cli: bool, cancel: &AtomicBool) -> Result<Edit> {
    let explicit_fps = project.timeline_fps.is_some();
    // A recovery record must refer to a declared source, never create a new
    // implicit ID that could alter the meaning of a saved cut.
    let mut edit = Edit::default();
    edit.sequence.markers = project.markers;
    edit.sequence.validate_markers()?;
    if project
        .changed_sources
        .keys()
        .any(|id| !project.sources.contains_key(id))
    {
        return Err("Unknown changed source ID".into());
    }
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
        // Missing timeline FPS identifies a legacy populated project. Defer
        // rate migration until the original media and speeds are available.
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
    let cache = (!cli).then(|| media::InspectionCache::new(cancel));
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
        let changed = project.changed_sources.get(&id);
        // GUI loading retains missing or unsupported sources as unresolved
        // records. Previously changed sources require explicit recovery;
        // the CLI leaves inspection to the planner.
        let (info, problem) = if cli || changed.is_some() {
            (None, None)
        } else {
            match cache.as_ref().unwrap().inspect(&path, cancel) {
                Ok(info) if info.preview_only.is_none() => (Some(Arc::new(info)), None),
                Ok(info) => (None, info.preview_only),
                Err(error) if !cancel.load(Ordering::Relaxed) => (None, Some(error)),
                Err(error) => return Err(error),
            }
        };
        let mut record = Source::new(path, info, problem);
        // Restore the replacement latch and original clock without inspecting
        // the potentially different file now at this path.
        if let Some(clock) = changed {
            record.mark_changed();
            if let Some(clock) = clock {
                let base = clock.time_base.parse::<Time>()?;
                let nominal = clock
                    .nominal_fps
                    .as_deref()
                    .map(str::parse::<Time>)
                    .transpose()?;
                if base <= Time::ZERO || nominal.is_some_and(|rate| rate <= Time::ZERO) {
                    return Err("Invalid changed source clock".into());
                }
                record.prior_clock = Some((base, nominal));
            }
        } else if !cli {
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
        // Resolve a clone so a failed check cannot partially migrate the
        // saved sequence. Unavailable sources retain their exact cuts;
        // saved recovery mode also permits reopening a failed resolution.
        let mut resolved = edit.sequence.clone();
        match resolved.resolve(&edit.sources) {
            Ok(()) => edit.sequence = resolved,
            Err(_) if project.recovering => edit.sequence.recovering = true,
            Err(error) => return Err(error),
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    // Reconstruct through Time::new so malformed denominators never enter
    // playback. The session clamps against validated spans after relinking.
    edit.saved_playhead = project
        .playhead
        .and_then(|(n, d)| Time::new(n, d))
        .map(|t| t.max(Time::ZERO));
    Ok(edit)
}

/// Writes a new project file without replacing an existing destination.
pub fn save(path: &Path, edit: &Edit) -> Result<()> {
    write(path, edit, false, None)
}

/// Explicitly replaces a project file after staging the complete new document.
pub fn replace(path: &Path, edit: &Edit) -> Result<()> {
    write(path, edit, true, None)
}

/// Atomically replace a private snapshot. Unresolved legacy projects retain
/// their per-clip speeds until the original media can be inspected again.
pub fn autosave(path: &Path, edit: &Edit, title: &str) -> Result<()> {
    write(path, edit, true, Some(title))
}

fn write(path: &Path, edit: &Edit, replace: bool, title: Option<&str>) -> Result<()> {
    let legacy = edit.sequence.legacy_speeds.as_ref();
    if title.is_none() && legacy.is_some() {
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
            speed_percent: legacy.and_then(|speeds| speeds.get(&clip.id).copied()),
        })
        .collect();
    let rate = edit.sequence.rate(&edit.sources);
    if legacy.is_none() && !edit.sequence.clips.is_empty() && rate.is_none() {
        return Err("Cannot save this project before resolving its timeline FPS".into());
    }
    let timeline_fps = legacy.is_none().then_some(FrameRate {
        mode: if edit.sequence.manual_rate.is_some() {
            "manual"
        } else {
            "automatic"
        }
        .into(),
        rate: rate.map(|rate| rate.to_string()),
    });
    edit.sequence.validate_markers()?;
    let document = Document {
        playhead: edit.saved_playhead.map(Time::parts),
        markers: edit.sequence.markers.clone(),
        timeline_fps,
        sources,
        changed_sources: edit
            .sources
            .iter()
            .filter_map(|(id, source)| {
                // Saving is an operation boundary as well. Keep a detected
                // replacement sticky even if it occurred since the last refresh.
                let _ = source.available();
                source.changed().then(|| {
                    let clock = source.known_clock().map(|(base, nominal)| SourceClock {
                        time_base: base.to_string(),
                        nominal_fps: nominal.map(|rate| rate.to_string()),
                    });
                    (id.clone(), clock)
                })
            })
            .collect(),
        // Preserve recovery on disk even when a new absence was detected
        // after the last sequence resolution.
        recovering: edit.sequence.recovering || edit.unavailable_timeline_source().is_some(),
        clips,
    };
    // Stage beside the destination and sync before publishing, so an error
    // during serialization does not truncate the existing project.
    let mut stage = tempfile::Builder::new()
        .prefix(".spoolcut-project-")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    if let Some(title) = title {
        let document = serde_json::to_string(&document).map_err(|e| e.to_string())?;
        let record = Recovery {
            title: title.to_owned(),
            digest: Sha256::digest(document.as_bytes()).to_vec(),
            document,
        };
        serde_json::to_writer(&mut stage, &record)
    } else {
        serde_json::to_writer_pretty(&mut stage, &document)
    }
    .map_err(|e| e.to_string())?;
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

    /// Removing the last missing clip exposes an incompatible AAC/PCM
    /// pair. That history entry must stay recoverable until either is removed.
    #[test]
    fn recovery_removal_validates_remaining_sequence_and_preserves_history() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.json");
        let recovery = dir.path().join("recovery.json");
        let cancel = AtomicBool::new(false);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let aac = dir.path().join("aac.mp4");
        let pcm = dir.path().join("pcm.mov");
        for (codec, path) in [("aac", &aac), ("pcm_s24le", &pcm)] {
            let mut ffmpeg = Command::new(process::tool("ffmpeg"));
            ffmpeg
                .args(["-v", "error", "-i"])
                .arg(&fixture)
                .args(["-f", "lavfi", "-i", "sine=duration=3:sample_rate=48000"])
                .args(["-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", codec])
                .arg(path);
            process::run(ffmpeg, &cancel, Duration::from_secs(30), 4096).unwrap();
        }
        let clips = ["aac", "pcm", "missing"]
            .map(|source| serde_json::json!({"source": source, "in_pts": 0, "out_pts": 24000}));
        let document = serde_json::json!({
            "timeline_fps": {"mode": "manual", "rate": "24/1"},
            "sources": {"aac": aac, "pcm": pcm, "missing": "missing.mp4"},
            "clips": clips
        });
        std::fs::write(&original, document.to_string()).unwrap();
        let mut edit = open(&original, &cancel).unwrap();
        let clips = edit.sequence.clips.clone();
        edit.select(Some(clips[2].id));
        edit.remove().unwrap();
        let incompatible = |edit: &Edit| {
            assert!(edit.sequence.recovering);
            assert!(edit.unavailable_timeline_source().is_none());
            let error = edit.sequence.spans(&edit.sources).unwrap_err();
            assert!(
                error.contains("AAC-LC") && error.contains("PCM 24-bit"),
                "{error}"
            );
        };
        incompatible(&edit);
        save(&recovery, &edit).unwrap();
        let reopened = open(&recovery, &cancel).unwrap();
        incompatible(&reopened);
        assert!(crate::plan::plan(&open_for_cli(&recovery, &cancel).unwrap(), &cancel).is_err());

        edit.select(Some(clips[0].id));
        edit.remove().unwrap();
        assert!(!edit.sequence.recovering);
        assert_eq!(edit.sequence.clips, clips[1..2]);
        assert_eq!(
            edit.sequence.spans(&edit.sources).unwrap()[0].end,
            Time::integer(1)
        );
        edit.undo();
        incompatible(&edit);
        edit.undo();
        assert_eq!(edit.sequence.clips, clips);
        assert!(edit.unavailable_timeline_source().is_some());
        edit.redo();
        incompatible(&edit);
        edit.redo();
        assert!(!edit.sequence.recovering);

        // The incompatible clip can also be removed before the missing one.
        let mut edit = open(&original, &cancel).unwrap();
        edit.select(Some(clips[1].id));
        edit.remove().unwrap();
        assert!(edit.unavailable_timeline_source().is_some());
        edit.select(Some(clips[2].id));
        edit.remove().unwrap();
        assert!(!edit.sequence.recovering);
        assert_eq!(edit.sequence.clips, clips[..1]);
        assert_eq!(
            edit.sequence.spans(&edit.sources).unwrap()[0].end,
            Time::integer(1)
        );
    }

    #[test]
    fn saved_replacement_survives_relocation_until_explicit_relink() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("bundle");
        std::fs::create_dir(&bundle).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let source = bundle.join("source.mp4");
        std::fs::copy(&fixture, &source).unwrap();
        let cancel = AtomicBool::new(false);
        let file = bundle.join("original.json");
        let legacy = r#"{"sources":{"a":"source.mp4"},"clips":[{"source":"a","in_pts":0,"out_pts":24000,"speed_percent":100}]}"#;
        std::fs::write(&file, legacy).unwrap();
        let edit = open(&file, &cancel).unwrap();
        let saved = bundle.join("saved.json");
        save(&saved, &edit).unwrap();
        assert!(
            !std::fs::read_to_string(&saved)
                .unwrap()
                .contains("changed_sources")
        );

        // A compatible file with matching cuts must still be rejected.
        std::fs::rename(&source, bundle.join("old.mp4")).unwrap();
        std::fs::copy(fixture.with_file_name("export-b.mp4"), &source).unwrap();
        replace(&saved, &edit).unwrap();
        assert!(edit.sources["a"].changed());
        let relocated = dir.path().join("relocated");
        std::fs::rename(&bundle, &relocated).unwrap();
        let path = relocated.join("saved.json");
        let mut reopened = open(&path, &cancel).unwrap();
        assert!(reopened.sources["a"].changed());
        let cli = open_for_cli(&path, &cancel).unwrap();
        assert!(
            crate::plan::plan(&cli, &cancel)
                .unwrap_err()
                .contains("Relink")
        );
        let replacement = relocated.join("source.mp4");
        let mut media = media::inspect(&replacement, &cancel).unwrap();
        let base = media.base;
        media.base = Time::new(1, 2).unwrap();
        let bad = Source::new(replacement.clone(), Some(Arc::new(media.clone())), None);
        assert!(reopened.relink("a", bad).unwrap_err().contains("time base"));
        assert!(reopened.sources["a"].changed());
        media.base = base;
        reopened
            .relink("a", Source::new(replacement, Some(Arc::new(media)), None))
            .unwrap();
        replace(&path, &reopened).unwrap();
        let copied = dir.path().join("copied");
        std::fs::create_dir(&copied).unwrap();
        std::fs::copy(&path, copied.join("saved.json")).unwrap();
        std::fs::copy(relocated.join("source.mp4"), copied.join("source.mp4")).unwrap();
        let loaded = open(&copied.join("saved.json"), &cancel).unwrap();
        assert!(!loaded.sources["a"].changed());
        assert_eq!(loaded.sequence.clips, edit.sequence.clips);
        assert_eq!(
            loaded.sequence.rate(&loaded.sources),
            Some(Time::integer(24))
        );
        assert!(crate::plan::plan(&open_for_cli(&path, &cancel).unwrap(), &cancel).is_ok());
    }

    /// Three closed GOPs with audio covering only the first. Inspection
    /// permits native PCM silence for the uncovered tail. Packet copy and
    /// retiming still need the original coverage checks.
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
        let full = open(&project, &cancel).unwrap();
        coverage(crate::plan::plan(&full, &cancel).unwrap_err());
        crate::export::settings(&full, &cancel).unwrap();
        // Read across the padded last AAC frame into the uncovered tail.
        // The renderer must stop at the decoded sample count and fill silence.
        let output = dir.path().join("full.wav");
        crate::export::export_selected(
            &full,
            crate::export::Container::Wav,
            &output,
            &crate::export::Mode::WAV,
            &cancel,
        )
        .unwrap();
        let mut decode = media::ffmpeg();
        decode.arg("-i").arg(output).args(["-f", "s24le", "-"]);
        let pcm = media::execute(decode, &cancel, 500_000).unwrap();
        assert_eq!(pcm.len(), 144000 * 3);
        assert!(pcm[72000 * 3..].iter().all(|&byte| byte == 0));

        write(vec![entry("short", 24000)]);
        let mut edit = open(&project, &cancel).unwrap();
        // Persist the rate and exact source cuts, never encoding consent.
        edit.set_rate(Some(Time::integer(30))).unwrap();
        let retimed = project.with_file_name("retimed.json");
        save(&retimed, &edit).unwrap();
        let restored = open(&retimed, &cancel).unwrap();
        assert_eq!(restored.sequence.manual_rate, Some(Time::integer(30)));
        assert_eq!(restored.sequence.clips, edit.sequence.clips);
        assert!(
            crate::export::settings_for(&restored, &crate::export::Mode::Copy, &cancel)
                .err()
                .unwrap()
                .contains("Stream copy")
        );
        edit.undo();
        let clips = edit.sequence.clips.clone();
        let mut invalid = clips[0].clone();
        invalid.end = 72000;
        edit.clipboard = Some(vec![invalid.clone()]);
        edit.paste(1).unwrap();
        coverage(crate::plan::plan(&edit, &cancel).unwrap_err());
        edit.undo();
        assert_eq!(edit.sequence.clips, clips);

        // Model a committed sequence from a build that checked cut
        // boundaries without checking the selected audio interval.
        edit.sequence.clips[0] = invalid;
        coverage(edit.set_rate(Some(Time::integer(30))).unwrap_err());
        assert_eq!(edit.sequence.manual_rate, None);
        assert_eq!(edit.sequence.clips[0].end, 72000);

        write(vec![entry("short", 24000), entry("missing", 72000)]);
        let mut edit = open(&project, &cancel).unwrap();
        let original = edit.sequence.clips.clone();
        let replacement = Source::new(source, Some(info), None);
        edit.relink("missing", replacement).unwrap();
        coverage(crate::plan::plan(&edit, &cancel).unwrap_err());
        assert_eq!(edit.sequence.clips, original);
        // Preserve the native selection through saving and undo.
        let copy = dir.path().join("unresolved.spoolcut.json");
        save(&copy, &edit).unwrap();
        assert_eq!(open(&copy, &cancel).unwrap().sequence.clips, original);
        edit.select(Some(original[1].id));
        edit.remove().unwrap();
        edit.undo();
        assert_eq!(edit.sequence.clips, original);
    }

    #[test]
    fn exact_marker_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chapter.json");
        let mut edit = Edit::default();
        edit.set_rate(Time::new(30000, 1001)).unwrap();
        edit.saved_playhead = Time::new(1001, 30000);
        edit.set_markers(vec![crate::edit::Marker {
            name: "Ön bölüm".into(),
            position: Time::new(1001, 30000).unwrap(),
            color: [255, 0, 7],
        }])
        .unwrap();
        save(&path, &edit).unwrap();
        let loaded = open(&path, &AtomicBool::new(false)).unwrap();
        assert_eq!(loaded.saved_playhead, edit.saved_playhead);
        assert_eq!(loaded.sequence.markers, edit.sequence.markers);
        assert_eq!(loaded.sequence.manual_rate, Time::new(30000, 1001));
        edit.set_rate(Some(Time::integer(240))).unwrap();
        let fast = dir.path().join("fast.json");
        save(&fast, &edit).unwrap();
        let mut loaded = open(&fast, &AtomicBool::new(false)).unwrap();
        assert_eq!(loaded.sequence.manual_rate, Some(Time::integer(240)));
        assert_eq!(
            loaded.sequence.markers[0].position,
            Time::new(1, 240).unwrap()
        );
        assert!(loaded.set_rate(Some(Time::integer(241))).is_err());
        assert_eq!(loaded.sequence.markers, edit.sequence.markers);
    }

    /// Missing media must not make the loader round large integer PTS or
    /// substitute a nominal rate when crossing the private snapshot format.
    #[test]
    fn recovery_preserves_exact_legacy_json_and_detects_damage() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("source.spoolcut.json");
        let snapshot = dir.path().join("snapshot.recovery");
        let native = save_name(dir.path().join("copy.v2"));
        assert!(native.ends_with("copy.v2.spoolcut"));
        assert_eq!(save_name(original.clone()), original);
        assert!(is_project(Path::new("TEST.SPOOLCUT")));
        let json = r#"{"timeline_fps":{"mode":"manual","rate":"30000/1001"},"sources":{"a":"missing.mp4"},"clips":[{"source":"a","in_pts":9007199254740993,"out_pts":9007199254740994}]}"#;
        let cancel = AtomicBool::new(false);
        std::fs::write(&original, json).unwrap();
        let edit = open(&original, &cancel).unwrap();
        autosave(&snapshot, &edit, "source").unwrap();
        let restored = restore(&snapshot, &cancel).unwrap();
        save(&native, &restored).unwrap();
        for path in [&native, &original] {
            let loaded = open_for_cli(path, &cancel).unwrap();
            assert_eq!(loaded.sequence.clips, edit.sequence.clips);
            assert_eq!(loaded.sequence.manual_rate, Time::new(30000, 1001));
        }
        let payload = std::fs::read_to_string(&snapshot).unwrap();
        std::fs::write(
            &snapshot,
            payload.replace("9007199254740993", "9007199254740992"),
        )
        .unwrap();
        assert!(restore(&snapshot, &cancel).is_err());
        assert_eq!(std::fs::read_to_string(original).unwrap(), json);
    }

    #[test]
    fn legacy_speed_survives_autosave_before_relink() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("legacy.spoolcut.json");
        let snapshot = dir.path().join("autosave");
        let cancel = AtomicBool::new(false);
        std::fs::write(&file,r#"{"sources":{"a":"missing.mp4"},"clips":[{"source":"a","in_pts":0,"out_pts":24,"speed_percent":50}]}"#).unwrap();
        let edit = open(&file, &cancel).unwrap();
        autosave(&snapshot, &edit, "legacy").unwrap();
        let copy = restore(&snapshot, &cancel).unwrap();
        assert_eq!(copy.sequence.legacy_speeds, edit.sequence.legacy_speeds);
        assert!(save(&dir.path().join("manual.spoolcut"), &copy).is_err());
    }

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

    /// A missing source has no inspection. Removing it must still release
    /// every reference and preserve IDs if imports occur before undo.
    #[test]
    fn missing_source_removal_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("missing.json");
        let cancel = AtomicBool::new(false);
        std::fs::write(&file, r#"{"timeline_fps":{"mode":"manual","rate":"24/1"},"sources":{"source-3":"missing.mp4","other":"other.mp4"},"clips":[{"source":"source-3","in_pts":0,"out_pts":24000},{"source":"source-3","in_pts":24000,"out_pts":48000}]}"#).unwrap();
        let mut edit = open(&file, &cancel).unwrap();
        let before = edit.sequence.clips.clone();
        edit.remove_source("source-3", 2).unwrap();
        let new = edit.import(Source::new(dir.path().join("new.mp4"), None, None));
        assert_ne!(new, "source-3");
        edit.undo();
        assert!(edit.sources.contains_key(&new));
        assert_eq!(edit.sequence.clips, before);
        edit.redo();
        edit.remove_source("other", 0).unwrap();
        replace(&file, &edit).unwrap();
        let reopened = open(&file, &cancel).unwrap();
        assert_eq!(reopened.sources.len(), 1);
        assert!(reopened.sources.contains_key(&new));
        assert!(reopened.sequence.clips.is_empty());
        edit.undo();
        assert!(edit.sources.contains_key("other"));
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
