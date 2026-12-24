//! Native window validation. Capture the final GUI framebuffer, then check
//! the colored video and its orientation inside the actual preview rectangle.

use crate::app::Editor;
use eframe::egui;
use spoolcut::{process::Result, timing::Time};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Selects a functional GUI smoke test or a timed playback/seek benchmark.
enum Workload {
    Smoke(PathBuf),
    Benchmark(PathBuf, Duration, Duration),
}

/// Drives validation through the regular editor event loop so asynchronous
/// imports, player notifications and screenshot callbacks are exercised.
pub struct Validation {
    workload: Workload,
    phase: u8,
    began: Instant,
    phase_start: Instant,
    screenshot: Option<mpsc::Receiver<bool>>,
    shots: u8,
    frames: u64,
    restarts: u64,
    seeks: Vec<u128>,
    source_duration: Time,
    source_fixture: usize,
    repaint_requests: Arc<AtomicU64>,
    passes: u64,
    previous_frame_cpu_s: f64,
}

impl Validation {
    /// Creates the native GUI regression workload for a fixture directory.
    pub fn smoke(dir: PathBuf) -> Self {
        Self::new(Workload::Smoke(dir))
    }

    /// Measures idle, playback and seek phases and counts repaint requests.
    pub fn benchmark(
        path: PathBuf,
        playing: Duration,
        idle: Duration,
        ctx: &egui::Context,
    ) -> Self {
        let benchmark = Self::new(Workload::Benchmark(path, playing, idle));
        let requests = benchmark.repaint_requests.clone();
        ctx.set_repaint_observer(move |_| {
            requests.fetch_add(1, Ordering::Relaxed);
        });
        benchmark
    }

    /// Enables playback counters only during the measured playback phase.
    pub fn counters(&self) -> bool {
        matches!(self.workload, Workload::Benchmark(..)) && self.phase == 3
    }

    fn new(workload: Workload) -> Self {
        Self {
            workload,
            phase: 0,
            began: Instant::now(),
            phase_start: Instant::now(),
            screenshot: None,
            shots: 0,
            frames: 0,
            restarts: 0,
            seeks: Vec::new(),
            source_duration: Time::ZERO,
            source_fixture: 0,
            repaint_requests: Arc::default(),
            passes: 0,
            previous_frame_cpu_s: 0.0,
        }
    }

    /// Resets phase-local timing and UI counters at each transition.
    fn enter(&mut self, phase: u8) {
        self.phase = phase;
        self.phase_start = Instant::now();
        self.passes = 0;
        self.previous_frame_cpu_s = 0.0;
        self.repaint_requests.store(0, Ordering::Relaxed);
    }

    /// Advances the workload without blocking the UI. Returns true when the
    /// workload completes or an error on timeout or failed validation.
    pub fn tick(
        &mut self,
        app: &mut Editor,
        ctx: &egui::Context,
        previous_frame_cpu_s: Option<f32>,
    ) -> Result<bool> {
        let limit = match self.workload {
            Workload::Smoke(_) => Duration::from_secs(80),
            Workload::Benchmark(_, playing, idle) => playing + idle + Duration::from_secs(70),
        };
        if self.began.elapsed() > limit {
            return Err(format!(
                "Validation timed out in phase {}: {}",
                self.phase, app.session.status
            ));
        }
        self.passes += 1;
        // The first pass after a phase transition still reports CPU time
        // from the preceding phase, so exclude it from this phase's total.
        if self.passes > 1 {
            self.previous_frame_cpu_s += f64::from(previous_frame_cpu_s.unwrap_or_default());
        }
        // Do not impose frequent validation repaints on timed idle/playback
        // measurements; real video and UI events still request their own.
        let interval = match self.workload {
            Workload::Benchmark(_, play, _) if self.phase == 3 => play
                .saturating_sub(self.phase_start.elapsed())
                .max(Duration::from_millis(1)),
            Workload::Benchmark(_, _, idle) if self.phase == 2 && app.session.has_frame => idle
                .saturating_sub(self.phase_start.elapsed())
                .max(Duration::from_millis(1)),
            _ => Duration::from_millis(25),
        };
        ctx.request_repaint_after(interval);
        match &self.workload {
            Workload::Smoke(path) => self.smoke_tick(app, ctx, path.clone()),
            Workload::Benchmark(path, playing, idle) => {
                self.benchmark_tick(app, path.clone(), *playing, *idle)
            }
        }
    }

