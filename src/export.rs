//! Video stream copy and explicit audio handling with verified publication.
//!
//! Probe direct and segmented outputs independently. Muxer success alone is not proof.
use crate::{
    edit::Edit,
    media::{self, Index, Packet},
    plan::{self, Plan, PlannedClip, ticks_us},
    process::{self, Result},
    timing::Time,
    video,
};
pub(crate) mod audio;
mod direct;
pub use direct::VideoWriter;
mod jobs;
pub mod protocol;
mod worker;
use worker::export_with;
mod metadata;
mod settings;
mod space;
pub use audio::Mode;
pub use jobs::{Job, Scope, preflight};
pub use metadata::Metadata;
pub use plan::InspectionCache;
pub use settings::settings_for;
pub use space::Estimate;

pub use settings::{Container, Settings, Summary, settings};
use settings::{available_muxers, check_format};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    ops::Range,
    path::Path,
    process::Command,
    sync::atomic::AtomicBool,
};

const MICROS: i64 = 1_000_000;

/// Successful publication summary and any codec declaration promotion.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Export {
    pub message: String,
    /// Verification evidence for the published file.
    pub report: String,
    pub promotion: Option<serde_json::Value>,
}

/// Exports using the container implied by the requested extension.
pub fn export(edit: &Edit, target: &Path, cancel: &AtomicBool) -> Result<Export> {
    media::check_cancel(cancel)?;
    let format =
        Container::for_path(target).ok_or("Output must have a .mkv, .mp4 or .mov extension")?;
    export_as(edit, format, target, cancel)
}

