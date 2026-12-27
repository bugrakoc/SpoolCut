//! Timeline painting of committed or proposed geometry. Pixel animation and
//! thumbnails are presentation-only; exact cuts stay in the editing model.
use super::{MISSING_WIDTH, RULER_HEIGHT, Timeline, handle_width};
use crate::{
    app::filename,
    magnetic::{Layout, Proposal},
    session::Session,
    thumbnails,
};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind};
use spoolcut::{
    edit::{self, Clip, Span, View},
    media::Media,
    timing::Time,
};
use std::{borrow::Cow, ops::Range};

// rc.1 used a 53-point clip with 21 points for text and 2 for padding.
const THUMB_BOTTOM: f32 = 51.;

const MOTION_SECONDS: f64 = 0.12;

/// Per-pass view of the current proposal, floating clip and hover state.
pub(super) struct TrackFrame<'a> {
    pub rect: Rect,
    pub proposal: Result<Option<Proposal>, &'a str>,
    pub floating: Option<(usize, f64)>,
    pub hover: Option<Pos2>,
    pub allow_thumbnails: bool,
}

/// Interpolated world-space pixel bounds, independent of viewport scroll.
pub(super) struct Motion {
    from: [f64; 2],
    to: [f64; 2],
    started: f64,
}

impl Motion {
    /// Retargets from the current interpolated position to avoid visual jumps.
    fn sample(&mut self, target: [f64; 2], now: f64) -> [f64; 2] {
        let elapsed = ((now - self.started) / MOTION_SECONDS).clamp(0.0, 1.0);
        let amount = 1.0 - (1.0 - elapsed).powi(3);
        let current = std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * amount);
        if self.to != target {
            self.from = current;
            self.to = target;
            self.started = now;
        }
        current
    }
}

struct Tile {
    key: thumbnails::Key,
    rect: Rect,
}

/// Paint data for a visible instance; borrow committed cuts except when a
/// trim proposal needs a temporary copy.
struct Picture<'a> {
    clip: Cow<'a, Clip>,
    span: Option<Span>,
    bounds: Rect,
    offset: f64,
    floating: bool,
    marks: Vec<f64>,
    tiles: Range<usize>,
}

/// Paint the same glyph in both views. The bundled font does not include
/// a filled diamond, so this must not depend on system fallback fonts.
pub fn source_badge(paint: &egui::Painter, center: Pos2) {
    let x = egui::vec2(5., 0.);
    let y = egui::vec2(0., 5.);
    paint.add(egui::Shape::convex_polygon(
        vec![center - y, center + x, center + y, center - x],
        Color32::from_rgb(36, 188, 187),
        Stroke::NONE,
    ));
}

