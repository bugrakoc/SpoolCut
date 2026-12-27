//! Framework-independent playback orchestration adapted from the Slint
//! controller. There is one in-flight load and at most one queued successor.

use crate::mpv::{Notice, Player};
use spoolcut::{
    edit::{self, Edit, Span},
    process::Result,
    timing::Time,
};
pub const MISSING_MEDIA: &str = "Relink or remove the missing media from the timeline.";
const CHANGED_MEDIA: &str = "Relink or remove the changed media from the timeline.";

/// Current mpv load, identified by clip instance and playlist entry. A seek
/// arriving before load completion is deferred until the client is ready.
struct Active {
    source: String,
    clip: Option<u64>,
    loaded: bool,
    entry: Option<i64>,
    seek_after_load: Option<Time>,
}

/// Requested source-clock interval and playback ratio; no end denotes
/// unbounded source preview rather than a timeline clip.
struct Load {
    source: String,
    clip: Option<u64>,
    start: Time,
    end: Option<Time>,
    speed: Time,
}

/// Independent native source-preview clock, including retained EOF state.
struct SourceClock {
    id: String,
    duration: Time,
    position: Time,
    ended: bool,
}

impl SourceClock {
    fn finish(&mut self) {
        self.position = self.duration;
        self.ended = true;
    }
}

/// Owns the edit and derived playback state. The player is external; events
/// are drained on the UI thread rather than modifying state in callbacks.
#[derive(Default)]
pub struct Session {
    pub edit: Edit,
    pub position: Time,
    pub playing: bool,
    /// Preview multiplier only. Reverse uses paused seeks from a wall clock anchor.
    shuttle: i8,
    reverse: Option<(std::time::Instant, Time)>,
    reverse_pending: bool,
    pub spans: Vec<Span>,
    /// The bin can retain a preview source while the timeline owns Delete.
    pub bin_active: bool,
    pub selected_source: Option<String>,
    pub status: String,
    pub has_frame: bool,
    pub transitions: u64,
    pub restarts: u64,
    pub dropped: f64,
    pub decoder_dropped: f64,
    pub max_av_sync: f64,
    pub missing_media: bool,
    pub revision: u64,
    recovery_problem: Option<String>,
    source_clock: Option<SourceClock>,
    active: Option<Active>,
    loading: bool,
    queued_load: Option<Load>,
}

impl Session {
    /// Exclusive timeline endpoint from the last validated span.
    pub fn duration(&self) -> Time {
        self.spans.last().map_or(Time::ZERO, |span| span.end)
    }

    /// Reports the source clock in source mode, otherwise the timeline clock.
    pub fn preview_clock(&self) -> (Time, Time) {
        self.source_clock.as_ref().map_or_else(
            || (self.position, self.duration()),
            |clock| (clock.position, clock.duration),
        )
    }

    /// Resolve either preview mode to the absolute source audio clock.
    pub fn audio_position(&self) -> Option<(&edit::Source, f64)> {
        if let Some(clock) = &self.source_clock {
            let source = self.edit.sources.get(&clock.id)?;
            let media = source.media.as_ref()?;
            return Some((
                source,
                clock.position.seconds() + media.base.seconds() * media.start as f64,
            ));
        }
        let (index, _) = self.at(self.position)?;
        let clip = &self.edit.sequence.clips[index];
        let source = self.edit.sources.get(&clip.source)?;
        let media = source.media.as_ref()?;
        let tick = edit::source_ticks_at(clip, self.spans[index], media, self.position)?;
        Some((source, tick.seconds() * media.base.seconds()))
    }

    pub fn can_render(&self) -> bool {
        // Give libmpv its target during the initial load. Waiting for
        // PlaybackRestarted before consuming any render work delays the first
        // picture and cold playback on software GL. The UI still waits for a
        // valid frame before showing it. At a join, retain the old picture
        // while the next file is loading.
        self.active
            .as_ref()
            .is_some_and(|active| !self.has_frame || active.loaded)
            && !self.source_clock.as_ref().is_some_and(|clock| clock.ended)
    }

