//! Session-local queue. Keep pending snapshots on the UI thread and send
//! only the active job to the existing cancellable media worker.
use super::*;
use std::{collections::VecDeque, sync::atomic::AtomicU8};

#[derive(Default)]
pub(super) struct Queue {
    pub open: bool,
    pending: VecDeque<Arc<export::Job>>,
    remaining: usize,
    total: usize,
    published: usize,
    processed: usize,
    active_percent: Arc<AtomicU8>,
    reports: Vec<String>,
}

impl Queue {
    pub fn count(&self) -> usize {
        self.pending.len()
    }

    /// Track processed files separately from verified publications.
    fn begin(&mut self, total: usize) {
        self.total = total;
        self.remaining = total;
        self.published = 0;
        self.processed = 0;
    }

    /// Each file has equal weight. The estimate shares no media state
    /// with the worker and never increments the processed count.
    fn progress(&self) -> f32 {
        let active = self.active_percent.load(Ordering::Relaxed);
        (self.processed as f32 + f32::from(active) / 100.) / self.total.max(1) as f32
    }

    pub fn running(&self) -> bool {
        self.remaining > 0
    }
    /// A direct export runs only its own batch ahead of waiting jobs.
    pub fn add(&mut self, jobs: Vec<export::Job>, wait: bool) {
        if wait {
            self.pending.extend(jobs.into_iter().map(Arc::new));
        } else {
            self.begin(jobs.len());
            for job in jobs.into_iter().rev() {
                self.pending.push_front(Arc::new(job));
            }
        }
        self.open = true;
    }

    /// Avoid accidental reuse of a waiting destination. Publication still
    /// enforces filesystem alias and race safety.
    pub fn check(
        &self,
        jobs: Vec<export::Job>,
        editing: Option<usize>,
    ) -> Result<Vec<export::Job>> {
        if let Some(index) = editing
            && (jobs.len() != 1 || index >= self.pending.len())
        {
            return Err("Select one pending output to edit".into());
        }
        for job in &jobs {
            job.check_waiting(
                self.pending
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| Some(*i) != editing)
                    .map(|(_, job)| job.as_ref()),
            )?;
        }
        Ok(jobs)
    }

    /// Commit one validated replacement in place, preserving queue order.
    pub fn replace(&mut self, index: usize, job: export::Job) {
        self.pending[index] = Arc::new(job);
        self.open = true;
    }

    /// Failures advance to the next independent job. Cancellation pauses
    /// the batch, keeping unstarted snapshots available.
    pub fn finish(&mut self, result: Result<export::Export>, cancelled: bool) -> String {
        let job = self.pending.pop_front().expect("running queue has a head");
        self.remaining = if cancelled { 0 } else { self.remaining - 1 };
        self.active_percent.store(0, Ordering::Relaxed);
        self.processed += 1;
        let (message, report) = match result {
            Ok(done) => {
                self.published += 1;
                (done.message, done.report)
            }
            Err(e) => {
                let message = format!("{} — {e}", job.target().display());
                (
                    message.clone(),
                    format!("No verified publication — {message}"),
                )
            }
        };
        self.reports.push(report);
        message
    }
}

impl Editor {
    /// Retain the head until completion, including worker launch failures.
    pub(super) fn advance_queue(&mut self) {
        if self.busy() || self.queue.remaining == 0 {
            return;
        }
        let job = self.queue.pending[0].clone();
        let progress = self.queue.active_percent.clone();
        self.start_task(
            &format!("Exporting {}", job.target().display()),
            false,
            move |cancel| {
                Ok(Response::Exported(job.run_with_progress(
                    cancel,
                    |percent| {
                        progress.store(percent, Ordering::Relaxed);
                    },
                )))
            },
        );
        if !self.busy() {
            self.queue.remaining = 0;
        }
    }

    /// Save the session report without replacing an existing file.
    fn save_reports(&mut self, frame: &Frame) {
        let picker = rfd::FileDialog::new()
            .set_parent(frame)
            .set_file_name("SpoolCut-report.txt");
        let report = self.queue.reports.join("\n\n");
        self.start_task("Saving report…", true, move |_| {
            use std::io::Write;
            let Some(path) = picker.save_file() else {
                return Ok(Response::Message("Report save cancelled".into()));
            };
            let mut temp =
                tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing report directory")?)
                    .map_err(|e| e.to_string())?;
            temp.write_all(report.as_bytes())
                .map_err(|e| e.to_string())?;
            temp.persist_noclobber(&path).map_err(|e| e.to_string())?;
            Ok(Response::Message(format!("Saved {}", path.display())))
        });
    }

