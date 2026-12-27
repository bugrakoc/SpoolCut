// SPDX-License-Identifier: GPL-3.0-only
//! Packet-level planning for the editor and command line.
//!
//! Resolve source cuts into packet and sample ranges without writing media,
//! retaining the evidence needed to verify the eventual output.
use crate::{
    edit::{Clip, Edit, Source},
    media::{self, Index},
    process::{self, Result},
    timing::Time,
    video::{self, Declaration},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, atomic::AtomicBool},
};

const MICROS: i64 = 1_000_000;
const CLOCK_ERROR: &str = "Timeline timestamp overflows";
const DECODE_OVERLAP: &str = "video decode timestamps overlap the next clip";

/// PCM selection in sample frames: source-relative start, retained count,
/// and skip within the first selected packet.
pub(crate) struct Pcm {
    pub start: i64,
    pub count: i64,
    pub skip: i64,
}

/// Output placement in microseconds and half-open decode-order packet ranges.
/// grid is present only for video-only CFR conformance.
pub(crate) struct PlannedClip {
    pub clip: Clip,
    /// Absolute endpoint before rounding to muxer or audio ticks.
    pub exact_end: Time,
    pub start: i64,
    pub duration: i64,
    pub video: Range<usize>,
    pub audio: Range<usize>,
    pub pcm: Option<Pcm>,
    pub speed: Time,
    pub grid: Option<Time>,
}

/// Whole-timeline packet plan with one fresh index per referenced source.
pub(crate) struct Plan {
    pub mode: crate::export::Mode,
    pub exact_duration: Time,
    pub track: Option<crate::export::audio::Track>,
    pub rate: Time,
    pub duration: i64,
    pub declaration: Option<Declaration>,
    pub clips: Vec<PlannedClip>,
    pub sources: BTreeMap<String, Index>,
}

/// Produces the CLI inspection schema, rejecting preview-only media.
pub fn inspect(path: &std::path::Path, cancel: &AtomicBool) -> Result<Value> {
    let source = media::read(path, false, cancel)
        .map_err(|error| format!("inspecting {}: {error}", path.display()))?;
    if let Some(reason) = &source.info.preview_only {
        return Err(format!("inspecting {}: {reason}", path.display()));
    }
    Ok(source.json())
}

/// Builds a machine-readable plan without writing output. Container-specific
/// feasibility is checked separately during export.
pub fn plan(edit: &Edit, cancel: &AtomicBool) -> Result<Value> {
    let mut plan = prepare(edit, false, cancel)?;
    plan.declaration = video::select_declaration(&plan, 0, cancel)?;
    let clips = plan
        .clips
        .iter()
        .map(|clip| {
            let range =
                |entries: &Range<usize>| json!({"start": entries.start, "end": entries.end});
            let mut result = json!({
                "source": clip.clip.source, "in_pts": clip.clip.start, "out_pts": clip.clip.end,
                "timeline_start_us": clip.start, "duration_us": clip.duration,
                "playback_ratio": clip.speed.to_string(), "video_packets": range(&clip.video),
                "audio_packets": range(&clip.audio)
            });
            if plan.sources[&clip.clip.source].audio.is_none()
                && let Some(video) = &plan.sources[&clip.clip.source].video_header
            {
                result["original_video_declaration"] = json!(video.declaration.label(video.avc));
            }
            if let Some(pcm) = &clip.pcm {
                result["pcm_samples"] = json!({"start": pcm.start, "count": pcm.count});
            }
            result
        })
        .collect::<Vec<_>>();
    let mut result = json!({"clips": clips, "timeline_fps": media::rational(plan.rate), "duration_us": plan.duration});
    if let Some(promotion) = plan.promotion() {
        result["output_video_declaration"] = promotion["output_video_declaration"].clone();
    }
    Ok(result)
}