/// Replans and verifies packet/sample identity, timing and configuration
/// before no-overwrite publication of the selected container.
pub fn export_as(
    edit: &Edit,
    format: Container,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<Export> {
    export_selected(edit, format, target, &Mode::Auto, cancel)
}

/// Publishes only after the selected streams pass independent verification.
pub fn export_selected(
    edit: &Edit,
    format: Container,
    target: &Path,
    mode: &Mode,
    cancel: &AtomicBool,
) -> Result<Export> {
    export_with(
        edit,
        format,
        target,
        mode,
        &Metadata::default(),
        None,
        cancel,
        &mut |_| {},
    )
}

/// Execute a single worker request. Only a private staging name is produced.
/// The caller in the parent process owns the final no-replace operation.
pub fn stage_job<W: VideoWriter>(
    job: protocol::Request,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<Export> {
    let mut snapshot = Edit::default();
    snapshot.sequence = job.sequence;
    for (id, (path, _)) in &job.sources {
        snapshot.sources.insert(
            id.clone(),
            crate::edit::Source::new(path.clone(), None, None),
        );
    }
    let edit = &snapshot;
    let format = job.format;
    let mode = &job.mode;
    let metadata = &job.metadata;
    let expected = job.replacement.as_ref();
    let target = job.target.as_path();
    media::check_cancel(cancel)?;
    format.check_extension(target)?;
    // Replan with hashes: settings feasibility does not authorize copying
    // a potentially changed source.
    let replacement = if let Mode::Replace(path) = mode {
        process::local_input(path)?;
        Some((
            path,
            media::SourceIdentity::read(&File::open(path).map_err(|e| e.to_string())?)?,
        ))
    } else {
        None
    };
    if expected.is_some() && replacement.as_ref().map(|(_, id)| id) != expected {
        return Err("Queued replacement audio changed".into());
    }
    progress(2);
    let mut plan = plan::prepare_mode(edit, true, cancel, mode)?;
    // Compare the inspection used for this plan with the queued snapshot.
    // A path could have been replaced and restored between parent checks.
    for (id, index) in &plan.sources {
        if let Some(expected) = &job.sources[id].1
            && index.info.identity.as_ref() != Some(expected)
        {
            return Err(format!(
                "Source changed or was replaced: {}",
                edit.sources[id].path.display()
            ));
        }
    }
    let mode = &plan.mode;
    plan.declaration = check_format(&plan, format, &available_muxers(cancel)?, cancel)?;
    progress(20);
    let reference = &plan.sources[&plan.clips[0].clip.source];
    let muxer = format.muxer();
    // The worker owns scratch cleanup even if the parent's pipe closes.
    let stage = tempfile::Builder::new()
        .prefix(".spoolcut-")
        .tempdir_in(&job.stage)
        .map_err(|error| error.to_string())?;
    let parent = process::resolved_path(stage.path()).map_err(|error| error.to_string())?;
    let annotations = metadata.prepare(edit, format, &plan)?;
    let estimate = space::estimate(&plan, format, &annotations)?;
    let direct = estimate.direct;
    estimate.check(space::available(&parent)?)?;
    let manifest = parent.join("timeline.ffconcat");
    let mut pcm_hash = Sha256::new();
    let output = parent.join(format!("output.{}", format.extension()));
    let prepared = plan.track.take();
    let track = audio::stage(&plan, edit, &parent, prepared, cancel)?;
    let delay = if direct {
        direct::write::<W>(
            &plan,
            edit,
            &output,
            muxer,
            metadata,
            &annotations.chapters,
            track.as_ref(),
            &mut pcm_hash,
            cancel,
            progress,
        )?
    } else if mode.native() && mode.audio_only() {
        0
    } else {
        stage_segments(&plan, edit, &manifest, &mut pcm_hash, cancel, progress)?
    };
    let pcm_hash = pcm_hash.finalize();
    if !direct {
        progress(65);
        join(
            &annotations,
            &plan,
            &manifest,
            &output,
            muxer,
            false,
            track.as_ref(),
            cancel,
        )?;
    }
    progress(80);
    // Only a duration mismatch permits an audio-bearing tail retry;
    // structural or payload errors fail immediately.
    if let Some(error) = verify(
        &plan,
        &output,
        muxer,
        delay,
        &pcm_hash,
        track.as_ref(),
        cancel,
    )? {
        if direct || reference.info.audio.is_none() {
            return Err(error);
        }
        fs::remove_file(&output).map_err(|error| error.to_string())?;
        join(
            &annotations,
            &plan,
            &manifest,
            &output,
            muxer,
            true,
            track.as_ref(),
            cancel,
        )?;
        if let Some(error) = verify(
            &plan,
            &output,
            muxer,
            delay,
            &pcm_hash,
            track.as_ref(),
            cancel,
        )? {
            return Err(error);
        }
    }
    progress(95);
    annotations.verify(&output, cancel)?;
    let size = fs::metadata(&output).map_err(|e| e.to_string())?.len();
    // Recheck source identity after copying and before publication.
    for (id, source) in &plan.sources {
        source.check_source(&edit.sources[id].path)?;
    }
    media::check_cancel(cancel)?;
    if let Some((path, identity)) = replacement
        && !identity.matches(path)
    {
        return Err("Replacement audio changed during export".into());
    }
    publish(&output, &job.stage.join("verified"))?;
    let count: usize = plan
        .clips
        .iter()
        .map(|clip| {
            if mode.audio_only() {
                clip.audio.len()
            } else {
                clip.video.len() + clip.audio.len()
            }
        })
        .sum();
    let pictures: usize = plan.clips.iter().map(|c| c.video.len()).sum();
    let video = if mode.audio_only() {
        "omitted".to_string()
    } else {
        format!("{pictures} copied packets, payload hashes, configuration and timing checked")
    };
    let video = if direct {
        format!("{video} (direct remux)")
    } else {
        video
    };
    let audio = match mode {
        Mode::Native { smooth, .. } => format!(
            "AAC decoded to 24-bit PCM (smooth cuts {smooth}), sample clock and bytes checked against rendered PCM"
        ),
        Mode::Encode { preserve_pitch } => format!(
            "encoded 48 kHz PCM (preserve pitch {preserve_pitch}), sample clock and bytes checked against rendered PCM, not source identity"
        ),
        Mode::Replace(_) => {
            "replacement PCM, sample clock and bytes checked against replacement".into()
        }
        _ if reference.audio.is_none() => "omitted".into(),
        _ if reference.pcm_block != 0 => {
            "copied PCM, sample coverage and sample bytes checked".into()
        }
        _ => "copied AAC, retained packet hashes and timing checked".into(),
    };
    let chapters = if metadata.chapters {
        edit.sequence.markers.len()
    } else {
        0
    };
    let report = format!(
        "Published {}\n{} · {} clips · {} FPS · {} s\nEstimated {} bytes · verified file {} bytes\nEstimated peak {} bytes on destination filesystem\nVideo — {video}\nAudio — {audio}\nDeclaration promotion — {}\nVerified chapter count for requested markers — {chapters}\nTitle — {}\nAuthor — {}\nDescription — {}\nStaged media verified before publication. No playback or perceptual quality test.\n",
        target.display(),
        format.label(),
        plan.clips.len(),
        plan.rate,
        plan.exact_duration,
        estimate.output,
        size,
        estimate.peak(),
        plan.promotion()
            .map_or_else(|| "none".into(), |v| v.to_string()),
        metadata.title,
        metadata.author,
        metadata.description
    );
    Ok(Export {
        report,
        message: match mode {
            Mode::Native { .. } => {
                format!("Audio encoded to 24-bit PCM. Saved {}", target.display())
            }
            Mode::Encode { .. } => format!(
                "{count} video packets copied. Audio encoded to 24-bit PCM. Saved {}",
                target.display()
            ),
            Mode::Replace(_) => format!(
                "{count} video packets and replacement PCM copied. Saved {}",
                target.display()
            ),
            _ => format!("{count} copied packets. Saved {}", target.display()),
        },
        promotion: plan.promotion(),
    })
}

/// Stage the video-bearing concat inputs used by copy and video exports.
/// Standalone WAV conversion reads the source audio directly.
fn stage_segments(
    plan: &Plan,
    edit: &Edit,
    manifest: &Path,
    pcm_hash: &mut Sha256,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<i64> {
    let parent = manifest.parent().ok_or("Missing staging directory")?;
    let mut listing = File::create(manifest).map_err(|error| error.to_string())?;
    listing
        .write_all(b"ffconcat version 1.0\n")
        .map_err(|error| error.to_string())?;

    let mut opts = Command::new(process::tool("ffmpeg"));
    opts.args(["-hide_banner", "-h", "bsf=setts"]);
    let help = media::execute(opts, cancel, 30_000)?;
    // Detect setts option support in the installed FFmpeg build.
    let prescale = String::from_utf8_lossy(&help).contains("-prescale ");
    let only = plan.mode.audio_only();
    let delay = if only { 0 } else { video_delay(plan, cancel)? };
    for (i, clip) in plan.clips.iter().enumerate() {
        media::check_cancel(cancel)?;
        let index = &plan.sources[&clip.clip.source];
        let source = &edit.sources[&clip.clip.source].path;
        index.check_source(source)?;
        let name = if clip.pcm.is_some() {
            format!("{i}.mov")
        } else {
            format!("{i}.mp4")
        };
        let part = parent.join(&name);
        write_clip(
            index, clip, source, &part, pcm_hash, delay, prescale, only, cancel,
        )
        .map_err(|error| format!("Copying clip {}: {error}", i + 1))?;
        if let Some(declaration) = plan.declaration {
            video::patch(&part, index, declaration)?;
        }
        // Windows uses quoted absolute URLs; other platforms use relative
        // names controlled by the staging directory.
        #[cfg(windows)]
        let name = {
            let absolute = part.to_str().ok_or("Staged path is not valid UTF-8")?;
            format!("'file:{}'", absolute.replace('\'', "'\\''"))
        };
        writeln!(
            listing,
            "file {name}\n{}duration {}",
            if only { "inpoint 0\n" } else { "" },
            ffmpeg_time(clip.duration)
        )
        .map_err(|error| error.to_string())?;
        // Weight the copy phase by timeline duration. Reserve the rest
        // for audio, joining, verification (including retries) and publication.
        let fraction = (clip.start + clip.duration) as f64 / plan.duration as f64;
        progress(20 + (35.0 * fraction) as u8);
    }
    listing.flush().map_err(|error| error.to_string())?;
    drop(listing);

    Ok(delay)
}

/// Publishes via a same-filesystem hard link that fails if the name exists.
#[cfg(not(windows))]
fn publish(staged: &Path, target: &Path) -> Result<()> {
    fs::hard_link(staged, target)
        .map_err(|error| format!("Publishing {}: {error}", target.display()))
}

/// Publishes using a move without replacement or cross-volume flags.
#[cfg(windows)]
fn publish(staged: &Path, target: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
    }

    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let destination = process::resolved_path(parent)
        .map_err(|error| error.to_string())?
        .join(target.file_name().ok_or("Missing output file name")?);
    let path = |name: &Path| {
        name.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    // The CLI can create its staging directory under an ordinary Win32 path
    // longer than MAX_PATH. MoveFileExW needs the verbatim spelling too.
    let source = process::resolved_path(staged).map_err(|error| error.to_string())?;
    let from = path(&source);
    let to = path(&destination);
    // Both buffers are NUL-terminated and remain alive for the call. No replace or cross-volume flags.
    // SAFETY: Both pointers refer to live NUL-terminated UTF-16 buffers.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(format!(
            "Publishing {}: {}",
            target.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").unwrap();
    }
    encoded
}

/// Selects a half-open packet range by ordinal, not approximate seeking.
fn select(range: &Range<usize>) -> String {
    format!("noise=drop=lt(n\\,{})+gte(n\\,{})", range.start, range.end)
}

/// Formats integer microseconds without floating-point rounding.
fn ffmpeg_time(micros: i64) -> String {
    let (sign, magnitude) = (if micros < 0 { "-" } else { "" }, micros.unsigned_abs());
    format!(
        "{sign}{}.{:06}",
        magnitude / MICROS as u64,
        magnitude % MICROS as u64
    )
}

/// Prevent automatic negative timestamp shifting. Each caller selects
/// metadata and chapter mapping explicitly.
fn output_options(command: &mut Command, format: &str, path: &Path) {
    command
        .args(["-c", "copy", "-avoid_negative_ts", "disabled", "-f", format])
        .arg(path);
}

fn copy_output(mut command: Command, format: &str, path: &Path, cancel: &AtomicBool) -> Result<()> {
    output_options(&mut command, format, path);
    media::execute(command, cancel, 4096)?;
    Ok(())
}

/// Refuses unexpected copy warnings; narrow exceptions require timing
/// or cover-art evidence.
fn copy_source(
    mut command: Command,
    format: &str,
    path: &Path,
    source: &Path,
    aac_durations_set: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    command.args(["-map_metadata", "-1", "-map_chapters", "-1"]);
    output_options(&mut command, format, path);
    let diagnostics = process::diagnostics(
        command,
        cancel,
        std::time::Duration::from_secs(300),
        1_000_000,
    )?;
    let text = String::from_utf8_lossy(&diagnostics);
    let mut cover_art = false;
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let known_warning = |prefix: &str, message: &str| {
            line.strip_prefix(prefix)
                .and_then(|line| line.split_once("] "))
                .is_some_and(|(address, suffix)| !address.contains(']') && suffix == message)
        };
        if aac_durations_set
            && (known_warning("[mp4 @ ", "track 1: codec frame size is not set")
                || known_warning("[mp4 @ ", "track 0: codec frame size is not set"))
        {
            continue;
        }
        if known_warning("[in#0 @ ", "stream 0, timescale not set")
            || known_warning("[mov,mp4,m4a,3gp,3g2,mj2 @ ", "stream 0, timescale not set")
        {
            cover_art = true;
        } else {
            return Err(format!("FFmpeg reported a source-copy warning: {line}"));
        }
    }
    if cover_art {
        crate::iso::verify_cover_art(source)?;
    }
    Ok(())
}

/// Finds a shared decode lead sufficient to keep video-only DTS before PTS.
fn video_delay(plan: &Plan, cancel: &AtomicBool) -> Result<i64> {
    let mut delay = 0i64;
    for clip in &plan.clips {
        let source = &plan.sources[&clip.clip.source];
        if source.info.audio.is_none() {
            for (ordinal, packet) in source.video_packets[clip.video.clone()].iter().enumerate() {
                media::check_cancel(cancel)?;
                let gap = clip
                    .decode(source, ordinal)?
                    .checked_sub(clip.presentation(source, packet.pts.unwrap())?)
                    .ok_or("Decode lead overflow")?;
                if gap > 0 {
                    delay = delay.max(gap.checked_add(1).ok_or("Decode lead overflow")?);
                }
            }
        }
    }
    Ok(delay)
}

/// Selects packets and rewrites only video-only timestamps/durations.
/// CFR uses a picture grid; VFR scales native intervals.
fn video_filter(source: &Index, clip: &PlannedClip, delay: i64, prescale: bool) -> Result<String> {
    let mut filter = select(&clip.video);
    if source.info.audio.is_some() {
        return Ok(filter);
    }
    if let Some(grid) = clip.grid {
        let (num, den) = grid.parts();
        let (source_num, source_den) = source
            .info
            .nominal
            .ok_or("Missing nominal frame rate")?
            .parts();
        let period = format!("({den}*1000000/{num})");
        filter += &format!(
            ",setts=pts=round((PTS-STARTPTS)*TB*{source_num}/{source_den})*{period}:dts=N*{period}-{delay}:duration={period}:time_base=1/1000000"
        );
    } else {
        let (num, den) = clip.speed.parts();
        let scale = format!("(TB*1000000*{den}/{num})");
        filter += &format!(
            ",setts=pts=(PTS-STARTPTS)*{scale}:dts=(DTS-STARTDTS)*{scale}-{delay}:duration=DURATION*{scale}:time_base=1/1000000"
        );
    }
    if prescale {
        filter += ":prescale=1";
    }
    Ok(filter)
}

/// Selects complete AAC frames and reconstructs their sample clock,
/// preserving verified gaps rather than inserting new samples.
fn audio_filter(source: &Index, clip: &PlannedClip, prescale: bool) -> Result<String> {
    let mut filter = select(&clip.audio);
    let origin = media::sample_at(source.info.base, clip.clip.start, source.audio_rate)?;
    let offset = source.audio_samples[clip.audio.start]
        .checked_sub(origin)
        .ok_or("AAC offset overflow")?;
    filter += &format!(",setts=ts={offset}+N*1024");
    for i in clip.audio.start + 1..clip.audio.end {
        let gap = source.audio_samples[i]
            .checked_sub(source.audio_samples[i - 1])
            .and_then(|diff| diff.checked_sub(1024))
            .ok_or("AAC gap overflow")?;
        if gap > 0 {
            filter += &format!("+gte(N\\,{})*{gap}", i - clip.audio.start);
        }
    }
    filter += &format!(":duration=1024:time_base=1/{}", source.audio_rate);
    if prescale {
        filter += ":prescale=1";
    }
    Ok(filter)
}

fn tag(source: &Index) -> &'static str {
    if source.info.codec == "hevc" {
        "hvc1"
    } else {
        "avc1"
    }
}

