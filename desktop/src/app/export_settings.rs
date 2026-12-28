//! Export settings modal. The worker computes eligibility; this module
//! requests a fresh plan whenever the selected audio policy changes.
use super::export_queue::Queue;
use eframe::egui;
use spoolcut::{
    edit::Edit,
    export::{Container, Job, Metadata, Mode, Scope, Settings, Summary},
    process::Result,
    timing::Time,
};
use std::sync::Arc;

/// User outcome; continuing requires an eligible selected container.
pub(super) enum ExportAction {
    Cancel,
    Refresh,
    Replace,
    Browse(Container),
    Check(Container),
    Start(Container, bool),
}

/// Retains the snapshot and binds preflight approval to unchanged fields.
pub(super) struct ExportSettings {
    pub mode: Mode,
    /// Video + Audio needs an explicit encoding or external track when copy is unavailable.
    choosing_audio: bool,
    pub revision: u64,
    retimed: bool,
    has_audio: bool,
    has_aac: bool,
    pub edit: Arc<Edit>,
    pub cache: spoolcut::export::InspectionCache,
    /// Background results exclude editable free text, so even invalid input
    /// can be corrected without another scan.
    prepared: Option<Vec<Job>>,
    pub deferred: Option<ExportAction>,
    options: Option<Result<Settings>>,
    selected: Option<Container>,
    pub path: String,
    path_initialized: bool,
    pub metadata: Metadata,
    pub scope: Scope,
    pub checked: Option<Result<Vec<Job>>>,
    // Appending and exporting immediately can have different space peaks.
    append_error: Option<String>,
    immediate_error: Option<String>,
    pub waiting: bool,
    /// Queue rows are fixed while the settings modal owns input.
    pub editing: Option<usize>,
    preferred: Option<Container>,
    checking: bool,
    stale: bool,
    policy_changed: bool,
    retry_at: f64,
}

impl ExportSettings {
    /// Classify only timeline sources. Even a ratio displayed as 1.00× can
    /// require retiming. The worker still checks the actual files and muxers.
    pub fn new(edit: Arc<Edit>, revision: u64) -> Self {
        let sequence = &edit.sequence;
        let mut retimed = false;
        let mut has_aac = true;
        let mut has_audio = !sequence.clips.is_empty();
        for clip in &sequence.clips {
            let Some(media) = edit
                .sources
                .get(&clip.source)
                .and_then(|s| s.cached_media().ok())
            else {
                has_audio = false;
                continue;
            };
            retimed |= sequence.speed(&edit.sources, media) != Ok(Time::ONE);
            has_audio &= media.audio.is_some();
            has_aac &= media.native_aac();
        }
        Self {
            mode: if retimed || !has_audio {
                Mode::Video
            } else if has_aac {
                Mode::PCM
            } else {
                Mode::Copy
            },
            choosing_audio: false,
            revision,
            retimed,
            has_audio,
            has_aac,
            edit,
            cache: Default::default(),
            prepared: None,
            deferred: None,
            options: None,
            selected: None,
            path: String::new(),
            path_initialized: false,
            scope: Scope::Timeline,
            metadata: Metadata::default(),
            checked: None,
            append_error: None,
            immediate_error: None,
            waiting: false,
            editing: None,
            preferred: None,
            checking: false,
            stale: false,
            policy_changed: false,
            retry_at: 0.,
        }
    }

    /// Each pending row already represents one file, including split batches.
    pub fn queued(index: usize, job: &Job) -> Self {
        let (edit, format, mode, metadata) = job.settings_snapshot();
        let mut settings = Self::new(edit, 0);
        settings.editing = Some(index);
        settings.preferred = Some(format);
        settings.mode = mode;
        settings.metadata = metadata;
        settings.path_initialized = true;
        settings.path = job.target().to_str().unwrap_or_default().into();
        settings
    }

    /// Invalidate immediately, but let a burst of edits settle before probing.
    pub fn changed(&mut self, now: f64) {
        self.checked = None;
        self.prepared = None;
        self.stale |= self.checking;
        self.retry_at = now + 0.3;
    }

    /// Only current results may grant approval or display a failure.
    pub fn checked_result(&mut self, result: Result<Vec<Job>>, queue: &Queue) {
        self.checking = false;
        if !std::mem::take(&mut self.stale) {
            match result {
                Ok(jobs) => {
                    self.prepared = Some(jobs);
                    self.retag(queue);
                }
                Err(error) => self.checked = Some(Err(error)),
            }
        }
    }

    fn retag(&mut self, queue: &Queue) {
        if let Some(batch) = &self.prepared {
            self.checked = Some(Job::retag(batch, &self.metadata).and_then(|jobs| {
                self.append_error = queue.check(&jobs, self.editing, false).err();
                self.immediate_error = if self.editing.is_none() {
                    queue.check(&jobs, None, true).err()
                } else {
                    None
                };
                if let Some(error) = &self.append_error
                    && (self.editing.is_some() || self.immediate_error.is_some())
                {
                    return Err(error.clone());
                }
                Ok(jobs)
            }));
        }
    }

