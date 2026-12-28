//! Parent side of one export. The queue and the only operation that can
//! publish to the user's destination stay in this process.
use super::{
    protocol::{self, Event, Request},
    *,
};
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

const GRACE: Duration = Duration::from_secs(5);

/// Installed applications always use their sibling. Cargo's hashed test
/// executables live under build/<package>/<hash>/out or the older deps/.
fn executable() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut dir = exe.parent().ok_or("Missing executable directory")?;
    if let Some((name, hash)) = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.rsplit_once('-'))
        && matches!(name, "spoolcut" | "spoolcut_desktop")
        && hash.len() == 16
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let package = if name == "spoolcut" {
            "spoolcut-core"
        } else {
            "spoolcut-desktop"
        };
        if dir.ends_with(Path::new("build").join(package).join(hash).join("out")) {
            dir = dir
                .ancestors()
                .nth(4)
                .ok_or("Missing Cargo output directory")?;
        } else if dir.ends_with("deps") {
            dir = dir.parent().ok_or("Missing Cargo output directory")?;
        }
    }
    Ok(dir.join(format!("spoolcut-export{}", std::env::consts::EXE_SUFFIX)))
}

/// Reap even on malformed messages, failed startup or callback unwinding.
/// The Unix process group includes any media tool left by a crashed worker.
struct Worker {
    process: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    exit: Option<std::process::ExitStatus>,
}

