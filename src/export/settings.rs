//! Stream-copy capabilities and the planned output summary.
use crate::{
    edit::Edit,
    media,
    plan::{self, Plan},
    process::{self, Result},
    timing::Time,
    video,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

/// Supported output containers.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Matroska,
    Mp4,
    QuickTime,
    M4a,
    Wav,
    Mka,
}

impl Container {
    pub const ALL: [Self; 6] = [
        Self::Matroska,
        Self::Mp4,
        Self::QuickTime,
        Self::M4a,
        Self::Wav,
        Self::Mka,
    ];
    pub const VIDEO: [Self; 3] = [Self::Matroska, Self::Mp4, Self::QuickTime];

    /// The copy planner accepts only AAC-LC and 24-bit PCM. Raw ADTS
    /// cannot represent the packet offsets and gaps allowed at AAC cuts.
    fn choices(plan: &Plan) -> &'static [Self] {
        if plan.mode.native() && plan.mode.audio_only() {
            &[Self::Wav]
        } else if plan.mode.native() {
            &[Self::Matroska, Self::QuickTime]
        } else if plan.mode != super::Mode::Audio {
            &Self::VIDEO
        } else if plan.sources[&plan.clips[0].clip.source].pcm_block != 0 {
            &[Self::Wav, Self::Mka]
        } else {
            &[Self::M4a, Self::Mka]
        }
    }

    /// MKV and MKA use the same muxer, chapter support and clock.
    pub fn is_matroska(self) -> bool {
        matches!(self, Self::Matroska | Self::Mka)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Matroska => "mkv",
            Self::Mp4 => "mp4",
            Self::QuickTime => "mov",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Mka => "mka",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Matroska => "Matroska (.mkv)",
            Self::Mp4 => "MP4 (.mp4)",
            Self::QuickTime => "QuickTime (.mov)",
            Self::M4a => "AAC (.m4a)",
            Self::Wav => "WAV (.wav)",
            Self::Mka => "Matroska Audio (.mka)",
        }
    }

    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }

    /// Infer the requested container from a supported filename extension.
    pub fn for_path(path: &Path) -> Option<Self> {
        Self::from_extension(path.extension()?.to_str()?)
    }

    /// Adds a missing suffix; rejects a contradictory suffix instead of
    /// silently switching the selected muxer.
    pub fn save_path(self, path: &Path) -> Result<PathBuf> {
        if path
            .extension()
            .is_none_or(|extension| extension.is_empty())
        {
            Ok(path.with_extension(self.extension()))
        } else {
            self.check_extension(path)?;
            Ok(path.to_owned())
        }
    }

    pub(super) fn check_extension(self, path: &Path) -> Result<()> {
        if Self::for_path(path) == Some(self) {
            Ok(())
        } else {
            Err(format!(
                "Use a .{} filename for this export.",
                self.extension()
            ))
        }
    }

    pub(super) fn muxer(self) -> &'static str {
        match self {
            Self::Matroska | Self::Mka => "matroska",
            Self::M4a => "ipod",
            _ => self.extension(),
        }
    }
}

/// Read-only characteristics of selected output, not encoding controls.
pub struct Summary {
    pub width: u32,
    pub height: u32,
    pub rate: Time,
    pub duration_us: i64,
    pub video: String,
    pub audio: Option<String>,
}

/// Planned summary and individual format eligibility results for the dialog.
pub struct Settings {
    pub summary: Summary,
    formats: Vec<(Container, Result<()>)>,
}

impl Settings {
    /// Choices for the current streams, including unavailable muxers.
    pub fn containers(&self) -> impl Iterator<Item = Container> + '_ {
        self.formats.iter().map(|(format, _)| *format)
    }

    /// Reports the reason a format cannot be used, if any.
    pub fn unavailable(&self, format: Container) -> Option<&str> {
        let Some((_, result)) = self.formats.iter().find(|(f, _)| *f == format) else {
            return Some("Incompatible with the selected streams");
        };
        result.as_ref().err().map(String::as_str)
    }

    /// Retains the remembered choice only if still eligible; otherwise falls
    /// back to the first supported format in preference order.
    pub fn preferred_container(&self, remembered: Option<Container>) -> Option<Container> {
        remembered
            .into_iter()
            .chain(self.containers())
            .find(|&format| self.unavailable(format).is_none())
    }
}

