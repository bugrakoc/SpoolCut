//! Explicit audio policy and sample-clock verification for additional tracks.
use super::*;
mod native;
use std::path::PathBuf;

/// Export consent is per invocation. Loading a project never authorizes encoding.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    /// Resolve native AAC after inspecting CLI input.
    Auto,
    /// Preserve the original timeline streams and reject audio retiming.
    Copy,
    /// Discard audio and apply the verified video-only clock.
    Video,
    /// Retain native audio within the existing source cuts.
    Audio,
    /// Decode native AAC on the timeline sample clock.
    Native { only: bool, smooth: bool },
    /// Copy a complete externally supplied PCM track from time zero.
    Replace(PathBuf),
    /// Render selected source intervals to 48 kHz signed 24-bit PCM.
    Encode { preserve_pitch: bool },
}

impl Mode {
    /// Native AAC defaults for the two output scopes.
    pub const PCM: Self = Self::Native {
        only: false,
        smooth: false,
    };
    /// Render only the selected audio.
    pub const WAV: Self = Self::Native {
        only: true,
        smooth: false,
    };
    /// Whether the native sample-clock renderer owns this output.
    pub fn native(&self) -> bool {
        matches!(self, Self::Native { .. })
    }

    /// Audio-only modes omit pictures from the final file.
    pub fn audio_only(&self) -> bool {
        matches!(self, Self::Audio | Self::Native { only: true, .. })
    }

    pub(super) fn processed(&self) -> bool {
        matches!(
            self,
            Self::Replace(_) | Self::Native { .. } | Self::Encode { .. }
        )
    }
}

/// Headerless little-endian samples owned by the export staging directory.
#[derive(Clone)]
pub(crate) struct Track {
    pub(super) path: PathBuf,
    pub(super) rate: i64,
    pub(super) channels: usize,
    pub(super) samples: i64,
    /// Maximum bytes in track.raw and its concurrent decoder or filter output.
    pub(super) render_peak: u128,
    digest: Vec<u8>,
}

fn parameters(stream: &media::Stream) -> Result<(i64, usize)> {
    let rate = stream
        .field("sample_rate")
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|r| (8000..=192000).contains(r))
        .ok_or("Expected 8–192 kHz audio")?;
    let channels = stream
        .field("channels")
        .as_u64()
        .filter(|c| matches!(c, 1 | 2))
        .ok_or("Expected mono or stereo audio")? as usize;
    if stream
        .field("channel_layout")
        .as_str()
        .is_some_and(|s| s != if channels == 1 { "mono" } else { "stereo" })
    {
        return Err("Unsupported channel layout".into());
    }
    Ok((rate, channels))
}

impl Track {
    /// Share the renderer's rounded edit boundaries with storage preflight.
    /// The final endpoint uses the exact timeline duration.
    fn encoded_end(&self, clip: &PlannedClip, last: bool) -> Result<i64> {
        if last {
            Ok(self.samples)
        } else {
            media::sample_at(
                Time::new(1, MICROS).unwrap(),
                clip.start + clip.duration,
                self.rate,
            )
        }
    }

