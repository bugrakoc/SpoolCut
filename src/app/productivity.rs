//! Transient editing panels and application key bindings. Bindings and panel
//! visibility belong to desktop preferences. Chapter data lives in the project.
use super::{BinDrag, Dialog, Editor, Key, Modifiers, egui};
use crate::thumbnails;
use spoolcut::edit::Marker;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Binding {
    key: Key,
    command: bool,
    shift: bool,
    #[serde(default)]
    alt: bool,
}

impl Binding {
    fn read(key: Key, m: Modifiers) -> Option<Self> {
        let mut expected = Modifiers::NONE;
        if m.command {
            expected |= Modifiers::COMMAND;
        }
        if m.shift {
            expected |= Modifiers::SHIFT;
        }
        if m.alt {
            expected |= Modifiers::ALT;
        }
        m.matches_exact(expected).then_some(Self {
            key,
            command: m.command,
            shift: m.shift,
            alt: m.alt,
        })
    }
    fn label(self) -> String {
        let cmd = if cfg!(target_os = "macos") {
            "Cmd+"
        } else {
            "Ctrl+"
        };
        format!(
            "{}{}{}{}",
            if self.alt { "Alt+" } else { "" },
            if self.command { cmd } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key.name()
        )
    }
}

/// Store by action so adding a default does not shift older preferences.
type Bindings = BTreeMap<String, Binding>;
fn defaults() -> Bindings {
    use Key::*;
    [
        ("Import", O, true, false),
        ("Open", O, true, true),
        ("Save", S, true, false),
        ("Save as", S, true, true),
        ("Save copy", S, true, true),
        ("Undo", Z, true, false),
        ("Redo", Y, true, false),
        ("Redo (aux.)", Z, true, true),
        ("Cut", X, true, false),
        ("Copy", C, true, false),
        ("Paste", V, true, false),
        ("Duplicate", D, true, false),
        ("Split", S, false, false),
        ("Play / pause", Space, false, false),
        ("Previous keyframe", ArrowLeft, false, false),
        ("Next keyframe", ArrowRight, false, false),
        ("Previous cut", ArrowLeft, false, false),
        ("Next cut", ArrowRight, false, false),
        ("Delete", Delete, false, false),
        ("Reverse", J, false, false),
        ("Pause", K, false, false),
        ("Forward", L, false, false),
        ("Add marker", M, false, false),
        ("Inspect join", I, false, false),
    ]
    .into_iter()
    .map(|(name, key, command, shift)| {
        (
            name.into(),
            Binding {
                key,
                command,
                shift,
                alt: matches!(name, "Save copy" | "Previous cut" | "Next cut"),
            },
        )
    })
    .collect()
}

/// rc.1 named keyframe navigation after cuts. Preserve each customized
/// action before assigning the previously unsupported Alt chords.
fn migrate(mut map: Bindings) -> Option<Bindings> {
    let presets = defaults();
    let mut added = Vec::new();
    if !map.contains_key("Previous keyframe") {
        for (old, new) in [
            ("Previous cut", "Previous keyframe"),
            ("Next cut", "Next keyframe"),
            ("Alternate redo", "Redo (aux.)"),
        ] {
            let binding = map.remove(old)?;
            map.insert(new.into(), binding);
        }
        added.extend(["Previous cut", "Next cut"]);
    }
    if !map.contains_key("Save as") {
        // Only move the former default. Explicit custom chords take priority.
        if map.get("Save copy") == presets.get("Save as") {
            map.remove("Save copy");
            added.push("Save copy");
        }
        added.push("Save as");
    }
    for action in added {
        let preferred = presets[action];
        // If occupied, give the new action a free chord shown in Preferences.
        std::iter::once(preferred)
            .chain(Key::ALL.iter().map(|&key| Binding {
                key,
                command: true,
                shift: true,
                alt: true,
            }))
            .find(|&b| assign(&mut map, action, b).is_ok())?;
    }
    Some(map)
}

const GROUPS: [(&str, &[&str]); 3] = [
    (
        "Project & history",
        &[
            "Import",
            "Open",
            "Save",
            "Save as",
            "Save copy",
            "Undo",
            "Redo",
            "Redo (aux.)",
        ],
    ),
    (
        "Editing",
        &[
            "Cut",
            "Copy",
            "Paste",
            "Duplicate",
            "Delete",
            "Split",
            "Add marker",
            "Inspect join",
        ],
    ),
    (
        "Playback & navigation",
        &[
            "Play / pause",
            "Reverse",
            "Pause",
            "Forward",
            "Previous keyframe",
            "Next keyframe",
            "Previous cut",
            "Next cut",
        ],
    ),
];

