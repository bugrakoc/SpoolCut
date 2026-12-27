//! Native AAC decoding. A raw file has no timestamps, so retain the verified
//! packet clock separately and never infer a gap from the copy selection.
use super::*;
use std::io::{Seek, SeekFrom};

/// Full decoder context, including AAC priming. Reject unexpected frame
/// sizes or dropped packets before using packet ordinals as byte offsets.
struct Decoded {
    file: File,
    first: usize,
    samples: u64,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// Account for the whole priming frame and optional ISO tail discard
/// reported by the demuxer. Other side data cannot prove sample positions.
pub(super) fn coverage(source: &Index) -> Result<(usize, u64)> {
    let first = usize::from(source.audio_packets[0].aac_priming());
    let packets = &source.audio_packets[first..];
    let mut samples = packets.len() as u64 * 1024;
    for (i, p) in packets.iter().enumerate() {
        if p.usable() {
            continue;
        }
        let stream = source
            .info
            .details
            .as_ref()
            .and_then(|d| d.audio.as_ref())
            .ok_or("Missing AAC stream")?;
        if i + 1 == packets.len()
            && stream.base()? == Time::new(1, source.audio_rate).unwrap()
            && let Some(padding) = p.aac_padding(stream)
        {
            samples -= padding;
        } else {
            return Err(format!("Unverified AAC packet at PTS {:?}", p.pts));
        }
    }
    if samples == 0 {
        return Err("No decoded AAC samples".into());
    }
    Ok((first, samples))
}

impl Decoded {
    fn open(
        source: &Index,
        path: &Path,
        raw: &Path,
        block: usize,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let (first, samples) = coverage(source)?;
        let mut cmd = media::ffmpeg();
        media::input(&mut cmd, path)?;
        cmd.args(["-map", "0:a:0", "-c:a", "pcm_s24le", "-f", "s24le"])
            .arg(raw);
        media::execute(cmd, cancel, 4096)?;
        let file = File::open(raw).map_err(io)?;
        let bytes = file.metadata().map_err(io)?.len();
        let expected = samples * block as u64;
        if bytes != expected {
            return Err(format!(
                "AAC decode produced {bytes} bytes, expected {expected}"
            ));
        }
        Ok(Self {
            file,
            first,
            samples,
        })
    }

    /// Fill only intersections with decoded packet coverage. The index
    /// supplies each start independently, including after a timestamp gap.
    fn read(&mut self, source: &Index, start: i64, buf: &mut [u8], block: usize) -> Result<()> {
        buf.fill(0);
        let end = start
            .checked_add((buf.len() / block) as i64)
            .ok_or("Sample overflow")?;
        let starts = &source.audio_samples[..source.audio_packets.len()];
        let first = starts
            .partition_point(|&s| s <= start)
            .saturating_sub(1)
            .max(self.first);
        for (i, &pts) in starts
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|&(_, &p)| p < end)
        {
            let left = start.max(pts);
            let mut stop = pts.checked_add(1024).ok_or("AAC timestamp overflow")?;
            // A full packet duration can include discarded encoder padding.
            // Bound reads by the verified decoded length even in that case.
            if i + 1 == starts.len() {
                let remaining = self.samples - (i - self.first) as u64 * 1024;
                stop = stop.min(pts.saturating_add(remaining as i64));
            }
            // ISO may also trim the last frame in the sample table.
            if i + 1 == starts.len()
                && let Some(duration) = source.audio_packets[i].duration
                && let Some(stream) = source.info.details.as_ref().and_then(|d| d.audio.as_ref())
                && stream.base()? == Time::new(1, source.audio_rate).unwrap()
                && duration > 0
            {
                stop = stop.min(pts.saturating_add(duration));
            }
            let right = end.min(stop);
            if left >= right {
                continue;
            }
            let offset = (i - self.first) as u64 * 1024 + (left - pts) as u64;
            self.file
                .seek(SeekFrom::Start(offset * block as u64))
                .map_err(io)?;
            self.file
                .read_exact(
                    &mut buf[(left - start) as usize * block..(right - start) as usize * block],
                )
                .map_err(io)?;
        }
        Ok(())
    }
}