impl Plan {
    /// Reports original declarations that differ from the selected output.
    pub fn promotion(&self) -> Option<Value> {
        let target = self.declaration?;
        let reference = self.sources[&self.clips[0].clip.source]
            .video_header
            .as_ref()?;
        let mut original = Vec::new();
        for clip in &self.clips {
            let video = self.sources[&clip.clip.source].video_header.as_ref()?;
            if video.declaration != target {
                let label = video.declaration.label(video.avc);
                if !original.contains(&label) {
                    original.push(label);
                }
            }
        }
        (!original.is_empty()).then(|| json!({
            "original_video_declarations": original, "output_video_declaration": target.label(reference.avc),
        }))
    }
}

/// Reinspects referenced sources and validates a fresh selection plan.
/// Payload hashes are requested for export verification, not ordinary planning.
pub(crate) fn prepare(edit: &Edit, hashes: bool, cancel: &AtomicBool) -> Result<Plan> {
    prepare_mode(edit, hashes, cancel, &crate::export::Mode::Copy)
}

/// Snapshot original stream metadata before excluding audio from the video
/// packet planner. Only explicit replacement/encoding modes add it back.
pub(crate) fn prepare_mode(
    edit: &Edit,
    hashes: bool,
    cancel: &AtomicBool,
    mode: &crate::export::Mode,
) -> Result<Plan> {
    prepare_cached(edit, hashes, cancel, mode, None)
}

/// Unmodified evidence for one settings dialog. A full video inspection
/// satisfies audio-only requests. The reverse lacks parameter-set proof.
/// Execution always requests fresh packet hashes outside this cache.
#[derive(Default, Clone)]
pub struct InspectionCache {
    #[cfg(test)]
    pub(crate) scans: Arc<std::sync::atomic::AtomicUsize>,
    sources: Arc<std::sync::Mutex<BTreeMap<std::path::PathBuf, Evidence>>>,
    replacement: Arc<std::sync::Mutex<Option<Replacement>>>,
}

struct Evidence {
    audio_only: bool,
    index: Index,
}

/// A replacement is verified against a specific timeline length.
struct Replacement {
    path: std::path::PathBuf,
    identity: media::SourceIdentity,
    duration: Time,
    track: crate::export::audio::Track,
}

impl InspectionCache {
    /// The external track has its own packet coverage and file identity.
    fn replacement(
        &self,
        path: &std::path::Path,
        plan: &Plan,
        cancel: &AtomicBool,
    ) -> Result<Option<crate::export::audio::Track>> {
        process::local_input(path)?;
        let identity =
            || media::SourceIdentity::read(&std::fs::File::open(path).map_err(|e| e.to_string())?);
        let before = identity()?;
        let mut slot = self
            .replacement
            .lock()
            .map_err(|_| "Replacement cache unavailable")?;
        if let Some(entry) = slot.as_ref()
            && entry.path == path
            && entry.identity == before
            && entry.duration == plan.exact_duration
        {
            return Ok(Some(entry.track.clone()));
        }
        let track = crate::export::audio::specification(plan, cancel)?
            .ok_or("Missing replacement audio")?;
        if before != identity()? {
            return Err("Replacement audio changed during inspection".into());
        }
        *slot = Some(Replacement {
            path: path.to_owned(),
            identity: before,
            duration: plan.exact_duration,
            track: track.clone(),
        });
        Ok(Some(track))
    }
}

