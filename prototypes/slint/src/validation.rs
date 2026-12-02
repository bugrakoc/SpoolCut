//! Native-window smoke tests and machine-readable benchmark hooks.

use crate::{
    Action,
    application::{App, event},
    process::Result,
    timing::Time,
};
use slint::{
    ComponentHandle, LogicalPosition, PhysicalSize,
    platform::{PointerEventButton, WindowEvent},
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

enum Mode {
    Startup,
    Smoke(PathBuf),
    Benchmark {
        path: PathBuf,
        duration: Duration,
        idle: Duration,
    },
}

pub struct Validation {
    mode: Mode,
    started: Instant,
    phase_start: Instant,
    phase: u8,
    baseline_frames: u64,
    baseline_restarts: u64,
    seeks: Vec<u128>,
    expect_ready: bool,
}

impl Validation {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            started: Instant::now(),
            phase_start: Instant::now(),
            phase: 0,
            baseline_frames: 0,
            baseline_restarts: 0,
            seeks: Vec::new(),
            expect_ready: false,
        }
    }

    pub fn smoke(path: PathBuf) -> Self {
        Self::new(Mode::Smoke(path))
    }

    pub fn benchmark(path: PathBuf, duration: Duration, idle: Duration) -> Self {
        Self::new(Mode::Benchmark {
            path,
            duration,
            idle,
        })
    }

    pub fn startup() -> Self {
        Self::new(Mode::Startup)
    }

    fn phase(&mut self, phase: u8) {
        self.phase = phase;
        self.phase_start = Instant::now();
    }

    pub fn tick(&mut self, app: &mut App) -> Option<Result<()>> {
        if app.preview.borrow().failed() {
            return Some(Err(app.preview.borrow().graphics.clone()));
        }
        if app.first_ready.is_none() && self.started.elapsed() < Duration::from_secs(8) {
            return None;
        }
        if app.first_ready.is_none() {
            return Some(Err("Renderer did not become ready".into()));
        }
        if matches!(self.mode, Mode::Startup) {
            return Some(Ok(()));
        }
        let allowed = match self.mode {
            Mode::Benchmark { duration, idle, .. } => duration + idle + Duration::from_secs(45),
            _ => Duration::from_secs(45),
        };
        if self.started.elapsed() > allowed {
            let status = app
                .ui
                .upgrade()
                .map(|ui| ui.get_status())
                .unwrap_or_default();
            return Some(Err(format!(
                "Validation timed out in phase {}: {status}",
                self.phase
            )));
        }
        match &self.mode {
            Mode::Smoke(path) => self.run_smoke(app, path.clone()),
            Mode::Benchmark {
                path,
                duration,
                idle,
            } => self.run_benchmark(app, path.clone(), *duration, *idle),
            Mode::Startup => None,
        }
    }

    fn run_smoke(&mut self, app: &mut App, dir: PathBuf) -> Option<Result<()>> {
        let ui = app.ui.upgrade()?;
        match self.phase {
            0 => {
                app.import(vec![dir.join("avc-aac.mp4")]);
                self.phase(1);
            }
            1 if !ui.get_busy() && ui.get_has_frame() => {
                if let Err(error) = check_pixels(app, "avc") {
                    if self.phase_start.elapsed() < Duration::from_secs(4) {
                        return None;
                    }
                    return Some(Err(error));
                }
                app.add(0);
                app.add(1);
                if app.spans.len() != 2 {
                    return Some(Err("Could not add two repeated instances".into()));
                }
                let second = app.edit.sequence.clips[1].clone();
                let scale = 100.0;
                let trim_start = ui.get_track_left() + (4.0 * scale - 2.0) as f32;
                let trim_end = ui.get_track_left() + (2.0 * scale) as f32;
                let y = ui.get_track_top() + 48.0;
                // Dispatch through Slint so the gesture and model are both exercised.
                let weak = app.ui.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() {
                        let start = LogicalPosition::new(trim_start, y);
                        let end = LogicalPosition::new(trim_end, y);
                        ui.window().dispatch_event(WindowEvent::PointerPressed {
                            position: start,
                            button: PointerEventButton::Left,
                        });
                        ui.window()
                            .dispatch_event(WindowEvent::PointerMoved { position: end });
                        ui.window().dispatch_event(WindowEvent::PointerReleased {
                            position: end,
                            button: PointerEventButton::Left,
                        });
                    }
                });
                self.expect_ready = second.start == 0 && second.end > 24000;
                self.phase(2);
            }
            2 if self.phase_start.elapsed() >= Duration::from_millis(100) => {
                if !self.expect_ready
                    || app.spans.len() != 2
                    || app.spans[1].start != Time::integer(2)
                    || app.edit.sequence.clips[1].start != 0
                    || app.spans[1].end != Time::integer(6)
                {
                    return Some(Err("Pointer trim did not preserve the second instance and derived timeline offset".into()));
                }
                app.seek(Time::new(7, 4).unwrap(), false);
                app.toggle();
                self.phase(3);
            }
            3 if app.transitions > 0 && app.position > Time::new(9, 4).unwrap() => {
                let rate = app
                    .preview
                    .borrow()
                    .player
                    .number(c"audio-params/samplerate");
                if rate != Some(48000.0) {
                    return Some(Err(format!(
                        "AAC audio clock expected 48 kHz, got {rate:?}"
                    )));
                }
                event("aac_audio_clock", &serde_json::json!({"sample_rate": rate}));
                app.toggle();
                self.baseline_restarts = app.playback_restarts;
                self.baseline_frames = app.preview.borrow().frames;
                self.phase(4);
            }
            4 if self.seeks.len() < 12 => {
                let n = self.seeks.len() as i64;
                ui.window()
                    .set_size(PhysicalSize::new(920 + n as u32 * 9, 550 + n as u32 * 6));
                app.seek(Time::new(25 + n, 10).unwrap(), false);
                self.seeks.push(self.phase_start.elapsed().as_millis());
            }
            4 if self.phase_start.elapsed() >= Duration::from_millis(550) => {
                if app.playback_restarts <= self.baseline_restarts
                    || app.preview.borrow().frames <= self.baseline_frames
                {
                    return Some(Err(format!(
                        "No new playback or rendered frame after repeated seeks/resizes (restart {} → {}, frame {} → {}, status: {})",
                        self.baseline_restarts,
                        app.playback_restarts,
                        self.baseline_frames,
                        app.preview.borrow().frames,
                        ui.get_status()
                    )));
                }
                while let Some(clip) = app.edit.sequence.clips.first() {
                    app.edit.select(Some(clip.id));
                    if let Err(error) = app.edit.remove() {
                        return Some(Err(error));
                    }
                }
                app.changed(Ok(()));
                app.import(vec![dir.join("hevc-pcm.mov")]);
                self.phase(5);
            }
            5 if !ui.get_busy() && ui.get_has_frame() => {
                if !ui.get_source_info().contains("HEVC")
                    || !ui.get_source_info().contains("pcm_s24le")
                {
                    return Some(Err(format!(
                        "HEVC/PCM media is not active: {}",
                        ui.get_source_info()
                    )));
                }
                app.toggle();
                self.baseline_frames = app.preview.borrow().frames;
                self.phase(6);
            }
            6 if app.playing
                && app.position >= Time::new(1, 4).unwrap()
                && app.preview.borrow().frames > self.baseline_frames =>
            {
                if let Err(error) = check_pixels(app, "hevc") {
                    return Some(Err(error));
                }
                let rate = app
                    .preview
                    .borrow()
                    .player
                    .number(c"audio-params/samplerate");
                if rate != Some(48000.0) {
                    return Some(Err(format!(
                        "PCM audio clock expected 48 kHz, got {rate:?}"
                    )));
                }
                if ui.get_total() != "00:04.000" {
                    return Some(Err(format!(
                        "HEVC source duration during playback: {}",
                        ui.get_total()
                    )));
                }
                event(
                    "hevc_audio_clock",
                    &serde_json::json!({ "pcm_audio_clock_hz": rate,
                        "clip_transitions": app.transitions, "seeks_and_resizes": self.seeks.len(),
                        "frames_submitted": app.preview.borrow().frames, "playback_restarts": app.playback_restarts,
                        "renderer": app.preview.borrow().graphics
                    }),
                );
                self.phase(7);
            }
            6 if self.phase_start.elapsed() >= Duration::from_secs(7) => {
                return Some(Err(format!(
                    "HEVC/PCM did not advance (playing {}, position {}s, frames {} → {}, status: {})",
                    app.playing,
                    app.position.seconds(),
                    self.baseline_frames,
                    app.preview.borrow().frames,
                    ui.get_status()
                )));
            }
            7 if !app.playing => {
                if let Err(error) = check_source_endpoint(app, "HEVC/PCM") {
                    return Some(Err(error));
                }
                self.baseline_frames = app.preview.borrow().frames;
                let scale = ui.window().scale_factor();
                ui.window().set_size(PhysicalSize::new(
                    (820.0 * scale).round() as u32,
                    (500.0 * scale).round() as u32,
                ));
                self.phase(8);
            }
            8 if app.preview.borrow().frames > self.baseline_frames => {
                if let Err(error) = check_pixels(app, "hevc-paused-after-resize") {
                    return Some(Err(error));
                }
                // Select the existing AVC source rather than depending on the
                // order of the IDs or probing another copy of the same path.
                let avc = app.edit.sources.values().position(|source| {
                    source
                        .path
                        .file_name()
                        .is_some_and(|name| name == "avc-aac.mp4")
                });
                let Some(index) = avc else {
                    return Some(Err("AVC fixture disappeared from the media bin".into()));
                };
                let weak = app.ui.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.invoke_source_selected(index as i32, false);
                    }
                });
                self.baseline_restarts = app.playback_restarts;
                self.phase(9);
            }
            9 if app.playback_restarts > self.baseline_restarts && ui.get_has_frame() => {
                if ui.get_total() != "00:04.000"
                    || ui.get_clock() != "00:00.000"
                    || !ui.get_source_info().contains("AVC")
                {
                    return Some(Err(format!(
                        "AVC source selection: {} / {} ({})",
                        ui.get_clock(),
                        ui.get_total(),
                        ui.get_source_info()
                    )));
                }
                app.toggle();
                self.phase(10);
            }
            10 if !app.playing => {
                if let Err(error) = check_source_endpoint(app, "AVC/AAC") {
                    return Some(Err(error));
                }
                app.toggle();
                self.phase(11);
            }
            11 if app.playing && app.position > Time::ZERO && app.position < Time::ONE => {
                app.toggle();
                self.phase(12);
            }
            12 => {
                // Verify the real Slint pointer hit target after the layout settles.
                let weak = app.ui.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.invoke_action(Action::Info);
                        ui.set_diagnostics(
                            "GPU diagnostic line with a full media-tool path\n"
                                .repeat(60)
                                .into(),
                        );
                    }
                });
                self.phase(13);
            }
            13 if ui.get_show_info() => {
                let physical = ui.window().size();
                let scale = ui.window().scale_factor();
                let width = physical.width as f32 / scale;
                let height = physical.height as f32 / scale;
                let right = (width + 690.0_f32.min(width - 40.0)) / 2.0;
                let bottom = (height + 425.0_f32.min(height - 40.0)) / 2.0;
                let weak = app.ui.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() {
                        let position = LogicalPosition::new(right - 29.0, bottom - 30.0);
                        ui.window().dispatch_event(WindowEvent::PointerPressed {
                            position,
                            button: PointerEventButton::Left,
                        });
                        ui.window().dispatch_event(WindowEvent::PointerReleased {
                            position,
                            button: PointerEventButton::Left,
                        });
                    }
                });
                self.phase(14);
            }
            14 => {
                if ui.get_show_info() {
                    return Some(Err(
                        "System Information Close button was not reachable".into()
                    ));
                }
                event(
                    "smoke_passed",
                    &serde_json::json!({"source_eof_codecs": ["avc-aac", "hevc-pcm"],
                    "system_information_close": true, "scale": ui.window().scale_factor(),
                    "frames_submitted": app.preview.borrow().frames}),
                );
                return Some(Ok(()));
            }
            _ => {}
        }
        None
    }

    fn run_benchmark(
        &mut self,
        app: &mut App,
        file: PathBuf,
        duration: Duration,
        idle: Duration,
    ) -> Option<Result<()>> {
        let ui = app.ui.upgrade()?;
        match self.phase {
            0 => {
                #[cfg(feature = "diagnostics")]
                crate::diagnostics::report("startup");
                event(
                    "idle_start",
                    &serde_json::json!({ "elapsed_ms": self.started.elapsed().as_millis(), "viewport": [ui.get_preview_width(), ui.get_preview_height()] }),
                );
                self.phase(1);
            }
            1 if self.phase_start.elapsed() >= idle => {
                #[cfg(feature = "diagnostics")]
                crate::diagnostics::report("empty_idle");
                event("probe_start", &serde_json::json!({}));
                app.import(vec![file]);
                self.phase(2);
            }
            2 if !ui.get_busy() && ui.get_has_frame() => {
                #[cfg(feature = "diagnostics")]
                crate::diagnostics::report("probe_and_first_picture_ready");
                app.add(0);
                if app.spans.is_empty() {
                    return Some(Err(format!(
                        "Fixture is unavailable for timeline playback: {}",
                        ui.get_status()
                    )));
                }
                app.toggle();
                self.baseline_frames = app.preview.borrow().frames;
                event(
                    "play_start",
                    &serde_json::json!({ "requested_seconds": duration.as_secs_f64() }),
                );
                self.phase(3);
            }
            3 if self.phase_start.elapsed() >= duration => {
                #[cfg(feature = "diagnostics")]
                crate::diagnostics::report("playback");
                if app.playing {
                    app.toggle();
                }
                event(
                    "play_end",
                    &serde_json::json!({
                        "elapsed_ms": self.phase_start.elapsed().as_millis(), "position_seconds": app.position.seconds(),
                        "frame_submissions": app.preview.borrow().frames.saturating_sub(self.baseline_frames),
                        "libmpv_frame_drop_count": app.metrics.dropped, "max_sampled_avsync_seconds": app.metrics.max_av_sync
                    }),
                );
                self.phase(4);
            }
            4 if self.seeks.len() < 5 => {
                self.baseline_frames = app.preview.borrow().frames;
                self.baseline_restarts = app.playback_restarts;
                let denominator = Time::integer((self.seeks.len() + 2) as i64);
                app.seek(app.duration().div(denominator).unwrap(), false);
                self.phase(5);
            }
            5 if app.playback_restarts > self.baseline_restarts
                && app.preview.borrow().frames > self.baseline_frames =>
            {
                self.seeks.push(self.phase_start.elapsed().as_millis());
                self.phase(4);
            }
            4 => {
                event(
                    "benchmark_passed",
                    &serde_json::json!({ "seek_to_render_callback_ms": self.seeks }),
                );
                return Some(Ok(()));
            }
            _ => {}
        }
        None
    }
}

