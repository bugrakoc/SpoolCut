#![cfg_attr(windows, windows_subsystem = "windows")]

mod application;
#[cfg(feature = "diagnostics")]
mod diagnostics;
mod edit;
mod export;
mod media;
mod mpv;
mod preview;
mod process;
mod project;
mod timing;
mod validation;

use application::{App, event};
use preview::{Preview, VideoMode};
use slint::ComponentHandle;
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

slint::include_modules!();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gui {
    Auto,
    OpenGl,
    Software,
}

enum Run {
    Editor(Vec<PathBuf>),
    Smoke(PathBuf),
    Benchmark(PathBuf, Duration, Duration),
    Startup,
}

fn run_gui(run: Run, gui: Gui, video: VideoMode) -> process::Result<bool> {
    let started = Instant::now();
    let software = gui == Gui::Software
        || !cfg!(feature = "opengl")
        || (cfg!(windows) && gui == Gui::Auto && video != VideoMode::OpenGl);
    let renderer = if software { "software" } else { "femtovg" };
    let builder = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into());
    #[cfg(target_os = "linux")]
    let builder = builder.with_winit_window_attributes_hook(|attributes| {
        use slint::winit_030::winit::platform::{
            wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11,
        };
        let id = "io.github.bugrakoc.SpoolCut.SlintPrototypeV2";
        WindowAttributesExtX11::with_name(
            WindowAttributesExtWayland::with_name(attributes, id, ""),
            id,
            id,
        )
    });
    {
        #[cfg(feature = "diagnostics")]
        let _phase = diagnostics::time("slint_backend_select");
        builder.select().map_err(|e| e.to_string())?;
    }
    let ui = {
        #[cfg(feature = "diagnostics")]
        let _phase = diagnostics::time("slint_component_create");
        Editor::new().map_err(|e| e.to_string())?
    };
    let mute = matches!(run, Run::Smoke(..)) || std::env::var_os("SPOOLCUT_SLINT_MUTE").is_some();
    let preview = Preview::attach(&ui, video, mute, software)?;
    if std::env::var_os("SPOOLCUT_SLINT_GUI_FALLBACK").is_some() {
        ui.set_status("OpenGL GUI initialization failed. Started with the software GUI.".into());
    }
    let app = App::install(&ui, preview, started, matches!(run, Run::Benchmark(..)));
    let timer = slint::Timer::default();
    let mut validation = match run {
        Run::Editor(paths) => {
            if let [path] = paths.as_slice()
                && path.extension().is_some_and(|ext| ext == "json")
            {
                app.borrow_mut().open(path.clone());
            } else {
                app.borrow_mut().import(paths);
            }
            None
        }
        Run::Smoke(path) => Some(validation::Validation::smoke(path)),
        Run::Benchmark(path, duration, idle) => {
            Some(validation::Validation::benchmark(path, duration, idle))
        }
        Run::Startup => Some(validation::Validation::startup()),
    };
    let passed = std::rc::Rc::new(std::cell::Cell::new(true));
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(25), {
        let app = app.clone();
        let passed = passed.clone();
        move || {
            let mut app = app.borrow_mut();
            app.tick();
            if let Some(result) = validation.as_mut().and_then(|check| check.tick(&mut app)) {
                validation = None;
                if let Err(error) = result {
                    event("validation_failed", &serde_json::json!(error));
                    passed.set(false);
                }
                let _ = slint::quit_event_loop();
            }
        }
    });
    let result = ui.run();
    #[cfg(feature = "diagnostics")]
    diagnostics::report("main_loop_end");
    let ready = app.borrow().first_ready.is_some();
    app.borrow_mut().shutdown();
    if let Err(error) = result {
        if !ready && !software && gui == Gui::Auto && video != VideoMode::OpenGl {
            event("gui_fallback", &serde_json::json!(error.to_string()));
            return Ok(false);
        }
        return Err(error.to_string());
    }
    if !passed.get() {
        return Err("Validation failed".into());
    }
    Ok(true)
}