/// Reject ambiguous bindings before changing the working configuration.
fn assign(map: &mut Bindings, name: &str, b: Binding) -> Result<(), String> {
    if matches!(
        b.key,
        Key::Escape | Key::Tab | Key::Enter | Key::Copy | Key::Cut | Key::Paste
    ) || b.command && matches!(b.key, Key::Q | Key::W)
    {
        return Err("Reserved key".into());
    }
    if let Some((other, _)) = map.iter().find(|(k, v)| k.as_str() != name && **v == b) {
        return Err(format!("Already assigned to {other}"));
    }
    map.insert(name.into(), b);
    Ok(())
}

#[derive(Default)]
pub(super) struct Tools {
    pub(super) settings: bool,
    pub(super) markers: bool,
    pub(super) collapsed: bool,
    pub(super) inspect: bool,
    bindings: Option<Bindings>,
    capture: Option<String>,
    error: String,
    join: usize,
    images: thumbnails::Store,
}

impl Tools {
    /// Focused native text operations bypass all customized application actions.
    fn key_actions(&mut self, ctx: &egui::Context, text: bool) -> Vec<String> {
        let map = self.bindings.get_or_insert_with(defaults);
        let mut actions = vec![];
        let mut clipboard = vec![];
        ctx.input_mut(|input| {
            input.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = e
                else {
                    return true;
                };
                if text {
                    if !modifiers.matches_exact(Modifiers::COMMAND) {
                        return true;
                    }
                    let cmd = match key {
                        Key::X => egui::ViewportCommand::RequestCut,
                        Key::C => egui::ViewportCommand::RequestCopy,
                        Key::V => egui::ViewportCommand::RequestPaste,
                        _ => return true,
                    };
                    clipboard.push(cmd);
                    return false;
                }
                if let Some(b) = Binding::read(*key, *modifiers)
                    && let Some((name, _)) = map.iter().find(|(_, v)| **v == b)
                {
                    if !repeat
                        || matches!(
                            name.as_str(),
                            "Previous keyframe" | "Next keyframe" | "Previous cut" | "Next cut"
                        )
                    {
                        actions.push(name.clone());
                    }
                    return false;
                }
                true
            })
        });
        for cmd in clipboard {
            ctx.send_viewport_cmd(cmd);
            ctx.request_repaint();
        }
        actions
    }

    /// Toolbar hints must follow live reassignment and platform naming.
    pub(super) fn hint(&mut self, action: &str) -> String {
        let binding = self.bindings.get_or_insert_with(defaults)[action];
        format!("{} · {action}", binding.label())
    }
    /// Ignore incomplete or conflicting saved maps as a unit.
    pub(super) fn restore(&mut self, s: &dyn eframe::Storage) {
        if let Some(map) = s
            .get_string("keys_v1")
            .and_then(|text| serde_json::from_str::<Bindings>(&text).ok())
            .and_then(migrate)
            && map.keys().eq(defaults().keys())
        {
            let mut checked = Bindings::new();
            if map
                .into_iter()
                .all(|(name, b)| assign(&mut checked, &name, b).is_ok())
            {
                self.bindings = Some(checked);
            }
        }
    }
    /// Keep user bindings outside portable projects.
    pub(super) fn save(&self, s: &mut dyn eframe::Storage) {
        if let Some(map) = &self.bindings {
            s.set_string("keys_v1", serde_json::to_string(map).unwrap());
        }
    }

    fn preferences(&mut self, ctx: &egui::Context) {
        let map = self.bindings.get_or_insert_with(defaults);
        let modal = egui::Modal::new(egui::Id::unique("keyboard")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.).min(750.));
            ui.heading("Keyboard shortcuts");
            ui.label("Click a binding, then press a key with optional Ctrl/Cmd, Alt and Shift.");
            if let Some(name) = &self.capture
                && let Some((key, m)) = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Key {
                            key,
                            modifiers,
                            pressed: true,
                            repeat: false,
                            ..
                        } => Some((*key, *modifiers)),
                        _ => None,
                    })
                })
            {
                match Binding::read(key, m)
                    .ok_or("Unsupported modifier".to_string())
                    .and_then(|b| assign(map, name, b))
                {
                    Ok(()) => {
                        self.capture = None;
                        self.error.clear();
                    }
                    Err(e) => self.error = e,
                }
            }
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
            ui.columns(3, |columns| {
                for (ui, (title, actions)) in columns.iter_mut().zip(GROUPS) {
                    ui.strong(title);
                    ui.separator();
                    egui::Grid::new(title).striped(true).show(ui, |ui| {
                        for &name in actions {
                            ui.label(name);
                            if ui
                                .button(if self.capture.as_deref() == Some(name) {
                                    "Press key…".into()
                                } else {
                                    map[name].label()
                                })
                                .clicked()
                            {
                                self.capture = Some(name.into());
                                self.error.clear();
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Reset to defaults").clicked() {
                    *map = defaults();
                    self.capture = None;
                    self.error.clear();
                }
                if ui.button("Done").clicked() {
                    self.settings = false;
                }
            });
        });
        if modal.should_close() {
            self.settings = false;
        }
        if !self.settings {
            self.capture = None;
            self.error.clear();
        }
    }
}