/// Plan the selected packets once for the settings summary and format choices.
pub fn settings(edit: &Edit, cancel: &AtomicBool) -> Result<Settings> {
    settings_for(edit, &super::Mode::Auto, cancel)
}
/// Uses the execution planner for the selected streams and processing policy.
pub fn settings_for(edit: &Edit, mode: &super::Mode, cancel: &AtomicBool) -> Result<Settings> {
    super::InspectionCache::default().settings(edit, mode, cancel)
}

impl super::InspectionCache {
    /// Reuse compatible source observations for the current dialog.
    pub fn settings(
        &self,
        edit: &Edit,
        mode: &super::Mode,
        cancel: &AtomicBool,
    ) -> Result<Settings> {
        let plan = plan::prepare_cached(edit, false, cancel, mode, Some(self))?;
        let muxers = available_muxers(cancel)?;
        let choices = Container::choices(&plan);
        let formats = choices
            .iter()
            .map(|&format| {
                (
                    format,
                    check_format(&plan, format, &muxers, cancel).map(|_| ()),
                )
            })
            .collect();
        media::check_cancel(cancel)?;
        let info = &plan.sources[&plan.clips[0].clip.source].info;
        Ok(Settings {
            summary: Summary {
                width: info.width,
                height: info.height,
                rate: plan.rate,
                duration_us: plan.duration,
                video: info.codec.clone(),
                audio: if plan.mode.processed() {
                    Some("pcm_s24le".into())
                } else {
                    info.audio.clone()
                },
            },
            formats,
        })
    }
}

/// Cache successful capability queries by executable and listing. Failed or
/// cancelled probes must remain retryable. Include PATH for bare tool names.
pub(super) fn capabilities(
    query: &'static str,
    cancel: &AtomicBool,
) -> Result<std::sync::Arc<str>> {
    use std::sync::{Arc, LazyLock, Mutex};
    type Key = (PathBuf, Option<std::ffi::OsString>, &'static str);
    type Listings = std::collections::HashMap<Key, Arc<str>>;
    static CACHE: LazyLock<Mutex<Listings>> = LazyLock::new(Mutex::default);
    let tool = process::tool("ffmpeg");
    let path = (!tool.is_absolute())
        .then(|| std::env::var_os("PATH"))
        .flatten();
    let key = (tool, path, query);
    let mut cache = CACHE.lock().map_err(|_| "Capability cache unavailable")?;
    media::check_cancel(cancel)?;
    if let Some(output) = cache.get(&key) {
        return Ok(output.clone());
    }
    let mut command = Command::new(&key.0);
    command.args(["-hide_banner", query]);
    let output = media::execute(command, cancel, 512000)?;
    let listing = Arc::from(String::from_utf8_lossy(&output).as_ref());
    Ok(cache.entry(key).or_insert(listing).clone())
}

/// Reads actual FFmpeg muxer availability rather than assuming it.
pub(super) fn available_muxers(cancel: &AtomicBool) -> Result<HashSet<String>> {
    Ok(capabilities("-muxers", cancel)?
        .lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let (flags, names) = (columns.next()?, columns.next()?);
            flags.contains('E').then_some(names)
        })
        .flat_map(|muxers| muxers.split(',').map(str::to_owned))
        .collect())
}