/// Distances count from the sample touching the join. Each side reaches
/// zero there and unity at the other endpoint. Never overlap two fades.
fn fade(
    buf: &mut [u8],
    block: usize,
    offset: i64,
    length: i64,
    rate: i64,
    incoming: bool,
    outgoing: bool,
) {
    let width = ((rate + 100) / 200).min(if incoming && outgoing {
        length / 2
    } else {
        length
    });
    for (i, frame) in buf.chunks_exact_mut(block).enumerate() {
        let pos = offset + i as i64;
        let distance = if incoming && pos < width {
            pos
        } else if outgoing && pos >= length - width {
            length - 1 - pos
        } else {
            continue;
        };
        let gain =
            0.5 - 0.5 * (std::f64::consts::PI * distance as f64 / (width - 1).max(1) as f64).cos();
        for sample in frame.as_chunks_mut::<3>().0 {
            let value = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
            let scaled = (value as f64 * gain).round() as i32;
            sample.copy_from_slice(&scaled.to_le_bytes()[..3]);
        }
    }
}

/// Adjacent selections share one source cursor, even when the timeline's
/// fractional sample phase differs from the original source phase.
pub(super) fn render(
    plan: &Plan,
    edit: &Edit,
    track: &mut Track,
    cancel: &AtomicBool,
) -> Result<()> {
    let raw = track.path.with_extension("decoded");
    let mut decoded = None;
    let mut output = File::create(&track.path).map_err(io)?;
    let mut hash = Sha256::new();
    let block = track.channels * 3;
    let mut buffer = vec![0; 8192 * block];
    let smooth = matches!(plan.mode, Mode::Native { smooth: true, .. });
    let continuous = |i: usize| {
        let a = &plan.clips[i - 1].clip;
        let b = &plan.clips[i].clip;
        a.source == b.source && a.end == b.start
    };
    let mut previous = 0;
    let mut cursor = 0i64;
    for (i, c) in plan.clips.iter().enumerate() {
        let id = &c.clip.source;
        let source = &plan.sources[id];
        let path = &edit.sources[id].path;
        let context = |e: String| {
            format!(
                "{} clip {} at PTS {}: {e}",
                path.display(),
                i + 1,
                c.clip.start
            )
        };
        if i == 0 || plan.clips[i - 1].clip.source != *id {
            if decoded.take().is_some() {
                fs::remove_file(&raw).map_err(io)?;
            }
            source.check_source(path)?;
            decoded = Some(Decoded::open(source, path, &raw, block, cancel).map_err(context)?);
        }
        let split = i > 0 && continuous(i);
        if !split {
            cursor = media::sample_at(source.info.base, c.clip.start, track.rate)?;
        }
        let end = c
            .exact_end
            .scaled(track.rate)
            .ok_or("Audio duration overflow")?;
        let len = end - previous;
        if len <= 0 {
            return Err(context("Empty PCM selection".into()));
        }
        let mut offset = 0;
        while offset < len {
            media::check_cancel(cancel)?;
            let n = (len - offset).min(8192);
            let buf = &mut buffer[..n as usize * block];
            decoded
                .as_mut()
                .unwrap()
                .read(source, cursor, buf, block)
                .map_err(context)?;
            if smooth {
                fade(
                    buf,
                    block,
                    offset,
                    len,
                    track.rate,
                    i > 0 && !split,
                    i + 1 < plan.clips.len() && !continuous(i + 1),
                );
            }
            hash.update(&*buf);
            output.write_all(buf).map_err(io)?;
            cursor = cursor.checked_add(n).ok_or("Sample overflow")?;
            offset += n;
        }
        previous = end;
    }
    drop(decoded);
    fs::remove_file(raw).map_err(io)?;
    track.digest = format!("SHA256={}\n", hex(&hash.finalize())).into_bytes();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A seven-sample stereo clip must retain its center sample and
    /// both channel signs even when both 5 ms envelopes are shortened.
    #[test]
    fn short_stereo_fades_do_not_overlap() {
        let full = [0, 0, 64, 0, 0, 192];
        let half = [0, 0, 32, 0, 0, 224];
        let mut data = full.repeat(7);
        fade(&mut data, 6, 0, 7, 48000, true, true);
        assert_eq!(
            data,
            [[0; 6], half, full, full, full, half, [0; 6]].concat()
        );
    }
}
