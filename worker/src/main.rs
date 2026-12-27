//! Headless single-job exporter. Stdout is exclusively the protocol channel.
mod remux;
use spoolcut::{
    export::{
        protocol::{self, Command, Event},
        stage_job,
    },
    process::Result,
};
use std::{
    io,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
};

static CANCEL: AtomicBool = AtomicBool::new(false);

/// Read control independently of FFmpeg. Losing the parent, invalid input
/// and explicit cancellation all revoke permission to continue.
fn run() -> Result<()> {
    protocol::send(&mut io::stdout(), Event::Ready)?;
    let Command::Start(job) = protocol::receive(&mut io::stdin().lock(), 128 << 20)? else {
        return Err("Expected export job".into());
    };
    std::thread::Builder::new()
        .name("export-control".into())
        .spawn(|| {
            let _ = protocol::receive::<Command>(&mut io::stdin().lock(), 1024);
            CANCEL.store(true, Ordering::Relaxed);
        })
        .map_err(|e| e.to_string())?;
    let result = stage_job::<remux::Writer>(*job, &CANCEL, &mut |percent| {
        if protocol::send(&mut io::stdout(), Event::Progress(percent)).is_err() {
            CANCEL.store(true, Ordering::Relaxed);
        }
    })?;
    protocol::send(&mut io::stdout(), Event::Complete(result))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Err(e) = protocol::send(&mut io::stdout(), Event::Error(error)) {
                eprintln!("{e}");
            }
            ExitCode::FAILURE
        }
    }
}