/// Shared settings/export gate returning the verified output declaration
/// or a specific reason the selected container cannot be used.
pub(super) fn check_format(
    plan: &Plan,
    format: Container,
    muxers: &HashSet<String>,
    cancel: &AtomicBool,
) -> Result<Option<video::Declaration>> {
    if plan.mode.processed() && (!muxers.contains("s24le") || !muxers.contains("hash")) {
        return Err("This FFmpeg build needs s24le and hash muxers for verified PCM output".into());
    }
    // Decoded WAV needs neither an ISO staging container nor video declarations.
    if plan.mode.native() && plan.mode.audio_only() {
        if format != Container::Wav {
            return Err("Choose WAV for audio-only PCM conversion".into());
        }
        if !muxers.contains("wav") {
            return Err("FFmpeg is missing the WAV muxer".into());
        }
        return Ok(None);
    }
    if plan.mode.processed() && format == Container::Mp4 {
        return Err("Choose MOV or Matroska for 24-bit PCM".into());
    }
    let pcm = plan.sources[&plan.clips[0].clip.source].pcm_block != 0;
    // Keep existing CLI audio exports to MKV, MP4 and MOV compatible.
    if !Container::VIDEO.contains(&format) && !Container::choices(plan).contains(&format) {
        return Err(if plan.mode == super::Mode::Audio {
            "Use WAV for 24-bit PCM or M4A for AAC"
        } else {
            "Select Audio only for an audio file"
        }
        .into());
    }
    if format == Container::Mp4 && pcm {
        return Err("24-bit PCM is supported in Matroska and QuickTime".into());
    }
    // Both the ISO staging muxer and final muxer must be available.
    let staging = if pcm {
        Container::QuickTime
    } else {
        Container::Mp4
    };
    for required in [format, staging] {
        if !muxers.contains(required.muxer()) {
            return Err(format!(
                "FFmpeg is missing the {} muxer required for this export. Use a build that includes it.",
                required.label()
            ));
        }
    }
    if plan.mode.audio_only() {
        return Ok(None);
    }
    // Reserve container-specific clock margin in codec budget checks.
    let clock = if format.is_matroska() { 1000 } else { 40 };
    video::select_declaration(plan, clock, cancel)
        .map_err(|reason| format!("{reason}. Choose another container or adjust the timeline."))
}

