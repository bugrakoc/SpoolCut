//! Desktop process entry, CLI dispatch and renderer startup fallback.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(feature = "allocation-profile")]
mod alloc_profile;
mod app;
mod levels;
mod magnetic;
mod preview;
mod session;
mod system;
mod thumbnails;
mod timeline;
mod validation;
#[cfg(target_os = "linux")]
mod wayland_drop;

use preview::Mode;
mod mpv;
use spoolcut::process::Result;
use spoolcut_cli as cli;
use std::{ffi::OsString, path::PathBuf, process::ExitCode};

const TITLE: &str = "SpoolCut";
const APP_ID: &str = "io.github.bugrakoc.SpoolCut";

#[cfg(windows)]
#[derive(Debug)]
struct SystemGlError(String);

#[cfg(windows)]
impl std::fmt::Display for SystemGlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "System OpenGL 3.3 or later is required (detected {})",
            self.0
        )
    }
}

#[cfg(windows)]
impl std::error::Error for SystemGlError {}

/// Window rendering policy, separate from the libmpv video renderer mode.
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

/// Starts Mesa software GL in a separate process, avoiding driver selection
/// changes after the parent has initialized graphics libraries.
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

/// Resolves startup options and retries only classified graphics failures.
fn entry(args: &[OsString]) -> Result<()> {
    let path = |index| {
        args.get(index)
            .map(PathBuf::from)
            .ok_or("Missing path argument".to_owned())
    };
    let action = args.first().and_then(|arg| arg.to_str());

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
    // The child marker prevents recursive relaunch in software mode.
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
    match app::run(run, gui, video()?) {
        Err(error) if gui == Gui::Auto && graphics_startup_failed(&error) => {
            tracing::warn!(%error, "gui_fallback");
            start_software(args, true)
                .map_err(|fallback| format!("System OpenGL startup failed: {error}. {fallback}"))
        }
        Err(error) if gui == Gui::OpenGl && graphics_startup_failed(&error) => Err(format!(
            "System OpenGL startup failed: {error}. Try SPOOLCUT_EGUI_GUI=software."
        )),
        other => other.map_err(|error| error.to_string()),
    }
}

/// Restricts automatic software fallback to graphics initialization errors.
fn graphics_startup_failed(error: &eframe::Error) -> bool {
    #[cfg(windows)]
    if matches!(error, eframe::Error::AppCreation(reason) if reason.is::<SystemGlError>()) {
        return true;
    }
    matches!(
        error,
        eframe::Error::Glutin(_) | eframe::Error::NoGlutinConfigs(..) | eframe::Error::OpenGL(_)
    )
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
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Console commands bypass renderer startup entirely, including fallback.
    if let Some(action) = args
        .first()
        .and_then(|arg| arg.to_str())
        .filter(|action| cli::is_action(action))
    {
        #[cfg(windows)]
        windows_console::attach();
        return cli::run(if action == "--cli" { &args[1..] } else { &args });
    }
    #[cfg(windows)]
    windows_console::attach();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .without_time()
        .init();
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
        // SAFETY: ATTACH_PARENT_PROCESS is the documented sentinel; no pointers.
        unsafe { AttachConsole(u32::MAX) };
    }
}
