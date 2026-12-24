//! Desktop project navigation and private, crash-recoverable snapshots.
//! A lock lives beside each record because atomic replacement changes the
//! record's file identity. OS locks are released on process termination.

use super::{APP_ID, Dialog, Editor, Response, SavedProject, egui};
use spoolcut::{process::Result, project};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const LIMIT: usize = 10;
const INTERVAL: Duration = Duration::from_secs(60);

/// A slot remains locked from selection through loading and subsequent
/// edits. A failed restore drops the lock without removing the record.
pub(super) struct Slot {
    lock: File,
    path: PathBuf,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // A concurrent fork can hold another descriptor until exec. Release
        // the shared file lock now so an immediate rescan can claim the slot.
        let _ = self.lock.unlock();
    }
}

impl Slot {
    fn claim(root: &Path, index: usize) -> std::io::Result<Option<Self>> {
        let dir = root.join(index.to_string());
        fs::create_dir_all(&dir)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        // Only this slot's writer could have left interrupted staging files.
        for item in fs::read_dir(&dir)?.flatten() {
            if item
                .file_name()
                .to_string_lossy()
                .starts_with(".spoolcut-project-")
            {
                let _ = fs::remove_file(item.path());
            }
        }
        Ok(Some(Self {
            lock,
            path: dir.join("snapshot.recovery"),
        }))
    }

    fn empty(root: &Path) -> Result<Self> {
        for index in 0..LIMIT {
            if let Some(slot) = Self::claim(root, index).map_err(|e| e.to_string())?
                && !slot.path.try_exists().map_err(|e| e.to_string())?
            {
                return Ok(slot);
            }
        }
        Err("All recovery slots are occupied. Review File → Recover Projects.".into())
    }

    fn remove(&self) -> std::io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

pub(super) enum Origin {
    File(PathBuf, Option<PathBuf>),
    Recovery(Slot),
}

/// Review owns the locks only while the chooser is visible, so a listed
/// record cannot change between its description and a discard click.
struct Candidate {
    slot: Slot,
    modified: SystemTime,
    description: String,
}

impl Candidate {
    fn scan(root: &Path) -> std::io::Result<Vec<Self>> {
        let mut records = Vec::new();
        for index in 0..LIMIT {
            let Some(slot) = Slot::claim(root, index)? else {
                continue;
            };
            if !slot.path.try_exists()? {
                continue;
            }
            let modified = fs::metadata(&slot.path)?.modified()?;
            // The preview is advisory. Restore always runs the full project
            // loader, including marker, cut, source and rational-rate checks.
            let description = project::recovery_description(&slot.path)
                .unwrap_or_else(|error| format!("Unreadable snapshot · {error}"));
            records.push(Self {
                slot,
                modified,
                description,
            });
        }
        records.sort_by_key(|c| std::cmp::Reverse(c.modified));
        Ok(records)
    }
}

pub(super) struct Projects {
    root: Option<PathBuf>,
    recent: Vec<PathBuf>,
    review: Vec<Candidate>,
    pending: Option<Origin>,
    active: Option<Slot>,
    writer: Option<JoinHandle<Result<SavedProject>>>,
    last: Option<SavedProject>,
    next: Instant,
    pub(super) restored: bool,
    pub(super) error: Option<String>,
}

impl Projects {
    pub(super) fn new(diagnostics: bool) -> Self {
        let mut state = Self {
            root: None,
            recent: vec![],
            review: vec![],
            pending: None,
            active: None,
            writer: None,
            last: None,
            next: Instant::now() + INTERVAL,
            restored: false,
            error: None,
        };
        if !diagnostics {
            state.root = eframe::storage_dir(APP_ID).map(|dir| dir.join("recovery"));
            state.scan();
        }
        state
    }