/// Clone before applying mode-specific stream suppression to a plan.
pub(crate) fn prepare_cached(
    edit: &Edit,
    hashes: bool,
    cancel: &AtomicBool,
    mode: &crate::export::Mode,
    cache: Option<&InspectionCache>,
) -> Result<Plan> {
    use crate::export::Mode;
    if edit.sequence.clips.is_empty() {
        return Err("project has no clips".into());
    }
    let cache = cache.filter(|_| !hashes);
    let mut mode = mode.clone();
    let mut sources = BTreeMap::new();
    let mut inspected = BTreeMap::new();
    let mut reference = None;
    for clip in &edit.sequence.clips {
        media::check_cancel(cancel)?;
        if sources.contains_key(&clip.source) {
            continue;
        }
        let source = edit
            .sources
            .get(&clip.source)
            .ok_or_else(|| format!("unknown source {}", clip.source))?;
        // Honor sticky replacement state before probing. CLI records without
        // cached inspection are probed here.
        if source.media.is_some() || source.changed() {
            source.available()?;
        }
        let only = mode.audio_only();
        let cached = cache.and_then(|cache| {
            let mut entries = cache.sources.lock().ok()?;
            let Evidence { audio_only, index } = entries.get(&source.path)?;
            if index.check_source(&source.path).is_err() {
                entries.remove(&source.path);
                return None;
            }
            (only || !audio_only).then(|| index.clone())
        });
        let mut index = if let Some(index) = cached {
            index
        } else {
            #[cfg(test)]
            if let Some(cache) = cache {
                cache
                    .scans
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let mut index = media::read_for_export(&source.path, hashes, cancel, only)
                .map_err(|error| format!("inspecting {}: {error}", source.path.display()))?;
            if let Some(reason) = &index.info.preview_only {
                return Err(format!("inspecting {}: {reason}", source.path.display()));
            }
            if only {
                index.snapshot_details(None);
            } else {
                index.inspect_details(&source.path, cancel, false)?;
            }
            index.check_source(&source.path)?;
            if let Some(cache) = cache {
                cache
                    .sources
                    .lock()
                    .map_err(|_| "Inspection cache unavailable")?
                    .insert(
                        source.path.clone(),
                        Evidence {
                            audio_only: only,
                            index: index.clone(),
                        },
                    );
            }
            index
        };
        if source.media.is_some() {
            source.available()?;
        }
        if let Some(first) = reference {
            let first: &Index = &sources[first];
            media::compatible(&first.info, &index.info)?;
        } else {
            reference = Some(clip.source.as_str());
        }
        if mode == Mode::Auto {
            mode = if index.info.native_aac() {
                Mode::PCM
            } else {
                Mode::Copy
            };
        }
        if !matches!(mode, Mode::Copy | Mode::Audio) {
            index.audio = None;
            index.pcm_block = 0;
            // Native PCM uses the very same video timestamps as AAC copy.
            // Only the packet selection changes, never conform pictures.
            if !mode.native() {
                index.info.audio = None;
            }
        }
        inspected.insert(
            clip.source.clone(),
            Source::new(
                source.path.clone(),
                Some(Arc::new(index.info.clone())),
                None,
            ),
        );
        sources.insert(clip.source.clone(), index);
    }
    let mut sequence = edit.sequence.clone();
    sequence.migrate(&inspected)?;
    let rate = sequence
        .rate(&inspected)
        .ok_or("Source nominal FPS is ambiguous or unavailable")?;
    let mut plan = Plan {
        mode: mode.clone(),
        exact_duration: Time::ZERO,
        track: None,
        rate,
        duration: 0,
        declaration: None,
        clips: Vec::new(),
        sources,
    };
    // Accumulate exact time independently of integer muxer positions.
    // PCM additionally tracks a continuous sample clock across joins.
    let (mut timeline_clock, mut pcm_samples) = (Time::ZERO, 0i64);
    for (i, clip) in sequence.clips.iter().enumerate() {
        media::check_cancel(cancel)?;
        let source = &plan.sources[&clip.source];
        let speed = sequence.speed(&inspected, &source.info)?;
        if source.audio.is_some() && speed != Time::ONE {
            return Err("Stream copy at changed speed requires a video-only source. Choose video only, replacement or explicit audio encoding.".into());
        }
        let (planned, end) = plan_clip(
            source,
            clip,
            rate,
            speed,
            plan.duration,
            timeline_clock,
            process::media_format(&edit.sources[&clip.source].path)? == "matroska",
        )
        .map_err(|error| format!("Clip {} ({}): {error}", i + 1, clip.source))?;
        if let Some(pcm) = &planned.pcm {
            if pcm_samples
                != media::sample_at(
                    Time::new(1, MICROS).unwrap(),
                    planned.start,
                    source.audio_rate,
                )?
            {
                return Err("PCM join would introduce a sample gap or overlap".into());
            }
            pcm_samples = pcm_samples.checked_add(pcm.count).ok_or(CLOCK_ERROR)?;
        }
        timeline_clock = end;
        plan.duration = plan
            .duration
            .checked_add(planned.duration)
            .ok_or(CLOCK_ERROR)?;
        plan.clips.push(planned);
    }
    plan.exact_duration = timeline_clock;
    plan.track = match (cache, &plan.mode) {
        (Some(cache), Mode::Replace(path)) => cache.replacement(path, &plan, cancel)?,
        _ => crate::export::audio::specification(&plan, cancel)?,
    };
    Ok(plan)
}

/// Translates PTS cuts to decode-order ranges and selects audio. The
/// exclusive source end maps to packet count, not a packet index.
#[allow(clippy::too_many_arguments)]
fn plan_clip(
    source: &Index,
    clip: &Clip,
    rate: Time,
    speed: Time,
    start: i64,
    clock: Time,
    matroska: bool,
) -> Result<(PlannedClip, Time)> {
    if clip.start >= clip.end {
        return Err("in_pts must be less than out_pts".into());
    }
    let first = *source
        .cuts
        .get(&clip.start)
        .ok_or_else(|| format!("in_pts {} is not a safe IDR boundary", clip.start))?;
    let last = if clip.end == source.info.end {
        source.video_packets.len()
    } else {
        *source.cuts.get(&clip.end).ok_or_else(|| {
            format!(
                "out_pts {} is not a safe IDR boundary or video end",
                clip.end
            )
        })?
    };
    let video = first..last;
    let selected = &source.video_packets[video.clone()];
    if selected.is_empty() || selected.iter().any(|packet| !packet.usable()) {
        return Err("Selected video contains unusable packets".into());
    }
    let grid = (source.info.audio.is_none() && source.info.cfr).then_some(rate);
    let audio = source.audio.is_some();
    if grid.is_none() {
        let packet = selected.iter().max_by_key(|packet| packet.pts).unwrap();
        if (audio || clip.end == source.info.end) && !video_ends_at(packet, clip.end, matroska) {
            return Err("The final video frame does not end at out_pts".into());
        }
    }
    let exact_duration = source
        .info
        .timeline_offset(clip.start, clip.end, speed)
        .ok_or(CLOCK_ERROR)?;
    let end = clock.checked_add(exact_duration).ok_or(CLOCK_ERROR)?;
    let duration_us = exact_duration.scaled(MICROS).ok_or(CLOCK_ERROR)?;
    // Video-only clips round cumulative endpoints to avoid drift; audio
    // clips retain native interval duration rounding.
    let duration = if audio {
        duration_us
    } else {
        end.scaled(MICROS)
            .ok_or(CLOCK_ERROR)?
            .checked_sub(start)
            .ok_or(CLOCK_ERROR)?
    };
    if duration <= 0 {
        return Err("Clip is shorter than one microsecond".into());
    }
    let (audio_range, pcm) = if !audio {
        (0..0, None)
    } else if source.pcm_block == 0 {
        (plan_aac(source, clip, matroska)?, None)
    } else {
        let (range, pcm) = plan_pcm(source, clip)?;
        (range, Some(pcm))
    };
    let planned = PlannedClip {
        clip: clip.clone(),
        exact_end: end,
        start,
        duration,
        video,
        audio: audio_range,
        pcm,
        speed,
        grid,
    };
    if source.info.audio.is_none() && grid.is_none() {
        check_decode_end(
            planned.decode(source, planned.video.len() - 1)?,
            exact_duration,
        )?;
    }
    Ok((planned, end))
}

/// Confirms the presentation endpoint, permitting one Matroska tick.
fn video_ends_at(packet: &media::Packet, stop: i64, matroska: bool) -> bool {
    packet
        .duration
        .filter(|duration| *duration > 0)
        .and_then(|duration| packet.pts?.checked_add(duration))
        .is_some_and(|end| end.abs_diff(stop) <= u64::from(matroska))
}

/// Retains complete AAC frames inside the selected interval, rejecting
/// selections leaving more than one frame of uncovered edge audio.
fn aac_range(samples: &[i64], rate: i64, clip: &Clip, video_base: Time) -> Result<Range<usize>> {
    let samples = &samples[..samples.len() - 1];
    let start = video_base
        .checked_mul(Time::integer(clip.start))
        .ok_or(CLOCK_ERROR)?;
    let stop = video_base
        .checked_mul(Time::integer(clip.end))
        .ok_or(CLOCK_ERROR)?;
    let first = samples.partition_point(|&sample| Time::new(sample, rate).unwrap() < start);
    let last = samples
        .partition_point(|&sample| add_samples(sample, 1024, rate).is_ok_and(|end| end <= stop));
    if first >= last
        || add_samples(samples[first], -1024, rate)? > start
        || add_samples(samples[last - 1], 2048, rate)? < stop
    {
        return Err("Selected audio does not cover the clip within one complete AAC frame".into());
    }
    Ok(first..last)
}

/// Checks payload usability and ISO AAC duration evidence.
fn aac_packet_problem(source: &Index, index: usize, matroska: bool) -> Option<&'static str> {
    let packet = &source.audio_packets[index];
    if !packet.usable() {
        return Some("Selected audio contains unusable packets");
    }
    if !matroska {
        let actual = packet.duration.and_then(|duration| {
            source
                .audio
                .as_ref()?
                .base()
                .ok()?
                .checked_mul(Time::integer(duration))
        });
        let samples = &source.audio_samples;
        let expected = samples[index + 1]
            .checked_sub(samples[index])
            .and_then(|difference| Time::new(difference, source.audio_rate));
        if actual.is_none() || (actual != Time::new(1024, source.audio_rate) && actual != expected)
        {
            return Some("Selected audio contains a partial AAC frame");
        }
    }
    None
}

