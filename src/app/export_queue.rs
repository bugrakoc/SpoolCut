//! Session-local queue. Keep pending snapshots on the UI thread and send
//! only the active job to the existing cancellable media worker.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Queue {
    pub open: bool,
    pending: VecDeque<Arc<export::Job>>,
    remaining: usize,
    reports: Vec<String>,
}

impl Queue {
    pub fn running(&self) -> bool {
        self.remaining > 0
    }
    /// A direct export runs only its own batch ahead of waiting jobs.
    pub fn add(&mut self, jobs: Vec<export::Job>, wait: bool) {
        if wait {
            self.pending.extend(jobs.into_iter().map(Arc::new));
        } else {
            self.remaining = jobs.len();
            for job in jobs.into_iter().rev() {
                self.pending.push_front(Arc::new(job));
            }
        }
        self.open = true;
    }

    /// Avoid accidental reuse of a waiting destination. Publication still
    /// enforces filesystem alias and race safety.
    pub fn check(&self, jobs: Vec<export::Job>) -> Result<Vec<export::Job>> {
        for job in &jobs {
            job.check_waiting(self.pending.iter().map(Arc::as_ref))?;
        }
        Ok(jobs)
    }

    /// Failures advance to the next independent job. Cancellation pauses
    /// the batch, keeping unstarted snapshots available.
    pub fn finish(&mut self, result: Result<export::Export>, cancelled: bool) -> String {
        let job = self.pending.pop_front().expect("running queue has a head");
        self.remaining = if cancelled { 0 } else { self.remaining - 1 };
        let (message, report) = match result {
            Ok(done) => (done.message, done.report),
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
        self.start_task(
            &format!("Exporting {}", job.target().display()),
            false,
            move |cancel| Ok(Response::Exported(job.run(cancel))),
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
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 190.).max(90.))
                .show(ui, |ui| {
                    let mut remove = None;
                    for (i, job) in self.queue.pending.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if running && i == 0 {
                                ui.spinner();
                            } else if !running && ui.button("Remove").clicked() {
                                remove = Some(i);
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
                    if let Some(i) = remove {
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
                        self.queue.remaining = self.queue.pending.len();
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
                    &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4"),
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
        assert!(queue.check(prepare("a.mp4")).is_err());
        queue.add(prepare("b.mp4"), true);
        queue.add(prepare("c.mp4"), true);
        queue.remaining = queue.pending.len();
        let first = dir.path().join("a.mp4");
        std::fs::write(&first, b"keep").unwrap();
        let result = queue.pending[0].run(&cancel);
        assert!(result.is_err());
        queue.finish(result, false);
        assert_eq!(std::fs::read(first).unwrap(), b"keep");
        assert_eq!(queue.remaining, 2);
        let result = queue.pending[0].run(&AtomicBool::new(true));
        assert!(result.is_err());
        queue.finish(result, true);
        assert_eq!(queue.remaining, 0);
        assert!(!dir.path().join("b.mp4").exists());
        queue.remaining = queue.pending.len();
        let result = queue.pending[0].run(&cancel);
        assert!(result.is_ok());
        queue.finish(result, false);
        assert!(dir.path().join("c.mp4").exists());
        assert!(queue.pending.is_empty());
        assert_eq!(queue.reports.len(), 3);
    }
}