/// Paint the edit and confirm glyphs without relying on font coverage.
fn name_button(ui: &mut egui::Ui, rect: egui::Rect, editing: bool) -> bool {
    let label = if editing {
        "Confirm marker name"
    } else {
        "Edit marker name"
    };
    let button = ui.place(rect, egui::Button::new("")).on_hover_text(label);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let line = |points: &[(f32, f32)]| {
        let vertices = points
            .iter()
            .map(|&(x, y)| button.rect.center() + egui::vec2(x, y))
            .collect();
        ui.painter().add(egui::Shape::line(
            vertices,
            ui.style().interact(&button).fg_stroke,
        ));
    };
    if editing {
        line(&[(-5., 0.), (-1., 4.), (6., -4.)]);
    } else {
        line(&[
            (-6., 6.),
            (-5., 2.),
            (3., -6.),
            (6., -3.),
            (-2., 5.),
            (-6., 6.),
        ]);
        line(&[(1., -4.), (4., -1.)]);
    }
    button.clicked()
}

/// Reserve one fixed row before placing widgets. Child minimum widths (especially
/// the text editor) must never expand the scroll area for subsequent rows.
/// Returns the seek and delete requests for the owning editor.
fn marker_row(ui: &mut egui::Ui, width: f32, m: &mut Marker, revision: u64) -> (bool, bool) {
    let side = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.x;
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, side), egui::Sense::hover());
    let square = |x| egui::Rect::from_min_size(egui::pos2(x, row.top()), egui::Vec2::splat(side));
    let delete_rect = square(row.right() - side);
    let edit_rect = square(delete_rect.left() - gap - side);
    let name_rect = egui::Rect::from_x_y_ranges(
        row.left() + side + gap..=edit_rect.left() - gap,
        row.y_range(),
    );
    ui.spacing_mut().interact_size.x = side;
    ui.place(square(row.left()), |ui: &mut egui::Ui| {
        ui.color_edit_button_srgb(&mut m.color)
    });
    let mut seek = false;
    let id = ui.scope_id().with(("rename", revision));
    let editing = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    if editing {
        let draft = id.with("draft");
        let mut name = ui
            .data(|d| d.get_temp::<String>(draft))
            .unwrap_or_else(|| m.name.clone());
        let field = ui.place(
            name_rect,
            egui::TextEdit::singleline(&mut name).clip_text(true),
        );
        let done = name_button(ui, edit_rect, true) || field.lost_focus();
        if done {
            if !name.trim().is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                m.name = name;
            }
            ui.data_mut(|d| {
                d.remove::<bool>(id);
                d.remove::<String>(draft);
            });
        } else {
            field.request_focus();
            ui.data_mut(|d| d.insert_temp(draft, name));
        }
    } else {
        seek = ui
            .place(name_rect, egui::Button::new(&m.name).truncate())
            .on_hover_text(format!("{} · Seek to {} s", m.name, m.position))
            .clicked();
        if name_button(ui, edit_rect, false) {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    }
    let trash = ui
        .place(delete_rect, egui::Button::new(""))
        .on_hover_text("Remove marker");
    trash.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Remove marker"));
    let c = trash.rect.center();
    let stroke = ui.style().interact(&trash).fg_stroke;
    for (x, y, w, h) in [
        (-5., -4., 10., 0.),
        (-2., -6., 4., 0.),
        (-4., -2., 0., 7.),
        (4., -2., 0., 7.),
        (-4., 5., 8., 0.),
        (0., -2., 0., 5.),
    ] {
        let a = c + egui::vec2(x, y);
        ui.painter().line_segment([a, a + egui::vec2(w, h)], stroke);
    }
    (seek, trash.clicked())
}

