//! Exact, temporary timeline geometry derived from the committed spans.

use spoolcut::{
    edit::{self, Clip, Edit, Span},
    media::Media,
    timing::Time,
};

const RANGE_ERROR: &str = "The time cannot be represented exactly";

#[derive(Clone, Copy, Debug)]
pub enum Proposal {
    Move {
        from: usize,
        to: usize,
    },
    Trim {
        index: usize,
        left: bool,
        point: i64,
        span: Span,
        ripple: Time,
        guide: Time,
    },
    Insert {
        index: usize,
        span: Span,
    },
}

pub fn insertion(spans: &[Span], position: Time) -> usize {
    spans.partition_point(|span| {
        midpoint(*span).map_or_else(
            || (span.start.seconds() + span.end.seconds()) * 0.5 <= position.seconds(),
            |center| center <= position,
        )
    })
}

pub fn midpoint(span: Span) -> Option<Time> {
    span.end
        .checked_sub(span.start)?
        .checked_div(Time::integer(2))?
        .checked_add(span.start)
}

pub fn move_target(spans: &[Span], from: usize, center: Time) -> usize {
    let slot = insertion(spans, center);
    slot - usize::from(slot > from)
}

pub fn trim(
    clip: &Clip,
    media: &Media,
    span: Span,
    index: usize,
    left: bool,
    drag_delta: Time,
    duration: Time,
) -> Result<Proposal, String> {
    let edge = if left { span.start } else { span.end };
    let target = edge
        .checked_add(drag_delta)
        .and_then(|time| edit::source_ticks_at(clip, span, media, time))
        .ok_or(RANGE_ERROR)?;
    let point = edit::trim_point(clip, media, left, target)?;
    let guide = edit::timeline_at(clip, span, media, point).ok_or(RANGE_ERROR)?;
    let (start, end) = if left {
        (point, clip.end)
    } else {
        (clip.start, point)
    };
    let length = edit::validated_duration(
        &Clip {
            start,
            end,
            ..clip.clone()
        },
        media,
        span.speed,
    )?;
    let end = span.start.checked_add(length).ok_or(RANGE_ERROR)?;
    let ripple = end.checked_sub(span.end).ok_or(RANGE_ERROR)?;
    duration.checked_add(ripple).ok_or(RANGE_ERROR)?;
    Ok(Proposal::Trim {
        index,
        left,
        point,
        span: Span { end, ..span },
        ripple,
        guide,
    })
}

pub fn duration(spans: &[Span]) -> Time {
    spans.last().map_or(Time::ZERO, |span| span.end)
}

pub struct Layout<'a> {
    pub baseline: &'a [Span],
    pub proposal: Option<Proposal>,
}

impl Layout<'_> {
    pub fn len(&self) -> usize {
        self.baseline.len() + usize::from(matches!(self.proposal, Some(Proposal::Insert { .. })))
    }

    pub fn slot_of(&self, index: usize) -> usize {
        match self.proposal {
            Some(Proposal::Move { from, to }) if index == from => to,
            Some(Proposal::Move { from, to }) if (to..from).contains(&index) => index + 1,
            Some(Proposal::Move { from, to }) if (from + 1..=to).contains(&index) => index - 1,
            Some(Proposal::Insert {
                index: insertion, ..
            }) if index >= insertion => index + 1,
            _ => index,
        }
    }

    // Return the committed clip index (or None for the new source) and its
    // proposed span. Slots remain sorted and can be searched by time.
    pub fn slot(&self, slot: usize) -> Option<(Option<usize>, Span)> {
        let (index, delta) = match self.proposal {
            Some(Proposal::Move { from, to }) if slot == to => {
                let span = self.baseline[from];
                let start = if to <= from {
                    self.baseline[to].start
                } else {
                    self.baseline[to]
                        .end
                        .checked_sub(span.end.checked_sub(span.start)?)?
                };
                return Some((Some(from), shift(span, start.checked_sub(span.start)?)?));
            }
            Some(Proposal::Move { from, to }) if (to..=from).contains(&slot) => {
                let moved = self.baseline[from];
                (slot - 1, moved.end.checked_sub(moved.start)?)
            }
            Some(Proposal::Move { from, to }) if (from..to).contains(&slot) => {
                let moved = self.baseline[from];
                (slot + 1, moved.start.checked_sub(moved.end)?)
            }
            Some(Proposal::Trim { index, span, .. }) if slot == index => {
                return Some((Some(index), span));
            }
            Some(Proposal::Trim { index, ripple, .. }) if slot > index => (slot, ripple),
            Some(Proposal::Insert { index, span }) if slot == index => {
                let start = self
                    .baseline
                    .get(index)
                    .map_or_else(|| duration(self.baseline), |next| next.start);
                return Some((None, shift(span, start)?));
            }
            Some(Proposal::Insert { index, span }) if slot > index => (slot - 1, span.end),
            _ => (slot, Time::ZERO),
        };
        Some((Some(index), shift(*self.baseline.get(index)?, delta)?))
    }

    pub fn first_visible(&self, time: Time) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let mid = low + (high - low) / 2;
            if self.slot(mid).is_some_and(|(_, span)| span.end <= time) {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }
}