    pub(super) fn input(&self, cmd: &mut Command) {
        cmd.args([
            "-protocol_whitelist",
            "file",
            "-f",
            "s24le",
            "-ar",
            &self.rate.to_string(),
            "-ac",
            &self.channels.to_string(),
            "-i",
        ])
        .arg(&self.path);
    }
    /// Byte count defines PCM duration even when the muxer regroups packets.
    fn coverage(&self, stream: &media::Stream, packets: &[&Packet], mkv: bool) -> Result<()> {
        if stream.codec_name.as_deref() != Some("pcm_s24le")
            || parameters(stream)? != (self.rate, self.channels)
        {
            return Err("Expected matching 24-bit little-endian PCM".into());
        }
        let base = stream.base()?;
        let mut count = 0i64;
        for packet in packets {
            let bytes = packet.bytes()?;
            let block = self.channels * 3;
            let expected = Time::new(count, self.rate)
                .and_then(|t| t.checked_div(base))
                .ok_or("Audio clock overflow")?
                .round();
            if count == 0 && packet.pts != Some(0) {
                return Err("PCM must start at zero".into());
            }
            if !packet.usable()
                || packet.dts != packet.pts
                || !bytes.is_multiple_of(block)
                || packet
                    .pts
                    .is_none_or(|pts| pts.abs_diff(expected) > u64::from(mkv))
            {
                return Err("PCM packet gap, overlap or alignment error".into());
            }
            count = count
                .checked_add((bytes / block) as i64)
                .ok_or("Audio length overflow")?;
        }
        if count != self.samples {
            return Err(format!(
                "Expected {} samples, got {count}. Correct the audio duration before exporting.",
                self.samples
            ));
        }
        Ok(())
    }
    pub(super) fn verify(
        &self,
        path: &Path,
        stream: &media::Stream,
        packets: &[&Packet],
        muxer: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.coverage(stream, packets, muxer == "matroska")?;
        // WAV has one implicit stream and no default disposition flag.
        if (muxer != "wav" && !media::default_stream(stream))
            || digest(path, cancel)? != self.digest
        {
            return Err("PCM sample payload or disposition changed".into());
        }
        Ok(())
    }
}

fn digest(path: &Path, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut command = media::ffmpeg();
    media::input(&mut command, path)?;
    command.args([
        "-map", "0:a:0", "-c", "copy", "-f", "hash", "-hash", "sha256", "-",
    ]);
    media::execute(command, cancel, 4096)
}

