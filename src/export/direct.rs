//! Stream planned video in decode order without exposing FFmpeg types to
//! the parent applications. The worker owns all native resources.
use super::*;

/// A single staged file. Methods are called in order and any failure aborts
/// the job, including errors while flushing the muxer.
pub trait VideoWriter: Sized {
    /// Create a seekable file in the worker's private directory.
    fn create(output: &Path, muxer: &str, rate: Time, metadata: &Metadata) -> Result<Self>;
    /// Reopen the original input and skip exactly this many video packets.
    fn select(&mut self, source: &Path, stream: usize, skip: usize) -> Result<()>;
    /// Copy the next compressed picture using the planned microsecond clock.
    fn packet(&mut self, pts: i64, dts: i64, duration: i64) -> Result<()>;
    /// Write the trailer and close before independent inspection.
    fn finish(self) -> Result<()>;
}

/// Decide before writing. Audio, retiming, declaration changes and chapters
/// still need the segmented path during the initial rollout.
pub(super) fn eligible(plan: &Plan, metadata: &Metadata) -> bool {
    matches!(plan.mode, Mode::Copy | Mode::Video)
        && !metadata.chapters
        && plan.declaration.is_none()
        && plan
            .clips
            .iter()
            .all(|c| c.grid.is_some() && c.speed == Time::ONE)
}

/// Use the same decode lead and clip-relative clocks as verification. The
/// cumulative clip endpoint absorbs fractional-frame rounding at each join.
pub(super) fn write<W: VideoWriter>(
    plan: &Plan,
    edit: &Edit,
    output: &Path,
    muxer: &str,
    metadata: &Metadata,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<i64> {
    let delay = video_delay(plan, cancel)?;
    let mut writer = W::create(output, muxer, plan.rate, metadata)?;
    let total: usize = plan.clips.iter().map(|c| c.video.len()).sum();
    let mut done = 0;
    let mut last = 20;
    for clip in &plan.clips {
        media::check_cancel(cancel)?;
        let source = &plan.sources[&clip.clip.source];
        writer.select(
            &edit.sources[&clip.clip.source].path,
            source.video.index,
            clip.video.start,
        )?;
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
            writer.packet(
                clip.start.checked_add(pts).ok_or("Video PTS overflow")?,
                clip.start
                    .checked_add(decode)
                    .and_then(|t| t.checked_sub(delay))
                    .ok_or("Video DTS overflow")?,
                duration,
            )?;
            done += 1;
            let percent = 20 + (done * 55 / total) as u8;
            if percent > last {
                progress(percent);
                last = percent;
            }
        }
    }
    writer.finish()?;
    Ok(delay)
}