impl Worker {
    /// A descendant may still hold a protocol pipe open after worker death.
    /// Release containment immediately, before waiting for the reader's EOF.
    fn terminate_tree(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        #[cfg(unix)]
        {
            let pid = self.process.id() as i32;
            // SAFETY: process_group(0) created a separate group led by
            // this child. A negative ID addresses only that group.
            if pid > 1 {
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
        }
    }

    /// Cache the status so a reaped process group is never targeted twice.
    fn poll(&mut self) -> Result<Option<std::process::ExitStatus>> {
        if self.exit.is_none() {
            self.exit = self.process.try_wait().map_err(|e| e.to_string())?;
            if self.exit.is_some() {
                self.terminate_tree();
            }
        }
        Ok(self.exit)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.exit.is_some() {
            return;
        }
        self.terminate_tree();
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Pipe I/O runs outside the supervisor so cancellation remains bounded
/// even if an incompatible child stops reading a large job or goes silent.
fn supervise(
    path: &Path,
    prepare: impl FnOnce() -> Result<Request>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<Export> {
    let mut command = Command::new(path);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = Worker {
        process: command
            .spawn()
            .map_err(|e| format!("Cannot start {}: {e}", path.display()))?,
        #[cfg(windows)]
        job: None,
        exit: None,
    };
    #[cfg(windows)]
    {
        // Assign before Start can launch tools. Only the supervisor owns
        // the non-inheritable kill-on-close job handle.
        child.job = Some(contain(&child.process)?);
    }
    let mut input = child.process.stdin.take().unwrap();
    let mut output = BufReader::new(child.process.stdout.take().unwrap());
    let (tx, rx) = mpsc::sync_channel(1);
    let (start, job) = mpsc::channel();
    let mut prepare = Some(prepare);
    let (stop, control) = mpsc::channel();
    std::thread::Builder::new()
        .name("export-pipe".into())
        .spawn(move || {
            let run = || -> Result<()> {
                if !matches!(protocol::receive::<Event>(&mut output, 4096)?, Event::Ready) {
                    return Err("Expected export worker handshake".into());
                }
                tx.send(Ok(Event::Ready)).map_err(|e| e.to_string())?;
                let request = job.recv().map_err(|e| e.to_string())?;
                protocol::send(&mut input, protocol::Command::Start(Box::new(request)))?;
                // Keep stdin open until the supervisor has seen process exit.
                std::thread::Builder::new()
                    .name("export-cancel".into())
                    .spawn(move || {
                        if control.recv().is_ok() {
                            let _ = protocol::send(&mut input, protocol::Command::Cancel);
                        }
                    })
                    .map_err(|e| e.to_string())?;
                loop {
                    let event = protocol::receive::<Event>(&mut output, 1 << 20)?;
                    let terminal = matches!(event, Event::Error(_) | Event::Complete(_));
                    tx.send(Ok(event)).map_err(|e| e.to_string())?;
                    if terminal {
                        if !output.fill_buf().map_err(|e| e.to_string())?.is_empty() {
                            return Err("Unexpected trailing export message".into());
                        }
                        return Ok(());
                    }
                }
            };
            if let Err(error) = run() {
                let _ = tx.send(Err(error));
            }
        })
        .map_err(|e| e.to_string())?;
    let mut deadline = Some(Instant::now() + Duration::from_secs(30));
    let mut stopping = false;
    let mut result = None;
    let mut drain_until = None;
    loop {
        if !stopping && cancel.load(Ordering::Relaxed) {
            stopping = true;
            let _ = stop.send(());
            deadline = Some(Instant::now() + GRACE);
        }
        // Exit and protocol delivery are independent. Preserve queued errors,
        // completion and trailing-data checks even when exit wins the race.
        if drain_until.is_none() && child.poll()?.is_some() {
            drain_until = Some(Instant::now() + Duration::from_secs(2));
        }
        if drain_until.is_some_and(|d| Instant::now() >= d) {
            media::check_cancel(cancel)?;
            return Err("Export worker exited with an open protocol pipe".into());
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            media::check_cancel(cancel)?;
            return Err("Export worker timed out during startup or shutdown".into());
        }
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(Ok(Event::Ready)) => {
                media::check_cancel(cancel)?;
                let request = prepare.take().ok_or("Duplicate worker handshake")?()?;
                start.send(request).map_err(|e| e.to_string())?;
            }
            Ok(Ok(Event::Progress(n))) if n < 100 => {
                progress(n);
                if !stopping {
                    deadline = None;
                }
            }
            Ok(Ok(Event::Complete(done))) => {
                result = Some(done);
                deadline = Some(Instant::now() + GRACE);
            }
            Ok(Ok(Event::Error(e))) | Ok(Err(e)) => {
                media::check_cancel(cancel)?;
                return Err(e);
            }
            Ok(_) => return Err("Invalid export worker response".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                media::check_cancel(cancel)?;
                let done = result.ok_or("Export worker exited without completion")?;
                loop {
                    if let Some(status) = child.poll()? {
                        if status.success() {
                            return Ok(done);
                        }
                        return Err(format!("Export worker failed: {status}"));
                    }
                    if deadline.is_some_and(|d| Instant::now() >= d) {
                        return Err("Export worker failed to exit".into());
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
    }
}

/// Preserve the editor's shared replacement latches across the process
/// boundary and revalidate the destination before committing the result.
#[allow(clippy::too_many_arguments)]
pub(super) fn export_with(
    edit: &Edit,
    format: Container,
    target: &Path,
    mode: &Mode,
    metadata: &Metadata,
    expected: Option<&media::SourceIdentity>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<Export> {
    media::check_cancel(cancel)?;
    format.check_extension(target)?;
    match target.symlink_metadata() {
        Ok(_) => return Err("output already exists".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut sources = std::collections::BTreeMap::new();
    for clip in &edit.sequence.clips {
        let source = edit
            .sources
            .get(&clip.source)
            .ok_or("Unknown export source")?;
        sources.entry(clip.source.clone()).or_insert_with(|| {
            (
                source.path.clone(),
                source.media.as_ref().and_then(|m| m.identity.clone()),
            )
        });
    }
    let check = || -> Result<()> {
        for id in sources.keys() {
            let source = &edit.sources[id];
            if source.media.is_some() || source.changed() {
                source.available()?;
            }
        }
        Ok(())
    };
    check()?;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let directory = space::directory(parent)?;
    // Do not create even an empty staging directory for a missing or
    // incompatible worker. This guard must outlive the child on every error.
    let mut stage = None;
    let prepare = || {
        let dir = tempfile::Builder::new()
            .prefix(".spoolcut-")
            .tempdir_in(parent)
            .map_err(|e| e.to_string())?;
        let stage_path = dir.path().to_owned();
        stage = Some(dir);
        Ok(Request {
            sequence: edit.sequence.clone(),
            sources: sources.clone(),
            format,
            mode: mode.clone(),
            metadata: metadata.clone(),
            replacement: expected.cloned(),
            target: target.to_owned(),
            stage: stage_path,
        })
    };
    let result = supervise(&executable()?, prepare, cancel, progress);
    check()?;
    let done = result?;
    if directory != space::directory(parent)? {
        return Err("Output directory changed during export".into());
    }
    if let (Mode::Replace(path), Some(identity)) = (mode, expected)
        && !identity.matches(path)
    {
        return Err("Replacement audio changed during export".into());
    }
    let stage = stage.ok_or("Missing worker staging directory")?;
    let verified = stage.path().join("verified");
    if !verified
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Err("Export worker did not produce a verified file".into());
    }
    media::check_cancel(cancel)?;
    publish(&verified, target)?;
    Ok(done)
}

/// Attach the child before sending any work. Closing the parent's only
/// handle also stops descendants if either process dies unexpectedly.
#[cfg(windows)]
fn contain(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: Null security attributes create a non-inheritable handle.
    // The unnamed job is uniquely owned after the null check. Both handles
    // and the correctly sized limits buffer remain live throughout the calls.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let job = OwnedHandle::from_raw_handle(handle);
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
        {
            return Err(format!(
                "Cannot isolate export worker: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(job)
    }
}
