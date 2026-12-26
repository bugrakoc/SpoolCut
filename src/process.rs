//! Media-tool discovery, local input restrictions and bounded subprocess I/O.
//!
//! Shared by inspection and export so both paths enforce cancellation and
//! explicit demuxer selection rather than relying on arbitrary input probing.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, String>;

/// Resolves a media executable using overrides, bundled locations, then PATH.
pub fn tool(name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(format!("SPOOLCUT_EGUI_{}", name.to_ascii_uppercase())) {
        return path.into();
    }
    if matches!(name, "ffmpeg" | "ffprobe")
        && let Some(path) = std::env::var_os(format!("SPOOLCUT_{}", name.to_ascii_uppercase()))
    {
        return path.into();
    }
    let filename = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        for dir in [parent.to_owned(), parent.join("../bin")] {
            let candidate = dir.join(&filename);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    filename.into()
}

/// Resolve existing paths used for export and packet inspection. Some mapped
/// Windows volumes allow file I/O but cannot report a final path by handle.
pub(crate) fn resolved_path(path: &Path) -> std::io::Result<PathBuf> {
    let result = path.canonicalize();
    #[cfg(windows)]
    let result = result.or_else(|error| checked_drive_path(path, error));
    result
}

/// Without a final path, accept only a drive path with existing components
/// and no junctions or symbolic links. Never turn a missing path into success.
#[cfg(windows)]
fn checked_drive_path(path: &Path, error: std::io::Error) -> std::io::Result<PathBuf> {
    use std::{
        os::windows::fs::MetadataExt,
        path::{Component, Prefix},
    };
    const ERROR_UNRECOGNIZED_VOLUME: i32 = 1005;
    if error.raw_os_error() != Some(ERROR_UNRECOGNIZED_VOLUME) {
        return Err(error);
    }
    let absolute = std::path::absolute(path)?;
    let mut components = absolute.components();
    if !matches!(components.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || components.next() != Some(Component::RootDir)
        || components.any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(std::io::Error::other(
            "Expected an absolute Windows drive path",
        ));
    }
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    for component in absolute.ancestors() {
        if component.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::other(
                "Cannot resolve a Windows reparse point",
            ));
        }
    }
    Ok(absolute)
}

#[cfg(windows)]
#[test]
fn mapped_drive_fallback_requires_existing_drive_paths() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("staged.mkv");
    std::fs::write(&file, b"test").unwrap();
    let fallback = |path: &Path| checked_drive_path(path, std::io::Error::from_raw_os_error(1005));
    let denied = std::io::Error::from_raw_os_error(5);
    assert_eq!(
        checked_drive_path(&file, denied)
            .unwrap_err()
            .raw_os_error(),
        Some(5)
    );
    assert!(fallback(dir.path()).unwrap().is_absolute());
    assert_eq!(std::fs::read(fallback(&file).unwrap()).unwrap(), b"test");
    assert!(fallback(&dir.path().join("absent")).is_err());
    assert!(fallback(Path::new(r"\\server\share\output")).is_err());
}

/// Canonicalizes a local file path for media tools, rejecting non-UTF-8 paths
/// and Windows network shares outside the supported input scope.
pub fn local_input(path: &Path) -> Result<String> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !path.is_file() {
        return Err(format!("Expected a local media file: {}", path.display()));
    }
    let path = path.to_str().ok_or("The path is not valid UTF-8")?;
    // Canonicalize uses UNC verbatim syntax on Windows. Keep this syntax for
    // native filesystem code but give the media tools an ordinary Win32 path.
    #[cfg(windows)]
    let path = {
        let normalized = path.strip_prefix(r"\\?\").unwrap_or(path);
        if normalized.starts_with(r"\\") || normalized.starts_with(r"UNC\") {
            return Err(
                "Network share paths are outside this prototype's local media scope".into(),
            );
        }
        normalized
    };
    Ok(path.into())
}

/// Runs a media command with cancellation, a timeout and an output size limit.
/// Returns its standard output only after successful completion.
pub fn run(
    command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
    max_output: u64,
) -> Result<Vec<u8>> {
    run_capture(command, cancel, timeout, max_output, false)
}

/// Captures stderr on success for tools that emit inspection data there.
pub(crate) fn diagnostics(
    command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
    max_output: u64,
) -> Result<Vec<u8>> {
    run_capture(command, cancel, timeout, max_output, true)
}

fn run_capture(
    mut command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
    max_output: u64,
    diagnostics: bool,
) -> Result<Vec<u8>> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    // Files avoid a deadlock when a child fills stdout or stderr, and let us
    // bound memory even if a malformed input produces huge diagnostics.
    let output = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    command
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|e| e.to_string())?)
        .stderr(errors.try_clone().map_err(|e| e.to_string())?);
    // Successful diagnostic commands can produce substantial stderr output;
    // ordinary commands need only a bounded error report.
    let error_limit = if diagnostics { max_output } else { 1_000_000 };
    // CREATE_NO_WINDOW avoids opening an auxiliary console for each tool.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    let start = Instant::now();
    // Poll both the child and the capture files so cancellation and resource
    // limits remain enforceable even when the tool produces no output.
    let status = loop {
        let checked = child.try_wait();
        if let Ok(Some(status)) = checked {
            break status;
        }
        let cancelled = cancel.load(Ordering::Relaxed);
        if checked.is_err()
            || cancelled
            || start.elapsed() > timeout
            || output.metadata().is_ok_and(|m| m.len() > max_output)
            || errors.metadata().is_ok_and(|m| m.len() > error_limit)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled {
                "Operation cancelled"
            } else {
                "Media tool exceeded its time or output limit"
            }
            .into());
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    if !status.success() {
        errors.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut message = Vec::new();
        errors
            .take(4096)
            .read_to_end(&mut message)
            .map_err(|e| e.to_string())?;
        return Err(format!(
            "{:?} ({status}): {}",
            command.get_program(),
            String::from_utf8_lossy(&message).trim()
        ));
    }
    // Cancellation may arrive just as the child exits successfully.
    if cancel.load(Ordering::Relaxed) {
        return Err("Operation cancelled".into());
    }
    let mut output = if diagnostics { errors } else { output };
    if output.metadata().map_err(|e| e.to_string())?.len() > max_output {
        return Err("Media tool output exceeds limit".into());
    }
    output.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Limit the demuxer explicitly. Never hand off unrecognized playlists,
/// references, pseudo-protocols or arbitrary paths to automatic detection.
pub fn media_format(path: &Path) -> Result<&'static str> {
    if !path.is_file() {
        return Err(format!("Expected a local media file: {}", path.display()));
    }
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut header = [0; 12];
    file.read_exact(&mut header)
        .map_err(|_| "Truncated media header")?;
    if matches!(
        &header[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"
    ) {
        Ok("mov")
    } else if header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        Ok("matroska")
    } else if header.starts_with(b"RIFF") && &header[8..] == b"WAVE" {
        Ok("wav")
    } else {
        Err("Only local MP4, MOV and Matroska media with recognized headers are supported".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_an_active_media_tool() {
        let flag = AtomicBool::new(false);
        let start = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                flag.store(true, Ordering::Relaxed);
            });
            let mut command = Command::new(tool("ffmpeg"));
            command.args([
                "-v",
                "error",
                "-re",
                "-f",
                "lavfi",
                "-i",
                "color=s=16x16:r=5",
                "-t",
                "30",
                "-f",
                "null",
                "-",
            ]);
            let result = run(command, &flag, Duration::from_secs(5), 100_000);
            assert_eq!(result.unwrap_err(), "Operation cancelled");
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
