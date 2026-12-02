use crate::{
    Action, BinEntry, ClipCard, Editor, Tick,
    edit::{self, Edit, Source, Span, View},
    export, media,
    mpv::Notice,
    preview::Preview,
    process::Result,
    project,
    timing::Time,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub type Application = Rc<RefCell<App>>;

pub const RATES: &[&str] = &[
    "Auto",
    "24000/1001",
    "24",
    "25",
    "30000/1001",
    "30",
    "50",
    "60000/1001",
    "60",
    "120",
];

enum Response {
    Imported(Vec<Result<Source>>),
    Opened(Box<Edit>),
    Relinked(String, Source),
    Exported(String),
}

struct Task {
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<Response>>>,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Scrub,
    Move(usize),
    Trim(usize, bool),
    Ignore,
}

struct Gesture {
    x: f64,
    drag: Drag,
    original: Time,
    moved: bool,
}

#[derive(Clone)]
struct Active {
    source: String,
    clip: Option<u64>,
    loaded: bool,
    entry: Option<i64>,
    seek_after_load: Option<Time>,
}

struct Load {
    path: PathBuf,
    source: (String, Option<u64>),
    start: Time,
    end: Option<Time>,
    speed: Time,
}

pub struct App {
    pub edit: Edit,
    pub preview: Rc<RefCell<Preview>>,
    pub position: Time,
    pub playing: bool,
    pub spans: Vec<Span>,
    pub transitions: u64,
    pub playback_restarts: u64,
    pub metrics: PlaybackMetrics,
    measure_playback: bool,
    pub ui: Weak<Editor>,
    selected_source: Option<String>,
    active: Option<Active>,
    loading: bool,
    queued_load: Option<Load>,
    view: View,
    gesture: Option<Gesture>,
    task: Option<Task>,
    dialog: bool,
    started: Instant,
    pub first_ready: Option<Duration>,
    tool_info: String,
}

#[derive(Default)]
pub struct PlaybackMetrics {
    pub dropped: f64,
    pub decoder_dropped: f64,
    pub max_av_sync: f64,
}

impl App {
    pub fn install(
        ui: &Editor,
        preview: Rc<RefCell<Preview>>,
        started: Instant,
        measure_playback: bool,
    ) -> Application {
        let app = Rc::new(RefCell::new(Self {
            edit: Edit::default(),
            position: Time::ZERO,
            ui: ui.as_weak(),
            preview,
            playing: false,
            spans: Vec::new(),
            transitions: 0,
            playback_restarts: 0,
            metrics: PlaybackMetrics::default(),
            measure_playback,
            selected_source: None,
            active: None,
            loading: false,
            queued_load: None,
            view: View::default(),
            gesture: None,
            task: None,
            dialog: false,
            started,
            first_ready: None,
            tool_info: format!(
                "FFmpeg: {}\nFFprobe: {}",
                crate::process::tool("ffmpeg").display(),
                crate::process::tool("ffprobe").display()
            ),
        }));
        ui.on_action({
            let app = app.clone();
            move |action| match action {
                Action::ImportMedia
                | Action::OpenProject
                | Action::SaveProject
                | Action::ExportDemo
                | Action::Relink => Self::dialog(&app, action),
                _ => app.borrow_mut().action(action),
            }
        });
        ui.on_source_selected({
            let app = app.clone();
            move |index, append| app.borrow_mut().select_source(index as usize, append)
        });
        ui.on_source_dropped({
            let app = app.clone();
            move |index, x| {
                let mut app = app.borrow_mut();
                let insertion = app.insertion(app.view.time(x.into()));
                if let Some(id) = app.edit.sources.keys().nth(index as usize).cloned() {
                    app.selected_source = Some(id);
                    app.add(insertion);
                }
            }
        });
        ui.on_set_fps({
            let app = app.clone();
            move |index| {
                let mut app = app.borrow_mut();
                let Some(rate) = RATES.get(index as usize) else {
                    return;
                };
                let rate = rate.parse::<Time>().ok();
                let result = app.edit.set_rate(rate);
                app.changed(result);
                app.show_rate();
            }
        });
        ui.on_gesture({
            let app = app.clone();
            move |kind, track, x| app.borrow_mut().gesture(kind, track, x.into())
        });
        ui.on_wheel({
            let app = app.clone();
            move |x, delta, control| {
                let mut app = app.borrow_mut();
                let duration = app.duration();
                if control {
                    app.view.zoom(
                        1.002f64.powf(f64::from(delta).clamp(-500.0, 500.0)),
                        x.into(),
                        duration,
                    );
                } else {
                    app.view.scroll -= f64::from(delta);
                }
                app.geometry();
            }
        });
        ui.on_pan({
            let app = app.clone();
            move |value| {
                let mut app = app.borrow_mut();
                app.view.scroll = app.max_scroll() * f64::from(value);
                app.geometry();
            }
        });
        ui.on_geometry_changed({
            let weak = Rc::downgrade(&app);
            let scheduled = Rc::new(Cell::new(false));
            move || {
                // Layout may be evaluated inside the rendering notifier.
                // Defer state changes until both Slint and libmpv are idle.
                if scheduled.replace(true) {
                    return;
                }
                let scheduled = scheduled.clone();
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    scheduled.set(false);
                    let Some(app) = weak.upgrade() else { return };
                    let mut app = app.borrow_mut();
                    let Some(ui) = app.ui.upgrade() else { return };
                    if app.view.width != f64::from(ui.get_track_width()).max(1.0) {
                        app.geometry();
                    }
                    let mut preview = app.preview.borrow_mut();
                    preview.resize(&ui);
                    preview.update(&ui);
                });
            }
        });
        ui.on_preview_update({
            let app = app.clone();
            move || app.borrow().update_preview()
        });
        Self::window_events(ui, &app);
        app.borrow_mut().redraw();
        app
    }

    fn window_events(ui: &Editor, app: &Application) {
        use slint::winit_030::{
            EventResult, WinitWindowAccessor,
            winit::{
                event::{ElementState, WindowEvent},
                keyboard::{Key, ModifiersState, NamedKey},
            },
        };
        let mut modifiers = ModifiersState::empty();
        let weak = ui.as_weak();
        let app = app.clone();
        ui.window().on_winit_window_event(move |_, event| {
            let Some(ui) = weak.upgrade() else {
                return EventResult::Propagate;
            };
            match event {
                #[cfg(feature = "opengl")]
                WindowEvent::Occluded(occluded) => {
                    let app = app.borrow();
                    app.preview.borrow_mut().set_occluded(*occluded);
                    if !occluded {
                        app.update_preview();
                    }
                }
                WindowEvent::DroppedFile(path) => {
                    // Winit delivers individual drops. Coalesce a burst so a
                    // multi-selection goes through one bounded probe task.
                    let app = app.clone();
                    let path = path.clone();
                    DROP_BATCH.with(|batch| {
                        let mut batch = batch.borrow_mut();
                        let pending = !batch.is_empty();
                        batch.push(path);
                        if !pending {
                            slint::Timer::single_shot(Duration::from_millis(75), move || {
                                let paths = DROP_BATCH
                                    .with(|batch| std::mem::take(&mut *batch.borrow_mut()));
                                app.borrow_mut().import(paths);
                            });
                        }
                    });
                }
                WindowEvent::ModifiersChanged(value) => modifiers = value.state(),
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed && !event.repeat =>
                {
                    let action = if ui.get_show_info() {
                        if event.logical_key == Key::Named(NamedKey::Tab) {
                            ui.invoke_cycle_info_focus();
                            return EventResult::PreventDefault;
                        }
                        (event.logical_key == Key::Named(NamedKey::Escape))
                            .then_some(Action::DismissInfo)
                    } else {
                        let control = modifiers.control_key();
                        match (&event.logical_key, control, modifiers.shift_key()) {
                            (Key::Character(key), true, shift) => match key.to_lowercase().as_str()
                            {
                                "o" => Some(Action::OpenProject),
                                "i" => Some(Action::ImportMedia),
                                "s" => Some(Action::SaveProject),
                                "z" if shift => Some(Action::Redo),
                                "z" => Some(Action::Undo),
                                "y" => Some(Action::Redo),
                                "x" => Some(Action::Cut),
                                "c" => Some(Action::Copy),
                                "v" => Some(Action::Paste),
                                _ => None,
                            },
                            (Key::Named(NamedKey::ArrowLeft), false, _) => Some(Action::Previous),
                            (Key::Named(NamedKey::ArrowRight), false, _) => Some(Action::Next),
                            (Key::Named(NamedKey::Delete), false, _) => Some(Action::Remove),
                            (Key::Named(NamedKey::Escape), false, _) => {
                                let mut app = app.borrow_mut();
                                app.gesture(3, 0, 0.0);
                                if let Some(task) = &app.task {
                                    task.cancel.store(true, Ordering::Relaxed);
                                }
                                None
                            }
                            (Key::Named(NamedKey::Space), false, _) => Some(Action::Play),
                            (Key::Character(key), false, _) if key.eq_ignore_ascii_case("s") => {
                                Some(Action::Split)
                            }
                            _ => None,
                        }
                    };
                    if let Some(action) = action {
                        ui.invoke_action(action);
                        return EventResult::PreventDefault;
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }

    fn dialog(app: &Application, action: Action) {
        use slint::winit_030::WinitWindowAccessor;
        let mut state = app.borrow_mut();
        if state.task.is_some() || state.dialog {
            state.status("Finish the current operation first.");
            return;
        }
        if action == Action::Relink && state.selected_source.is_none() {
            state.status("Select a source first.");
            return;
        }
        let Some(ui) = state.ui.upgrade() else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new();
        let dialog = ui
            .window()
            .with_winit_window(|win| dialog.clone().set_parent(win))
            .unwrap_or(dialog);
        let relink_id = state.selected_source.clone();
        state.dialog = true;
        let app = app.clone();
        if let Err(error) = slint::spawn_local(async move {
            match action {
                Action::ImportMedia => {
                    let paths = dialog
                        .add_filter("Video", &["mp4", "mov", "mkv"])
                        .pick_files()
                        .await;
                    if let Some(paths) = paths {
                        app.borrow_mut()
                            .import(paths.iter().map(|path| path.path().to_owned()).collect());
                    }
                }
                Action::OpenProject => {
                    if let Some(path) = dialog
                        .add_filter("SpoolCut JSON", &["json"])
                        .pick_file()
                        .await
                    {
                        app.borrow_mut().open(path.path().to_owned());
                    }
                }
                Action::SaveProject => {
                    if let Some(path) = dialog
                        .set_file_name("Untitled.slint-prototype.spoolcut.json")
                        .add_filter("SpoolCut JSON", &["json"])
                        .save_file()
                        .await
                    {
                        let state = app.borrow();
                        let result = project::save(path.path(), &state.edit);
                        state.status(
                            result.map_or_else(|error| error, |()| "Project copy saved.".into()),
                        );
                    }
                }
                Action::Relink => {
                    if let (Some(id), Some(path)) = (
                        relink_id,
                        dialog
                            .add_filter("Video", &["mp4", "mov", "mkv"])
                            .pick_file()
                            .await,
                    ) {
                        let path = path.path().to_owned();
                        app.borrow_mut()
                            .start_task("Checking replacement media…", move |cancel| {
                                Ok(Response::Relinked(id, inspect_source(path, cancel)?))
                            });
                    }
                }
                Action::ExportDemo => {
                    if let Some(path) = dialog
                        .set_file_name("SpoolCut-demo.mp4")
                        .add_filter("MP4 test export", &["mp4"])
                        .save_file()
                        .await
                    {
                        app.borrow_mut().export(path.path().to_owned());
                    }
                }
                _ => {}
            }
            app.borrow_mut().dialog = false;
        }) {
            state.dialog = false;
            state.status(error.to_string());
        }
    }

    fn start_task(
        &mut self,
        status: &str,
        work: impl FnOnce(&AtomicBool) -> Result<Response> + Send + 'static,
    ) {
        if self.task.is_some() {
            self.status("An operation is already running.");
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        match std::thread::Builder::new()
            .name("spoolcut-slint-media".into())
            .spawn(move || work(&flag))
        {
            Ok(thread) => {
                self.task = Some(Task {
                    cancel,
                    thread: Some(thread),
                });
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_busy(true);
                }
                self.status(status);
            }
            Err(error) => self.status(error.to_string()),
        }
    }

    pub fn import(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.start_task("Inspecting media…", move |cancel| {
            let records = paths
                .into_iter()
                .map(|path| inspect_source(path, cancel))
                .collect();
            if cancel.load(Ordering::Relaxed) {
                Err("Operation cancelled".into())
            } else {
                Ok(Response::Imported(records))
            }
        });
    }

    pub fn open(&mut self, path: PathBuf) {
        self.start_task("Opening project…", move |cancel| {
            Ok(Response::Opened(Box::new(project::open(&path, cancel)?)))
        });
    }

    fn export(&mut self, path: PathBuf) {
        let mut snapshot = Edit::default();
        snapshot.sources = self.edit.sources.clone();
        snapshot.sequence = self.edit.sequence.clone();
        self.start_task(
            "Copying and verifying experimental export…",
            move |cancel| {
                Ok(Response::Exported(export::export(
                    &snapshot, &path, cancel,
                )?))
            },
        );
    }

    fn finish_task(&mut self) {
        if !self
            .task
            .as_ref()
            .and_then(|task| task.thread.as_ref())
            .is_some_and(JoinHandle::is_finished)
        {
            return;
        }
        let mut task = self.task.take().unwrap();
        let handle = task.thread.take().unwrap();
        match handle
            .join()
            .unwrap_or_else(|_| Err("Media worker panicked".into()))
        {
            Ok(Response::Imported(records)) => {
                let mut last_error = None;
                let mut imported = 0;
                for record in records {
                    match record {
                        Ok(source) => {
                            self.selected_source = Some(self.edit.import(source));
                            imported += 1;
                        }
                        Err(error) => last_error = Some(error),
                    }
                }
                self.status(last_error.map_or_else(
                    || format!("Imported {imported} source(s)."),
                    |error| format!("Imported {imported} source(s). {error}"),
                ));
                self.redraw();
                if self.edit.sequence.clips.is_empty() && !self.playing {
                    let _ = self.preview_source(false);
                }
            }
            Ok(Response::Opened(edit)) => {
                self.stop();
                self.edit = *edit;
                self.selected_source = self.edit.sources.keys().next().cloned();
                self.position = Time::ZERO;
                self.redraw();
                self.view.fit(self.duration());
                self.geometry();
                if !self.spans.is_empty() {
                    self.seek(Time::ZERO, false);
                }
                self.status("Project opened.");
            }
            Ok(Response::Relinked(id, source)) => {
                let result = self.edit.relink(&id, source);
                self.changed(result);
                if self.edit.sources[&id].available().is_ok() {
                    self.status("Source available.");
                }
            }
            Ok(Response::Exported(message)) | Err(message) => self.status(message),
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_busy(false);
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(mut task) = self.task.take() {
            task.cancel.store(true, Ordering::Relaxed);
            if let Some(handle) = task.thread.take() {
                let _ = handle.join();
            }
        }
    }

    pub fn status(&self, text: impl AsRef<str>) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_status(text.as_ref().into());
        }
    }

    pub fn update_preview(&self) {
        if let Some(ui) = self.ui.upgrade() {
            self.preview.borrow_mut().update(&ui);
        }
    }

    pub fn duration(&self) -> Time {
        self.spans.last().map_or(Time::ZERO, |span| span.end)
    }

    fn preview_media(&self) -> Option<&media::Media> {
        let id = self
            .active
            .as_ref()
            .map(|active| &active.source)
            .or(self.selected_source.as_ref())?;
        self.edit.sources.get(id)?.media.as_deref()
    }

    fn displayed_duration(&self) -> Time {
        if self.edit.sequence.clips.is_empty() {
            self.preview_media()
                .and_then(media::Media::duration)
                .unwrap_or(Time::ZERO)
        } else {
            self.duration()
        }
    }

    fn max_scroll(&self) -> f64 {
        (self.duration().seconds() * self.view.scale - self.view.width).max(0.0)
    }

    fn geometry(&mut self) {
        #[cfg(feature = "diagnostics")]
        let _phase = crate::diagnostics::time("timeline_geometry");
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.view.width = f64::from(ui.get_track_width()).max(1.0);
        let duration = self.duration();
        self.view.clamp(duration);
        let total_scroll = self.max_scroll();
        ui.set_scrollbar(if total_scroll == 0.0 {
            0.0
        } else {
            (self.view.scroll / total_scroll) as f32
        });
        let mut cards = Vec::new();
        let mut marks = Vec::new();
        let visible_start = self.view.time(0.0);
        let visible_end = self.view.time(self.view.width);
        for (index, clip) in self.edit.sequence.clips.iter().enumerate() {
            let Some(source) = self.edit.sources.get(&clip.source) else {
                continue;
            };
            let (left, right, speed) = self.spans.get(index).map_or_else(
                || {
                    let left = index as f64 * 120.0;
                    (left, left + 119.0, Time::ONE)
                },
                |span| (self.view.x(span.start), self.view.x(span.end), span.speed),
            );
            if right < 0.0 || left > self.view.width {
                continue;
            }
            let missing = !source.path.is_file() || source.media.is_none();
            let label = source
                .media
                .as_ref()
                .and_then(|media| {
                    media
                        .source_clock(clip.start)
                        .zip(media.source_clock(clip.end))
                })
                .map_or_else(
                    || format!("PTS {} → {}", clip.start, clip.end),
                    |(start, end)| format!("{} → {}", clock(start), clock(end)),
                );
            cards.push(ClipCard {
                left: left as f32,
                extent: (right - left).max(1.0) as f32,
                selected: self.edit.sequence.selected == Some(clip.id),
                missing,
                name: filename(&source.path).into(),
                cuts: if speed == Time::ONE {
                    label.into()
                } else {
                    format!("{label}   {speed}×").into()
                },
            });
            if let Some(span) = self.spans.get(index)
                && let Some(media) = source.media.as_ref()
                && let Some(lower) = edit::pts_at(clip, *span, media, visible_start)
                && let Some(upper) = edit::pts_at(clip, *span, media, visible_end)
            {
                let first = media
                    .boundaries
                    .partition_point(|pts| *pts < lower.max(clip.start));
                let last = media
                    .boundaries
                    .partition_point(|pts| *pts <= upper.min(clip.end));
                if let Some(visible) = media.boundaries.get(first..last) {
                    let mut previous = -8.0_f64;
                    for &pts in visible {
                        if let Some(time) = edit::timeline_at(clip, *span, media, pts) {
                            let x = self.view.x(time);
                            if x - previous >= 3.0 {
                                marks.push(x as f32);
                                previous = x;
                            }
                        }
                    }
                }
            }
        }
        let step = [
            1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000, 60000, 300000,
            900000, 3600000,
        ]
        .into_iter()
        .find(|millis| f64::from(*millis) / 1000.0 * self.view.scale >= 62.0)
        .unwrap_or(3600000);
        let first = (visible_start.seconds() * 1000.0 / f64::from(step))
            .floor()
            .max(0.0) as i64;
        let count =
            (self.view.width / (f64::from(step) * self.view.scale / 1000.0)).ceil() as i64 + 2;
        let ticks = (first..first + count).map(|value| {
            let time = Time::new(value * i64::from(step), 1000).unwrap();
            Tick {
                left: self.view.x(time) as f32,
                label: clock(time).into(),
            }
        });
        ui.set_clips(model(cards));
        ui.set_ticks(model(ticks));
        ui.set_boundaries(model(marks));
        self.display_position();
    }

    pub fn redraw(&mut self) {
        self.spans = self
            .edit
            .sequence
            .spans(&self.edit.sources)
            .unwrap_or_default();
        self.position = self.position.clamp(Time::ZERO, self.displayed_duration());
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        ui.set_has_clips(!self.edit.sequence.clips.is_empty());
        ui.set_playing(self.playing);
        ui.set_sources(model(self.edit.sources.iter().map(|(id, source)| {
            let missing = !source.path.is_file();
            BinEntry {
                name: filename(&source.path).into(),
                detail: if missing {
                    "Missing source · Relink…".into()
                } else {
                    source
                        .media
                        .as_ref()
                        .map_or_else(|| "Unavailable".into(), |m| m.label().into())
                },
                selected: self.selected_source.as_ref() == Some(id),
                missing,
            }
        })));
        let source = self
            .selected_source
            .as_ref()
            .and_then(|id| self.edit.sources.get(id));
        ui.set_has_source(source.is_some());
        ui.set_can_add(
            source
                .and_then(|s| s.available().ok())
                .is_some_and(|m| m.preview_only.is_none()),
        );
        self.show_rate();
        self.geometry();
    }

    fn show_rate(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let manual = self.edit.sequence.manual_rate;
        ui.set_rate_choice(
            manual
                .and_then(|rate| {
                    RATES
                        .iter()
                        .position(|text| text.parse::<Time>().ok() == Some(rate))
                })
                .unwrap_or(0) as i32,
        );
        let rate = self.edit.sequence.rate(&self.edit.sources);
        let kind = if self.edit.sequence.manual_rate.is_some() {
            "Fixed"
        } else {
            "Auto"
        };
        ui.set_fps(rate.map_or_else(
            || "Auto FPS".into(),
            |rate| format!("{kind} {:.3} fps", rate.seconds()).into(),
        ));
    }

    fn display_position(&self) {
        #[cfg(feature = "diagnostics")]
        let _phase = crate::diagnostics::time("ui_playback_properties");
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.display_clock(&ui);
        ui.set_source_info(
            self.preview_media()
                .map_or_else(SharedString::default, |media| media.label().into()),
        );
        ui.set_total(clock(self.displayed_duration()).into());
        ui.set_playing(self.playing);
    }

    fn display_clock(&self, ui: &Editor) {
        #[cfg(feature = "diagnostics")]
        let _phase = crate::diagnostics::time("ui_clock_and_playhead");
        ui.set_playhead(self.view.x(self.position) as f32);
        ui.set_clock(clock(self.position).into());
    }

    fn select_source(&mut self, index: usize, append: bool) {
        self.selected_source = self.edit.sources.keys().nth(index).cloned();
        if append {
            self.add(self.edit.sequence.clips.len());
        } else {
            self.redraw();
            if !self.playing
                && let Err(error) = self.preview_source(false)
            {
                self.status(error);
            }
        }
    }

    pub fn add(&mut self, index: usize) {
        let result = self
            .selected_source
            .clone()
            .ok_or("Select a media source".to_owned())
            .and_then(|id| self.edit.insert(&id, index));
        self.changed(result);
    }

    pub fn changed(&mut self, result: Result<()>) {
        self.gesture = None;
        match result {
            Ok(()) => {
                self.stop();
                self.redraw();
                if !self.spans.is_empty() {
                    self.seek(self.position, false);
                }
            }
            Err(error) => self.status(error),
        }
    }

    fn action(&mut self, action: Action) {
        let result = match action {
            Action::Add => {
                self.add(self.edit.sequence.clips.len());
                return;
            }
            Action::Play => {
                self.toggle();
                return;
            }
            Action::Previous => {
                self.jump(false);
                return;
            }
            Action::Next => {
                self.jump(true);
                return;
            }
            Action::Undo => {
                self.edit.undo();
                Ok(())
            }
            Action::Redo => {
                self.edit.redo();
                Ok(())
            }
            Action::Split => self
                .at(self.position)
                .ok_or("No valid clip at the playhead".to_owned())
                .and_then(|(index, pts)| self.edit.split(index, pts)),
            Action::Cut => self.edit.cut(),
            Action::Copy => {
                if let Err(error) = self.edit.copy() {
                    self.status(error);
                } else {
                    self.status("Copied clip.");
                }
                return;
            }
            Action::Paste => self.edit.paste(self.insertion(self.position)),
            Action::Remove => self.edit.remove(),
            Action::ZoomIn | Action::ZoomOut | Action::Fit => {
                let duration = self.duration();
                if action == Action::Fit {
                    self.view.fit(duration);
                } else {
                    let factor = if action == Action::ZoomIn {
                        1.4
                    } else {
                        1.0 / 1.4
                    };
                    let anchor = self.view.x(self.position).clamp(0.0, self.view.width);
                    self.view.zoom(factor, anchor, duration);
                }
                self.geometry();
                return;
            }
            Action::Info | Action::DismissInfo => {
                if let Some(ui) = self.ui.upgrade() {
                    if action == Action::Info {
                        let preview = self.preview.borrow();
                        ui.set_diagnostics(format!(
                            "SpoolCut Rust + Slint Prototype {}\nWindow backend: winit · {}\n{}\nlibmpv API: {}\nVideo decoding: CPU (hwdec=no)\n{}\n\n{}",
                            env!("CARGO_PKG_VERSION"), display_backend(&ui), preview.graphics, preview.player.version, self.tool_info, ui.get_status(),
                        ).into());
                    }
                    ui.set_show_info(action == Action::Info);
                }
                return;
            }
            Action::Cancel => {
                if let Some(task) = &self.task {
                    task.cancel.store(true, Ordering::Relaxed);
                    self.status("Cancelling operation…");
                }
                return;
            }
            _ => return,
        };
        self.changed(result);
    }

    fn insertion(&self, time: Time) -> usize {
        if self.spans.is_empty() {
            return self.edit.sequence.clips.len();
        }
        self.spans
            .iter()
            .position(|span| {
                span.start
                    .add(span.end)
                    .and_then(|sum| sum.div(Time::integer(2)))
                    .is_some_and(|mid| time < mid)
            })
            .unwrap_or(self.spans.len())
    }

    fn at(&self, time: Time) -> Option<(usize, i64)> {
        let index = self
            .spans
            .partition_point(|span| span.end <= time)
            .min(self.spans.len().checked_sub(1)?);
        let clip = &self.edit.sequence.clips[index];
        let media = self.edit.sources.get(&clip.source)?.media.as_ref()?;
        let pts = edit::pts_at(clip, self.spans[index], media, time)?;
        Some((index, pts.clamp(clip.start, clip.end)))
    }

    fn gesture(&mut self, kind: i32, track: i32, x: f64) {
        if kind == 0 {
            let original = self.position;
            let drag = if track == 0 {
                self.pause();
                Drag::Scrub
            } else if let Some(index) = self.hit(x) {
                let clip = &self.edit.sequence.clips[index];
                self.edit.select(Some(clip.id));
                self.geometry();
                if let Some(span) = self.spans.get(index) {
                    let left = self.view.x(span.start);
                    let right = self.view.x(span.end);
                    let edge = ((right - left) * 0.25).clamp(1.0, 10.0);
                    if x - left <= edge {
                        Drag::Trim(index, true)
                    } else if right - x <= edge {
                        Drag::Trim(index, false)
                    } else {
                        Drag::Move(index)
                    }
                } else {
                    Drag::Ignore
                }
            } else {
                self.edit.select(None);
                self.geometry();
                Drag::Ignore
            };
            self.gesture = Some(Gesture {
                x,
                drag,
                original,
                moved: false,
            });
            return;
        }
        let Some(mut event) = self.gesture.take() else {
            return;
        };
        event.moved |= (x - event.x).abs() > 3.0;
        if kind == 3 {
            if matches!(event.drag, Drag::Scrub) {
                self.seek(event.original, false);
            }
            return;
        }
        if kind == 1 {
            if event.moved && matches!(event.drag, Drag::Scrub) {
                self.seek(self.view.time(x), false);
            }
            self.gesture = Some(event);
            return;
        }
        match event.drag {
            Drag::Scrub => self.seek(self.view.time(x), !event.moved),
            Drag::Move(index) if event.moved => {
                let result = self.edit.reorder(index, self.insertion(self.view.time(x)));
                self.changed(result);
            }
            Drag::Trim(index, left) if event.moved => {
                let span = self.spans[index];
                let clip = &self.edit.sequence.clips[index];
                let media = self.edit.sources[&clip.source].media.as_ref().unwrap();
                let edge = if left { span.start } else { span.end };
                let pts = self
                    .view
                    .time(x)
                    .sub(self.view.time(event.x))
                    .and_then(|delta| edge.add(delta))
                    .and_then(|time| edit::pts_at(clip, span, media, time));
                if let Some(pts) = pts {
                    let result = self.edit.trim(index, left, pts);
                    self.changed(result);
                }
            }
            Drag::Move(index) | Drag::Trim(index, _) => {
                if let Some(span) = self.spans.get(index) {
                    self.seek(span.start, false);
                }
            }
            _ => {}
        }
    }

    fn hit(&self, x: f64) -> Option<usize> {
        if self.spans.is_empty() {
            return (((x / 120.0) as usize) < self.edit.sequence.clips.len())
                .then_some((x / 120.0) as usize);
        }
        let time = self.view.time(x);
        if time < Time::ZERO || time >= self.duration() {
            return None;
        }
        Some(self.spans.partition_point(|span| span.end <= time))
    }

    fn jump(&mut self, ahead: bool) {
        let target = self
            .spans
            .iter()
            .zip(&self.edit.sequence.clips)
            .flat_map(|(&span, clip)| {
                self.edit.sources[&clip.source]
                    .media
                    .iter()
                    .flat_map(move |media| {
                        media
                            .boundaries
                            .iter()
                            .filter(move |pts| (clip.start..clip.end).contains(pts))
                            .filter_map(move |&pts| edit::timeline_at(clip, span, media, pts))
                    })
            })
            .filter(|&time| {
                if ahead {
                    time > self.position
                } else {
                    time < self.position
                }
            });
        let point = if ahead { target.min() } else { target.max() };
        if let Some(point) = point {
            self.seek(point, true);
        }
    }

    pub fn seek(&mut self, time: Time, keys: bool) {
        let time = time.clamp(Time::ZERO, self.duration());
        let Some((index, pts)) = self.at(time) else {
            self.position = time;
            self.display_position();
            return;
        };
        let clip = &self.edit.sequence.clips[index];
        let span = self.spans[index];
        let source = &self.edit.sources[&clip.source];
        let media = match source.available() {
            Ok(media) => media,
            Err(error) => {
                self.stop();
                self.redraw();
                self.status(error);
                return;
            }
        };
        let points = if keys {
            &media.boundaries
        } else {
            &media.frames
        };
        let first = points.partition_point(|point| *point < clip.start);
        let last = points.partition_point(|point| *point < clip.end);
        let cut = point_near(&points[first..last], pts).unwrap_or(clip.start);
        let (Some(time), Some(start), Some(end)) = (
            edit::timeline_at(clip, span, media, cut),
            media.source_clock(cut),
            media.source_clock(clip.end),
        ) else {
            self.status("Seek cannot be represented");
            return;
        };
        let (id, source_id, path) = (clip.id, clip.source.clone(), source.path.clone());
        let same_clip = self.queued_load.is_none()
            && self
                .active
                .as_ref()
                .is_some_and(|active| active.clip == Some(id));
        let result = if same_clip {
            let active = self.active.as_mut().unwrap();
            if active.loaded {
                self.preview.borrow().player.seek(start.seconds())
            } else {
                active.seek_after_load = Some(start);
                Ok(())
            }
        } else {
            self.load(Load {
                path,
                source: (source_id, Some(id)),
                start,
                end: Some(end),
                speed: span.speed,
            })
        };
        if let Err(error) = result {
            self.stop();
            self.status(error);
        } else {
            self.position = time;
            self.display_position();
        }
    }

    fn load(&mut self, request: Load) -> Result<()> {
        if self.loading {
            self.queued_load = Some(request);
            return Ok(());
        }
        let preview = self.preview.borrow();
        if !preview.ready() {
            return Err(preview.graphics.clone());
        }
        preview.player.load(
            &request.path,
            request.start.seconds(),
            request.end.map(Time::seconds),
            request.speed.seconds(),
            !self.playing,
        )?;
        self.active = Some(Active {
            source: request.source.0,
            clip: request.source.1,
            loaded: false,
            entry: None,
            seek_after_load: None,
        });
        self.loading = true;
        Ok(())
    }

    fn finish_load(&mut self, result: Result<()>) {
        self.loading = false;
        if let Some(next) = self.queued_load.take() {
            if let Err(error) = self.load(next) {
                self.stop();
                self.status(error);
            }
            return;
        }
        if let Err(error) = result {
            self.stop();
            self.status(error);
            return;
        }
        let player = self.preview.borrow();
        if let Some(active) = &mut self.active {
            active.loaded = true;
            if let Some(time) = active.seek_after_load.take() {
                let _ = player.player.seek(time.seconds());
            }
            let _ = player.player.pause(!self.playing);
        } else {
            let _ = player.player.command(&["stop"]);
        }
    }

    fn preview_source(&mut self, playing: bool) -> Result<()> {
        let id = self
            .selected_source
            .clone()
            .ok_or("Select media to preview")?;
        let source = &self.edit.sources[&id];
        source.available()?;
        self.playing = playing;
        self.load(Load {
            path: source.path.clone(),
            source: (id, None),
            start: Time::ZERO,
            end: None,
            speed: Time::ONE,
        })?;
        self.position = Time::ZERO;
        self.display_position();
        Ok(())
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
            return;
        }
        self.playing = true;
        if !self.spans.is_empty() {
            if self.position >= self.duration() {
                self.position = Time::ZERO;
            }
            self.seek(self.position, false);
            if self.playing
                && !self.loading
                && let Err(error) = self.preview.borrow().player.pause(false)
            {
                self.status(error);
            }
        } else if self.edit.sequence.clips.is_empty() {
            let result = if self.position < self.displayed_duration()
                && self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.loaded && active.clip.is_none())
            {
                self.preview.borrow().player.pause(false)
            } else {
                self.preview_source(true)
            };
            if let Err(error) = result {
                self.playing = false;
                self.status(error);
            }
        } else {
            self.playing = false;
            self.status("Timeline has unresolved sources. Relink or remove them before playback.");
        }
        self.display_position();
    }

    fn pause(&mut self) {
        self.playing = false;
        let _ = self.preview.borrow().player.pause(true);
        self.display_position();
    }

    fn stop(&mut self) {
        self.pause();
        self.queued_load = None;
        if self.active.take().is_some() && !self.loading {
            let _ = self.preview.borrow().player.command(&["stop"]);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_has_frame(false);
        }
    }

    pub fn tick(&mut self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.finish_task();
        #[cfg(feature = "opengl")]
        self.preview.borrow_mut().retry_redraw(&ui);
        if self.first_ready.is_none() {
            let preview = self.preview.borrow();
            if preview.ready() && display_backend(&ui) != "window pending" {
                self.first_ready = Some(self.started.elapsed());
                event(
                    "renderer",
                    &serde_json::json!({
                        "time_ms": self.started.elapsed().as_millis(), "backend": display_backend(&ui),
                        "renderer": preview.graphics, "mpv_api": preview.player.version, "decode": "cpu"
                    }),
                );
                #[cfg(feature = "diagnostics")]
                event(
                    "mpv_effective_options",
                    &serde_json::json!(
                        [
                            "hwdec",
                            "scale",
                            "cscale",
                            "dscale",
                            "correct-downscaling",
                            "linear-downscaling",
                            "sigmoid-upscaling",
                            "deband",
                            "interpolation",
                            "video-sync",
                            "video-timing-offset",
                            "fbo-format",
                            "gpu-dumb-mode",
                            "target-prim",
                            "target-trc",
                            "target-peak",
                            "tone-mapping",
                            "dither-depth",
                            "vd-lavc-threads",
                            "ao"
                        ]
                        .into_iter()
                        .filter_map(|name| preview
                            .player
                            .option_text(name)
                            .map(|value| (name, value)))
                        .collect::<std::collections::BTreeMap<_, _>>()
                    ),
                );
            } else if preview.failed() {
                self.status(&preview.graphics);
            }
        }
        let events = self.preview.borrow().player.events();
        if !self.playing && events.is_empty() {
            return;
        }
        let state_changed = !events.is_empty();
        for notice in events {
            match notice {
                Notice::Started(entry) => {
                    if let Some(active) = &mut self.active {
                        active.entry = Some(entry);
                    }
                }
                Notice::Loaded => self.finish_load(Ok(())),
                Notice::LoadError(error) => {
                    event("player_load_error", &serde_json::json!(error));
                    self.finish_load(Err(error));
                }
                Notice::Restarted => {
                    self.playback_restarts += 1;
                    if self.active.as_ref().is_some_and(|active| active.loaded)
                        && self.queued_load.is_none()
                    {
                        let has_video = self
                            .preview
                            .borrow()
                            .player
                            .number(c"video-params/w")
                            .is_some();
                        if has_video {
                            ui.set_has_frame(true);
                        } else {
                            let message = "libmpv did not activate a video decoder for this source. Use a codec-enabled libmpv bundle.";
                            event("no_video_decoder", &serde_json::json!(message));
                            self.stop();
                            self.status(message);
                        }
                    }
                }
                Notice::End(entry) => {
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|active| active.entry == Some(entry))
                    {
                        self.advance();
                    }
                }
                Notice::Error(error) => {
                    event("player_error", &serde_json::json!(error));
                    self.stop();
                    self.status(error);
                }
            }
        }
        if self.playing && self.active.as_ref().is_some_and(|active| active.loaded) {
            let preview = self.preview.borrow();
            let player = &preview.player;
            if self
                .active
                .as_ref()
                .is_some_and(|active| active.clip.is_none())
                && player.source_eof()
            {
                drop(preview);
                self.position = self.displayed_duration();
                self.playing = false;
                self.display_position();
                return;
            }
            if let Some(time) = player.number(c"time-pos") {
                let time = Time::new((time * 1_000_000.0).round() as i64, 1_000_000).unwrap();
                self.position = self
                    .active
                    .as_ref()
                    .and_then(|active| {
                        let id = active.clip?;
                        let index = self
                            .edit
                            .sequence
                            .clips
                            .iter()
                            .position(|clip| clip.id == id)?;
                        let clip = &self.edit.sequence.clips[index];
                        let media = self.edit.sources[&clip.source].media.as_ref()?;
                        let pts = time
                            .div(media.base)?
                            .round()
                            .checked_add(media.start)?
                            .clamp(clip.start, clip.end);
                        edit::timeline_at(clip, self.spans[index], media, pts)
                    })
                    .unwrap_or(time);
            }
            if self.measure_playback {
                self.metrics.dropped = self
                    .metrics
                    .dropped
                    .max(player.number(c"frame-drop-count").unwrap_or(0.0));
                self.metrics.decoder_dropped = self
                    .metrics
                    .decoder_dropped
                    .max(player.number(c"decoder-frame-drop-count").unwrap_or(0.0));
                self.metrics.max_av_sync = self
                    .metrics
                    .max_av_sync
                    .max(player.number(c"avsync").unwrap_or(0.0).abs());
            }
        }
        if state_changed {
            self.display_position();
        } else {
            self.display_clock(&ui);
        }
    }

    fn advance(&mut self) {
        let end = self.displayed_duration();
        let active = self.active.take();
        if self.playing
            && let Some(id) = active.and_then(|active| active.clip)
            && let Some(index) = self
                .edit
                .sequence
                .clips
                .iter()
                .position(|clip| clip.id == id)
            && let Some(next) = self.spans.get(index + 1)
        {
            self.transitions += 1;
            self.seek(next.start, false);
            return;
        }
        if self.playing {
            self.position = end;
        }
        self.playing = false;
    }
}

