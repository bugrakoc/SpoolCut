//! Recursive import, replacement review and timeline-specific bin diagnostics.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Management {
    pub about: bool,
    icon: Option<egui::TextureHandle>,
    pub descending: bool,
    pub inspector: Option<String>,
    pub errors: Vec<String>,
    pub matches: Vec<Replacement>,
}

/// Ambiguous names never receive an implicit choice.
pub(super) struct Replacement {
    id: String,
    original: PathBuf,
    choices: Vec<PathBuf>,
    selected: Option<PathBuf>,
}

/// Traverse real directories only. Explicit files retain the normal probe
/// behavior. Within folders use the native picker's media extensions.
pub(super) fn discover(
    mut paths: Vec<PathBuf>,
    descending: bool,
    cancel: &AtomicBool,
) -> Result<(Vec<PathBuf>, Vec<String>)> {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    while let Some(path) = paths.pop() {
        cancelled(cancel)?;
        if !seen.insert(path.clone()) {
            continue;
        }
        if !path.is_dir() {
            files.push(path);
            continue;
        }
        let entries = match path.read_dir() {
            Ok(entries) => entries,
            Err(e) => {
                errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        for entry in entries {
            cancelled(cancel)?;
            match entry.and_then(|e| Ok((e.path(), e.file_type()?))) {
                Ok((p, t))
                    if t.is_dir()
                        || (t.is_file()
                            && p.extension().is_some_and(|ext| {
                                ["mp4", "mov", "mkv"]
                                    .iter()
                                    .any(|x| ext.eq_ignore_ascii_case(x))
                            })) =>
                {
                    paths.push(p)
                }
                Err(e) => errors.push(format!("{}: {e}", path.display())),
                _ => {}
            }
        }
    }
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then(a.cmp(b)));
    if descending {
        files.reverse()
    }
    Ok((files, errors))
}

pub(super) fn cancelled(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err("Operation cancelled".into())
    } else {
        Ok(())
    }
}

/// Match by basename without relying on traversal order or lossy Unicode.
fn candidates(missing: Vec<(String, PathBuf)>, files: Vec<PathBuf>) -> Vec<Replacement> {
    let mut names = HashMap::new();
    for file in files {
        if let Some(name) = file.file_name() {
            names
                .entry(name.to_owned())
                .or_insert_with(Vec::new)
                .push(file);
        }
    }
    missing
        .into_iter()
        .map(|(id, original)| {
            let choices = original
                .file_name()
                .and_then(|n| names.get(n))
                .cloned()
                .unwrap_or_default();
            let selected = (choices.len() == 1).then(|| choices[0].clone());
            Replacement {
                id,
                original,
                choices,
                selected,
            }
        })
        .collect()
}

impl Editor {
    /// Snapshot unresolved paths for an off-thread folder scan.
    pub(super) fn find_missing(&mut self, path: PathBuf) {
        let missing = self
            .session
            .edit
            .sources
            .iter()
            .filter(|(_, s)| s.cached_media().is_err())
            .map(|(id, s)| (id.clone(), s.path.clone()))
            .collect();
        self.start_task("Searching folders…", false, move |cancel| {
            let (files, errors) = discover(vec![path], false, cancel)?;
            Ok(Response::Matches(candidates(missing, files), errors))
        });
    }

    /// Use the same full-clip validator as a drag gesture. Never probe a file
    /// on the paint thread or imply that export preflight has already passed.
    pub(super) fn compatibility(&self, id: &str) -> (&'static str, String) {
        let edit = &self.session.edit;
        let media = match edit.sources[id].cached_media() {
            Ok(m) => m,
            Err(e) => return ("Unknown", e),
        };
        if let Some(reason) = &media.preview_only {
            return ("Incompatible", reason.clone());
        }
        if let Some(problem) = self.session.timeline_problem() {
            return ("Unknown", problem.to_owned());
        }
        match edit.bin_speed(id, self.session.duration()) {
            Ok(Time::ONE) => ("Compatible", "Native speed · full source".into()),
            Ok(speed) if media.audio.is_some() => (
                "Retime",
                format!(
                    "Playback ratio {speed}×. Choose video only, replacement audio or explicit audio encoding at export."
                ),
            ),
            Ok(speed) => ("Retime", format!("Supported playback ratio {speed}×")),
            Err(e) => ("Incompatible", e),
        }
    }