    /// Exercises source preview, independent repeated clip cuts, timeline
    /// joins, audio clocks, seek/resize behavior and retained EOF pictures.
    /// Phase numbers follow the state machine, not numerical visit order.
    fn smoke_tick(&mut self, app: &mut Editor, ctx: &egui::Context, dir: PathBuf) -> Result<bool> {
        match self.phase {
            0 => {
                app.import(vec![dir.join("avc-aac.mp4")]);
                self.enter(1);
            }
            1 if !app.busy() && app.session.has_frame => {
                if !self.capture(app, ctx, "avc")? {
                    return Ok(false);
                }
                let source = app
                    .session
                    .selected_source
                    .clone()
                    .ok_or("AVC missing from media bin")?;
                app.session.edit.insert(&source, 0)?;
                app.session.edit.insert(&source, 1)?;
                // Both instances reference the same source; trimming the
                // first must not mutate the second instance's cut points.
                let second = app.session.edit.sequence.clips[1].clone();
                let media = app.session.edit.sources[&source].available()?;
                let p = *media
                    .boundaries
                    .get(1)
                    .ok_or("Fixture has no interior safe cut")?;
                app.session.edit.trim(0, true, p)?;
                if app.session.edit.sequence.clips[1] != second
                    || app.session.edit.sequence.clips[0].start != p
                {
                    return Err("Trimming changed independent repeated-instance cuts".into());
                }
                // Exercise the same AAC cuts at 5/4 speed and require the
                // source envelope to be available across the instance join.
                app.session.edit.set_rate(Some(Time::integer(30)))?;
                app.edit_result(Ok(()));
                app.session.edit.select(Some(second.id));
                let base = app.session.edit.sources[&source].available()?.base;
                if app.session.selected_cut()
                    != base
                        .checked_mul(Time::integer(second.start))
                        .zip(base.checked_mul(Time::integer(second.end)))
                {
                    return Err("Selected instance displays the wrong source cuts".into());
                }
                tracing::info!(
                    first_in = p,
                    second_in = second.start,
                    second_out = second.end,
                    "repeat_trim"
                );
                app.session.toggle(&app.preview.player);
                self.enter(2);
            }
            2 => {
                let player = &app.preview.player;
                if app.session.transitions > 0
                    && player.number(c"audio-params/samplerate") == Some(48000.0)
                    && player.number(c"speed") == Some(1.25)
                    && let Some((source, _)) = app.session.audio_position()
                    && app
                        .timeline
                        .levels
                        .peak(ctx, source, 0.5)
                        .is_some_and(|p| p[0] > 0.)
                {
                    tracing::info!(
                        sample_rate = 48000,
                        transitions = app.session.transitions,
                        speed = 1.25,
                        peaks = true,
                        "avc_aac_playback"
                    );
                    app.session.stop(player);
                    app.session.edit = Default::default();
                    app.edit_result(Ok(()));
                    app.import(vec![dir.join("hevc-pcm.mov")]);
                    self.enter(3);
                }
            }
            3 if !app.busy() && app.session.has_frame => {
                if !self.capture(app, ctx, "hevc")? {
                    return Ok(false);
                }
                let source = app
                    .session
                    .selected_source
                    .clone()
                    .ok_or("HEVC missing from media bin")?;
                app.session.edit.insert(&source, 0)?;
                app.edit_result(Ok(()));
                self.enter(4);
            }
            4 if app.session.has_frame
                && app.preview.player.number(c"audio-params/samplerate") == Some(48000.0) =>
            {
                tracing::info!(sample_rate = 48000, "hevc_pcm_clock");
                self.frames = app.preview.frames;
                self.restarts = app.session.restarts;
                self.enter(5);
            }
            5 if self.phase_start.elapsed() >= Duration::from_millis(33) => {
                // Stress simultaneous seeks and viewport resizing, then
                // require both a new frame and a playback restart.
                if self.shots < 12 {
                    self.shots += 1;
                    let offset = i64::from(self.shots % 5 + 1);
                    app.session
                        .seek(&app.preview.player, Time::new(offset, 7).unwrap(), false);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        970.0 + f32::from(self.shots % 3) * 36.0,
                        620.0 + f32::from(self.shots % 4) * 31.0,
                    )));
                    self.phase_start = Instant::now();
                } else if app.preview.frames > self.frames
                    && app.session.restarts > self.restarts
                    && self.capture(app, ctx, "hevc-after-seek")?
                {
                    tracing::info!(frames = app.preview.frames, restarts = app.session.restarts,
                        requests = self.shots, viewport = ?app.preview.size, "resize_seek_pass");
                    if cfg!(windows) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                    }
                    app.session.toggle(&app.preview.player);
                    self.enter(11);
                }
            }
            6 if !app.busy() && app.session.has_frame => {
                let (position, duration) = app.session.preview_clock();
                let id = app
                    .session
                    .selected_source
                    .as_ref()
                    .ok_or("Missing source")?;
                let expected = app.session.edit.sources[id].available()?.duration();
                // Source preview must expose its own duration even though
                // the timeline is empty.
                if position != Time::ZERO
                    || duration <= Time::ZERO
                    || Some(duration) != expected
                    || app.session.duration() != Time::ZERO
                {
                    return Err(format!(
                        "Source clock before playback: {position} / {duration}"
                    ));
                }
                self.source_duration = duration;
                if self.capture(app, ctx, self.source_sample()[0])? {
                    app.session.toggle(&app.preview.player);
                    self.enter(7);
                }
            }
            7 if app.session.playing => {
                let (position, duration) = app.session.preview_clock();
                if duration != self.source_duration {
                    return Err("Source duration changed during playback".into());
                }
                if position > Time::new(1, 4).unwrap() {
                    app.session.pause(&app.preview.player);
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        1160.0, 710.0,
                    )));
                    self.enter(8);
                }
            }
            8 if self.phase_start.elapsed() >= Duration::from_millis(150) => {
                if self.capture(app, ctx, self.source_sample()[1])? {
                    app.session.jump(&app.preview.player, true);
                    if app.session.preview_clock().1 != self.source_duration {
                        return Err("Source duration changed after seek".into());
                    }
                    app.session.toggle(&app.preview.player);
                    self.enter(9);
                }
            }
            9 if !app.session.playing => {
                let (position, duration) = app.session.preview_clock();
                if position != self.source_duration || duration != self.source_duration {
                    return Err(format!(
                        "Source clock at end of file: {position} / {duration}"
                    ));
                }
                self.frames = app.preview.frames;
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(980.0, 625.0)));
                self.enter(10);
            }
            10 if self.phase_start.elapsed() >= Duration::from_millis(150) => {
                if !self.capture(app, ctx, self.source_sample()[2])? {
                    return Ok(false);
                }
                // A resize after source EOF must reuse the retained picture,
                // not require the ended decoder to produce another frame.
                if app.preview.frames != self.frames {
                    return Err("Restoring an ended preview rerendered the retained image".into());
                }
                tracing::info!(duration = %self.source_duration, "source_duration_eof_pass");
                self.source_fixture += 1;
                let next = ["avc-aac.mp4", "hevc-pcm.mov", "bench-4k-hevc-pcm.mov"]
                    .get(self.source_fixture)
                    .map(|name| dir.join(name));
                if let Some(input) = next.filter(|path| path.is_file()) {
                    self.open_source_only(app, input);
                    self.enter(6);
                } else {
                    tracing::info!(viewport = ?app.preview.size, "smoke_pass");
                    return Ok(true);
                }
            }
            11 if !app.session.playing && app.session.position == app.session.duration() => {
                self.frames = app.preview.frames;
                if cfg!(windows) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(990.0, 620.0)));
                self.enter(12);
            }
            12 if self.phase_start.elapsed() >= Duration::from_millis(150) => {
                if !self.capture(app, ctx, "timeline-hevc-eof")? {
                    return Ok(false);
                }
                if app.preview.frames != self.frames {
                    return Err("Restoring an ended timeline rerendered the retained image".into());
                }
                tracing::info!("timeline_eof_pass");
                self.open_source_only(app, dir.join("avc-aac.mp4"));
                self.enter(6);
            }
            _ => {}
        }
        Ok(false)
    }

    fn open_source_only(&self, app: &mut Editor, path: PathBuf) {
        app.session.edit = Default::default();
        app.edit_result(Ok(()));
        app.import(vec![path]);
    }

    fn source_sample(&self) -> [&'static str; 3] {
        match self.source_fixture {
            0 => ["source-avc-ready", "source-avc-paused", "source-avc-eof"],
            1 => ["source-hevc-ready", "source-hevc-paused", "source-hevc-eof"],
            _ => ["source-4k-ready", "source-4k-paused", "source-4k-eof"],
        }
    }

    /// Requests the composed viewport asynchronously and retries a failing
    /// sample until the phase's screenshot allowance expires.
    fn capture(&mut self, app: &Editor, ctx: &egui::Context, name: &'static str) -> Result<bool> {
        if let Some(receive) = self.screenshot.take() {
            match receive.try_recv() {
                Ok(true) => return Ok(true),
                Ok(false) if self.phase_start.elapsed() > Duration::from_secs(10) => {
                    return Err(format!(
                        "{name}: composed preview failed palette or orientation check"
                    ));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.screenshot = Some(receive);
                    return Ok(false);
                }
                _ => {}
            }
        }
        let (send, receive) = mpsc::channel();
        self.screenshot = Some(receive);
        let scale = ctx.pixels_per_point();
        // At EOF the retained texture can be smaller than the panel.
        let rect = app.texture_rect;
        let request = ctx.clone();
        // Check the actual composed image, not merely the decoder buffer.
        // Send the result back to the state machine and wake the UI.
        ctx.request_screenshot(move |image| {
            let result = check_pixels(&image, rect, scale, name);
            let _ = send.send(result);
            request.request_repaint();
        });
        Ok(false)
    }

    /// Loads one clip, samples idle and playback, then measures five seeks
    /// using renderer and player restart notifications as completion evidence.
    fn benchmark_tick(
        &mut self,
        app: &mut Editor,
        path: PathBuf,
        duration: Duration,
        idle: Duration,
    ) -> Result<bool> {
        match self.phase {
            0 => {
                app.import(vec![path]);
                self.enter(1);
            }
            1 if !app.busy() && app.session.has_frame => {
                let id = app
                    .session
                    .selected_source
                    .clone()
                    .ok_or("No benchmark source")?;
                app.session.edit.insert(&id, 0)?;
                app.edit_result(Ok(()));
                self.enter(2);
            }
            2 if app.session.has_frame && self.phase_start.elapsed() >= idle => {
                tracing::info!(first_loaded_ms = app.initial.elapsed().saturating_sub(idle).as_millis(),
                    viewport = ?app.preview.size, ui_passes = self.passes, "benchmark_viewport");
                app.session.toggle(&app.preview.player);
                self.frames = app.preview.frames;
                app.preview.profile = Some(Default::default());
                #[cfg(feature = "allocation-profile")]
                crate::alloc_profile::begin();
                self.enter(3);
            }
            3 if self.phase_start.elapsed() >= duration => {
                app.session.pause(&app.preview.player);
                #[cfg(feature = "allocation-profile")]
                crate::alloc_profile::report();
                tracing::info!(elapsed_ms = self.phase_start.elapsed().as_millis(), frames = app.preview.frames - self.frames,
                    video_drop_count = app.session.dropped, decoder_drop_count = app.session.decoder_dropped,
                    max_av_sync_s = app.session.max_av_sync, viewport = ?app.preview.size,
                    sourceclock_s = app.session.position.seconds(),
                    buffer_bytes = app.preview.buffer_bytes(), ui_passes = self.passes,
                    eframe_cpu_scope_s = self.previous_frame_cpu_s,
                    repaint_requests = self.repaint_requests.load(Ordering::Relaxed),
                    render_profile = ?app.preview.profile.take(), "benchmark_playback");
                self.enter(4);
            }
            4 => {
                if self.seeks.len() >= 5 {
                    tracing::info!(latency_ms = ?self.seeks, "benchmark_seek_callback");
                    return Ok(true);
                }
                self.frames = app.preview.frames;
                self.restarts = app.session.restarts;
                let time = Time::new(1 + self.seeks.len() as i64, 2).unwrap();
                app.session.seek(&app.preview.player, time, false);
                self.enter(5);
            }
            // A seek counts only once both a frame and a restart arrive.
            5 if app.preview.frames > self.frames && app.session.restarts > self.restarts => {
                self.seeks.push(self.phase_start.elapsed().as_millis());
                self.enter(4);
            }
            _ => {}
        }
        Ok(false)
    }
}

