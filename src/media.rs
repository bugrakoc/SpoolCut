//! Local media inspection, source identity and source-to-timeline clocks.

mod cache;
use crate::{
    process::{self, Result},
    timing::Time,
};
pub use cache::InspectionCache;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Lightweight inspection record used by editing and preview. Frame and cut
/// coordinates are source PTS ticks; end is exclusive. A preview-only reason
/// means inspection could not establish the supported stream-copy envelope.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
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
    pub(crate) identity: Option<SourceIdentity>,
    pub(crate) details: Option<Arc<Details>>,
}

impl Media {
    /// Show the stream properties used in compatibility comparisons, including
    /// fields whose final verdict depends on verified decoder headers.
    pub fn stream_summary(&self) -> String {
        let Some(details) = &self.details else {
            return String::new();
        };
        let mut rows = Vec::new();
        for stream in std::iter::once(&details.video).chain(&details.audio) {
            let values = [
                "profile",
                "level",
                "pix_fmt",
                "field_order",
                "color_space",
                "color_range",
                "color_transfer",
                "color_primaries",
                "chroma_location",
                "sample_aspect_ratio",
                "sample_rate",
                "channels",
                "channel_layout",
            ]
            .into_iter()
            .filter(|k| !stream.field(k).is_null())
            .map(|k| format!("{k} {}", stream.field(k)))
            .collect::<Vec<_>>();
            rows.push(values.join(" · "));
        }
        if let Some(reason) = &details.retime_problem {
            rows.push(format!("Retiming: {reason}"));
        }
        rows.join("\n")
    }

    /// Eligible input for native rendering. Copy remains available for
    /// AAC layouts outside the mono/stereo renderer.
    pub fn native_aac(&self) -> bool {
        self.audio.as_deref() == Some("aac") && matches!(self.audio_channels(), Some(1 | 2))
    }

    /// Channel count for waveform analysis and export policy selection.
    pub fn audio_channels(&self) -> Option<usize> {
        self.details
            .as_ref()?
            .audio
            .as_ref()?
            .field("channels")
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| n as usize)
    }
    /// Exposes the inspected file identity and stream index for thumbnail work.
    pub fn indexed_video(&self) -> Option<(&SourceIdentity, usize)> {
        let details = self.details.as_ref()?;
        Some((self.identity.as_ref()?, details.video.index))
    }

    /// Check the file inspected for this media, including preview-only files.
    pub fn check_source(&self, path: &Path) -> Result<()> {
        if self
            .identity
            .as_ref()
            .is_some_and(|identity| !identity.matches(path))
        {
            return Err(format!(
                "Source changed or was replaced. Relink {}",
                path.display()
            ));
        }
        Ok(())
    }

    /// Returns the native source duration, before timeline conformance.
    pub fn duration(&self) -> Option<Time> {
        self.delta(self.start, self.end)
    }
    /// Converts a signed source-tick difference into exact elapsed seconds.
    pub fn delta(&self, start: i64, end: i64) -> Option<Time> {
        self.base
            .checked_mul(Time::integer(end.checked_sub(start)?))
    }
    /// Maps PTS to seconds relative to the first presentation timestamp.
    pub fn source_clock(&self, pts: i64) -> Option<Time> {
        self.delta(self.start, pts)
    }
    /// Maps a source PTS to a timeline offset relative to the retained start.
    /// Video-only and retimed CFR use picture ordinal and fractional frame position;
    /// other sources preserve their original timestamp intervals.
    pub(crate) fn timeline_offset(&self, start: i64, pts: i64, speed: Time) -> Option<Time> {
        let Some(nominal) = self.conformed_nominal(speed) else {
            return self.delta(start, pts)?.checked_div(speed);
        };
        let first = self.frames.binary_search(&start).ok()? as i64;
        let index = self
            .frames
            .partition_point(|&frame| frame <= pts)
            .saturating_sub(1)
            .min(self.frames.len().checked_sub(1)?);
        let (left, right) = self.frame_interval(index);
        Time::integer(index as i64 - first)
            .checked_add(Time::new(pts.checked_sub(left)?, right.checked_sub(left)?)?)?
            .checked_div(nominal.checked_mul(speed)?)
    }
    /// Inverts timeline_offset without rounding to an integer source tick.
    /// Interpolating within the actual PTS interval makes conformed CFR
    /// geometry agree with the exact output picture grid.
    pub(crate) fn ticks_at_offset(&self, start: i64, offset: Time, speed: Time) -> Option<Time> {
        let elapsed = offset.checked_mul(speed)?;
        let Some(nominal) = self.conformed_nominal(speed) else {
            return elapsed
                .checked_div(self.base)?
                .checked_add(Time::integer(start));
        };
        let first = self.frames.binary_search(&start).ok()? as i64;
        let frame = elapsed
            .checked_mul(nominal)?
            .checked_add(Time::integer(first))?;
        let (num, den) = frame.parts();
        let index = (num / den).clamp(0, self.frames.len().checked_sub(1)? as i64);
        let (left, right) = self.frame_interval(index as usize);
        frame
            .checked_sub(Time::integer(index))?
            .checked_mul(Time::integer(right.checked_sub(left)?))?
            .checked_add(Time::integer(left))
    }
    fn conformed_nominal(&self, speed: Time) -> Option<Time> {
        // Video-only and retimed CFR exports use one exact timeline period per picture.
        // Interpolate between the actual source PTS for pointer hit testing.
        self.nominal
            .filter(|_| self.cfr && (speed != Time::ONE || self.audio.is_none()))
    }
    fn frame_interval(&self, index: usize) -> (i64, i64) {
        (
            self.frames[index],
            self.frames.get(index + 1).copied().unwrap_or(self.end),
        )
    }
    /// Formats descriptive bin metadata; this label is not compatibility proof.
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

/// FFprobe packet evidence in demux/decode order. Optional fields remain
/// absent until a validated recovery path can establish them.
#[derive(Clone, Deserialize)]
pub(crate) struct Packet {
    pub stream_index: usize,
    pub pts: Option<i64>,
    pub dts: Option<i64>,
    pub duration: Option<i64>,
    pub flags: String,
    pub pos: Option<String>,
    pub size: String,
    pub data_hash: Option<String>,
    #[serde(default)]
    side_data_list: Vec<Value>,
}

impl Packet {
    /// An ISO edit list may suppress one whole decoder warm-up frame.
    pub(crate) fn aac_priming(&self) -> bool {
        !self.flags.contains('C')
            && matches!(self.side_data_list.as_slice(),[d] if d["side_data_type"]=="Skip Samples" && d["skip_samples"]==1024 && d["discard_padding"]==0)
    }

    /// ISO may report a trimmed duration or (FFmpeg 9.1) a full AAC
    /// frame plus explicit discard. For the latter require the independent
    /// stream endpoint to agree, in sample ticks verified by the caller.
    pub(crate) fn aac_padding(&self, stream: &Stream) -> Option<u64> {
        let [data] = self.side_data_list.as_slice() else {
            return None;
        };
        let n = data["discard_padding"].as_u64()?;
        let retained = 1024_i64.checked_sub(i64::try_from(n).ok()?)?;
        let duration_matches = self.duration == Some(retained)
            || (self.duration == Some(1024)
                && self.pts?.checked_add(retained)?
                    == stream.start_pts?.checked_add(stream.duration_ts?)?);
        (!self.flags.contains(['C', 'D'])
            && data["side_data_type"] == "Skip Samples"
            && data["skip_samples"] == 0
            && (1..1024).contains(&n)
            && duration_matches)
            .then_some(n)
    }

