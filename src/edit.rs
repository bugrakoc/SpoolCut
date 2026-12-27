//! Exact clip intervals, timeline clocks and transactional edit history.

use crate::{media::Media, process::Result, timing::Time};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const RANGE_ERROR: &str = "The time cannot be represented exactly";
const HISTORY_LIMIT: usize = 100;

/// Source path and inspection state shared by all clip instances of that ID.
/// A replacement latch is shared even across cloned inspection snapshots.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub media: Option<Arc<Media>>,
    pub problem: Option<String>,
    pub(crate) prior_clock: Option<(Time, Option<Time>)>,
    missing: bool,
    /// Copies of one inspection (including export snapshots) share any
    /// observed replacement. A newly inspected relink has its own latch.
    changed: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileState {
    Present,
    Missing,
    Changed,
}

impl Source {
    /// Creates a source record from fresh inspection results or an error.
    pub fn new(path: PathBuf, media: Option<Arc<Media>>, problem: Option<String>) -> Self {
        let missing = media.is_none() && !path.is_file();
        Self {
            path,
            media,
            problem,
            prior_clock: None,
            missing,
            changed: Arc::default(),
        }
    }

    /// Clones share a replacement latch, even for missing media without
    /// decoded metadata. Relinking always installs a fresh inspection.
    pub fn same_inspection(&self, other: &Source) -> bool {
        Arc::ptr_eq(&self.changed, &other.changed)
    }

    /// Observe and latch a replacement at any operation boundary.
    fn file_state(&self) -> FileState {
        if self.changed() {
            return FileState::Changed;
        }
        if !self.path.is_file() {
            return FileState::Missing;
        }
        if self
            .media
            .as_ref()
            .is_some_and(|media| media.check_source(&self.path).is_err())
        {
            self.mark_changed();
            return FileState::Changed;
        }
        self.cached_state(false)
    }

    fn cached_state(&self, missing: bool) -> FileState {
        if self.changed() {
            FileState::Changed
        } else if missing {
            FileState::Missing
        } else {
            FileState::Present
        }
    }

    /// Keep a confirmed replacement unavailable until explicit relink.
    pub(crate) fn mark_changed(&self) {
        self.changed.store(true, Ordering::Relaxed);
    }

    fn media_at(&self, state: FileState) -> Result<&Media> {
        match state {
            FileState::Missing => Err(format!("Missing media: {}", self.path.display())),
            FileState::Changed => Err(format!(
                "Source changed or was replaced. Relink {}",
                self.path.display()
            )),
            FileState::Present => self.media.as_deref().ok_or_else(|| {
                self.problem
                    .clone()
                    .unwrap_or_else(|| "Media unavailable".into())
            }),
        }
    }

    /// Check the current file before an operation uses inspection data.
    pub fn available(&self) -> Result<&Media> {
        self.media_at(self.file_state())
    }

    /// Use the last known file state for painting and geometry.
    pub fn cached_media(&self) -> Result<&Media> {
        self.media_at(self.cached_state(self.missing))
    }

    /// Reports cached absence, excluding sources already latched as changed.
    pub fn missing(&self) -> bool {
        self.cached_state(self.missing) == FileState::Missing
    }

    /// Reports whether a replacement has been observed since inspection.
    pub fn changed(&self) -> bool {
        self.changed.load(Ordering::Relaxed)
    }

    /// Updates cached absence and observes replacements at a filesystem boundary.
    pub fn refresh(&mut self) {
        self.missing = self.file_state() == FileState::Missing;
    }

    /// Preserve the units of saved cuts when a replaced source reopens
    /// without an inspection of the original file.
    pub(crate) fn known_clock(&self) -> Option<(Time, Option<Time>)> {
        self.media
            .as_ref()
            .map(|media| (media.base, media.nominal))
            .or(self.prior_clock)
    }
}

/// Independent instance of a source with a stable clip ID and half-open
/// source-tick interval [start, end). Reordering does not rewrite its cuts.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub id: u64,
    pub source: String,
    pub start: i64,
    pub end: i64,
}

/// Project cue stored in rational seconds. Explicit FPS changes preserve its frame coordinate.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub name: String,
    pub color: [u8; 3],
    #[serde(with = "marker_time")]
    pub position: Time,
}

/// Use a rational string to avoid rounding positions in JSON readers.
mod marker_time {
    use super::Time;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(time: &Time, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&time.to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Time, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Ordered single-track sequence and its rate assignment, selection and
/// recovery state. History snapshots store this rather than media payloads.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Sequence {
    pub clips: Vec<Clip>,
    pub manual_rate: Option<Time>,
    pub automatic_rate: Option<Time>,
    pub selected: Option<u64>,
    /// Additional selected IDs. The primary ID anchors range selection.
    others: HashSet<u64>,
    pub markers: Vec<Marker>,
    pub(crate) legacy_speeds: Option<BTreeMap<u64, u16>>,
    /// Recovery documents and history can hold still-invalid cuts while
    /// the user removes offending clips. Geometry always validates afresh.
    pub(crate) recovering: bool,
}

/// Derived half-open timeline interval in seconds and exact playback ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: Time,
    pub end: Time,
    pub speed: Time,
}

/// Enforces the rational rate representation accepted by the editing model.
pub(crate) fn validate_rate(rate: Time) -> Result<()> {
    let (num, den) = rate.parts();
    if rate <= Time::ZERO
        || rate > Time::integer(240)
        || num > i64::from(i32::MAX)
        || den > i64::from(i32::MAX)
    {
        return Err("Timeline FPS must be positive and at most 240, with a 32-bit rational".into());
    }
    Ok(())
}

impl Sequence {
    /// Test membership without depending on mutable timeline indices.
    pub fn contains_selection(&self, id: u64) -> bool {
        self.selected == Some(id) || self.others.contains(&id)
    }

    /// Count the primary clip and any additional selected instances.
    pub fn selection_count(&self) -> usize {
        usize::from(self.selected.is_some()) + self.others.len()
    }

    /// Shared by drag preview and commit. The original insertion boundary
    /// counts only surviving clips after extracting the selected group.
    pub fn move_order(&self, from: usize, insertion: usize) -> Vec<usize> {
        let group = self
            .clips
            .get(from)
            .is_some_and(|c| self.contains_selection(c.id));
        let (moving, mut rest): (Vec<_>, Vec<_>) = (0..self.clips.len())
            .partition(|&i| i == from || group && self.contains_selection(self.clips[i].id));
        let slot = rest.partition_point(|i| *i < insertion);
        rest.splice(slot..slot, moving);
        rest
    }

    /// Single-clip gestures retain their lazy layout.
    pub fn grouped(&self, index: usize) -> bool {
        !self.others.is_empty()
            && self
                .clips
                .get(index)
                .is_some_and(|c| self.contains_selection(c.id))
    }

    /// Keep chapter ordering unambiguous even after loading external JSON.
    pub fn validate_markers(&self) -> Result<()> {
        if self
            .markers
            .iter()
            .any(|m| m.position < Time::ZERO || m.name.trim().is_empty())
            || self
                .markers
                .windows(2)
                .any(|w| w[0].position >= w[1].position)
        {
            return Err("Expected named markers at distinct increasing non-negative times".into());
        }
        Ok(())
    }

