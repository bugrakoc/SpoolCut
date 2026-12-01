//! The only export path is stream copy from the two checked-in video-only
//! demonstration fixtures. Publication requires exact compressed and decoded
//! identity and a verified native-speed packet clock.

use crate::{
    edit::Edit,
    media::{self, Packet},
    process::{self, Result},
    timing::Time,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const ALLOWLIST: &str = include_str!("../tests/media/SHA256SUMS");
const COPY: &[&str] = &["-map", "0:V:0", "-c:v", "copy", "-an", "-sn", "-dn"];

struct Fragment {
    path: PathBuf,
    start: i64,
    end: i64,
    base: Time,
}

#[derive(Debug, PartialEq, Eq)]
struct PacketIdentity {
    pts: Time,
    dts: Time,
    duration: Time,
    hash: String,
}

fn media_command() -> Command {
    let mut command = Command::new(process::tool("ffmpeg"));
    command.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-n"]);
    command
}

fn execute(command: Command, cancel: &AtomicBool) -> Result<Vec<u8>> {
    process::run(command, cancel, Duration::from_secs(45), 2_000_000)
}

fn selected(fragment: &Fragment, offset: Time, cancel: &AtomicBool) -> Result<Vec<PacketIdentity>> {
    let packets = media::packets(&fragment.path, true, cancel)?;
    packets
        .into_iter()
        .filter(|packet| {
            packet
                .pts
                .is_some_and(|pts| (fragment.start..fragment.end).contains(&pts))
        })
        .map(|packet| identity(packet, fragment.base, fragment.start, offset))
        .collect()
}

fn identity(packet: Packet, base: Time, start: i64, offset: Time) -> Result<PacketIdentity> {
    let timestamp = |pts: Option<i64>| -> Result<Time> {
        pts.and_then(|pts| pts.checked_sub(start))
            .and_then(|pts| base.checked_mul(Time::integer(pts)))
            .and_then(|pts| pts.checked_add(offset))
            .ok_or("Missing or unrepresentable packet timestamp".into())
    };
    let duration = base
        .checked_mul(Time::integer(
            packet
                .duration
                .filter(|duration| *duration > 0)
                .ok_or("Invalid packet duration")?,
        ))
        .ok_or("Invalid packet clock")?;
    Ok(PacketIdentity {
        pts: timestamp(packet.pts)?,
        dts: timestamp(packet.dts)?,
        duration,
        hash: packet.data_hash.ok_or("Packet hash missing")?,
    })
}

fn decoded(path: &Path, cancel: &AtomicBool) -> Result<Vec<String>> {
    let mut command = media_command();
    command.args([
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-threads",
        "1",
        "-i",
        &process::local_input(path)?,
        "-map",
        "0:V:0",
        "-threads",
        "1",
        "-fps_mode",
        "passthrough",
        "-f",
        "framemd5",
        "-",
    ]);
    let data = execute(command, cancel)?;
    let text = std::str::from_utf8(&data).map_err(|e| e.to_string())?;
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            line.rsplit_once(',')
                .map(|(_, hash)| hash.trim().to_owned())
                .ok_or("Invalid framemd5 result".into())
        })
        .collect()
}

fn configuration(path: &Path, cancel: &AtomicBool) -> Result<String> {
    let streams = media::streams(path, cancel)?;
    if streams.len() != 1 || streams[0].codec_name.as_deref() != Some("h264") {
        return Err("Expected exactly one H.264 video stream".into());
    }
    streams
        .into_iter()
        .next()
        .and_then(|stream| stream.extradata)
        .ok_or("Missing AVC decoder configuration".into())
}

fn snapshot(input: &Path, target: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut input = File::open(input)
        .map_err(|e| e.to_string())?
        .take(1_000_001);
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    if !ALLOWLIST
        .lines()
        .any(|line| line.split_whitespace().next() == Some(&digest))
    {
        return Err("Experimental stream copy accepts only the reference export-a.mp4 and export-b.mp4 fixtures".into());
    }
    std::fs::write(target, bytes).map_err(|e| e.to_string())
}