    /// A demuxer key flag nominates a candidate, not a verified closed cut.
    pub fn key(&self) -> bool {
        self.flags.contains('K')
    }

    /// Rejects discard/corruption flags and packet side data for cut proof.
    pub fn usable(&self) -> bool {
        !self.flags.contains(['C', 'D']) && self.side_data_list.is_empty()
    }

    pub fn bytes(&self) -> Result<usize> {
        self.size
            .parse::<usize>()
            .ok()
            .filter(|size| *size > 0)
            .ok_or_else(|| "Invalid packet size".into())
    }
}

/// Selected FFprobe metadata and decoder configuration, retaining the
/// individual fields needed for stream compatibility comparisons.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
pub(crate) struct Stream {
    pub index: usize,
    pub codec_name: Option<String>,
    pub codec_type: String,
    pub time_base: String,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    start_pts: Option<i64>,
    pub(crate) duration_ts: Option<i64>,
    width: Option<u32>,
    height: Option<u32>,
    disposition: Option<Disposition>,
    pub extradata: Option<String>,
    #[serde(default)]
    side_data_list: Vec<Value>,
    #[serde(flatten)]
    fields: serde_json::Map<String, Value>,
}

impl Stream {
    pub fn field(&self, name: &str) -> &Value {
        self.fields.get(name).unwrap_or(&Value::Null)
    }

    /// Validates the positive, bounded rational stream time base.
    pub fn base(&self) -> Result<Time> {
        self.time_base
            .parse::<Time>()
            .ok()
            .filter(|base| {
                let (num, den) = base.parts();
                *base > Time::ZERO && num <= i64::from(i32::MAX) && den <= i64::from(i32::MAX)
            })
            .ok_or_else(|| "Invalid stream time base".into())
    }

    /// Decodes FFprobe's extradata dump into the original configuration bytes.
    pub fn configuration(&self) -> Result<Vec<u8>> {
        self.extradata
            .as_deref()
            .map(|dump| parse_hexdump(dump).ok_or("Invalid decoder configuration"))
            .transpose()
            .map(|value| value.unwrap_or_default())
            .map_err(str::to_owned)
    }
}

#[derive(Clone, Debug, Deserialize, serde::Serialize)]
struct Disposition {
    attached_pic: u8,
    #[serde(default)]
    default: u8,
}

#[derive(Deserialize)]
pub(crate) struct Probed {
    pub streams: Vec<Stream>,
    pub format: Format,
}

#[derive(Deserialize)]
pub(crate) struct Format {
    pub duration: Option<String>,
}

#[derive(Deserialize)]
struct Packets {
    #[serde(default)]
    packets: Vec<Packet>,
}

/// Restricts media tools to a recognized local demuxer and file protocol.
/// Resolved paths are passed as arguments, not interpolated shell commands.
pub(crate) fn input(command: &mut Command, path: &Path) -> Result<()> {
    command.args([
        "-protocol_whitelist",
        "file",
        "-f",
        process::media_format(path)?,
        "-i",
    ]);
    command
        .arg(process::resolved_path(path).map_err(|error| format!("{}: {error}", path.display()))?);
    Ok(())
}

/// Probes stream and container metadata without decoding pictures.
pub(crate) fn metadata(path: &Path, cancel: &AtomicBool) -> Result<Probed> {
    let mut command = Command::new(process::tool("ffprobe"));
    command.args(["-v", "error", "-show_entries",
        "stream=index,codec_type,codec_name,codec_tag_string,profile,level,width,height,coded_width,coded_height,pix_fmt,field_order,color_space,color_range,color_transfer,color_primaries,chroma_location,sample_aspect_ratio,sample_fmt,sample_rate,channels,channel_layout,extradata,time_base,avg_frame_rate,r_frame_rate,start_pts,duration_ts:stream_disposition=attached_pic,default:stream_side_data=side_data_type:format=duration",
        "-show_data", "-of", "json"]);
    input(&mut command, path)?;
    let data = process::run(command, cancel, Duration::from_secs(30), 4_000_000)?;
    serde_json::from_slice(&data).map_err(|error| error.to_string())
}

/// Indexes demuxed packets, optionally hashing their compressed payloads.
pub(crate) fn packets(path: &Path, hash: bool, cancel: &AtomicBool) -> Result<Vec<Packet>> {
    probe_packets(path, hash, false, cancel)
}

// Read the ISO demuxer's sample clock without libavformat's parser, computed
// timestamps or edit-list processing. The ordinary probe remains authoritative
// for the selected pictures, flags, and project PTS.
pub(crate) const RAW_ISO_TIMING: [&str; 4] =
    ["-fflags", "+noparse+nofillin", "-ignore_editlist", "1"];

fn probe_packets(
    path: &Path,
    hash: bool,
    raw_iso_timing: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Packet>> {
    let mut command = Command::new(process::tool("ffprobe"));
    command.args(["-v", "error", "-show_packets", "-show_entries",
        "packet=stream_index,pts,dts,duration,flags,pos,size,data_hash:packet_side_data=side_data_type,skip_samples,discard_padding", "-of", "json"]);
    if hash {
        command.args(["-show_data_hash", "sha256"]);
    }
    if raw_iso_timing {
        command.args(RAW_ISO_TIMING);
    }
    input(&mut command, path)?;
    let data = process::run(command, cancel, Duration::from_secs(180), 180_000_000)?;
    serde_json::from_slice::<Packets>(&data)
        .map(|p| p.packets)
        .map_err(|error| error.to_string())
}

/// Cadence classification separates exact-grid CFR, sparse jitter and
/// variable intervals from sources with insufficient nominal-rate evidence.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Timing {
    Unknown,
    Constant,
    Irregular,
    Variable,
}

/// Full packet-level inspection retained during planning and verification.
/// Cuts map presentation timestamps to packet indices in decode order;
/// audio_samples stores packet starts and a final exclusive sample position.
#[derive(Clone)]
pub(crate) struct Index {
    pub info: Media,
    timing: Timing,
    pub video: Stream,
    pub audio: Option<Stream>,
    pub video_packets: Vec<Packet>,
    pub audio_packets: Vec<Packet>,
    pub cuts: std::collections::BTreeMap<i64, usize>,
    pub audio_rate: i64,
    pub pcm_block: usize,
    pub audio_samples: Vec<i64>,
    pub video_header: Option<Arc<crate::video::Video>>,
    pub retime_problem: Option<String>,
    pub raw_iso_timing: bool,
    identity: SourceIdentity,
    matroska: bool,
}

/// Shared editing-time evidence extracted from the full packet index.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Details {
    pub video: Stream,
    pub audio: Option<Stream>,
    pub header: Option<Arc<crate::video::Video>>,
    pub retime_problem: Option<String>,
    pub edit_cuts: Option<crate::plan::EditCuts>,
}