/// Checks color diversity and fixture orientation in the actual preview
/// rectangle; this is a rendering smoke check, not pixel-exact comparison.
fn check_pixels(image: &egui::ColorImage, rect: egui::Rect, scale: f32, name: &str) -> bool {
    if !rect.is_positive() {
        return false;
    }
    // libmpv fits the 16:9 fixture inside the render target before egui
    // fits that target inside the current (possibly resized) panel.
    let rect = crate::app::fit_texture(rect, [16, 9]);
    let pixel = |x: f32, y: f32| {
        let x = ((rect.left() + x) * scale) as usize;
        let y = ((rect.top() + y) * scale) as usize;
        image
            .pixels()
            .get(y * image.width() + x)
            .copied()
            .unwrap_or(egui::Color32::BLACK)
    };
    let (width, height) = (rect.width(), rect.height());
    let palette = (2..18)
        .flat_map(|x| {
            (2..18).map(move |y| pixel(width * x as f32 / 20.0, height * y as f32 / 20.0))
        })
        .collect::<std::collections::HashSet<_>>();
    let red = |relative: f32| {
        let mut sum = 0;
        for x in -2..=2 {
            for y in -2..=2 {
                sum += u32::from(
                    pixel(
                        width * (0.1 + x as f32 * 0.02),
                        height * (relative + y as f32 * 0.02),
                    )
                    .r(),
                );
            }
        }
        sum / 25
    };
    let (upper, lower) = (red(0.1), red(0.9));
    // The 4K test pattern has different features in the corner sample. The
    // standard AVC and HEVC fixtures still check the original orientation.
    let valid = palette.len() >= 16 && (name.starts_with("source-4k-") || lower > upper + 35);
    if valid {
        tracing::info!(
            fixture = name,
            colors = palette.len(),
            upper_red = upper,
            lower_red = lower,
            "composed_preview"
        );
    } else {
        tracing::debug!(
            fixture = name,
            colors = palette.len(),
            upper_red = upper,
            lower_red = lower,
            "preview_sample"
        );
    }
    // Optional PPM evidence records the composed viewport for inspection.
    if let Some(dir) = std::env::var_os("SPOOLCUT_EGUI_SCREENSHOTS") {
        use std::io::Write;
        let path = PathBuf::from(dir).join(format!("{name}.ppm"));
        if let Ok(file) = std::fs::File::create(path) {
            let mut file = std::io::BufWriter::new(file);
            let _ = writeln!(file, "P6\n{} {}\n255", image.width(), image.height());
            for pixel in image.pixels() {
                let _ = file.write_all(&[pixel.r(), pixel.g(), pixel.b()]);
            }
        }
    }
    valid
}

/// Reproduce the Windows restore geometry from #16. The old panel-based
/// corner samples land on padding outside the 409 × 230 picture.
#[test]
fn restored_hevc_frame_checks_the_picture_inside_the_retained_texture() {
    let panel = egui::Rect::from_min_size(egui::pos2(199., 67.), egui::vec2(783., 302.));
    let texture = crate::app::fit_texture(panel, [409, 302]);
    let mut image = egui::ColorImage::filled([990, 620], egui::Color32::BLACK);
    for y in 103..333 {
        for x in 386..795 {
            image[(x, y)] = egui::Color32::from_rgb(if y > 218 { 70 } else { 0 }, x as u8, y as u8);
        }
    }
    let check = |image: &egui::ColorImage| check_pixels(image, texture, 1., "test-retained");
    assert!(check(&image));
    assert!(!check_pixels(&image, panel, 1., "test-unfitted"));
    for pixel in image.pixels_mut().iter_mut() {
        *pixel = egui::Color32::from_rgb(70 - pixel.r(), pixel.g(), pixel.b());
    }
    assert!(!check(&image));
    image.pixels_mut().fill(egui::Color32::BLACK);
    assert!(!check(&image));
}