    /// Keep review choices separate from the project until validation succeeds.
    pub(super) fn management_windows(&mut self, ctx: &egui::Context) {
        egui::Window::new("About SpoolCut")
            .open(&mut self.management.about)
            .resizable(false)
            .show(ctx, |ui| {
                let icon = self.management.icon.get_or_insert_with(|| {
                    ctx.load_texture(
                        "SpoolCut",
                        egui::ColorImage::from(app_icon()),
                        Default::default(),
                    )
                });
                ui.horizontal(|ui| {
                    ui.image((icon.id(), egui::Vec2::splat(64.)));
                    ui.vertical(|ui| {
                        ui.heading(TITLE);
                        ui.label(concat!("Version ", env!("CARGO_PKG_VERSION")));
                        ui.hyperlink("https://github.com/bugrakoc/SpoolCut");
                    });
                });
            });
        if let Some(id) = self.management.inspector.clone() {
            let mut open = self.session.edit.sources.contains_key(&id);
            if open {
                egui::Window::new("Compatibility inspector")
                    .open(&mut open)
                    .default_width(430.)
                    .vscroll(true)
                    .show(ctx, |ui| {
                        let edit = &self.session.edit;
                        let (badge, reason) = self.compatibility(&id);
                        ui.heading(badge);
                        ui.label(reason);
                        let rate = edit
                            .sequence
                            .rate(&edit.sources)
                            .map_or("Auto".into(), |r| r.to_string());
                        ui.label(format!("Timeline FPS · {rate}"));
                        for (label, source) in [
                            ("Candidate", Some(&id)),
                            (
                                "Timeline reference",
                                edit.sequence.clips.first().map(|c| &c.source),
                            ),
                        ] {
                            if let Some(key) = source {
                                let s = &edit.sources[key];
                                ui.separator();
                                ui.strong(label);
                                ui.label(s.path.display().to_string());
                                if let Ok(m) = s.cached_media() {
                                    ui.label(m.label());
                                    ui.label(format!(
                                        "Time base {} · nominal FPS {}",
                                        m.base,
                                        m.nominal.map_or("unknown".into(), |r| r.to_string())
                                    ));
                                    ui.label(m.stream_summary());
                                }
                            }
                        }
                        ui.separator();
                        ui.label(
                            "Relink unavailable sources. Use matching streams and a common rate.",
                        );
                        ui.label(
                            "Retiming range: 0.4× to 2×. Export checks the selected cuts again.",
                        );
                    });
            }
            if !open {
                self.management.inspector = None
            }
        }
        if !self.management.errors.is_empty() {
            let mut open = true;
            egui::Window::new("Media issues")
                .open(&mut open)
                .vscroll(true)
                .show(ctx, |ui| {
                    for error in &self.management.errors {
                        ui.label(error);
                    }
                });
            if !open {
                self.management.errors.clear()
            }
        }
        if self.management.matches.is_empty() {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let busy = self.busy();
        egui::Window::new("Relink missing media")
            .open(&mut open)
            .default_width(520.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label("Review exact filenames. Choose a path or leave the source unresolved.");
                let mut used = HashSet::new();
                let mut duplicate = false;
                for item in &mut self.management.matches {
                    ui.separator();
                    ui.strong(item.original.display().to_string());
                    ui.radio_value(&mut item.selected, None, "Leave unresolved");
                    for path in &item.choices {
                        ui.radio_value(
                            &mut item.selected,
                            Some(path.clone()),
                            path.display().to_string(),
                        );
                    }
                    if let Some(path) = &item.selected {
                        duplicate |= !used.insert(path.clone());
                    }
                }
                if duplicate {
                    ui.label("Choose a different file for each source.");
                }
                apply = ui
                    .add_enabled(
                        !busy && !duplicate && !used.is_empty(),
                        egui::Button::new("Validate and relink selected"),
                    )
                    .clicked();
            });
        if apply {
            let paths: Vec<_> = self
                .management
                .matches
                .iter()
                .filter_map(|r| Some((r.id.clone(), r.original.clone(), r.selected.clone()?)))
                .collect();
            self.start_task("Checking replacements…", false, move |cancel| {
                let mut items = Vec::new();
                for (id, original, path) in paths {
                    cancelled(cancel)?;
                    let source = inspect_source(&path, cancel)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    items.push((id, original, source));
                }
                Ok(Response::Batch(items))
            });
        }
        if !open {
            self.management.matches.clear()
        }
    }
}