/// Copies one clip into an ISO segment; PCM uses extracted sample bytes.
#[allow(clippy::too_many_arguments)]
fn write_clip(
    source: &Index,
    clip: &PlannedClip,
    input: &Path,
    output: &Path,
    hash: &mut Sha256,
    delay: i64,
    prescale: bool,
    only: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut command = media::ffmpeg();
    command.args(["-v", "warning"]);
    let offset = if source.info.audio.is_some() {
        ticks_us(source.info.base, clip.clip.start)?
            .checked_neg()
            .ok_or("Clip offset overflow")?
    } else {
        0
    };
    command.args([
        "-copyts",
        "-itsoffset",
        &ffmpeg_time(offset),
        "-guess_layout_max",
        "0",
    ]);
    if source.raw_iso_timing {
        command.args(media::RAW_ISO_TIMING);
    }
    media::input(&mut command, input)?;
    if clip.pcm.is_some() {
        command.args(["-v", "error"]);
        let pcm = output.with_extension("pcm");
        write_pcm(source, clip, input, &pcm, hash, cancel)?;
        let layout = if source.pcm_block == 3 {
            "mono"
        } else {
            "stereo"
        };
        command
            .args([
                "-protocol_whitelist",
                "file",
                "-f",
                "s24le",
                "-ar",
                &source.audio_rate.to_string(),
                "-ch_layout",
                layout,
                "-i",
            ])
            .arg(pcm);
    }
    if !only {
        command.args([
            "-map",
            &format!("0:{}", source.video.index),
            "-tag:v",
            tag(source),
            "-bsf:v",
            &video_filter(source, clip, delay, prescale)?,
        ]);
    }
    if let Some(audio) = &source.audio {
        if clip.pcm.is_some() {
            command.args(["-map", "1:a:0"]);
        } else {
            command.args([
                "-map",
                &format!("0:{}", audio.index),
                "-bsf:a",
                &audio_filter(source, clip, prescale)?,
            ]);
        }
    }
    command.args([
        "-movflags",
        "+frag_keyframe+delay_moov+default_base_moof",
        "-use_editlist",
        "1",
        "-movie_timescale",
        "1000000",
    ]);
    if !only {
        command.args(["-video_track_timescale", "1000000"]);
    }
    copy_source(
        command,
        if clip.pcm.is_some() { "mov" } else { "mp4" },
        output,
        input,
        source.audio.is_some() && clip.pcm.is_none(),
        cancel,
    )
}

