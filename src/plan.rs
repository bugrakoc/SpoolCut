// SPDX-License-Identifier: GPL-3.0-only
//! Packet-level planning for the editor and command line.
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
const NANOS: i64 = 1_000_000_000;
const CLOCK_ERROR: &str = "Timeline timestamp overflows";

pub(crate) struct Pcm {
    pub start: i64,
    pub count: i64,
    pub skip: i64,
}

pub(crate) struct PlannedClip {
    pub clip: Clip,
    pub start: i64,
    pub duration: i64,
    pub video: Range<usize>,
    pub audio: Range<usize>,
    pub pcm: Option<Pcm>,
    pub speed: Time,
    pub grid: Option<Time>,
}

pub(crate) struct Plan {
    pub rate: Time,
    pub duration: i64,
    pub declaration: Option<Declaration>,
    pub clips: Vec<PlannedClip>,
    pub sources: BTreeMap<String, Index>,
}

pub fn inspect(path: &std::path::Path, cancel: &AtomicBool) -> Result<Value> {
    let source = media::read(path, false, cancel)
        .map_err(|error| format!("inspecting {}: {error}", path.display()))?;
    if let Some(reason) = &source.info.preview_only {
        return Err(format!("inspecting {}: {reason}", path.display()));
    }
    Ok(source.json())
}