fn plan_aac(source: &Index, clip: &Clip, matroska: bool) -> Result<Range<usize>> {
    let range = aac_range(
        &source.audio_samples,
        source.audio_rate,
        clip,
        source.info.base,
    )?;
    if let Some(reason) = range
        .clone()
        .find_map(|i| aac_packet_problem(source, i, matroska))
    {
        return Err(reason.into());
    }
    Ok(range)
}

fn add_samples(sample: i64, offset: i64, rate: i64) -> Result<Time> {
    sample
        .checked_add(offset)
        .and_then(|sample| Time::new(sample, rate))
        .ok_or_else(|| CLOCK_ERROR.into())
}

/// Locates packets covering the rounded audio sample endpoints. PCM can
/// be sliced inside packet boundaries, unlike AAC.
fn pcm_range(
    samples: &[i64],
    rate: i64,
    clip: &Clip,
    video_base: Time,
) -> Result<(Range<usize>, i64, i64)> {
    let start = media::sample_at(video_base, clip.start, rate)?;
    let end = media::sample_at(video_base, clip.end, rate)?;
    if start < samples[0] || end > *samples.last().unwrap() || end <= start {
        return Err("24-bit PCM does not cover the selected video interval".into());
    }
    let first = samples.partition_point(|&sample| sample <= start) - 1;
    let last = samples.partition_point(|&sample| sample < end);
    Ok((first..last, start, end))
}