/// Require exact sample representability for replacement, with no implicit
/// endpoint correction. Encoding rounds cumulative boundaries only once.
pub(crate) fn specification(plan: &Plan, cancel: &AtomicBool) -> Result<Option<Track>> {
    let mut track = Track {
        path: PathBuf::new(),
        rate: 48000,
        channels: 2,
        samples: 0,
        render_peak: 0,
        digest: vec![],
    };
    match &plan.mode {
        Mode::Replace(path) => {
            process::local_input(path)?;
            let meta = media::metadata(path, cancel)?;
            let [stream] = meta.streams.as_slice() else {
                return Err("Select a single audio-only PCM track".into());
            };
            (track.rate, track.channels) = parameters(stream)?;
            track.samples = plan
                .exact_duration
                .checked_mul(Time::integer(track.rate))
                .and_then(|t| t.whole())
                .ok_or("Timeline duration is not an exact number of replacement samples")?;
            let packets = media::packets(path, false, cancel)?;
            track.coverage(
                stream,
                &packets.iter().collect::<Vec<_>>(),
                process::media_format(path)? == "matroska",
            )?;
        }
        Mode::Encode { .. } | Mode::Native { .. } => {
            let native = plan.mode.native();
            let preserve_pitch = matches!(
                plan.mode,
                Mode::Encode {
                    preserve_pitch: true
                }
            );
            let mut decoded = std::collections::HashMap::new();
            for (i, clip) in plan.clips.iter().enumerate() {
                let source = &plan.sources[&clip.clip.source];
                let stream = source
                    .info
                    .details
                    .as_ref()
                    .and_then(|d| d.audio.as_ref())
                    .ok_or("No source audio to encode")?;
                let (rate, channels) = parameters(stream)?;
                if native {
                    if stream.codec_name.as_deref() != Some("aac") || clip.speed != Time::ONE {
                        return Err("PCM conversion requires native-speed AAC. Use Audio only lossless copy for PCM.".into());
                    }
                    if let std::collections::hash_map::Entry::Vacant(slot) =
                        decoded.entry(&clip.clip.source)
                    {
                        let (_, samples) = native::coverage(source)
                            .map_err(|e| format!("{} clip {}: {e}", clip.clip.source, i + 1))?;
                        slot.insert(samples);
                    }
                    track.rate = rate;
                } else if !preserve_pitch {
                    rate_filter(clip.speed, rate)?;
                }
                track.channels = channels;
                let start = media::sample_at(source.info.base, clip.clip.start, rate)?;
                let end = media::sample_at(source.info.base, clip.clip.end, rate)?;
                if native {
                    track.samples = clip
                        .exact_end
                        .scaled(rate)
                        .ok_or("Audio duration overflow")?;
                    // Switching sources deletes the previous decode. Only the
                    // rendered prefix exists alongside this complete source.
                    let samples = track.samples as u128 + decoded[&clip.clip.source] as u128;
                    track.render_peak = track.render_peak.max(samples * channels as u128 * 3);
                    continue;
                }
                // Stream copy can represent a gap at an AAC join. A
                // continuous filter would collapse it and shift later audio.
                if stream.codec_name.as_deref() == Some("aac") {
                    let first = source
                        .audio_samples
                        .partition_point(|s| *s <= start)
                        .saturating_sub(1);
                    let limit = source.audio_samples.partition_point(|s| *s < end);
                    for i in first..limit.min(source.audio_packets.len()) {
                        let packet_end = source.audio_samples[i]
                            .checked_add(1024)
                            .ok_or("AAC clock overflow")?;
                        if packet_end < end && source.audio_samples[i + 1] != packet_end {
                            return Err(
                                "Cannot encode across a discontinuous AAC sample clock".into()
                            );
                        }
                    }
                }
                if source.audio_samples.first().is_none_or(|p| *p > start)
                    || source.audio_samples.last().is_none_or(|p| *p < end)
                {
                    return Err("Audio does not cover the selected interval".into());
                }
            }
            let list =
                settings::capabilities(if native { "-decoders" } else { "-filters" }, cancel)?;
            let required: &[&str] = if native {
                &["aac"]
            } else {
                &[
                    "atrim",
                    "asetpts",
                    "aresample",
                    "apad",
                    if preserve_pitch { "atempo" } else { "asetrate" },
                ]
            };
            for &feature in required {
                if !list.split_whitespace().any(|s| s == feature) {
                    return Err(format!("FFmpeg lacks {feature}"));
                }
            }
            if !settings::capabilities("-encoders", cancel)?
                .split_whitespace()
                .any(|s| s == "pcm_s24le")
            {
                return Err("FFmpeg lacks PCM encoder".into());
            }
            if !native {
                track.samples = plan
                    .exact_duration
                    .scaled(track.rate)
                    .ok_or("Audio duration overflow")?;
                let mut previous = 0;
                for (i, clip) in plan.clips.iter().enumerate() {
                    let end = track.encoded_end(clip, i + 1 == plan.clips.len())?;
                    let length = end
                        .checked_sub(previous)
                        .filter(|n| *n >= 0)
                        .ok_or("Invalid encoded audio length")?;
                    // audio.raw survives until its last byte is appended.
                    let samples = end as u128 + length as u128;
                    track.render_peak = track.render_peak.max(samples * track.channels as u128 * 3);
                    previous = end;
                }
            }
        }
        Mode::Audio if plan.sources.values().any(|s| s.audio.is_none()) => {
            return Err("No audio on this timeline".into());
        }
        _ => return Ok(None),
    }
    Ok(Some(track))
}

/// Use an intermediate rate divisible by the speed denominator. Rounding
/// asetrate directly would accumulate clock error over long fractional edits.
fn rate_filter(speed: Time, rate: i64) -> Result<String> {
    let (num, den) = speed.parts();
    let multiple = (rate - 1) / den + 1;
    let input = den
        .checked_mul(multiple)
        .filter(|r| *r <= 384000)
        .ok_or("Unsupported intermediate sample rate")?;
    let output = num
        .checked_mul(multiple)
        .filter(|r| *r <= 768000)
        .ok_or("Unsupported audio speed")?;
    Ok(format!("aresample={input},asetrate={output}"))
}