    fn scan(&mut self) {
        let Some(root) = &self.root else {
            self.error = Some("No application data directory. Autosave unavailable.".into());
            return;
        };
        match Candidate::scan(root) {
            Ok(records) => self.review = records,
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub(super) fn modal(&self) -> bool {
        self.pending.is_some() || !self.review.is_empty()
    }

    pub(super) fn load_recent(&mut self, storage: &dyn eframe::Storage) {
        if let Some(data) = storage.get_string("recent_projects")
            && let Ok(paths) = serde_json::from_str::<Vec<PathBuf>>(&data)
        {
            for path in paths.into_iter().take(LIMIT).rev() {
                self.remember(&path);
            }
        }
    }

    pub(super) fn save_recent(&self, storage: &mut dyn eframe::Storage) {
        if let Ok(data) = serde_json::to_string(&self.recent) {
            storage.set_string("recent_projects", data);
        }
    }

    pub(super) fn remember(&mut self, path: &Path) {
        if self.root.is_none() || path.to_str().is_none() {
            return;
        }
        self.recent.retain(|old| old != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(LIMIT);
    }

    /// Reap before releasing the slot or deleting the snapshot. Otherwise
    /// an older worker could republish discarded edits after a manual save.
    pub(super) fn finish_write(&mut self) {
        if let Some(worker) = self.writer.take() {
            match worker
                .join()
                .unwrap_or_else(|_| Err("Autosave worker failed".into()))
            {
                Ok(saved) => {
                    self.last = Some(saved);
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub(super) fn clear_snapshot(&mut self) {
        self.finish_write();
        if let Some(slot) = self.active.take()
            && let Err(e) = slot.remove()
        {
            self.error = Some(e.to_string());
        }
        self.last = None;
    }

    pub(super) fn install(&mut self, origin: Origin, path: &mut Option<PathBuf>) {
        self.clear_snapshot();
        self.restored = matches!(&origin, Origin::Recovery(_));
        *path = match origin {
            Origin::File(file, moved_from) => {
                if let Some(old) = moved_from {
                    self.recent.retain(|p| p != &old);
                }
                self.remember(&file);
                Some(file)
            }
            Origin::Recovery(slot) => {
                self.active = Some(slot);
                None
            }
        };
    }
}

impl Editor {
    pub(super) fn dirty(&self) -> bool {
        self.projects.restored || !self.saved.matches(&self.session.edit)
    }

    /// Keep the timer independent of playback and export workers. Capture
    /// only serializable edit state and skip unchanged snapshots.
    pub(super) fn autosave(&mut self, ctx: &egui::Context) {
        if self.diagnostics {
            return;
        }
        if self
            .projects
            .writer
            .as_ref()
            .is_some_and(|w| w.is_finished())
        {
            self.projects.finish_write();
        }
        let now = Instant::now();
        if now < self.projects.next {
            ctx.request_repaint_after(self.projects.next - now);
            return;
        }
        self.projects.next = now + INTERVAL;
        ctx.request_repaint_after(INTERVAL);
        if self.projects.writer.is_some() {
            return;
        }
        if !self.dirty() {
            self.projects.clear_snapshot();
            return;
        }
        if self
            .projects
            .last
            .as_ref()
            .is_some_and(|s| s.matches(&self.session.edit))
        {
            return;
        }
        let Some(root) = &self.projects.root else {
            return;
        };
        if self.projects.active.is_none() {
            match Slot::empty(root) {
                Ok(slot) => self.projects.active = Some(slot),
                Err(e) => {
                    self.projects.error = Some(e);
                    return;
                }
            }
        }
        let path = self.projects.active.as_ref().unwrap().path.clone();
        let edit = self.snapshot();
        let title = self
            .project_path
            .as_deref()
            .map(super::filename)
            .unwrap_or_else(|| "Untitled".into());
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("spoolcut-autosave".into())
            .spawn(move || {
                let result =
                    project::autosave(&path, &edit, &title).map(|()| SavedProject::capture(&edit));
                ctx.request_repaint();
                result
            }) {
            Ok(worker) => self.projects.writer = Some(worker),
            Err(e) => self.projects.error = Some(e.to_string()),
        }
    }

    pub(super) fn drop_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.len() == 1 && project::is_project(&paths[0]) {
            self.import(paths);
        } else {
            self.import_media(paths, true);
        }
    }

    pub(super) fn request_open(&mut self, origin: Origin) {
        if self.dirty() && !self.diagnostics {
            self.projects.pending = Some(origin);
        } else {
            self.load_origin(origin);
        }
    }

    /// Keep the previous project and recovery file until loading succeeds.
    fn load_origin(&mut self, origin: Origin) {
        let revision = self.session.revision;
        self.start_task("Opening project…", false, move |cancel| {
            let origin = match origin {
                Origin::File(path, old) => {
                    Origin::File(std::path::absolute(path).map_err(|e| e.to_string())?, old)
                }
                other => other,
            };
            let path = match &origin {
                Origin::File(path, _) => path,
                Origin::Recovery(slot) => &slot.path,
            };
            let edit = match &origin {
                Origin::File(..) => project::open(path, cancel),
                Origin::Recovery(_) => project::restore(path, cancel),
            }
            .map_err(|e| format!("Could not open {}: {e}", path.display()))?;
            Ok(Response::Opened(Box::new(edit), origin, revision))
        });
    }

    pub(super) fn project_dialogs(&mut self, ctx: &egui::Context) {
        if self.projects.pending.is_some() {
            let mut open = false;
            let mut cancel = false;
            let modal = egui::Modal::new(egui::Id::unique("switch-project")).show(ctx, |ui| {
                ui.heading("Discard unsaved changes and open another project?");
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    open = ui.button("Discard and open").clicked();
                });
            });
            if open {
                let origin = self.projects.pending.take().unwrap();
                self.load_origin(origin);
            } else if cancel || modal.should_close() {
                self.projects.pending = None;
            }
            return;
        }
        if self.projects.review.is_empty() {
            return;
        }
        let mut choice = None;
        let mut later = false;
        let modal = egui::Modal::new(egui::Id::unique("recover-project")).show(ctx, |ui| {
            ui.heading("Recover unsaved projects");
            ui.label("Restore opens an unsaved copy. Other snapshots stay available under File.");
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for (index, item) in self.projects.review.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button("Restore").clicked() {
                                choice = Some((index, true));
                            }
                            if ui.button("Discard").clicked() {
                                choice = Some((index, false));
                            }
                            let minutes =
                                item.modified.elapsed().unwrap_or_default().as_secs() / 60;
                            ui.add(
                                egui::Label::new(format!(
                                    "{minutes} min ago · {}",
                                    item.description
                                ))
                                .truncate(),
                            )
                            .on_hover_text(&item.description);
                        });
                    }
                });
            later = ui.button("Decide later").clicked();
        });
        if let Some((index, restore)) = choice {
            let candidate = self.projects.review.remove(index);
            if restore {
                self.projects.review.clear();
                self.project_import = None;
                self.request_open(Origin::Recovery(candidate.slot));
            } else if let Err(e) = candidate.slot.remove() {
                self.projects.error = Some(e.to_string());
            }
        } else if later || modal.should_close() {
            self.projects.review.clear();
        }
    }