/// Filesystem identity of the inspected regular file, including size and
/// modification time. This detects ordinary replacement/change; it is not
/// a cryptographic content digest or a lock against concurrent writers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SourceIdentity {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    file_id: ([u64; 3], bool),
}

impl SourceIdentity {
    /// Reopens the path and compares identity on the resulting handle.
    pub fn matches(&self, path: &Path) -> bool {
        open_source(path)
            .map_err(|error| error.to_string())
            .and_then(|file| Self::read(&file))
            .is_ok_and(|actual| actual == *self)
    }

    /// Captures metadata from the open handle rather than a separate path lookup.
    pub(crate) fn read(file: &File) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata().map_err(|error| error.to_string())?;
        if !m.is_file() {
            return Err("Expected a regular source file".into());
        }
        #[cfg(windows)]
        let file_id = windows_file_identity(file)?;
        Ok(Self {
            len: m.len(),
            modified: m.modified().map_err(|error| error.to_string())?,
            #[cfg(unix)]
            device: m.dev(),
            #[cfg(unix)]
            inode: m.ino(),
            #[cfg(windows)]
            file_id,
        })
    }
}

/// Open without waiting for a FIFO peer on POSIX. Identity readers must
/// still verify the opened handle, since a path can change during open.
fn open_source(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    options.open(path)
}