    /// Migrates old per-clip speed percentages only if every effective rate
    /// agrees. Otherwise migration would silently change playback speed.
    pub(crate) fn migrate(&mut self, sources: &BTreeMap<String, Source>) -> Result<()> {
        let Some(speeds) = &self.legacy_speeds else {
            return Ok(());
        };
        let mut inferred = None;
        for clip in &self.clips {
            let media = sources[&clip.source].available()?;
            let speed = Time::new(i64::from(speeds[&clip.id]), 100).unwrap();
            let effective = media
                .nominal
                .and_then(|rate| rate.checked_mul(speed))
                .ok_or("Source nominal FPS is ambiguous for a legacy clip")?;
            validate_rate(effective)?;
            if inferred.is_some_and(|rate| rate != effective) {
                return Err(
                    "Legacy clips cannot share a timeline rate without changing playback speed"
                        .into(),
                );
            }
            inferred = Some(effective);
        }
        self.automatic_rate = inferred;
        self.legacy_speeds = None;
        Ok(())
    }

    /// Manual rate wins over the latched automatic rate. Unmigrated legacy
    /// sequences cannot yet supply a single timeline rate.
    pub fn rate(&self, sources: &BTreeMap<String, Source>) -> Option<Time> {
        if self.legacy_speeds.is_some() {
            return None;
        }
        self.manual_rate.or(self.automatic_rate).or_else(|| {
            sources
                .get(&self.clips.first()?.source)?
                .media
                .as_ref()?
                .nominal
        })
    }

    /// Derives the playback ratio needed to match source and timeline rates.
    pub fn speed(&self, sources: &BTreeMap<String, Source>, media: &Media) -> Result<Time> {
        let rate = self.rate(sources).ok_or("Timeline rate unavailable")?;
        Self::speed_at_rate(rate, media)
    }

    /// Rejects unsupported ratios and known codec timing
    /// restrictions before deriving geometry or accepting an edit.
    fn speed_at_rate(rate: Time, media: &Media) -> Result<Time> {
        let speed = rate
            .checked_div(media.nominal.ok_or("Source nominal FPS is ambiguous")?)
            .ok_or(RANGE_ERROR)?;
        if !(Time::new(2, 5).unwrap()..=Time::integer(2)).contains(&speed) {
            return Err("Playback ratio is outside the validated 0.4× to 2× range".into());
        }
        if speed != Time::ONE
            && let Some(reason) = media
                .details
                .as_ref()
                .and_then(|details| details.retime_problem.as_ref())
        {
            return Err(reason.clone());
        }
        Ok(speed)
    }

    /// Derives contiguous timeline spans from source cuts, validating source
    /// compatibility and each selected interval using cached inspection data.
    /// This is not a fresh filesystem identity check.
    pub fn spans(&self, sources: &BTreeMap<String, Source>) -> Result<Vec<Span>> {
        let mut cursor = Time::ZERO;
        let mut reference = None;
        let mut checked = HashSet::new();
        self.clips
            .iter()
            .map(|clip| {
                let media = sources
                    .get(&clip.source)
                    .ok_or("Unknown clip source")?
                    .cached_media()?;
                if checked.insert(&clip.source) {
                    if let Some(reference) = reference {
                        crate::media::compatible(reference, media)?;
                    } else {
                        reference = Some(media);
                    }
                }
                let speed = self.speed(sources, media)?;
                let duration = validated_duration(clip, media, speed)?;
                let end = cursor.checked_add(duration).ok_or(RANGE_ERROR)?;
                let span = Span {
                    start: cursor,
                    end,
                    speed,
                };
                cursor = end;
                Ok(span)
            })
            .collect()
    }

    /// Validate referenced identities once each at commit time. Geometry and
    /// interval validation reuse inspection data without touching the filesystem.
    fn check_sources(&self, sources: &BTreeMap<String, Source>) -> Result<()> {
        let mut checked = HashSet::new();
        for clip in &self.clips {
            if checked.insert(&clip.source) {
                sources
                    .get(&clip.source)
                    .ok_or("Unknown clip source")?
                    .available()?;
            }
        }
        Ok(())
    }

    /// Validate whichever intervals can be resolved while keeping missing
    /// sources and their exact cuts available for later relinking or removal.
    pub(crate) fn resolve(&mut self, sources: &BTreeMap<String, Source>) -> Result<()> {
        if self
            .clips
            .iter()
            .all(|clip| sources[&clip.source].cached_media().is_ok())
        {
            self.migrate(sources)?;
            self.spans(sources)?;
            self.recovering = false;
        } else {
            for clip in &self.clips {
                if let Ok(media) = sources[&clip.source].cached_media() {
                    self.validate_resolved_clip(clip, media, sources)?;
                }
            }
            self.recovering = true;
        }
        Ok(())
    }

    /// During partial recovery compare all known streams too. A third,
    /// still-missing source must not mask a mismatch between replacements.
    fn resolve_replacements(&mut self, sources: &BTreeMap<String, Source>) -> Result<()> {
        self.resolve(sources)?;
        if self.recovering {
            let mut reference = None;
            let mut checked = HashSet::new();
            for clip in &self.clips {
                if checked.insert(&clip.source)
                    && let Ok(media) = sources[&clip.source].cached_media()
                {
                    if let Some(first) = reference {
                        crate::media::compatible(first, media)?;
                    } else {
                        reference = Some(media);
                    }
                }
            }
        }
        Ok(())
    }

    fn validate_resolved_clip(
        &self,
        clip: &Clip,
        media: &Media,
        sources: &BTreeMap<String, Source>,
    ) -> Result<()> {
        // In recovery a legacy clip can be validated at its own effective
        // rate without requiring all other clips to be available for migration.
        let rate = if let Some(speeds) = &self.legacy_speeds {
            media.nominal.and_then(|nominal| {
                nominal.checked_mul(Time::new(i64::from(speeds[&clip.id]), 100)?)
            })
        } else {
            self.rate(sources)
        };
        if let Some(rate) = rate {
            let speed = Self::speed_at_rate(rate, media)?;
            validated_duration(clip, media, speed)?;
        } else {
            validate_cut(clip, media)?;
        }
        Ok(())
    }
}

/// Only removals change bin membership in history. Independent imports
/// and explicit relinks must survive ordinary timeline undo.
#[derive(Clone)]
struct History {
    action: &'static str,
    sequence: Sequence,
    removed: Option<(String, Source)>,
}

/// Editing model owning the source bin, current sequence and bounded undo
/// history. Media inspection is shared rather than duplicated per snapshot.
#[derive(Default)]
pub struct Edit {
    /// Exact timeline cursor carried by project snapshots, outside undo history.
    pub saved_playhead: Option<Time>,
    pub sources: BTreeMap<String, Source>,
    pub sequence: Sequence,
    pub clipboard: Option<Vec<Clip>>,
    past: Vec<History>,
    future: Vec<History>,
    next_id: u64,
}

impl Edit {
    /// Refresh each referenced file once before starting timeline playback.
    pub fn refresh_timeline_sources(&mut self) {
        let mut checked = HashSet::new();
        for clip in &self.sequence.clips {
            if checked.insert(&clip.source)
                && let Some(source) = self.sources.get_mut(&clip.source)
            {
                source.refresh();
            }
        }
    }

    /// Report a missing or replaced timeline source from the last refresh.
    pub fn unavailable_timeline_source(&self) -> Option<&Source> {
        self.sequence.clips.iter().find_map(|clip| {
            let source = self.sources.get(&clip.source)?;
            (source.missing() || source.changed()).then_some(source)
        })
    }

    /// Allocates an identity from the common session-local ID counter.
    pub fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Reuses an existing bin ID for the same path instead of replacing its
    /// inspection implicitly. Explicit relinking is a separate operation.
    pub fn import(&mut self, source: Source) -> String {
        if let Some((id, _)) = self
            .sources
            .iter()
            .find(|(_, item)| item.path == source.path)
        {
            return id.clone();
        }
        let mut id = format!("source-{}", self.id());
        while self.sources.contains_key(&id)
            || self.past.iter().any(|entry| {
                entry
                    .removed
                    .as_ref()
                    .is_some_and(|(removed, _)| removed == &id)
            })
        {
            id = format!("source-{}", self.id());
        }
        self.sources.insert(id.clone(), source);
        id
    }

