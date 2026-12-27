// SPDX-License-Identifier: GPL-3.0-only
//! Console entry point shared by the standalone CLI and the editor's compatibility flags.
use spoolcut::{export, media, plan, process::Result, project};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
};

// Signal handlers only request cancellation; normal execution performs cleanup.
static CANCELLED: AtomicBool = AtomicBool::new(false);

const CLI_USAGE: &str = "SpoolCut stream-copy editor\n  spoolcut inspect SOURCE\n  spoolcut save-as PROJECT OUTPUT.spoolcut\n  spoolcut plan PROJECT.spoolcut\n  spoolcut export PROJECT.spoolcut OUTPUT.{m4a,wav,mka} --audio-only\n  spoolcut export PROJECT.spoolcut OUTPUT.wav --audio-only-pcm [--smooth-audio-cuts]\n  spoolcut export PROJECT.spoolcut OUTPUT.{mkv,mov} [--pcm] [--smooth-audio-cuts]\n  spoolcut export PROJECT.spoolcut OUTPUT.{mkv,mp4,mov} [--copy | --video-only | --replace PATH | --encode-pcm | --encode-pcm-preserve-pitch]";

/// Recognizes console actions that must bypass desktop renderer startup.
pub fn is_action(action: &str) -> bool {
    matches!(
        action,
        "inspect"
            | "plan"
            | "export"
            | "--inspect"
            | "--export"
            | "--version"
            | "--cli"
            | "-h"
            | "--help"
    )
}

#[cfg(unix)]
fn install_interrupt_handler() -> Result<()> {
    extern "C" fn interrupt(_: libc::c_int) {
        CANCELLED.store(true, Ordering::Relaxed);
    }
    // The handler only writes a lock-free atomic and stays registered until process exit.
    // SAFETY: The handler has the platform C ABI and process-long lifetime;
    // it performs only an atomic store.
    let previous =
        unsafe { libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t) };
    if previous == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn install_interrupt_handler() -> Result<()> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
    }

    extern "system" fn interrupt(event: u32) -> i32 {
        if matches!(event, 0 | 1) {
            CANCELLED.store(true, Ordering::Relaxed);
            1
        } else {
            0
        }
    }
    // The handler stays registered until process exit and only writes a lock-free atomic.
    // SAFETY: The registered function has the required system ABI and does
    // not borrow stack data or other resources with shorter lifetimes.
    if unsafe { SetConsoleCtrlHandler(interrupt, 1) } == 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    Ok(())
}

/// Dispatches a console action and maps errors to process exit status.
/// Interrupted operations return the conventional status 130.
pub fn run(args: &[OsString]) -> ExitCode {
    let result = dispatch(args);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "spoolcut: {error}");
            if CANCELLED.load(Ordering::Relaxed) {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn print(output: &str) -> Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{output}")
        .and_then(|_| stdout.flush())
        .map_err(|error| error.to_string())
}

fn print_json(value: &serde_json::Value) -> Result<()> {
    print(&serde_json::to_string_pretty(value).map_err(|error| error.to_string())?)
}

/// Keeps machine-readable commands and legacy editor flags on the same
/// inspection, planning and export implementation.
fn dispatch(args: &[OsString]) -> Result<()> {
    let path = |index| {
        args.get(index)
            .map(PathBuf::from)
            .ok_or("Missing path argument".to_owned())
    };
    let action = args.first().and_then(|arg| arg.to_str());
    install_interrupt_handler()?;
    match action {
        None if args.is_empty() => print(CLI_USAGE),
        Some("-h" | "--help") if args.len() == 1 => print(CLI_USAGE),
        Some("inspect") if args.len() == 2 => {
            let value = plan::inspect(&path(1)?, &CANCELLED)?;
            print_json(&value)
        }
        Some("save-as") if args.len() == 3 => {
            // The planner omits unused bin entries. Saving must retain them.
            let edit = project::open(&path(1)?, &CANCELLED)?;
            project::save(&project::save_name(path(2)?), &edit)
        }
        Some("plan") if args.len() == 2 => {
            let edit = project::open_for_cli(&path(1)?, &CANCELLED)?;
            let value = plan::plan(&edit, &CANCELLED)?;
            print_json(&value)
        }
        Some("export") if (3..=5).contains(&args.len()) => {
            let edit = project::open_for_cli(&path(1)?, &CANCELLED)?;
            use export::Mode;
            let smooth = args.len() > 3
                && args.last().is_some_and(|s| s == "--smooth-audio-cuts")
                && args[3] != "--replace";
            let mode = match (
                args.len() - usize::from(smooth),
                args.get(3).and_then(|s| s.to_str()),
            ) {
                (3, _) if smooth => Mode::PCM,
                (3, _) => Mode::Auto,
                (4, Some("--copy")) => Mode::Copy,
                (4, Some("--pcm")) => Mode::PCM,
                (4, Some("--video-only")) => Mode::Video,
                (4, Some("--audio-only-pcm")) => Mode::WAV,
                (4, Some("--audio-only")) => Mode::Audio,
                (5, Some("--replace")) => Mode::Replace(path(4)?),
                (4, Some("--encode-pcm")) => Mode::Encode {
                    preserve_pitch: false,
                },
                (4, Some("--encode-pcm-preserve-pitch")) => Mode::Encode {
                    preserve_pitch: true,
                },
                _ => return Err(CLI_USAGE.into()),
            };
            let mode = if smooth {
                if !mode.native() {
                    return Err("Smooth audio cuts requires rendered native PCM".into());
                }
                Mode::Native {
                    only: mode.audio_only(),
                    smooth: true,
                }
            } else {
                mode
            };
            let target = path(2)?;
            let format = export::Container::for_path(&target)
                .ok_or("Use .m4a, .wav or .mka for Audio only, otherwise use a .mkv, .mp4 or .mov extension")?;
            let result = export::export_selected(&edit, format, &target, &mode, &CANCELLED)?;
            match result.promotion {
                Some(value) => print_json(&value),
                None => Ok(()),
            }
        }
        Some("--version") if args.len() == 1 => {
            print(&format!("SpoolCut {}", env!("CARGO_PKG_VERSION")))
        }
        Some("--inspect") if args.len() == 2 => {
            let m = media::inspect(&path(1)?, &CANCELLED)?;
            print_json(&serde_json::json!({
                "video_codec": m.codec, "audio_codec": m.audio, "width": m.width,
                "height": m.height, "video_time_base": m.base.to_string(),
                "nominal_fps": m.nominal.map(|rate| rate.to_string()), "start_pts": m.start,
                "end_pts": m.end, "safe_boundaries": m.boundaries, "frames": m.frames.len(),
                "cfr": m.cfr, "preview_only": m.preview_only
            }))
        }
        Some("--export") if args.len() == 3 => {
            let edit = project::open_for_cli(&path(1)?, &CANCELLED)?;
            print(&export::export(&edit, &path(2)?, &CANCELLED)?.message)
        }
        _ => Err(format!("invalid arguments\n{CLI_USAGE}")),
    }
}
