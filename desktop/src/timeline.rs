//! Native pointer capture and rendering for the contiguous timeline.

mod paint;

const PLAYHEAD: Color32 = Color32::from_rgb(245, 134, 111);

/// Leave a gutter on both sides of each marker line. A dense cluster may
/// have room only for the lines. The marker list retains the full names.
fn marker_bounds(rect: Rect, x: f32, next: f32) -> Rect {
    Rect::from_min_max(
        egui::pos2(x + 3., rect.top()),
        egui::pos2(next.min(rect.right()) - 3., rect.top() + MARKER_HEIGHT),
    )
}

/// Return the thumb width and playhead offset in track points. The minimum
/// grab width affects thumb travel only, never the absolute time indicator.
fn scroll_geometry(
    track: f32,
    viewport: f64,
    max: f64,
    position: Time,
    duration: Time,
) -> (f32, f32) {
    let visible = viewport / (viewport + max).max(1.);
    let width = (track * visible as f32).max(24.).min(track);
    let fraction = if duration > Time::ZERO {
        (position.seconds() / duration.seconds()).clamp(0., 1.)
    } else {
        0.
    };
    (width, track * fraction as f32)
}

use paint::{Motion, TrackFrame};
pub use paint::{paint_missing, source_badge};

use crate::mpv::Player;
use crate::{
    magnetic::{self, Proposal},
    session::Session,
    thumbnails,
};
use eframe::egui::{self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Stroke};
use spoolcut::{
    edit::{self, Clip, Span, View},
    timing::Time,
};
use std::{collections::HashMap, sync::Arc};

const MARKER_HEIGHT: f32 = 17.;
const RULER_HEIGHT: f32 = 27.0;
const MIN_TRACK_HEIGHT: f32 = 86.0;
const MISSING_WIDTH: f64 = 125.0;

/// Drag payload identifies both the source and the widget owning capture.
#[derive(Clone)]
pub struct BinDrag {
    pub source: String,
    pub widget: egui::Id,
    pub label: String,
    pub width: f32,
}

#[derive(Clone, Copy)]
enum Drag {
    Scrub,
    Move(usize),
    Trim(usize, bool),
}

/// Gesture baseline and session revision; movement is relative to the
/// original press, not accumulated from previously proposed geometry.
struct Gesture {
    origin: Time,
    original_time: Time,
    revision: u64,
    kind: Drag,
}

/// Cached insertion feasibility tied to the current session revision.
struct BinGesture {
    payload: Arc<BinDrag>,
    revision: u64,
    candidate: Result<(Clip, Span), String>,
}

/// Distinguishes a valid release from cancellation or loss of pointer ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capture {
    Held,
    Released,
    Lost,
}

impl Capture {
    /// A focused owned gesture may continue or commit; all other states cancel.
    fn from_pointer(
        eligible: bool,
        held: bool,
        released: bool,
        owns_drag: bool,
        stopped: bool,
    ) -> Self {
        if !eligible {
            Self::Lost
        } else if released && stopped {
            Self::Released
        } else if held && owns_drag {
            Self::Held
        } else {
            Self::Lost
        }
    }
}

/// UI-only viewport, capture, animation and thumbnail state. Committed
/// clip data belongs to the session's edit model.
pub struct Timeline {
    pub view: View,
    pub animations: bool,
    pub thumbnails: bool,
    pub waveforms: bool,
    menu_clip: Option<(u64, u64)>,
    drag: Option<Gesture>,
    bin: Option<BinGesture>,
    fit_requested: bool,
    last_position: Option<Time>,
    scrolling: bool,
    grab_offset: f32,
    motion: HashMap<usize, Motion>,
    motion_scale: f64,
    motion_revision: u64,
    pub levels: crate::levels::Store,
    thumbnail_store: thumbnails::Store,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            view: View::default(),
            animations: true,
            thumbnails: true,
            waveforms: true,
            menu_clip: None,
            drag: None,
            bin: None,
            fit_requested: false,
            last_position: None,
            scrolling: false,
            grab_offset: 0.,
            motion: HashMap::new(),
            motion_scale: 0.0,
            motion_revision: 0,
            levels: Default::default(),
            thumbnail_store: thumbnails::Store::default(),
        }
    }
}