impl Timeline {
    /// Builds only visible or still-animating pictures from the lazy layout.
    /// Recovery uses fixed-width placeholders without inventing timestamps.
    pub(super) fn paint_track(
        &mut self,
        ui: &egui::Ui,
        paint: &egui::Painter,
        s: &Session,
        frame: TrackFrame<'_>,
    ) {
        let TrackFrame {
            rect: track,
            proposal,
            floating,
            hover,
            allow_thumbnails,
        } = frame;
        let proposal_value = proposal.ok().flatten();
        // Disjoint moves need a permutation: each survivor can shift by
        // a different duration. Reuse the exact commit order and animate by ID.
        let group = if let Some(Proposal::Move { from, to }) = proposal_value
            && from != to
            && s.edit.sequence.grouped(from)
        {
            let order = s
                .edit
                .sequence
                .move_order(from, to + usize::from(to > from));
            let mut inverse = vec![0; order.len()];
            let mut spans = Vec::with_capacity(order.len());
            let mut start = Time::ZERO;
            for (slot, &i) in order.iter().enumerate() {
                inverse[i] = slot;
                let span = s.spans[i];
                let Some(end) = span
                    .end
                    .checked_sub(span.start)
                    .and_then(|d| start.checked_add(d))
                else {
                    return;
                };
                spans.push(Span {
                    start,
                    end,
                    speed: span.speed,
                });
                start = end;
            }
            Some((order, inverse, spans))
        } else {
            None
        };
        let layout = if let Some((_, _, spans)) = &group {
            Layout {
                baseline: spans,
                proposal: None,
            }
        } else {
            Layout {
                baseline: &s.spans,
                proposal: proposal_value,
            }
        };
        let slot_of = |i: usize| {
            group
                .as_ref()
                .map_or_else(|| layout.slot_of(i), |(_, inverse, _)| inverse[i])
        };
        let placeholder = s.spans.is_empty() && !s.edit.sequence.clips.is_empty();
        if layout.len() == 0 && !placeholder {
            paint.text(
                track.center(),
                Align2::CENTER_CENTER,
                "Drag media here to add a clip",
                FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            );
        }
        // Binary-search visible spans with a small overscan margin; do not
        // rebuild visual data for every clip on a long timeline.
        let (first, end) = if placeholder {
            let last = ((self.view.scroll + self.view.width) / MISSING_WIDTH).ceil() as usize;
            (
                (self.view.scroll / MISSING_WIDTH) as usize,
                last.min(s.edit.sequence.clips.len()),
            )
        } else {
            let first = layout.first_visible(self.view.time(-100.0));
            let last = layout.first_visible(self.view.time(self.view.width + 100.0));
            (first, (last + 1).min(layout.len()))
        };
        let now = ui.input(|input| input.time);
        // A zoom or sequence revision invalidates stored pixel coordinates.
        if !self.animations
            || self.motion_scale != self.view.scale
            || self.motion_revision != s.revision
        {
            self.motion.clear();
        }
        self.motion_scale = self.view.scale;
        self.motion_revision = s.revision;
        let mut prior = std::mem::take(&mut self.motion);
        let mut slots: Vec<_> = (first..end).collect();
        if self.animations && proposal_value.is_some() && !placeholder {
            // Retain outgoing clips even when a large insertion puts their
            // destination past the viewport.
            let baseline = Layout {
                baseline: &s.spans,
                proposal: None,
            };
            let first = baseline.first_visible(self.view.time(-100.0));
            let last = baseline.first_visible(self.view.time(self.view.width + 100.0));
            slots.extend((first..(last + 1).min(baseline.len())).map(slot_of));
        }
        slots.extend(prior.keys().map(|&index| slot_of(index)));
        slots.sort_unstable();
        slots.dedup();
        let mut pictures = Vec::new();
        let mut gap = None;
        for slot in slots {
            let (index, span, world) = if placeholder {
                (
                    Some(slot),
                    None,
                    [
                        slot as f64 * MISSING_WIDTH,
                        (slot + 1) as f64 * MISSING_WIDTH,
                    ],
                )
            } else if let Some((index, span)) = layout.slot(slot) {
                (
                    index.map(|i| group.as_ref().map_or(i, |(order, _, _)| order[i])),
                    Some(span),
                    world_bounds(self.view, span),
                )
            } else {
                continue;
            };
            // Reserve the proposed destination slot; draw the dragged clip
            // separately at the floating pointer-relative position.
            let is_gap = index.is_none() || floating.is_some_and(|(drag, _)| Some(drag) == index);
            if is_gap {
                gap = Some(clip_rect(track, self.view, world));
                continue;
            }
            let index = index.unwrap();
            // Only the proposed trim changes the temporary displayed cuts.
            let mut clip = Cow::Borrowed(&s.edit.sequence.clips[index]);
            let trimming = if let Some(Proposal::Trim {
                index: active,
                left,
                point,
                ..
            }) = proposal_value
                && active == index
            {
                if left {
                    clip.to_mut().start = point;
                } else {
                    clip.to_mut().end = point;
                }
                true
            } else {
                false
            };
            let base = s
                .spans
                .get(index)
                .map_or(world, |&span| world_bounds(self.view, span));
            let animated =
                if self.animations && !trimming && !placeholder && world[1] - world[0] >= 1.0 {
                    let mut motion = prior.remove(&index).unwrap_or(Motion {
                        from: base,
                        to: base,
                        started: now,
                    });
                    let animated = motion.sample(world, now);
                    let on_screen = |edges: [f64; 2]| {
                        edges[1] >= self.view.scroll - 100.0
                            && edges[0] <= self.view.scroll + self.view.width + 100.0
                    };
                    let moving = animated != world && (on_screen(animated) || on_screen(world));
                    if moving {
                        ui.ctx().request_repaint();
                    }
                    if moving || (world != base && (on_screen(world) || on_screen(base))) {
                        self.motion.insert(index, motion);
                    }
                    animated
                } else {
                    world
                };
            let bounds = clip_rect(track, self.view, animated);
            if bounds.intersect(track).width() >= 0.75 {
                pictures.push(Picture {
                    clip,
                    span,
                    bounds,
                    offset: animated[0] - world[0],
                    floating: false,
                    marks: Vec::new(),
                    tiles: 0..0,
                });
            }
        }
        if let Some((index, offset)) = floating {
            let span = s.spans[index];
            let world = world_bounds(self.view, span).map(|x| x + offset);
            pictures.push(Picture {
                clip: Cow::Borrowed(&s.edit.sequence.clips[index]),
                span: Some(span),
                bounds: clip_rect(track, self.view, world),
                offset,
                floating: true,
                marks: Vec::new(),
                tiles: 0..0,
            });
        }
        // Decide once for the whole viewport, including adjacent clips.
        // Stop collecting immediately on dense material at low zoom.
        let mut previous = None;
        for picture in &mut pictures {
            let Some(span) = picture.span else { continue };
            let Ok(media) = s.edit.sources[&picture.clip.source].cached_media() else {
                continue;
            };
            let mut view = self.view;
            view.scroll -= picture.offset;
            if !collect_marks(
                boundary_marks(&picture.clip, span, media, view),
                &mut previous,
                &mut picture.marks,
            ) {
                for picture in &mut pictures {
                    picture.marks.clear();
                }
                break;
            }
        }
        let mut tiles = Vec::new();
        if self.thumbnails {
            for picture in &mut pictures {
                let start = tiles.len();
                self.tiles(s, track, picture, &mut tiles);
                picture.tiles = start..tiles.len();
                if tiles.len() >= thumbnails::VISIBLE_LIMIT {
                    break;
                }
            }
        }
        let visible: Vec<_> = tiles.iter().map(|tile| tile.key.clone()).collect();
        self.thumbnail_store.update(
            ui.ctx(),
            &visible,
            self.thumbnails,
            self.thumbnails && allow_thumbnails,
        );
        let accent = ui.visuals().selection.bg_fill;
        if let Some(gap) = gap {
            paint.rect(
                gap,
                3.0,
                accent.gamma_multiply(0.18),
                Stroke::new(1.5, accent),
                StrokeKind::Inside,
            );
        }
        for picture in &pictures {
            self.paint_picture(ui, paint, s, picture, hover, &tiles[picture.tiles.clone()]);
        }
        if let Some(gap) = gap {
            paint.vline(
                gap.left(),
                (track.top() + 2.0)..=gap.bottom(),
                Stroke::new(2.0, accent),
            );
        }
        if let Some(Proposal::Trim {
            index,
            left,
            point,
            span,
            guide,
            ..
        }) = proposal_value
        {
            let clip = &s.edit.sequence.clips[index];
            let media = s.edit.sources[&clip.source].media.as_deref().unwrap();
            let edge = if left { span.start } else { span.end };
            let x = track.left() + self.view.x(edge) as f32;
            let guide_x = track.left() + self.view.x(guide) as f32;
            let snap = Color32::from_rgb(109, 211, 170);
            paint.vline(x, track.top()..=track.bottom(), Stroke::new(2.0, snap));
            if left && (guide_x - x).abs() > 2.0 {
                paint.vline(
                    guide_x,
                    track.top()..=track.bottom(),
                    Stroke::new(1.0, snap),
                );
            }
            let start = if left { point } else { clip.start };
            let end = if left { clip.end } else { point };
            if let (Some(start), Some(end), Some(length)) = (
                media.base.checked_mul(Time::integer(start)),
                media.base.checked_mul(Time::integer(end)),
                span.end.checked_sub(span.start),
            ) {
                feedback(
                    ui,
                    paint,
                    track,
                    &format!(
                        "In {:.3} s   Out {:.3} s   Duration {:.3} s",
                        start.seconds(),
                        end.seconds(),
                        length.seconds()
                    ),
                    snap,
                );
            }
        }
        if let Err(reason) = proposal {
            let warning = ui.visuals().error_fg_color;
            paint.rect_stroke(
                track.shrink(1.0),
                3.0,
                Stroke::new(1.5, warning),
                StrokeKind::Inside,
            );
            feedback(ui, paint, track, reason, warning);
        }
    }