#[cfg(windows)]
/// Volume serial followed by the file ID, with a legacy layout fallback.
pub(crate) fn windows_file_identity(file: &File) -> Result<([u64; 3], bool)> {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: std::os::windows::io::RawHandle,
            class: i32,
            output: *mut u8,
            length: u32,
        ) -> i32;
        fn GetFileInformationByHandle(
            handle: std::os::windows::io::RawHandle,
            output: *mut u32,
        ) -> i32;
    }

    // FileIdInfo returns an eight-byte volume serial and a 16-byte file ID.
    let mut result = [0u64; 3];
    let handle = file.as_raw_handle();
    // The borrowed handle stays open and each buffer has the layout and size of the requested information.
    // SAFETY: The borrowed handle is live and result is a writable 24-byte
    // buffer matching the FileIdInfo layout requested by the API.
    if unsafe { GetFileInformationByHandleEx(handle, 18, result.as_mut_ptr().cast(), 24) } != 0 {
        return Ok((result, true));
    }
    // BY_HANDLE_FILE_INFORMATION has thirteen DWORDs, including three pairs for FILETIME.
    let mut legacy = [0u32; 13];
    // SAFETY: The live handle and thirteen-DWORD output buffer satisfy the
    // legacy information API's pointer and size requirements.
    if unsafe { GetFileInformationByHandle(handle, legacy.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let file_id = (u64::from(legacy[11]) << 32) | u64::from(legacy[12]);
    Ok(([u64::from(legacy[7]), file_id, 0], false))
}

impl Index {
    /// Fails if the current file no longer matches the indexed identity.
    pub fn check_source(&self, path: &Path) -> Result<()> {
        let file = open_source(path).map_err(|error| error.to_string())?;
        if SourceIdentity::read(&file)? != self.identity {
            return Err(format!(
                "Source changed or was replaced: {}",
                path.display()
            ));
        }
        Ok(())
    }

    /// Serializes the public inspection schema with exact rational clocks.
    pub fn json(&self) -> Value {
        let mut value = json!({
            "video_codec": self.info.codec, "audio_codec": self.info.audio.as_deref().unwrap_or(""),
            "video_time_base": rational(self.info.base), "safe_in_pts": self.cuts.keys().collect::<Vec<_>>(),
            "video_end_pts": self.info.end, "frame_timing": match self.timing {
                Timing::Unknown => "unknown", Timing::Constant => "cfr",
                Timing::Irregular => "irregular", Timing::Variable => "vfr",
            }
        });
        if let Some(rate) = self.info.nominal {
            value["nominal_frame_rate"] = rational(rate);
        }
        if let Some(rate) = self.video.avg_frame_rate.as_deref().and_then(parse_rate) {
            value["average_frame_rate"] = rational(rate);
        }
        value
    }
}

pub(crate) fn rational(time: Time) -> Value {
    let (numerator, denominator) = time.parts();
    json!({"numerator": numerator, "denominator": denominator})
}

/// Inspects local media and caches compatible selected-interval evidence.
/// Unsupported stream-copy combinations may remain available for preview.
pub fn inspect(path: &Path, cancel: &AtomicBool) -> Result<Media> {
    let mut index = read(path, false, cancel)?;
    index.inspect_details(path, cancel, true)?;
    Ok(index.info)
}

impl Index {
    /// Supplements a usable index with retiming header evidence and optional
    /// cached edit-cut checks. Failed retiming proof is recorded separately
    /// from ordinary native-rate stream-copy eligibility.
    pub fn inspect_details(
        &mut self,
        path: &Path,
        cancel: &AtomicBool,
        cache_edit_cuts: bool,
    ) -> Result<()> {
        if self.info.preview_only.is_some() {
            return Ok(());
        }
        if self.info.nominal.is_some() {
            match crate::video::inspect(self, path, cancel) {
                Ok(header) => self.video_header = Some(Arc::new(header)),
                Err(reason) => {
                    check_cancel(cancel)?;
                    self.retime_problem = Some(reason);
                }
            }
            self.check_source(path)?;
        }
        let edit_cuts = cache_edit_cuts.then(|| crate::plan::EditCuts::new(self, self.matroska));
        if cache_edit_cuts {
            check_cancel(cancel)?;
            self.check_source(path)?;
        }
        self.snapshot_details(edit_cuts);
        Ok(())
    }

    /// Audio-only exports need stream compatibility, without the video
    /// declaration analysis that can demux every picture to a scratch file.
    pub(crate) fn snapshot_details(&mut self, edit_cuts: Option<crate::plan::EditCuts>) {
        self.info.details = Some(Arc::new(Details {
            video: self.video.clone(),
            audio: self.audio.clone(),
            header: self.video_header.clone(),
            retime_problem: self.retime_problem.clone(),
            edit_cuts,
        }));
    }
}

/// Builds a packet index and establishes the supported media envelope.
/// Preliminary metadata errors fail inspection; later eligibility failures
/// become preview-only reasons unless cancellation or identity checks fail.
pub(crate) fn read(path: &Path, hash: bool, cancel: &AtomicBool) -> Result<Index> {
    read_for_export(path, hash, cancel, false)
}

/// Audio-only exports still prove closed cuts, but never stage pictures on disk.
pub(crate) fn read_for_export(
    path: &Path,
    hash: bool,
    cancel: &AtomicBool,
    only: bool,
) -> Result<Index> {
    let mut file = open_source(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let identity = SourceIdentity::read(&file)?;
    let matroska = process::media_format(path)? == "matroska";
    let mut streams = metadata(path, cancel)?.streams;
    let mut video = streams
        .extract_if(.., |stream| {
            stream.codec_type == "video"
                && stream
                    .disposition
                    .as_ref()
                    .is_none_or(|d| d.attached_pic == 0)
        })
        .collect::<Vec<_>>();
    let mut audio = streams
        .into_iter()
        .filter(|stream| stream.codec_type == "audio")
        .collect::<Vec<_>>();
    let unsupported_tracks = video.len() > 1 || audio.len() > 1;
    let video = video.drain(..).next().ok_or("No video track")?;
    let audio = audio.drain(..).next();
    let codec = video.codec_name.as_deref().ok_or("Unknown video codec")?;
    let hevc = codec == "hevc";
    if !matches!(codec, "h264" | "hevc") {
        return Err(format!("Unsupported video codec {codec}"));
    }
    let base = video.base()?;
    let mut video_packets = Vec::new();
    let mut audio_packets = Vec::new();
    for packet in packets(path, hash, cancel)? {
        if packet.stream_index == video.index {
            video_packets.push(packet);
        } else if audio
            .as_ref()
            .is_some_and(|stream| stream.index == packet.stream_index)
        {
            audio_packets.push(packet);
        }
    }
    // Keep the packet index in decode order, but sort PTS for presentation
    // geometry and cadence analysis.
    let mut frames: Vec<_> = video_packets
        .iter()
        .filter_map(|packet| packet.pts)
        .collect();
    frames.sort_unstable();
    let start = *frames.first().ok_or("No video timestamps")?;
    let last = *frames.last().unwrap();
    let tail = video_packets
        .iter()
        .find(|packet| packet.pts == Some(last))
        .and_then(|packet| packet.duration)
        .filter(|duration| *duration > 0)
        .and_then(|duration| last.checked_add(duration));
    // Prefer explicit ISO video-only stream duration when it extends past
    // the final picture; otherwise use that picture's observed duration.
    let end = (!matroska && audio.is_none())
        .then(|| {
            video
                .start_pts
                .zip(video.duration_ts)
                .and_then(|(start, duration)| start.checked_add(duration))
                .filter(|end| *end > last)
        })
        .flatten()
        .or(tail)
        .unwrap_or(last);
    let (nominal, timing) = classify_timing(&video, &frames, end, base, audio.is_none());
    let mut index = Index {
        info: Media {
            width: video.width.unwrap_or(0),
            height: video.height.unwrap_or(0),
            codec: codec.into(),
            audio: audio.as_ref().and_then(|track| track.codec_name.clone()),
            nominal,
            base,
            start,
            end,
            frames,
            boundaries: Vec::new(),
            cfr: timing == Timing::Constant,
            preview_only: None,
            identity: Some(identity.clone()),
            details: None,
        },
        timing,
        video,
        audio,
        video_packets,
        audio_packets,
        identity,
        matroska,
        video_header: None,
        retime_problem: None,
        raw_iso_timing: false,
        cuts: Default::default(),
        audio_samples: Vec::new(),
        audio_rate: 0,
        pcm_block: 0,
    };
    let verified = (|| {
        if unsupported_tracks
            || !index.video.side_data_list.is_empty()
            || index
                .audio
                .as_ref()
                .is_some_and(|stream| !stream.side_data_list.is_empty())
        {
            return Err("Unsupported track layout or stream side data".into());
        }
        let tag = index.video.field("codec_tag_string").as_str();
        if !matroska
            && !(if hevc {
                matches!(tag, Some("hvc1" | "hev1"))
            } else {
                matches!(tag, Some("avc1" | "avc3"))
            })
        {
            return Err("Unsupported video codec tag".into());
        }
        // Report a codec outside the supported audio scope before testing
        // safe video cuts, matching the Qt inspector's diagnostic order.
        if let Some(audio) = &index.audio {
            let codec = audio.codec_name.as_deref().unwrap_or("unknown");
            if !matches!(codec, "aac" | "pcm_s24le") {
                return Err(format!(
                    "Expected AAC-LC audio or 24-bit little-endian PCM, found {codec}"
                ));
            }
        }
        if tail.is_none() || end <= last {
            return Err("The final video frame has no duration".into());
        }
        // Missing ISO DTS requires independent matching sample-clock evidence;
        // do not synthesize a decode schedule from presentation order.
        if !matroska && index.audio.is_none() && index.video_packets.iter().any(|p| p.dts.is_none())
        {
            let raw = probe_packets(path, false, true, cancel)?;
            let raw: Vec<_> = raw
                .iter()
                .filter(|packet| packet.stream_index == index.video.index)
                .collect();
            recover_iso_decode_clock(&mut index.video_packets, &raw)?;
            index.raw_iso_timing = true;
        }
        validate_timestamps(&index.video_packets, matroska, false)?;
        let config = index.video.configuration()?;
        let length = video_configuration(&config, hevc)?;
        if !only {
            // ISO staging uses out-of-band parameter sets. Verify that no packet carries them.
            let mut command = ffmpeg();
            input(&mut command, path)?;
            let types = if hevc { "32-34" } else { "7|8|13|15" };
            command.args([
                "-map",
                &format!("0:{}", index.video.index),
                "-c",
                "copy",
                "-bsf:v",
                &format!("filter_units=pass_types={types}"),
                "-f",
                "hash",
                "-hash",
                "sha256",
                "-",
            ]);
            let hash = execute(command, cancel, 4096)?;
            if hash.trim_ascii()
                != b"SHA256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
            {
                return Err("Video has in-band parameter sets".into());
            }
        }
        // Demux key payloads for Matroska, where
        // container offsets need not point directly to the packet bytes.
        let key_dir;
        let mut keys: Option<Box<dyn Read>> = if matroska {
            let mut command = ffmpeg();
            input(&mut command, path)?;
            command.args([
                "-map",
                &format!("0:{}", index.video.index),
                "-c",
                "copy",
                "-bsf:v",
                "noise=drop=not(key)",
                "-f",
                "data",
            ]);
            if only {
                command.arg("-");
                Some(Box::new(std::io::Cursor::new(execute(
                    command,
                    cancel,
                    180_000_000,
                )?)))
            } else {
                key_dir = tempfile::tempdir().map_err(|error| error.to_string())?;
                let keys = key_dir.path().join("keys.bin");
                command.arg(&keys);
                execute(command, cancel, 4096)?;
                let file = File::open(keys).map_err(|error| error.to_string())?;
                Some(Box::new(file))
            }
        } else {
            None
        };
        index.cuts = boundaries(
            &mut file,
            &index.video_packets,
            length,
            hevc,
            keys.as_deref_mut(),
            cancel,
        )?;
        // The exclusive end can terminate an interval but is not a packet
        // start in the cut map.
        index.info.boundaries = index.cuts.keys().copied().chain([end]).collect();
        if let Some(audio) = &index.audio {
            (index.audio_rate, index.pcm_block, index.audio_samples) = audio_clock(
                audio,
                &index.audio_packets,
                matroska,
                base,
                index.cuts.keys().copied(),
            )?;
            if !matroska
                && index.pcm_block == 0
                && audio.base()? == Time::new(1, index.audio_rate).unwrap()
                && index
                    .audio_packets
                    .iter()
                    .any(|packet| packet.duration.is_none())
            {
                let durations = crate::iso::aac_durations(
                    path,
                    index.audio_rate,
                    index.audio_packets.len(),
                    cancel,
                )?;
                for (packet, duration) in index.audio_packets.iter_mut().zip(durations) {
                    packet.duration.get_or_insert(i64::from(duration));
                }
            }
        }
        Ok(())
    })();
    if let Err(reason) = verified {
        index.info.preview_only = Some(reason);
    }
    check_cancel(cancel)?;
    index.check_source(path)?;
    Ok(index)
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    Ok(())
}

/// Creates the common noninteractive, fail-on-error, no-overwrite command.
pub(crate) fn ffmpeg() -> Command {
    let mut command = Command::new(process::tool("ffmpeg"));
    command.args(["-hide_banner", "-v", "error", "-nostdin", "-xerror", "-n"]);
    command
}

pub(crate) fn execute(command: Command, cancel: &AtomicBool, max: u64) -> Result<Vec<u8>> {
    process::run(command, cancel, Duration::from_secs(300), max)
}

/// Requires unique PTS and increasing known DTS, with DTS no later than PTS.
/// Only leading video DTS omissions in Matroska are tolerated here.
fn validate_timestamps(packets: &[Packet], matroska: bool, audio: bool) -> Result<()> {
    let mut last = None;
    let mut points = std::collections::HashSet::new();
    for packet in packets {
        let pts = packet.pts.ok_or("Source packet has no PTS")?;
        if let Some(dts) = packet.dts {
            if dts > pts || last.is_some_and(|prior| prior >= dts) {
                return Err("Source decode timestamps are inconsistent".into());
            }
            last = Some(dts);
        } else if !matroska || last.is_some() || audio {
            return Err("Source packet has no DTS".into());
        }
        if !points.insert(pts) || (audio && packet.dts != Some(pts)) {
            return Err("Source presentation timestamps are inconsistent".into());
        }
    }
    if packets.is_empty() {
        return Err("Stream has no packets".into());
    }
    Ok(())
}

/// Recovers missing DTS only after every raw ISO sample matches the ordinary
/// index by position, size and a common PTS shift. Validate the whole clock
/// before mutating any packet so a failed recovery leaves the index intact.
fn recover_iso_decode_clock(packets: &mut [Packet], raw: &[&Packet]) -> Result<()> {
    const ERROR: &str =
        "Missing video DTS and the ISO sample clock does not match the packet index";
    let shift = packets
        .first()
        .and_then(|packet| packet.pts)
        .zip(raw.first().and_then(|packet| packet.pts))
        .and_then(|(indexed, stored)| indexed.checked_sub(stored))
        .ok_or(ERROR)?;
    if packets.len() != raw.len() || !packets.iter().any(|p| p.dts.is_some()) {
        return Err(ERROR.into());
    }
    let mut previous = None;
    for (packet, raw) in packets.iter().zip(raw) {
        let pts = packet.pts.ok_or(ERROR)?;
        let dts = raw
            .dts
            .and_then(|dts| dts.checked_add(shift))
            .ok_or(ERROR)?;
        // A one-to-one sample match also excludes edits that skip, repeat,
        // or move only part of the stream.
        if packet.pos.is_none()
            || packet.pos != raw.pos
            || packet.size != raw.size
            || raw.pts.and_then(|pts| pts.checked_add(shift)) != Some(pts)
            || packet.dts.is_some_and(|known| known != dts)
            || dts > pts
            || previous.is_some_and(|previous| previous >= dts)
        {
            return Err(ERROR.into());
        }
        previous = Some(dts);
    }
    for (packet, raw) in packets.iter_mut().zip(raw) {
        packet.dts = raw.dts.and_then(|dts| dts.checked_add(shift));
    }
    Ok(())
}

fn parse_rate(text: &str) -> Option<Time> {
    text.parse::<Time>().ok().filter(|rate| *rate > Time::ZERO)
}

/// Tests cadence within one container tick using integer cross-products.
fn near_period(rate: Time, base: Time, delta: i128, intervals: i64) -> bool {
    let (rate_num, rate_den) = rate.parts();
    let (base_num, base_den) = base.parts();
    let tick = i128::from(rate_num) * i128::from(base_num);
    let expected = i128::from(intervals) * i128::from(rate_den) * i128::from(base_den);
    (delta * tick - expected).abs() <= tick
}

/// Establishes a nominal cadence from timestamp evidence, not rate labels
/// alone. Test cumulative CFR timing first, then sparse jitter or variable
/// cadence, rejecting ambiguous fallback grids rather than guessing.
fn classify_timing(
    stream: &Stream,
    frames: &[i64],
    end: i64,
    base: Time,
    video_only: bool,
) -> (Option<Time>, Timing) {
    if base > Time::new(1, 1000).unwrap() {
        return (None, Timing::Unknown);
    }
    let presets = [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (48000, 1001),
        (48, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (100, 1),
        (120000, 1001),
        (120, 1),
        (240, 1),
    ]
    .map(|(num, den)| Time::new(num, den).unwrap());
    let parse = |value: &Option<String>| {
        value.as_deref().and_then(parse_rate).filter(|rate| {
            *rate <= Time::integer(240)
                && rate.parts().0 <= i64::from(i32::MAX)
                && rate.parts().1 <= i64::from(i32::MAX)
        })
    };
    let reported = parse(&stream.r_frame_rate);
    let average = parse(&stream.avg_frame_rate);
    let from_start = |pts: i64| i128::from(pts) - i128::from(frames[0]);
    // Cumulative offsets and the tail constrain drift as well as individual
    // frame gaps. A rounded container clock may differ by one tick.
    for rate in reported.into_iter().chain(average).chain(presets) {
        if (frames.len() > 1 || Some(rate) == reported)
            && near_period(rate, base, from_start(end), frames.len() as i64)
            && frames
                .iter()
                .enumerate()
                .skip(1)
                .all(|(i, &pts)| near_period(rate, base, from_start(pts), i as i64))
        {
            return (Some(rate), Timing::Constant);
        }
    }
    if frames.len() < 3 {
        return (None, Timing::Unknown);
    }
    // Require a dominant one-period cadence. A fallback preset must also
    // establish consistent runs or a common lattice of observed timestamps.
    let variable = |rate: Time, grid: bool| {
        let (rate_num, rate_den) = rate.parts();
        let (base_num, base_den) = base.parts();
        let tick = i128::from(rate_num) * i128::from(base_num);
        let period = i128::from(rate_den) * i128::from(base_den);
        let (mut regular, mut run_start, mut previous_frame) = (0, 0, 0);
        let (mut small, mut lattice, mut runs) = (true, true, true);
        for i in 1..frames.len() {
            let delta = i128::from(frames[i]) - i128::from(frames[i - 1]);
            if near_period(rate, base, delta, 1) {
                regular += 1;
                runs &= !grid
                    || near_period(
                        rate,
                        base,
                        i128::from(frames[i]) - i128::from(frames[run_start]),
                        (i - run_start) as i64,
                    );
            } else {
                run_start = i;
                small &= (3 * period..=5 * period).contains(&(delta * tick * 4));
            }
            if grid && lattice {
                let nearest = (from_start(frames[i]) * tick + period / 2) / period;
                lattice = nearest > previous_frame
                    && (from_start(frames[i]) * tick - nearest * period).abs() <= tick;
                previous_frame = nearest;
            }
        }
        let gaps = frames.len() - 1;
        let tail = (i128::from(end) - i128::from(*frames.last().unwrap())) * tick;
        if regular < gaps - gaps / 4 {
            Timing::Unknown
        } else if runs
            && gaps - regular <= 1.max(gaps / 200)
            && small
            && (1..=period + tick).contains(&tail)
        {
            Timing::Irregular
        } else if lattice {
            Timing::Variable
        } else {
            Timing::Unknown
        }
    };
    if let Some(rate) = reported {
        let timing = variable(rate, false);
        if timing != Timing::Unknown {
            return (Some(rate), timing);
        }
    }
    let mut matches = presets
        .into_iter()
        .map(|rate| (Some(rate), variable(rate, true)))
        .filter(|(_, timing)| *timing != Timing::Unknown);
    match (matches.next(), matches.next()) {
        (Some(result), None) => result,
        (None, None) if video_only => {
            // A dropped-frame cadence can have too few adjacent one-period
            // intervals for the normal detector. Require a unique lattice
            // with repeated evidence of its fundamental period.
            let mut rates = reported.into_iter().chain(presets).filter(|&rate| {
                let (rate_num, rate_den) = rate.parts();
                let (base_num, base_den) = base.parts();
                let tick = i128::from(rate_num) * i128::from(base_num);
                let period = i128::from(rate_den) * i128::from(base_den);
                let tail = (i128::from(end) - i128::from(*frames.last().unwrap())) * tick;
                let (mut previous, mut adjacent) = (0, 0);
                for &pts in &frames[1..] {
                    let offset = from_start(pts) * tick;
                    let nearest = (offset + period / 2) / period;
                    if nearest <= previous || (nearest * period - offset).abs() > tick {
                        return false;
                    }
                    adjacent += usize::from(nearest == previous + 1);
                    previous = nearest;
                }
                adjacent >= 2.max((frames.len() - 1).div_ceil(3))
                    && (1..=period + tick).contains(&tail)
            });
            match rates.next() {
                Some(rate) if rates.all(|other| other == rate) => (Some(rate), Timing::Variable),
                _ => (None, Timing::Unknown),
            }
        }
        _ => (None, Timing::Unknown),
    }
}

/// Checks the required out-of-band parameter sets and returns the encoded
/// NAL length-prefix width for subsequent packet parsing.
fn video_configuration(config: &[u8], hevc: bool) -> Result<usize> {
    let length_index = if hevc { 21 } else { 4 };
    if config.first() != Some(&1) || config.len() < length_index + 2 {
        return Err("Incomplete video decoder configuration".into());
    }
    if hevc {
        let (_, sets) = hevc_config(config)?;
        if [32, 33, 34]
            .iter()
            .any(|kind| !sets.iter().any(|(nal, _)| nal == kind))
        {
            return Err("Missing HEVC VPS, SPS or PPS".into());
        }
    } else {
        let mut data = &config[6..];
        for (count, kind) in [(config[5] & 31, 7), (0, 8)] {
            let count = if kind == 8 {
                let (&count, rest) = data.split_first().ok_or("Missing AVC PPS count")?;
                data = rest;
                count
            } else {
                count
            };
            if count == 0 {
                return Err("Missing AVC parameter sets".into());
            }
            for _ in 0..count {
                let nal = config_nal(&mut data)?;
                if nal.first().is_none_or(|byte| byte & 31 != kind) {
                    return Err("Invalid AVC parameter set".into());
                }
            }
        }
    }
    Ok(usize::from(config[length_index] & 3) + 1)
}

/// Consumes a checked two-byte length and parameter-set payload.
fn config_nal<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let (length, rest) = data
        .split_at_checked(2)
        .ok_or("Missing parameter set length")?;
    let size = usize::from(u16::from_be_bytes([length[0], length[1]]));
    let (nal, rest) = rest
        .split_at_checked(size)
        .ok_or("Truncated parameter set")?;
    *data = rest;
    Ok(nal)
}

type HevcSets<'a> = (u8, Vec<(u8, &'a [u8])>);

