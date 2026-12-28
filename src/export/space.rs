//! Peak storage on the destination filesystem. Publication links or moves
//! the staged output, and a tail retry removes its predecessor first.
use super::*;

/// Approximate byte counts. Actual muxer overhead varies with interleaving.
#[derive(Clone, Copy, Debug, Default)]
pub struct Estimate {
    /// Retained file including container overhead.
    pub output: u64,
    /// Additional space above the output size at the busiest phase.
    pub temporary: u64,
    // Keep separate phase costs so editing tags needs no packet scan.
    preparation: u64,
    mux_extra: u64,
    pub(super) direct: bool,
}

impl Estimate {
    /// Joint peak for the staged output and its working files.
    pub fn peak(self) -> u64 {
        self.output.saturating_add(self.temporary)
    }

    /// Text tags change the output header but never the raw audio render.
    pub(super) fn retag(&mut self, old: u64, new: u64) -> Result<()> {
        self.output = self
            .output
            .checked_sub(old)
            .and_then(|n| n.checked_add(new))
            .ok_or("Export size overflow")?;
        self.temporary = self
            .mux_extra
            .max(self.preparation.saturating_sub(self.output));
        self.output
            .checked_add(self.temporary)
            .ok_or("Export size overflow")?;
        Ok(())
    }

    pub(super) fn check(self, available: u64) -> Result<()> {
        if self.peak() > available {
            return Err(format!(
                "Insufficient disk space. Estimated peak {} bytes, available {available} bytes",
                self.peak()
            ));
        }
        Ok(())
    }
}

/// Model the worker's file lifetimes. The same decision selects the writer
/// at execution so a fallback cannot silently consume unbudgeted segments.
pub(super) fn estimate(
    plan: &Plan,
    format: Container,
    annotations: &metadata::Annotations,
) -> Result<Estimate> {
    let direct = direct::eligible(plan);
    let overhead = if format.is_matroska() { 24 } else { 40 };
    let mut output = 4096u128;
    let mut retained = 0;
    let mut preparation = 0;
    let mut streaming_peak = 0;
    if let Some(track) = &plan.track {
        let samples = track.samples as u128;
        retained = samples * track.channels as u128 * 3;
        preparation = track.render_peak;
        output += retained + overhead * samples.div_ceil(1024);
    }
    for clip in &plan.clips {
        if plan.mode.native() && plan.mode.audio_only() {
            break;
        }
        let index = &plan.sources[&clip.clip.source];
        let bytes = |packets: &[Packet]| {
            packets
                .iter()
                .try_fold(0u128, |sum, p| Ok::<_, String>(sum + p.bytes()? as u128))
        };
        let before = output;
        let mut segment = 65536; // segment header, allocation and manifest entry
        if !plan.mode.audio_only() {
            let video = bytes(&index.video_packets[clip.video.clone()])?;
            segment += video + 48 * clip.video.len() as u128;
            output += video + overhead * clip.video.len() as u128;
        }
        let packets = bytes(&index.audio_packets[clip.audio.clone()])?;
        let (audio, count) = if let Some(pcm) = &clip.pcm {
            let size = pcm.count as u128 * index.pcm_block as u128;
            // write_pcm verifies complete packets before trimming. The packet
            // file disappears before muxing this cut. Only legacy joins keep
            // every trimmed slice until the final concatenation.
            if direct {
                streaming_peak = streaming_peak.max(before + packets + size);
            } else {
                retained += size;
                preparation = preparation.max(retained + packets);
            }
            (size, (pcm.count as u128).div_ceil(1024))
        } else {
            (packets, clip.audio.len() as u128)
        };
        output += audio + overhead * count;
        if !direct {
            retained += segment + audio + 48 * count;
        } else if clip.pcm.is_some() {
            streaming_peak = streaming_peak.max(output + audio);
        }
    }
    // The direct writer includes tags and chapters in its own header.
    // A segmented join reads a separate ffmetadata file for chapters.
    let scratch = if direct {
        streaming_peak.saturating_sub(output)
    } else {
        annotations.chapter_overhead() as u128
    };
    let narrow = |n: u128| u64::try_from(n).map_err(|_| "Export size overflow");
    // Allow for block rounding and private staging directories in both phases.
    let mut estimate = Estimate {
        output: narrow(output)?,
        preparation: narrow(preparation + 65536)?,
        mux_extra: narrow(retained + scratch + 65536)?,
        direct,
        ..Default::default()
    };
    estimate.retag(0, annotations.overhead())?;
    Ok(estimate)
}

/// Use blocks available to the current user, excluding reserved blocks.
#[cfg(unix)]
pub(super) fn available(parent: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(parent.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut stat = std::mem::MaybeUninit::uninit();
    // SAFETY: path is NUL terminated and stat points to writable storage.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: statvfs initialized the structure on success.
    let stat = unsafe { stat.assume_init() };
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Query the destination directory so mounted volumes and quotas are respected.
#[cfg(windows)]
pub(super) fn available(parent: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: the directory buffer is terminated and live, bytes is writable,
    // and the two optional result pointers may be null.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(bytes)
}

/// Filesystem identity for grouping waiting jobs, including mounted volumes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Directory {
    pub volume: u64,
    file_id: [u64; 2],
}

#[cfg(unix)]
pub(super) fn directory(parent: &Path) -> Result<Directory> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(parent)
        .map(|m| Directory {
            volume: m.dev(),
            file_id: [m.ino(), 0],
        })
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(super) fn directory(parent: &Path) -> Result<Directory> {
    use std::os::windows::fs::OpenOptionsExt;
    // Open the directory itself with FILE_FLAG_BACKUP_SEMANTICS to get its
    // volume serial, including directories mounted beneath a drive root.
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x02000000)
        .open(parent)
        .map_err(|e| e.to_string())?;
    let ([volume, low, high], _) = media::windows_file_identity(&dir)?;
    Ok(Directory {
        volume,
        file_id: [low, high],
    })
}
