//! Native window validation. Capture the final GUI framebuffer, then check
//! the colored video and its orientation inside the actual preview rectangle.

use crate::app::Editor;
use eframe::egui;
use spoolcut_egui_prototype::{process::Result, timing::Time};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

enum Workload {
    Smoke(PathBuf),
    Benchmark(PathBuf, Duration, Duration),
}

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
}

impl Validation {
    pub fn smoke(dir: PathBuf) -> Self {
        Self::new(Workload::Smoke(dir))
    }

    pub fn benchmark(path: PathBuf, playing: Duration, idle: Duration) -> Self {
        Self::new(Workload::Benchmark(path, playing, idle))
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
        }
    }

    fn enter(&mut self, phase: u8) {
        self.phase = phase;
        self.phase_start = Instant::now();
    }

    pub fn tick(&mut self, app: &mut Editor, ctx: &egui::Context) -> Result<bool> {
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
        ctx.request_repaint_after(Duration::from_millis(25));
        match &self.workload {
            Workload::Smoke(path) => self.smoke_tick(app, ctx, path.clone()),
            Workload::Benchmark(path, playing, idle) => {
                self.benchmark_tick(app, path.clone(), *playing, *idle)
            }
        }
    }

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
                app.edit_result(Ok(()));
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
                {
                    tracing::info!(
                        sample_rate = 48000,
                        transitions = app.session.transitions,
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
                        requests = self.shots, viewport = ?app.preview.size, "smoke_pass");
                    return Ok(true);
                }
            }
            _ => {}
        }
        Ok(false)
    }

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
        let rect = app.preview_rect;
        let request = ctx.clone();
        ctx.request_screenshot(move |image| {
            let result = check_pixels(&image, rect, scale, name);
            let _ = send.send(result);
            request.request_repaint();
        });
        Ok(false)
    }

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
                    viewport = ?app.preview.size, "benchmark_viewport");
                app.session.toggle(&app.preview.player);
                self.frames = app.preview.frames;
                self.enter(3);
            }
            3 if self.phase_start.elapsed() >= duration => {
                app.session.pause(&app.preview.player);
                tracing::info!(elapsed_ms = self.phase_start.elapsed().as_millis(), frames = app.preview.frames - self.frames,
                    video_drop_count = app.session.dropped, decoder_drop_count = app.session.decoder_dropped,
                    max_av_sync_s = app.session.max_av_sync, viewport = ?app.preview.size, "benchmark_playback");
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
            5 if app.preview.frames > self.frames && app.session.restarts > self.restarts => {
                self.seeks.push(self.phase_start.elapsed().as_millis());
                self.enter(4);
            }
            _ => {}
        }
        Ok(false)
    }
}

fn check_pixels(image: &egui::ColorImage, rect: egui::Rect, scale: f32, name: &str) -> bool {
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
    let video_h = height.min(width * 9.0 / 16.0);
    let video_w = video_h * 16.0 / 9.0;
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
                        (width - video_w) / 2.0 + video_w * (0.1 + x as f32 * 0.02),
                        (height - video_h) / 2.0 + video_h * (relative + y as f32 * 0.02),
                    )
                    .r(),
                );
            }
        }
        sum / 25
    };
    let (upper, lower) = (red(0.1), red(0.9));
    let valid = palette.len() >= 16 && lower > upper + 35;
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
