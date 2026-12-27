//! File-manager integration runs on a worker, outside the editor render loop.
use std::{path::Path, process::Command};

/// Pass paths as arguments, never as shell expressions. Missing sources can
/// still have a useful parent folder, particularly during relinking.
pub(super) fn show(path: &Path) -> Result<String, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let dir = path
        .parent()
        .filter(|p| p.is_dir())
        .ok_or("Source directory unavailable")?;
    let exists = path.is_file();
    if exists && select(&path) {
        return Ok(format!("Revealed {}", path.display()));
    }
    let manager = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let status = Command::new(manager)
        .env_remove("LD_LIBRARY_PATH")
        .arg(dir)
        .status();
    if !status.is_ok_and(|s| cfg!(windows) || s.success()) {
        return Err(format!("Cannot open file manager for {}", dir.display()));
    }
    Ok(format!(
        "{}{}",
        if exists {
            "Opened "
        } else {
            "File missing. Opened "
        },
        dir.display()
    ))
}

/// Explorer can return a nonzero status even after successful dispatch.
#[cfg(windows)]
fn select(path: &Path) -> bool {
    Command::new("explorer.exe")
        .arg("/select,")
        .arg(path)
        .status()
        .is_ok()
}

/// Dolphin and other FileManager1 implementations accept an array of URIs.
#[cfg(target_os = "linux")]
fn select(path: &Path) -> bool {
    use percent_encoding::{NON_ALPHANUMERIC, percent_encode};
    use std::os::unix::ffi::OsStrExt;
    const ESCAPE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'.')
        .remove(b'-')
        .remove(b'_');
    let uri = percent_encode(path.as_os_str().as_bytes(), ESCAPE);
    // Host desktop utilities must load their own libraries outside the AppImage.
    Command::new("dbus-send")
        .env_remove("LD_LIBRARY_PATH")
        .args([
            "--session",
            "--print-reply",
            "--reply-timeout=3000",
            "--dest=org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("array:string:file://{uri}"),
            "string:",
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn select(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && Command::new("open")
            .arg("-R")
            .arg(path)
            .status()
            .is_ok_and(|s| s.success())
}