pub fn export(edit: &Edit, target: &Path, cancel: &AtomicBool) -> Result<String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    if target.extension().and_then(|ext| ext.to_str()) != Some("mp4") {
        return Err("Choose a new .mp4 destination".into());
    }
    if target.exists() {
        return Err("Destination already exists".into());
    }
    if !(1..=2).contains(&edit.sequence.clips.len()) {
        return Err("The demonstration accepts one or two clips".into());
    }
    let spans = edit.sequence.spans(&edit.sources)?;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::Builder::new()
        .prefix(".spoolcut-slint-export-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let mut concat = String::from("ffconcat version 1.0\n");
    let mut expected = Vec::new();
    let mut expected_frames = Vec::new();
    let mut config = None;
    for (index, (clip, span)) in edit.sequence.clips.iter().zip(&spans).enumerate() {
        let source = &edit.sources[&clip.source];
        let media = source.available()?;
        if span.speed != Time::ONE || media.codec != "h264" || media.audio.is_some() || !media.cfr {
            return Err("The demonstration requires native-speed, video-only CFR H.264".into());
        }
        let clip_start = media
            .source_clock(clip.start)
            .and_then(Time::whole)
            .ok_or("Expected a whole-second fixture cut")?;
        let duration = media
            .delta(clip.start, clip.end)
            .and_then(Time::whole)
            .ok_or("Expected a whole-second fixture duration")?;
        let input = stage.path().join(format!("source-{index}.mp4"));
        snapshot(&source.path, &input, cancel)?;
        let current = configuration(&input, cancel)?;
        if config.as_ref().is_some_and(|known| known != &current) {
            return Err("AVC decoder configurations differ".into());
        }
        config = Some(current);

        let fragment = Fragment {
            path: input,
            start: clip.start,
            end: clip.end,
            base: media.base,
        };
        let identities = selected(&fragment, span.start, cancel)?;
        let all_decoded = decoded(&fragment.path, cancel)?;
        if all_decoded.len() != media.frames.len() || identities.is_empty() {
            return Err(
                "Fixture packet or decoded frame count disagrees with source metadata".into(),
            );
        }
        expected.extend(identities);
        expected_frames.extend(
            media
                .frames
                .iter()
                .zip(all_decoded)
                .filter(|(pts, _)| (clip.start..clip.end).contains(pts))
                .map(|(_, hash)| hash),
        );

        let part = format!("part-{index}.mp4");
        let mut command = media_command();
        command
            .args([
                "-protocol_whitelist",
                "file",
                "-f",
                "mov",
                "-ss",
                &clip_start.to_string(),
                "-i",
                &process::local_input(&fragment.path)?,
                "-t",
                &duration.to_string(),
            ])
            .args(COPY)
            .args(["-video_track_timescale", "24000"])
            .arg(stage.path().join(&part));
        execute(command, cancel)?;
        concat.push_str(&format!("file {part}\nduration {duration}\n"));
    }
    std::fs::write(stage.path().join("parts.ffconcat"), concat).map_err(|e| e.to_string())?;
    let result = stage.path().join("verified.mp4");
    let mut command = media_command();
    command
        .current_dir(stage.path())
        .args([
            "-protocol_whitelist",
            "file",
            "-f",
            "concat",
            "-safe",
            "1",
            "-auto_convert",
            "0",
            "-i",
            "parts.ffconcat",
        ])
        .args(COPY)
        .args(["-video_track_timescale", "24000", "verified.mp4"]);
    execute(command, cancel)?;

    if configuration(&result, cancel)? != config.unwrap() {
        return Err("Output changed AVC configuration".into());
    }
    let media = media::inspect(&result, cancel)?;
    let duration = spans.last().unwrap().end;
    let identities = media::packets(&result, true, cancel)?
        .into_iter()
        .map(|packet| identity(packet, media.base, 0, Time::ZERO))
        .collect::<Result<Vec<_>>>()?;
    if identities != expected || media.duration() != Some(duration) {
        return Err(format!(
            "Output packet identity, count or timing failed verification ({} expected, {} found)",
            expected.len(),
            identities.len()
        ));
    }
    if decoded(&result, cancel)? != expected_frames {
        return Err("Decoded frame identity failed verification".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    let mut publish = tempfile::Builder::new()
        .prefix(".spoolcut-slint-publish-")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let mut verified = File::open(&result).map_err(|e| e.to_string())?;
    std::io::copy(&mut verified, &mut publish)
        .and_then(|_| publish.flush())
        .and_then(|_| publish.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    publish
        .persist_noclobber(target)
        .map_err(|e| format!("Cannot publish verified output: {}", e.error))?;
    Ok(format!(
        "Verified {} copied packets and decoded frames, {:.3}s",
        expected.len(),
        duration.seconds()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Source;
    use std::sync::Arc;

    #[test]
    fn stream_copy_trim_join_cancellation_and_destination() {
        let cancel = AtomicBool::new(false);
        let mut edit = Edit::default();
        for (index, name) in ["export-a.mp4", "export-b.mp4"].into_iter().enumerate() {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/media")
                .join(name);
            let source = Source {
                media: Some(Arc::new(media::inspect(&path, &cancel).unwrap())),
                path,
                problem: None,
            };
            let id = edit.import(source);
            edit.insert(&id, index).unwrap();
        }
        edit.trim(0, true, 24000).unwrap();
        edit.trim(1, false, 48000).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("Unicode ü joined.mp4");
        assert!(
            export(&edit, &target, &cancel)
                .unwrap()
                .contains("96 copied packets")
        );
        let original = std::fs::read(&target).unwrap();
        assert!(export(&edit, &target, &cancel).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), original);
        cancel.store(true, Ordering::Relaxed);
        assert!(export(&edit, &dir.path().join("cancelled.mp4"), &cancel).is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }
}