    /// Keeps selection tied to an existing clip ID, not its mutable position.
    pub fn select(&mut self, id: Option<u64>) {
        self.sequence.others.clear();
        self.sequence.selected =
            id.filter(|id| self.sequence.clips.iter().any(|clip| clip.id == *id));
    }

    /// Shift extends from a fixed anchor. Toggle removes or adds one ID.
    pub fn select_index(&mut self, index: usize, toggle: bool, range: bool) {
        let seq = &mut self.sequence;
        let Some(id) = seq.clips.get(index).map(|c| c.id) else {
            return;
        };
        if range && let Some(anchor) = seq.clips.iter().position(|c| Some(c.id) == seq.selected) {
            if !toggle {
                seq.others.clear();
            }
            seq.others.extend(
                seq.clips[anchor.min(index)..=anchor.max(index)]
                    .iter()
                    .map(|c| c.id)
                    .filter(|i| Some(*i) != seq.selected),
            );
        } else if toggle {
            if seq.selected == Some(id) {
                seq.selected = seq
                    .clips
                    .iter()
                    .find(|c| seq.others.contains(&c.id))
                    .map(|c| c.id);
                if let Some(new) = seq.selected {
                    seq.others.remove(&new);
                }
            } else if !seq.others.remove(&id)
                && let Some(old) = seq.selected.replace(id)
            {
                seq.others.insert(old);
            }
        } else {
            self.select(Some(id))
        }
    }

    /// Marker edits do not require playable media or alter any source cuts.
    pub fn set_markers(&mut self, mut markers: Vec<Marker>) -> Result<()> {
        markers.sort_by_key(|m| m.position);
        let mut next = self.sequence.clone();
        next.markers = markers;
        next.validate_markers()?;
        if next.markers != self.sequence.markers {
            self.finish(next, "Edit markers");
        }
        Ok(())
    }

    /// Snapshot in timeline order regardless of selection order.
    fn group(&self) -> Result<Vec<Clip>> {
        self.selected()?;
        Ok(self
            .sequence
            .clips
            .iter()
            .filter(|c| self.sequence.contains_selection(c.id))
            .cloned()
            .collect())
    }

    /// Resolves the selected instance or reports that selection is required.
    pub fn selected(&self) -> Result<&Clip> {
        self.sequence
            .clips
            .iter()
            .find(|clip| Some(clip.id) == self.sequence.selected)
            .ok_or("Select a clip first".into())
    }

    /// Publish a validated (or deliberately recoverable) snapshot as one undo
    /// step. Only a committed edit discards redo history.
    fn finish(&mut self, next: Sequence, action: &'static str) {
        if self.past.len() == HISTORY_LIMIT {
            self.past.remove(0);
        }
        self.past.push(History {
            action,
            sequence: std::mem::replace(&mut self.sequence, next),
            removed: None,
        });
        self.future.clear();
    }

    /// Checks live source identities and validates complete candidate spans
    /// before publishing. A rejected candidate leaves sequence/history intact.
    fn commit(&mut self, mut next: Sequence, action: &'static str) -> Result<()> {
        next.check_sources(&self.sources)?;
        next.spans(&self.sources)?;
        next.recovering = false;
        self.finish(next, action);
        Ok(())
    }

    /// Inserts a new full-source instance after validating the candidate edit.
    pub fn insert(&mut self, source: &str, index: usize) -> Result<()> {
        let (clip, _) = self.preview_insert(source, Time::ZERO)?;
        self.insert_clip(clip, index)
    }

    fn full_clip(&self, source: &str, live: bool) -> Result<(Clip, &Media)> {
        let media = self.sources.get(source).ok_or("Select a source")?;
        let media = if live {
            media.available()?
        } else {
            media.cached_media()?
        };
        let start = *media.boundaries.first().ok_or("Source has no safe cut")?;
        let end = media.end;
        let clip = Clip {
            id: 0,
            source: source.into(),
            start,
            end,
        };
        Ok((clip, media))
    }

    /// Check a full-source insertion without allocating a clip ID or changing
    /// the sequence. The committed insertion still validates the whole edit.
    pub fn preview_insert(&self, source: &str, duration: Time) -> Result<(Clip, Span)> {
        self.check_insert(source, duration, true)
    }

    /// Paint-time equivalent of preview_insert using the periodically refreshed
    /// identities. Committing an edit always rechecks the actual files.
    pub fn bin_speed(&self, source: &str, duration: Time) -> Result<Time> {
        self.check_insert(source, duration, false)
            .map(|(_, span)| span.speed)
    }

    fn check_insert(&self, source: &str, duration: Time, live: bool) -> Result<(Clip, Span)> {
        let (clip, media) = self.full_clip(source, live)?;
        if self.sequence.legacy_speeds.is_some() {
            return Err(
                "Relink the original sources before adding clips to a legacy project".into(),
            );
        }
        if let Some(first) = self.sequence.clips.first() {
            let reference = &self.sources[&first.source];
            let reference = if live {
                reference.available()?
            } else {
                reference.cached_media()?
            };
            crate::media::compatible(reference, media)?;
        }
        let rate = self
            .sequence
            .manual_rate
            .or_else(|| {
                if self.sequence.clips.is_empty() {
                    media.nominal
                } else {
                    self.sequence.rate(&self.sources)
                }
            })
            .ok_or("Timeline rate unavailable")?;
        let speed = Sequence::speed_at_rate(rate, media)?;
        let end = validated_duration(&clip, media, speed)?;
        duration.checked_add(end).ok_or(RANGE_ERROR)?;
        Ok((
            clip,
            Span {
                start: Time::ZERO,
                end,
                speed,
            },
        ))
    }

    // Reserve the next ID in the candidate, advancing the counter only after
    // commit succeeds. The first clip also establishes the automatic rate.
    fn insert_clip(&mut self, clip: Clip, index: usize) -> Result<()> {
        self.insert_group(vec![clip], index, "Insert")
    }

    /// Allocate fresh IDs only once the entire candidate can commit.
    fn insert_group(
        &mut self,
        mut clips: Vec<Clip>,
        index: usize,
        action: &'static str,
    ) -> Result<()> {
        let mut next = self.sequence.clone();
        if next.legacy_speeds.is_some() {
            return Err(
                "Relink the original sources before adding clips to a legacy project".into(),
            );
        }
        let mut id = self.next_id;
        if clips.is_empty() {
            return Err("Clip clipboard is empty".into());
        }
        next.others.clear();
        for (i, clip) in clips.iter_mut().enumerate() {
            let media = self
                .sources
                .get(&clip.source)
                .ok_or("Unknown clip source")?
                .available()?;
            id = id.checked_add(1).ok_or("No more clip IDs available")?;
            clip.id = id;
            if i == 0 {
                next.selected = Some(id);
                if next.clips.is_empty() {
                    next.automatic_rate = media.nominal;
                }
            } else {
                next.others.insert(id);
            }
        }
        let slot = index.min(next.clips.len());
        next.clips.splice(slot..slot, clips);
        self.commit(next, action)?;
        self.next_id = id;
        Ok(())
    }

    /// Place copies immediately after the last selected clip, preserving the clipboard.
    pub fn duplicate(&mut self) -> Result<()> {
        let clips = self.group()?;
        let slot = self
            .sequence
            .clips
            .iter()
            .rposition(|c| self.sequence.contains_selection(c.id))
            .unwrap()
            + 1;
        self.insert_group(clips, slot, "Duplicate")
    }

