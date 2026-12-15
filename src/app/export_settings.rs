//! Export settings modal. The worker computes eligibility; this module
//! requests a fresh plan whenever the selected audio policy changes.
use eframe::egui;
use spoolcut::{
    edit::Edit,
    export::{Container, Mode, Settings, Summary},
    process::Result,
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
    pub edit: Arc<Edit>,
    options: Option<Result<Settings>>,
    selected: Option<Container>,
}

impl ExportSettings {
    pub fn new(edit: Arc<Edit>) -> Self {
        Self {
            mode: Mode::Copy,
            edit,
            options: None,
            selected: None,
        }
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
            for (mode, label) in [
                (Mode::Copy, "Copy all timeline streams"),
                (Mode::Video, "Video only · Lossless copy"),
                (Mode::Audio, "Audio only · Lossless copy"),
                (
                    Mode::Encode {
                        preserve_pitch: false,
                    },
                    "Encode audio · pitch follows speed",
                ),
                (
                    Mode::Encode {
                        preserve_pitch: true,
                    },
                    "Encode audio · preserve pitch",
                ),
            ] {
                ui.radio_value(&mut self.mode, mode, label);
            }
            replace = ui.button("Replace audio with 24-bit PCM…").clicked();
        });
        if replace {
            return Some(ExportAction::Replace);
        }
        if previous != self.mode {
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
        let source = edit.import(Source::new(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4"),
            None,
            None,
        ));
        edit.sequence.clips.push(Clip {
            id: 1,
            source,
            start: 0,
            end: 24_000,
        });
        edit.sequence.manual_rate = Time::new(30_000, 1001);
        let mut modal = ExportSettings::new(Arc::new(edit));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        frame(&ctx, &mut modal, vec![]);
        let (_, loading) = frame(&ctx, &mut modal, vec![]);
        let (_, continue_button) = control(&loading, "Continue to Save As…");
        assert!(continue_button.is_disabled());

        let options = export::settings(&modal.edit, &AtomicBool::new(false));
        modal.ready(options, Some(Container::QuickTime));
        let (_, ready) = frame(&ctx, &mut modal, vec![]);
        for label in [
            "Export Settings",
            "Video only · Lossless copy",
            "Audio only · Lossless copy",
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
        let (encode, _) = control(&ready, "Encode audio · preserve pitch");
        let (action, _) = frame(&ctx, &mut modal, vec![click(encode)]);
        assert!(matches!(action, Some(ExportAction::Refresh)));
        assert_eq!(
            modal.mode,
            Mode::Encode {
                preserve_pitch: true
            }
        );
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
