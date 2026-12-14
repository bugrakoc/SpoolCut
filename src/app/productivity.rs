//! Transient editing panels and application key bindings. Only the bindings
//! belong to desktop preferences. Chapter data lives in the project.
use super::{BinDrag, Dialog, Editor, Key, Modifiers, egui};
use crate::thumbnails;
use spoolcut::edit::Marker;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Binding {
    key: Key,
    command: bool,
    shift: bool,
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
        m.matches_exact(expected).then_some(Self {
            key,
            command: m.command,
            shift: m.shift,
        })
    }
    fn label(self) -> String {
        let cmd = if cfg!(target_os = "macos") {
            "Cmd+"
        } else {
            "Ctrl+"
        };
        format!(
            "{}{}{}",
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
        ("Save copy", S, true, true),
        ("Undo", Z, true, false),
        ("Redo", Y, true, false),
        ("Alternate redo", Z, true, true),
        ("Cut", X, true, false),
        ("Copy", C, true, false),
        ("Paste", V, true, false),
        ("Duplicate", D, true, false),
        ("Split", S, false, false),
        ("Play / pause", Space, false, false),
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
            },
        )
    })
    .collect()
}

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
                    if !repeat || matches!(name.as_str(), "Previous cut" | "Next cut") {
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
            ui.heading("Keyboard shortcuts");
            ui.label("Click a binding, then press a key with optional Ctrl/Cmd and Shift.");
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
            egui::ScrollArea::vertical()
                .max_height(375.)
                .show(ui, |ui| {
                    egui::Grid::new("bindings").striped(true).show(ui, |ui| {
                        for (name, b) in map.iter() {
                            ui.label(name);
                            if ui
                                .button(if self.capture.as_ref() == Some(name) {
                                    "Press key…".into()
                                } else {
                                    b.label()
                                })
                                .clicked()
                            {
                                self.capture = Some(name.clone());
                                self.error.clear();
                            }
                            ui.end_row();
                        }
                    });
                });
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
                "Save copy" => self.dialog(Dialog::Save),
                "Undo" => self.undo(false),
                "Redo" | "Alternate redo" => self.undo(true),
                "Cut" => self.copy(true),
                "Copy" => self.copy(false),
                "Paste" => self.paste(),
                "Duplicate" => self.duplicate(),
                "Split" => self.split(),
                "Play / pause" => self.session.toggle(&self.preview.player),
                "Previous cut" | "Next cut" => self
                    .session
                    .jump(&self.preview.player, action == "Next cut"),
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
    }

    /// Recompute inspection keys from the current sequence on every pass.
    pub(super) fn productivity_windows(&mut self, ctx: &egui::Context) {
        if self.tools.settings {
            self.tools.preferences(ctx);
            return;
        }
        let mut open = self.tools.markers;
        if open {
            egui::Window::new("Markers")
                .open(&mut open)
                .show(ctx, |ui| {
                    if ui.button("Add at playhead").clicked() {
                        self.add_marker();
                    }
                    egui::ScrollArea::vertical()
                        .max_height(380.)
                        .show(ui, |ui| {
                            let mut list = self.session.edit.sequence.markers.clone();
                            let mut remove = None;
                            for (i, m) in list.iter_mut().enumerate() {
                                ui.push_id(m.position.to_string(), |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_enabled(
                                                m.position <= self.session.duration(),
                                                egui::Button::new(format!(
                                                    "{:.3} s",
                                                    m.position.seconds()
                                                )),
                                            )
                                            .clicked()
                                        {
                                            self.session.pause(&self.preview.player);
                                            self.session.seek(
                                                &self.preview.player,
                                                m.position,
                                                false,
                                            );
                                        }
                                        ui.color_edit_button_srgb(&mut m.color);
                                        // A temporary empty draft is valid while replacing a name.
                                        let id =
                                            ui.scope_id().with(("draft", self.session.revision));
                                        let mut name = ui
                                            .data_mut(|d| d.get_temp::<String>(id))
                                            .unwrap_or_else(|| m.name.clone());
                                        let response = ui.text_edit_singleline(&mut name);
                                        if response.has_focus() && name.trim().is_empty() {
                                            ui.data_mut(|d| d.insert_temp(id, name));
                                        } else {
                                            ui.data_mut(|d| d.remove::<String>(id));
                                            if !name.trim().is_empty() {
                                                m.name = name;
                                            }
                                        }
                                        if ui.button("Remove").clicked() {
                                            remove = Some(i);
                                        }
                                    })
                                });
                            }
                            if let Some(i) = remove {
                                list.remove(i);
                            }
                            if list != self.session.edit.sequence.markers {
                                self.update_markers(list);
                            }
                        });
                });
            self.tools.markers = open;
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
    fn bindings_reject_duplicates_and_roundtrip() {
        let mut keys = defaults();
        let old = keys.clone();
        assert!(assign(&mut keys, "Copy", old["Save"]).is_err());
        assert!(keys == old);
        assert!(Binding::read(Key::S, Modifiers::ALT).is_none());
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