    /// Predict from the captured timeline while the worker verifies the files.
    fn choices(&self) -> &'static [Container] {
        use Container::*;
        match self.mode {
            Mode::Native { only: true, .. } => &[Wav],
            Mode::Audio if self.has_aac => &[M4a, Mka],
            Mode::Audio => &[Wav, Mka],
            Mode::Copy if !self.has_aac => &[Matroska, QuickTime],
            Mode::Native { .. } | Mode::Replace(_) | Mode::Encode { .. } => &[Matroska, QuickTime],
            _ => &Container::VIDEO,
        }
    }

    /// Apply the remembered container once, before the first probe starts.
    pub fn initialize(&mut self, remembered: Option<Container>) {
        if self.selected.is_none() && (!self.has_aac || self.retimed) {
            self.preferred = self.preferred.or(remembered);
        }
        self.invalidate();
    }

    /// Preserve typed paths and compatible selections through policy changes.
    pub fn invalidate(&mut self) {
        self.policy_changed = self.checking;
        self.changed(0.);
        self.options = None;
        let previous = self.selected.or(self.preferred);
        let choices = self.choices();
        let next = previous
            .filter(|f| choices.contains(f))
            .unwrap_or(choices[0]);
        self.select(next, previous);
    }

    /// Follow a changed container only when the suffix belonged to the previous choice.
    fn update_suffix(output: &mut String, format: Container, previous: Option<Container>) {
        let path = std::path::Path::new(output);
        if previous.is_some()
            && previous != Some(format)
            && path
                .extension()
                .and_then(|e| e.to_str())
                .and_then(Container::from_extension)
                == previous
        {
            *output = path
                .with_extension(format.extension())
                .display()
                .to_string();
        }
    }

    /// Preserve edits made while a format probe was running.
    pub fn ready(&mut self, result: Result<Settings>, remembered: Option<Container>) {
        self.checking = false;
        // Path, scope and container edits affect only the later preflight.
        self.stale = false;
        if std::mem::take(&mut self.policy_changed) {
            return;
        }
        let previous = self.selected.or(self.preferred);
        if let Ok(settings) = &result {
            let preferred = previous.or(if self.has_aac && !self.retimed {
                None
            } else {
                remembered
            });
            if let Some(format) = settings.preferred_container(preferred) {
                self.select(format, previous);
            } else {
                self.selected = None;
            }
        }
        self.options = Some(result);
    }

    fn select(&mut self, format: Container, previous: Option<Container>) {
        self.selected = Some(format);
        Self::update_suffix(&mut self.path, format, previous);
        if self.path.is_empty() && !self.path_initialized {
            self.path_initialized = true;
            let dir = self
                .edit
                .sequence
                .clips
                .first()
                .and_then(|c| self.edit.sources.get(&c.source))
                .and_then(|s| s.path.parent());
            if let Some(dir) = dir {
                self.path = dir
                    .join(format!("SpoolCut-export.{}", format.extension()))
                    .to_str()
                    .unwrap_or_default()
                    .into();
            }
        }
    }

    /// Keep the selected AAC policy when switching between outputs with audio.
    /// Returning from video-only or external PCM uses the source's default.
    fn source_mode(&self, only: bool) -> Mode {
        match self.mode {
            Mode::Native { smooth, .. } => Mode::Native { only, smooth },
            Mode::Copy | Mode::Audio => {
                if only {
                    Mode::Audio
                } else {
                    Mode::Copy
                }
            }
            _ if self.has_aac => Mode::Native {
                only,
                smooth: false,
            },
            _ if only => Mode::Audio,
            _ => Mode::Copy,
        }
    }

    /// Both output types share the same source choices but require different plans.
    fn aac_choices(&mut self, ui: &mut egui::Ui) {
        let smooth = matches!(self.mode, Mode::Native { smooth: true, .. });
        let only = self.mode.audio_only();
        ui.horizontal_wrapped(|ui| {
            ui.label("Audio");
            ui.radio_value(
                &mut self.mode,
                Mode::Native { only, smooth },
                "Decode to 24-bit PCM",
            );
            ui.radio_value(
                &mut self.mode,
                if only { Mode::Audio } else { Mode::Copy },
                "Original AAC",
            );
        });
    }

    /// Store smoothing in the rendered job so copies cannot inherit it.
    fn smoothing(&mut self, ui: &mut egui::Ui) {
        let mut smooth = matches!(self.mode, Mode::Native { smooth: true, .. });
        ui.checkbox(&mut smooth, "Smooth audio cuts")
            .on_hover_text("Short 5 ms fades modify samples near cuts to reduce clicks.");
        if let Mode::Native { smooth: value, .. } = &mut self.mode {
            *value = smooth;
        }
    }

    /// Changing the policy invalidates the previous format decision.
    fn stream_choices(&mut self, ui: &mut egui::Ui) -> Option<ExportAction> {
        let previous = self.mode.clone();
        let mut replace = false;
        ui.scope(|ui| {
            let video = self.mode == Mode::Video && !self.choosing_audio;
            let only = self.mode.audio_only();
            ui.horizontal_wrapped(|ui| {
                if ui.radio(!video && !only, "Video + Audio").clicked() && (video || only) {
                    if self.retimed || !self.has_audio {
                        self.choosing_audio = true;
                    } else {
                        self.mode = self.source_mode(false);
                    }
                }
                if ui.radio(video, "Video only").clicked() {
                    self.choosing_audio = false;
                    self.mode = Mode::Video;
                }
                if ui
                    .add_enabled(
                        self.has_audio && !self.retimed,
                        egui::RadioButton::new(only, "Audio only"),
                    )
                    .clicked()
                    && !only
                {
                    self.mode = self.source_mode(true);
                }
            });
            if self.mode == Mode::Video && !self.choosing_audio {
                return;
            }
            ui.separator();
            if self.has_audio {
                if self.retimed {
                    for (preserve_pitch, label) in [
                        (false, "Encode audio · pitch follows speed"),
                        (true, "Encode audio · preserve pitch"),
                    ] {
                        ui.radio_value(&mut self.mode, Mode::Encode { preserve_pitch }, label);
                    }
                } else if self.has_aac {
                    self.aac_choices(ui);
                } else if matches!(self.mode, Mode::Replace(_)) {
                    ui.radio_value(&mut self.mode, Mode::Copy, "Copy timeline audio");
                }
            }
            if !self.mode.audio_only() {
                replace = ui
                    .button("Replace audio with external 24-bit PCM")
                    .clicked();
            }
            if self.mode.native() {
                self.smoothing(ui);
            }
            if self.has_audio && self.has_aac && !self.retimed {
                ui.label("PCM gives sample-accurate cuts and larger files. Copying complete AAC packets can leave gaps that players and editors handle differently.");
            }
        });
        if self.mode != Mode::Video {
            self.choosing_audio = false;
        }
        if replace {
            return Some(ExportAction::Replace);
        }
        if previous != self.mode {
            self.invalidate();
            self.changed(ui.input(|i| i.time));
        }
        match &self.mode {
            Mode::Replace(path) => {
                ui.label(format!("Copy audio from {}", path.display()));
            }
            Mode::Encode { .. } => {
                ui.label("PCM 24-bit · 48 kHz · source channels. Fit each clip to its sample count by trimming or padding the filter tail.");
            }
            _ => {}
        }
        None
    }

    /// Reuse the prepared batch for text edits. Other changes revoke approval.
    fn fields(&mut self, ui: &mut egui::Ui, queue: &Queue) -> Option<ExportAction> {
        let mut action = self.stream_choices(ui);
        // A pending audio choice must never submit the previous video-only plan.
        if self.choosing_audio {
            return action;
        }
        ui.separator();
        let mut changed = false;
        let settings = self.options.as_ref().and_then(|s| s.as_ref().ok());
        let choices = self.choices();
        ui.horizontal_wrapped(|ui| {
            for &format in choices {
                let reason = settings.and_then(|s| s.unavailable(format));
                if ui
                    .add_enabled(
                        reason.is_none(),
                        egui::RadioButton::new(self.selected == Some(format), format.label()),
                    )
                    .clicked()
                {
                    Self::update_suffix(&mut self.path, format, self.selected);
                    self.selected = Some(format);
                    changed = true;
                }
            }
        });
        if let Some(settings) = settings {
            for &format in choices {
                if let Some(reason) = settings.unavailable(format) {
                    ui.small(format!("{} — {reason}", format.label()));
                }
            }
            output_summary(ui, &settings.summary, &self.mode);
        } else if let Some(Err(reason)) = &self.options {
            ui.colored_label(ui.visuals().error_fg_color, reason);
        } else {
            ui.label("Checking export formats…");
        }
        ui.separator();
        let width = (ui.available_width() - 100.).max(80.);

        let mut text_changed = false;
        for (label, text) in [
            ("Title", &mut self.metadata.title),
            ("Author", &mut self.metadata.author),
            ("Description", &mut self.metadata.description),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([80., 18.], egui::Label::new(label));
                text_changed |= ui
                    .add(
                        egui::TextEdit::singleline(text)
                            .id(egui::Id::unique(("export-tag", label)))
                            .desired_width(width),
                    )
                    .changed();
            });
        }
        ui.separator();
        ui.strong("Output path");

        ui.horizontal(|ui| {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.path)
                        .id(egui::Id::unique("export-path"))
                        .desired_width((ui.available_width() - 90.).max(100.)),
                )
                .changed();
            if let Some(format) = self.selected
                && ui.button("Browse…").clicked()
            {
                action = Some(ExportAction::Browse(format));
            }
        });
        if self.editing.is_none() {
            ui.horizontal_wrapped(|ui| {
                for (scope, name) in [
                    (Scope::Timeline, "Timeline"),
                    (Scope::Clips, "Each clip"),
                    (Scope::Chapters, "Each chapter"),
                ] {
                    changed |= ui.radio_value(&mut self.scope, scope, name).changed();
                }
            });
        }
        if self.scope != Scope::Timeline {
            ui.small("Numbered files (-001, -002, …). Replacement audio requires one timeline.");
        }
        if self.scope == Scope::Chapters {
            ui.label("Starts at zero and each marker. Exact safe cuts only. No snapping.");
            for m in &self.edit.sequence.markers {
                ui.small(format!("{} s · {}", m.position, m.name));
            }
        }
        let matroska = self.selected.is_some_and(Container::is_matroska);
        if !matroska {
            self.metadata.chapters = false;
        }
        changed |= ui
            .add_enabled(
                matroska,
                egui::Checkbox::new(
                    &mut self.metadata.chapters,
                    "Embed markers as chapters (MKV or MKA)",
                ),
            )
            .changed();
        ui.separator();
        if changed {
            self.changed(ui.input(|i| i.time));
        }
        if text_changed {
            self.retag(queue);
        }
        if let Err(reason) = self.metadata.text_overhead() {
            ui.colored_label(ui.visuals().error_fg_color, reason);
        } else if self.options.is_none()
            && let Some(Err(error)) = &self.checked
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if matches!(self.options, Some(Ok(_))) && self.selected.is_some() {
            match &self.checked {
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                Some(Ok(jobs)) => {
                    if let Some(error) = &self.append_error {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("Add to queue — {error}"),
                        );
                    }
                    if let Some(error) = &self.immediate_error {
                        ui.colored_label(ui.visuals().error_fg_color, format!("Export — {error}"));
                    }
                    ui.strong("Estimated sizes per file");
                    for job in jobs {
                        let size = job.estimate();
                        ui.label(format!(
                            "{} · output {} · peak {}",
                            job.target().display(),
                            bytes(size.output),
                            bytes(size.peak())
                        ));
                    }
                }
                None => {
                    ui.small("Checking destinations, cuts and available space…");
                }
            }
        }
        action
    }

    /// Only one preflight can own the media worker at a time.
    pub fn begin_check(&mut self) {
        self.checked = None;
        self.checking = true;
        self.policy_changed = false;
    }

    /// Displays pending, failed or ready states and emits one modal outcome.
    pub fn show(&mut self, ctx: &egui::Context, queue: &Queue) -> Option<ExportAction> {
        let modal = egui::Modal::new(egui::Id::unique("export-settings")).show(ctx, |ui| {
            ui.set_width(530.0_f32.min(ctx.content_rect().width() - 48.));
            // Reserve the same viewport while a worker runs. Changing the
            // centered modal height would move controls under the pointer.
            let height = (ctx.content_rect().height() - 150.).clamp(90., 520.);
            ui.set_height(height + 68.);
            ui.heading("Export Settings");
            let mut action = egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.waiting {
                        ui.spinner();
                        ui.label("Waiting for selection…");
                        None
                    } else {
                        self.fields(ui, queue)
                    }
                })
                .inner;
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() {
                    action = Some(ExportAction::Cancel);
                }
                let ready = !self.choosing_audio
                    && !self.waiting
                    && !self.checking
                    && matches!(self.options, Some(Ok(_)))
                    && self.metadata.text_overhead().is_ok()
                    && matches!(self.checked, Some(Ok(_)));
                let buttons: &[_] = if self.editing.is_some() {
                    &[("Save changes", true)]
                } else {
                    &[("Add to queue", true), ("Export", false)]
                };
                for &(label, queue) in buttons {
                    let fits = if queue {
                        self.append_error.is_none()
                    } else {
                        self.immediate_error.is_none()
                    };
                    if ui
                        .add_enabled(ready && fits, egui::Button::new(label))
                        .clicked()
                    {
                        action = self.selected.map(|f| ExportAction::Start(f, queue));
                    }
                }
            });
            if action.is_none()
                && !self.choosing_audio
                && !self.waiting
                && !self.checking
                && self.checked.is_none()
                && !matches!(self.options, Some(Err(_)))
                && self.metadata.text_overhead().is_ok()
                && let Some(format) = self.selected
            {
                let delay = self.retry_at - ui.input(|i| i.time);
                if delay <= 0. {
                    action = Some(if self.options.is_none() {
                        ExportAction::Refresh
                    } else {
                        ExportAction::Check(format)
                    });
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay));
                }
            }
            action
        });
        if modal.should_close() {
            Some(ExportAction::Cancel)
        } else {
            modal.inner
        }
    }
}