    /// Copies source cuts to the internal clip clipboard without editing.
    pub fn copy(&mut self) -> Result<()> {
        self.clipboard = Some(self.group()?);
        Ok(())
    }

    /// Removes the selected group before updating the clipboard; a failed
    /// removal must not overwrite the previous clipboard contents.
    pub fn cut(&mut self) -> Result<()> {
        let clip = self.group()?;
        self.remove_selected(true)?;
        self.clipboard = Some(clip);
        Ok(())
    }

    /// Removes the selected clips, including from a recoverable sequence.
    pub fn remove(&mut self) -> Result<()> {
        self.remove_selected(false)
    }

    /// Validate the remainder before committing a deletion. In recovery,
    /// keep invalid remainders editable so any offending clip can be removed.
    /// A cut still fails if a fully available legacy remainder cannot migrate.
    fn remove_selected(&mut self, cut: bool) -> Result<()> {
        self.selected()?;
        let mut next = self.sequence.clone();
        next.clips
            .retain(|clip| !self.sequence.contains_selection(clip.id));
        if let Some(speeds) = &mut next.legacy_speeds {
            speeds.retain(|id, _| !self.sequence.contains_selection(*id));
        }
        next.selected = None;
        next.others.clear();
        self.finish_removal(next, cut)
    }

    /// Count instances by stable bin identity, including unresolved cuts.
    pub fn instances(&self, source: &str) -> usize {
        self.sequence
            .clips
            .iter()
            .filter(|c| c.source == source)
            .count()
    }

    /// Commit only the approved set size. Validate the entire remainder
    /// before touching bin membership, history or the clipboard.
    pub fn remove_source(&mut self, source: &str, expected: usize) -> Result<()> {
        if !self.sources.contains_key(source) || self.instances(source) != expected {
            return Err("Media changed. Review the removal again.".into());
        }
        let mut next = self.sequence.clone();
        next.clips.retain(|clip| {
            if clip.source != source {
                return true;
            }
            if let Some(speeds) = &mut next.legacy_speeds {
                speeds.remove(&clip.id);
            }
            next.others.remove(&clip.id);
            if next.selected == Some(clip.id) {
                next.selected = None;
            }
            false
        });
        if next.selected.is_none() {
            next.others.clear();
        }
        if expected == 0 {
            self.finish(next, "Remove source");
        } else {
            self.finish_removal(next, false)?;
        }
        self.past.last_mut().unwrap().removed = self.detach(source);
        Ok(())
    }

    /// Only detach project records. No filesystem operation is involved.
    fn detach(&mut self, source: &str) -> Option<(String, Source)> {
        if self
            .clipboard
            .as_ref()
            .is_some_and(|clips| clips.iter().any(|clip| clip.source == source))
        {
            self.clipboard = None;
        }
        self.sources.remove_entry(source)
    }

    /// Apply the same recovery and rate rules to single and bulk removal.
    fn finish_removal(&mut self, mut next: Sequence, cut: bool) -> Result<()> {
        if next.clips.is_empty() {
            next.automatic_rate = None;
        }
        let remainder = match next.check_sources(&self.sources) {
            Ok(()) => {
                let migration = next.migrate(&self.sources);
                if cut && let Err(error) = migration {
                    return Err(error);
                }
                migration.and_then(|()| next.spans(&self.sources).map(|_| ()))
            }
            Err(error) => Err(error),
        };
        next.recovering = if let Err(error) = remainder {
            if !self.sequence.recovering
                && self.sequence.check_sources(&self.sources).is_ok()
                && self.sequence.spans(&self.sources).is_ok()
            {
                return Err(error);
            }
            true
        } else {
            false
        };
        self.finish(next, if cut { "Cut" } else { "Delete" });
        Ok(())
    }

    /// Inserts copied intervals in timeline order with fresh IDs.
    pub fn paste(&mut self, index: usize) -> Result<()> {
        let clip = self.clipboard.clone().ok_or("Clip clipboard is empty")?;
        self.insert_group(clip, index, "Paste")
    }

    /// Moves an instance or selected group to a pre-removal insertion slot.
    pub fn reorder(&mut self, index: usize, insertion: usize) -> Result<()> {
        let mut next = self.sequence.clone();
        if index >= next.clips.len() {
            return Err("Clip no longer exists".into());
        }
        let moving = next.clips[index].id;
        if !next.contains_selection(moving) {
            next.selected = Some(moving);
            next.others.clear();
        }
        let rest: Vec<_> = next
            .move_order(index, insertion)
            .into_iter()
            .map(|i| next.clips[i].clone())
            .collect();
        if rest != next.clips {
            next.clips = rest;
            self.commit(next, "Move")?;
        }
        Ok(())
    }

    /// Converts a requested source tick to a timeline offset and validates
    /// the snapped trim through the same logic used by gesture previews.
    pub fn trim(&mut self, index: usize, left: bool, target: i64) -> Result<()> {
        let clip = self
            .sequence
            .clips
            .get(index)
            .ok_or("Clip no longer exists")?;
        let media = self.sources[&clip.source].available()?;
        let speed = self.sequence.speed(&self.sources, media)?;
        let target = media
            .timeline_offset(clip.start, target, speed)
            .ok_or(RANGE_ERROR)?;
        let (trimmed, _) = trim_at(clip, media, speed, left, target)?;
        if *clip != trimmed {
            let mut next = self.sequence.clone();
            next.others.clear();
            next.selected = Some(clip.id);
            next.clips[index] = trimmed;
            self.commit(next, "Trim")?;
        }
        Ok(())
    }

    /// Splits only at an interior verified boundary, with the right-hand
    /// instance receiving a new identity and selection.
    pub fn split(&mut self, index: usize, target: i64) -> Result<()> {
        let mut next = self.sequence.clone();
        let clip = next.clips.get_mut(index).ok_or("No clip at the playhead")?;
        let media = self.sources[&clip.source].available()?;
        let point = nearest(
            media
                .boundaries
                .iter()
                .copied()
                .filter(|pts| *pts > clip.start && *pts < clip.end),
            target,
        )
        .ok_or("No safe boundary inside the clip")?;
        let mut right = clip.clone();
        clip.end = point;
        right.start = point;
        let id = self
            .next_id
            .checked_add(1)
            .ok_or("No more clip IDs available")?;
        right.id = id;
        next.others.clear();
        next.selected = Some(right.id);
        next.clips.insert(index + 1, right);
        self.commit(next, "Split")?;
        self.next_id = id;
        Ok(())
    }

    /// Validates a rate proposal without publishing it or altering history.
    /// Source cuts remain unchanged; timeline durations are recomputed.
    pub fn prepare_rate(&self, rate: Option<Time>) -> Result<Sequence> {
        if let Some(rate) = rate {
            validate_rate(rate)?;
        }
        let mut next = self.sequence.clone();
        next.manual_rate = rate;
        if rate.is_none() {
            next.automatic_rate = next
                .clips
                .first()
                .and_then(|clip| self.sources[&clip.source].media.as_ref()?.nominal);
        }
        next.check_sources(&self.sources)?;
        next.spans(&self.sources)?;
        // Preserve fractional frame coordinates too, including cues beyond
        // a shortened sequence. Never round through the displayed FPS.
        if let (Some(old), Some(new)) =
            (self.sequence.rate(&self.sources), next.rate(&self.sources))
            && old != new
        {
            let scale = old.checked_div(new).ok_or("Invalid marker time scale")?;
            for marker in &mut next.markers {
                marker.position = marker
                    .position
                    .checked_mul(scale)
                    .ok_or("Marker position cannot be represented at this frame rate")?;
            }
        }
        next.recovering = false;
        Ok(next)
    }