    /// Keeps an existing picture or an active target through loading changes.
    pub fn keeps_picture(&self) -> bool {
        self.has_frame || self.active.is_some()
    }

    /// Installs another project, resetting playback and the playhead.
    pub fn replace(&mut self, player: &Player, edit: Edit) {
        self.stop(player);
        self.edit = edit;
        self.bin_active = false;
        self.selected_source = self.edit.sources.keys().next().cloned();
        self.position = Time::ZERO;
        self.changed(player, Ok(()));
    }

    /// Handles a committed edit or a rejected transaction. Only a successful
    /// edit rebuilds the timeline; errors may still reveal source changes.
    pub fn changed(&mut self, player: &Player, result: Result<()>) {
        if let Err(error) = result {
            self.refresh_sources(player);
            self.status = error;
            return;
        }
        for source in self.edit.sources.values_mut() {
            source.refresh();
        }
        self.rebuild(player);
    }

    /// Invalidates gesture/layout revisions and derives fresh playable spans.
    /// Unresolved sources or incompatible recovery cuts clear geometry rather
    /// than silently skipping clips.
    fn rebuild(&mut self, player: &Player) {
        if self
            .selected_source
            .as_ref()
            .is_some_and(|id| !self.edit.sources.contains_key(id))
        {
            self.selected_source = None;
            self.bin_active = false;
        }
        if self.edit.sequence.selected.is_some() {
            self.bin_active = false;
        }
        self.revision = self.revision.wrapping_add(1);
        self.stop(player);
        self.recovery_problem = None;
        let message = self.unavailable_timeline_message();
        self.missing_media = message.is_some();
        if let Some(message) = message {
            self.spans.clear();
            self.status = message.into();
            return;
        }
        match self.edit.sequence.spans(&self.edit.sources) {
            Ok(spans) => {
                self.spans = spans;
                if let Some(time) = self.edit.saved_playhead.take() {
                    // Restore even between frames, decoding the nearest picture.
                    self.seek_inner(player, time, false, true);
                } else if self.spans.is_empty() {
                    self.position = Time::ZERO;
                } else {
                    self.seek(player, self.position, false);
                }
            }
            Err(error) => {
                self.spans.clear();
                let problem =
                    format!("Timeline needs repair. Remove or relink the offending clips. {error}");
                self.status = problem.clone();
                self.recovery_problem = Some(problem);
            }
        }
    }