/// Converts covered PCM packets to an exact sample slice.
fn plan_pcm(source: &Index, clip: &Clip) -> Result<(Range<usize>, Pcm)> {
    let samples = &source.audio_samples;
    let (range, start, end) = pcm_range(samples, source.audio_rate, clip, source.info.base)?;
    let first = range.start;
    if source.audio_packets[range.clone()]
        .iter()
        .any(|packet| !packet.usable())
    {
        return Err("Selected PCM contains unusable packets".into());
    }
    let pcm = Pcm {
        start: start.checked_sub(samples[0]).ok_or(CLOCK_ERROR)?,
        count: end.checked_sub(start).ok_or(CLOCK_ERROR)?,
        skip: start.checked_sub(samples[first]).ok_or(CLOCK_ERROR)?,
    };
    Ok((range, pcm))
}

/// Keep the selection constraints needed by pointer edits after inspection
/// drops the demuxed packets. Export still checks the selected packet ranges.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct EditCuts {
    bad_video: Vec<i64>,
    bad_ends: Vec<i64>,
    audio: Option<AudioCuts>,
    vfr_decode: Option<DecodeCuts>,
}

/// Cached DTS at safe cut starts and their preceding ends.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct DecodeCuts {
    starts: Vec<(i64, Option<i64>)>,
    ends: Vec<(i64, Option<i64>)>,
}