impl Editor {
    /// Shared menu and keyboard entry point for a single group transaction.
    pub(super) fn duplicate(&mut self) {
        let result = self.session.edit.duplicate();
        self.edit_result(result);
    }

    /// Route native clipboard chords before looking up user bindings. The
    /// backend delegates clipboard shortcuts to this application.
    pub(super) fn dispatch_keys(&mut self, ctx: &egui::Context) {
        if self.dialog_active()
            || egui::Popup::is_any_open(ctx)
            || self.timeline.interacting()
            || egui::DragAndDrop::has_payload_of_type::<BinDrag>(ctx)
        {
            return;
        }
        let text = ctx.text_edit_focused() || self.info;
        let actions = self.tools.key_actions(ctx, text);
        for action in actions {
            if self.dialog_active() {
                break;
            }
            match action.as_str() {
                "Import" => self.dialog(Dialog::Import),
                "Open" => self.dialog(Dialog::Open),
                "Save" => self.save_project(),
                "Save as" => self.dialog(Dialog::SaveAs),
                "Save copy" => self.dialog(Dialog::SaveCopy),
                "Undo" => self.undo(false),
                "Redo" | "Redo (aux.)" => self.undo(true),
                "Cut" => self.copy(true),
                "Copy" => self.copy(false),
                "Paste" => self.paste(),
                "Duplicate" => self.duplicate(),
                "Split" => self.split(),
                "Play / pause" => self.session.toggle(&self.preview.player),
                "Previous keyframe" | "Next keyframe" => self
                    .session
                    .jump(&self.preview.player, action == "Next keyframe"),
                "Previous cut" | "Next cut" => self
                    .session
                    .jump_cut(&self.preview.player, action == "Next cut"),
                "Delete" if self.session.bin_active => {
                    if let Some(id) = self.session.selected_source.clone() {
                        self.request_removal(id);
                    }
                }
                "Delete" => {
                    let r = self.session.edit.remove();
                    self.edit_result(r);
                }
                "Reverse" | "Pause" | "Forward" => self.session.shuttle(
                    &self.preview.player,
                    match action.as_str() {
                        "Reverse" => -1,
                        "Forward" => 1,
                        _ => 0,
                    },
                ),
                "Inspect join" => {
                    self.tools.inspect = true;
                    self.tools.join = self
                        .session
                        .spans
                        .partition_point(|s| s.start <= self.session.position)
                        .saturating_sub(1)
                        .max(1);
                }
                "Add marker" => self.add_marker(),
                _ => unreachable!(),
            }
        }
    }

    /// Marker-only edits leave playback and loaded pictures intact.
    fn update_markers(&mut self, list: Vec<Marker>) {
        self.session.status = self
            .session
            .edit
            .set_markers(list)
            .err()
            .unwrap_or_default();
    }

    fn add_marker(&mut self) {
        let mut list = self.session.edit.sequence.markers.clone();
        list.push(Marker {
            name: format!("Marker {}", list.len() + 1),
            color: [255, 179, 71],
            position: self.session.position,
        });
        self.update_markers(list);
        if self.session.status.is_empty() {
            self.tools.markers = true;
            self.tools.collapsed = false;
        }
    }

