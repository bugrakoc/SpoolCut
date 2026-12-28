//! Stream planned video in decode order without exposing FFmpeg types to
//! the parent applications. The worker owns all native resources.
use super::*;

/// A single staged file. Methods are called in order and any failure aborts
/// the job, including errors while flushing the muxer.
pub trait VideoWriter: Sized {
    /// Create a seekable file in the worker's private directory.
    fn create(output: &Path, muxer: &str, rate: Time, metadata: &Metadata) -> Result<Self>;
    /// Install the validated decoder record before writing the header.
    fn configuration(&mut self, record: &[u8]) -> Result<()>;
    /// Add a validated Matroska chapter with exact nanosecond boundaries.
    fn chapter(&mut self, start: i64, end: i64, title: &str) -> Result<()>;
    /// Configure packed signed 24-bit little-endian audio before video selection.
    fn pcm(&mut self, rate: i64, channels: usize) -> Result<()>;
    /// Submit one whole AAC frame (None) or packed PCM on the sample clock.
    fn audio(&mut self, pts: i64, pcm: Option<&[u8]>) -> Result<()>;
    /// Select AAC first (Some indicates whether its first frame is delayed),
    /// then video (None) to finalize the header. Skip by stream ordinal.
    fn select(
        &mut self,
        source: &Path,
        stream: usize,
        skip: usize,
        aac_delayed: Option<bool>,
    ) -> Result<()>;
    /// Copy the next compressed picture using the planned microsecond clock.
    fn packet(&mut self, pts: i64, dts: i64, duration: i64) -> Result<()>;
    /// Write the trailer and close before independent inspection.
    fn finish(self) -> Result<()>;
}

/// A conformed CFR grid supplies decode order even without initial DTS.
/// Leave incomplete native clocks to the segmented exporter.
pub(super) fn eligible(plan: &Plan) -> bool {
    !plan.mode.audio_only()
        && plan.clips.iter().all(|clip| {
            clip.grid.is_some()
                || plan.sources[&clip.clip.source].video_packets[clip.video.clone()]
                    .iter()
                    .all(|p| p.dts.is_some())
        })
}

/// A continuous sample counter spans cuts even when the copied PCM file
/// changes. Read at most one packet ahead of the current video decode time.
struct Pcm {
    file: File,
    rate: i64,
    block: usize,
    position: i64,
    end: i64,
}

impl Pcm {
    fn open(path: &Path, rate: i64, block: usize, position: i64, samples: i64) -> Result<Self> {
        Ok(Self {
            file: File::open(path).map_err(|e| e.to_string())?,
            rate,
            block,
            position,
            end: position
                .checked_add(samples)
                .ok_or("PCM sample count overflow")?,
        })
    }

    /// A final drain also handles audio after the last reordered picture.
    fn through(
        &mut self,
        writer: &mut impl VideoWriter,
        limit: i64,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let base = Time::new(1, self.rate).ok_or("Invalid PCM rate")?;
        let mut buffer = [0; 1024 * 6];
        while self.position < self.end && ticks_us(base, self.position)? <= limit {
            media::check_cancel(cancel)?;
            let samples = (self.end - self.position).min(1024);
            let data = &mut buffer[..samples as usize * self.block];
            self.file.read_exact(data).map_err(|e| e.to_string())?;
            writer.audio(self.position, Some(data))?;
            self.position += samples;
        }
        Ok(())
    }
}