    pub fn unavailable_timeline_message(&self) -> Option<&'static str> {
        let source = self.edit.unavailable_timeline_source()?;
        Some(if source.changed() {
            CHANGED_MEDIA
        } else {
            MISSING_MEDIA
        })
    }

    /// A timeline without valid geometry stays in recovery even when all
    /// of its files are present. Keep the reason visible while it is edited.
    pub fn timeline_problem(&self) -> Option<&str> {
        if self.missing_media {
            self.unavailable_timeline_message()
        } else {
            self.recovery_problem.as_deref()
        }
    }

    /// Refresh cached file state on a timer independent of rendering.
    pub fn refresh_sources(&mut self, player: &Player) {
        for source in self.edit.sources.values_mut() {
            source.refresh();
        }
        self.reconcile_sources(player);
    }

    /// Compare availability with the installed geometry. An edit or
    /// export may already have latched a replacement before this refresh.
    fn reconcile_sources(&mut self, player: &Player) {
        if self.missing_media != self.unavailable_timeline_message().is_some() {
            self.status.clear();
            self.rebuild(player);
        } else if let Some(id) = self
            .active
            .as_ref()
            .map(|active| &active.source)
            .or_else(|| self.source_clock.as_ref().map(|clock| &clock.id))
            && let Err(error) = self.edit.sources[id].cached_media()
        {
            self.stop(player);
            self.status = error;
        }
    }

    /// Recheck a preview target at the operation boundary, including a load
    /// queued while libmpv is still opening the previous source.
    fn check_preview_source(&mut self, player: &Player, id: &str) -> Result<()> {
        let source = self
            .edit
            .sources
            .get_mut(id)
            .ok_or("Unknown preview source")?;
        source.refresh();
        let result = source.cached_media().map(|_| ());
        if result.is_err() {
            self.stop(player);
            self.reconcile_sources(player);
        }
        result
    }

    /// UI eligibility from cached geometry; resume still rechecks live sources.
    pub fn can_play(&self) -> bool {
        !self.missing_media
            && (!self.spans.is_empty()
                || (self.edit.sequence.clips.is_empty()
                    && self.selected_source.as_ref().is_some_and(|id| {
                        self.edit
                            .sources
                            .get(id)
                            .is_some_and(|source| source.cached_media().is_ok())
                    })))
    }

    /// Displays selected cuts in their original source clock, not timeline time.
    pub fn selected_cut(&self) -> Option<(Time, Time)> {
        let clip = self.edit.selected().ok()?;
        let media = self.edit.sources.get(&clip.source)?.cached_media().ok()?;
        Some((
            media.base.checked_mul(Time::integer(clip.start))?,
            media.base.checked_mul(Time::integer(clip.end))?,
        ))
    }

    /// Resolves a timeline position to the containing clip and source PTS.
    /// At an exact join select the following clip; the final end is clamped.
    pub fn at(&self, time: Time) -> Option<(usize, i64)> {
        let index = self
            .spans
            .partition_point(|span| span.end <= time)
            .min(self.spans.len().checked_sub(1)?);
        let clip = &self.edit.sequence.clips[index];
        let media = self.edit.sources.get(&clip.source)?.media.as_ref()?;
        let pts = edit::pts_at(clip, self.spans[index], media, time)?;
        Some((index, pts.clamp(clip.start, clip.end)))
    }

    /// Clip starts are exact project times. Skip the current boundary and
    /// exclude the exclusive project end, which has no retained picture.
    fn adjacent_cut(&self, ahead: bool) -> Option<Time> {
        let index = if ahead {
            self.spans.partition_point(|s| s.start <= self.position)
        } else {
            self.spans
                .partition_point(|s| s.start < self.position)
                .checked_sub(1)?
        };
        self.spans.get(index).map(|s| s.start)
    }

    /// Navigate timeline edits independently of source keyframe spacing.
    pub fn jump_cut(&mut self, player: &Player, ahead: bool) {
        if let Some(target) = self.adjacent_cut(ahead) {
            self.pause(player);
            self.seek(player, target, false);
        }
    }

    /// Moves to the preceding or following verified keyframe in the current mode.
    pub fn jump(&mut self, player: &Player, ahead: bool) {
        if self.reversing() {
            self.pause(player);
        }
        if let Some(id) = self.source_clock.as_ref().map(|clock| clock.id.clone())
            && let Err(error) = self.check_preview_source(player, &id)
        {
            self.status = error;
            return;
        }
        if let Some(clock) = &mut self.source_clock {
            if self.has_frame
                && let Some(media) = self.edit.sources[&clock.id].media.as_ref()
            {
                let index = media.boundaries.partition_point(|&pts| {
                    media.source_clock(pts).is_some_and(|time| {
                        if ahead {
                            time <= clock.position
                        } else {
                            time < clock.position
                        }
                    })
                });
                let index = if ahead {
                    Some(index)
                } else {
                    index.checked_sub(1)
                };
                if let Some(target) = index
                    .and_then(|index| media.boundaries.get(index))
                    .filter(|&&pts| pts < media.end)
                    .and_then(|&pts| media.source_clock(pts))
                {
                    match player.seek(target.seconds()) {
                        Ok(()) => {
                            clock.position = target;
                            clock.ended = false;
                        }
                        Err(error) => self.status = error,
                    }
                }
            }
            return;
        }
        let target = self
            .spans
            .iter()
            .zip(&self.edit.sequence.clips)
            .flat_map(|(&span, clip)| {
                self.edit.sources[&clip.source]
                    .media
                    .iter()
                    .flat_map(move |media| {
                        media
                            .boundaries
                            .iter()
                            .filter(move |pts| (clip.start..clip.end).contains(pts))
                            .filter_map(move |&pts| edit::timeline_at(clip, span, media, pts))
                    })
            })
            .filter(|&time| {
                if ahead {
                    time > self.position
                } else {
                    time < self.position
                }
            });
        if let Some(point) = if ahead { target.min() } else { target.max() } {
            self.seek(player, point, true);
        }
    }

    /// Resolves a timeline seek to a retained frame or safe key boundary.
    /// The exclusive end is not a picture: snap within the selected interval.
    pub fn seek(&mut self, player: &Player, time: Time, keys: bool) {
        self.seek_inner(player, time, keys, false);
    }

    /// Decode the nearest available picture while keeping the exact rational
    /// marker clock, including positions between pictures or at the end.
    pub fn seek_marker(&mut self, player: &Player, time: Time) {
        self.pause(player);
        self.bin_active = false;
        self.seek_inner(player, time, false, true);
    }

    fn seek_inner(&mut self, player: &Player, time: Time, keys: bool, exact: bool) {
        let time = time.clamp(Time::ZERO, self.duration());
        let requested = time;
        let Some((index, pts)) = self.at(time) else {
            self.position = time;
            return;
        };
        let id = self.edit.sequence.clips[index].source.clone();
        if let Err(error) = self.check_preview_source(player, &id) {
            self.status = error;
            return;
        }
        let clip = &self.edit.sequence.clips[index];
        let span = self.spans[index];
        let source = &self.edit.sources[&clip.source];
        let media = source.cached_media().unwrap();
        let points = if keys {
            &media.boundaries
        } else {
            &media.frames
        };
        let first = points.partition_point(|point| *point < clip.start);
        let last = points.partition_point(|point| *point < clip.end);
        let cut = point_near(&points[first..last], pts).unwrap_or(clip.start);
        let (Some(time), Some(start), Some(end)) = (
            edit::timeline_at(clip, span, media, cut),
            media.source_clock(cut),
            media.source_clock(clip.end),
        ) else {
            self.status = "Seek cannot be represented".into();
            return;
        };
        // A repaint can arrive before the reverse clock reaches another
        // picture. Do not restart the decoder for the same paused frame.
        if self.reversing()
            && time == self.position
            && self.has_frame
            && self
                .active
                .as_ref()
                .is_some_and(|a| a.clip == Some(clip.id) && a.loaded)
        {
            self.reverse_pending = false;
            return;
        }
        // Reuse a loaded clip instance; during its load keep only the latest
        // requested seek. A different instance requires a new load interval.
        let result = if self.queued_load.is_none()
            && let Some(active) = &mut self.active
            && active.clip == Some(clip.id)
        {
            if active.loaded {
                player.seek(start.seconds())
            } else {
                active.seek_after_load = Some(start);
                Ok(())
            }
        } else {
            self.load(
                player,
                Load {
                    source: id,
                    clip: Some(clip.id),
                    start,
                    end: Some(end),
                    speed: span.speed,
                },
            )
        };
        if let Err(error) = result {
            self.stop(player);
            self.status = error;
        } else {
            self.source_clock = None;
            self.position = if exact { requested } else { time };
        }
    }

    /// Serializes asynchronous loads; a newer request replaces the single
    /// queued successor instead of growing an unbounded queue.
    fn load(&mut self, player: &Player, request: Load) -> Result<()> {
        if self.loading {
            self.queued_load = Some(request);
            return Ok(());
        }
        self.check_preview_source(player, &request.source)?;
        player.load(
            &self.edit.sources[&request.source].path,
            request.start.seconds(),
            request.end.map(Time::seconds),
            request.speed.seconds() * f64::from(self.shuttle.max(1)),
            !self.playing,
        )?;
        self.active = Some(Active {
            source: request.source,
            clip: request.clip,
            loaded: false,
            entry: None,
            seek_after_load: None,
        });
        self.loading = true;
        Ok(())
    }

    /// Completes the in-flight load or immediately starts its successor.
    /// A superseded result is not installed as the current preview.
    fn finish_load(&mut self, player: &Player, result: Result<()>) -> Result<()> {
        self.loading = false;
        if let Some(next) = self.queued_load.take() {
            return self.load(player, next);
        }
        result?;
        if let Some(id) = self.active.as_ref().map(|active| active.source.clone()) {
            self.check_preview_source(player, &id)?;
        }
        if let Some(active) = &mut self.active {
            active.loaded = true;
            if let Some(time) = active.seek_after_load.take() {
                player.seek(time.seconds())?;
            }
            // A JKL press while loading can supersede the loadfile speed.
            self.apply_speed(player);
            player.pause(!self.playing)
        } else {
            player.command(&["stop"])
        }
    }

    /// Opens the selected source at native speed with its own duration.
    pub fn preview_source(&mut self, player: &Player) -> Result<()> {
        if self.reversing() {
            self.pause(player);
        }
        if self.missing_media
            && let Some(message) = self.unavailable_timeline_message()
        {
            return Err(message.into());
        }
        let id = self
            .selected_source
            .as_ref()
            .ok_or("Select media to preview")?;
        let id = id.clone();
        self.check_preview_source(player, &id)?;
        let duration = self.edit.sources[&id]
            .cached_media()?
            .duration()
            .unwrap_or_default();
        self.load(
            player,
            Load {
                source: id.clone(),
                clip: None,
                start: Time::ZERO,
                end: None,
                speed: Time::ONE,
            },
        )?;
        self.has_frame = false;
        self.source_clock = Some(SourceClock {
            id,
            duration,
            position: Time::ZERO,
            ended: false,
        });
        Ok(())
    }

    /// Pauses or resumes playback after checking all referenced identities.
    /// Restart at zero when resuming an ended timeline or source preview.
    pub fn toggle(&mut self, player: &Player) {
        if self.playing || self.reversing() {
            self.pause(player);
            return;
        }
        if !self.edit.sequence.clips.is_empty() {
            self.edit.refresh_timeline_sources();
            self.reconcile_sources(player);
            if let Some(problem) = self.timeline_problem() {
                self.status = problem.into();
                return;
            }
        }
        if !self.can_play() {
            return;
        }
        if let Some(id) = self.active.as_ref().map(|active| active.source.clone())
            && let Err(error) = self.check_preview_source(player, &id)
        {
            self.status = error;
            return;
        }
        self.playing = true;
        let result = if !self.spans.is_empty() {
            if self
                .active
                .as_ref()
                .is_none_or(|active| active.clip.is_none())
                || self.position >= self.duration()
            {
                let position = if self.position >= self.duration() {
                    Time::ZERO
                } else {
                    self.position
                };
                self.seek(player, position, false);
            }
            if self.playing && !self.loading {
                player.pause(false)
            } else {
                Ok(())
            }
        } else if self.edit.sequence.clips.is_empty() {
            if let Some(clock) = &mut self.source_clock
                && clock.ended
                && self.active.is_some()
            {
                clock.ended = false;
                clock.position = Time::ZERO;
                player.seek(0.0).and_then(|()| player.pause(false))
            } else if self
                .active
                .as_ref()
                .is_some_and(|active| active.clip.is_none())
            {
                player.pause(false)
            } else {
                self.preview_source(player)
            }
        } else {
            Err("Timeline has unresolved sources. Relink or remove them before playback.".into())
        };
        if let Err(error) = result {
            self.playing = false;
            self.status = error;
        }
    }

    /// Signed preview rate for the transport readout.
    pub fn shuttle_rate(&self) -> i8 {
        self.shuttle
    }

    /// A paused decoder still needs repaint ticks during reverse shuttle.
    pub fn reversing(&self) -> bool {
        self.reverse.is_some()
    }

    /// Repeated J/L presses step through 1x, 2x and 4x. Reverse samples
    /// the validated timeline without changing mpv demux direction.
    pub fn shuttle(&mut self, player: &Player, direction: i8) {
        if direction == 0 {
            self.pause(player);
            return;
        }
        if self.spans.is_empty() {
            self.status = "Add a timeline clip for shuttle playback".into();
            return;
        }
        let step = if self.shuttle.signum() == direction {
            (self.shuttle.abs() * 2).min(4)
        } else {
            1
        };
        self.pause(player);
        self.shuttle = direction * step;
        if direction < 0 {
            // Permit mpv to skip decoder preroll during reverse preview.
            // The requested picture still uses an exact absolute seek.
            let _ = player.command(&["set", "hr-seek-framedrop", "yes"]);
            self.reverse = Some((std::time::Instant::now(), self.position));
        } else {
            self.toggle(player);
            self.apply_speed(player);
        }
    }

    /// Combine the preview override with the current span's exact conform rate.
    fn apply_speed(&mut self, player: &Player) {
        if let Some(id) = self.active.as_ref().and_then(|a| a.clip)
            && let Some((_, span)) = self
                .edit
                .sequence
                .clips
                .iter()
                .zip(&self.spans)
                .find(|(c, _)| c.id == id)
            && let Err(e) = player.command(&[
                "set",
                "speed",
                &(span.speed.seconds() * f64::from(self.shuttle.max(1))).to_string(),
            ])
        {
            self.status = e;
        }
    }

    /// Stop shuttling and restore ordinary playback for the active clip.
    pub fn pause(&mut self, player: &Player) {
        if self.reverse.take().is_some() {
            let _ = player.command(&["set", "hr-seek-framedrop", "no"]);
        }
        self.reverse_pending = false;
        let reset = self.shuttle > 1;
        self.shuttle = 0;
        if reset {
            self.apply_speed(player);
        }
        self.playing = false;
        let _ = player.pause(true);
    }

    /// Clears pending successor, picture and source clock. An in-flight
    /// load must finish before its stop command can be issued.
    pub fn stop(&mut self, player: &Player) {
        self.pause(player);
        self.queued_load = None;
        if self.active.take().is_some() && !self.loading {
            let _ = player.command(&["stop"]);
        }
        self.has_frame = false;
        self.source_clock = None;
    }

    /// Drains mpv notifications and optionally samples benchmark counters.
    pub fn tick(&mut self, player: &Player, counters: bool) {
        while let Some(notice) = player.next_event() {
            let result = match notice {
                Notice::Started(entry) => {
                    if let Some(active) = &mut self.active {
                        active.entry = Some(entry);
                    }
                    Ok(())
                }
                Notice::Loaded => self.finish_load(player, Ok(())),
                Notice::LoadError(error) => self.finish_load(player, Err(error)),
                Notice::Restarted => {
                    self.restarts += 1;
                    self.reverse_pending = false;
                    if self.active.as_ref().is_some_and(|active| active.loaded)
                        && self.queued_load.is_none()
                    {
                        self.has_frame = player.number(c"video-params/w").is_some();
                        if !self.has_frame {
                            self.stop(player);
                            self.status =
                                "No active video decoder. Check the bundled libmpv.".into();
                        }
                    }
                    Ok(())
                }
                // Ignore end notices for superseded playlist entries.
                Notice::End(entry) => {
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|active| active.entry == Some(entry))
                    {
                        self.advance(player);
                    }
                    Ok(())
                }
                Notice::Clock(seconds) => {
                    self.update_clock(seconds);
                    Ok(())
                }
                Notice::Eof => {
                    if self.has_frame
                        && self.can_render()
                        && let Some(clock) = &mut self.source_clock
                    {
                        clock.finish();
                        self.playing = false;
                    }
                    Ok(())
                }
                Notice::Error(error) => Err(error),
            };
            if let Err(error) = result {
                tracing::warn!(%error, "playback");
                self.stop(player);
                self.status = error;
            }
        }
        // Wait for a decoded picture before requesting another seek. On
        // slow GOPs the wall clock can advance past intermediate pictures.
        if let Some((start, origin)) = self.reverse
            && !self.reverse_pending
            && !self.loading
        {
            let elapsed = (start.elapsed().as_millis() as i64) * i64::from(self.shuttle.abs());
            let target = origin
                .checked_sub(Time::new(elapsed, 1000).unwrap())
                .unwrap_or_default()
                .max(Time::ZERO);
            self.reverse_pending = true;
            self.seek(player, target, false);
            if target == Time::ZERO {
                self.pause(player);
            }
        }
        if counters && self.playing && self.has_frame && self.can_render() {
            self.dropped = self
                .dropped
                .max(player.number(c"frame-drop-count").unwrap_or(0.0));
            self.decoder_dropped = self
                .decoder_dropped
                .max(player.number(c"decoder-frame-drop-count").unwrap_or(0.0));
            self.max_av_sync = self
                .max_av_sync
                .max(player.number(c"avsync").unwrap_or(0.0).abs());
        }
    }

    /// Converts floating-point mpv source time back to the exact timeline
    /// mapping. Ignore updates during pause or before a load is installed.
    fn update_clock(&mut self, seconds: f64) {
        if !self.playing || self.active.as_ref().is_none_or(|active| !active.loaded) {
            return;
        }
        let time = Time::new((seconds * 1_000_000.0).round() as i64, 1_000_000).unwrap();
        if let Some(clock) = &mut self.source_clock {
            clock.position = time.clamp(Time::ZERO, clock.duration);
        } else if let Some(position) = self.active.as_ref().and_then(|active| {
            let id = active.clip?;
            let index = self
                .edit
                .sequence
                .clips
                .iter()
                .position(|clip| clip.id == id)?;
            let clip = &self.edit.sequence.clips[index];
            let media = self.edit.sources[&clip.source].media.as_ref()?;
            let pts = time
                .checked_div(media.base)?
                .round()
                .checked_add(media.start)?
                .clamp(clip.start, clip.end);
            edit::timeline_at(clip, self.spans[index], media, pts)
        }) {
            self.position = position;
        }
    }

    /// Advances by clip identity to the next span, or holds the final
    /// picture while marking playback stopped at the exclusive endpoint.
    fn advance(&mut self, player: &Player) {
        let active = self.active.take();
        if let Some(clock) = &mut self.source_clock {
            clock.finish();
        }
        if self.playing
            && let Some(id) = active.and_then(|active| active.clip)
            && let Some(index) = self
                .edit
                .sequence
                .clips
                .iter()
                .position(|clip| clip.id == id)
        {
            if let Some(next) = self.spans.get(index + 1) {
                self.transitions += 1;
                self.seek(player, next.start, false);
                return;
            }
            self.position = self.duration();
        }
        self.shuttle = 0;
        self.playing = false;
    }
}