/// Verifies extracted PCM packet hashes, slices exact samples and hashes
/// the retained byte stream for final verification.
fn write_pcm(
    source: &Index,
    clip: &PlannedClip,
    input: &Path,
    target: &Path,
    hash: &mut Sha256,
    cancel: &AtomicBool,
) -> Result<()> {
    let pcm = clip.pcm.as_ref().ok_or("Missing PCM selection")?;
    let extracted = target.with_extension("packets");
    let mut command = media::ffmpeg();
    command.args(["-v", "warning"]);
    command.args(["-guess_layout_max", "0"]);
    media::input(&mut command, input)?;
    command.args([
        "-map",
        &format!("0:{}", source.audio.as_ref().unwrap().index),
        "-bsf:a",
        &select(&clip.audio),
    ]);
    copy_source(command, "s24le", &extracted, input, false, cancel)?;
    let mut file = File::open(&extracted).map_err(|error| error.to_string())?;
    let mut output = File::create(target).map_err(|error| error.to_string())?;
    let bytes = |samples| {
        usize::try_from(samples)
            .ok()
            .and_then(|samples| samples.checked_mul(source.pcm_block))
            .ok_or("PCM slice is too large")
    };
    let (mut skip, mut remaining) = (bytes(pcm.skip)?, bytes(pcm.count)?);
    for packet in &source.audio_packets[clip.audio.clone()] {
        media::check_cancel(cancel)?;
        let size = packet.bytes()?;
        if size > 32_000_000 || skip >= size {
            return Err("Invalid PCM packet or sample offset".into());
        }
        let mut payload = vec![0; size];
        file.read_exact(&mut payload)
            .map_err(|error| error.to_string())?;
        // Verify before slicing so changed data cannot become expected output.
        let actual = format!("SHA256:{}", hex(&Sha256::digest(&payload)));
        if packet.data_hash.as_deref() != Some(&actual) {
            return Err("Extracted PCM packet payload changed".into());
        }
        let count = (size - skip).min(remaining);
        let slice = &payload[skip..skip + count];
        output.write_all(slice).map_err(|error| error.to_string())?;
        hash.update(slice);
        remaining -= count;
        skip = 0;
    }
    if remaining != 0 || file.read(&mut [0]).map_err(|error| error.to_string())? != 0 {
        return Err("Extracted PCM sample count changed".into());
    }
    output.flush().map_err(|error| error.to_string())?;
    drop(file);
    fs::remove_file(extracted).map_err(|error| error.to_string())?;
    Ok(())
}