    /// Samples only visible tiles and caps total requests across pictures.
    /// The animation offset changes position but not the sample's source PTS.
    fn tiles(&self, s: &Session, track: Rect, picture: &Picture<'_>, out: &mut Vec<Tile>) {
        let Picture {
            ref clip,
            span: Some(span),
            bounds,
            offset,
            ..
        } = *picture
        else {
            return;
        };
        let source = &s.edit.sources[&clip.source];
        let Ok(media) = source.cached_media() else {
            return;
        };
        if bounds.width() < 36.0 || !bounds.intersects(track) {
            return;
        }
        let Some(thumbnail_source) = thumbnails::Source::new(&source.path, media) else {
            return;
        };
        let Some(length) = span.end.checked_sub(span.start) else {
            return;
        };
        let pixels = length.seconds() * self.view.scale;
        let count = (pixels / thumbnails::TILE_WIDTH).ceil() as usize;
        let width = pixels / count as f64;
        let left = self.view.x(span.start) + offset;
        let first = (-left / width).floor().max(0.0) as usize;
        let last = ((self.view.width - left) / width).ceil() as usize;
        for tile in (first..last.min(count)).take(thumbnails::VISIBLE_LIMIT - out.len()) {
            if let Some(pts) = thumbnails::sample(media, clip, span, tile, count) {
                let rect = Rect::from_min_max(
                    egui::pos2(
                        track.left() + (left + tile as f64 * width) as f32,
                        bounds.top() + 21.0,
                    ),
                    egui::pos2(
                        track.left() + (left + (tile + 1) as f64 * width) as f32,
                        bounds.top() + THUMB_BOTTOM,
                    ),
                );
                out.push(Tile {
                    key: thumbnails::Key {
                        source: thumbnail_source.clone(),
                        pts,
                    },
                    rect,
                });
            }
        }
    }