/// Binary units keep long paths and large camera files readable together.
pub(super) fn bytes(value: u64) -> String {
    if value >= 1 << 30 {
        format!("{:.2} GiB", value as f64 / 1073741824.)
    } else if value >= 1 << 20 {
        format!("{:.2} MiB", value as f64 / 1048576.)
    } else {
        format!("{:.1} KiB", value as f64 / 1024.)
    }
}

/// Presents properties from the planned output, not adjustable encoding knobs.
fn output_summary(ui: &mut egui::Ui, summary: &Summary, mode: &Mode) {
    egui::Grid::new("export-summary").show(ui, |ui| {
        let mut row = |name, value: &str| {
            ui.label(name);
            ui.label(value);
            ui.end_row();
        };
        if !mode.audio_only() {
            row(
                "Resolution",
                &format!("{} × {}", summary.width, summary.height),
            );
            row(
                "Timeline FPS",
                &format!("{} ({})", super::fps_label(summary.rate), summary.rate),
            );
            row(
                "Video",
                &format!("{} · Lossless copy", codec(&summary.video)),
            );
        }
        let audio = summary.audio.as_deref().map_or_else(
            || "None (video only)".to_owned(),
            |audio| format!("{} · Lossless copy", codec(audio)),
        );
        row(
            "Audio",
            match mode {
                Mode::Replace(_) => "PCM 24-bit · Lossless copy",
                Mode::Encode { .. } | Mode::Native { .. } => "PCM 24-bit · encode",
                _ => &audio,
            },
        );
        row(
            "Duration",
            &spoolcut::timing::elapsed((summary.duration_us.max(0) as u64 + 5000) / 10000),
        );
    });
}