    /// Applies a changed manual/automatic rate as one history entry.
    pub fn set_rate(&mut self, rate: Option<Time>) -> Result<()> {
        if self.sequence.manual_rate != rate {
            let next = self.prepare_rate(rate)?;
            self.finish(next, "Change timeline FPS");
        }
        Ok(())
    }

    /// Each entry carries the action crossing that history boundary,
    /// even when undo swaps the stored sequence with the current one.
    pub fn history(&self) -> (usize, Vec<String>) {
        let mut labels = vec!["Oldest retained state".to_owned()];
        for step in self.past.iter().chain(self.future.iter().rev()) {
            labels.push(match &step.removed {
                Some((_, source)) => format!(
                    "Remove {}",
                    source
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
                None => step.action.to_owned(),
            });
        }
        (self.past.len(), labels)
    }

    /// Replay ordinary transitions to preserve bin restoration and relinks.
    pub fn go_to_history(&mut self, index: usize) {
        if index > self.past.len() + self.future.len() {
            return;
        }
        while self.past.len() > index {
            self.undo();
        }
        while self.past.len() < index {
            self.redo();
        }
    }

    /// Restore deleted bin entries alongside their cuts.
    pub fn undo(&mut self) {
        if let Some(mut entry) = self.past.pop() {
            if let Some((id, source)) = &entry.removed {
                self.sources.insert(id.clone(), source.clone());
            }
            std::mem::swap(&mut self.sequence, &mut entry.sequence);
            self.future.push(entry);
        }
    }

    /// Capture any relink made since undo for the next restoration.
    pub fn redo(&mut self) {
        if let Some(mut entry) = self.future.pop() {
            std::mem::swap(&mut self.sequence, &mut entry.sequence);
            if let Some((id, _)) = entry.removed.take() {
                entry.removed = self.detach(&id);
            }
            self.past.push(entry);
        }
    }

    /// A successful relink changes the source record for all its instances.
    pub fn relink(&mut self, id: &str, source: Source) -> Result<()> {
        self.relink_batch(vec![(id.to_owned(), source)])
    }

    /// Validate the entire selection against saved clocks, clipboard cuts and
    /// every current, undo and redo sequence before publishing any binding.
    pub fn relink_batch(&mut self, items: Vec<(String, Source)>) -> Result<()> {
        let mut updated = self.sources.clone();
        for other in updated.values_mut() {
            other.refresh();
        }
        let mut ids = HashSet::new();
        for (id, mut source) in items {
            if !ids.insert(id.clone()) {
                return Err("Duplicate replacement".into());
            }
            self.validate_replacement(&id, &mut source)
                .map_err(|reason| format!("{}: {reason}", source.path.display()))?;
            updated.insert(id, source);
        }
        let mut sequence = self.sequence.clone();
        let mut past = self.past.clone();
        let mut future = self.future.clone();
        sequence.resolve_replacements(&updated)?;
        for entry in &mut future {
            entry.sequence.resolve_replacements(&updated)?;
        }
        // Walk backwards, restoring the sources that existed at each edit.
        let mut historical = updated.clone();
        for entry in past.iter_mut().rev() {
            if let Some((key, item)) = &entry.removed {
                let mut item = item.clone();
                item.refresh();
                historical.insert(key.clone(), item);
            }
            entry.sequence.resolve_replacements(&historical)?;
        }
        for id in ids {
            updated[&id].available()?;
        }
        self.sequence = sequence;
        self.past = past;
        self.future = future;
        self.sources = updated;
        Ok(())
    }

    /// Reject unavailable or preview-only replacements before resolving edits.
    fn validate_replacement(&self, id: &str, source: &mut Source) -> Result<()> {
        source.refresh();
        let media = source.cached_media()?;
        if let Some(reason) = &media.preview_only {
            return Err(reason.clone());
        }
        let prior = self.sources.get(id).ok_or("Source no longer exists")?;
        if let Some(clock) = prior.known_clock()
            && clock != (media.base, media.nominal)
        {
            return Err("The replacement has a different time base or nominal rate".into());
        }
        for clip in self
            .clipboard
            .iter()
            .flatten()
            .filter(|clip| clip.source == id)
        {
            validate_cut(clip, media)?;
        }
        Ok(())
    }
}

/// Selects the closest source boundary; equal distances favor the earlier tick.
pub fn nearest(points: impl IntoIterator<Item = i64>, target: i64) -> Option<i64> {
    points
        .into_iter()
        .min_by_key(|point| (point.abs_diff(target), *point))
}

/// Requires a nonempty interval bounded by verified closed-IDR starts or
/// the exclusive source end. Preview-only media cannot become a timeline cut.
pub fn validate_cut(clip: &Clip, media: &Media) -> Result<()> {
    if let Some(reason) = &media.preview_only {
        return Err(reason.clone());
    }
    if clip.start >= clip.end
        || media.boundaries.binary_search(&clip.start).is_err()
        || media.boundaries.binary_search(&clip.end).is_err()
    {
        return Err(
            "Clip cuts must be ordered, verified closed-IDR boundaries or the exclusive source end"
                .into(),
        );
    }
    Ok(())
}

/// Computes exact duration after checking cut boundaries, export clock
/// granularity and available selected-interval audio/timing evidence.
fn validated_duration(clip: &Clip, media: &Media, speed: Time) -> Result<Time> {
    validate_cut(clip, media)?;
    let duration = media
        .timeline_offset(clip.start, clip.end, speed)
        .ok_or(RANGE_ERROR)?;
    if duration.scaled(1_000_000).ok_or(RANGE_ERROR)? < 1 {
        return Err("Clip is shorter than one microsecond".into());
    }
    if let Some(cuts) = media
        .details
        .as_ref()
        .and_then(|details| details.edit_cuts.as_ref())
    {
        cuts.validate(clip, media, speed)?;
    }
    Ok(duration)
}

/// Snap a timeline offset from the clip start and validate the proposed trim.
pub fn trim_at(
    clip: &Clip,
    media: &Media,
    speed: Time,
    left: bool,
    target: Time,
) -> Result<(Clip, Time)> {
    // Exclude the opposite edge and any crossing points so the result
    // always retains a nonempty interval.
    let points = if left {
        &media.boundaries[..media.boundaries.partition_point(|&pts| pts < clip.end)]
    } else {
        &media.boundaries[media.boundaries.partition_point(|&pts| pts <= clip.start)..]
    };
    let ticks = media
        .ticks_at_offset(clip.start, target, speed)
        .ok_or(RANGE_ERROR)?;
    let next = points.partition_point(|&pts| Time::integer(pts) < ticks);
    // Compare against the exact midpoint. Ties choose the earlier cut.
    let point = match (
        next.checked_sub(1).map(|index| points[index]),
        points.get(next),
    ) {
        (Some(before), Some(&after)) => {
            let midpoint = media
                .timeline_offset(clip.start, before, speed)
                .and_then(|before| {
                    before.checked_add(media.timeline_offset(clip.start, after, speed)?)
                })
                .and_then(|sum| sum.checked_div(Time::integer(2)))
                .ok_or(RANGE_ERROR)?;
            if target <= midpoint { before } else { after }
        }
        (Some(point), None) | (None, Some(&point)) => point,
        (None, None) => return Err("No safe trim boundary".into()),
    };
    let mut trimmed = clip.clone();
    if left {
        trimmed.start = point;
    } else {
        trimmed.end = point;
    }
    let duration = validated_duration(&trimmed, media, speed)?;
    Ok((trimmed, duration))
}

/// Maps a timeline position to an exact source-tick coordinate.
pub fn source_ticks_at(clip: &Clip, span: Span, media: &Media, position: Time) -> Option<Time> {
    media.ticks_at_offset(clip.start, position.checked_sub(span.start)?, span.speed)
}

/// Maps to a rounded source tick for interfaces requiring integer PTS.
pub fn pts_at(clip: &Clip, span: Span, media: &Media, position: Time) -> Option<i64> {
    source_ticks_at(clip, span, media, position)?
        .checked_sub(Time::integer(clip.start))?
        .round()
        .checked_add(clip.start)
}

/// Maps a source cut to its exact absolute timeline position.
pub fn timeline_at(clip: &Clip, span: Span, media: &Media, pts: i64) -> Option<Time> {
    span.start
        .checked_add(media.timeline_offset(clip.start, pts, span.speed)?)
}

/// Floating-point viewport transform, separate from committed rational cuts.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub scale: f64,
    pub scroll: f64,
    pub width: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            scale: 100.0,
            scroll: 0.0,
            width: 640.0,
        }
    }
}