/// Parses HEVC arrays, retaining completeness flags for VPS/SPS/PPS and
/// sorting payloads to make array order irrelevant to comparison.
fn hevc_config(config: &[u8]) -> Result<HevcSets<'_>> {
    let (&arrays, mut data) = config
        .get(22..)
        .and_then(|tail| tail.split_first())
        .ok_or("Missing HEVC arrays")?;
    let mut complete = 0;
    let mut sets = Vec::new();
    for _ in 0..arrays {
        let (header, rest) = data.split_at_checked(3).ok_or("Truncated HEVC array")?;
        data = rest;
        let kind = header[0] & 63;
        let count = u16::from_be_bytes([header[1], header[2]]);
        if header[0] & 128 != 0 && count > 0 && (32..=34).contains(&kind) {
            complete |= 1 << (kind - 32);
        }
        for _ in 0..count {
            let nal = config_nal(&mut data)?;
            if nal.len() < 2 || (nal[0] >> 1) & 63 != kind {
                return Err("Invalid HEVC array NAL type".into());
            }
            sets.push((kind, nal));
        }
    }
    if !data.is_empty() {
        return Err("Unexpected data after HEVC arrays".into());
    }
    sets.sort_unstable();
    Ok((complete, sets))
}

/// Compares exact decoder configuration bytes, except for normalized HEVC
/// container header fields and array ordering; NAL payloads must still match.
pub(crate) fn configuration_matches(codec: &str, a: &[u8], b: &[u8]) -> Result<bool> {
    if a == b {
        return Ok(true);
    }
    if codec != "hevc" {
        return Ok(false);
    }
    // Mask the permitted hvcC header differences, not the coded parameter
    // sets themselves. Level/tier harmonization is handled separately.
    let normalize = |data: &[u8]| {
        let mut header: [u8; 22] = data.get(..22)?.try_into().ok()?;
        for (offset, mask) in [
            (13, 15),
            (15, 3),
            (16, 3),
            (17, 7),
            (18, 7),
            (19, 0),
            (20, 0),
            (21, 63),
        ] {
            header[offset] &= mask;
        }
        if header[13] == 0 && header[14] == 0 {
            header[15] = 0;
        }
        Some(header)
    };
    Ok(normalize(a) == normalize(b) && hevc_config(a)?.1 == hevc_config(b)?.1)
}

