//! Export settings modal. The worker computes eligibility; this module
//! requests a fresh plan whenever the selected audio policy changes.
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
    pub revision: u64,
    retimed: bool,
    has_audio: bool,
    has_aac: bool,
    pub edit: Arc<Edit>,
    options: Option<Result<Settings>>,
    selected: Option<Container>,
    pub path: String,
    pub metadata: Metadata,
    pub scope: Scope,
    pub checked: Option<Result<Vec<Job>>>,
    pub waiting: bool,
    /// Queue rows are fixed while the settings modal owns input.
    pub editing: Option<usize>,
    preferred: Option<Container>,
    checking: bool,
    stale: bool,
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
            revision,
            retimed,
            has_audio,
            has_aac,
            edit,
            options: None,
            selected: None,
            path: String::new(),
            scope: Scope::Timeline,
            metadata: Metadata::default(),
            checked: None,
            waiting: false,
            editing: None,
            preferred: None,
            checking: false,
            stale: false,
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
        settings.path = job.target().to_str().unwrap_or_default().into();
        settings
    }

    /// Invalidate immediately, but let a burst of edits settle before probing.
    fn changed(&mut self, now: f64) {
        self.checked = None;
        self.stale = self.checking;
        self.retry_at = now + 0.3;
    }

    /// Edits during a probe require a new check even if the old one passed.
    pub fn checked_result(&mut self, result: Result<Vec<Job>>) {
        self.checking = false;
        if !self.stale {
            self.checked = Some(result);
        }
        self.stale = false;
    }

    /// Never carry a container approval across a policy change or file picker.
    pub fn invalidate(&mut self) {
        self.checked = None;
        self.options = None;
        self.preferred = self.selected.take().or(self.preferred);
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

    /// Installs the probe result and chooses an eligible remembered/default format.
    pub fn ready(&mut self, result: Result<Settings>, remembered: Option<Container>) {
        let previous = self.selected.or(self.preferred);
        self.selected = result.as_ref().ok().and_then(|settings| {
            settings.preferred_container(self.preferred.or(if self.has_aac && !self.retimed {
                None
            } else {
                remembered
            }))
        });
        if let Some(format) = self.selected {
            Self::update_suffix(&mut self.path, format, previous);
        }
        if self.path.is_empty()
            && let Some(format) = self.selected
        {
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
        self.options = Some(result);
    }

    /// Store smoothing in the rendered job itself so copies can never
    /// inherit it from a previously selected mode.
    fn aac_choices(&mut self, ui: &mut egui::Ui) {
        let mut smooth = matches!(self.mode, Mode::Native { smooth: true, .. });
        ui.radio_value(
            &mut self.mode,
            Mode::Native {
                only: false,
                smooth,
            },
            "24-bit PCM (Recommended)",
        );
        ui.radio_value(&mut self.mode, Mode::Copy, "Original AAC (Lossless copy)");
        ui.radio_value(
            &mut self.mode,
            Mode::Native { only: true, smooth },
            "Audio only · 24-bit PCM WAV",
        );
        ui.radio_value(
            &mut self.mode,
            Mode::Audio,
            "Audio only · Original AAC (Lossless copy)",
        );
        ui.add_enabled(
            self.mode.native(),
            egui::Checkbox::new(&mut smooth, "Smooth audio cuts"),
        )
        .on_hover_text("Short 5 ms fades modify samples near cuts to reduce clicks.");
        if let Mode::Native { smooth: value, .. } = &mut self.mode {
            *value = smooth;
        }
        ui.label("PCM gives sample-accurate cuts and larger files. Copying complete AAC packets can leave gaps that players and editors handle differently.");
    }

    /// Changing the policy invalidates the previous format decision.
    fn stream_choices(&mut self, ui: &mut egui::Ui) -> Option<ExportAction> {
        let previous = self.mode.clone();
        let mut replace = false;
        ui.add_enabled_ui(self.options.is_some() && !self.checking, |ui| {
            if self.has_audio && !self.retimed {
                if self.has_aac {
                    self.aac_choices(ui);
                } else {
                    ui.radio_value(&mut self.mode, Mode::Copy, "Copy all timeline streams");
                }
            }
            ui.radio_value(&mut self.mode, Mode::Video, "Video only · Lossless copy");
            if self.has_audio {
                if self.retimed {
                    ui.radio_value(
                        &mut self.mode,
                        Mode::Encode {
                            preserve_pitch: false,
                        },
                        "Encode audio · pitch follows speed",
                    );
                    ui.radio_value(
                        &mut self.mode,
                        Mode::Encode {
                            preserve_pitch: true,
                        },
                        "Encode audio · preserve pitch",
                    );
                } else if !self.has_aac {
                    ui.radio_value(&mut self.mode, Mode::Audio, "Audio only · Lossless copy");
                }
            }
            replace = ui.button("Replace audio with 24-bit PCM…").clicked();
        });
        if replace {
            return Some(ExportAction::Replace);
        }
        if previous != self.mode {
            self.invalidate();
            return Some(ExportAction::Refresh);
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

    /// Invalidate the entire prepared batch on any change to an output field.
    fn fields(&mut self, ui: &mut egui::Ui) -> Option<ExportAction> {
        let mut action = self.stream_choices(ui);
        ui.separator();
        match &self.options {
            None => {
                ui.spinner();
                ui.label("Checking export formats…");
            }
            Some(Err(reason)) => {
                ui.strong("The timeline cannot be exported");
                ui.label(reason);
            }
            Some(Ok(settings)) => {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    for format in settings.containers() {
                        let reason = settings.unavailable(format);
                        if ui
                            .add_enabled(
                                reason.is_none(),
                                egui::RadioButton::new(
                                    self.selected == Some(format),
                                    format.label(),
                                ),
                            )
                            .clicked()
                        {
                            Self::update_suffix(&mut self.path, format, self.selected);
                            self.selected = Some(format);
                            changed = true;
                        }
                    }
                });
                for format in settings.containers() {
                    if let Some(reason) = settings.unavailable(format) {
                        ui.small(format!("{} — {reason}", format.label()));
                    }
                }
                output_summary(ui, &settings.summary, &self.mode);
                ui.separator();
                let width = (ui.available_width() - 100.).max(80.);

                for (label, text) in [
                    ("Title", &mut self.metadata.title),
                    ("Author", &mut self.metadata.author),
                    ("Description", &mut self.metadata.description),
                ] {
                    ui.horizontal(|ui| {
                        ui.add_sized([80., 18.], egui::Label::new(label));
                        changed |= ui
                            .add(egui::TextEdit::singleline(text).desired_width(width))
                            .changed();
                    });
                }
                ui.separator();
                ui.strong("Output path");

                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.path)
                                .desired_width((ui.available_width() - 90.).max(100.)),
                        )
                        .changed();
                    if let Some(format) = self.selected
                        && ui
                            .add_enabled(!self.checking, egui::Button::new("Browse…"))
                            .clicked()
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
                    ui.small(
                        "Numbered files (-001, -002, …). Replacement audio requires one timeline.",
                    );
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
                match &self.checked {
                    Some(Err(e)) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    Some(Ok(jobs)) => {
                        ui.strong("Preflight passed · estimated sizes");
                        for job in jobs {
                            let size = job.estimate();
                            ui.label(format!(
                                "{} · output {} + temporary {}",
                                job.target().display(),
                                bytes(size.output),
                                bytes(size.temporary)
                            ));
                        }
                    }
                    None => {
                        ui.small("Checking destinations, cuts and available space…");
                    }
                }
            }
        }
        action
    }

    /// Only one preflight can own the media worker at a time.
    pub fn begin_check(&mut self) {
        self.checked = None;
        self.checking = true;
    }

    /// Displays pending, failed or ready states and emits one modal outcome.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<ExportAction> {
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
                        self.fields(ui)
                    }
                })
                .inner;
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() {
                    action = Some(ExportAction::Cancel);
                }
                let ready = !self.waiting && matches!(self.checked, Some(Ok(_)));
                let buttons: &[_] = if self.editing.is_some() {
                    &[("Save changes", true)]
                } else {
                    &[("Add to queue", true), ("Export", false)]
                };
                for &(label, queue) in buttons {
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        action = self.selected.map(|f| ExportAction::Start(f, queue));
                    }
                }
            });
            if action.is_none()
                && !self.waiting
                && !self.checking
                && self.checked.is_none()
                && let Some(format) = self.selected
            {
                let delay = self.retry_at - ui.input(|i| i.time);
                if delay <= 0. {
                    action = Some(ExportAction::Check(format));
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
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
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
            "Video only · Lossless copy",
            "Replace audio with 24-bit PCM…",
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
        modal.checked_result(Ok(vec![]));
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
                .is_some_and(|s| s.starts_with("Encode audio") || s.starts_with("Audio only"))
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
                    "tests/media/export-a.mp4",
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
        control(&native, "Original AAC (Lossless copy)");
        control(&native, "Smooth audio cuts");
        let (wav, _) = control(&native, "Audio only · 24-bit PCM WAV");
        let (action, _) = frame(&ctx, &mut modal, vec![click(wav)]);
        assert!(matches!(action, Some(ExportAction::Refresh)));
        assert_eq!(modal.mode, Mode::WAV);
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            None,
        );
        let (_, converted) = frame(&ctx, &mut modal, vec![]);
        control(&converted, "WAV (.wav)");
        control(&converted, "PCM 24-bit · encode");
        assert!(modal.path.ends_with(".wav"));
        let (smooth, _) = control(&converted, "Smooth audio cuts");
        let (action, _) = frame(&ctx, &mut modal, vec![click(smooth)]);
        assert!(matches!(action, Some(ExportAction::Refresh)));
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
        assert_eq!(reopened.path, modal.path);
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
        control(&native, "Replace audio with 24-bit PCM…");
        assert!(
            !native
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Audio only · 24-bit PCM WAV"))
        );
        assert!(
            !native
                .nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|s| s.starts_with("Encode audio")))
        );

        let (audio, _) = control(&native, "Audio only · Lossless copy");
        modal.path = "custom.mkv".into();
        let (action, _) = frame(&ctx, &mut modal, vec![click(audio)]);
        assert!(matches!(action, Some(ExportAction::Refresh)));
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
        let (video, _) = control(&choices, "Video only · Lossless copy");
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
        control(&ready, "Encode audio · pitch follows speed");
        assert!(
            !ready
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Copy all timeline streams"))
        );
        let (encode, _) = control(&ready, "Encode audio · preserve pitch");
        let (action, _) = frame(&ctx, &mut modal, vec![click(encode)]);
        assert!(matches!(action, Some(ExportAction::Refresh)));
        assert_eq!(
            modal.mode,
            Mode::Encode {
                preserve_pitch: true
            }
        );
        assert!(modal.selected.is_none());
        modal.ready(
            export::settings_for(&modal.edit, &modal.mode, &cancel),
            Some(Container::Mp4),
        );
        assert!(matches!(
            modal.selected,
            Some(Container::Matroska | Container::QuickTime)
        ));
        modal.ready(Err("probe failed".into()), None);
        assert!(modal.selected.is_none());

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
        let mut output = ctx.run_pass(input, |ctx| action = settings.show(ctx));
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