fn point_near(points: &[i64], target: i64) -> Option<i64> {
    let index = points.partition_point(|point| *point < target);
    edit::nearest(
        points
            .get(index.saturating_sub(1)..index.saturating_add(1).min(points.len()))?
            .iter()
            .copied(),
        target,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_skip_current_join_and_exclusive_end() {
        let mut session = Session {
            spans: (0..3)
                .map(|i| Span {
                    start: Time::integer(i),
                    end: Time::integer(i + 1),
                    speed: Time::ONE,
                })
                .collect(),
            ..Default::default()
        };
        assert_eq!(session.adjacent_cut(false), None);
        session.position = Time::ONE;
        assert_eq!(session.adjacent_cut(false), Some(Time::ZERO));
        assert_eq!(session.adjacent_cut(true), Some(Time::integer(2)));
        session.position = Time::new(5, 2).unwrap();
        assert_eq!(session.adjacent_cut(false), Some(Time::integer(2)));
        assert_eq!(session.adjacent_cut(true), None);
    }

    /// Replacement of B must be rejected synchronously while playback is
    /// paused in A, before any timer tick or load of B can observe it.
    #[test]
    fn marker_seek_keeps_exact_time_and_resume_rejects_replaced_nonactive_source() {
        use crate::mpv::PlayerLibrary;
        use spoolcut::{edit::Source, media};
        use std::{
            path::Path,
            sync::{Arc, atomic::AtomicBool},
        };

        let player = PlayerLibrary::load().unwrap().create(true, false).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/media");
        let a = fixtures.join("export-a.mp4");
        let dir = tempfile::tempdir().unwrap();
        let b = dir.path().join("b.mp4");
        let original = dir.path().join("original.mp4");
        std::fs::copy(fixtures.join("export-b.mp4"), &b).unwrap();
        let inspect = |path: &Path| {
            let info = media::inspect(path, &AtomicBool::new(false)).unwrap();
            Source::new(path.to_owned(), Some(Arc::new(info)), None)
        };
        let mut edit = Edit::default();
        let first = edit.import(inspect(&a));
        let second = edit.import(inspect(&b));
        edit.insert(&first, 0).unwrap();
        edit.insert(&second, 1).unwrap();
        let cuts = edit.sequence.clips.clone();
        let mut session = Session::default();
        edit.saved_playhead = Time::new(1001, 30000);
        session.replace(&player, edit);
        assert_eq!(Some(session.position), Time::new(1001, 30000));
        assert_eq!(session.edit.sequence.clips, cuts);
        // Exercise marker navigation on the same native client as playback.
        // The desktop owns one libmpv instance. Avoid concurrent native
        // initialization and DLL teardown across independent test threads.
        let target = Time::new(1001, 3000).unwrap();
        session.seek_marker(&player, target);
        assert_eq!(session.position, target);
        assert_eq!(session.active.as_ref().unwrap().source, first);
        assert!(!session.playing);
        session.toggle(&player);
        assert!(session.playing);
        assert_eq!(session.active.as_ref().unwrap().source, first);
        session.toggle(&player);
        assert!(!session.playing);

        std::fs::rename(&b, &original).unwrap();
        std::fs::copy(a, &b).unwrap();
        assert!(!session.edit.sources[&second].changed());
        session.toggle(&player);
        assert!(!session.playing);
        assert!(session.spans.is_empty());
        assert_eq!(session.timeline_problem(), Some(CHANGED_MEDIA));
        assert!(session.edit.sources[&second].changed());
        assert_eq!(session.edit.sequence.clips, cuts);

        std::fs::remove_file(&b).unwrap();
        std::fs::rename(original, &b).unwrap();
        session.toggle(&player);
        assert!(!session.playing);
        assert!(session.edit.sources[&second].changed());
        let result = session.edit.relink(&second, inspect(&b));
        assert!(result.is_ok());
        session.changed(&player, result);
        session.toggle(&player);
        assert!(session.playing);
        assert_eq!(session.edit.sequence.clips, cuts);

        // Check endpoint clamping last. Replacing an in-flight preview
        // queues its successor until the native client drains the load.
        let mut edit = std::mem::take(&mut session.edit);
        edit.saved_playhead = Some(Time::integer(i64::MAX));
        session.replace(&player, edit);
        assert_eq!(session.position, session.duration());
        assert_eq!(session.edit.sequence.clips, cuts);
    }

    #[test]
    fn preview_primes_initial_load_and_retains_picture_during_join_and_eof() {
        let mut session = Session::default();
        assert!(!session.can_render());
        session.active = Some(Active {
            source: "camera".into(),
            clip: Some(1),
            loaded: false,
            entry: None,
            seek_after_load: None,
        });
        assert!(session.can_render());

        session.has_frame = true;
        assert!(!session.can_render());
        assert!(session.keeps_picture());
        session.active.as_mut().unwrap().loaded = true;
        assert!(session.can_render());

        session.active = None;
        assert!(!session.can_render());
        assert!(session.keeps_picture());
    }

    #[test]
    fn source_preview_endpoint_is_independent_of_timeline_position() {
        let duration = Time::new(1001, 240).unwrap();
        let mut session = Session {
            position: Time::ONE,
            source_clock: Some(SourceClock {
                id: "source".into(),
                duration,
                position: Time::ZERO,
                ended: false,
            }),
            ..Session::default()
        };
        assert_eq!(session.preview_clock(), (Time::ZERO, duration));
        session.source_clock.as_mut().unwrap().finish();
        assert_eq!(session.preview_clock(), (duration, duration));
        assert_eq!(session.position, Time::ONE);
        assert_eq!(session.duration(), Time::ZERO);
    }
}
