use crate::{
    process::{self, Result},
    timing::Time,
};
use serde::Deserialize;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Media {
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub audio: Option<String>,
    pub nominal: Option<Time>,
    pub base: Time,
    pub start: i64,
    pub end: i64,
    pub frames: Vec<i64>,
    pub boundaries: Vec<i64>,
    pub cfr: bool,
    pub preview_only: Option<String>,
}

impl Media {
    pub fn duration(&self) -> Option<Time> {
        self.delta(self.start, self.end)
    }
    pub fn delta(&self, start: i64, end: i64) -> Option<Time> {
        self.base
            .checked_mul(Time::integer(end.checked_sub(start)?))
    }
    pub fn source_clock(&self, pts: i64) -> Option<Time> {
        self.delta(self.start, pts)
    }
    pub fn label(&self) -> String {
        let audio = self.audio.as_deref().unwrap_or("video only");
        let rate = self.nominal.map_or("unknown rate".into(), |rate| {
            format!("{:.3} fps", rate.seconds())
        });
        let duration = self.duration().map_or(0.0, Time::seconds);
        let timing = if self.preview_only.is_some() {
            "preview only"
        } else if self.cfr {
            "CFR"
        } else {
            "VFR"
        };
        format!(
            "{} × {} · {} / {audio} · {rate} · {duration:.2}s · {timing}",
            self.width,
            self.height,
            self.codec.to_uppercase()
        )
    }
}

#[derive(Deserialize)]
pub struct Packet {
    pub pts: Option<i64>,
    pub dts: Option<i64>,
    pub duration: Option<i64>,
    pub flags: String,
    pub pos: Option<String>,
    pub size: Option<String>,
    pub data_hash: Option<String>,
}

#[derive(Deserialize)]
pub struct Stream {
    pub codec_name: Option<String>,
    codec_type: String,
    pub time_base: String,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    start_pts: Option<i64>,
    duration_ts: Option<i64>,
    width: Option<u32>,
    height: Option<u32>,
    disposition: Option<Disposition>,
    pub extradata: Option<String>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

#[derive(Deserialize)]
struct Probed {
    streams: Vec<Stream>,
}

#[derive(Deserialize)]
struct Packets {
    packets: Vec<Packet>,
}

fn probe(path: &Path) -> Result<Command> {
    let mut command = Command::new(process::tool("ffprobe"));
    command.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-f",
        process::media_format(path)?,
        "-i",
        &process::local_input(path)?,
    ]);
    Ok(command)
}

pub fn streams(path: &Path, cancel: &AtomicBool) -> Result<Vec<Stream>> {
    let mut command = probe(path)?;
    command.args(["-show_streams", "-show_data", "-of", "json"]);
    let data = process::run(command, cancel, Duration::from_secs(20), 1_000_000)?;
    serde_json::from_slice::<Probed>(&data)
        .map(|p| p.streams)
        .map_err(|e| e.to_string())
}

pub fn packets(path: &Path, hash: bool, cancel: &AtomicBool) -> Result<Vec<Packet>> {
    let mut command = probe(path)?;
    command.args([
        "-select_streams",
        "V:0",
        "-show_packets",
        "-show_entries",
        "packet=pts,dts,duration,flags,pos,size,data_hash",
        "-of",
        "json",
    ]);
    if hash {
        command.args(["-show_data_hash", "sha256"]);
    }
    let data = process::run(command, cancel, Duration::from_secs(90), 40_000_000)?;
    serde_json::from_slice::<Packets>(&data)
        .map(|p| p.packets)
        .map_err(|e| e.to_string())
}