    pub(super) fn project_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Recent Projects", |ui| {
            if self.projects.recent.is_empty() {
                ui.label("No recent projects");
            }
            for path in self.projects.recent.clone() {
                ui.horizontal(|ui| {
                    let exists = path.is_file();
                    let name = super::filename(&path);
                    if ui
                        .button(if exists {
                            name
                        } else {
                            format!("{name} (missing) — Locate…")
                        })
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        ui.close();
                        if exists {
                            self.open(path.clone());
                        } else {
                            self.dialog(Dialog::Locate(path.clone()));
                        }
                    }
                    if ui.small_button("Forget").clicked() {
                        self.projects.recent.retain(|p| p != &path);
                    }
                });
            }
        });
        if ui
            .add_enabled(!self.busy(), egui::Button::new("Recover Projects…"))
            .clicked()
        {
            ui.close();
            self.projects.scan();
            if self.projects.review.is_empty() {
                self.session.status = "No other recovery snapshots available".into();
            }
        }
    }

    pub(super) fn history_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Undo History", |ui| {
            let (cursor, labels) = self.session.edit.history();
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for (index, label) in labels.iter().enumerate().rev() {
                        if ui
                            .selectable_label(cursor == index, format!("{index}  {label}"))
                            .clicked()
                        {
                            ui.close();
                            if cursor != index {
                                self.session.edit.go_to_history(index);
                                self.edit_result(Ok(()));
                            }
                        }
                    }
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spoolcut::edit::Edit;
    use std::sync::atomic::AtomicBool;

    /// Dropping the lock without cleanup mimics abrupt process termination.
    /// The last published record must survive a partial subsequent write.
    #[test]
    fn interrupted_snapshot_and_recovery_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let slot = Slot::empty(root).unwrap();
        project::autosave(&slot.path, &Edit::default(), "Unsaved").unwrap();
        let partial = slot.path.with_file_name(".spoolcut-project-partial");
        fs::write(&partial, b"{").unwrap();
        assert!(Candidate::scan(root).unwrap().is_empty());
        drop(slot);
        let mut records = Candidate::scan(root).unwrap();
        assert_eq!(records.len(), 1);
        assert!(!partial.exists());
        let record = records.pop().unwrap();
        assert!(record.description.contains("Unsaved"));
        project::restore(&record.slot.path, &AtomicBool::new(false)).unwrap();
        let mut projects = Projects::new(true);
        let mut manual = Some(root.join("original.spoolcut"));
        projects.install(Origin::Recovery(record.slot), &mut manual);
        assert!(manual.is_none() && projects.restored);
        projects.clear_snapshot();
        assert!(Candidate::scan(root).unwrap().is_empty());
    }

    /// A duplicate models the brief inherited descriptor lifetime between
    /// fork and exec of a media tool on Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn released_slot_is_visible_while_a_duplicate_handle_lives() {
        let dir = tempfile::tempdir().unwrap();
        let slot = Slot::claim(dir.path(), 0).unwrap().unwrap();
        let duplicate = slot.lock.try_clone().unwrap();
        assert!(Slot::claim(dir.path(), 0).unwrap().is_none());
        drop(slot);
        assert!(Slot::claim(dir.path(), 0).unwrap().is_some());
        drop(duplicate);
    }

    /// Exhaustion must never evict another editor or an unreviewed crash.
    #[test]
    fn bounded_slots_and_corrupt_discard() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for _ in 0..LIMIT {
            let slot = Slot::empty(root).unwrap();
            fs::write(&slot.path, b"{").unwrap();
        }
        assert!(Slot::empty(root).is_err());
        let mut records = Candidate::scan(root).unwrap();
        assert_eq!(records.len(), LIMIT);
        let bad = records.pop().unwrap();
        assert!(project::restore(&bad.slot.path, &AtomicBool::new(false)).is_err());
        bad.slot.remove().unwrap();
        drop(bad);
        assert!(Slot::empty(root).is_ok());
    }

    #[test]
    fn recent_paths_are_unique_bounded_and_relocated_on_success() {
        let mut projects = Projects::new(true);
        projects.root = Some("private".into());
        for index in 0..=LIMIT {
            projects.remember(Path::new(&format!("{index}.spoolcut")));
        }
        let old = PathBuf::from("2.spoolcut");
        projects.remember(&old);
        assert_eq!(projects.recent.len(), LIMIT);
        assert_eq!(projects.recent[0], old);
        let new = PathBuf::from("moved.spoolcut");
        let mut current = None;
        projects.install(Origin::File(new.clone(), Some(old.clone())), &mut current);
        assert_eq!(current.as_ref(), Some(&new));
        assert!(!projects.recent.contains(&old));
        assert_eq!(projects.recent[0], new);
    }
}
