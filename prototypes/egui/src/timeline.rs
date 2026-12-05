//! Pixel geometry, hit testing and native pointer gestures. Exact edit
//! commands go through the reusable model when a gesture commits.

use crate::{app::filename, session::Session};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
};
use spoolcut_egui_prototype::{
    edit::{self, Span, View},
    mpv::Player,
    timing::Time,
};

const RULER_HEIGHT: f32 = 27.0;
const CLIP_HEIGHT: f32 = 52.0;
const MISSING_WIDTH: f64 = 125.0;

#[derive(Clone, Copy)]
enum Drag {
    Scrub,
    Move(usize),
    Trim(usize, bool),
}

struct Gesture {
    origin: f64,
    original_time: Time,
    kind: Drag,
}

#[derive(Default)]
pub struct Timeline {
    pub view: View,
    drag: Option<Gesture>,
    fit_requested: bool,
    last_position: Option<Time>,
    scrolling: bool,
}

impl Timeline {
    pub fn cancel(&mut self) {
        self.drag = None;
    }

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

    pub fn insertion(&self, s: &Session, time: Time) -> usize {
        if s.spans.is_empty() {
            return s.edit.sequence.clips.len();
        }
        s.spans.partition_point(|span| {
            span.end
                .checked_sub(span.start)
                .and_then(|duration| duration.checked_div(Time::integer(2)))
                .and_then(|half| span.start.checked_add(half))
                .is_some_and(|mid| mid <= time)
        })
    }

    fn hit(&self, s: &Session, x: f64) -> Option<usize> {
        if s.spans.is_empty() {
            let x = x + self.view.scroll;
            let index = (x / MISSING_WIDTH) as usize;
            return (x >= 0.0 && index < s.edit.sequence.clips.len()).then_some(index);
        }
        hit(&s.spans, self.view.time(x))
    }