/// Checks the shared single-output stream layout against the reference clip.
/// Verified video headers permit a checked common declaration; otherwise
/// ordinary stream fields and original decoder configurations must agree.
pub(crate) fn compatible(reference: &Media, other: &Media) -> Result<()> {
    // Synthetic or incomplete inspection records without Details cannot
    // supply this comparison. Export planning performs its own full checks.
    let (Some(a), Some(b)) = (&reference.details, &other.details) else {
        return Ok(());
    };
    match (&a.audio, &b.audio) {
        (Some(a), Some(b)) => check_stream(a, b, false, false)?,
        (None, None) => {}
        _ => return Err("video-only clips and clips with audio need separate timelines".into()),
    }
    let verified = a.header.is_some() && b.header.is_some();
    check_stream(&a.video, &b.video, true, verified)?;
    if verified && !crate::video::common_configuration(a, b, &reference.codec)? {
        return Err(
            "Incompatible video decoder configurations after comparing level and tier signaling"
                .into(),
        );
    }
    Ok(())
}

/// Compares codec and relevant video/audio attributes, deferring only the
/// verified header fields to the stricter configuration comparison.
fn check_stream(a: &Stream, b: &Stream, video: bool, verified: bool) -> Result<()> {
    let codec = a.codec_name.as_deref().ok_or("Missing stream codec")?;
    if b.codec_name.as_deref() != Some(codec) {
        let label = |codec: &str| match codec {
            "aac" => "AAC-LC".to_owned(),
            "pcm_s24le" => "PCM 24-bit".to_owned(),
            codec => codec.to_uppercase(),
        };
        return Err(format!(
            "{} streams differ in codec ({} and {})",
            a.codec_type,
            label(codec),
            label(b.codec_name.as_deref().unwrap_or("unknown"))
        ));
    }
    let fields: &[_] = if video {
        &[
            "profile",
            "level",
            "width",
            "height",
            "pix_fmt",
            "field_order",
            "color_space",
            "color_range",
            "color_transfer",
            "color_primaries",
            "chroma_location",
            "sample_aspect_ratio",
        ]
    } else {
        &["sample_rate", "channels"]
    };
    for field in fields {
        if verified && matches!(*field, "level" | "profile" | "pix_fmt" | "field_order") {
            continue;
        }
        if a.field(field) != b.field(field) {
            return Err(format!(
                "{} streams differ in {field} ({} vs {})",
                a.codec_type,
                a.field(field),
                b.field(field)
            ));
        }
    }
    if !video && codec != "pcm_s24le" && a.field("channel_layout") != b.field("channel_layout") {
        return Err("Audio streams differ in channel layout".into());
    }
    if !verified && !configuration_matches(codec, &a.configuration()?, &b.configuration()?)? {
        return Err(format!(
            "{} streams differ in decoder configuration",
            a.codec_type
        ));
    }
    Ok(())
}