/// Compact audio coverage and packet-rejection evidence for pointer edits.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct AudioCuts {
    samples: Vec<i64>,
    rate: i64,
    pcm: bool,
    bad_packets: Vec<(usize, String)>,
}

impl EditCuts {
    /// Precomputes sorted failure coordinates for repeated interval checks.
    pub fn new(source: &Index, matroska: bool) -> Self {
        let mut bad_video: Vec<_> = source
            .video_packets
            .iter()
            .filter(|packet| !packet.usable())
            .filter_map(|packet| packet.pts)
            .collect();
        bad_video.sort_unstable();
        let mut bad_ends = Vec::new();
        let mut first = *source.cuts.values().next().unwrap();
        let has_audio = source.audio.is_some();
        for (end, last) in source
            .cuts
            .iter()
            .skip(1)
            .map(|(&pts, &index)| (pts, index))
            .chain([(source.info.end, source.video_packets.len())])
        {
            if (has_audio || (!source.info.cfr && end == source.info.end))
                && !source.video_packets[first..last]
                    .iter()
                    .max_by_key(|packet| packet.pts)
                    .is_some_and(|packet| video_ends_at(packet, end, matroska))
            {
                bad_ends.push(end);
            }
            first = last;
        }
        let audio = has_audio.then(|| {
            let pcm = source.pcm_block != 0;
            let bad_packets = source
                .audio_packets
                .iter()
                .enumerate()
                .filter_map(|(i, packet)| {
                    let reason = if pcm {
                        (!packet.usable()).then_some("Selected PCM contains unusable packets")
                    } else {
                        aac_packet_problem(source, i, matroska)
                    };
                    reason.map(|reason| (i, reason.to_owned()))
                })
                .collect();
            AudioCuts {
                samples: source.audio_samples.clone(),
                rate: source.audio_rate,
                pcm,
                bad_packets,
            }
        });
        let vfr_decode = (!has_audio && !source.info.cfr).then(|| DecodeCuts {
            starts: source
                .cuts
                .iter()
                .map(|(&pts, &index)| (pts, source.video_packets[index].dts))
                .collect(),
            ends: source
                .cuts
                .iter()
                .skip(1)
                .map(|(&pts, &index)| (pts, source.video_packets[index - 1].dts))
                .chain([(
                    source.info.end,
                    source.video_packets.last().and_then(|packet| packet.dts),
                )])
                .collect(),
        });
        Self {
            bad_video,
            bad_ends,
            audio,
            vfr_decode,
        }
    }

    /// Applies cached selection constraints without retaining packet metadata.
    /// Fresh export inspection remains mandatory.
    pub fn validate(&self, clip: &Clip, media: &media::Media, speed: Time) -> Result<()> {
        if self.bad_ends.binary_search(&clip.end).is_ok() {
            return Err("The final video frame does not end at out_pts".into());
        }
        let first_bad = self.bad_video.partition_point(|&pts| pts < clip.start);
        if self
            .bad_video
            .get(first_bad)
            .is_some_and(|&pts| pts < clip.end)
        {
            return Err("Selected video contains unusable packets".into());
        }
        // Native AAC can render uncovered intervals as silence. Enforce
        // complete-packet coverage only when planning a copy, or when
        // validating an existing retimed workflow.
        if let Some(audio) = &self.audio
            && (audio.pcm || speed != Time::ONE)
        {
            let range = if audio.pcm {
                pcm_range(&audio.samples, audio.rate, clip, media.base)?.0
            } else {
                aac_range(&audio.samples, audio.rate, clip, media.base)?
            };
            let first_bad = audio
                .bad_packets
                .partition_point(|&(index, _)| index < range.start);
            if let Some(&(index, ref reason)) = audio.bad_packets.get(first_bad)
                && index < range.end
            {
                return Err(reason.into());
            }
        }
        if let Some(cuts) = &self.vfr_decode {
            let at = |edges: &[(i64, Option<i64>)], pts| {
                edges
                    .binary_search_by_key(&pts, |&(pts, _)| pts)
                    .ok()
                    .and_then(|i| edges[i].1)
            };
            let first = at(&cuts.starts, clip.start).ok_or("The cut has no decode timestamp")?;
            let last = at(&cuts.ends, clip.end).ok_or("Missing decode timestamp")?;
            let decode = scaled_us(media, first, last, speed)?;
            let duration = media
                .timeline_offset(clip.start, clip.end, speed)
                .ok_or(CLOCK_ERROR)?;
            check_decode_end(decode, duration)?;
        }
        Ok(())
    }
}

