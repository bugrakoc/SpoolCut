//! Peak storage on the destination filesystem. Publication links or moves
//! the staged join, and the tail retry removes its predecessor first.
use super::*;

/// Approximate byte counts. Actual muxer overhead varies with interleaving.
#[derive(Clone, Copy, Debug, Default)]
pub struct Estimate {
    pub output: u64,
    pub temporary: u64,
}

impl Estimate {
    /// Joint peak for the staged output and its working files.
    pub fn peak(self) -> u64 {
        self.output.saturating_add(self.temporary)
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

/// Budget ISO sample tables/fragments, container indexes and per-file headers.
/// Audio-only jobs never stage video. Extracted PCM files coexist with
/// segments, and encoded audio can require a full clip beside the raw track.
pub(super) fn estimate(
    plan: &Plan,
    format: Container,
    extra: u64,
    direct: bool,
) -> Result<Estimate> {
    // A small fixed header plus per-packet tables is closer for short
    // individual files. Keep conservative scratch space for filesystem blocks.
    let mut output = 4096u128 + extra as u128;
    let mut temporary = 65536u128 + extra as u128;
    // write_pcm verifies complete packets before trimming either edge.
    // The direct writer removes each slice before extracting the next.
    // Segmented export retains all slices alongside its muxed segments.
    let mut extraction = 0;
    let overhead = if format.is_matroska() { 24 } else { 40 };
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
        if !plan.mode.audio_only() {
            let video = bytes(&index.video_packets[clip.video.clone()])?;
            temporary += video + 48 * clip.video.len() as u128;
            output += video + overhead * clip.video.len() as u128;
        }
        let audio = if let Some(pcm) = &clip.pcm {
            let size = pcm.count as u128 * index.pcm_block as u128;
            let packets = bytes(&index.audio_packets[clip.audio.clone()])?;
            if direct {
                extraction = extraction.max(packets + size);
            } else {
                extraction = extraction.max(packets);
                temporary += size;
            }
            size
        } else {
            bytes(&index.audio_packets[clip.audio.clone()])?
        };
        if !direct {
            temporary += 65536 + audio + 48 * clip.audio.len() as u128;
        }
        output += audio + overhead * clip.audio.len() as u128;
    }
    temporary += extraction;
    if let Some(track) = &plan.track {
        let raw = track.samples as u128 * track.channels as u128 * 3;
        output += raw + overhead * (track.samples as u128).div_ceil(1024);
        if plan.mode.native() {
            temporary += plan
                .sources
                .values()
                .map(|s| s.audio_packets.len() as u128 * 1024 * track.channels as u128 * 3)
                .max()
                .unwrap_or_default();
        }
        temporary += raw
            * if matches!(plan.mode, Mode::Encode { .. }) {
                2
            } else {
                1
            };
    }
    if output + temporary > u64::MAX as u128 {
        return Err("Export size overflow".into());
    }
    Ok(Estimate {
        output: output as u64,
        temporary: temporary as u64,
    })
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