    fn paint_picture(
        &mut self,
        ui: &egui::Ui,
        paint: &egui::Painter,
        s: &Session,
        picture: &Picture<'_>,
        hover: Option<Pos2>,
        tiles: &[Tile],
    ) {
        let Picture {
            ref clip,
            span,
            bounds,
            offset,
            floating,
            ..
        } = *picture;
        let visible = bounds.intersect(paint.clip_rect());
        if !visible.is_positive() {
            return;
        }
        let source = &s.edit.sources[&clip.source];
        let unavailable = source.missing() || source.changed();
        let selected = s.edit.sequence.contains_selection(clip.id) || floating;
        let hovered = hover.is_some_and(|pos| bounds.contains(pos));
        let color = ui.visuals().selection.bg_fill;
        if unavailable {
            paint_missing(paint, bounds, selected);
        } else {
            let emphasis = |state, part| {
                if self.animations {
                    ui.ctx().animate_bool_with_time(
                        ui.scope_id().with(("timeline", clip.id, part)),
                        state,
                        MOTION_SECONDS as f32,
                    )
                } else {
                    f32::from(state)
                }
            };
            let focus = emphasis(selected, "selected");
            let over = emphasis(hovered, "hovered");
            paint.rect(
                bounds,
                3.0,
                color.gamma_multiply(0.42 + 0.36 * focus + 0.15 * over),
                Stroke::new(1.0 + focus, color),
                StrokeKind::Inside,
            );
        }
        let clipped = paint.with_clip_rect(visible);
        if !unavailable && self.thumbnails {
            let strip = Rect::from_min_max(
                bounds.left_top() + egui::vec2(1.0, 21.0),
                bounds.right_top() + egui::vec2(-1.0, THUMB_BOTTOM),
            );
            for tile in tiles.iter().filter(|tile| tile.rect.intersects(visible)) {
                let tile_paint = clipped
                    .with_clip_rect(strip.intersect(tile.rect.shrink2(egui::vec2(0.5, 0.0))));
                tile_paint.rect_filled(tile.rect, 0.0, color.gamma_multiply(0.25));
                if let Some(texture) = self.thumbnail_store.texture(&tile.key) {
                    let size = tile.rect.size();
                    let width = size.x.min(size.y * 128.0 / 72.0);
                    let image = Rect::from_center_size(
                        tile.rect.center(),
                        egui::vec2(width, width * 72.0 / 128.0),
                    );
                    tile_paint.image(
                        texture.id(),
                        image,
                        Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        }
        if self.waveforms
            && !unavailable
            && let Some(span) = span
            && let Some(media) = source.media.as_ref()
            && media.audio_channels().is_some()
        {
            let strip = Rect::from_min_max(
                egui::pos2(
                    visible.left(),
                    bounds.top()
                        + if self.thumbnails {
                            THUMB_BOTTOM + 2.
                        } else {
                            21.
                        },
                ),
                egui::pos2(visible.right(), bounds.bottom() - 2.),
            );
            let y = strip.center().y;
            clipped.rect_filled(strip, 0., Color32::from_black_alpha(165));
            // Use world-space doubles even when a zoomed clip is much
            // wider than the viewport. The cut clock includes CFR retiming.
            let left = self.view.x(span.start) + offset;
            let at = |x: i32| {
                let seconds =
                    (f64::from(x) - f64::from(paint.clip_rect().left()) - left) / self.view.scale;
                waveform_time(clip, span, media, seconds)
            };
            let first = visible.left().floor() as i32;
            let mut from = at(first);
            for x in first..visible.right().ceil() as i32 {
                let to = at(x + 1);
                if let (Some(start), Some(end)) = (from, to)
                    && let Some([l, r]) = self.levels.range(ui.ctx(), source, start, end)
                {
                    let h = (strip.height() * 0.5 - 1.) * l.max(r).min(1.).sqrt();
                    clipped.vline(
                        x as f32 + 0.5,
                        y - h..=y + h,
                        Stroke::new(1., Color32::from_rgb(101, 153, 139)),
                    );
                }
                from = to;
            }
        }
        let linked = s.bin_active && s.selected_source.as_ref() == Some(&clip.source);
        if linked {
            clipped.rect_filled(
                visible,
                2.,
                Color32::from_rgba_unmultiplied(36, 188, 187, 42),
            );
            clipped.rect_stroke(
                visible,
                2.,
                Stroke::new(2., Color32::from_rgb(36, 188, 187)),
                egui::StrokeKind::Inside,
            );
        }
        if visible.width() > 30.0 {
            let name = filename(&source.path);
            let label = if source.changed() {
                format!("{name}  [Changed]")
            } else if unavailable {
                format!("{name}  [Missing]")
            } else {
                name
            };
            let text = clipped.with_clip_rect(visible.shrink2(egui::vec2(4.0, 0.0)));
            let mut pos = visible.left_top() + egui::vec2(12.0, 4.0);
            let font = FontId::proportional(13.);
            let normal = ui.visuals().text_color();
            if let Some(span) = span {
                let changed = span.speed != Time::ONE;
                let tint = if !changed {
                    normal
                } else if ui.visuals().dark_mode {
                    Color32::from_rgb(255, 226, 122)
                } else {
                    Color32::from_rgb(100, 38, 0)
                };
                let speed = text.layout_no_wrap(
                    format!("{:.2}x", span.speed.seconds()),
                    font.clone(),
                    tint,
                );
                // egui's default proportional family has no bold face.
                // Overstrike just the speed, keeping filename weight unchanged.
                if changed {
                    text.galley(pos + egui::vec2(0.65, 0.), speed.clone(), tint);
                }
                let width = speed.size().x;
                text.galley(pos, speed, tint);
                pos.x += width + 5.;
            }
            if linked {
                source_badge(&text, pos + egui::vec2(5., 7.));
                pos.x += 14.;
            }
            text.text(pos, Align2::LEFT_TOP, label, font, normal);
        }
        if span.is_some() && source.cached_media().is_ok() {
            for &x in &picture.marks {
                let x = paint.clip_rect().left() + x as f32;
                // A translucent light line over a dark keyline stays legible
                // over peaks and thumbnails without hiding the waveform.
                let range = (bounds.top() + 21.)..=(bounds.bottom() - 3.);
                clipped.vline(
                    x,
                    range.clone(),
                    Stroke::new(3., Color32::from_black_alpha(95)),
                );
                clipped.vline(x, range, Stroke::new(1., Color32::from_white_alpha(150)));
            }
            if bounds.width() >= 14.0 {
                let width = handle_width(f64::from(bounds.width())) as f32;
                let tint = if selected || hovered {
                    Color32::WHITE
                } else {
                    Color32::LIGHT_GRAY
                };
                for x in [bounds.left() + width / 2., bounds.right() - width / 2.] {
                    let rail = Rect::from_center_size(
                        egui::pos2(x, bounds.center().y),
                        egui::vec2(width, bounds.height() - 2.),
                    );
                    clipped.rect_filled(rail, 2., Color32::from_black_alpha(180));
                    let grip = bounds.height() * 0.24;
                    clipped.vline(
                        x,
                        bounds.center().y - grip..=bounds.center().y + grip,
                        Stroke::new(2., tint),
                    );
                }
            }
        }
    }
    pub(super) fn paint_ruler(&self, paint: &egui::Painter, rect: Rect, color: Color32) {
        for (x, hundredths) in ruler_ticks(self.view, rect.width()) {
            let x = rect.left() + x;
            paint.vline(
                x,
                (rect.top() + 18.0)..=(rect.top() + RULER_HEIGHT),
                Stroke::new(1.0, color),
            );
            paint.text(
                egui::pos2(x + 3.0, rect.top() + 3.0),
                Align2::LEFT_TOP,
                spoolcut::timing::elapsed(hundredths),
                FontId::monospace(11.0),
                color,
            );
        }
    }
}

/// Choose a 1/2/5 interval wide enough for hour labels. Step in integer
/// hundredths so floating-point accumulation cannot move a rollover.
fn ruler_ticks(view: View, width: f32) -> impl Iterator<Item = (f32, u64)> {
    let nominal = (9600. / view.scale).max(1.);
    let order = 10_f64.powf(nominal.log10().floor());
    let step = [order, 2. * order, 5. * order, 10. * order]
        .into_iter()
        .find(|s| *s >= nominal)
        .unwrap_or(10. * order) as u64;
    let first = (view.scroll / view.scale * 100. / step as f64).floor() as u64;
    (first..)
        .map_while(move |index| {
            let ticks = index.checked_mul(step)?;
            let x = (ticks as f64 / 100. * view.scale - view.scroll) as f32;
            (x <= width).then_some((x, ticks))
        })
        .filter(|(x, _)| *x >= 0.)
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

/// Map visible pixel edges through the same rational clock as seeking.
/// Clamp to exact cuts before rounding interior offsets to microseconds.
fn waveform_time(clip: &Clip, span: Span, media: &Media, seconds: f64) -> Option<f64> {
    let tick = if seconds <= 0. {
        Time::integer(clip.start)
    } else if seconds >= span.end.checked_sub(span.start)?.seconds() {
        Time::integer(clip.end)
    } else {
        let offset = Time::new((seconds * 1_000_000.).round() as i64, 1_000_000)?;
        edit::source_ticks_at(clip, span, media, span.start.checked_add(offset)?)?
            .clamp(Time::integer(clip.start), Time::integer(clip.end))
    };
    Some(tick.seconds() * media.base.seconds())
}

/// Converts a span into unscrolled world pixel bounds.
fn world_bounds(view: View, span: Span) -> [f64; 2] {
    [
        span.start.seconds() * view.scale,
        span.end.seconds() * view.scale,
    ]
}

fn clip_rect(track: Rect, view: View, world: [f64; 2]) -> Rect {
    Rect::from_min_max(
        egui::pos2(
            track.left() + (world[0] - view.scroll) as f32,
            track.top() + 5.0,
        ),
        egui::pos2(
            track.left() + (world[1] - view.scroll) as f32,
            track.bottom() - 2.,
        ),
    )
}

/// A three-point keyline needs a clear gap before the next marker.
/// Keep the last position across clip joins to catch short trailing GOPs.
fn collect_marks(
    points: impl Iterator<Item = f64>,
    previous: &mut Option<f64>,
    marks: &mut Vec<f64>,
) -> bool {
    for x in points {
        if previous.is_some_and(|last| x - last < 6.) {
            return false;
        }
        marks.push(x);
        *previous = Some(x);
    }
    true
}

/// Map every visible verified cut through the exact retimed timeline clock.
fn boundary_marks(clip: &Clip, span: Span, media: &Media, view: View) -> impl Iterator<Item = f64> {
    let low = edit::pts_at(clip, span, media, view.time(0.0)).unwrap_or(clip.start);
    let mut index = media
        .boundaries
        .partition_point(|&pts| pts < low.saturating_sub(1).max(clip.start));
    std::iter::from_fn(move || {
        loop {
            let pts = *media.boundaries.get(index)?;
            if pts >= clip.end {
                return None;
            }
            index += 1;
            let x = view.x(edit::timeline_at(clip, span, media, pts)?);
            if x < 0.0 {
                continue;
            }
            if x >= view.width {
                return None;
            }
            return Some(x);
        }
    })
}
fn feedback(ui: &egui::Ui, paint: &egui::Painter, track: Rect, message: &str, color: Color32) {
    let font = FontId::proportional(13.0);
    let galley = paint.layout(message.into(), font, color, (track.width() - 20.0).max(1.0));
    let pos = track.left_bottom() + egui::vec2(9.0, -galley.size().y - 5.0);
    paint.rect_filled(
        Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(5.0, 3.0)),
        3.0,
        ui.visuals().extreme_bg_color,
    );
    paint.galley(pos, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// Exercise the paint path itself: both selected instances and displaced
    /// survivors should animate toward the commit permutation without editing.
    #[test]
    fn hour_ticks_at_different_zooms() {
        for scale in [1., 100., 8000.] {
            let view = View {
                scale,
                scroll: 360000. * scale - 200.,
                width: 500.,
            };
            let ticks: Vec<_> = ruler_ticks(view, 500.).collect();
            assert!(ticks.contains(&(200., 36000000)));
            assert!(ticks.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 95.9));
        }
    }

    #[test]
    fn group_preview_animates_and_cancels() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media/export-a.mp4");
        let media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        let mut s = Session::default();
        let id = s
            .edit
            .import(edit::Source::new(path, Some(media.into()), None));
        for i in 0..4 {
            s.edit.insert(&id, i).unwrap();
        }
        s.spans = s.edit.sequence.spans(&s.edit.sources).unwrap();
        let original = s.edit.sequence.clips.clone();
        for second in [1, 2] {
            s.edit.select_index(second, false, false);
            s.edit.select_index(0, true, false);
            let mut timeline = Timeline {
                thumbnails: false,
                waveforms: false,
                view: View {
                    scroll: 0.,
                    width: 900.,
                    scale: 800. / s.duration().seconds(),
                },
                ..Default::default()
            };
            egui::__run_test_ui(|ui| {
                timeline.paint_track(
                    ui,
                    ui.painter(),
                    &s,
                    TrackFrame {
                        rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 90.)),
                        proposal: Ok(Some(Proposal::Move { from: 0, to: 3 })),
                        floating: None,
                        hover: None,
                        allow_thumbnails: false,
                    },
                );
            });
            let order = s.edit.sequence.move_order(0, 4);
            for (slot, index) in order.into_iter().enumerate() {
                let motion = &timeline.motion[&index];
                assert_eq!(motion.to, world_bounds(timeline.view, s.spans[slot]));
                assert_ne!(motion.to, motion.from);
            }
            timeline.cancel();
            assert!(timeline.motion.is_empty());
            assert_eq!(s.edit.sequence.clips, original);
        }
    }