impl Timeline {
    pub fn shutdown(&mut self) {
        self.levels.shutdown();
        self.thumbnail_store.shutdown();
    }

    /// Drops transient gestures and visual motion without committing edits.
    pub fn cancel(&mut self) {
        self.drag = None;
        self.bin = None;
        self.motion.clear();
    }

    /// Reports locally tracked scrub, trim, move or bin gestures.
    pub fn interacting(&self) -> bool {
        self.drag.is_some() || self.bin.is_some()
    }

    /// Defers fitting until the next layout supplies the viewport width.
    pub fn fit(&mut self) {
        self.fit_requested = true;
    }

    pub fn zoom(&mut self, factor: f64, position: Time, duration: Time) {
        self.view.zoom(
            factor,
            self.view.x(position).clamp(0.0, self.view.width),
            duration,
        );
    }

    /// Determines insertion from exact span centers, or appends in recovery.
    pub fn insertion(&self, s: &Session, time: Time) -> usize {
        if s.spans.is_empty() {
            s.edit.sequence.clips.len()
        } else {
            magnetic::insertion(&s.spans, time)
        }
    }

    /// Uses fixed-width placeholders only when valid timing is unavailable.
    fn hit(&self, s: &Session, x: f64) -> Option<usize> {
        if s.spans.is_empty() {
            let x = x + self.view.scroll;
            let index = (x / MISSING_WIDTH) as usize;
            return (x >= 0.0 && index < s.edit.sequence.clips.len()).then_some(index);
        }
        hit(&s.spans, self.view.time(x))
    }

    /// Chooses ruler scrubbing, edge trimming or body movement at press time.
    fn drag_kind(&self, s: &Session, x: f64, ruler: bool) -> Option<Drag> {
        if ruler {
            return Some(Drag::Scrub);
        }
        let index = self.hit(s, x)?;
        let span = s.spans.get(index)?;
        let left = self.view.x(span.start);
        let right = self.view.x(span.end);
        let edge = handle_width(right - left);
        Some(if x - left <= edge {
            Drag::Trim(index, true)
        } else if right - x <= edge {
            Drag::Trim(index, false)
        } else {
            Drag::Move(index)
        })
    }