thread_local! {
    static DROP_BATCH: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

fn inspect_source(path: PathBuf, cancel: &AtomicBool) -> Result<Source> {
    #[cfg(feature = "diagnostics")]
    let probe_start = Instant::now();
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let media = Arc::new(media::inspect(&path, cancel)?);
    #[cfg(feature = "diagnostics")]
    event(
        "source_probe",
        &serde_json::json!({"elapsed_ms": probe_start.elapsed().as_secs_f64() * 1000.0}),
    );
    Ok(Source {
        path,
        media: Some(media),
        problem: None,
    })
}

fn point_near(points: &[i64], target: i64) -> Option<i64> {
    let index = points.partition_point(|point| *point < target);
    edit::nearest(
        points
            .get(index.saturating_sub(1)..index.saturating_add(1).min(points.len()))?
            .iter()
            .copied(),
        target,
    )
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn model<T: Clone + 'static>(data: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(data.into_iter().collect::<Vec<_>>()))
}

pub fn clock(time: Time) -> String {
    let millis = time
        .mul(Time::integer(1000))
        .unwrap_or(Time::ZERO)
        .round()
        .max(0);
    format!(
        "{:02}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}

pub fn event(kind: &str, data: &serde_json::Value) {
    eprintln!("{}", serde_json::json!({"event": kind, "data": data}));
}

pub fn display_backend(ui: &Editor) -> &'static str {
    use slint::winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    };
    ui.window()
        .with_winit_window(
            |window| match window.display_handle().ok().map(|h| h.as_raw()) {
                Some(RawDisplayHandle::Wayland(_)) => "Wayland",
                Some(RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)) => "X11",
                Some(RawDisplayHandle::Windows(_)) => "Win32",
                _ => "unknown display",
            },
        )
        .unwrap_or("window pending")
}