impl View {
    pub fn x(self, time: Time) -> f64 {
        time.seconds() * self.scale - self.scroll
    }

    /// Quantizes pointer geometry to microseconds before exact edit snapping.
    pub fn time(self, x: f64) -> Time {
        Time::new(
            (((x + self.scroll) / self.scale) * 1_000_000.0).round() as i64,
            1_000_000,
        )
        .unwrap()
    }

    pub fn clamp(&mut self, duration: Time) {
        self.scroll = self
            .scroll
            .clamp(0.0, (self.scale * duration.seconds() - self.width).max(0.0));
    }

    /// Preserves the time under the pointer unless scroll bounds clamp it.
    pub fn zoom(&mut self, factor: f64, anchor: f64, duration: Time) {
        let time = (self.scroll + anchor) / self.scale;
        self.scale = (self.scale * factor).clamp(0.05, 8000.0);
        self.scroll = time * self.scale - anchor;
        self.clamp(duration);
    }

    pub fn fit(&mut self, duration: Time) {
        self.scroll = 0.0;
        self.scale = (self.width / duration.seconds().max(0.01)).clamp(0.05, 8000.0);
    }

    /// Scrolls an off-screen playhead into view without changing zoom.
    pub fn follow(&mut self, position: Time, duration: Time) {
        let x = self.x(position);
        if x < 0.0 || x >= self.width {
            self.scroll += x - 0.15 * self.width;
            self.clamp(duration);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> (Edit, String) {
        let mut edit = Edit::default();
        let id = edit.import(Source::new(
            std::env::current_exe().unwrap(),
            Some(Arc::new(Media {
                width: 192,
                height: 108,
                codec: "h264".into(),
                audio: None,
                nominal: Time::new(24, 1),
                base: Time::new(1, 24).unwrap(),
                start: 0,
                end: 99,
                frames: (0..96).collect(),
                boundaries: vec![0, 24, 48, 72, 99],
                cfr: false,
                preview_only: None,
                identity: None,
                details: None,
            })),
            None,
        ));
        (edit, id)
    }

    /// A failure on the second source must leave both paths unresolved,
    /// including an earlier replacement whose individual cuts were valid.
    #[test]
    fn bulk_relink_preserves_exact_cuts_and_rate() {
        let (mut edit, a) = example();
        let b = "second".to_owned();
        let good = edit.sources[&a].clone();
        edit.sources.insert(b.clone(), good.clone());
        edit.insert(&a, 0).unwrap();
        edit.insert(&b, 1).unwrap();
        edit.trim(1, true, 24).unwrap();
        let cuts = edit.sequence.clips.clone();
        let rate = edit.sequence.rate(&edit.sources);
        let dir = tempfile::tempdir().unwrap();
        for id in [&a, &b] {
            edit.sources
                .insert(id.clone(), Source::new(dir.path().join(id), None, None));
        }
        let mut bad = good.clone();
        Arc::make_mut(bad.media.as_mut().unwrap())
            .boundaries
            .remove(1);
        let batch = |other| vec![(a.clone(), good.clone()), (b.clone(), other)];
        assert!(edit.relink_batch(batch(bad)).is_err());
        assert!(edit.sources.values().all(Source::missing));
        edit.relink_batch(batch(good.clone())).unwrap();
        assert_eq!(edit.sequence.clips, cuts);
        assert_eq!(edit.sequence.rate(&edit.sources), rate);
        assert_eq!(edit.bin_speed(&a, Time::ZERO).unwrap(), Time::ONE);
        edit.set_rate(Time::integer(30).into()).unwrap();
        assert_eq!(
            edit.bin_speed(&a, Time::ZERO).unwrap(),
            Time::new(5, 4).unwrap()
        );
    }

    /// Reverse click order must not reverse the copied intervals. Every
    /// operation restores both the original IDs and the selection on undo.
    #[test]
    fn disjoint_group_transactions() {
        let (mut edit, id) = example();
        for i in 0..4 {
            edit.insert(&id, i).unwrap();
        }
        edit.trim(2, true, 24).unwrap();
        edit.select_index(2, false, false);
        edit.select_index(0, true, false);
        let initial = edit.sequence.clips.clone();
        edit.copy().unwrap();
        edit.reorder(0, 4).unwrap();
        let moved = [1, 3, 0, 2].map(|i| initial[i].clone());
        assert_eq!(edit.sequence.clips, moved);
        edit.undo();
        assert_eq!(edit.sequence.clips, initial);
        edit.redo();
        assert_eq!(edit.sequence.clips, moved);
        edit.undo();
        edit.duplicate().unwrap();
        assert_eq!(edit.sequence.clips[4].start, 24);
        assert_eq!(
            edit.sequence
                .clips
                .iter()
                .map(|c| c.id)
                .collect::<HashSet<_>>()
                .len(),
            6
        );
        edit.undo();
        edit.remove().unwrap();
        assert_eq!(
            edit.sequence.clips,
            [initial[1].clone(), initial[3].clone()]
        );
        edit.paste(0).unwrap();
        assert_eq!(edit.sequence.clips[1].start, 24);
        let spans = edit.sequence.spans(&edit.sources).unwrap();
        assert!(spans.windows(2).all(|w| w[0].end == w[1].start));
        edit.undo();
        edit.undo();
        assert_eq!(edit.sequence.clips, initial);
        edit.select_index(3, false, true);
        edit.cut().unwrap();
        assert!(edit.sequence.clips.is_empty());
        edit.undo();
        assert_eq!(edit.sequence.clips, initial);
    }

    #[test]
    fn markers_keep_time_across_edits_and_frame_across_conform() {
        let (mut edit, id) = example();
        edit.insert(&id, 0).unwrap();
        edit.insert(&id, 1).unwrap();
        let m = Marker {
            name: "Intro".into(),
            color: [1, 2, 3],
            position: Time::new(123, 24).unwrap(),
        };
        edit.set_markers(vec![m.clone()]).unwrap();
        assert!(edit.set_markers(vec![m.clone(), m.clone()]).is_err());
        edit.undo();
        assert!(edit.sequence.markers.is_empty());
        edit.redo();
        edit.reorder(1, 0).unwrap();
        edit.remove().unwrap();
        edit.set_rate(Some(Time::integer(30))).unwrap();
        assert_eq!(
            edit.sequence.markers[0].position,
            Time::new(123, 30).unwrap()
        );
        edit.undo();
        assert_eq!(edit.sequence.markers[0], m);
        edit.redo();
        edit.set_rate(Time::new(30000, 1001)).unwrap();
        assert_eq!(
            edit.sequence.markers[0].position,
            Time::new(123 * 1001, 30000).unwrap()
        );
        edit.set_rate(None).unwrap();
        assert_eq!(edit.sequence.markers, [m]);
    }

    /// Crossing several boundaries must replay source removal as well as
    /// exact trims, then discard only the redo branch after a new edit.
    #[test]
    fn history_navigation_replays_bin_and_timing() {
        let (mut edit, id) = example();
        edit.insert(&id, 0).unwrap();
        edit.trim(0, true, 24).unwrap();
        let cuts = edit.sequence.clips.clone();
        let rate = Time::new(30000, 1001);
        edit.set_rate(rate).unwrap();
        edit.remove_source(&id, 1).unwrap();
        let (end, labels) = edit.history();
        assert_eq!(end, 4);
        assert_eq!(labels[2], "Trim");
        edit.go_to_history(0);
        assert!(edit.sources.contains_key(&id));
        assert_eq!(edit.history(), (0, labels));
        edit.go_to_history(3);
        assert_eq!(edit.sequence.clips, cuts);
        assert_eq!(edit.sequence.manual_rate, rate);
        edit.redo();
        assert!(!edit.sources.contains_key(&id));
        edit.go_to_history(2);
        edit.duplicate().unwrap();
        assert_eq!(edit.history().1.len(), 4);
        edit.redo();
        assert_eq!(edit.sequence.clips.len(), 2);
        for index in 0..=HISTORY_LIMIT {
            edit.set_rate(Some(Time::integer(24 + (index % 2) as i64)))
                .unwrap();
        }
        assert_eq!(edit.history().0, HISTORY_LIMIT);
        edit.go_to_history(0);
        assert_eq!(edit.history().1.len(), HISTORY_LIMIT + 1);
    }

    /// Removing a repeated source is one transaction, even across
    /// independent imports, clipboard changes and relinks.
    #[test]
    fn remove_bin_history() {
        let (mut edit, id) = example();
        let other = "other".to_owned();
        edit.sources
            .insert(other.clone(), edit.sources[&id].clone());
        for key in [&id, &other, &id, &other] {
            edit.insert(key, edit.sequence.clips.len()).unwrap();
        }
        edit.trim(1, true, 24).unwrap();
        edit.select(Some(edit.sequence.clips[0].id));
        edit.copy().unwrap();
        let before = edit.sequence.clips.clone();
        assert!(edit.remove_source(&id, 1).is_err());
        assert_eq!(edit.sequence.clips, before);
        edit.remove_source(&id, 2).unwrap();
        assert_eq!(edit.sequence.clips, [before[1].clone(), before[3].clone()]);
        assert!(edit.clipboard.is_none() && !edit.sources.contains_key(&id));
        let spans = edit.sequence.spans(&edit.sources).unwrap();
        assert_eq!(spans[0].end, spans[1].start);
        edit.relink(&other, edit.sources[&other].clone()).unwrap();
        edit.undo();
        assert_eq!(edit.sequence.clips, before);
        edit.copy().unwrap();
        edit.redo();
        assert!(edit.clipboard.is_none() && !edit.sources.contains_key(&id));
        edit.undo();
        edit.remove_source(&other, 2).unwrap();
        edit.remove_source(&id, 2).unwrap();
        assert!(edit.sources.is_empty() && edit.sequence.automatic_rate.is_none());
        edit.undo();
        edit.undo();
        assert_eq!(edit.sequence.clips, before);
    }

    #[test]
    fn earlier_trim_preserves_repeated_instance_markers() {
        let (mut edit, id) = example();
        edit.insert(&id, 0).unwrap();
        edit.insert(&id, 1).unwrap();
        edit.trim(1, true, 24).unwrap();
        let second = edit.sequence.clips[1].clone();
        edit.trim(0, false, 52).unwrap();
        assert_eq!(edit.sequence.clips[1], second);
        let spans = edit.sequence.spans(&edit.sources).unwrap();
        assert_eq!(spans[1].start, Time::integer(2));
        assert_eq!(
            pts_at(
                &second,
                spans[1],
                edit.sources[&id].available().unwrap(),
                spans[1].start
            ),
            Some(24)
        );
        edit.undo();
        assert_eq!(edit.sequence.clips[0].end, 99);
        edit.redo();
        assert_eq!(edit.sequence.clips[0].end, 48);
        assert_eq!(edit.sequence.clips[1], second);
    }

    #[test]
    fn retimed_vfr_preserves_exact_intervals_and_selection() {
        let (mut edit, id) = example();
        edit.insert(&id, 0).unwrap();
        edit.split(0, 49).unwrap();
        let right = edit.selected().unwrap().id;
        edit.set_rate(Some(Time::integer(30))).unwrap();
        let spans = edit.sequence.spans(&edit.sources).unwrap();
        assert_eq!(spans[1].start, Time::new(8, 5).unwrap());
        assert_eq!(spans[1].end, Time::new(33, 10).unwrap());
        edit.reorder(1, 0).unwrap();
        assert_eq!(edit.sequence.clips[0].id, right);
        edit.cut().unwrap();
        edit.paste(0).unwrap();
        assert_ne!(edit.sequence.clips[0].id, right);
        assert_eq!(edit.sequence.clips[0].start, 48);
    }

    #[test]
    fn source_cut_coordinates_round_trip_on_native_and_retimed_clocks() {
        let (edit, id) = example();
        let mut media = edit.sources[&id].available().unwrap().clone();
        media.base = Time::new(1, 1000).unwrap();
        media.nominal = Time::new(30000, 1001);
        media.start = 100;
        media.end = 300;
        media.boundaries = vec![100, 133, 200, 300];
        let clip = Clip {
            id: 1,
            source: id,
            start: media.start,
            end: media.end,
        };
        for cfr in [false, true] {
            media.cfr = cfr;
            media.frames = if cfr {
                vec![100, 133, 167, 200, 233, 267]
            } else {
                vec![100, 133, 174, 200, 250, 267]
            };
            let (cut_offset, midpoint) = if cfr {
                (
                    Time::new(1001, 30000).unwrap(),
                    Time::new(1001, 15000).unwrap(),
                )
            } else {
                (Time::new(33, 1000).unwrap(), Time::new(133, 2000).unwrap())
            };
            for speed in [Time::ONE, Time::new(1001, 1000).unwrap()] {
                let start = Time::new(5, 7).unwrap();
                let duration = validated_duration(&clip, &media, speed).unwrap();
                let span = Span {
                    start,
                    end: start.checked_add(duration).unwrap(),
                    speed,
                };
                let cut = timeline_at(&clip, span, &media, 133).unwrap();
                assert_eq!(
                    cut,
                    start
                        .checked_add(cut_offset.checked_div(speed).unwrap())
                        .unwrap()
                );
                assert_eq!(timeline_at(&clip, span, &media, clip.end), Some(span.end));
                for &point in &media.boundaries {
                    let position = timeline_at(&clip, span, &media, point).unwrap();
                    assert_eq!(
                        source_ticks_at(&clip, span, &media, position),
                        Some(Time::integer(point))
                    );
                }
                let midpoint = midpoint.checked_div(speed).unwrap();
                let (trimmed, _) = trim_at(&clip, &media, speed, true, midpoint).unwrap();
                assert_eq!(trimmed.start, 133);
                let after = midpoint
                    .checked_add(Time::new(1, 1_000_000).unwrap())
                    .unwrap();
                let (trimmed, _) = trim_at(&clip, &media, speed, true, after).unwrap();
                assert_eq!(trimmed.start, 200);
            }
        }
    }

    #[test]
    fn auto_rate_stays_fixed_and_resets_when_cleared() {
        let (mut edit, id) = example();
        let mut other = edit.sources[&id].clone();
        let media = Arc::make_mut(other.media.as_mut().unwrap());
        media.nominal = Some(Time::integer(30));
        edit.sources.insert("other".into(), other);
        edit.insert(&id, 0).unwrap();
        edit.insert("other", 0).unwrap();
        assert_eq!(edit.sequence.rate(&edit.sources), Some(Time::integer(24)));
        assert_eq!(
            edit.sequence.spans(&edit.sources).unwrap()[0].speed,
            Time::new(4, 5).unwrap()
        );
        edit.remove().unwrap();
        edit.select(Some(edit.sequence.clips[0].id));
        edit.remove().unwrap();
        assert!(edit.sequence.rate(&edit.sources).is_none());
        assert!(edit.sequence.spans(&edit.sources).unwrap().is_empty());
    }

    #[test]
    fn audio_retime_and_failed_relink_preserve_cuts() {
        let (mut edit, id) = example();
        let source = edit.sources.get_mut(&id).unwrap();
        Arc::make_mut(source.media.as_mut().unwrap()).audio = Some("aac".into());
        edit.insert(&id, 0).unwrap();
        let selection = edit.selected().unwrap().clone();
        edit.set_rate(Some(Time::integer(30))).unwrap();
        let mut missing = edit.sources[&id].clone();
        missing.path = missing.path.with_file_name("missing-mov-test.mov");
        assert!(edit.relink(&id, missing).is_err());
        assert_eq!(edit.selected().unwrap(), &selection);
        assert_eq!(edit.sequence.rate(&edit.sources), Some(Time::integer(30)));
    }

    #[test]
    fn zoom_keeps_anchor_when_not_clamped() {
        let mut view = View {
            scroll: 400.0,
            ..View::default()
        };
        let time = view.time(250.0);
        view.zoom(2.0, 250.0, Time::integer(20));
        assert_eq!(view.time(250.0), time);
        assert_eq!(view.x(time), 250.0);
    }

    #[test]
    fn playhead_follow_keeps_zoom_and_clamps_at_timeline_end() {
        let mut view = View::default();
        let duration = Time::integer(16);
        view.follow(Time::integer(6), duration);
        assert_eq!(view.scroll, 0.0);
        let edge = Time::new(32, 5).unwrap();
        view.follow(edge, duration);
        assert!((view.x(edge) - 96.0).abs() < 1e-9);
        view.follow(duration, duration);
        assert_eq!(view.x(duration), view.width);
        assert_eq!(view.scale, 100.0);
    }

    #[test]
    fn rate_proposal_preserves_cuts_and_only_apply_creates_history() {
        let (mut edit, id) = example();
        edit.insert(&id, 0).unwrap();
        edit.split(0, 48).unwrap();
        let clips = edit.sequence.clips.clone();
        let rate = Time::new(30_000, 1_001);
        let proposal = edit.prepare_rate(rate).unwrap();
        assert_eq!(proposal.clips, clips);
        assert_eq!(edit.sequence.manual_rate, None);
        assert_eq!(edit.sequence.clips, clips);
        edit.undo();
        assert_eq!(edit.sequence.clips.len(), 1);
        edit.redo();
        edit.set_rate(rate).unwrap();
        let spans = proposal.spans(&edit.sources).unwrap();
        assert_eq!(edit.sequence.spans(&edit.sources).unwrap(), spans);
        edit.undo();
        assert_eq!(edit.sequence.manual_rate, None);
        assert_eq!(edit.sequence.clips, clips);
        edit.redo();
        assert_eq!(edit.sequence.manual_rate, rate);
        assert_eq!(edit.sequence.clips, clips);
        assert_eq!(edit.sequence.spans(&edit.sources).unwrap(), spans);
    }

    #[test]
    fn missing_media_check_only_blocks_referenced_sources() {
        let (mut edit, id) = example();
        let mut missing = edit.sources[&id].clone();
        let directory = tempfile::tempdir().unwrap();
        missing.path = directory.path().join("missing.mp4");
        missing.refresh();
        let missing = edit.import(missing);
        edit.insert(&id, 0).unwrap();
        assert!(edit.unavailable_timeline_source().is_none());
        edit.sequence.clips[0].source = missing.clone();
        assert!(edit.unavailable_timeline_source().is_some());
        let original = edit.sources[&id].clone();
        edit.relink(&missing, original).unwrap();
        assert!(edit.unavailable_timeline_source().is_none());
    }

    /// Deleting the missing clip would leave legacy speeds that cannot
    /// migrate. A failed Cut must leave the clipboard and history intact.
    #[test]
    fn failed_legacy_cut_preserves_clipboard_and_history() {
        let (mut edit, source) = example();
        let dir = tempfile::tempdir().unwrap();
        let missing = edit.import(Source::new(dir.path().join("missing.mp4"), None, None));
        edit.sequence.clips = [source.clone(), source, missing]
            .into_iter()
            .enumerate()
            .map(|(index, source)| Clip {
                id: index as u64 + 1,
                source,
                start: 0,
                end: 24,
            })
            .collect();
        edit.sequence.legacy_speeds = Some(BTreeMap::from([(1, 50), (2, 100), (3, 100)]));
        edit.sequence.resolve(&edit.sources).unwrap();
        edit.select(Some(1));
        edit.copy().unwrap();
        edit.select(Some(3));
        let before = edit.sequence.clone();
        let clipboard = edit.clipboard.clone();
        assert!(
            edit.cut()
                .unwrap_err()
                .contains("Legacy clips cannot share")
        );
        assert_eq!(edit.clipboard, clipboard);
        assert_eq!(edit.sequence.clips, before.clips);
        assert_eq!(edit.sequence.selected, before.selected);
        assert_eq!(edit.sequence.legacy_speeds, before.legacy_speeds);
        assert!(edit.past.is_empty());
        assert!(edit.future.is_empty());

        edit.remove().unwrap();
        assert!(edit.sequence.recovering);
        edit.select(Some(1));
        edit.remove().unwrap();
        assert!(!edit.sequence.recovering);
        assert_eq!(edit.sequence.clips, before.clips[1..2]);
        assert_eq!(edit.sequence.rate(&edit.sources), Some(Time::integer(24)));
    }

    #[test]
    fn same_path_replacement_requires_explicit_relink_for_edits() {
        use std::sync::atomic::AtomicBool;

        let dir = tempfile::tempdir().unwrap();
        let first = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let second = first.with_file_name("export-b.mp4");
        let path = dir.path().join("source.mp4");
        let old = dir.path().join("old.mp4");
        std::fs::copy(first, &path).unwrap();
        let inspect = || {
            let info = crate::media::inspect(&path, &AtomicBool::new(false)).unwrap();
            Source::new(path.clone(), Some(Arc::new(info)), None)
        };
        let mut edit = Edit::default();
        let id = edit.import(inspect());
        edit.insert(&id, 0).unwrap();
        edit.insert(&id, 1).unwrap();
        edit.copy().unwrap();
        let original = edit.sequence.clips.clone();

        std::fs::rename(&path, &old).unwrap();
        std::fs::copy(second, &path).unwrap();
        for result in [
            edit.insert(&id, 0),
            edit.paste(0),
            edit.trim(0, true, 24000),
            edit.split(0, 24000),
            edit.reorder(0, 2),
            edit.set_rate(Some(Time::integer(30))),
        ] {
            assert!(result.unwrap_err().contains("Relink"));
        }
        assert_eq!(edit.sequence.clips, original);
        assert!(edit.sources[&id].cached_media().is_err());
        assert!(edit.unavailable_timeline_source().unwrap().changed());

        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&old, &path).unwrap();
        assert!(edit.sources[&id].available().is_err());
        assert!(edit.sources[&id].changed());
        edit.relink(&id, inspect()).unwrap();
        assert!(edit.unavailable_timeline_source().is_none());
        assert_eq!(edit.sequence.clips, original);
        edit.paste(0).unwrap();
        assert_eq!(edit.sequence.clips.len(), 3);
        edit.undo();
        assert_eq!(edit.sequence.clips, original);
    }
}