    fn drag_kind(&self, s: &Session, x: f64, ruler: bool) -> Option<Drag> {
        if ruler {
            return Some(Drag::Scrub);
        }
        let index = self.hit(s, x)?;
        let span = s.spans.get(index)?;
        let left = self.view.x(span.start);
        let right = self.view.x(span.end);
        let edge = ((right - left) * 0.25).clamp(1.0, 10.0);
        Some(if x - left <= edge {
            Drag::Trim(index, true)
        } else if right - x <= edge {
            Drag::Trim(index, false)
        } else {
            Drag::Move(index)
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, player: &Player) {
        let height = (ui.available_height() - 28.0).clamp(RULER_HEIGHT + CLIP_HEIGHT, 260.0);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        self.view.width = f64::from(rect.width().max(1.0));
        let duration = s.duration();
        if std::mem::take(&mut self.fit_requested) {
            self.view.fit(duration);
        }
        let placeholder = s.spans.is_empty() && !s.edit.sequence.clips.is_empty();
        let clip_count = s.edit.sequence.clips.len();
        let max_scroll = |view: View| {
            let width = if placeholder {
                MISSING_WIDTH * clip_count as f64
            } else {
                duration.seconds() * view.scale
            };
            (width - view.width).max(0.0)
        };
        let to_x = |pos: Pos2| f64::from(pos.x - rect.left());

        let mut manual_scroll = false;
        if let Some(pos) = response.hover_pos() {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zoom != 1.0 && !placeholder {
                manual_scroll = true;
                self.view.zoom(f64::from(zoom), to_x(pos), duration);
            } else if scroll != egui::Vec2::ZERO {
                manual_scroll = true;
                self.view.scroll -= f64::from(if scroll.x != 0.0 { scroll.x } else { scroll.y });
            }
            if matches!(
                self.drag_kind(s, to_x(pos), pos.y < rect.top() + RULER_HEIGHT),
                Some(Drag::Trim(..))
            ) {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }

        self.view.scroll = self.view.scroll.clamp(0.0, max_scroll(self.view));
        if s.playing
            && !placeholder
            && !manual_scroll
            && !self.scrolling
            && !response.is_pointer_button_down_on()
            && self.drag.is_none()
            && self.last_position.is_none_or(|previous| {
                self.view.x(previous) >= 0.0 && self.view.x(previous) <= self.view.width
                    || s.position < previous
            })
        {
            self.view.follow(s.position, duration);
        }
        self.last_position = s.playing.then_some(s.position);
        let paint = ui.painter().with_clip_rect(rect);
        paint.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
        let ruler_y = rect.top() + RULER_HEIGHT;
        paint.hline(
            rect.x_range(),
            ruler_y,
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        self.paint_ruler(&paint, rect, ui.visuals().weak_text_color());

        if s.edit.sequence.clips.is_empty() {
            paint.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Drag media here to add a clip",
                FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            );
        }
        let visible_start = self.view.time(0.0);
        let visible_end = self.view.time(self.view.width);
        let first = if placeholder {
            (self.view.scroll / MISSING_WIDTH) as usize
        } else {
            s.spans.partition_point(|span| span.end <= visible_start)
        };
        let color = ui.visuals().selection.bg_fill;
        for (index, clip) in s.edit.sequence.clips.iter().enumerate().skip(first) {
            let (left, right) = if placeholder {
                (
                    index as f64 * MISSING_WIDTH - self.view.scroll,
                    (index + 1) as f64 * MISSING_WIDTH - self.view.scroll,
                )
            } else {
                let span = s.spans[index];
                (self.view.x(span.start), self.view.x(span.end))
            };
            if left >= self.view.width {
                break;
            }
            let x = rect.left() + left as f32;
            let right = rect.left() + right as f32;
            let clip_rect = Rect::from_min_max(
                egui::pos2(x, ruler_y + 5.0),
                egui::pos2(right, ruler_y + CLIP_HEIGHT),
            );
            let source = &s.edit.sources[&clip.source];
            let missing = !source.path.is_file();
            let selected = s.edit.sequence.selected == Some(clip.id);
            if missing {
                paint_missing(&paint, clip_rect, selected);
            } else {
                paint.rect(
                    clip_rect,
                    3.0,
                    color.gamma_multiply(if selected { 0.8 } else { 0.46 }),
                    Stroke::new(1.0, color),
                    StrokeKind::Inside,
                );
            }
            let visible_clip = clip_rect.intersect(rect);
            if visible_clip.width() > 30.0 {
                let name = filename(&source.path);
                let label = if missing {
                    format!("{name}  [Missing]")
                } else if let Some(span) = s.spans.get(index) {
                    format!("{name}   {:.2}×", span.speed.seconds())
                } else {
                    name
                };
                paint
                    .with_clip_rect(visible_clip.shrink2(egui::vec2(4.0, 0.0)))
                    .text(
                        visible_clip.left_top() + egui::vec2(8.0, 8.0),
                        Align2::LEFT_TOP,
                        label,
                        FontId::proportional(13.0),
                        ui.visuals().text_color(),
                    );
            }
            if let (Some(span), Some(media)) =
                (s.spans.get(index).copied(), source.media.as_deref())
            {
                let low = edit::pts_at(clip, span, media, visible_start)
                    .unwrap_or(clip.start)
                    .max(clip.start);
                let high = edit::pts_at(clip, span, media, visible_end)
                    .unwrap_or(clip.end)
                    .min(clip.end);
                let start = media
                    .boundaries
                    .partition_point(|point| *point < low.saturating_sub(1));
                let mut last = f64::NEG_INFINITY;
                for &pts in media.boundaries[start..]
                    .iter()
                    .take_while(|&&pts| pts <= high.saturating_add(1) && pts < clip.end)
                {
                    if let Some(time) = edit::timeline_at(clip, span, media, pts) {
                        let x = self.view.x(time);
                        if x - last < 3.0 {
                            continue;
                        }
                        last = x;
                        let x = rect.left() + x as f32;
                        paint.vline(
                            x,
                            (clip_rect.bottom() - 12.0)..=(clip_rect.bottom() - 3.0),
                            Stroke::new(1.0, color),
                        );
                    }
                }
            }
        }

        let x = rect.left() + self.view.x(s.position) as f32;
        if rect.x_range().contains(x) {
            let red = Color32::from_rgb(245, 134, 111);
            paint.vline(x, rect.y_range(), Stroke::new(1.5, red));
            paint.rect_filled(
                Rect::from_center_size(egui::pos2(x, rect.top() + 4.0), egui::vec2(8.0, 8.0)),
                1.0,
                red,
            );
        }

        if let Some(payload) = response.dnd_release_payload::<String>() {
            let position = ui
                .input(|i| i.pointer.latest_pos())
                .map_or(duration, |p| self.view.time(to_x(p)));
            let result = s.edit.insert(payload.as_ref(), self.insertion(s, position));
            s.changed(player, result);
        } else if response.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            && let Some(kind) = self.drag_kind(s, to_x(pos), pos.y < ruler_y)
        {
            s.pause(player);
            if let Drag::Trim(index, _) | Drag::Move(index) = kind {
                s.edit.select(Some(s.edit.sequence.clips[index].id));
            }
            self.drag = Some(Gesture {
                origin: to_x(pos),
                original_time: s.position,
                kind,
            });
        }

        if let Some(pos) = response.interact_pointer_pos() {
            let x = to_x(pos);
            if response.dragged()
                && self
                    .drag
                    .as_ref()
                    .is_some_and(|drag| matches!(drag.kind, Drag::Scrub))
            {
                s.seek(player, self.view.time(x), false);
            }
            if response.drag_stopped()
                && let Some(drag) = self.drag.take()
            {
                match drag.kind {
                    Drag::Scrub => s.seek(player, self.view.time(x), false),
                    Drag::Move(index) => {
                        let result = s.edit.reorder(index, self.insertion(s, self.view.time(x)));
                        s.changed(player, result);
                    }
                    Drag::Trim(index, left) => {
                        let clip = &s.edit.sequence.clips[index];
                        let span = s.spans[index];
                        let media = s.edit.sources[&clip.source].media.as_deref().unwrap();
                        let edge = if left { span.start } else { span.end };
                        if let Some(pts) = self
                            .view
                            .time(x)
                            .checked_sub(self.view.time(drag.origin))
                            .and_then(|delta| edge.checked_add(delta))
                            .and_then(|time| edit::pts_at(clip, span, media, time))
                        {
                            let result = s.edit.trim(index, left, pts);
                            s.changed(player, result);
                        }
                    }
                }
            }
            if response.clicked() {
                if pos.y < ruler_y {
                    s.pause(player);
                    s.seek(player, self.view.time(x), true);
                } else {
                    let index = self.hit(s, x);
                    s.edit.select(index.map(|i| s.edit.sequence.clips[i].id));
                    if let Some(span) = index.and_then(|i| s.spans.get(i)).copied() {
                        s.pause(player);
                        s.seek(player, span.start, false);
                    }
                }
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape))
            && let Some(drag) = self.drag.take()
            && matches!(drag.kind, Drag::Scrub)
        {
            s.seek(player, drag.original_time, false);
        }
        let max = max_scroll(self.view);
        self.scrolling = max > 0.0
            && ui
                .add(
                    egui::Slider::new(&mut self.view.scroll, 0.0..=max)
                        .show_value(false)
                        .text("Scroll"),
                )
                .is_pointer_button_down_on();
    }

    fn paint_ruler(&self, paint: &egui::Painter, rect: Rect, color: Color32) {
        let nominal = 78.0 / self.view.scale;
        let order = 10.0_f64.powf(nominal.log10().floor());
        let step = [order, 2.0 * order, 5.0 * order, 10.0 * order]
            .into_iter()
            .find(|s| *s >= nominal)
            .unwrap_or(10.0 * order);
        let mut tick = (self.view.scroll / self.view.scale / step).ceil() * step;
        loop {
            let x = (tick * self.view.scale - self.view.scroll) as f32;
            if x > rect.width() {
                break;
            }
            let x = rect.left() + x;
            paint.vline(
                x,
                (rect.top() + 18.0)..=(rect.top() + RULER_HEIGHT),
                Stroke::new(1.0, color),
            );
            paint.text(
                egui::pos2(x + 3.0, rect.top() + 3.0),
                Align2::LEFT_TOP,
                format!("{:.2}s", tick),
                FontId::monospace(11.0),
                color,
            );
            tick += step;
        }
    }
}

pub fn paint_missing(paint: &egui::Painter, rect: Rect, selected: bool) {
    let fill = Color32::from_rgb(76, 43, 48);
    let border = Color32::from_rgb(190, 121, 124);
    paint.rect_filled(rect, 2.0, fill);
    let width = if selected { 2.0 } else { 1.0 };
    let outline = rect.shrink(width / 2.0);
    // Bound the horizontal segments to the viewport even at extreme zoom.
    let visible = outline.intersect(paint.clip_rect());
    let stroke = Stroke::new(width, border);
    if visible.is_positive() {
        for y in [outline.top(), outline.bottom()] {
            paint.extend(egui::Shape::dashed_line(
                &[
                    egui::pos2(visible.left(), y),
                    egui::pos2(visible.right(), y),
                ],
                stroke,
                4.0,
                3.0,
            ));
        }
        for x in [outline.left(), outline.right()] {
            if visible.x_range().contains(x) {
                paint.extend(egui::Shape::dashed_line(
                    &[
                        egui::pos2(x, visible.top()),
                        egui::pos2(x, visible.bottom()),
                    ],
                    stroke,
                    4.0,
                    3.0,
                ));
            }
        }
    }
}

fn hit(spans: &[Span], time: Time) -> Option<usize> {
    if time < Time::ZERO {
        return None;
    }
    let index = spans.partition_point(|span| span.end <= time);
    (index < spans.len()).then_some(index)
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
}