/// Concatenates staged segments without automatic codec conversion.
#[allow(clippy::too_many_arguments)]
fn join(
    annotations: &metadata::Annotations,
    plan: &Plan,
    manifest: &Path,
    output: &Path,
    muxer: &str,
    correct_tail: bool,
    track: Option<&audio::Track>,
    cancel: &AtomicBool,
) -> Result<()> {
    let first = &plan.clips[0];
    let reference = &plan.sources[&first.clip.source];
    let mut command = media::ffmpeg();
    if plan.mode.native() && plan.mode.audio_only() {
        track.ok_or("Missing rendered audio")?.input(&mut command);
        annotations.apply(&mut command, output, false)?;
        command.args(["-map", "0:a:0"]);
        return copy_output(command, muxer, output, cancel);
    }
    // Without a picture at zero FFmpeg would rebase the first retained
    // packet and erase the intentional leading AAC gap.
    if plan.mode.audio_only() {
        command.arg("-copyts");
    }
    command.args(["-protocol_whitelist", "file", "-f", "concat", "-safe"]);
    #[cfg(windows)]
    command
        .args(["0", "-auto_convert", "0", "-i"])
        .arg(manifest);
    #[cfg(not(windows))]
    command.current_dir(manifest.parent().unwrap()).args([
        "1",
        "-auto_convert",
        "0",
        "-i",
        "timeline.ffconcat",
    ]);
    if let Some(track) = track {
        track.input(&mut command);
    }
    annotations.apply(&mut command, output, track.is_some())?;
    if track.is_some() {
        command.args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-disposition:v:0",
            "default",
            "-disposition:a:0",
            "default",
        ]);
    } else if plan.mode != Mode::Audio {
        command.args(["-map", "0:v:0", "-disposition:v:0", "default"]);
    }
    if reference.audio.is_some() {
        command.args(["-map", "0:a:0", "-disposition:a:0", "default"]);
    }
    // Video-only output always sets the tail; audio-bearing output uses
    // this correction only after a duration mismatch.
    if plan.mode != Mode::Audio && (reference.info.audio.is_none() || correct_tail) {
        command.args(["-bsf:v", &final_video_filter(plan)?]);
    }
    if matches!(muxer, "mov" | "mp4" | "ipod") {
        command.args(["-movie_timescale", "1000000", "-use_editlist", "1"]);
        if !plan.mode.audio_only() {
            command.args([
                "-video_track_timescale",
                if muxer == "mov" { "60000" } else { "1000000" },
                "-tag:v",
                tag(reference),
            ]);
        }
        if reference.audio.is_some() && reference.pcm_block == 0 {
            let first_audio = Time::new(
                reference.audio_samples[first.audio.start],
                reference.audio_rate,
            )
            .unwrap();
            let first_video = reference
                .info
                .base
                .checked_mul(Time::integer(first.clip.start))
                .ok_or("Timestamp overflow")?;
            // Fragmented parts can demux with unknown AAC durations, even
            // at zero start offset. The ISO edit list can then exclude the
            // last packet. Restore the planned whole-frame duration in
            // sample ticks without rewriting PTS, DTS or gaps at joins.
            command.args(["-bsf:a", "setts=duration=1024"]);
            if first_audio > first_video {
                command.args(["-movflags", "+frag_keyframe+delay_moov+default_base_moof"]);
            }
        }
    }
    copy_output(command, muxer, output, cancel)
}