    /// Drives pointer capture and one tentative proposal per UI pass, then
    /// renders that proposal without mutating committed geometry until release.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        s: &mut Session,
        player: &Player,
        editing: bool,
        busy: bool,
    ) {
        let labels = if s.edit.sequence.markers.is_empty() {
            0.
        } else {
            MARKER_HEIGHT
        };
        let height = (ui.available_height() - 28.0).max(labels + RULER_HEIGHT + MIN_TRACK_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        let mut ruler = rect;
        ruler.min.y += labels;
        let ruler_y = ruler.top() + RULER_HEIGHT;
        let track = Rect::from_min_max(egui::pos2(rect.left(), ruler_y), rect.right_bottom());
        self.view.width = f64::from(rect.width().max(1.0));
        let duration = s.duration();
        if std::mem::take(&mut self.fit_requested) {
            self.view.fit(duration);
        }
        let placeholder = s.spans.is_empty() && !s.edit.sequence.clips.is_empty();
        let content_width = if placeholder {
            MISSING_WIDTH * s.edit.sequence.clips.len() as f64
        } else {
            duration.seconds() * self.view.scale
        };
        let to_x = |pos: Pos2| f64::from(pos.x - rect.left());
        let primary = PointerButton::Primary;
        let (pointer, held, released, allowed, dt) = ui.input(|input| {
            (
                input.pointer.latest_pos(),
                input.pointer.button_down(primary),
                input.pointer.button_released(primary),
                editing
                    && input.focused
                    && !input.key_pressed(egui::Key::Escape)
                    && !input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::WindowFocused(false) | egui::Event::PointerGone
                        )
                    }),
                f64::from(input.stable_dt).min(0.05),
            )
        });
        let in_track =
            response.contains_pointer() && pointer.is_some_and(|pos| track.contains(pos));
        let eligible = allowed && pointer.is_some();
        let local_capture = Capture::from_pointer(
            eligible,
            held,
            released,
            response.dragged(),
            response.drag_stopped(),
        );
        let payload = egui::DragAndDrop::payload::<BinDrag>(ui.ctx());
        let bin_capture = payload.as_ref().map_or(Capture::Lost, |bin| {
            Capture::from_pointer(
                eligible,
                held,
                released,
                ui.ctx().is_being_dragged(bin.widget),
                ui.ctx().drag_stopped_id() == Some(bin.widget),
            )
        });

        // Escape, focus/pointer loss and revision changes invalidate the
        // gesture baseline. Restore the original clock for a cancelled scrub.
        let cancel_local = local_capture == Capture::Lost
            || self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.revision != s.revision);
        if cancel_local
            && let Some(drag) = self.drag.take()
            && drag.revision == s.revision
            && matches!(drag.kind, Drag::Scrub)
        {
            s.seek(player, drag.original_time, false);
        }
        if bin_capture == Capture::Lost
            || self
                .bin
                .as_ref()
                .is_some_and(|bin| bin.revision != s.revision)
        {
            self.bin = None;
            if payload.is_some() {
                egui::DragAndDrop::clear_payload(ui.ctx());
            }
        // Validate a new bin payload once for the active revision; its
        // insertion slot can then change without reinspection per pointer move.
        } else if in_track
            && self.bin.is_none()
            && let Some(payload) = payload
        {
            let candidate = if placeholder {
                Err(s
                    .timeline_problem()
                    .unwrap_or("Resolve the timeline timing before adding clips")
                    .into())
            } else {
                s.edit.preview_insert(&payload.source, duration)
            };
            self.bin = Some(BinGesture {
                payload,
                revision: s.revision,
                candidate,
            });
        }

        if local_capture == Capture::Held
            && response.drag_started_by(primary)
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            && pos.y <= track.bottom()
            && let Some(kind) = self.drag_kind(s, to_x(pos), pos.y < ruler_y)
        {
            if matches!(kind, Drag::Scrub) {
                s.pause(player);
            }
            self.drag = Some(Gesture {
                origin: self.view.time(to_x(pos)),
                original_time: s.position,
                revision: s.revision,
                kind,
            });
        }

        let bins_dragging = bin_capture != Capture::Lost;
        let active = self.interacting() || bins_dragging;
        let mut manual_scroll = false;
        if !active && let Some(pos) = response.hover_pos() {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zoom != 1.0 && !placeholder {
                manual_scroll = true;
                self.view.zoom(f64::from(zoom), to_x(pos), duration);
            } else if scroll != egui::Vec2::ZERO {
                manual_scroll = true;
                self.view.scroll -= f64::from(if scroll.x != 0.0 { scroll.x } else { scroll.y });
            }
            if pos.y <= track.bottom()
                && matches!(
                    self.drag_kind(s, to_x(pos), pos.y < ruler_y),
                    Some(Drag::Trim(..))
                )
            {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }

        let max_scroll = if placeholder {
            (content_width - self.view.width).max(0.0)
        } else {
            (duration.seconds() * self.view.scale - self.view.width).max(0.0)
        };
        // Allow temporary scroll beyond the old geometry for extensions,
        // but retain the same zoom and original gesture baseline.
        let (min, max) = self.scroll_bounds(s, max_scroll);
        self.view.scroll = self.view.scroll.clamp(min, max);
        if in_track
            && let Some(pos) = pointer
            && (self
                .drag
                .as_ref()
                .is_some_and(|drag| !matches!(drag.kind, Drag::Scrub))
                && local_capture == Capture::Held
                || self.bin.as_ref().is_some_and(|bin| bin.candidate.is_ok())
                    && bin_capture == Capture::Held)
        {
            let scroll = edge_scroll(self.view, to_x(pos), dt, min, max);
            if scroll != self.view.scroll {
                self.view.scroll = scroll;
                if scroll > min && scroll < max {
                    ui.ctx().request_repaint();
                }
            }
        }
        // Follow playback only when the user is not controlling the view.
        if (s.playing || s.reversing())
            && !placeholder
            && !manual_scroll
            && !self.scrolling
            && !active
            && !response.is_pointer_button_down_on()
            && self.last_position.is_none_or(|previous| {
                (0.0..=self.view.width).contains(&self.view.x(previous)) || s.position < previous
            })
        {
            self.view.follow(s.position, duration);
        }
        self.last_position = (s.playing || s.reversing()).then_some(s.position);

        let mut floating = None;
        let mut proposal = Ok(None);
        if let Some(pos) = pointer
            && let Some(drag) = &self.drag
        {
            let time = self.view.time(to_x(pos));
            if matches!(drag.kind, Drag::Scrub) {
                if s.position != time {
                    s.seek(player, time, false);
                }
            } else if in_track {
                proposal = self.propose(s, drag, time, &mut floating).map(Some);
            }
        } else if let Some(pos) = pointer
            && in_track
            && let Some(bin) = &self.bin
        {
            proposal = bin
                .candidate
                .as_ref()
                .map(|(_, span)| {
                    Some(Proposal::Insert {
                        index: self.insertion(s, self.view.time(to_x(pos))),
                        span: *span,
                    })
                })
                .map_err(Clone::clone);
        }
        if active && !matches!(self.drag.as_ref().map(|drag| drag.kind), Some(Drag::Scrub)) {
            ui.ctx().set_cursor_icon(if !in_track || proposal.is_err() {
                CursorIcon::NotAllowed
            } else if matches!(proposal, Ok(Some(Proposal::Insert { .. }))) {
                CursorIcon::Copy
            } else if matches!(proposal, Ok(Some(Proposal::Trim { .. }))) {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::Grabbing
            });
        }
        if let Some(pos) = pointer {
            let preview = if bins_dragging {
                egui::DragAndDrop::payload::<BinDrag>(ui.ctx())
                    .map(|drag| (drag.label.clone(), Some(drag.width)))
            } else if let Ok(Some(Proposal::Move { from, .. })) = proposal
                && s.edit.sequence.grouped(from)
            {
                Some((format!("{} clips", s.edit.sequence.selection_count()), None))
            } else {
                None
            };
            if let Some((label, width)) = preview {
                paint_drag_label(ui, response.id, pos, label, width);
            }
        }
        // A proposal commits only on a valid primary release over the track.
        // Discard the drag state before rebuilding the session revision.
        if (self.drag.is_some() && local_capture == Capture::Released)
            || (self.bin.is_some() && bin_capture == Capture::Released)
        {
            let source = self.bin.take().map(|bin| bin.payload);
            self.drag = None;
            egui::DragAndDrop::clear_payload(ui.ctx());
            if in_track {
                self.commit(s, player, proposal, source.as_deref());
            }
            proposal = Ok(None);
            floating = None;
        } else if eligible
            && !active
            && response.clicked_by(primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let x = to_x(pos);
            if pos.y < ruler_y {
                s.pause(player);
                s.seek(player, self.view.time(x), true);
            } else {
                let index = self.hit(s, x);
                s.bin_active = false;
                if let Some(i) = index {
                    let mods = ui.input(|i| i.modifiers);
                    s.edit
                        .select_index(i, mods.command || mods.ctrl, mods.shift);
                } else {
                    s.edit.select(None);
                }
                if let Some(span) = index.and_then(|i| s.spans.get(i)).copied() {
                    s.pause(player);
                    s.seek(player, span.start, false);
                }
            }
        }

        // Capture the instance at the secondary click, before the pointer
        // moves into the menu or playback scrolls the viewport.
        if response.secondary_clicked() {
            self.menu_clip = pointer
                .filter(|p| eligible && !active && track.contains(*p))
                .and_then(|p| self.hit(s, to_x(p)))
                .map(|index| (s.revision, s.edit.sequence.clips[index].id));
        }
        if let Some((revision, id)) = self.menu_clip
            && revision == s.revision
            && editing
        {
            response.context_menu(|ui| {
                if ui.button("Remove").clicked() {
                    ui.close();
                    s.bin_active = false;
                    if !s.edit.sequence.contains_selection(id) {
                        s.edit.select(Some(id));
                    }
                    let result = s.edit.remove();
                    s.status.clear();
                    s.changed(player, result);
                }
            });
        }

        let proposal_ref = proposal
            .as_ref()
            .map(|value| *value)
            .map_err(String::as_str);
        let paint = ui.painter().with_clip_rect(rect);
        paint.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        paint.hline(
            rect.x_range(),
            ruler_y,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        self.paint_ruler(&paint, ruler, ui.visuals().weak_text_color());
        let track_paint = paint.with_clip_rect(track);
        self.paint_track(
            ui,
            &track_paint,
            s,
            TrackFrame {
                rect: track,
                proposal: proposal_ref,
                floating,
                hover: response.hover_pos(),
                // Avoid competing decoder work during gestures or playback.
                allow_thumbnails: !active && !busy && !s.playing && !s.reversing(),
            },
        );

        // Project validation guarantees increasing marker positions.
        let mut markers = s.edit.sequence.markers.iter().peekable();
        while let Some(marker) = markers.next() {
            let x = rect.left() + self.view.x(marker.position) as f32;
            if rect.x_range().contains(x) {
                let [r, g, b] = marker.color;
                let color = Color32::from_rgb(r, g, b);
                paint.vline(x, rect.y_range(), Stroke::new(1., color));
                let next = markers.peek().map_or(rect.right(), |m| {
                    rect.left() + self.view.x(m.position) as f32
                });
                let bounds = marker_bounds(rect, x, next);
                if !bounds.is_positive() {
                    continue;
                }
                paint.with_clip_rect(bounds).text(
                    bounds.left_top(),
                    egui::Align2::LEFT_TOP,
                    &marker.name,
                    egui::FontId::proportional(12.),
                    color,
                );
            }
        }
        let x = rect.left() + self.view.x(s.position) as f32;
        if rect.x_range().contains(x) {
            let red = PLAYHEAD;
            paint.vline(x, rect.y_range(), Stroke::new(1.5, red));
            paint.rect_filled(
                Rect::from_center_size(egui::pos2(x, rect.top() + 4.0), egui::vec2(8.0, 8.0)),
                1.0,
                red,
            );
        }
        let max = if placeholder {
            max_scroll
        } else {
            (s.duration().seconds() * self.view.scale - self.view.width).max(0.0)
        };
        if !self.interacting() {
            self.view.scroll = self.view.scroll.clamp(0.0, max);
        }
        let (track, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 18.),
            Sense::click_and_drag(),
        );
        let (thumb, indicator) = scroll_geometry(
            track.width(),
            self.view.width,
            max,
            s.position,
            s.duration(),
        );
        let travel = track.width() - thumb;
        let left = |offset: f64| {
            track.left() + travel * (offset / max.max(f64::EPSILON)).clamp(0., 1.) as f32
        };
        let held = !active && max > 0. && travel > 0. && response.is_pointer_button_down_on();
        if held && let Some(pos) = response.interact_pointer_pos() {
            if !self.scrolling {
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                let delta = start.x - left(self.view.scroll);
                self.grab_offset = if (0.0..=thumb).contains(&delta) {
                    delta
                } else {
                    thumb / 2.
                };
            }
            self.view.scroll =
                max * f64::from(((pos.x - track.left() - self.grab_offset) / travel).clamp(0., 1.));
            ui.ctx().request_repaint();
        }
        self.scrolling = held;
        let knob = Rect::from_min_size(
            egui::pos2(left(self.view.scroll), track.top()),
            egui::vec2(thumb, track.height()),
        );
        ui.painter()
            .rect_filled(track, 4., ui.visuals().extreme_bg_color);
        ui.painter()
            .rect_filled(knob.shrink(2.), 3., ui.style().interact(&response).bg_fill);
        ui.painter().vline(
            track.left() + indicator,
            track.y_range(),
            Stroke::new(1.5, PLAYHEAD),
        );
        response.on_hover_text("Scroll timeline");
    }

    /// Extends scroll limits to legal insertion/trim bounds while dragging.
    fn scroll_bounds(&self, s: &Session, max: f64) -> (f64, f64) {
        if let Some(bin) = &self.bin
            && let Ok((_, span)) = &bin.candidate
        {
            let width = (s.duration().seconds() + span.end.seconds()) * self.view.scale;
            return (0.0, max.max(width - self.view.width));
        }
        if let Some(Gesture {
            kind: Drag::Trim(index, left),
            ..
        }) = &self.drag
        {
            let clip = &s.edit.sequence.clips[*index];
            let media = s.edit.sources[&clip.source].media.as_deref().unwrap();
            let span = s.spans[*index];
            if *left {
                let first = media.boundaries[0];
                if let Some(edge) = edit::timeline_at(clip, span, media, first) {
                    return ((edge.seconds() * self.view.scale).min(0.0), max);
                }
            } else if let Some(edge) = edit::timeline_at(clip, span, media, media.end) {
                let width = (s.duration().seconds() + (edge.seconds() - span.end.seconds()))
                    * self.view.scale;
                return (0.0, max.max(width - self.view.width));
            }
        }
        (0.0, max)
    }

    /// Derives an exact tentative edit from committed spans and pointer delta.
    fn propose(
        &self,
        s: &Session,
        drag: &Gesture,
        time: Time,
        floating: &mut Option<(usize, f64)>,
    ) -> Result<Proposal, String> {
        let delta = time
            .checked_sub(drag.origin)
            .ok_or("The time cannot be represented exactly")?;
        match drag.kind {
            Drag::Move(from) => {
                let span = s.spans[from];
                let center = magnetic::midpoint(span)
                    .and_then(|center| center.checked_add(delta))
                    .ok_or("The time cannot be represented exactly")?;
                let to = magnetic::move_target(&s.spans, from, center);
                // A lone floating clip misrepresents a packed group. Show
                // the exact permutation in place with a count at the pointer.
                if !s.edit.sequence.grouped(from) {
                    *floating = Some((from, delta.seconds() * self.view.scale));
                }
                Ok(Proposal::Move { from, to })
            }
            Drag::Trim(index, left) => {
                let clip = &s.edit.sequence.clips[index];
                let media = s.edit.sources[&clip.source].media.as_deref().unwrap();
                magnetic::trim(
                    clip,
                    media,
                    s.spans[index],
                    index,
                    left,
                    delta,
                    s.duration(),
                )
            }
            Drag::Scrub => unreachable!(),
        }
    }

    /// Publishes one validated transaction; no-op and invalid proposals
    /// do not create undo history.
    fn commit(
        &self,
        s: &mut Session,
        player: &Player,
        proposal: Result<Option<Proposal>, String>,
        source: Option<&BinDrag>,
    ) {
        match proposal.and_then(|proposal| match proposal {
            Some(proposal) => {
                proposal.commit(&mut s.edit, source.map(|source| source.source.as_str()))
            }
            None => Ok(false),
        }) {
            Ok(true) => {
                s.status.clear();
                s.changed(player, Ok(()));
            }
            Ok(false) => {}
            Err(error) => s.changed(player, Err(error)),
        }
    }
}

