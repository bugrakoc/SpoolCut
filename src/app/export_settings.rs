//! Export settings modal. The worker computes eligibility; this module
//! requests a fresh plan whenever the selected audio policy changes.
use eframe::egui;
use spoolcut::{
    edit::Edit,
    export::{Container, Mode, Settings, Summary},
    process::Result,
    timing::Time,
};
use std::sync::Arc;

/// User outcome; continuing requires an eligible selected container.
pub(super) enum ExportAction {
    Cancel,
    Refresh,
    Replace,
    Continue(Container),
}

/// Retains the snapshot across settings and Save As, including pending or
/// failed capability checks.
pub(super) struct ExportSettings {
    pub mode: Mode,
    pub revision: u64,
    retimed: bool,
    has_audio: bool,
    pub edit: Arc<Edit>,
    options: Option<Result<Settings>>,
    selected: Option<Container>,
}

impl ExportSettings {
    /// Classify only timeline sources. Even a ratio displayed as 1.00× can
    /// require retiming. The worker still checks the actual files and muxers.
    pub fn new(edit: Arc<Edit>, revision: u64) -> Self {
        let sequence = &edit.sequence;
        let mut retimed = false;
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
        }
        Self {
            mode: if retimed || !has_audio {
                Mode::Video
            } else {
                Mode::Copy
            },
            revision,
            retimed,
            has_audio,
            edit,
            options: None,
            selected: None,
        }
    }

    /// Never carry a container approval across a policy change or file picker.
    pub fn invalidate(&mut self) {
        self.options = None;
        self.selected = None;
    }

    /// Installs the probe result and chooses an eligible remembered/default format.
    pub fn ready(&mut self, result: Result<Settings>, remembered: Option<Container>) {
        self.selected = result
            .as_ref()
            .ok()
            .and_then(|settings| settings.preferred_container(remembered));
        self.options = Some(result);
    }

    /// Changing the policy invalidates the previous format decision.
    fn stream_choices(&mut self, ui: &mut egui::Ui) -> Option<ExportAction> {
        let previous = self.mode.clone();
        let mut replace = false;
        ui.add_enabled_ui(self.options.is_some(), |ui| {
            if self.has_audio && !self.retimed {
                ui.radio_value(&mut self.mode, Mode::Copy, "Copy all timeline streams");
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
                } else {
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

    /// Displays pending, failed or ready states and emits one modal outcome.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<ExportAction> {
        let modal = egui::Modal::new(egui::Id::unique("export-settings")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading("Export Settings");
            if let Some(action) = self.stream_choices(ui) {
                return Some(action);
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 320.).max(80.))
                .auto_shrink([false, true])
                .show(ui, |ui| match &self.options {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Checking export formats…");
                        });
                    }
                    Some(Err(reason)) => {
                        ui.strong("The timeline cannot be exported");
                        ui.label(reason);
                    }
                    Some(Ok(settings)) => {
                        ui.strong("Container");
                        for format in Container::ALL {
                            let reason = settings.unavailable(format);
                            let radio = egui::RadioButton::new(
                                self.selected == Some(format),
                                format.label(),
                            );
                            if ui.add_enabled(reason.is_none(), radio).clicked() {
                                self.selected = Some(format);
                            }
                            if let Some(reason) = reason {
                                ui.indent(format.extension(), |ui| ui.label(reason));
                            }
                        }
                        ui.separator();
                        output_summary(ui, &settings.summary, &self.mode);
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    Some(ExportAction::Cancel)
                } else if ui
                    .add_enabled(
                        self.selected.is_some(),
                        egui::Button::new("Continue to Save As…"),
                    )
                    .clicked()
                {
                    self.selected.map(ExportAction::Continue)
                } else {
                    None
                }
            })
            .inner
        });
        if modal.should_close() {
            Some(ExportAction::Cancel)
        } else {
            modal.inner
        }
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
        if *mode != Mode::Audio {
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
                Mode::Encode { .. } => "PCM 24-bit · encode",
                _ => &audio,
            },
        );
        let seconds = summary.duration_us / 1_000_000;
        let micros = summary.duration_us % 1_000_000;
        row("Duration", &format!("{seconds}.{micros:06} s"));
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
    fn modal_gates_continue_and_supports_cancel_and_format_selection() {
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
        let (_, continue_button) = control(&loading, "Continue to Save As…");
        assert!(continue_button.is_disabled());

        let options = export::settings_for(&modal.edit, &modal.mode, &AtomicBool::new(false));
        modal.ready(options, Some(Container::QuickTime));
        let (_, ready) = frame(&ctx, &mut modal, vec![]);
        for label in [
            "Export Settings",
            "Video only · Lossless copy",
            "Replace audio with 24-bit PCM…",
            "128 × 72",
            "29.97 (30000/1001)",
            "H.264 (AVC) · Lossless copy",
            "None (video only)",
            "0.800800 s",
        ] {
            control(&ready, label);
        }
        assert_eq!(modal.selected, Some(Container::QuickTime));

        let (mp4, _) = control(&ready, "MP4 (.mp4)");
        frame(&ctx, &mut modal, vec![click(mp4)]);
        assert_eq!(modal.selected, Some(Container::Mp4));
        let (proceed, proceed_button) = control(&ready, "Continue to Save As…");
        assert!(!proceed_button.is_disabled());
        let (action, _) = frame(&ctx, &mut modal, vec![click(proceed)]);
        assert!(matches!(
            action,
            Some(ExportAction::Continue(Container::Mp4))
        ));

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

    /// Attach a real 48 kHz PCM stream without changing the video fixture.
    /// The same source exercises both native copy and explicit retiming.
    #[test]
    fn audio_choices_follow_exact_rates_and_require_fresh_approval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.mov");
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
                    "anullsrc=r=48000:cl=stereo",
                    "-t",
                    "1",
                    "-c:v",
                    "copy",
                    "-c:a",
                    "pcm_s24le"
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let cancel = AtomicBool::new(false);
        let media = spoolcut::media::inspect(&path, &cancel).unwrap();
        let mut edit = Edit::default();
        let source = edit.import(Source::new(path, Some(Arc::new(media)), None));
        edit.sequence.clips.push(Clip {
            id: 1,
            source: source.clone(),
            start: 0,
            end: 24_000,
        });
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
        control(&native, "Audio only · Lossless copy");
        control(&native, "Replace audio with 24-bit PCM…");
        assert!(
            !native
                .nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|s| s.starts_with("Encode audio")))
        );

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