    pub(super) fn queue_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        if !self.queue.open {
            return;
        }
        let running = self.queue.remaining > 0;
        let modal = egui::Modal::new(egui::Id::unique("export-queue")).show(ctx, |ui| {
            ui.set_width(540_f32.min(ctx.content_rect().width() - 40.));
            ui.heading("Export queue and reports");
            ui.small("This session only. Close to open another project or add jobs.");
            if running {
                let processed = self.queue.processed;
                ui.add(egui::ProgressBar::new(self.queue.progress()).text(format!(
                    "{processed} of {} processed · {} published · {} failed",
                    self.queue.total,
                    self.queue.published,
                    processed - self.queue.published
                )));
            }
            if !running && self.queue.total > 0 {
                ui.label(format!(
                    "Last run · {} of {} processed · {} published",
                    self.queue.processed, self.queue.total, self.queue.published
                ));
            }
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 190.).max(90.))
                .show(ui, |ui| {
                    let mut remove = None;
                    let mut edit = None;
                    for (i, job) in self.queue.pending.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if running && i == 0 {
                                ui.spinner();
                            } else if !running && !self.busy() {
                                if ui.button("Edit").clicked() {
                                    edit = Some(i);
                                }
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            }
                            ui.add(
                                egui::Label::new(format!(
                                    "{} · ~{}",
                                    job.target().display(),
                                    export_settings::bytes(job.estimate().output)
                                ))
                                .wrap(),
                            );
                        });
                    }
                    if let Some(i) = edit {
                        self.queue.open = false;
                        self.refresh_export(ExportSettings::queued(i, &self.queue.pending[i]));
                    } else if let Some(i) = remove {
                        self.queue.pending.remove(i);
                    }
                    for report in self.queue.reports.iter().rev() {
                        ui.separator();
                        ui.label(report);
                    }
                });
            ui.horizontal_wrapped(|ui| {
                if running {
                    if ui.button("Cancel current and pause").clicked()
                        && let Some(task) = &self.task
                    {
                        task.cancel.store(true, Ordering::Relaxed);
                    }
                } else {
                    if ui
                        .add_enabled(
                            !self.busy() && !self.queue.pending.is_empty(),
                            egui::Button::new("Run queue"),
                        )
                        .clicked()
                    {
                        self.queue.begin(self.queue.pending.len());
                        ctx.request_repaint();
                    }
                    if ui
                        .add_enabled(
                            !self.busy() && !self.queue.reports.is_empty(),
                            egui::Button::new("Save reports…"),
                        )
                        .clicked()
                    {
                        self.save_reports(frame);
                    }
                    if ui.button("Close").clicked() {
                        self.queue.open = false;
                    }
                }
            });
        });
        if modal.should_close() && self.queue.remaining == 0 {
            self.queue.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spoolcut::edit::Clip;

    /// Separate snapshots exercise cross-project ordering. A new occupant
    /// after preflight must survive, and a stopped batch retains later jobs.
    #[test]
    fn failed_job_advances_and_cancellation_pauses() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let prepare = |name: &str| {
            let mut edit = Edit::default();
            let source = edit.import(
                inspect_source(
                    &Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media/export-a.mp4"),
                    &cancel,
                )
                .unwrap(),
            );
            edit.sequence.clips.push(Clip {
                id: 1,
                source,
                start: 0,
                end: 24000,
            });
            export::preflight(
                Arc::new(edit),
                Container::Mp4,
                &dir.path().join(name),
                &export::Mode::Video,
                &export::Metadata::default(),
                export::Scope::Timeline,
                &cancel,
            )
            .unwrap()
        };
        let mut queue = Queue::default();
        queue.add(prepare("a.mp4"), true);
        assert!(queue.check(prepare("a.mp4"), None).is_err());
        queue.add(prepare("b.mp4"), true);
        queue.add(prepare("c.mp4"), true);
        // Editing may reuse its own destination, never a sibling's.
        let original = queue.pending[1].clone();
        let draft = ExportSettings::queued(1, &original);
        assert!(Arc::ptr_eq(&draft.edit, &original.settings_snapshot().0));
        assert_eq!(draft.path, original.target().to_str().unwrap());
        drop(draft);
        assert!(Arc::ptr_eq(&queue.pending[1], &original));
        assert!(queue.check(prepare("a.mp4"), Some(1)).is_err());
        let replacement = queue
            .check(prepare("b.mp4"), Some(1))
            .unwrap()
            .pop()
            .unwrap();
        queue.replace(1, replacement);
        assert_eq!(queue.count(), 3);
        queue.begin(queue.count());
        queue.active_percent.store(60, Ordering::Relaxed);
        assert!((queue.progress() - 0.2).abs() < 1e-6);
        let first = dir.path().join("a.mp4");
        std::fs::write(&first, b"keep").unwrap();
        let result = queue.pending[0].run(&cancel);
        assert!(result.is_err());
        queue.finish(result, false);
        assert_eq!(std::fs::read(first).unwrap(), b"keep");
        assert_eq!(queue.remaining, 2);
        assert_eq!(queue.progress(), 1. / 3.);
        let result = queue.pending[0].run(&AtomicBool::new(true));
        assert!(result.is_err());
        queue.finish(result, true);
        assert_eq!(queue.remaining, 0);
        assert!(!dir.path().join("b.mp4").exists());
        assert_eq!(queue.processed, 2);
        assert_eq!(queue.published, 0);
        queue.begin(queue.count());
        let mut updates = Vec::new();
        let result = queue.pending[0].run_with_progress(&cancel, |percent| updates.push(percent));
        assert!(result.is_ok());
        assert!(updates.len() > 1 && updates.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(updates[0] > 0 && *updates.last().unwrap() < 100);
        queue.finish(result, false);
        assert!(dir.path().join("c.mp4").exists());
        assert!(queue.pending.is_empty());
        assert_eq!(queue.published, 1);
        assert_eq!(queue.reports.len(), 3);
    }
}