/// Copy the bin row during insertion or display a compact group count.
fn paint_drag_label(ui: &egui::Ui, id: egui::Id, pos: Pos2, label: String, width: Option<f32>) {
    // Paint on the tooltip layer without creating a hit target
    // that could intercept the underlying track's drop.
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let galley = painter.layout_no_wrap(
        label,
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::WHITE,
    );
    let rect = Rect::from_min_size(
        pos + egui::vec2(16., 16.),
        egui::vec2(width.unwrap_or(galley.size().x + 20.), 26.),
    );
    let limit = ui.ctx().content_rect().max - rect.size();
    let rect = Rect::from_min_size(rect.min.min(limit), rect.size());
    painter.rect_filled(rect, 3., Color32::from_rgb(29, 76, 88));
    painter.rect_stroke(
        rect,
        3.,
        Stroke::new(1., Color32::from_rgb(36, 188, 187)),
        egui::StrokeKind::Inside,
    );
    let padding = if width.is_some() {
        source_badge(&painter, rect.left_center() + egui::vec2(11., 0.));
        23.
    } else {
        10.
    };
    painter.with_clip_rect(rect.shrink(3.)).galley(
        rect.left_center() + egui::vec2(padding, -galley.size().y / 2.),
        galley,
        Color32::WHITE,
    );
}