/// Constrains presentation and decode-order tails without changing payloads.
/// The last presented picture need not be the last decoded picture.
fn final_video_filter(plan: &Plan) -> Result<String> {
    let last = plan.clips.last().unwrap();
    let source = &plan.sources[&last.clip.source];
    let before: usize = plan.clips[..plan.clips.len() - 1]
        .iter()
        .map(|clip| clip.video.len())
        .sum();
    let count = last.video.len();
    let last_frame = source.video_packets[last.video.clone()]
        .iter()
        .enumerate()
        .max_by_key(|(_, packet)| packet.pts)
        .unwrap()
        .0;
    let presented = before + last_frame;
    let end = plan.duration;
    let duration = if source.info.audio.is_none() {
        let decoded = before + count - 1;
        let tail = last
            .duration
            .checked_sub(last.decode(source, count - 1)?)
            .ok_or("Video tail overflow")?;
        format!(
            "if(eq(N,{presented}),max(0,{end}-PTS),if(eq(N,{decoded}),{tail},min(DURATION,max(0,{end}-PTS))))"
        )
    } else {
        format!("if(eq(N,{presented}),max(0,{end}-PTS),min(DURATION,max(0,{end}-PTS)))")
    };
    Ok(format!(
        "setts=pts=PTS:dts=DTS:duration='{}'",
        duration.replace(',', "\\,")
    ))
}