pub fn inspect(path: &Path, cancel: &AtomicBool) -> Result<Media> {
    let streams = streams(path, cancel)?;
    let mut video = streams.iter().filter(|stream| {
        stream.codec_type == "video"
            && stream
                .disposition
                .as_ref()
                .is_none_or(|d| d.attached_pic == 0)
    });
    let stream = video.next().ok_or("No video track")?;
    let codec = stream.codec_name.as_deref().ok_or("Unknown video codec")?;
    if !matches!(codec, "h264" | "hevc") {
        return Err(format!("Unsupported video codec {codec}"));
    }
    let audio: Vec<_> = streams
        .iter()
        .filter(|stream| stream.codec_type == "audio")
        .collect();
    let base: Time = stream.time_base.parse()?;
    if base <= Time::ZERO {
        return Err("Invalid video time base".into());
    }
    let packets = packets(path, false, cancel)?;
    let mut frames: Vec<_> = packets.iter().filter_map(|packet| packet.pts).collect();
    frames.sort_unstable();
    let start = *frames.first().ok_or("No video timestamps")?;
    let last = *frames.last().unwrap();
    let tail = packets
        .iter()
        .find(|packet| packet.pts == Some(last))
        .and_then(|packet| packet.duration);
    let end = stream
        .start_pts
        .zip(stream.duration_ts)
        .and_then(|(start, duration)| start.checked_add(duration))
        .filter(|end| *end > last)
        .or_else(|| {
            tail.filter(|duration| *duration > 0)
                .and_then(|duration| last.checked_add(duration))
        })
        .unwrap_or(last);
    let nominal = nominal_rate(stream, &frames, base);
    let cfr = nominal.is_some_and(|rate| {
        let step = Time::ONE
            .checked_div(rate)
            .and_then(|time| time.checked_div(base));
        step.is_some_and(|step| {
            frames
                .iter()
                .copied()
                .chain([end])
                .enumerate()
                .all(|(index, pts)| {
                    step.checked_mul(Time::integer(index as i64))
                        .is_some_and(|expected| {
                            pts.checked_sub(start)
                                .is_some_and(|delta| delta.abs_diff(expected.round()) <= 1)
                        })
                })
        })
    });

    let mut media = Media {
        width: stream.width.unwrap_or(0),
        height: stream.height.unwrap_or(0),
        codec: codec.into(),
        audio: audio.first().and_then(|track| track.codec_name.clone()),
        nominal,
        base,
        start,
        end,
        frames,
        boundaries: Vec::new(),
        cfr,
        preview_only: None,
    };
    let verified = if video.next().is_some()
        || audio.len() > 1
        || audio
            .first()
            .is_some_and(|track| !matches!(track.codec_name.as_deref(), Some("aac" | "pcm_s24le")))
    {
        Err("Unsupported track layout".into())
    } else if process::media_format(path)? != "mov" {
        Err("Matroska packet offsets do not verify closed IDRs in this prototype".into())
    } else {
        boundaries(path, stream, &media, &packets, cancel)
    };
    match verified {
        Ok(points) => media.boundaries = points,
        Err(reason) => media.preview_only = Some(reason),
    }
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(media)
}

fn nominal_rate(stream: &Stream, frames: &[i64], base: Time) -> Option<Time> {
    [&stream.r_frame_rate, &stream.avg_frame_rate]
        .into_iter()
        .filter_map(|text| text.as_ref()?.parse::<Time>().ok())
        .filter(|rate| *rate > Time::ZERO && *rate <= Time::integer(120))
        .find(|rate| {
            let Some(ticks) = Time::ONE
                .checked_div(*rate)
                .and_then(|time| time.checked_div(base))
            else {
                return false;
            };
            let intervals = frames.len().saturating_sub(1);
            intervals > 0
                && frames
                    .windows(2)
                    .filter(|w| {
                        w[1].checked_sub(w[0])
                            .is_some_and(|delta| delta.abs_diff(ticks.round()) <= 1)
                    })
                    .count()
                    * 4
                    >= intervals * 3
        })
}