pub fn plan(edit: &Edit, cancel: &AtomicBool) -> Result<Value> {
    let plan = prepare(edit, false, 0, cancel)?;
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
            if let Some(video) = &plan.sources[&clip.clip.source].video_header {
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

pub(crate) fn prepare(edit: &Edit, hashes: bool, clock: i64, cancel: &AtomicBool) -> Result<Plan> {
    if edit.sequence.clips.is_empty() {
        return Err("project has no clips".into());
    }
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
        let mut index = media::read(&source.path, hashes, cancel)
            .map_err(|error| format!("inspecting {}: {error}", source.path.display()))?;
        if let Some(reason) = &index.info.preview_only {
            return Err(format!("inspecting {}: {reason}", source.path.display()));
        }
        index.inspect_details(&source.path, cancel)?;
        if let Some(first) = reference {
            let first: &Index = &sources[first];
            media::compatible(&first.info, &index.info)?;
        } else {
            reference = Some(clip.source.as_str());
        }
        inspected.insert(
            clip.source.clone(),
            Source {
                path: source.path.clone(),
                media: Some(Arc::new(index.info.clone())),
                problem: None,
            },
        );
        sources.insert(clip.source.clone(), index);
    }
    let mut sequence = edit.sequence.clone();
    sequence.migrate(&inspected)?;
    let rate = sequence
        .rate(&inspected)
        .ok_or("Source nominal FPS is ambiguous or unavailable")?;
    let mut plan = Plan {
        rate,
        duration: 0,
        declaration: None,
        clips: Vec::new(),
        sources,
    };
    let (mut clock_ns, mut grid_frames, mut pcm_samples) = (0i64, 0i64, 0i64);
    for (i, clip) in sequence.clips.iter().enumerate() {
        media::check_cancel(cancel)?;
        let source = &plan.sources[&clip.source];
        let speed = sequence.speed(&inspected, &source.info)?;
        let (planned, duration_ns) = plan_clip(
            source,
            clip,
            rate,
            speed,
            plan.duration,
            clock_ns,
            grid_frames,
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
        grid_frames = if planned.grid.is_some() {
            grid_frames
                .checked_add(planned.video.len() as i64)
                .ok_or(CLOCK_ERROR)?
        } else {
            0
        };
        clock_ns = clock_ns.checked_add(duration_ns).ok_or(CLOCK_ERROR)?;
        plan.duration = plan
            .duration
            .checked_add(planned.duration)
            .ok_or(CLOCK_ERROR)?;
        plan.clips.push(planned);
    }
    plan.declaration = video::select_declaration(&plan, clock, cancel)?;
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
fn plan_clip(
    source: &Index,
    clip: &Clip,
    rate: Time,
    speed: Time,
    start: i64,
    clock_ns: i64,
    grid_frames: i64,
    matroska: bool,
) -> Result<(PlannedClip, i64)> {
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
    let grid = (source.audio.is_none() && source.info.cfr).then_some(rate);
    let audio = source.audio.is_some();
    let duration_ns = if let Some(grid) = grid {
        let cumulative_frames = grid_frames
            .checked_add(video.len() as i64)
            .ok_or(CLOCK_ERROR)?;
        frame_time(cumulative_frames, grid, NANOS)? - frame_time(grid_frames, grid, NANOS)?
    } else {
        let packet = selected.iter().max_by_key(|packet| packet.pts).unwrap();
        if (audio || clip.end == source.info.end)
            && !packet
                .duration
                .filter(|duration| *duration > 0)
                .and_then(|duration| packet.pts?.checked_add(duration))
                .is_some_and(|end| end.abs_diff(clip.end) <= u64::from(matroska))
        {
            return Err("The final video frame does not end at out_pts".into());
        }
        source
            .info
            .delta(clip.start, clip.end)
            .and_then(|time| time.checked_div(speed))
            .and_then(|time| time.scaled(NANOS))
            .ok_or(CLOCK_ERROR)?
    };
    let duration = if audio {
        source
            .info
            .delta(clip.start, clip.end)
            .and_then(|time| time.scaled(MICROS))
            .ok_or(CLOCK_ERROR)?
    } else {
        let end = clock_ns.checked_add(duration_ns).ok_or(CLOCK_ERROR)?;
        Time::new(end, 1000)
            .ok_or(CLOCK_ERROR)?
            .round()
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
        start,
        duration,
        video,
        audio: audio_range,
        pcm,
        speed,
        grid,
    };
    if !audio && grid.is_none() && planned.decode(source, planned.video.len() - 1)? >= duration {
        return Err("video decode timestamps overlap the next clip".into());
    }
    Ok((planned, duration_ns))
}

fn plan_aac(source: &Index, clip: &Clip, matroska: bool) -> Result<Range<usize>> {
    let samples = &source.audio_samples[..source.audio_packets.len()];
    let base = Time::new(1, source.audio_rate).unwrap();
    let start = source
        .info
        .base
        .checked_mul(Time::integer(clip.start))
        .ok_or(CLOCK_ERROR)?;
    let stop = source
        .info
        .base
        .checked_mul(Time::integer(clip.end))
        .ok_or(CLOCK_ERROR)?;
    let first =
        samples.partition_point(|&sample| Time::new(sample, source.audio_rate).unwrap() < start);
    let last = samples.partition_point(|&sample| {
        add_samples(sample, 1024, source.audio_rate).is_ok_and(|end| end <= stop)
    });
    if first >= last
        || add_samples(samples[first], -1024, source.audio_rate)? > start
        || add_samples(samples[last - 1], 2048, source.audio_rate)? < stop
    {
        return Err("Selected audio does not cover the clip within one complete AAC frame".into());
    }
    for i in first..last {
        let packet = &source.audio_packets[i];
        if !packet.usable() {
            return Err("Selected audio contains unusable packets".into());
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
            let expected = source.audio_samples[i + 1]
                .checked_sub(samples[i])
                .and_then(|difference| Time::new(difference, source.audio_rate));
            if actual.is_none()
                || (actual != base.checked_mul(Time::integer(1024)) && actual != expected)
            {
                return Err("Selected audio contains a partial AAC frame".into());
            }
        }
    }
    Ok(first..last)
}

fn add_samples(sample: i64, offset: i64, rate: i64) -> Result<Time> {
    sample
        .checked_add(offset)
        .and_then(|sample| Time::new(sample, rate))
        .ok_or_else(|| CLOCK_ERROR.into())
}

fn plan_pcm(source: &Index, clip: &Clip) -> Result<(Range<usize>, Pcm)> {
    let samples = &source.audio_samples;
    let start = media::sample_at(source.info.base, clip.start, source.audio_rate)?;
    let end = media::sample_at(source.info.base, clip.end, source.audio_rate)?;
    if start < samples[0] || end > *samples.last().unwrap() || end <= start {
        return Err("24-bit PCM does not cover the selected video interval".into());
    }
    let first = samples.partition_point(|&sample| sample <= start) - 1;
    let last = samples.partition_point(|&sample| sample < end);
    if source.audio_packets[first..last]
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
    Ok((first..last, pcm))
}

fn frame_time(frames: i64, rate: Time, resolution: i64) -> Result<i64> {
    Time::integer(frames)
        .checked_div(rate)
        .and_then(|time| time.scaled(resolution))
        .ok_or_else(|| CLOCK_ERROR.into())
}

impl PlannedClip {
    pub fn presentation(&self, source: &Index, pts: i64) -> Result<i64> {
        if source.audio.is_some() {
            return ticks_us(source.info.base, pts)?
                .checked_sub(ticks_us(source.info.base, self.clip.start)?)
                .ok_or_else(|| CLOCK_ERROR.into());
        }
        let offset = source.info.delta(self.clip.start, pts).ok_or(CLOCK_ERROR)?;
        if let Some(grid) = self.grid {
            let frames = offset
                .checked_mul(
                    source
                        .info
                        .nominal
                        .ok_or("Source frame rate is unavailable")?,
                )
                .ok_or(CLOCK_ERROR)?
                .round();
            frame_time(frames, grid, MICROS)
        } else {
            rounded_us(offset, self.speed)
        }
    }

    pub fn decode(&self, source: &Index, ordinal: usize) -> Result<i64> {
        if let Some(grid) = self.grid {
            return frame_time(ordinal as i64, grid, MICROS);
        }
        let first = source.video_packets[self.video.start]
            .dts
            .ok_or("The cut has no decode timestamp")?;
        let current = source.video_packets[self.video.start + ordinal]
            .dts
            .ok_or("Missing decode timestamp")?;
        let offset = source.info.delta(first, current).ok_or(CLOCK_ERROR)?;
        rounded_us(offset, self.speed)
    }
}

fn rounded_us(offset: Time, speed: Time) -> Result<i64> {
    offset
        .checked_div(speed)
        .and_then(|time| time.scaled(NANOS))
        .and_then(|ns| Time::new(ns, 1000))
        .map(Time::round)
        .ok_or_else(|| CLOCK_ERROR.into())
}

pub(crate) fn ticks_us(base: Time, pts: i64) -> Result<i64> {
    base.checked_mul(Time::integer(pts))
        .and_then(|time| time.scaled(MICROS))
        .ok_or_else(|| CLOCK_ERROR.into())
}