fn modes() -> process::Result<(Gui, VideoMode)> {
    let gui = match std::env::var("SPOOLCUT_SLINT_GUI").as_deref() {
        Ok("software") => Gui::Software,
        Ok("opengl") if cfg!(feature = "opengl") => Gui::OpenGl,
        Ok("opengl") => return Err("This build has no OpenGL GUI".into()),
        Err(_) | Ok("auto") => Gui::Auto,
        Ok(_) => return Err("SPOOLCUT_SLINT_GUI must be auto, opengl or software".into()),
    };
    let video = match std::env::var("SPOOLCUT_SLINT_VIDEO").as_deref() {
        Ok("opengl") => VideoMode::OpenGl,
        Ok("software") => VideoMode::Software,
        Err(_) | Ok("auto") => VideoMode::Auto,
        Ok(_) => return Err("SPOOLCUT_SLINT_VIDEO must be auto, opengl or software".into()),
    };
    if (!cfg!(feature = "opengl") || gui == Gui::Software) && video == VideoMode::OpenGl {
        return Err("OpenGL video requires the OpenGL GUI in this build".into());
    }
    Ok((gui, video))
}

fn entry(args: &[OsString]) -> process::Result<()> {
    let ordinal = |i: usize| {
        args.get(i)
            .map(PathBuf::from)
            .ok_or("Missing path argument".to_owned())
    };
    match args.first().and_then(|arg| arg.to_str()) {
        Some("--version") => {
            println!(
                "SpoolCut Rust + Slint Prototype {}",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("--source-revision") => {
            println!("{}", env!("SPOOLCUT_SLINT_SOURCE_ID"));
            return Ok(());
        }
        Some("--inspect") => {
            let media = media::inspect(&ordinal(1)?, &AtomicBool::new(false))?;
            println!(
                "{}",
                serde_json::json!({
                    "video_codec": media.codec, "audio_codec": media.audio, "width": media.width,
                    "height": media.height, "video_time_base": media.base.to_string(),
                    "nominal_fps": media.nominal.map(|rate| rate.to_string()), "start_pts": media.start,
                    "end_pts": media.end, "safe_boundaries": media.boundaries, "frames": media.frames.len(),
                    "cfr": media.cfr, "preview_only": media.preview_only
                })
            );
            return Ok(());
        }
        Some("--export") => {
            let cancel = AtomicBool::new(false);
            let edit = project::open(&ordinal(1)?, &cancel)?;
            println!("{}", export::export(&edit, &ordinal(2)?, &cancel)?);
            return Ok(());
        }
        _ => {}
    }
    let run = match args.first().and_then(|arg| arg.to_str()) {
        Some("--startup") => Run::Startup,
        Some("--smoke") => Run::Smoke(ordinal(1)?),
        Some("--benchmark") => {
            let seconds = |i: usize, fallback: u64| -> process::Result<Duration> {
                args.get(i)
                    .map(|arg| {
                        arg.to_str()
                            .and_then(|s| s.parse().ok())
                            .map(Duration::from_secs)
                            .ok_or("Invalid duration".into())
                    })
                    .unwrap_or(Ok(Duration::from_secs(fallback)))
            };
            Run::Benchmark(ordinal(1)?, seconds(2, 60)?, seconds(3, 5)?)
        }
        Some(arg) if arg.starts_with("--") => return Err(format!("Unknown option {arg}")),
        _ => Run::Editor(args.iter().map(PathBuf::from).collect()),
    };
    let (gui, video) = modes()?;
    if !run_gui(run, gui, video)? {
        let result =
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .env("SPOOLCUT_SLINT_GUI", "software")
                .env("SPOOLCUT_SLINT_GUI_FALLBACK", "1")
                .args(args)
                .status()
                .map_err(|e| e.to_string())?;
        if !result.success() {
            return Err(format!("Software GUI exited with {result}"));
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    windows_console::attach();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match entry(&args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("SpoolCut prototype: {error}");
            if !args
                .first()
                .and_then(|arg| arg.to_str())
                .is_some_and(|arg| arg.starts_with("--"))
            {
                let _ = rfd::MessageDialog::new()
                    .set_title("SpoolCut Rust + Slint Prototype")
                    .set_description(&error)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            }
            std::process::ExitCode::FAILURE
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
        // The constant identifies the launching process's console. Explorer
        // has none, in which case AttachConsole fails and we stay GUI-only.
        unsafe {
            AttachConsole(u32::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_media_and_absent_paths_do_not_reach_the_demuxer() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "#EXTM3U\nhttps://example.invalid/video.mp4\n").unwrap();
        assert!(process::media_format(file.path()).is_err());
        assert!(process::media_format(std::path::Path::new("missing-local-media.mov")).is_err());
    }
}