    #[test]
    fn boundary_marks_map_exact_cut_ticks_at_retimed_speed_and_limit_density() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media/export-a.mp4");
        let mut media = spoolcut::media::inspect(&path, &AtomicBool::new(false)).unwrap();
        media.boundaries = vec![4000, 12000, 12001, 24000, 48000, 72000];
        media.cfr = false;
        let clip = Clip {
            id: 1,
            source: "camera".into(),
            start: 4000,
            end: 48000,
        };
        let span = Span {
            start: Time::integer(2),
            end: Time::new(35, 12).unwrap(),
            speed: Time::integer(2),
        };
        let view = View {
            scale: 240.0,
            scroll: 500.0,
            width: 120.0,
        };
        // An interior pixel of this 2x trimmed clip must map to source
        // time, independent of its nonzero position on the timeline.
        for (offset, tick) in [(-1., 4000.), (0.25, 16000.), (1., 48000.)] {
            let seconds = waveform_time(&clip, span, &media, offset).unwrap();
            assert!((seconds - tick / 24000.).abs() < 1e-9);
        }
        let marks: Vec<_> = boundary_marks(&clip, span, &media, view).collect();
        let expected = [12000, 12001, 24000]
            .map(|pts| view.x(edit::timeline_at(&clip, span, &media, pts).unwrap()));
        assert_eq!(marks, expected);
        assert!(!collect_marks(marks.into_iter(), &mut None, &mut vec![]));
        for (scale, readable) in [(5., false), (6., true), (50., true), (3., false)] {
            let mut previous = Some(0.);
            assert_eq!(
                collect_marks([scale, 3. * scale].into_iter(), &mut previous, &mut vec![]),
                readable
            );
        }
    }
}