/// Render each selected source interval independently so tempo filters
/// cannot pull samples across an edit. Only encoding allows tail fitting.
pub(super) fn stage(
    plan: &Plan,
    edit: &Edit,
    parent: &Path,
    prepared: Option<Track>,
    cancel: &AtomicBool,
) -> Result<Option<Track>> {
    let Some(mut track) = prepared else {
        return Ok(None);
    };
    track.path = parent.join("track.raw");
    if let Mode::Replace(path) = &plan.mode {
        track.digest = digest(path, cancel)?;
        let mut cmd = media::ffmpeg();
        media::input(&mut cmd, path)?;
        cmd.args(["-map", "0:a:0", "-c", "copy", "-f", "s24le"])
            .arg(&track.path);
        media::execute(cmd, cancel, 4096)?;
    } else if plan.mode.native() {
        native::render(plan, edit, &mut track, cancel)?;
    } else if matches!(plan.mode, Mode::Encode { .. }) {
        let preserve_pitch = matches!(
            plan.mode,
            Mode::Encode {
                preserve_pitch: true
            }
        );
        let io = |e: std::io::Error| e.to_string();
        let mut output = File::create(&track.path).map_err(io)?;
        let mut hash = Sha256::new();
        let mut previous = 0;
        for (n, clip) in plan.clips.iter().enumerate() {
            let source = &plan.sources[&clip.clip.source];
            source.check_source(&edit.sources[&clip.clip.source].path)?;
            let start = media::sample_at(source.info.base, clip.clip.start, source.audio_rate)?;
            let stop = media::sample_at(source.info.base, clip.clip.end, source.audio_rate)?;
            let mut filter = format!("atrim=start_pts={start}:end_pts={stop},asetpts=PTS-STARTPTS");
            let length = {
                let next = track.encoded_end(clip, n + 1 == plan.clips.len())?;
                let length = next - previous;
                previous = next;
                let speed = clip.speed.seconds();
                let tempo = if preserve_pitch {
                    if speed < 0.5 {
                        format!("atempo=0.5,atempo={}", speed * 2.)
                    } else {
                        format!("atempo={speed}")
                    }
                } else {
                    rate_filter(clip.speed, source.audio_rate)?
                };
                filter.push_str(&format!(
                    ",{tempo},aresample=48000,apad=whole_len={length},atrim=end_sample={length}"
                ));
                length
            };
            let part = parent.join("audio.raw");
            let mut cmd = media::ffmpeg();
            cmd.arg("-copyts");
            media::input(&mut cmd, &edit.sources[&clip.clip.source].path)?;
            cmd.args([
                "-map",
                "0:a:0",
                "-af",
                &filter,
                "-ac",
                &track.channels.to_string(),
                "-ar",
                &track.rate.to_string(),
                "-c:a",
                "pcm_s24le",
                "-f",
                "s24le",
            ])
            .arg(&part);
            media::execute(cmd, cancel, 4096)?;
            let mut input = File::open(&part).map_err(io)?;
            let expected = u64::try_from(length)
                .ok()
                .and_then(|n| n.checked_mul(3 * track.channels as u64))
                .ok_or("Encoded audio length overflow")?;
            if input.metadata().map_err(io)?.len() != expected {
                return Err("Encoded sample count mismatch".into());
            }
            let mut buf = [0; 65536];
            loop {
                media::check_cancel(cancel)?;
                let size = input.read(&mut buf).map_err(io)?;
                if size == 0 {
                    break;
                }
                hash.update(&buf[..size]);
                output.write_all(&buf[..size]).map_err(io)?;
            }
            drop(input);
            fs::remove_file(part).map_err(io)?;
        }
        track.digest = format!("SHA256={}\n", hex(&hash.finalize())).into_bytes();
    }
    Ok(Some(track))
}