impl Proposal {
    pub fn commit(self, edit: &mut Edit, source: Option<&str>) -> Result<bool, String> {
        use crate::session::MISSING_MEDIA;

        if edit.has_missing_timeline_media() {
            return Err(MISSING_MEDIA.into());
        }
        let mut checked = std::collections::HashSet::new();
        for id in edit
            .sequence
            .clips
            .iter()
            .map(|clip| clip.source.as_str())
            .chain(source)
        {
            if checked.insert(id) {
                let source = edit.sources.get(id).ok_or("Unknown clip source")?;
                source.available()?.check_indexed_source(&source.path)?;
            }
        }
        match self {
            Self::Move { from, to } if from != to => {
                edit.reorder(from, to + usize::from(to > from))?
            }
            Self::Trim {
                index,
                left,
                point,
                ripple,
                ..
            } if ripple != Time::ZERO => edit.trim(index, left, point)?,
            Self::Insert { index, .. } => edit.insert(source.ok_or("Select a source")?, index)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn shift(span: Span, delta: Time) -> Option<Span> {
    Some(Span {
        start: span.start.checked_add(delta)?,
        end: span.end.checked_add(delta)?,
        speed: span.speed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use spoolcut::{edit::Source, media, project};
    use std::sync::{Arc, atomic::AtomicBool};

    fn fixture() -> Edit {
        let mut edit = Edit::default();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let info = media::inspect(&path, &AtomicBool::new(false)).unwrap();
        let source = edit.import(Source {
            path,
            media: Some(Arc::new(info)),
            problem: None,
        });
        edit.insert(&source, 0).unwrap();
        edit.insert(&source, 1).unwrap();
        edit.trim(1, true, 24_000).unwrap();
        edit.insert(&source, 2).unwrap();
        edit.set_rate(Some(Time::new(30000, 1001).unwrap()))
            .unwrap();
        edit
    }

    #[test]
    fn all_move_and_insert_slots_match_committed_spans() {
        let mut edit = fixture();
        let original = edit.sequence.clips.clone();
        let baseline = edit.sequence.spans(&edit.sources).unwrap();
        for from in 0..original.len() {
            assert_eq!(
                move_target(&baseline, from, midpoint(baseline[from]).unwrap()),
                from
            );
            for to in 0..original.len() {
                let proposal = Proposal::Move { from, to };
                let mut expected = original.clone();
                let moved = expected.remove(from);
                expected.insert(to, moved);
                let layout = Layout {
                    baseline: &baseline,
                    proposal: Some(proposal),
                };
                assert_eq!(proposal.commit(&mut edit, None).unwrap(), from != to);
                assert_eq!(edit.sequence.clips, expected);
                let spans = edit.sequence.spans(&edit.sources).unwrap();
                for (slot, span) in spans.into_iter().enumerate() {
                    let index = original
                        .iter()
                        .position(|clip| *clip == expected[slot])
                        .unwrap();
                    assert_eq!(layout.slot(slot), Some((Some(index), span)));
                    assert_eq!(layout.first_visible(span.start), slot);
                }
                if from != to {
                    edit.undo();
                    assert_eq!(edit.sequence.clips, original);
                }
            }
        }
        let source = &original[0].source;
        let (_, span) = edit.preview_insert(source, duration(&baseline)).unwrap();
        for index in 0..=original.len() {
            let proposal = Proposal::Insert { index, span };
            let layout = Layout {
                baseline: &baseline,
                proposal: Some(proposal),
            };
            assert!(proposal.commit(&mut edit, Some(source)).unwrap());
            let spans = edit.sequence.spans(&edit.sources).unwrap();
            for (slot, span) in spans.into_iter().enumerate() {
                let original = if slot == index {
                    None
                } else {
                    Some(slot - usize::from(slot > index))
                };
                assert_eq!(layout.slot(slot), Some((original, span)));
            }
            edit.undo();
            assert_eq!(edit.sequence.clips, original);
        }
    }

    #[test]
    fn trims_snap_from_baseline_and_undo_in_one_step() {
        let mut edit = fixture();
        let original = edit.sequence.clips.clone();
        let baseline = edit.sequence.spans(&edit.sources).unwrap();
        let clip = &original[1];
        let media = edit.sources[&clip.source].media.clone().unwrap();
        for (left, delta, expected) in [(true, -7, 0), (false, -1, 48_000)] {
            let proposal = trim(
                clip,
                &media,
                baseline[1],
                1,
                left,
                Time::integer(delta),
                duration(&baseline),
            )
            .unwrap();
            assert!(matches!(proposal, Proposal::Trim { point, .. } if point == expected));
            let layout = Layout {
                baseline: &baseline,
                proposal: Some(proposal),
            };
            assert_eq!(edit.sequence.clips, original);
            assert!(proposal.commit(&mut edit, None).unwrap());
            let cuts = edit.sequence.clips.clone();
            assert_eq!(cuts[0], original[0]);
            assert_eq!(cuts[2], original[2]);
            assert_eq!(cuts[1].id, original[1].id);
            let spans = edit.sequence.spans(&edit.sources).unwrap();
            for (slot, span) in spans.iter().enumerate() {
                assert_eq!(layout.slot(slot), Some((Some(slot), *span)));
            }
            let dir = tempfile::tempdir().unwrap();
            let saved = dir.path().join("ripple.spoolcut.json");
            project::save(&saved, &edit).unwrap();
            let reopened = project::open(&saved, &AtomicBool::new(false)).unwrap();
            assert_eq!(reopened.sequence.spans(&reopened.sources).unwrap(), spans);
            for (saved, original) in reopened.sequence.clips.iter().zip(&cuts) {
                assert_eq!((saved.start, saved.end), (original.start, original.end));
            }
            edit.undo();
            assert_eq!(edit.sequence.clips, original);
            edit.redo();
            assert_eq!(edit.sequence.clips, cuts);
            edit.undo();
        }
        // A cancelled proposal never reaches commit, and a no-op retains redo.
        let no_op = Proposal::Move { from: 1, to: 1 };
        assert!(!no_op.commit(&mut edit, None).unwrap());
        edit.redo();
        assert_eq!(edit.sequence.clips[1].end, 48_000);
    }

    #[test]
    fn rejected_insertion_preserves_redo_and_selection() {
        let mut edit = fixture();
        edit.undo();
        let before = edit.sequence.clips.clone();
        let selected = edit.sequence.selected;
        let source = edit.sources[&before[0].source].clone();
        let mut incompatible = source.clone();
        let mut media = source.media.as_deref().unwrap().clone();
        media.nominal = Some(Time::integer(120));
        incompatible.media = Some(Arc::new(media));
        edit.sources.insert("incompatible".into(), incompatible);
        assert!(
            edit.preview_insert("incompatible", Time::integer(8))
                .unwrap_err()
                .contains("Playback ratio")
        );
        let mut missing = source.clone();
        missing.path = missing.path.with_file_name("absent.mp4");
        edit.sources.insert("missing".into(), missing);
        assert!(
            edit.preview_insert("missing", Time::integer(8))
                .unwrap_err()
                .contains("Missing media")
        );
        assert_eq!(edit.sequence.clips, before);
        assert_eq!(edit.sequence.selected, selected);
        edit.redo();
        assert_eq!(edit.sequence.manual_rate, Time::new(30000, 1001));
    }
}
