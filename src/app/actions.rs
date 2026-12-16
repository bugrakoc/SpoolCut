//! Project-level actions shared by keyboard, menus and native window controls.

use super::{Editor, egui};
use spoolcut::edit::{Edit, Source};

/// Remember the actual save snapshot because a worker may finish after
/// another edit. Ignore transient selection and playback changes.
#[derive(Default)]
pub(super) struct SavedProject {
    markers: Vec<spoolcut::edit::Marker>,
    clips: Vec<spoolcut::edit::Clip>,
    rate: Option<spoolcut::timing::Time>,
    automatic_rate: Option<spoolcut::timing::Time>,
    sources: Vec<(String, std::path::PathBuf, bool)>,
}

impl SavedProject {
    pub(super) fn capture(edit: &Edit) -> Self {
        Self {
            markers: edit.sequence.markers.clone(),
            clips: edit.sequence.clips.clone(),
            rate: edit.sequence.manual_rate,
            automatic_rate: edit.sequence.automatic_rate,
            sources: edit
                .sources
                .iter()
                .map(|(id, s)| (id.clone(), s.path.clone(), s.changed()))
                .collect(),
        }
    }

    fn matches(&self, edit: &Edit) -> bool {
        self.markers == edit.sequence.markers
            && self.clips == edit.sequence.clips
            && self.rate == edit.sequence.manual_rate
            && self.automatic_rate == edit.sequence.automatic_rate
            && self.sources.len() == edit.sources.len()
            && self.sources.iter().all(|(id, path, changed)| {
                edit.sources
                    .get(id)
                    .is_some_and(|s| s.path == *path && s.changed() == *changed)
            })
    }
}

/// A pending removal is scoped to one project revision and inspection.
pub(super) struct Removal {
    id: String,
    source: Source,
    revision: u64,
    count: usize,
}

fn instances(count: usize) -> String {
    format!("{count} instance{}", if count == 1 { "" } else { "s" })
}

pub(super) fn removal_label(count: usize) -> String {
    if count == 0 {
        "Remove from media bin".into()
    } else {
        format!("Remove {} from Timeline", instances(count))
    }
}

impl Editor {
    /// Both bin entry points use this gate, including immediate removal
    /// when there are no timeline references.
    pub(super) fn request_removal(&mut self, id: String) {
        let Some(source) = self.session.edit.sources.get(&id) else {
            return;
        };
        let count = self.session.edit.instances(&id);
        if count == 0 {
            let result = self.session.edit.remove_source(&id, 0);
            self.edit_result(result);
        } else {
            self.removal = Some(Removal {
                id,
                source: source.clone(),
                revision: self.session.revision,
                count,
            });
        }
    }

    pub(super) fn confirm_removal(&mut self, ctx: &egui::Context) {
        let Some(request) = &self.removal else { return };
        let mut remove = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("remove-media")).show(ctx, |ui| {
            ui.set_width(380.);
            ui.heading("Remove media?");
            ui.label(request.source.path.display().to_string());
            ui.label(format!(
                "Remove this media from the media bin and its {} from the timeline?",
                instances(request.count)
            ));
            ui.label("The original file will stay on disk.");
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                remove = ui.button("Remove").clicked();
            });
        });
        if remove {
            let request = self.removal.take().unwrap();
            if self.session.revision != request.revision
                || !self
                    .session
                    .edit
                    .sources
                    .get(&request.id)
                    .is_some_and(|s| s.same_inspection(&request.source))
            {
                self.session.status = "Media changed. Review the removal again.".into();
                return;
            }
            let result = self.session.edit.remove_source(&request.id, request.count);
            self.edit_result(result);
        } else if cancel || modal.should_close() {
            self.removal = None;
        }
    }

    /// The File menu and OS close button both enter eframe's close path.
    pub(super) fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.discard
            && !self.diagnostics
            && (self.dialog_active() || !self.saved.matches(&self.session.edit))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.dialog_active() {
                self.closing = true;
            }
        }
    }

    pub(super) fn confirm_close(&mut self, ctx: &egui::Context) {
        if !self.closing {
            return;
        }
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("exit-project")).show(ctx, |ui| {
            ui.heading("Discard unsaved project changes?");
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                if ui.button("Discard and exit").clicked() {
                    self.discard = true;
                    self.closing = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
        if cancel || modal.should_close() {
            self.closing = false;
        }
    }
}

/// Paint simple outline glyphs in the containing button's text color.
pub(super) fn button(label: &'static str) -> egui::Button<'static> {
    let icon = egui::Atom::paint(egui::Vec2::splat(14.), move |ui, args| {
        let stroke = egui::Stroke::new(1.35, args.fallback_text_color);
        let line = |points: &[(i8, i8)]| {
            let vertices = points
                .iter()
                .map(|&(x, y)| args.rect.min + egui::vec2(x.into(), y.into()))
                .collect();
            ui.painter().add(egui::Shape::line(vertices, stroke));
        };
        match label {
            "Open…" => {
                line(&[(1, 12), (1, 2), (5, 2), (7, 4), (12, 4), (12, 6)]);
                line(&[(1, 12), (3, 6), (13, 6), (11, 12), (1, 12)]);
            }
            "Save" | "Save As…" => {
                line(&[(1, 13), (1, 1), (10, 1), (13, 4), (13, 13), (1, 13)]);
                line(&[(4, 13), (4, 8), (10, 8), (10, 13)]);
                line(&[(4, 1), (4, 5), (9, 5), (9, 1)]);
            }
            "Undo" => {
                line(&[(5, 1), (1, 5), (5, 9)]);
                line(&[(1, 5), (9, 5), (12, 7), (13, 12)]);
            }
            "Redo" => {
                line(&[(9, 1), (13, 5), (9, 9)]);
                line(&[(13, 5), (5, 5), (2, 7), (1, 12)]);
            }
            _ => {
                line(&[(1, 9), (1, 13), (13, 13), (13, 9)]);
                line(&[(7, 1), (7, 10)]);
                if label == "Import…" {
                    line(&[(3, 6), (7, 10), (11, 6)]);
                } else {
                    line(&[(3, 5), (7, 1), (11, 5)]);
                }
            }
        }
    });
    egui::Button::new((icon, label))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn close_guard_tracks_project_edits_and_undo() {
        let mut edit = Edit::default();
        let saved = SavedProject::capture(&edit);
        let id = edit.import(Source::new("missing.mp4".into(), None, None));
        assert!(!saved.matches(&edit));
        let saved = SavedProject::capture(&edit);
        edit.remove_source(&id, 0).unwrap();
        assert!(!saved.matches(&edit));
        edit.undo();
        assert!(saved.matches(&edit));
        edit.set_rate(Some(spoolcut::timing::Time::integer(30)))
            .unwrap();
        assert!(!saved.matches(&edit));
    }

    #[test]
    fn bin_menu_counts() {
        assert_eq!(removal_label(0), "Remove from media bin");
        assert_eq!(removal_label(1), "Remove 1 instance from Timeline");
        assert_eq!(removal_label(2), "Remove 2 instances from Timeline");
    }
}