    /// Keep the list fold independent from the View menu visibility preference.
    pub(super) fn marker_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // Draw the disclosure icon independently of installed font coverage.
            let (rect, mut toggle) =
                ui.allocate_exact_size(egui::Vec2::splat(16.), egui::Sense::click());
            toggle.rect = rect;
            egui::collapsing_header::paint_default_icon(
                ui,
                if self.tools.collapsed { 0. } else { 1. },
                &toggle,
            );
            let label = ui.add(egui::Label::new("Markers").sense(egui::Sense::click()));
            if toggle
                .union(label)
                .on_hover_text(if self.tools.collapsed {
                    "Expand marker list"
                } else {
                    "Collapse marker list"
                })
                .clicked()
            {
                self.tools.collapsed = !self.tools.collapsed;
            }
            if ui
                .button("+ Add")
                .on_hover_text("Add at playhead")
                .clicked()
            {
                self.add_marker();
            }
        });
        if self.tools.collapsed {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("marker-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut list = self.session.edit.sequence.markers.clone();
                let mut remove = None;
                let width = ui.available_width();
                for (i, m) in list.iter_mut().enumerate() {
                    let (seek, delete) = ui
                        .push_id(m.position.to_string(), |ui| {
                            marker_row(ui, width, m, self.session.revision)
                        })
                        .inner;
                    if seek && m.position <= self.session.duration() {
                        self.session.seek_marker(&self.preview.player, m.position);
                        self.timeline
                            .view
                            .follow(self.session.position, self.session.duration());
                    }
                    if delete {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    list.remove(i);
                }
                if list != self.session.edit.sequence.markers {
                    self.update_markers(list);
                }
            });
    }

    /// Recompute inspection keys from the current sequence on every pass.
    pub(super) fn productivity_windows(&mut self, ctx: &egui::Context) {
        if self.tools.settings {
            self.tools.preferences(ctx);
            return;
        }
        if self.tools.inspect {
            let mut open = true;
            egui::Window::new("Inspect join")
                .open(&mut open)
                .show(ctx, |ui| {
                    let n = self.session.spans.len();
                    if n < 2 {
                        ui.label("Two playable clips are required.");
                        return;
                    }
                    let join = &mut self.tools.join;
                    *join = (*join).clamp(1, n - 1);
                    ui.add(egui::Slider::new(join, 1..=n - 1).text("Join after clip"));
                    let keys = (*join - 1..=*join)
                        .map(|i| {
                            let clip = &self.session.edit.sequence.clips[i];
                            let src = self.session.edit.sources.get(&clip.source)?;
                            let media = src.available().ok()?;
                            Some(thumbnails::Key {
                                source: thumbnails::Source::new(&src.path, media)?,
                                pts: thumbnails::edge(media, clip, i < *join)?,
                            })
                        })
                        .collect::<Option<Vec<_>>>();
                    let Some(keys) = keys else {
                        ui.label("Frame index unavailable");
                        return;
                    };
                    self.tools.images.update(ctx, &keys, true, true);
                    ui.horizontal(|ui| {
                        for (label, key) in ["Last retained", "First retained"].iter().zip(&keys) {
                            ui.vertical(|ui| {
                                ui.label(format!("{label} · PTS {}", key.pts));
                                if let Some(tex) = self.tools.images.texture(key) {
                                    ui.image((tex.id(), egui::vec2(256., 144.)));
                                } else if self.tools.images.failed(key) {
                                    ui.label("Frame unavailable");
                                } else {
                                    ui.spinner();
                                }
                            });
                        }
                    });
                });
            self.tools.inspect = open;
            if !open {
                self.tools.images.shutdown();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A rebound plain letter belongs to the text field while editing.
    /// Shrinking after a wide frame must not retain a previous row's extent.
    /// Exercise the actual accessibility actions at the narrowest width.
    #[test]
    fn marker_controls_stay_aligned_when_resized() {
        use egui::accesskit::{Action, ActionRequest, TreeId};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut markers = ["a".repeat(300), "B".into(), "名前".repeat(60), "D".into()]
            .into_iter()
            .enumerate()
            .map(|(i, name)| Marker {
                position: spoolcut::timing::Time::integer(i as i64),
                name,
                color: [200, 100, 20],
            })
            .collect::<Vec<_>>();
        let mut events = Vec::new();
        let mut removed = None;
        for (pass, width) in [144., 432., 151., 320., 144., 144., 144., 144.]
            .into_iter()
            .enumerate()
        {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 200.),
                )),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let available = ui.available_width();
                    for (i, m) in markers.iter_mut().enumerate() {
                        if ui
                            .push_id(m.position.to_string(), |ui| marker_row(ui, available, m, 0))
                            .inner
                            .1
                        {
                            removed = Some(i);
                        }
                    }
                    assert!(ui.min_rect().width() <= available + 0.5);
                });
            });
            output.textures_delta.clear();
            let tree = output.platform_output.accesskit_update.unwrap();
            for label in ["Edit marker name", "Remove marker"] {
                let mut buttons = tree
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.label() == Some(label))
                    .collect::<Vec<_>>();
                // AccessKit node iteration order is independent of screen position.
                buttons.sort_by(|a, b| {
                    a.1.bounds()
                        .unwrap()
                        .y0
                        .total_cmp(&b.1.bounds().unwrap().y0)
                });
                let editing = pass >= 6 && label == "Edit marker name";
                assert_eq!(buttons.len(), if editing { 3 } else { 4 }, "{pass} {label}");
                let right = buttons[0].1.bounds().unwrap().x1;
                assert!(right <= f64::from(width));
                assert!(buttons.iter().all(|(_, n)| n.bounds().unwrap().x1 == right));
                if (pass == 4 && label == "Edit marker name")
                    || (pass == 6 && label == "Remove marker")
                {
                    events.push(egui::Event::AccessKitActionRequest(ActionRequest {
                        action: Action::Click,
                        target_tree: TreeId::ROOT,
                        target_node: buttons[2].0,
                        data: None,
                    }));
                }
            }
        }
        assert_eq!(removed, Some(2));
    }

    #[test]
    fn text_focus_preserves_key_events() {
        let ctx = egui::Context::default();
        let mut tools = Tools::default();
        assign(
            tools.bindings.get_or_insert_with(defaults),
            "Duplicate",
            Binding::read(Key::B, Modifiers::NONE).unwrap(),
        )
        .unwrap();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: Key::B,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        ctx.begin_pass(input);
        assert!(tools.key_actions(&ctx, true).is_empty());
        assert_eq!(tools.key_actions(&ctx, false), ["Duplicate"]);
        assert!(tools.key_actions(&ctx, false).is_empty());
        ctx.end_pass().textures_delta.clear();
    }

    #[test]
    fn shortcut_columns_cover_defaults_and_preserve_old_preferences() {
        let mut keys = defaults();
        for (_, group) in GROUPS {
            for name in group {
                keys.remove(*name).unwrap();
            }
        }
        assert!(keys.is_empty());
        let mut old = defaults();
        old.remove("Save as");
        old.insert("Save copy".into(), defaults()["Save as"]);
        old.remove("Next keyframe");
        old.remove("Previous keyframe");
        old.insert(
            "Previous cut".into(),
            serde_json::from_str(r#"{"key":"B","command":false,"shift":false}"#).unwrap(),
        );
        let mut redo = old.remove("Redo (aux.)").unwrap();
        redo.key = Key::F8;
        old.insert("Alternate redo".into(), redo);
        let mut next = defaults()["Next keyframe"];
        next.key = Key::F7;
        old.insert("Next cut".into(), next);
        let updated = migrate(old).unwrap();
        assert_eq!(updated["Previous keyframe"].key, Key::B);
        assert!(updated["Next keyframe"] == next);
        assert!(updated["Save as"] == defaults()["Save as"]);
        assert!(updated["Save copy"] == defaults()["Save copy"]);
        assert_eq!(updated["Next cut"].label(), "Alt+Right");
        assert!(updated["Redo (aux.)"] == redo);
    }

    /// An rc.1 user may already have assigned the new shortcuts to other actions.
    #[test]
    fn migration_resolves_conflicts_without_losing_custom_keys() {
        let mut profile = defaults();
        let save = profile.remove("Save as").unwrap();
        profile.remove("Previous keyframe");
        profile.remove("Next keyframe");
        let redo = profile.remove("Redo (aux.)").unwrap();
        profile.insert("Alternate redo".into(), save);
        profile.insert("Save copy".into(), redo);
        let restored =
            migrate(serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap())
                .unwrap();
        assert!(restored["Redo (aux.)"] == save && restored["Save copy"] == redo);
        assert!(restored["Previous keyframe"] == defaults()["Previous cut"]);
        assert!(restored["Next keyframe"] == defaults()["Next cut"]);
        let mut checked = Bindings::new();
        for (name, binding) in restored {
            assign(&mut checked, &name, binding).unwrap();
        }
        assert!(checked.keys().eq(defaults().keys()));
    }

    #[test]
    fn bindings_reject_duplicates_and_roundtrip() {
        let mut keys = defaults();
        let old = keys.clone();
        assert!(assign(&mut keys, "Copy", old["Save"]).is_err());
        assert!(keys == old);
        assert!(Binding::read(Key::ArrowLeft, Modifiers::ALT) == Some(keys["Previous cut"]));
        assign(
            &mut keys,
            "Copy",
            Binding::read(Key::F6, Modifiers::SHIFT).unwrap(),
        )
        .unwrap();
        let saved = serde_json::to_string(&keys).unwrap();
        assert!(serde_json::from_str::<Bindings>(&saved).unwrap() == keys);
        assert!(defaults() == old);
    }
}