#[cfg(test)]
mod tests {
    use super::{super::export_as, *};
    use crate::edit::{Clip, Source};
    use std::fs;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4")
    }

    fn edit(path: PathBuf, rate: Option<Time>) -> Edit {
        let mut edit = Edit::default();
        let source = edit.import(Source::new(path, None, None));
        edit.sequence.clips.push(Clip {
            id: 1,
            source,
            start: 24_000,
            end: 48_000,
        });
        edit.sequence.manual_rate = rate;
        edit
    }

    #[test]
    fn export_summary_uses_selected_retimed_pictures() {
        let rate = Time::new(30_000, 1001).unwrap();
        let edit = edit(fixture(), Some(rate));
        let cancel = AtomicBool::new(false);
        let settings = settings(&edit, &cancel).unwrap();
        let summary = &settings.summary;
        assert_eq!((summary.width, summary.height), (128, 72));
        assert_eq!(summary.rate, rate);
        assert_eq!(summary.duration_us, 800_800);
        assert_eq!(summary.video, "h264");
        assert_eq!(summary.audio, None);
        for format in Container::VIDEO {
            assert_eq!(settings.unavailable(format), None);
        }
        assert_eq!(
            settings.preferred_container(None),
            Some(Container::Matroska)
        );
        assert_eq!(
            settings.preferred_container(Some(Container::Mp4)),
            Some(Container::Mp4)
        );

        assert!(
            settings_for(&edit, &super::super::Mode::Audio, &cancel)
                .err()
                .unwrap()
                .contains("No audio")
        );
        let plan = plan::prepare(&edit, false, &cancel).unwrap();
        let muxers = HashSet::from(["matroska".to_owned(), "mp4".to_owned()]);
        assert!(check_format(&plan, Container::Matroska, &muxers, &cancel).is_ok());
        assert!(
            check_format(&plan, Container::QuickTime, &muxers, &cancel)
                .unwrap_err()
                .contains("missing the QuickTime (.mov) muxer")
        );
    }

    fn audio_edit(source: PathBuf, codec: &str, cancel: &AtomicBool) -> Edit {
        let mut command = media::ffmpeg();
        command
            .arg("-i")
            .arg(fixture())
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-t",
                "3",
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                codec,
                "-video_track_timescale",
                "24000",
            ])
            .arg(&source);
        media::execute(command, cancel, 10_000).unwrap();
        edit(source, None)
    }

    /// The one-second cut starts between AAC frame boundaries. Verify the
    /// offset and full packet durations through the production export gate.
    #[test]
    fn aac_audio_only_prefers_m4a_and_preserves_packet_timing() {
        let scratch = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let edit = audio_edit(scratch.path().join("aac.mp4"), "aac", &cancel);
        let mode = super::super::Mode::Audio;
        let options = settings_for(&edit, &mode, &cancel).unwrap();
        assert_eq!(
            options.containers().collect::<Vec<_>>(),
            [Container::M4a, Container::Mka]
        );
        assert_eq!(
            options.preferred_container(Some(Container::QuickTime)),
            Some(Container::M4a)
        );
        for format in options.containers() {
            let target = scratch
                .path()
                .join("audio")
                .with_extension(format.extension());
            super::super::export_selected(&edit, format, &target, &mode, &cancel).unwrap();
        }
    }

    /// Chapter positions refer to the timeline, even when the first complete
    /// AAC frame starts later. M4A cannot carry the verified chapter layout.
    #[test]
    fn audio_only_chapters_preserve_the_timeline_origin() {
        use crate::{
            edit::Marker,
            export::{Metadata, Mode, export_with},
        };
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut edit = audio_edit(dir.path().join("aac.mp4"), "aac", &cancel);
        edit.sequence.markers.push(Marker {
            position: Time::ZERO,
            name: "First cue".into(),
            color: [0; 3],
        });
        let tags = Metadata {
            chapters: true,
            title: "Audio ü".into(),
            ..Default::default()
        };
        let export = |format: Container| {
            let path = dir.path().join("audio").with_extension(format.extension());
            export_with(
                &edit,
                format,
                &path,
                &Mode::Audio,
                &tags,
                None,
                &cancel,
                &mut |_| {},
            )
        };
        let report = export(Container::Mka).unwrap().report;
        assert!(report.contains("Video — omitted"));
        assert!(report.contains("Verified chapter count for requested markers — 1"));
        assert!(export(Container::M4a).err().unwrap().contains("MKV or MKA"));
        assert!(!dir.path().join("audio.m4a").exists());
    }

    /// Inflate only picture payloads to expose any accidental video
    /// reserve in the audio-only estimate. Exercise the exact space gate.
    #[test]
    fn audio_only_peak_is_independent_of_video_size() {
        let scratch = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        for (codec, format) in [("aac", Container::M4a), ("pcm_s24le", Container::Wav)] {
            let edit = audio_edit(scratch.path().join(format!("{codec}.mov")), codec, &cancel);
            let mut plan =
                plan::prepare_mode(&edit, false, &cancel, &super::super::Mode::Audio).unwrap();
            let peak = super::super::space::estimate(&plan, format, &Default::default())
                .unwrap()
                .peak();
            for index in plan.sources.values_mut() {
                for packet in &mut index.video_packets {
                    packet.size = "100000000".into();
                }
            }
            let estimate =
                super::super::space::estimate(&plan, format, &Default::default()).unwrap();
            assert_eq!(estimate.peak(), peak);
            assert!(estimate.check(peak).is_ok());
            assert!(estimate.check(peak - 1).is_err());
        }
    }

    /// The extracted packet file can be larger than the retained slice.
    /// Change packet evidence alone to isolate its contribution to peak space.
    #[test]
    fn pcm_peak_includes_complete_boundary_packets() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let edit = audio_edit(dir.path().join("pcm.mov"), "pcm_s24le", &cancel);
        let mut plan =
            plan::prepare_mode(&edit, false, &cancel, &super::super::Mode::Copy).unwrap();
        let estimate = |plan: &plan::Plan| {
            super::super::space::estimate(plan, Container::QuickTime, &Default::default()).unwrap()
        };
        let before = estimate(&plan);
        let clip = &plan.clips[0];
        let source = plan.sources.get_mut(&clip.clip.source).unwrap();
        let packet = &mut source.audio_packets[clip.audio.start];
        packet.size = (packet.bytes().unwrap() + before.output as usize).to_string();
        let after = estimate(&plan);
        assert_eq!(after.output, before.output);
        assert!(after.peak() > before.peak());
    }

    /// A short WAV selection needs a full source decode before muxing.
    /// Tags only enlarge the later, smaller phase. Encoding instead holds
    /// the raw timeline and one filtered clip until that clip is appended.
    #[test]
    fn rendered_audio_uses_concurrent_files() {
        use crate::export::{Mode, space};
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut edit = audio_edit(dir.path().join("aac.mp4"), "aac", &cancel);
        let native = plan::prepare_mode(&edit, false, &cancel, &Mode::WAV).unwrap();
        let track = native.track.as_ref().unwrap();
        let mut size = space::estimate(&native, Container::Wav, &Default::default()).unwrap();
        assert_eq!(size.peak() as u128, track.render_peak + 65536);
        let peak = size.peak();
        size.retag(0, 150).unwrap();
        assert_eq!(size.peak(), peak);
        let mut repeated = edit.sequence.clips[0].clone();
        repeated.id = 2;
        edit.sequence.clips.push(repeated);
        let encoded = plan::prepare_mode(
            &edit,
            false,
            &cancel,
            &Mode::Encode {
                preserve_pitch: false,
            },
        )
        .unwrap();
        let track = encoded.track.as_ref().unwrap();
        let raw = track.samples as u64 * track.channels as u64 * 3;
        assert_eq!(track.render_peak, (raw + raw / 2) as u128);
        let size = space::estimate(&encoded, Container::QuickTime, &Default::default()).unwrap();
        assert_eq!(size.temporary, raw + 65536);
    }

    /// Alternate two physical files for 100 joins. Audio-only evidence
    /// needs one upgrade per file for video, then all policies can share it.
    #[test]
    fn long_dialog_reuses_inspections_and_rejects_changed_sources() {
        use crate::export::{InspectionCache, Job, Metadata, Mode, Scope};
        use std::sync::{Arc, atomic::Ordering};
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut edit = Edit::default();
        let a = dir.path().join("first.mp4");
        let b = dir.path().join("second.mp4");
        audio_edit(a.clone(), "aac", &cancel);
        fs::copy(&a, &b).unwrap();
        let ids = [&a, &b].map(|path| {
            let info = media::inspect(path, &cancel).unwrap();
            edit.import(Source::new(path.clone(), Some(Arc::new(info)), None))
        });
        for i in 0..101 {
            edit.sequence.clips.push(Clip {
                id: i + 1,
                source: ids[(i % 2) as usize].clone(),
                start: 24000,
                end: 48000,
            });
        }
        let edit = Arc::new(edit);
        let cache = InspectionCache::default();
        let listing = capabilities("-muxers", &cancel).unwrap();
        for (mode, scans) in [
            (Mode::WAV, 2),
            (Mode::Audio, 2),
            (Mode::PCM, 4),
            (Mode::Copy, 4),
            (Mode::Video, 4),
            (Mode::WAV, 4),
        ] {
            cache.settings(&edit, &mode, &cancel).unwrap();
            assert_eq!(cache.scans.load(Ordering::Relaxed), scans);
        }
        let path = dir.path().join("out.wav");
        let check = || {
            cache.preflight(
                edit.clone(),
                Container::Wav,
                &path,
                &Mode::WAV,
                &Metadata::default(),
                Scope::Timeline,
                &cancel,
            )
        };
        let batch = check().unwrap();
        let mut tags = Metadata {
            title: "Ü".into(),
            ..Default::default()
        };
        let updated = Job::retag(&batch, &tags).unwrap();
        assert_eq!(
            updated[0].estimate().output,
            batch[0].estimate().output + 130
        );
        assert_eq!(updated[0].settings_snapshot().3, tags);
        tags.title.push('\n');
        assert!(Job::retag(&batch, &tags).is_err());
        assert_eq!(cache.scans.load(Ordering::Relaxed), 4);
        assert!(Arc::ptr_eq(
            &listing,
            &capabilities("-muxers", &cancel).unwrap()
        ));
        fs::write(b, b"replaced").unwrap();
        assert!(Job::check_sources(&updated).is_err());
        assert!(check().is_err());
    }

    /// A non-packet-aligned cut must include all decoded samples, including
    /// the edges deliberately omitted by the lossless AAC copy option.
    #[test]
    fn wav_conversion_is_explicit_and_audio_only() {
        let scratch = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let edit = audio_edit(scratch.path().join("aac.mp4"), "aac", &cancel);
        let mode = super::super::Mode::WAV;
        let options = settings_for(&edit, &mode, &cancel).unwrap();
        assert_eq!(options.containers().collect::<Vec<_>>(), [Container::Wav]);
        let target = scratch.path().join("converted.wav");
        let result =
            super::super::export_selected(&edit, Container::Wav, &target, &mode, &cancel).unwrap();
        assert!(result.report.contains("Video — omitted"));
        assert!(result.report.contains("AAC decoded"));
        let streams = media::metadata(&target, &cancel).unwrap().streams;
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].codec_name.as_deref(), Some("pcm_s24le"));
        let bytes: usize = media::packets(&target, false, &cancel)
            .unwrap()
            .iter()
            .map(|p| p.bytes().unwrap())
            .sum();
        assert_eq!(bytes, 48000 * 3);
    }

    #[test]
    fn pcm_capabilities_are_shared_by_settings_and_verified_export() {
        let scratch = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let edit = audio_edit(scratch.path().join("pcm.mov"), "pcm_s24le", &cancel);
        let settings = settings(&edit, &cancel).unwrap();
        assert_eq!(settings.summary.audio.as_deref(), Some("pcm_s24le"));
        assert_eq!(settings.summary.duration_us, 1_000_000);
        assert_eq!(
            settings.preferred_container(Some(Container::Mp4)),
            Some(Container::Matroska)
        );
        assert_eq!(
            settings.preferred_container(Some(Container::QuickTime)),
            Some(Container::QuickTime)
        );
        let denied = scratch.path().join("output.mp4");
        let error = export_as(&edit, Container::Mp4, &denied, &cancel)
            .err()
            .unwrap();
        assert_eq!(settings.unavailable(Container::Mp4), Some(error.as_str()));
        assert!(!denied.exists());

        // Removing PCM unlocks MP4. Keeping only PCM must preserve the
        // selected samples in a single verified audio stream.
        let video = settings_for(&edit, &super::super::Mode::Video, &cancel).unwrap();
        assert!(video.unavailable(Container::Mp4).is_none());
        assert!(video.summary.audio.is_none());
        let options = settings_for(&edit, &super::super::Mode::Audio, &cancel).unwrap();
        assert_eq!(
            options.containers().collect::<Vec<_>>(),
            [Container::Wav, Container::Mka]
        );
        assert_eq!(
            options.preferred_container(Some(Container::Mp4)),
            Some(Container::Wav)
        );
        for format in [Container::Wav, Container::Mka, Container::QuickTime] {
            let audio = scratch
                .path()
                .join("audio")
                .with_extension(format.extension());
            let audio_result = super::super::export_selected(
                &edit,
                format,
                &audio,
                &super::super::Mode::Audio,
                &cancel,
            )
            .unwrap();
            assert!(audio_result.report.contains("Video — omitted"));
            assert!(audio_result.report.contains("copied PCM"));
            let streams = media::metadata(&audio, &cancel).unwrap().streams;
            assert_eq!(streams.len(), 1);
            assert_eq!(streams[0].codec_name.as_deref(), Some("pcm_s24le"));
        }
        let target = scratch.path().join("output.MOV");
        export_as(&edit, Container::QuickTime, &target, &cancel).unwrap();
        let original = fs::read(&target).unwrap();
        assert!(!original.is_empty());
        assert_eq!(
            export_as(&edit, Container::QuickTime, &target, &cancel)
                .err()
                .as_deref(),
            Some("output already exists")
        );
        assert_eq!(fs::read(target).unwrap(), original);

        // Encoded samples are checked against the rendered track. An
        // encoding report must never imply source sample identity.
        let mut retimed = edit;
        retimed.sequence.manual_rate = Some(Time::integer(30));
        let encoded = super::super::export_selected(
            &retimed,
            Container::Matroska,
            &scratch.path().join("render.mkv"),
            &super::super::Mode::Encode {
                preserve_pitch: false,
            },
            &cancel,
        )
        .unwrap();
        assert!(encoded.report.contains("encoded 48 kHz PCM"));
        assert!(encoded.report.contains("against rendered PCM"));
    }

    #[test]
    fn save_path_uses_the_selected_container() {
        let format = Container::Mp4;
        assert_eq!(
            format.save_path(Path::new("Cut ü")).unwrap(),
            Path::new("Cut ü.mp4")
        );
        assert_eq!(
            format.save_path(Path::new("Cut ü.MP4")).unwrap(),
            Path::new("Cut ü.MP4")
        );
        assert!(format.save_path(Path::new("Cut ü.mkv")).is_err());
        assert!(format.save_path(Path::new("Cut ü.txt")).is_err());
    }
}