fn check_source_endpoint(app: &App, name: &str) -> Result<()> {
    let ui = app.ui.upgrade().ok_or("Window closed")?;
    if app.position != Time::integer(4)
        || ui.get_clock() != "00:04.000"
        || ui.get_total() != "00:04.000"
        || !ui.get_has_frame()
    {
        return Err(format!(
            "{name} endpoint: {} / {}, frame {}",
            ui.get_clock(),
            ui.get_total(),
            ui.get_has_frame()
        ));
    }
    event(
        "source_eof",
        &serde_json::json!({"fixture": name, "seconds": 4}),
    );
    Ok(())
}

fn check_pixels(app: &App, name: &str) -> Result<()> {
    let ui = app.ui.upgrade().ok_or("Window closed")?;
    let snapshot = ui.window().take_snapshot().map_err(|e| e.to_string())?;
    let scale = ui.window().scale_factor();
    let left = ((ui.get_preview_left() + ui.get_preview_width() * 0.2) * scale) as usize;
    let top = ((ui.get_preview_top() + ui.get_preview_height() * 0.25) * scale) as usize;
    let right = ((ui.get_preview_left() + ui.get_preview_width() * 0.8) * scale) as usize;
    let bottom = ((ui.get_preview_top() + ui.get_preview_height() * 0.75) * scale) as usize;
    let mut palette = std::collections::HashSet::new();
    let width = snapshot.width() as usize;
    for y in (top..bottom.min(snapshot.height() as usize)).step_by(4) {
        for x in (left..right.min(width)).step_by(4) {
            let pixel = snapshot.as_slice()[y * width + x];
            palette.insert((pixel.r, pixel.g, pixel.b));
        }
    }
    if palette.len() < 16 {
        return Err(format!(
            "{name}: preview contained only {} distinct colors",
            palette.len()
        ));
    }
    // Both testsrc2 fixtures have a dark timestamp in the upper-left
    // of the red bar and a bright lower-left. Sample inside the letterbox.
    let area_width = ui.get_preview_width() * scale;
    let area_height = ui.get_preview_height() * scale;
    let video_height = area_height.min(area_width / (16.0 / 9.0));
    let video_width = video_height * (16.0 / 9.0);
    let video_left = ui.get_preview_left() * scale + (area_width - video_width) / 2.0;
    let video_top = ui.get_preview_top() * scale + (area_height - video_height) / 2.0;
    let red_sample = |relative_y: f32| -> u32 {
        let mut sum = 0;
        for shift_x in -2..=2 {
            for shift_y in -2..=2 {
                let x = (video_left + video_width * (0.1 + shift_x as f32 * 0.02)) as usize;
                let y = (video_top + video_height * (relative_y + shift_y as f32 * 0.02)) as usize;
                sum += snapshot
                    .as_slice()
                    .get(y * width + x)
                    .map_or(0, |pixel| u32::from(pixel.r));
            }
        }
        sum / 25
    };
    let upper_red = red_sample(0.1);
    let lower_red = red_sample(0.9);
    if lower_red <= upper_red + 35 {
        return Err(format!(
            "{name}: preview orientation or letterbox is wrong ({upper_red}, {lower_red})"
        ));
    }
    if let Some(dir) = std::env::var_os("SPOOLCUT_SLINT_SCREENSHOTS") {
        use std::io::{BufWriter, Write};
        let path = Path::new(&dir).join(format!("{name}.ppm"));
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut writer = BufWriter::new(file);
        writeln!(
            writer,
            "P6\n{} {}\n255",
            snapshot.width(),
            snapshot.height()
        )
        .map_err(|e| e.to_string())?;
        for pixel in snapshot.as_slice() {
            writer
                .write_all(&[pixel.r, pixel.g, pixel.b])
                .map_err(|e| e.to_string())?;
        }
        writer.flush().map_err(|e| e.to_string())?;
    }
    event(
        "snapshot",
        &serde_json::json!({ "fixture": name, "colors": palette.len(), "upper_red": upper_red, "lower_red": lower_red, "width": snapshot.width(), "height": snapshot.height() }),
    );
    Ok(())
}
