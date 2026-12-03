#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(feature = "allocation-profile")]
mod alloc_profile;
mod app;
mod preview;
mod session;
mod timeline;
mod validation;

use preview::Mode;
use spoolcut_egui_prototype::{export, media, process::Result, project};
use std::{ffi::OsString, path::PathBuf, process::ExitCode, sync::atomic::AtomicBool};

const TITLE: &str = "SpoolCut Rust + egui Prototype V2";
const APP_ID: &str = "io.github.bugrakoc.SpoolCut.EguiPrototypeV2";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gui {
    Auto,
    OpenGl,
    Software,
}

fn gui() -> Result<Gui> {
    match std::env::var("SPOOLCUT_EGUI_GUI")
        .as_deref()
        .unwrap_or("auto")
    {
        "auto" => Ok(Gui::Auto),
        "opengl" => Ok(Gui::OpenGl),
        "software" => Ok(Gui::Software),
        other => Err(format!("Unknown GUI mode {other}")),
    }
}

fn video() -> Result<Mode> {
    match std::env::var("SPOOLCUT_EGUI_VIDEO")
        .as_deref()
        .unwrap_or("auto")
    {
        "auto" => Ok(Mode::Auto),
        "opengl" => Ok(Mode::OpenGl),
        "software" => Ok(Mode::Software),
        other => Err(format!("Unknown video mode {other}")),
    }
}

fn start_software(args: &[OsString], fallback: bool) -> Result<()> {
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let executable = if bundled_software()? {
        current
    } else {
        current
            .parent()
            .ok_or("Missing executable directory")?
            .join("../software")
            .join(current.file_name().ok_or("Missing executable name")?)
            .canonicalize()
            .map_err(|error| format!("Locate the bundled Mesa software editor: {error}"))?
    };
    #[cfg(not(windows))]
    let executable = current;
    let mut command = std::process::Command::new(&executable);
    command
        .args(args)
        .env("SPOOLCUT_EGUI_GUI", "software")
        .env("SPOOLCUT_EGUI_SOFTWARE_CHILD", "1")
        .env("GALLIUM_DRIVER", "llvmpipe");
    #[cfg(windows)]
    {
        let software = executable.parent().ok_or("Missing software directory")?;
        let driver = software.join("opengl32.dll");
        if !driver.is_file() || !software.join("libgallium_wgl.dll").is_file() {
            return Err(
                "Software GUI requires the portable package containing Mesa llvmpipe".into(),
            );
        }
        command
            .env("GLUTIN_WGL_OPENGL_DLL", driver)
            .env_remove("MESA_LOADER_DRIVER_OVERRIDE");
    }
    if cfg!(target_os = "linux") {
        command
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .env_remove("__EGL_VENDOR_LIBRARY_FILENAMES")
            .env_remove("__GLX_VENDOR_LIBRARY_NAME")
            .env_remove("MESA_LOADER_DRIVER_OVERRIDE");
    }
    if fallback && video()? == Mode::Auto {
        command.env("SPOOLCUT_EGUI_VIDEO", "software");
    }
    let result = command
        .status()
        .map_err(|e| format!("Software GUI {}: {e}", executable.display()))?;
    if result.success() {
        Ok(())
    } else {
        Err(format!("Software GUI exited with {result}"))
    }
}

#[cfg(windows)]
fn bundled_software() -> Result<bool> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = exe.parent().ok_or("Missing executable directory")?;
    Ok(directory.join("opengl32.dll").is_file() && directory.join("libgallium_wgl.dll").is_file())
}

fn entry(args: &[OsString]) -> Result<()> {
    let path = |index| {
        args.get(index)
            .map(PathBuf::from)
            .ok_or("Missing path argument".to_owned())
    };
    let action = args.first().and_then(|arg| arg.to_str());
    match action {
        Some("--version") => {
            println!("{TITLE} {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--inspect") => {
            let m = media::inspect(&path(1)?, &AtomicBool::new(false))?;
            println!(
                "{}",
                serde_json::json!({
                    "video_codec": m.codec, "audio_codec": m.audio, "width": m.width,
                    "height": m.height, "video_time_base": m.base.to_string(),
                    "nominal_fps": m.nominal.map(|rate| rate.to_string()), "start_pts": m.start,
                    "end_pts": m.end, "safe_boundaries": m.boundaries, "frames": m.frames.len(),
                    "cfr": m.cfr, "preview_only": m.preview_only
                })
            );
            return Ok(());
        }
        Some("--export") => {
            let cancel = AtomicBool::new(false);
            let edit = project::open(&path(1)?, &cancel)?;
            println!("{}", export::export(&edit, &path(2)?, &cancel)?);
            return Ok(());
        }
        _ => {}
    }

    let gui = gui()?;
    #[cfg(windows)]
    let gui = if bundled_software()? {
        if gui == Gui::OpenGl {
            return Err("System OpenGL mode requires the editor in the bin directory".into());
        }
        Gui::Software
    } else {
        gui
    };
    if gui == Gui::Software && std::env::var_os("SPOOLCUT_EGUI_SOFTWARE_CHILD").is_none() {
        return start_software(args, false);
    }
    let run = match action {
        Some("--startup") => app::Run::Startup,
        Some("--smoke") => app::Run::Smoke(path(1)?),
        Some("--benchmark") => {
            app::Run::Benchmark(path(1)?, duration(args, 2, 60)?, duration(args, 3, 5)?)
        }
        Some(arg) if arg.starts_with("--") => return Err(format!("Unknown option {arg}")),
        _ => app::Run::Editor(args.iter().map(PathBuf::from).collect()),
    };
    let result = app::run(run, gui, video()?);
    match result {
        Err(error)
            if gui == Gui::Auto
                && matches!(
                    &error,
                    eframe::Error::Glutin(_)
                        | eframe::Error::NoGlutinConfigs(..)
                        | eframe::Error::OpenGL(_)
                ) =>
        {
            tracing::warn!(%error, "gui_fallback");
            start_software(args, true)
        }
        Err(error) if gui == Gui::OpenGl => Err(format!(
            "System OpenGL startup failed: {error}. Try SPOOLCUT_EGUI_GUI=software."
        )),
        other => other.map_err(|error| error.to_string()),
    }
}

fn duration(args: &[OsString], index: usize, default: u64) -> Result<std::time::Duration> {
    let seconds = match args.get(index) {
        None => default,
        Some(arg) => arg
            .to_str()
            .and_then(|arg| arg.parse().ok())
            .ok_or("Invalid duration")?,
    };
    Ok(std::time::Duration::from_secs(seconds))
}

fn main() -> ExitCode {
    #[cfg(windows)]
    windows_console::attach();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .without_time()
        .init();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match entry(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "spoolcut");
            if !args
                .first()
                .and_then(|arg| arg.to_str())
                .is_some_and(|arg| arg.starts_with("--"))
            {
                rfd::MessageDialog::new()
                    .set_title(TITLE)
                    .set_description(&error)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
mod windows_console {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }

    pub fn attach() {
        // Explorer has no parent console. A CLI launch can reuse the shell's.
        unsafe { AttachConsole(u32::MAX) };
    }
}