/// Half-open hit testing assigns an exact join to the following clip.
fn hit(spans: &[Span], time: Time) -> Option<usize> {
    if time < Time::ZERO {
        return None;
    }
    let index = spans.partition_point(|span| span.end <= time);
    (index < spans.len()).then_some(index)
}

fn handle_width(width: f64) -> f64 {
    (width * 0.25).clamp(1.0, 10.0)
}

/// Quadratic edge acceleration based on elapsed UI time, clamped to bounds.
fn edge_scroll(view: View, x: f64, dt: f64, min: f64, max: f64) -> f64 {
    let zone = (view.width * 0.2).min(48.0);
    let direction = if x < zone {
        (x - zone) / zone
    } else {
        ((x - (view.width - zone)) / zone).max(0.0)
    };
    (view.scroll + 1050.0 * direction * direction.abs() * dt).clamp(min, max)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_use_exclusive_right_edges() {
        let t = Time::integer;
        let spans = [
            Span {
                start: t(0),
                end: t(2),
                speed: t(1),
            },
            Span {
                start: t(2),
                end: t(5),
                speed: t(1),
            },
        ];
        assert_eq!(hit(&spans, t(-1)), None);
        assert_eq!(hit(&spans, t(1)), Some(0));
        assert_eq!(hit(&spans, t(2)), Some(1));
        assert_eq!(hit(&spans, t(5)), None);
        assert_eq!(hit(&[], t(0)), None);
    }

    #[test]
    fn capture_requires_a_focused_owned_primary_release() {
        assert_eq!(
            Capture::from_pointer(true, true, false, true, false),
            Capture::Held
        );
        assert_eq!(
            Capture::from_pointer(true, false, true, false, true),
            Capture::Released
        );
        assert_eq!(
            Capture::from_pointer(false, false, true, false, true),
            Capture::Lost
        );
        assert_eq!(
            Capture::from_pointer(true, true, false, false, true),
            Capture::Lost
        );
        assert_eq!(
            Capture::from_pointer(true, false, true, false, false),
            Capture::Lost
        );
    }

    #[test]
    fn edge_scroll_changes_pointer_time_without_changing_zoom_or_baseline() {
        let mut view = View {
            scale: 200.0,
            scroll: 300.0,
            width: 500.0,
        };
        let x = 495.0;
        let press = view.time(x);
        assert_eq!(edge_scroll(view, 250.0, 0.02, 0.0, 1000.0), view.scroll);
        view.scroll = edge_scroll(view, x, 0.02, 0.0, 1000.0);
        assert_eq!(view.scale, 200.0);
        assert!(view.time(x) > press);
        assert_eq!(edge_scroll(view, x, 0.05, 0.0, view.scroll), view.scroll);
        assert!(
            edge_scroll(
                View {
                    scroll: 0.0,
                    ..view
                },
                0.0,
                0.02,
                -200.0,
                1000.0
            ) < 0.0
        );
    }
}

#[test]
fn scrollbar_scales_with_visible_fraction_and_independent_clock() {
    for track in [120., 900.] {
        let geometry = |max| scroll_geometry(track, 600., max, Time::ONE, Time::integer(4));
        assert_eq!(geometry(0.), (track, track / 4.));
        assert_eq!(geometry(600.), (track / 2., track / 4.));
        assert_eq!(geometry(1e9), (24., track / 4.));
    }
}

#[test]
fn marker_labels_stop_before_neighbors_ticks_and_viewport_edges() {
    let rect = Rect::from_min_size(egui::pos2(50., 10.), egui::vec2(400., 150.));
    let first = marker_bounds(rect, 60., 100.);
    assert!(first.right() < 100. && first.bottom() <= rect.top() + MARKER_HEIGHT);
    assert!(!marker_bounds(rect, 100., 103.).is_positive());
    assert!(marker_bounds(rect, 103., 600.).right() <= rect.right());
}