/// Requires ISO sample entries with complete out-of-band configuration
/// (hvc1 with complete VPS/SPS/PPS arrays, or avc1).
pub(crate) fn valid_output_tag(stream: &Stream, codec: &str, config: &[u8]) -> Result<bool> {
    Ok(if codec == "hevc" {
        stream.field("codec_tag_string") == "hvc1" && hevc_config(config)?.0 == 7
    } else {
        stream.field("codec_tag_string") == "avc1"
    })
}

pub(crate) fn default_stream(stream: &Stream) -> bool {
    stream
        .disposition
        .as_ref()
        .is_some_and(|entry| entry.default == 1)
}

fn read_packet(file: &mut dyn Read, packet: &Packet) -> Result<Vec<u8>> {
    let size = packet.bytes()?;
    if size > 32_000_000 {
        return Err("Key packet exceeds the size limit".into());
    }
    let mut bytes = vec![0; size];
    file.read_exact(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Proves candidate cut points using both closed-IDR payloads and separation
/// of presentation times across the packet boundary in decode order.
fn boundaries(
    file: &mut File,
    packets: &[Packet],
    length: usize,
    hevc: bool,
    mut keys: Option<&mut (dyn Read + 'static)>,
    cancel: &AtomicBool,
) -> Result<std::collections::BTreeMap<i64, usize>> {
    // Suffix minima plus a running prefix maximum detect reordered pictures
    // that would cross a proposed cut, even when its key flag is set.
    let mut right = vec![i64::MAX; packets.len() + 1];
    for (i, packet) in packets.iter().enumerate().rev() {
        right[i] = right[i + 1].min(packet.pts.unwrap());
    }
    let (mut left, mut result) = (None, std::collections::BTreeMap::new());
    for (index, packet) in packets.iter().enumerate() {
        let pts = packet.pts.unwrap();
        if packet.key() {
            check_cancel(cancel)?;
            let key = keys
                .as_deref_mut()
                .map(|file| read_packet(file, packet))
                .transpose()?;
            if packet.usable() && left.is_none_or(|max| max < pts) && right[index] == pts {
                let owned;
                let bytes = if let Some(key) = &key {
                    key
                } else {
                    let offset = packet
                        .pos
                        .as_deref()
                        .and_then(|value| value.parse().ok())
                        .ok_or("Missing sample offset")?;
                    file.seek(SeekFrom::Start(offset))
                        .map_err(|error| error.to_string())?;
                    owned = read_packet(file, packet)?;
                    &owned
                };
                if closed_idr(bytes, length, hevc) {
                    result.insert(pts, index);
                }
            }
        }
        left = Some(left.map_or(pts, |left: i64| left.max(pts)));
    }
    if let Some(keys) = keys
        && keys.read(&mut [0]).map_err(|error| error.to_string())? != 0
    {
        return Err("Demuxed key packet sizes do not match".into());
    }
    if result.is_empty() {
        return Err("Source has no verified closed IDR cut points".into());
    }
    Ok(result)
}

/// Reconstructs integer audio sample positions from packet timestamps and
/// payload sizes. AAC-LC uses 1024-sample frames; PCM uses exact byte counts.
/// Accepts exact AAC gaps and quantized Matroska joins at verified video cuts.
fn audio_clock(
    audio: &Stream,
    packets: &[Packet],
    matroska: bool,
    video_base: Time,
    cuts: impl Iterator<Item = i64>,
) -> Result<(i64, usize, Vec<i64>)> {
    validate_timestamps(packets, matroska, true)?;
    let rate = audio
        .field("sample_rate")
        .as_str()
        .and_then(|rate| rate.parse::<i64>().ok())
        .filter(|rate| (1..=i64::from(i32::MAX)).contains(rate))
        .ok_or("Invalid audio sample rate")?;
    let channels = audio.field("channels").as_u64().unwrap_or(0);
    let block = match audio.codec_name.as_deref() {
        Some("pcm_s24le") if channels == 1 || channels == 2 => {
            let expected = if channels == 1 { "mono" } else { "stereo" };
            if audio
                .field("channel_layout")
                .as_str()
                .is_some_and(|layout| layout != expected)
            {
                return Err("Unsupported PCM channel layout".into());
            }
            3 * channels as usize
        }
        Some("aac")
            if audio.field("profile") == "LC"
                || (audio.field("profile").is_null()
                    && lc_config(&audio.configuration()?, rate, channels)) =>
        {
            0
        }
        _ => return Err("Expected AAC-LC or mono/stereo 24-bit PCM audio".into()),
    };
    let (num, den) = audio.base()?.parts();
    let den = i128::from(den);
    let step = i128::from(num) * i128::from(rate);
    if !matroska && block == 0 && (1024 * den) % step != 0 {
        return Err("Audio time base does not represent a complete AAC frame".into());
    }
    // Each timestamp constrains the possible sample origin; only Matroska
    // receives half-tick rounding allowance in the audio clock.
    let error = if matroska { step / 2 } else { 0 };
    let (video_num, video_den) = video_base.parts();
    let video_error = if matroska {
        (i128::from(video_num) * i128::from(rate) + 2 * i128::from(video_den) - 1)
            / (2 * i128::from(video_den))
    } else {
        0
    };
    let limits = |value: i128| {
        (
            -((error - value).div_euclid(den)),
            (value + error).div_euclid(den),
        )
    };
    let mut first = i128::from(packets[0].pts.unwrap()) * step;
    let (mut lower, mut upper) = limits(first);
    let (mut count, mut block_observed, mut block_samples) = (0, first, 0);
    let mut block_pos = None;
    let mut starts = Vec::with_capacity(packets.len() + 1);
    let mut run_start = 0;
    let mut cut_samples = cuts
        .map(|pts| sample_at(video_base, pts, rate).map(i128::from))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .peekable();
    // Choose one sample origin within the intersection of timestamp bounds
    // and translate the accumulated sample counts for this continuous run.
    let finish = |samples: &mut [i128], first: i128, lower, upper| {
        let origin = ((first + den / 2).div_euclid(den)).clamp(lower, upper);
        for sample in samples {
            *sample += origin;
        }
    };
    for packet in packets {
        let observed = i128::from(packet.pts.unwrap()) * step;
        // Laced Matroska packets may share a block offset. Check their
        // relative elapsed samples against the block's observed timestamp.
        if matroska && packet.pos.is_some() && packet.pos.as_ref() == block_pos {
            let delta: i128 = observed - block_observed - (count - block_samples) * den;
            if delta.abs() > 2 * step {
                return Err("Matroska lace duration differs from its audio samples".into());
            }
        } else {
            let (packet_lower, packet_upper) = limits(observed);
            // Exact ISO ticks establish missing coverage directly. For
            // quantized Matroska retain the narrow verified join rule.
            if packet_lower - count > upper && block == 0 {
                let earliest = (lower + count).max(packet_lower - 1024) - video_error;
                let latest = packet_upper.min(upper + count + 1024) + video_error;
                while cut_samples.peek().is_some_and(|sample| *sample < earliest) {
                    cut_samples.next();
                }
                if (!matroska && packet_lower == packet_upper)
                    || cut_samples.peek().is_some_and(|sample| *sample <= latest)
                {
                    finish(&mut starts[run_start..], first, lower, upper);
                    run_start = starts.len();
                    first = observed;
                    lower = packet_lower;
                    upper = packet_upper;
                    count = 0;
                }
            }
            lower = lower.max(packet_lower - count);
            upper = upper.min(packet_upper - count);
            if lower > upper {
                return Err(format!(
                    "Audio timestamps do not match a continuous sample clock or a safe AAC join at PTS {} ({} samples outside bounds)",
                    packet.pts.unwrap(),
                    lower - upper
                ));
            }
            block_observed = observed;
            block_samples = count;
            block_pos = packet.pos.as_ref();
        }
        let samples = if block == 0 {
            1024
        } else {
            let size = packet.bytes()?;
            if size % block != 0 {
                return Err("PCM packet contains an incomplete sample".into());
            }
            let samples = (size / block) as i128;
            if !matroska
                && packet.duration.map(|duration| i128::from(duration) * step)
                    != Some(samples * den)
            {
                return Err("PCM packet duration differs from its sample count".into());
            }
            samples
        };
        starts.push(count);
        count += samples;
    }
    starts.push(count);
    finish(&mut starts[run_start..], first, lower, upper);
    let starts = starts
        .into_iter()
        .map(|sample| {
            sample
                .try_into()
                .map_err(|_| "Audio sample timestamp overflow".into())
        })
        .collect::<Result<_>>()?;
    Ok((rate, block, starts))
}

/// Recognizes the narrow AAC-LC AudioSpecificConfig when the profile label
/// is absent, checking rate, channel configuration and supported extension.
fn lc_config(config: &[u8], rate: i64, channels: u64) -> bool {
    let rates = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let [first, second, extension @ ..] = config else {
        return false;
    };
    let frequency = usize::from(((first & 7) << 1) | (second >> 7));
    let layout = (second >> 3) & 15;
    first >> 3 == 2
        && rates.get(frequency) == Some(&rate)
        && (1..=7).contains(&layout)
        && channels == u64::from(if layout == 7 { 8 } else { layout })
        && second & 7 == 0
        && matches!(extension, [] | [0x56, 0xe5, 0])
}

/// Quantizes a video timestamp onto the audio sample clock.
pub(crate) fn sample_at(base: Time, pts: i64, rate: i64) -> Result<i64> {
    base.checked_mul(Time::integer(pts))
        .and_then(|time| time.scaled(rate))
        .ok_or_else(|| "Audio sample timestamp overflow".into())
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

/// Walks a length-prefixed packet and requires AVC IDR or HEVC IDR NALs,
/// rejecting incompatible VCL types and unsupported layer/parameter-set data.
/// This is a structural cut check, not a complete decoding/conformance test.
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

    /// The two MSYS2 FFmpeg 9.1 failures used 3 s and 1.5 s of 48 kHz
    /// AAC. Only native decoding can trim the padded final frame.
    #[test]
    fn aac_tail_requires_consistent_padding() {
        for (pts, padding, end) in [(143360, 384, 144000), (71680, 704, 72000)] {
            let mut stream: Stream = serde_json::from_value(json!({
                "index":1,"codec_type":"audio","time_base":"1/48000","start_pts":0,"duration_ts":end
            }))
            .unwrap();
            let mut packet: Packet = serde_json::from_value(json!({
                "stream_index":1,"pts":pts,"flags":"K__","duration":1024,"size":"244",
                "side_data_list":[{"side_data_type":"Skip Samples","skip_samples":0,"discard_padding":padding}]
            })).unwrap();
            assert!(!packet.usable());
            assert_eq!(packet.aac_padding(&stream), Some(padding));
            stream.duration_ts = Some(end + 1);
            assert_eq!(packet.aac_padding(&stream), None);
            stream.duration_ts = Some(end);
            packet.duration = Some(end - pts);
            assert_eq!(packet.aac_padding(&stream), Some(padding));
            packet.flags.push('C');
            assert_eq!(packet.aac_padding(&stream), None);
        }
    }

    #[test]
    fn iso_decode_recovery_requires_a_corresponding_sample_clock() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media/export-a.mp4");
        let cancel = AtomicBool::new(false);
        let mut indexed = packets(&path, false, &cancel).unwrap();
        let mut raw = probe_packets(&path, false, true, &cancel).unwrap();
        let expected = indexed[0].dts.take().unwrap();
        let original_position = raw[0].pos.take();
        assert!(recover_iso_decode_clock(&mut indexed, &raw.iter().collect::<Vec<_>>()).is_err());
        assert_eq!(indexed[0].dts, None);
        raw[0].pos = original_position;
        recover_iso_decode_clock(&mut indexed, &raw.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(indexed[0].dts, Some(expected));
    }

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