/// Probes output independently. Ok(Some(reason)) is a duration mismatch;
/// Err is a non-retryable verification failure.
#[allow(clippy::too_many_arguments)]
fn verify(
    plan: &Plan,
    path: &Path,
    muxer: &str,
    delay: i64,
    pcm_hash: &[u8],
    track: Option<&audio::Track>,
    cancel: &AtomicBool,
) -> Result<Option<String>> {
    let reference = &plan.sources[&plan.clips[0].clip.source];
    let matroska = muxer == "matroska";
    let output = media::metadata(path, cancel)?;
    let only_audio = plan.mode.audio_only();
    if output.streams.len()
        != usize::from(!only_audio) + usize::from(reference.audio.is_some() || track.is_some())
    {
        return Err("Output has an unexpected stream layout".into());
    }
    let video = &output.streams[0];
    let audio = output.streams.get(usize::from(!only_audio));
    for (actual, expected) in output.streams.iter().zip(
        std::iter::once(&reference.video)
            .skip(usize::from(only_audio))
            .chain(reference.audio.iter()),
    ) {
        let codec = expected
            .codec_name
            .as_deref()
            .ok_or("Missing source codec")?;
        let config = actual.configuration()?;
        if actual.codec_type != expected.codec_type
            || actual.codec_name.as_deref() != Some(codec)
            // WAV has one implicit audio stream and no default disposition flag.
            || (muxer != "wav" && !media::default_stream(actual))
            || !media::configuration_matches(
                codec,
                &if actual.codec_type == "video" {
                    video::target_config(reference, plan.declaration)?
                } else {
                    expected.configuration()?
                },
                &config,
            )?
        {
            return Err(format!(
                "Output {} codec, disposition or decoder configuration changed",
                actual.codec_type
            ));
        }
        if actual.codec_type == "video"
            && !matroska
            && !media::valid_output_tag(actual, codec, &config)?
        {
            return Err("Output video has an incompatible ISO codec tag".into());
        }
        if actual.codec_type == "audio" {
            let expected_layout = if reference.pcm_block == 3 {
                Some("mono")
            } else if reference.pcm_block == 6 {
                Some("stereo")
            } else {
                expected.field("channel_layout").as_str()
            };
            let actual_layout = actual.field("channel_layout").as_str();
            if actual.field("sample_rate") != expected.field("sample_rate")
                || actual.field("channels") != expected.field("channels")
                || (actual_layout != expected_layout
                    && !(reference.pcm_block != 0 && matroska && actual_layout.is_none()))
            {
                return Err("Output audio parameters changed".into());
            }
        }
    }
    let actual_duration = output
        .format
        .duration
        .as_deref()
        .and_then(|duration| {
            let (seconds, fraction) = duration.split_once('.')?;
            if fraction.len() != 6 {
                return None;
            }
            seconds
                .parse::<i64>()
                .ok()?
                .checked_mul(MICROS)?
                .checked_add(fraction.parse().ok()?)
        })
        .ok_or("Output duration is unavailable")?;

    let packets = media::packets(path, true, cancel)?;
    let mut video_packets = Vec::new();
    let mut audio_packets = Vec::new();
    for packet in &packets {
        if !only_audio && packet.stream_index == video.index {
            video_packets.push(packet);
        } else if audio.is_some_and(|stream| packet.stream_index == stream.index) {
            audio_packets.push(packet);
        } else {
            return Err("Unexpected output stream".into());
        }
    }
    let video_base = video.base()?;
    let audio_base = audio
        .map(media::Stream::base)
        .transpose()?
        .unwrap_or(Time::ONE);
    // Clock tolerances account for quantization, not payload/count changes.
    let video_tolerance = if matroska {
        1001
    } else {
        ticks_us(video_base, 1)? as u64 + 2
    };
    let audio_tolerance = if matroska {
        1001
    } else {
        ticks_us(audio_base, 2)? as u64
    };
    let (mut vi, mut ai) = (0, 0);
    let (mut last_dts, mut last_pts) = (None, None);
    let mut pts = HashSet::new();
    let mut presentation = Vec::new();
    for clip in &plan.clips {
        let source = &plan.sources[&clip.clip.source];
        let source_start = ticks_us(source.info.base, clip.clip.start)?;
        if !only_audio {
            for (ordinal, original) in source.video_packets[clip.video.clone()].iter().enumerate() {
                media::check_cancel(cancel)?;
                let actual = *video_packets.get(vi).ok_or("Missing output video packet")?;
                let relative = clip.presentation(source, original.pts.unwrap())?;
                let expected = clip
                    .start
                    .checked_add(relative)
                    .ok_or("Video timestamp overflow")?;
                let actual_pts = verify_packet(
                    original,
                    actual,
                    video_base,
                    expected,
                    video_tolerance,
                    "Video",
                )?;
                presentation.push((expected, actual_pts));
                if !pts.insert(actual.pts.unwrap()) {
                    return Err("Output video presentation timestamps collide".into());
                }
                last_pts = Some(last_pts.map_or(actual_pts, |pts: i64| pts.max(actual_pts)));
                if let Some(dts) = actual.dts {
                    if actual.pts.unwrap() < dts || last_dts.is_some_and(|previous| previous >= dts)
                    {
                        return Err("Output video decode timestamps are inconsistent".into());
                    }
                    last_dts = Some(dts);
                    if !matroska && source.info.audio.is_none() {
                        let expected = i128::from(clip.start)
                            + i128::from(clip.decode(source, ordinal)?)
                            - i128::from(delay);
                        if (i128::from(ticks_us(video_base, dts)?) - expected).unsigned_abs()
                            > u128::from(video_tolerance)
                        {
                            return Err("Output video decode clock changed".into());
                        }
                    }
                } else if !matroska || last_dts.is_some() {
                    return Err("Output video lost a decode timestamp".into());
                }
                vi += 1;
            }
        }
        if source.pcm_block == 0 {
            for ordinal in clip.audio.clone() {
                let actual = *audio_packets.get(ai).ok_or("Missing output audio packet")?;
                let sample_base = Time::new(1, source.audio_rate).unwrap();
                let expected = ticks_us(sample_base, source.audio_samples[ordinal])?
                    .checked_sub(source_start)
                    .and_then(|time| time.checked_add(clip.start))
                    .ok_or("Audio timestamp overflow")?;
                verify_packet(
                    &source.audio_packets[ordinal],
                    actual,
                    audio_base,
                    expected,
                    audio_tolerance,
                    "Audio",
                )?;
                if !matroska
                    && actual.duration.is_some_and(|d| {
                        audio_base.checked_mul(Time::integer(d))
                            != Time::new(1024, source.audio_rate)
                    })
                    && ai + 1 < audio_packets.len()
                    && source.audio_samples[ordinal + 1] - source.audio_samples[ordinal] == 1024
                {
                    let next = audio_packets[ai + 1].pts.ok_or("Missing audio timestamp")?;
                    if next.checked_sub(actual.pts.unwrap()) != actual.duration {
                        return Err("AAC sample duration changed".into());
                    }
                }
                if actual.dts != actual.pts {
                    return Err("Output audio decode clock changed".into());
                }
                ai += 1;
            }
        }
    }
    // Exhaust both sequences to detect extras. PCM may be repacketized,
    // so verify its samples and aggregate hash separately.
    if let Some(track) = track {
        track.verify(
            path,
            audio.ok_or("Missing PCM")?,
            &audio_packets,
            muxer,
            cancel,
        )?;
        ai = audio_packets.len();
    }
    if vi != video_packets.len() || (reference.pcm_block == 0 && ai != audio_packets.len()) {
        return Err("Output contains extra packets".into());
    }
    if reference.pcm_block != 0 {
        verify_pcm(
            plan,
            path,
            reference,
            &audio_packets,
            audio_base,
            matroska,
            pcm_hash,
            cancel,
        )?;
    } else if !matroska && reference.audio.is_some() {
        let tail = audio_packets
            .last()
            .and_then(|packet| packet.duration)
            .and_then(|duration| audio_base.checked_mul(Time::integer(duration)));
        let full_frame = if tail.is_some() {
            tail == Time::new(1024, reference.audio_rate)
        } else {
            crate::iso::aac_durations(path, reference.audio_rate, ai, cancel)?.last() == Some(&1024)
        };
        if !full_frame {
            return Err("verifying joined output: output trims the final AAC frame".into());
        }
    }
    if only_audio {
        // WAV duration follows the rounded absolute timeline endpoint.
        if let Some(track) = track {
            let expected = ticks_us(audio_base, track.samples)?;
            if actual_duration.abs_diff(expected) > 1 {
                return Err("Rendered WAV duration changed".into());
            }
            return Ok(None);
        }
        // Whole AAC packets can leave an uncovered edge shorter than one
        // frame. Verify the actual audio endpoint independently of video.
        let end = if reference.pcm_block == 0 {
            let packet = audio_packets.last().ok_or("Empty AAC output")?;
            ticks_us(audio_base, packet.pts.ok_or("Missing AAC timestamp")?)?
                .checked_add(ticks_us(Time::new(1, reference.audio_rate).unwrap(), 1024)?)
                .ok_or("AAC duration overflow")?
        } else {
            plan.duration
        };
        // For fragmented ISO audio FFprobe can report the span from the
        // first packet rather than the endpoint from zero. The packet checks
        // above already require the exact planned leading offset and gaps.
        let tolerance = if matroska { 2000 } else { 1000 };
        if actual_duration.abs_diff(end) > tolerance {
            let span_matches = if !matroska && reference.pcm_block == 0 {
                let first = audio_packets[0].pts.ok_or("Missing AAC timestamp")?;
                end.checked_sub(ticks_us(audio_base, first)?)
                    .is_some_and(|span| actual_duration.abs_diff(span) <= tolerance)
            } else {
                false
            };
            if !span_matches {
                return Err("Audio-only duration changed".into());
            }
        }
        return Ok(None);
    }
    let tolerance = if reference.info.audio.is_some() {
        2000
    } else if matroska {
        1000
    } else {
        25
    };
    if actual_duration.abs_diff(plan.duration) > tolerance
        || last_pts.is_none_or(|last| last >= actual_duration)
    {
        return Ok(Some(format!(
            "Output duration is {actual_duration} µs, expected {} µs",
            plan.duration
        )));
    }
    // Decode-order packet duration can describe the decode clock for B
    // pictures. Compare adjacent presentation boundaries instead, including
    // the track endpoint when ISO supplies a separate video duration.
    if !matroska && video_packets.iter().all(|p| p.pts == p.dts) {
        // With no composition offsets the ISO sample duration and next
        // presentation boundary must agree in the native track clock.
        for pair in video_packets.windows(2) {
            if let Some(duration) = pair[0].duration
                && pair[1].pts.unwrap().checked_sub(pair[0].pts.unwrap()) != Some(duration)
            {
                return Err("ISO sample duration disagrees with the presentation clock".into());
            }
        }
    }
    presentation.sort_unstable();
    let end = video
        .duration_ts
        .map(|d| ticks_us(video_base, d))
        .transpose()?
        .unwrap_or(actual_duration);
    presentation.push((plan.duration, end));
    for pair in presentation.windows(2) {
        let planned = i128::from(pair[1].0) - i128::from(pair[0].0);
        let actual = i128::from(pair[1].1) - i128::from(pair[0].1);
        let margin = if pair[1].0 == plan.duration {
            tolerance + video_tolerance
        } else {
            video_tolerance * 2
        };
        if actual <= 0 || actual.abs_diff(planned) > u128::from(margin) {
            return Err(format!(
                "Video presentation duration changed at {} µs ({planned} to {actual})",
                pair[0].0
            ));
        }
    }
    video::verify_output(
        plan,
        &video_packets,
        video_base,
        matroska,
        actual_duration,
        cancel,
    )?;
    Ok(None)
}