/// Preserve the source decode lead for native audio timelines. Video-only
/// conformance uses the shared lead derived from the presentation grid.
#[allow(clippy::too_many_arguments)]
pub(super) fn write<W: VideoWriter>(
    plan: &Plan,
    edit: &Edit,
    output: &Path,
    muxer: &str,
    metadata: &Metadata,
    chapters: &[(i64, i64, String)],
    track: Option<&audio::Track>,
    hash: &mut Sha256,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<i64> {
    let delay = video_delay(plan, cancel)?;
    let mut writer = W::create(output, muxer, plan.rate, metadata)?;
    if let Some(target) = plan.declaration {
        // All sources passed the common configuration and codec budget checks.
        // Only the output header changes, never the compressed pictures.
        let first = &plan.sources[&plan.clips[0].clip.source];
        writer.configuration(&video::target_config(first, Some(target))?)?;
    }
    for (start, end, name) in chapters {
        media::check_cancel(cancel)?;
        writer.chapter(*start, *end, name)?;
    }
    let mut pcm = if let Some(track) = track {
        writer.pcm(track.rate, track.channels)?;
        Some(Pcm::open(
            &track.path,
            track.rate,
            3 * track.channels,
            0,
            track.samples,
        )?)
    } else {
        None
    };
    let mut copied = 0;
    let scratch = output.with_extension("pcm");
    let total: usize = plan.clips.iter().map(|c| c.video.len()).sum();
    let mut done = 0;
    let mut last = 20;
    for clip in &plan.clips {
        media::check_cancel(cancel)?;
        let source = &plan.sources[&clip.clip.source];
        let input = &edit.sources[&clip.clip.source].path;
        source.check_source(input)?;
        let mut aac = 0..0;
        let mut offset = 0;
        if let Some(selection) = &clip.pcm {
            if copied == 0 {
                writer.pcm(source.audio_rate, source.pcm_block / 3)?;
            }
            write_pcm(source, clip, input, &scratch, hash, cancel)?;
            pcm = Some(Pcm::open(
                &scratch,
                source.audio_rate,
                source.pcm_block,
                copied,
                selection.count,
            )?);
        } else if let Some(audio) = &source.audio {
            // Anchor each range independently. Counting from the previous
            // packet would close intentional gaps at cuts or within a source.
            aac = clip.audio.clone();
            let origin = media::sample_at(source.info.base, clip.clip.start, source.audio_rate)?;
            offset =
                media::sample_at(Time::new(1, MICROS).unwrap(), clip.start, source.audio_rate)?
                    .checked_sub(origin)
                    .ok_or("AAC offset overflow")?;
            writer.select(
                input,
                audio.index,
                aac.start,
                Some(source.audio_samples[aac.start] > origin),
            )?;
        }
        writer.select(input, source.video.index, clip.video.start, None)?;
        let mut audio_through = |writer: &mut W, limit| -> Result<()> {
            if let Some(pcm) = &mut pcm {
                pcm.through(writer, limit, cancel)?;
            }
            while !aac.is_empty() {
                media::check_cancel(cancel)?;
                let sample = source.audio_samples[aac.start]
                    .checked_add(offset)
                    .ok_or("AAC timestamp overflow")?;
                if ticks_us(Time::new(1, source.audio_rate).unwrap(), sample)? > limit {
                    break;
                }
                writer.audio(sample, None)?;
                aac.start += 1;
            }
            Ok(())
        };
        let packets = &source.video_packets[clip.video.clone()];
        let final_pts = packets
            .iter()
            .filter_map(|p| p.pts)
            .max()
            .ok_or("Missing video PTS")?;
        for (n, packet) in packets.iter().enumerate() {
            media::check_cancel(cancel)?;
            let original = packet.pts.ok_or("Missing video PTS")?;
            let pts = clip.presentation(source, original)?;
            let decode = clip.decode(source, n)?;
            // With reordered pictures the presentation and decode tails
            // can belong to different packets. Constrain both independently.
            let duration = if original == final_pts {
                clip.duration.checked_sub(pts)
            } else if n + 1 == packets.len() {
                clip.duration.checked_sub(decode)
            } else {
                clip.decode(source, n + 1)?.checked_sub(decode)
            }
            .filter(|d| *d > 0)
            .ok_or("Invalid video duration")?;
            let dts = if source.info.audio.is_some() {
                clip.presentation(source, packet.dts.ok_or("Missing video DTS")?)?
            } else {
                decode.checked_sub(delay).ok_or("Video DTS overflow")?
            };
            let dts = clip.start.checked_add(dts).ok_or("Video DTS overflow")?;
            audio_through(&mut writer, dts)?;
            writer.packet(
                clip.start.checked_add(pts).ok_or("Video PTS overflow")?,
                dts,
                duration,
            )?;
            done += 1;
            let percent = 20 + (done * 55 / total) as u8;
            if percent > last {
                progress(percent);
                last = percent;
            }
        }
        if track.is_none() {
            audio_through(&mut writer, i64::MAX)?;
            if let Some(part) = pcm.take() {
                copied = part.end;
                drop(part);
                fs::remove_file(&scratch).map_err(|e| e.to_string())?;
            }
        }
    }
    if let Some(mut track) = pcm {
        track.through(&mut writer, i64::MAX, cancel)?;
    }
    writer.finish()?;
    Ok(delay)
}