fn codec(codec: &str) -> &str {
    match codec {
        "h264" => "H.264 (AVC)",
        "hevc" => "HEVC",
        "aac" => "AAC-LC",
        "pcm_s24le" => "24-bit PCM",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput, accesskit};
    use spoolcut::{edit::Clip, edit::Source, export, timing::Time};
    use std::{path::Path, sync::atomic::AtomicBool};

    #[test]
    fn modal_gates_preflight_and_supports_cancel_and_format_selection() {
        let mut edit = Edit::default();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media/export-a.mp4");
        let media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        let source = edit.import(Source::new(path, Some(Arc::new(media)), None));
        edit.sequence.clips.push(Clip {
            id: 1,
            source,
            start: 0,
            end: 24_000,
        });
        let native = ExportSettings::new(Arc::new(edit), 0);
        assert!(!native.has_audio && !native.retimed);
        assert_eq!(native.mode, Mode::Video);
        let mut edit = Arc::into_inner(native.edit).unwrap();
        edit.sequence.manual_rate = Time::new(30_000, 1001);
        let mut modal = ExportSettings::new(Arc::new(edit), 1);
        assert_eq!(modal.mode, Mode::Video);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        frame(&ctx, &mut modal, vec![]);
        let (_, loading) = frame(&ctx, &mut modal, vec![]);
        assert!(control(&loading, "Export").1.is_disabled());
        let options = export::settings_for(&modal.edit, &modal.mode, &AtomicBool::new(false));
        modal.ready(options, Some(Container::QuickTime));
        let (action, ready) = frame(&ctx, &mut modal, vec![]);
        assert!(matches!(
            action,
            Some(ExportAction::Check(Container::QuickTime))
        ));
        assert!(
            control(&ready, "Embed markers as chapters (MKV or MKA)")
                .1
                .is_disabled()
        );
        modal.begin_check();
        for label in [
            "Export Settings",
            "Video only",
            "Video + Audio",
            "128 × 72",
            "29.97 (30000/1001)",
            "H.264 (AVC) · Lossless copy",
            "None (video only)",
            "0:00.80",
        ] {
            control(&ready, label);
        }
        assert_eq!(modal.selected, Some(Container::QuickTime));

        let (mkv, _) = control(&ready, "Matroska (.mkv)");
        let (_, matroska) = frame(&ctx, &mut modal, vec![click(mkv)]);
        let (chapters, button) = control(&matroska, "Embed markers as chapters (MKV or MKA)");
        assert!(!button.is_disabled());
        frame(&ctx, &mut modal, vec![click(chapters)]);
        assert!(modal.metadata.chapters);
        let (mp4, _) = control(&ready, "MP4 (.mp4)");
        frame(&ctx, &mut modal, vec![click(mp4)]);
        assert_eq!(modal.selected, Some(Container::Mp4));
        assert!(!modal.metadata.chapters);
        modal.checked_result(Ok(vec![]), &Queue::default());
        assert!(modal.checked.is_none());
        modal.retry_at = 0.;
        let (action, _) = frame(&ctx, &mut modal, vec![]);
        assert!(matches!(action, Some(ExportAction::Check(Container::Mp4))));

        assert!(control(&ready, "Export").1.is_disabled());
        assert!(modal.path.ends_with(".mp4"));
        let dir = tempfile::tempdir().unwrap();
        modal.path = dir.path().join("typed.mp4").display().to_string();
        modal.checked = Some(export::preflight(
            modal.edit.clone(),
            Container::Mp4,
            Path::new(&modal.path),
            &modal.mode,
            &modal.metadata,
            modal.scope,
            &AtomicBool::new(false),
        ));
        let (_, approved) = frame(&ctx, &mut modal, vec![]);
        let (export, button) = control(&approved, "Export");
        assert!(!button.is_disabled());
        let (action, _) = frame(&ctx, &mut modal, vec![click(export)]);
        assert!(matches!(
            action,
            Some(ExportAction::Start(Container::Mp4, false))
        ));
        let (clips, _) = control(&approved, "Each clip");
        frame(&ctx, &mut modal, vec![click(clips)]);
        assert!(modal.checked.is_none());
        let (cancel, _) = control(&ready, "Cancel");
        let (action, _) = frame(&ctx, &mut modal, vec![click(cancel)]);
        assert!(matches!(action, Some(ExportAction::Cancel)));
        let (action, _) = frame(
            &ctx,
            &mut modal,
            vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(matches!(action, Some(ExportAction::Cancel)));
        assert_eq!(modal.edit.sequence.clips[0].end, 24_000);
        assert!(!ready.nodes.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|s| s.starts_with("Encode audio") || s.starts_with("Replace audio"))
        }));
    }

    /// Keep video cuts identical while varying the audio codec and sample rate.
    fn audio_fixture(path: &Path, codec: &str, rate: u32) -> Edit {
        assert!(
            std::process::Command::new(spoolcut::process::tool("ffmpeg"))
                .args([
                    "-v",
                    "error",
                    "-i",
                    "../tests/media/export-a.mp4",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("anullsrc=r={rate}:cl=stereo"),
                    "-t",
                    "1",
                    "-c:v",
                    "copy",
                    "-c:a",
                    codec
                ])
                .arg(path)
                .status()
                .unwrap()
                .success()
        );
        let cancel = AtomicBool::new(false);
        let media = spoolcut::media::inspect(path, &cancel).unwrap();
        let mut edit = Edit::default();
        let source = edit.import(Source::new(path.to_owned(), Some(Arc::new(media)), None));
        edit.sequence.clips.push(Clip {
            id: 1,
            source,
            start: 0,
            end: 24_000,
        });
        edit
    }

    /// Switching output type must not silently decode an AAC copy or retain
    /// a previous container approval.
    #[test]
    fn original_aac_follows_the_output_selection() {
        let dir = tempfile::tempdir().unwrap();
        let edit = audio_fixture(&dir.path().join("audio.mp4"), "aac", 44100);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut modal = ExportSettings::new(Arc::new(edit), 1);
        for (label, expected) in [
            ("Original AAC", Mode::Copy),
            ("Audio only", Mode::Audio),
            ("Video + Audio", Mode::Copy),
            ("Video only", Mode::Video),
            ("Audio only", Mode::WAV),
            ("Original AAC", Mode::Audio),
            ("Decode to 24-bit PCM", Mode::WAV),
        ] {
            modal.ready(
                export::settings_for(&modal.edit, &modal.mode, &AtomicBool::new(false)),
                None,
            );
            frame(&ctx, &mut modal, vec![]);
            let (_, tree) = frame(&ctx, &mut modal, vec![]);
            let visible = |label| tree.nodes.iter().any(|(_, n)| n.label() == Some(label));
            assert_eq!(visible("Smooth audio cuts"), modal.mode.native());
            assert_eq!(visible("Original AAC"), modal.mode != Mode::Video);
            assert_eq!(visible("Decode to 24-bit PCM"), modal.mode != Mode::Video);
            assert_eq!(
                visible("Replace audio with external 24-bit PCM"),
                !modal.mode.audio_only() && modal.mode != Mode::Video
            );
            let (target, _) = control(&tree, label);
            let (action, _) = frame(&ctx, &mut modal, vec![click(target)]);
            assert_eq!(modal.mode, expected);
            assert!(action.is_none());
            assert!(modal.selected.is_some());
        }
    }

    /// Simulate multiple clicks before the first worker can reply. Its
    /// failure must not overwrite the current policy, filename or tags.
    #[test]
    fn rapid_policy_changes_discard_stale_errors() {
        let dir = tempfile::tempdir().unwrap();
        let edit = audio_fixture(&dir.path().join("audio.mp4"), "aac", 48000);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut modal = ExportSettings::new(Arc::new(edit), 1);
        modal.initialize(None);
        modal.begin_check();
        modal.metadata.title = "keep me".into();
        modal.path = "custom.mkv".into();
        for (label, expected, smooth) in [
            ("Original AAC", Container::Matroska, false),
            ("Audio only", Container::M4a, false),
            ("Decode to 24-bit PCM", Container::Wav, true),
        ] {
            frame(&ctx, &mut modal, vec![]);
            let (_, tree) = frame(&ctx, &mut modal, vec![]);
            let (target, button) = control(&tree, label);
            assert!(!button.is_disabled());
            let (action, tree) = frame(&ctx, &mut modal, vec![click(target)]);
            assert!(action.is_none());
            assert_eq!(modal.selected, Some(expected));
            assert_eq!(
                tree.nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some("Smooth audio cuts")),
                smooth
            );
            for label in ["Export", "Add to queue"] {
                assert!(control(&tree, label).1.is_disabled());
            }
            control(&tree, expected.label());
            control(&tree, "Title");
        }
        modal.ready(Err("obsolete".into()), None);
        assert!(modal.options.is_none());
        assert_eq!(modal.path, "custom.wav");
        assert_eq!(modal.metadata.title, "keep me");
        modal.retry_at = 0.;
        assert!(matches!(
            frame(&ctx, &mut modal, vec![]).0,
            Some(ExportAction::Refresh)
        ));
        modal.begin_check();
        modal.changed(0.);
        modal.checked_result(Err("old path".into()), &Queue::default());
        assert!(modal.checked.is_none());
    }

    #[test]
    fn wav_conversion_requires_an_explicit_choice_on_aac() {
        let dir = tempfile::tempdir().unwrap();
        let edit = audio_fixture(&dir.path().join("audio.mp4"), "aac", 44100);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cancel = AtomicBool::new(false);
        let mut modal = ExportSettings::new(Arc::new(edit), 1);
        modal.ready(export::settings(&modal.edit, &cancel), None);
        frame(&ctx, &mut modal, vec![]);
        let (_, native) = frame(&ctx, &mut modal, vec![]);
        assert_eq!(modal.mode, Mode::PCM);
        assert_eq!(modal.selected, Some(Container::Matroska));
        control(&native, "Original AAC");
        control(&native, "Smooth audio cuts");
        control(&native, "Decode to 24-bit PCM");
        control(&native, "Replace audio with external 24-bit PCM");
        let (wav, _) = control(&native, "Audio only");
        let (action, _) = frame(&ctx, &mut modal, vec![click(wav)]);
        assert!(action.is_none());
        assert_eq!(modal.mode, Mode::WAV);
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            None,
        );
        let (_, converted) = frame(&ctx, &mut modal, vec![]);
        control(&converted, "Decode to 24-bit PCM");
        control(&converted, "Original AAC");
        assert!(
            !converted
                .nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|s| s.starts_with("Replace audio")))
        );
        control(&converted, "WAV (.wav)");
        control(&converted, "PCM 24-bit · encode");
        assert!(modal.path.ends_with(".wav"));
        let (smooth, _) = control(&converted, "Smooth audio cuts");
        let (action, _) = frame(&ctx, &mut modal, vec![click(smooth)]);
        assert!(action.is_none());
        let mode = Mode::Native {
            only: true,
            smooth: true,
        };
        assert_eq!(modal.mode, mode);
        let jobs = export::preflight(
            modal.edit.clone(),
            Container::Wav,
            std::path::Path::new(&modal.path),
            &mode,
            &modal.metadata,
            Scope::Timeline,
            &cancel,
        )
        .unwrap();
        let reopened = ExportSettings::queued(0, &jobs[0]);
        assert_eq!(reopened.mode, mode);
        // Preflight resolves the existing parent. Windows may expand an
        // 8.3 temporary directory and add a verbatim prefix. The output
        // itself does not exist yet, so compare its filename separately.
        let typed = Path::new(&modal.path);
        let queued = Path::new(&reopened.path);
        assert_eq!(queued, jobs[0].target());
        assert_eq!(queued.file_name(), typed.file_name());
        assert_eq!(
            queued.parent().unwrap(),
            typed.parent().unwrap().canonicalize().unwrap()
        );
        assert!(
            jobs[0]
                .run(&cancel)
                .unwrap()
                .report
                .contains("smooth cuts true")
        );
    }

    #[test]
    fn audio_choices_follow_exact_rates_and_require_fresh_approval() {
        let dir = tempfile::tempdir().unwrap();
        let edit = audio_fixture(&dir.path().join("audio.mov"), "pcm_s24le", 48000);
        let source = edit.sequence.clips[0].source.clone();
        let cancel = AtomicBool::new(false);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut modal = ExportSettings::new(Arc::new(edit), 1);
        assert_eq!(modal.mode, Mode::Copy);
        modal.ready(export::settings(&modal.edit, &cancel), None);
        assert!(
            modal.selected.is_some(),
            "{:?}",
            modal.options.as_ref().unwrap().as_ref().err()
        );
        frame(&ctx, &mut modal, vec![]);
        let (_, native) = frame(&ctx, &mut modal, vec![]);
        control(&native, "Replace audio with external 24-bit PCM");
        assert!(
            !native
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Decode to 24-bit PCM"))
        );
        assert!(
            !native
                .nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|s| s.starts_with("Encode audio")))
        );

        let (audio, _) = control(&native, "Audio only");
        modal.path = "custom.mkv".into();
        let (action, _) = frame(&ctx, &mut modal, vec![click(audio)]);
        assert!(action.is_none());
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            None,
        );
        let (_, choices) = frame(&ctx, &mut modal, vec![]);
        control(&choices, "WAV (.wav)");
        control(&choices, "Matroska Audio (.mka)");
        assert_eq!(modal.path, "custom.wav");
        for format in Container::VIDEO.into_iter().chain([Container::M4a]) {
            assert!(
                !choices
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(format.label()))
            );
        }
        let (video, _) = control(&choices, "Video only");
        frame(&ctx, &mut modal, vec![click(video)]);
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            None,
        );
        assert_eq!(modal.path, "custom.mkv");

        let mut edit = Arc::into_inner(modal.edit).unwrap();
        edit.sequence.manual_rate = Some(Time::integer(30));
        let mut modal = ExportSettings::new(Arc::new(edit), 2);
        assert_eq!(modal.mode, Mode::Video);
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            Some(Container::Mp4),
        );
        assert_eq!(modal.selected, Some(Container::Mp4));
        frame(&ctx, &mut modal, vec![]);
        let (_, ready) = frame(&ctx, &mut modal, vec![]);
        assert!(control(&ready, "Audio only").1.is_disabled());
        let (combined, _) = control(&ready, "Video + Audio");
        modal.checked = Some(Ok(vec![]));
        let (action, ready) = frame(&ctx, &mut modal, vec![click(combined)]);
        assert!(action.is_none());
        assert!(control(&ready, "Export").1.is_disabled());
        control(&ready, "Encode audio · pitch follows speed");
        assert!(
            !ready
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Copy all timeline streams"))
        );
        let (encode, _) = control(&ready, "Encode audio · preserve pitch");
        let (action, _) = frame(&ctx, &mut modal, vec![click(encode)]);
        assert!(action.is_none());
        assert_eq!(
            modal.mode,
            Mode::Encode {
                preserve_pitch: true
            }
        );
        assert!(modal.selected.is_some());
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            Some(Container::Mp4),
        );
        assert!(matches!(
            modal.selected,
            Some(Container::Matroska | Container::QuickTime)
        ));
        modal.ready(Err("probe failed".into()), None);
        assert!(modal.selected.is_some());

        let mut edit = Arc::into_inner(modal.edit).unwrap();
        edit.sequence.manual_rate = None;
        let native = ExportSettings::new(Arc::new(edit), 3);
        assert_eq!(native.mode, Mode::Copy);
        assert!(native.selected.is_none());
        // Simulate another nominal clock for the UI only. No synthetic
        // inspection record is passed to the export planner.
        let mut edit = Arc::into_inner(native.edit).unwrap();
        let mut other = edit.sources[&source].clone();
        Arc::make_mut(other.media.as_mut().unwrap()).nominal = Time::new(24_000, 1001);
        edit.sources.insert("other".into(), other);
        edit.sequence.clips.push(Clip {
            id: 2,
            source: "other".into(),
            start: 0,
            end: 24_000,
        });
        let mixed = ExportSettings::new(Arc::new(edit), 4);
        assert!(mixed.has_audio && mixed.retimed);
        assert_eq!(mixed.mode, Mode::Video);
    }

    fn frame(
        ctx: &egui::Context,
        settings: &mut ExportSettings,
        events: Vec<Event>,
    ) -> (Option<ExportAction>, accesskit::TreeUpdate) {
        let input = RawInput {
            events,
            ..Default::default()
        };
        let mut action = None;
        let mut output = ctx.run_pass(input, |ctx| action = settings.show(ctx, &Queue::default()));
        output.textures_delta.clear();
        (action, output.platform_output.accesskit_update.unwrap())
    }

    fn control<'a>(
        tree: &'a accesskit::TreeUpdate,
        label: &str,
    ) -> (accesskit::NodeId, &'a accesskit::Node) {
        tree.nodes
            .iter()
            .find_map(|(id, node)| {
                [node.label(), node.value()]
                    .contains(&Some(label))
                    .then_some((*id, node))
            })
            .unwrap_or_else(|| panic!("Missing {label:?} in export settings"))
    }

    fn click(target: accesskit::NodeId) -> Event {
        Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: target,
            data: None,
        })
    }
}