/// Requires matching payload hash, size and key flag, usable framing and
/// a presentation timestamp within the allowed clock tolerance.
fn verify_packet(
    original: &Packet,
    actual: &Packet,
    base: Time,
    expected: i64,
    tolerance: u64,
    stream: &str,
) -> Result<i64> {
    let pts = ticks_us(base, actual.pts.ok_or("Output packet has no PTS")?)?;
    if !actual.usable()
        || actual.key() != original.key()
        || actual.size != original.size
        || original.data_hash.is_none()
        || actual.data_hash != original.data_hash
    {
        return Err(format!("{stream} packet payload or framing changed"));
    }
    if pts.abs_diff(expected) > tolerance {
        return Err(format!(
            "{stream} timestamp changed (expected {expected} µs, got {pts} µs)"
        ));
    }
    Ok(pts)
}

/// Verifies PCM by sample count, contiguous clock and aggregate SHA-256,
/// allowing packet boundaries to change without altering audio bytes.
#[allow(clippy::too_many_arguments)]
fn verify_pcm(
    plan: &Plan,
    path: &Path,
    source: &Index,
    packets: &[&Packet],
    output_base: Time,
    matroska: bool,
    expected_hash: &[u8],
    cancel: &AtomicBool,
) -> Result<()> {
    let sample_base = Time::new(1, source.audio_rate).unwrap();
    let tolerance = if matroska {
        1001
    } else {
        ticks_us(output_base, 1)? as u64
    };
    let mut count = 0i64;
    for packet in packets {
        let size = packet.bytes()?;
        let pts = ticks_us(
            output_base,
            packet.pts.ok_or("Output PCM packet has no PTS")?,
        )?;
        if !packet.usable()
            || !size.is_multiple_of(source.pcm_block)
            || packet.dts != packet.pts
            || pts.abs_diff(ticks_us(sample_base, count)?) > tolerance
        {
            return Err("Output PCM packet or timestamp changed".into());
        }
        count = count
            .checked_add((size / source.pcm_block) as i64)
            .ok_or("PCM sample count overflow")?;
    }
    let expected_count = plan.clips.iter().try_fold(0i64, |total, clip| {
        total
            .checked_add(clip.pcm.as_ref().unwrap().count)
            .ok_or("PCM sample count overflow")
    })?;
    if count != expected_count {
        return Err("Output PCM sample count changed".into());
    }
    let mut command = media::ffmpeg();
    media::input(&mut command, path)?;
    command.args([
        "-map", "0:a:0", "-c", "copy", "-f", "hash", "-hash", "sha256", "-",
    ]);
    let actual = media::execute(command, cancel, 4096)?;
    let expected = format!("SHA256={}", hex(expected_hash));
    if actual.trim_ascii() != expected.as_bytes() {
        return Err("Output PCM payload changed".into());
    }
    Ok(())
}