/// MP4/MOV sample offsets are byte offsets. Require valid avcC/hvcC,
/// complete NAL framing, an IDR as the only VCL type in a key sample,
/// monotonic DTS, and a strict partition in presentation order.
fn boundaries(
    path: &Path,
    stream: &Stream,
    media: &Media,
    packets: &[Packet],
    cancel: &AtomicBool,
) -> Result<Vec<i64>> {
    if media.nominal.is_none()
        || media.end <= *media.frames.last().unwrap()
        || media.frames.len() != packets.len()
        || media.frames.windows(2).any(|w| w[0] == w[1])
        || packets
            .windows(2)
            .any(|w| !matches!((w[0].dts, w[1].dts), (Some(a), Some(b)) if a < b))
        || packets
            .iter()
            .any(|p| p.dts.is_none() || p.flags.contains('C') || p.flags.contains('D'))
    {
        return Err("Ambiguous video timing or invalid packets".into());
    }
    let hevc = media.codec == "hevc";
    let config = stream
        .extradata
        .as_deref()
        .and_then(parse_hexdump)
        .ok_or("Missing decoder configuration")?;
    let length = config
        .get(if hevc { 21 } else { 4 })
        .filter(|_| config.first() == Some(&1))
        .map(|value| usize::from(value & 3) + 1)
        .ok_or("Unsupported decoder configuration")?;
    let mut right = vec![i64::MAX; packets.len() + 1];
    for (index, packet) in packets.iter().enumerate().rev() {
        right[index] = right[index + 1].min(packet.pts.unwrap());
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let (mut left, mut result) = (i64::MIN, Vec::new());
    for (index, packet) in packets.iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Operation cancelled".into());
        }
        let pts = packet.pts.unwrap();
        if packet.flags.contains('K') && left < pts && right[index] == pts {
            let offset = packet
                .pos
                .as_deref()
                .and_then(|v| v.parse().ok())
                .ok_or("Missing sample offset")?;
            let size = packet
                .size
                .as_deref()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|size| (1..=32_000_000).contains(size))
                .ok_or("Invalid sample size")?;
            let mut bytes = vec![0; size];
            file.seek(SeekFrom::Start(offset))
                .and_then(|_| file.read_exact(&mut bytes))
                .map_err(|e| e.to_string())?;
            if closed_idr(&bytes, length, hevc) {
                result.push(pts);
            }
        }
        left = left.max(pts);
    }
    if result.first() != Some(&media.start) {
        return Err("Source does not start at a verified closed IDR".into());
    }
    result.push(media.end);
    Ok(result)
}

fn parse_hexdump(value: &str) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    for line in value.lines().filter(|line| !line.is_empty()) {
        let hex = line.split_once(": ")?.1.split_once("  ")?.0;
        for word in hex.split_whitespace() {
            if !word.len().is_multiple_of(2) {
                return None;
            }
            for byte in word.as_bytes().as_chunks::<2>().0 {
                result.push(u8::from_str_radix(std::str::from_utf8(byte).ok()?, 16).ok()?);
            }
        }
    }
    Some(result)
}

fn closed_idr(mut bytes: &[u8], length: usize, hevc: bool) -> bool {
    let mut idr = false;
    while !bytes.is_empty() {
        let Some((prefix, remaining)) = bytes.split_at_checked(length) else {
            return false;
        };
        let size = prefix
            .iter()
            .fold(0usize, |size, byte| (size << 8) | usize::from(*byte));
        let Some((nal, rest)) = remaining.split_at_checked(size) else {
            return false;
        };
        if nal.len() < if hevc { 3 } else { 2 } || nal[0] & 0x80 != 0 {
            return false;
        }
        let kind = if hevc {
            (nal[0] >> 1) & 63
        } else {
            nal[0] & 31
        };
        if hevc {
            if nal[0] & 1 != 0 || nal[1] != 1 {
                return false;
            }
            match kind {
                19 | 20 => idr = true,
                0..=34 => return false,
                _ => {}
            }
        } else {
            match kind {
                5 => idr = true,
                1..=4 | 7 | 8 | 13..=23 => return false,
                _ => {}
            }
        }
        bytes = rest;
    }
    idr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyflag_is_not_proof() {
        assert!(closed_idr(&[0, 2, 0x65, 0xff], 2, false));
        assert!(!closed_idr(&[0, 2, 0x41, 0xff], 2, false));
        assert!(!closed_idr(&[0, 4, 0x65, 0xff], 2, false));
        assert!(!closed_idr(&[0, 2, 0x65, 0xff, 0, 2, 0x41, 0xff], 2, false));
        assert!(closed_idr(&[0, 3, 38, 1, 0xff], 2, true));
        assert!(!closed_idr(&[0, 3, 42, 1, 0xff], 2, true));
    }
}