/// Stage all results until completion. Drops keep their all-or-nothing
/// behavior while picker requests retain per-file errors.
pub(super) fn batch(
    paths: Vec<PathBuf>,
    descending: bool,
    atomic: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Result<Source>>> {
    let (paths, errors) = discover(paths, descending, cancel)?;
    if atomic && !errors.is_empty() {
        return Err(errors.join(" · "));
    }
    let mut records: Vec<_> = errors.into_iter().map(Err).collect();
    let cache = media::InspectionCache::new(cancel);
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            return Err("Operation cancelled".into());
        }
        let record = std::path::absolute(&path)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                cache
                    .inspect(&p, cancel)
                    .map(|m| Source::new(p, Some(Arc::new(m)), None))
            })
            .map_err(|e| format!("{}: {e}", path.display()));
        records.push(if atomic { Ok(record?) } else { record });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn recursive_order_ambiguity_and_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("ü".repeat(90)).join("a".repeat(150));
        fs::create_dir_all(&deep).unwrap();
        for i in 0..1000 {
            fs::write(deep.join(format!("{i:04}.MOV")), []).unwrap();
        }
        fs::write(dir.path().join("0000.MOV"), []).unwrap();
        fs::write(dir.path().join("notes.txt"), []).unwrap();
        let cancel = AtomicBool::new(false);
        let roots = vec![dir.path().to_owned(), deep.clone()];
        let (files, errors) = discover(roots.clone(), true, &cancel).unwrap();
        assert!(errors.is_empty());
        assert_eq!(files.len(), 1001);
        assert_eq!(files[0], deep.join("0999.MOV"));
        let rows = candidates(
            vec![
                ("a".into(), "old/0000.MOV".into()),
                ("b".into(), "old/0001.MOV".into()),
                ("c".into(), "lost.mp4".into()),
            ],
            files,
        );
        assert!(rows[0].selected.is_none());
        assert_eq!(rows[0].choices.len(), 2);
        assert_eq!(rows[1].selected, Some(deep.join("0001.MOV")));
        assert!(rows[2].choices.is_empty());
        cancel.store(true, Ordering::Relaxed);
        assert!(discover(roots, false, &cancel).is_err());
    }

    /// Exercise real FFprobe paths beyond MAX_PATH and round-trip a recovered
    /// project with different in-points, including a repeated source.
    #[test]
    fn moved_tree_restores_exact_project_intervals() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let deep = root
            .join("moved")
            .join("a".repeat(130))
            .join("b".repeat(130));
        fs::create_dir_all(&deep).unwrap();
        let project_path = root.join("missing.json");
        fs::write(
            &project_path,
            r#"{
            "timeline_fps":{"mode":"automatic","rate":"24/1"},
            "sources":{"a":"old/İzmir.mp4","b":"old/b.mp4"},
            "clips":[{"source":"a","in_pts":0,"out_pts":72000},
                     {"source":"b","in_pts":24000,"out_pts":72000},
                     {"source":"a","in_pts":0,"out_pts":48000}]
        }"#,
        )
        .unwrap();
        fs::copy("../tests/media/export-a.mp4", deep.join("İzmir.mp4")).unwrap();
        fs::copy("../tests/media/export-b.mp4", root.join("moved/b.mp4")).unwrap();
        let cancel = AtomicBool::new(false);
        let mut edit = project::open(&project_path, &cancel).unwrap();
        let cuts = edit.sequence.clips.clone();
        let missing = edit
            .sources
            .iter()
            .map(|(id, s)| (id.clone(), s.path.clone()))
            .collect();
        let (files, errors) = discover(vec![root.join("moved")], false, &cancel).unwrap();
        assert!(errors.is_empty());
        let replacements = candidates(missing, files)
            .into_iter()
            .map(|r| {
                let source = inspect_source(&r.selected.unwrap(), &cancel).unwrap();
                (r.id, source)
            })
            .collect();
        edit.relink_batch(replacements).unwrap();
        let saved = root.join("saved.json");
        project::save(&saved, &edit).unwrap();
        let reopened = project::open(&saved, &cancel).unwrap();
        assert_eq!(reopened.sequence.clips, cuts);
        assert_eq!(
            reopened.sequence.rate(&reopened.sources),
            Some(Time::integer(24))
        );
        assert_eq!(reopened.sequence.spans(&reopened.sources).unwrap().len(), 3);
    }

    #[test]
    fn picker_reports_partial_failure_and_drop_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        fs::copy("../tests/media/export-a.mp4", dir.path().join("a-ü.mp4")).unwrap();
        fs::write(dir.path().join("broken.mkv"), b"bad").unwrap();
        let roots = vec![dir.path().to_owned()];
        let cancel = AtomicBool::new(false);
        let items = batch(roots.clone(), false, false, &cancel).unwrap();
        assert!(items[0].is_ok());
        assert!(items[1].as_ref().err().unwrap().contains("broken.mkv"));
        assert!(batch(roots, false, true, &cancel).is_err());
    }
}