fn frame_time(frames: i64, rate: Time) -> Result<i64> {
    Time::integer(frames)
        .checked_div(rate)
        .and_then(|time| time.scaled(MICROS))
        .ok_or_else(|| CLOCK_ERROR.into())
}

impl PlannedClip {
    /// Clip-relative PTS in microseconds; audio-bearing video keeps its clock.
    pub fn presentation(&self, source: &Index, pts: i64) -> Result<i64> {
        if source.info.audio.is_some() {
            return ticks_us(source.info.base, pts)?
                .checked_sub(ticks_us(source.info.base, self.clip.start)?)
                .ok_or_else(|| CLOCK_ERROR.into());
        }
        scaled_us(&source.info, self.clip.start, pts, self.speed)
    }

    /// Clip-relative DTS from picture ordinal for CFR or scaled native DTS.
    pub fn decode(&self, source: &Index, ordinal: usize) -> Result<i64> {
        if let Some(grid) = self.grid {
            return frame_time(ordinal as i64, grid);
        }
        let first = source.video_packets[self.video.start]
            .dts
            .ok_or("The cut has no decode timestamp")?;
        let current = source.video_packets[self.video.start + ordinal]
            .dts
            .ok_or("Missing decode timestamp")?;
        scaled_us(&source.info, first, current, self.speed)
    }
}

fn scaled_us(media: &media::Media, start: i64, end: i64, speed: Time) -> Result<i64> {
    media
        .timeline_offset(start, end, speed)
        .and_then(|time| time.scaled(MICROS))
        .ok_or_else(|| CLOCK_ERROR.into())
}

fn check_decode_end(last_dts: i64, duration: Time) -> Result<()> {
    // A clip's rounded span can be as short as the floor of its exact
    // duration, depending on its position in a mixed timeline.
    let (num, den) = duration
        .checked_mul(Time::integer(MICROS))
        .ok_or(CLOCK_ERROR)?
        .parts();
    if last_dts >= num / den {
        return Err(DECODE_OVERLAP.into());
    }
    Ok(())
}

/// Converts source ticks to rounded microseconds with checked arithmetic.
pub(crate) fn ticks_us(base: Time, pts: i64) -> Result<i64> {
    base.checked_mul(Time::integer(pts))
        .and_then(|time| time.scaled(MICROS))
        .ok_or_else(|| CLOCK_ERROR.into())
}

#[cfg(test)]
mod edit_cut_tests {
    use super::*;

    #[test]
    fn cached_audio_selection_uses_complete_frames_and_exact_pcm_samples() {
        let base = Time::new(1, 48000).unwrap();
        let clip = Clip {
            id: 1,
            source: "audio".into(),
            start: 1024,
            end: 3072,
        };
        assert_eq!(
            aac_range(&[0, 1024, 2048, 3072, 4096], 48000, &clip, base).unwrap(),
            1..3
        );
        let short = Clip {
            start: 1025,
            end: 2050,
            ..clip
        };
        assert!(aac_range(&[0, 1024, 2048, 3072, 4096], 48000, &short, base).is_err());
        assert_eq!(
            pcm_range(&[0, 1024, 2048, 3072, 4096], 48000, &short, base).unwrap(),
            (1..3, 1025, 2050)
        );
    }
}
