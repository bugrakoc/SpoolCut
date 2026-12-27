//! Native editor entry point and renderer startup probe.

mod actions;
mod management;
mod productivity;
mod projects;
mod reveal;
use actions::{SavedProject, button};
mod export_queue;
mod export_settings;

use crate::mpv::PlayerLibrary;
use crate::{
    APP_ID, Gui, TITLE,
    preview::{Mode, Preview},
};
use crate::{
    session::Session,
    timeline::{BinDrag, Timeline, paint_missing},
    validation::Validation,
};
use eframe::{
    Frame,
    egui::{self, Key, Modifiers},
};
use export_settings::{ExportAction, ExportSettings};
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use spoolcut::{
    edit::{Edit, Source},
    export::{self, Container},
    media,
    process::{self, Result},
    project,
    timing::Time,
};
use std::{
    cell::RefCell,
    path::Path,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The native window and About dialog share the packaged artwork.
fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!(
        "../../assets/io.github.bugrakoc.SpoolCut.png"
    ))
    .expect("repository app icon")
}

/// Menu labels use conventional decimal names. Only the exact rates
/// below enter the edit transaction, including the three NTSC presets.
fn rate_presets() -> [Time; 11] {
    [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (100, 1),
        (120, 1),
        (240, 1),
    ]
    .map(|(n, d)| Time::new(n, d).unwrap())
}

/// Also display existing projects with rates outside the preset list.
fn fps_label(rate: Time) -> String {
    format!("{:.3}", rate.seconds())
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

#[test]
fn timeline_presets_keep_exact_ntsc_rates() {
    let rates = rate_presets();
    assert_eq!(
        rates.map(fps_label),
        [
            "23.976", "24", "25", "29.97", "30", "50", "59.94", "60", "100", "120", "240"
        ]
    );
    for (i, num) in [(0, 24000), (3, 30000), (6, 60000)] {
        assert_eq!(rates[i].parts(), (num, 1001));
    }
}

const SOURCE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Selects ordinary editor startup or an explicit native validation workload.
pub enum Run {
    Editor(Vec<PathBuf>),
    Startup,
    Smoke(PathBuf),
    Benchmark(PathBuf, Duration, Duration),
}

/// Creates the root Glow window and initializes the player before the editor.
pub fn run(run: Run, gui: Gui, mode: Mode) -> eframe::Result {
    let start = Instant::now();
    let diagnostic = !matches!(run, Run::Editor(_));
    let fast = matches!(run, Run::Benchmark(..))
        && std::env::var_os("SPOOLCUT_EGUI_BENCHMARK_FAST").is_some();
    let size = if matches!(run, Run::Benchmark(..)) {
        [1065.0, 631.0]
    } else {
        [1100.0, 675.0]
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_inner_size(size)
            .with_min_inner_size([720.0, 490.0])
            .with_drag_and_drop(true)
            .with_icon(app_icon()),
        renderer: eframe::Renderer::Glow,
        clipboard_shortcuts: false,
        ..Default::default()
    };
    let mute = !matches!(run, Run::Editor(_)) || std::env::var_os("SPOOLCUT_EGUI_MUTE").is_some();
    let result = std::rc::Rc::new(std::cell::RefCell::new(None));
    let outcome = result.clone();
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            if gui != Gui::Software
                && let Some(gl) = &cc.gl
            {
                use eframe::glow::{self, HasContext};
                let version = gl.version();
                if version.is_embedded || (version.major, version.minor) < (3, 3) {
                    let actual = unsafe { gl.get_parameter_string(glow::VERSION) };
                    return Err(crate::SystemGlError(actual).into());
                }
            }
            let graphics_ms = start.elapsed().as_millis();
            let began = Instant::now();
            let library = PlayerLibrary::load()?;
            if diagnostic {
                tracing::info!(load_ms = began.elapsed().as_millis(), "startup_libmpv");
            }
            let media_start = Instant::now();
            let preview = Preview::new(cc, mode, library, mute, fast)?;
            if diagnostic {
                tracing::info!(
                    graphics_ms,
                    client_and_renderer_ms = media_start.elapsed().as_millis(),
                    profile = if fast { "fast" } else { "default" },
                    "startup_phases"
                );
            }
            if gui == Gui::Software && !preview.info.contains("llvmpipe") {
                return Err(format!("Expected Mesa llvmpipe, got {}", preview.info).into());
            }
            let backend = match cc.display_handle().map(|handle| handle.as_raw()) {
                Ok(RawDisplayHandle::Wayland(_)) => "Wayland",
                Ok(RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)) => "X11",
                Ok(RawDisplayHandle::Windows(_)) => "Win32",
                _ => "Unknown",
            };
            tracing::info!(renderer = %preview.info, decode = "cpu", mpv = %preview.player.version, backend,
                startup_ms = start.elapsed().as_millis(), "renderer");
            if diagnostic {
                tracing::info!(%backend, platform = %crate::system::describe(), "system_information");
            }
            let mut editor = Editor::new(
                run,
                preview,
                cc.egui_ctx.clone(),
                start,
                outcome,
                backend,
                #[cfg(target_os = "linux")]
                if diagnostic {
                    None
                } else {
                    crate::wayland_drop::FileDrop::new(cc)
                },
            );
            if !diagnostic && let Some(storage) = cc.storage {
                editor.tools.restore(storage);
                editor.projects.load_recent(storage);
                editor.timeline.animations =
                    storage.get_string("timeline_animations").as_deref() != Some("false");
                editor.timeline.thumbnails =
                    storage.get_string("timeline_thumbnails").as_deref() != Some("false");
                editor.timeline.waveforms =
                    storage.get_string("timeline_waveforms").as_deref() != Some("false");
                editor.tools.markers =
                    storage.get_string("markers_visible").as_deref() == Some("true");
                editor.export_container = storage
                    .get_string("export_container")
                    .as_deref()
                    .and_then(Container::from_extension);
            }
            Ok(Box::new(editor))
        }),
    )?;
    if let Some(Err(error)) = result.take() {
        return Err(eframe::Error::AppCreation(error.into()));
    }
    Ok(())
}

/// UI-thread result shared with the native runner for diagnostic exit status.
pub type Outcome = Rc<RefCell<Option<Result<()>>>>;

/// Native picker intent, kept with its result for UI-thread dispatch.
enum Dialog {
    Folder,
    Find,
    Import,
    Open,
    Locate(PathBuf),
    SaveAs,
    SaveCopy,
    Relink(String),
}

/// Worker results contain data and snapshots, never live UI/GL resources.
enum Response {
    Matches(Vec<management::Replacement>, Vec<String>),
    Batch(Vec<(String, PathBuf, Source)>),
    Imported(Vec<Result<Source>>),
    Opened(Box<Edit>, projects::Origin, u64),
    Saved(PathBuf, bool, SavedProject),
    Relinked(String, Source),
    Message(String),
    Dialog(Dialog, Vec<PathBuf>),
    ExportSettings(Result<export::Settings>),
    Replacement(Option<PathBuf>),
    ExportPath(Option<PathBuf>),
    Checked(Result<Vec<export::Job>>),
    Exported(Result<export::Export>),
}

/// Single outstanding worker with cancellation and completion ownership.
struct Task {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Response>>,
    worker: JoinHandle<()>,
    dialog: bool,
}

/// Pending rate proposal and user-visible comparison; not an applied edit.
struct RateChange {
    rate: Option<Time>,
    summary: String,
    clips: Vec<String>,
}

/// Keep the previous render target's proportions when resizing at EOF.
pub(crate) fn fit_texture(bounds: egui::Rect, [width, height]: [u32; 2]) -> egui::Rect {
    let size = egui::vec2(width as f32, height as f32);
    let scale = (bounds.width() / size.x).min(bounds.height() / size.y);
    egui::Rect::from_center_size(bounds.center(), size * scale)
}

/// Desktop controller owning playback, timeline interaction and task state.
pub struct Editor {
    management: management::Management,
    tools: productivity::Tools,
    pub session: Session,
    pub preview: Preview,
    pub timeline: Timeline,
    /// Painted texture bounds, including any padding rendered by libmpv.
    pub texture_rect: egui::Rect,
    pub initial: Instant,
    ctx: egui::Context,
    task: Option<Task>,
    info: bool,
    removal: Option<actions::Removal>,
    saved: SavedProject,
    projects: projects::Projects,
    closing: bool,
    discard: bool,
    rate_change: Option<RateChange>,
    export_settings: Option<ExportSettings>,
    export_container: Option<Container>,
    queue: export_queue::Queue,
    validation: Option<Validation>,
    outcome: Outcome,
    startup: bool,
    diagnostics: bool,
    project_import: Option<Vec<PathBuf>>,
    project_path: Option<PathBuf>,
    next_source_check: Instant,
    backend: &'static str,
    #[cfg(target_os = "linux")]
    wayland_drop: Option<crate::wayland_drop::FileDrop>,
}

impl Editor {
    fn new(
        run: Run,
        preview: Preview,
        ctx: egui::Context,
        initial: Instant,
        outcome: Outcome,
        backend: &'static str,
        #[cfg(target_os = "linux")] wayland_drop: Option<crate::wayland_drop::FileDrop>,
    ) -> Self {
        let session = Session::default();
        let diagnostics = !matches!(run, Run::Editor(_));
        let (startup, validation, project_import) = match run {
            Run::Startup => (true, None, None),
            Run::Smoke(dir) => (false, Some(Validation::smoke(dir)), None),
            Run::Benchmark(path, play, idle) => (
                false,
                Some(Validation::benchmark(path, play, idle, &ctx)),
                None,
            ),
            Run::Editor(paths) => (false, None, Some(paths)),
        };
        Self {
            tools: Default::default(),
            session,
            preview,
            timeline: Timeline::default(),
            texture_rect: egui::Rect::NOTHING,
            initial,
            ctx,
            task: None,
            info: false,
            management: Default::default(),
            removal: None,
            saved: SavedProject::default(),
            projects: projects::Projects::new(diagnostics),
            closing: false,
            discard: false,
            rate_change: None,
            export_settings: None,
            export_container: None,
            queue: Default::default(),
            validation,
            outcome,
            startup,
            diagnostics,
            project_import,
            project_path: None,
            next_source_check: initial,
            backend,
            #[cfg(target_os = "linux")]
            wayland_drop,
        }
    }

    pub fn finish(&self, result: Result<()>) {
        *self.outcome.borrow_mut() = Some(result);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// Runs a potentially blocking operation off the UI thread. A single
    /// outstanding task serializes access to project operations.
    fn start_task(
        &mut self,
        label: &str,
        dialog: bool,
        work: impl FnOnce(&AtomicBool) -> Result<Response> + Send + 'static,
    ) {
        if self.task.is_some() {
            self.session.status = "An operation is already in progress".into();
            return;
        }
        let (send, result) = mpsc::channel();
        let ctx = self.ctx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let diagnostic = self.diagnostics && !dialog;
        let task_name = diagnostic.then(|| label.to_owned());
        match std::thread::Builder::new()
            .name("spoolcut-egui-media".into())
            .spawn(move || {
                let began = diagnostic.then(Instant::now);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&flag)))
                    .unwrap_or_else(|_| Err("Media worker panicked".into()));
                if let Some((began, name)) = began.zip(task_name) {
                    tracing::info!(%name, worker_ms = began.elapsed().as_millis(), "media_worker");
                }
                let _ = send.send(result);
                ctx.request_repaint();
            }) {
            Ok(worker) => {
                self.task = Some(Task {
                    cancel,
                    result,
                    worker,
                    dialog,
                });
                self.session.status = label.into();
            }
            Err(error) => self.session.status = error.to_string(),
        }
    }

    /// Polls without blocking until the result is ready, reaps the worker,
    /// then installs its result or starts the next dialog/workflow stage.
    fn complete_task(&mut self) {
        let Some(task) = self.task.as_ref() else {
            return;
        };
        let response = match task.result.try_recv() {
            Ok(response) => response,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Media worker disconnected".into()),
        };
        let task = self.task.take().unwrap();
        let _ = task.worker.join();
        // A modal that replaces its spinner with results needs another
        // layout pass to center at the new height without pointer input.
        self.ctx.request_repaint();
        if task.cancel.load(Ordering::Relaxed)
            && matches!(
                response,
                Ok(Response::Batch(_)
                    | Response::Imported(_)
                    | Response::Matches(..)
                    | Response::Relinked(..))
            )
        {
            self.session.status = "Operation cancelled".into();
            return;
        }
        match response {
            Err(message) if self.queue.running() => {
                self.session.status = self.queue.finish(Err(message), true);
            }
            Err(message) => {
                if let Some(settings) = &mut self.export_settings {
                    settings.waiting = false;
                    settings.checked_result(Err(message), &self.queue);
                    self.session.status.clear();
                } else {
                    self.session.status = message;
                }
            }
            Ok(Response::Message(message)) => self.session.status = message,
            Ok(Response::Dialog(dialog, paths)) => self.handle_dialog(dialog, paths),
            Ok(Response::ExportSettings(result)) => {
                if let Some(settings) = &mut self.export_settings {
                    settings.ready(result, self.export_container);
                    self.session.status.clear();
                }
            }
            Ok(Response::Replacement(path)) => {
                if let Some(mut settings) = self.export_settings.take() {
                    settings.waiting = false;
                    if let Some(path) = path {
                        settings.mode = export::Mode::Replace(path);
                    }
                    self.refresh_export(settings);
                }
            }
            Ok(Response::ExportPath(path)) => {
                if let Some(settings) = &mut self.export_settings {
                    settings.waiting = false;
                    if let Some(path) = path {
                        settings.changed(0.);
                        if let Some(text) = path.to_str() {
                            settings.path = text.into();
                        } else {
                            settings.checked = Some(Err("Choose a UTF-8 filename".into()));
                        }
                    }
                    self.session.status.clear();
                }
            }
            Ok(Response::Checked(result)) => {
                if let Some(settings) = &mut self.export_settings {
                    settings.waiting = false;
                    settings.checked_result(result, &self.queue);
                    self.session.status.clear();
                }
            }
            Ok(Response::Exported(result)) => {
                self.session.status = self
                    .queue
                    .finish(result, task.cancel.load(Ordering::Relaxed));
            }
            Ok(Response::Opened(edit, origin, revision)) => {
                if revision != self.session.revision {
                    self.session.status = "Project changed while opening. Please try again.".into();
                    return;
                }
                self.projects.install(origin, &mut self.project_path);

                self.management.matches.clear();
                self.management.inspector = None;
                self.timeline.cancel();
                egui::DragAndDrop::clear_payload(&self.ctx);
                self.session.status = if self.projects.restored {
                    "Recovered unsaved copy. Use Save As to keep it."
                } else {
                    "Project opened"
                }
                .into();
                self.session.replace(&self.preview.player, *edit);
                self.saved = SavedProject::capture(&self.session.edit);
                self.timeline.fit();
            }
            Ok(Response::Saved(path, remember, saved)) => {
                self.session.status = format!("Saved {}", path.display());
                self.projects.remember(&path);
                if remember || (self.project_path.is_none() && !self.projects.restored) {
                    self.projects.restored = false;
                    if saved.matches(&self.session.edit) {
                        self.projects.clear_snapshot();
                    }
                    self.project_path = Some(path);
                    self.saved = saved;
                }
            }
            Ok(Response::Matches(items, errors)) => {
                self.session.status = format!("{} unresolved source(s)", items.len());
                self.management.matches = items;
                self.management.errors = errors;
            }
            Ok(Response::Batch(items)) => {
                if items.iter().any(|(id, original, _)| {
                    self.session
                        .edit
                        .sources
                        .get(id)
                        .is_none_or(|s| s.path != *original || s.cached_media().is_ok())
                }) {
                    self.session.status = "Sources changed. Search again.".into();
                    return;
                }
                let result = self
                    .session
                    .edit
                    .relink_batch(items.into_iter().map(|(id, _, s)| (id, s)).collect());
                let success = result.is_ok();
                let fit = self.session.spans.is_empty();
                self.edit_result(result);
                if success {
                    self.management.matches.clear();
                    if fit && !self.session.spans.is_empty() {
                        self.timeline.fit();
                    }
                    if self.session.status.is_empty() {
                        self.session.status = "Selected media relinked".into();
                    }
                }
            }
            Ok(Response::Relinked(id, source)) => {
                let had_timing = !self.session.spans.is_empty();
                let result = self.session.edit.relink(&id, source);
                let relinked = result.is_ok();
                self.edit_result(result);
                if relinked && self.session.status.is_empty() {
                    if !had_timing && !self.session.spans.is_empty() {
                        self.timeline.fit();
                    }
                    self.session.status = "Media relinked".into();
                }
            }
            Ok(Response::Imported(items)) => {
                let mut imported = 0;
                let mut errors = Vec::new();
                for item in items {
                    match item {
                        Ok(source) => {
                            self.session.selected_source = Some(self.session.edit.import(source));
                            self.session.bin_active = true;
                            self.session.edit.select(None);
                            imported += 1;
                        }
                        Err(error) => errors.push(error),
                    }
                }
                self.session.status = if errors.is_empty() {
                    format!("Imported {imported} source(s)")
                } else {
                    format!("Imported {imported} source(s). {} failed", errors.len())
                };
                self.management.errors = errors;
                if imported != 0
                    && self.session.edit.sequence.clips.is_empty()
                    && !self.session.playing
                    && let Err(error) = self.session.preview_source(&self.preview.player)
                {
                    self.session.status = error;
                }
            }
        }
    }

    /// Accept native projects and legacy JSON alongside media imports.
    pub fn import(&mut self, paths: Vec<PathBuf>) {
        if paths.len() == 1 && project::is_project(&paths[0]) {
            self.open(paths.into_iter().next().unwrap());
            return;
        }
        self.import_media(paths, false);
    }

    /// Inspects each path before installation. Atomic batches reject the
    /// entire request on inspection failure; ordinary imports report each.
    fn import_media(&mut self, paths: Vec<PathBuf>, atomic: bool) {
        if paths.is_empty() {
            return;
        }
        let descending = self.management.descending;
        self.start_task("Inspecting media…", false, move |cancel| {
            let records = management::batch(paths, descending, atomic, cancel)?;
            Ok(Response::Imported(records))
        });
    }

    pub fn open(&mut self, path: PathBuf) {
        self.request_open(projects::Origin::File(path, None));
    }

    /// Copies only sources and the sequence for save/export; no undo history
    /// or live UI state crosses the worker boundary.
    fn snapshot(&self) -> Edit {
        let mut snapshot = Edit::default();
        snapshot.sources = self.session.edit.sources.clone();
        snapshot.sequence = self.session.edit.sequence.clone();
        snapshot.saved_playhead = self
            .session
            .edit
            .saved_playhead
            .or(Some(self.session.position));
        snapshot
    }

    fn handle_dialog(&mut self, dialog: Dialog, paths: Vec<PathBuf>) {
        let Some(path) = paths.first().cloned() else {
            self.session.status = "Dialog cancelled".into();
            return;
        };
        match dialog {
            Dialog::Find => self.find_missing(path),
            Dialog::Folder | Dialog::Import => self.import_media(paths, false),
            Dialog::Open => self.open(path),
            Dialog::Locate(old) => self.request_open(projects::Origin::File(path, Some(old))),
            Dialog::SaveAs | Dialog::SaveCopy => {
                let path = project::save_name(path);
                let activate = matches!(dialog, Dialog::SaveAs);
                let edit = self.snapshot();
                self.start_task("Saving project…", false, move |_| {
                    project::save(&path, &edit)
                        .map(|()| Response::Saved(path, activate, SavedProject::capture(&edit)))
                });
            }
            Dialog::Relink(id) => {
                self.start_task("Checking replacement…", false, move |cancel| {
                    inspect_source(&path, cancel).map(|source| Response::Relinked(id, source))
                });
            }
        }
    }

    /// Explicit Save replaces the associated project; otherwise request a
    /// new destination via the no-clobber Save As path.
    fn save_project(&mut self) {
        let Some(path) = self.project_path.clone() else {
            self.dialog(Dialog::SaveAs);
            return;
        };
        let edit = self.snapshot();
        self.start_task("Saving project…", false, move |_| {
            project::replace(&path, &edit)
                .map(|()| Response::Saved(path, true, SavedProject::capture(&edit)))
        });
    }

    fn dialog(&mut self, dialog: Dialog) {
        self.start_task("Waiting for file dialog…", true, move |_| {
            let media = || rfd::FileDialog::new().add_filter("Video", &["mp4", "mov", "mkv"]);
            let project = || rfd::FileDialog::new().add_filter("SpoolCut project", &["spoolcut"]);
            let paths = match dialog {
                Dialog::Folder | Dialog::Find => {
                    rfd::FileDialog::new().pick_folder().into_iter().collect()
                }
                Dialog::Import => media()
                    .set_title("Import Media")
                    .pick_files()
                    .unwrap_or_default(),
                Dialog::Open | Dialog::Locate(_) => project()
                    .add_filter("Legacy JSON project", &["json"])
                    .set_title("Open Project")
                    .pick_file()
                    .into_iter()
                    .collect(),
                Dialog::SaveAs | Dialog::SaveCopy => project()
                    .set_title(if matches!(dialog, Dialog::SaveAs) {
                        "Save Project As"
                    } else {
                        "Save Project Copy"
                    })
                    .set_file_name("Untitled.spoolcut")
                    .save_file()
                    .into_iter()
                    .collect(),
                Dialog::Relink(_) => media()
                    .set_title("Relink Media")
                    .pick_file()
                    .into_iter()
                    .collect(),
            };
            Ok(Response::Dialog(dialog, paths))
        });
    }

    fn can_export(&self) -> bool {
        !self.session.missing_media && !self.session.spans.is_empty()
    }

    /// Captures one edit snapshot for both the settings probe and later
    /// export. The exporter still rechecks the actual source identities.
    fn open_export_settings(&mut self) {
        if !self.can_export() || self.busy() || self.dialog_active() {
            return;
        }
        let edit = Arc::new(self.snapshot());
        self.refresh_export(ExportSettings::new(edit, self.session.revision));
    }

    /// Re-probe on each policy change before enabling preflight.
    fn refresh_export(&mut self, mut next: ExportSettings) {
        next.initialize(self.export_container);
        next.begin_check();
        let cache = next.cache.clone();
        let snapshot = next.edit.clone();
        let mode = next.mode.clone();
        self.start_task("Checking export formats…", false, move |cancel| {
            Ok(Response::ExportSettings(
                cache.settings(&snapshot, &mode, cancel),
            ))
        });
        if !self.busy() {
            next.ready(Err(self.session.status.clone()), None);
        }
        self.export_settings = Some(next);
    }

    /// Keep path selection optional and preflight the captured settings off-thread.
    fn show_export_settings(&mut self, ctx: &egui::Context, frame: &Frame) {
        // A rate change also invalidates pending probe results and any
        // encoding consent. Drain the single worker before taking a new snapshot.
        if self
            .export_settings
            .as_ref()
            .is_some_and(|s| s.editing.is_none() && s.revision != self.session.revision)
        {
            if let Some(task) = &self.task {
                task.cancel.store(true, Ordering::Relaxed);
                return;
            }
            self.export_settings = None;
            self.open_export_settings();
            return;
        }
        let busy = self.busy();
        let Some(dialog) = &mut self.export_settings else {
            return;
        };
        let action = if !busy && dialog.deferred.is_some() {
            dialog.waiting = false;
            dialog.deferred.take()
        } else {
            dialog.show(ctx, &self.queue)
        };
        let Some(action) = action else { return };
        // A picker shares the single worker. Drain the superseded probe
        // before starting it, retaining the user's original click.
        if matches!(action, ExportAction::Browse(_) | ExportAction::Replace)
            && let Some(task) = &self.task
        {
            task.cancel.store(true, Ordering::Relaxed);
            dialog.invalidate();
            dialog.deferred = Some(action);
            dialog.waiting = true;
            return;
        }
        let settings = self.export_settings.take().unwrap();
        match action {
            ExportAction::Refresh => self.refresh_export(settings),
            ExportAction::Replace => {
                let picker = rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_title("Choose exact-length 24-bit PCM")
                    .add_filter("PCM", &["wav", "mov", "mkv", "mka"]);
                let mut pending = settings;
                pending.invalidate();
                pending.waiting = true;
                self.export_settings = Some(pending);
                self.start_task("Choosing replacement…", true, move |_| {
                    Ok(Response::Replacement(picker.pick_file()))
                });
            }
            ExportAction::Cancel => {
                self.queue.open = settings.editing.is_some();
                if let Some(task) = &self.task {
                    task.cancel.store(true, Ordering::Relaxed);
                }
                self.session.status = "Export cancelled".into();
            }
            ExportAction::Browse(format) => {
                let mut picker = rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_title("Save Export As")
                    .add_filter(format.label(), &[format.extension()]);
                let path = Path::new(&settings.path);
                if let Some(dir) = path.parent() {
                    picker = picker.set_directory(dir);
                }
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    picker = picker.set_file_name(name);
                }
                self.start_task("Waiting for file dialog…", true, move |_| {
                    Ok(Response::ExportPath(picker.save_file()))
                });
                let mut settings = settings;
                settings.waiting = self.busy();
                self.export_settings = Some(settings);
            }
            ExportAction::Check(format) => {
                let edit = settings.edit.clone();
                let mode = settings.mode.clone();
                let cache = settings.cache.clone();
                let tags = export::Metadata {
                    chapters: settings.metadata.chapters,
                    ..Default::default()
                };
                let scope = settings.scope;
                let path = PathBuf::from(&settings.path);
                self.start_task("Checking export…", false, move |cancel| {
                    Ok(Response::Checked(cache.preflight(
                        edit, format, &path, &mode, &tags, scope, cancel,
                    )))
                });
                let mut settings = settings;
                if self.busy() {
                    settings.begin_check();
                } else {
                    settings.checked_result(Err(self.session.status.clone()), &self.queue);
                }
                self.export_settings = Some(settings);
            }
            ExportAction::Start(format, wait) => {
                if let Some(Ok(jobs)) = &settings.checked
                    && let Err(error) = export::Job::check_sources(jobs)
                {
                    let mut settings = settings;
                    settings.changed(0.);
                    settings.checked = Some(Err(error));
                    self.export_settings = Some(settings);
                    return;
                }
                if let Some(Ok(mut jobs)) = settings.checked {
                    if let Some(index) = settings.editing {
                        self.queue
                            .replace(index, jobs.pop().expect("one validated output"));
                        return;
                    }
                    self.export_container = Some(format);
                    self.queue.add(jobs, wait);
                    self.advance_queue();
                }
            }
        }
    }

    fn dialog_active(&self) -> bool {
        self.projects.modal()
            || self.tools.settings
            || self.removal.is_some()
            || self.closing
            || self.rate_change.is_some()
            || self.queue.open
            || self.export_settings.is_some()
            || self.task.as_ref().is_some_and(|task| task.dialog)
    }

    /// Clears transient gesture state before applying the edit result to
    /// playback geometry and the rate display.
    pub fn edit_result(&mut self, result: Result<()>) {
        self.timeline.cancel();
        egui::DragAndDrop::clear_payload(&self.ctx);
        if result.is_ok() {
            self.session.status.clear();
        }
        self.session.changed(&self.preview.player, result);
    }

    fn add_selected(&mut self, index: usize) {
        let result = self
            .session
            .selected_source
            .as_ref()
            .ok_or("Select a source".to_owned())
            .and_then(|id| self.session.edit.insert(id, index));
        self.edit_result(result);
    }

    fn split(&mut self) {
        let result = self
            .session
            .at(self.session.position)
            .ok_or("No clip at the playhead".to_owned())
            .and_then(|(index, pts)| self.session.edit.split(index, pts));
        self.edit_result(result);
    }

    fn paste(&mut self) {
        let index = self
            .timeline
            .insertion(&self.session, self.session.position);
        let result = self.session.edit.paste(index);
        self.edit_result(result);
    }

    fn undo(&mut self, redo: bool) {
        if redo {
            self.session.edit.redo()
        } else {
            self.session.edit.undo()
        }
        self.edit_result(Ok(()));
    }

    fn copy(&mut self, cut: bool) {
        if cut {
            let result = self.session.edit.cut();
            self.edit_result(result);
        } else {
            self.session.status = self
                .session
                .edit
                .copy()
                .map_or_else(|e| e, |()| "Copied selection".into());
        }
    }

    /// Computes the exact proposal and presents duration/ratio changes
    /// before applying a rate that changes a populated timeline.
    fn rate(&mut self, rate: Option<Time>) {
        let result = (|| {
            let edit = &self.session.edit;
            let before = edit.sequence.rate(&edit.sources);
            let next = edit.prepare_rate(rate)?;
            let after = next.rate(&edit.sources);
            if let (Some(before), Some(after)) = (before, after)
                && before != after
                && !next.clips.is_empty()
            {
                let old = edit.sequence.spans(&edit.sources)?;
                let new = next.spans(&edit.sources)?;
                let summary = format!(
                    "{:.3} fps ({before}) to {:.3} fps ({after})\nTimeline duration {:.6} s to {:.6} s. Selected source frames stay the same. Markers keep their frame positions.",
                    before.seconds(),
                    after.seconds(),
                    old.last().unwrap().end.seconds(),
                    new.last().unwrap().end.seconds(),
                );
                let clips = next
                    .clips
                    .iter()
                    .zip(old.iter().zip(&new))
                    .enumerate()
                    .map(|(index, (clip, (old, new)))| {
                        format!(
                            "Clip {} ({})\n{:.3}× to {:.3}×    {:.6} s to {:.6} s",
                            index + 1,
                            filename(&edit.sources[&clip.source].path),
                            old.speed.seconds(),
                            new.speed.seconds(),
                            old.end.seconds() - old.start.seconds(),
                            new.end.seconds() - new.start.seconds(),
                        )
                    })
                    .collect();
                self.rate_change = Some(RateChange {
                    rate,
                    summary,
                    clips,
                });
                Ok(())
            } else {
                self.session.edit.set_rate(rate)
            }
        })();
        if self.rate_change.is_none() {
            self.edit_result(result);
        }
    }

    /// Apply through the normal edit transaction only on confirmation.
    fn confirm_rate(&mut self, ctx: &egui::Context) {
        let Some(change) = &self.rate_change else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("change-fps")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("Change timeline FPS?");
            ui.label(&change.summary);
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    for detail in &change.clips {
                        ui.separator();
                        ui.label(detail);
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                cancel = ui.button("Cancel").clicked();
                apply = ui.button("Change FPS").clicked();
            });
        });
        if apply {
            let result = self.session.edit.set_rate(change.rate);
            self.rate_change = None;
            self.edit_result(result);
        } else if cancel || modal.should_close() {
            self.rate_change = None;
        }
    }

    /// Dispatches clip shortcuts only outside modal/gesture ownership;
    /// focused text fields keep their native text clipboard semantics.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        self.dispatch_keys(ctx);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Save").clicked() {
                    ui.close();
                    self.save_project();
                }
                for (label, action) in [
                    ("Save As…", Dialog::SaveAs),
                    ("Import Media…", Dialog::Import),
                    ("Import Folder…", Dialog::Folder),
                    ("Find Missing Media…", Dialog::Find),
                    ("Open Project…", Dialog::Open),
                    ("Save Copy…", Dialog::SaveCopy),
                ] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.dialog(action);
                    }
                }
                self.project_menu(ui);
                ui.menu_button("Import order", |ui| {
                    ui.radio_value(&mut self.management.descending, false, "Filename A–Z");
                    ui.radio_value(&mut self.management.descending, true, "Filename Z–A");
                });
                if ui
                    .add_enabled(
                        self.can_export() && !self.busy(),
                        egui::Button::new("Export Video…"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.open_export_settings();
                }
                ui.separator();
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Export queue and reports…"))
                    .clicked()
                {
                    ui.close();
                    self.queue.open = true;
                }
                if ui.button("Exit").clicked() {
                    ui.close();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                self.history_menu(ui);
                if ui.button("Undo").clicked() {
                    self.undo(false);
                    ui.close();
                }
                if ui.button("Redo").clicked() {
                    self.undo(true);
                    ui.close();
                }
                ui.separator();
                if ui.button("Cut").clicked() {
                    self.copy(true);
                    ui.close();
                }
                if ui.button("Copy").clicked() {
                    self.copy(false);
                    ui.close();
                }
                if ui.button("Paste").clicked() {
                    self.paste();
                    ui.close();
                }
                if ui.button("Duplicate").clicked() {
                    self.duplicate();
                    ui.close();
                }
                ui.separator();
                for (label, open) in [
                    ("Inspect join…", &mut self.tools.inspect),
                    ("Keyboard shortcuts…", &mut self.tools.settings),
                ] {
                    if ui.button(label).clicked() {
                        *open = true;
                        ui.close();
                    }
                }
                if ui.button("Split at Playhead").clicked() {
                    self.split();
                    ui.close();
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut self.tools.markers, "Markers");
                ui.checkbox(&mut self.timeline.waveforms, "Audio waveforms");
                ui.checkbox(&mut self.timeline.animations, "Timeline animations");
                ui.checkbox(&mut self.timeline.thumbnails, "Timeline thumbnails");
            });
            ui.menu_button("Help", |ui| {
                if ui.button("About SpoolCut…").clicked() {
                    self.management.about = true;
                    ui.close();
                }
                if ui.button("System Information").clicked() {
                    self.info = true;
                    ui.close();
                }
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add(button("Open…"))
                .on_hover_text(self.tools.hint("Open"))
                .clicked()
            {
                self.dialog(Dialog::Open);
            }
            if ui
                .add(button("Save"))
                .on_hover_text(self.tools.hint("Save"))
                .clicked()
            {
                self.save_project();
            }
            if ui
                .add(button("Save As…"))
                .on_hover_text(self.tools.hint("Save as"))
                .clicked()
            {
                self.dialog(Dialog::SaveAs);
            }
            ui.separator();
            if ui
                .add(button("Undo"))
                .on_hover_text(self.tools.hint("Undo"))
                .clicked()
            {
                self.undo(false);
            }
            if ui
                .add(button("Redo"))
                .on_hover_text(self.tools.hint("Redo"))
                .clicked()
            {
                self.undo(true);
            }
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(self.can_export() && !self.busy(), button("Export…"))
                    .clicked()
                {
                    self.open_export_settings();
                }
                if ui
                    .add_enabled(
                        !self.busy(),
                        egui::Button::new(format!("Queue ({})", self.queue.count())),
                    )
                    .clicked()
                {
                    self.queue.open = true;
                }
            });
        });
    }

    fn bin(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Media Bin");
            if ui
                .add(button("Import…"))
                .on_hover_text(self.tools.hint("Import"))
                .clicked()
            {
                self.dialog(Dialog::Import);
            }
        });
        ui.separator();
        let mut selected = None;
        let mut append = false;
        let mut reveal = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 78.0).max(60.0))
            .show(ui, |ui| {
                // Numeric IDs preserve batch order beyond source-9.
                let mut rows: Vec<_> = self.session.edit.sources.iter().collect();
                rows.sort_by_key(|(id, _)| {
                    id.strip_prefix("source-")
                        .and_then(|s| s.parse::<u64>().ok())
                });
                for (id, source) in rows {
                    let (badge, reason) = self.compatibility(id);
                    let unavailable = source.missing() || source.changed();
                    let name = filename(&source.path);
                    let label = if source.changed() {
                        format!("{name}  [Changed]")
                    } else if unavailable {
                        format!("{name}  [Missing]")
                    } else {
                        name
                    };
                    let selected_item = self.session.bin_active
                        && self.session.selected_source.as_ref() == Some(id);
                    let response = bin_row(
                        ui,
                        &format!("{label} · {badge}"),
                        selected_item,
                        unavailable,
                    );
                    response.context_menu(|ui| {
                        if ui
                            .button(actions::removal_label(self.session.edit.instances(id)))
                            .clicked()
                        {
                            remove = Some(id.clone());
                            ui.close();
                        }
                        if ui.button("Reveal file location").clicked() {
                            reveal = Some(source.path.clone());
                            ui.close();
                        }
                    });
                    if response.clicked()
                        || response.secondary_clicked()
                        || response.double_clicked()
                    {
                        selected = Some(id.clone());
                        append = response.double_clicked();
                    }
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        response.dnd_set_drag_payload(BinDrag {
                            source: id.clone(),
                            widget: response.id,
                            label: label.trim_start().to_owned(),
                            width: response.rect.width(),
                        });
                    }
                    response.on_hover_text(format!("{}\n{reason}", source.path.display()));
                }
                if self.session.edit.sources.is_empty() {
                    ui.label("Drop video files here");
                }
            });
        if let Some(path) = reveal {
            self.start_task("Locating file…", false, move |_| {
                reveal::show(&path).map(Response::Message)
            });
        }
        if let Some(id) = remove {
            self.request_removal(id);
        }
        if let Some(id) = selected {
            self.session.bin_active = true;
            self.session.edit.select(None);
            self.session.selected_source = Some(id);
            if append {
                self.add_selected(self.session.edit.sequence.clips.len());
            } else if !self.session.playing
                && let Err(error) = self.session.preview_source(&self.preview.player)
            {
                self.session.status = error;
            }
        }
        if let Some(source) = self
            .session
            .selected_source
            .as_ref()
            .and_then(|id| self.session.edit.sources.get(id))
        {
            ui.separator();
            if !source.missing() && !source.changed() {
                if let Ok(media) = source.cached_media() {
                    ui.label(media.label());
                    if let Some(reason) = &media.preview_only {
                        ui.small(reason);
                    }
                }
                if ui.button("Add to Timeline").clicked() {
                    self.add_selected(self.session.edit.sequence.clips.len());
                }
            }
            if ui.button("Inspect compatibility…").clicked() {
                self.management.inspector = self.session.selected_source.clone();
            }
            if ui.button("Relink…").clicked()
                && let Some(id) = self.session.selected_source.clone()
            {
                self.dialog(Dialog::Relink(id));
            }
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui, frame: &mut Frame) {
        let size = egui::vec2(
            ui.available_width(),
            (ui.available_height() - 36.0).max(1.0),
        );
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        self.texture_rect = egui::Rect::NOTHING;
        ui.painter().rect_filled(rect, 3.0, egui::Color32::BLACK);
        match self.preview.draw(
            ui.ctx(),
            frame,
            rect,
            self.session.can_render(),
            self.session.keeps_picture(),
        ) {
            Ok(Some(id)) if self.session.has_frame => {
                // An ended timeline has no live render target. Fit the retained
                // picture inside the new bounds without stretching it.
                let picture = fit_texture(rect, self.preview.size);
                self.texture_rect = picture;
                ui.painter().image(
                    id,
                    picture,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            Err(error) => {
                self.session.status = error.clone();
                if self.validation.is_some() || self.startup {
                    self.finish(Err(error));
                }
            }
            _ => {}
        };
        if let Some(message) = self.session.timeline_problem() {
            ui.painter().with_clip_rect(rect).text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(15.0),
                egui::Color32::from_rgb(239, 183, 185),
            );
        }
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let playable = self.session.can_play();
            if ui
                .add_enabled(playable, egui::Button::new("Previous"))
                .on_hover_text(self.tools.hint("Previous keyframe"))
                .clicked()
            {
                self.session.jump(&self.preview.player, false);
            }
            let play = if self.session.playing || self.session.reversing() {
                "Pause"
            } else {
                "Play"
            };
            if ui
                .add_enabled(playable, egui::Button::new(play))
                .on_hover_text(self.tools.hint("Play / pause"))
                .clicked()
            {
                self.session.toggle(&self.preview.player);
            }
            if ui
                .add_enabled(playable, egui::Button::new("Next"))
                .on_hover_text(self.tools.hint("Next keyframe"))
                .clicked()
            {
                self.session.jump(&self.preview.player, true);
            }
            ui.separator();
            if self.session.shuttle_rate() != 0 {
                ui.monospace(format!("{}×", self.session.shuttle_rate()));
            }
            self.timeline.levels.meter(ui, &self.session);
            let (position, duration) = self.session.preview_clock();
            ui.monospace(format!("{} / {}", clock(position), clock(duration)));
        });
    }

    fn timeline_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Timeline");
            ui.separator();
            let duration = self.session.duration();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                self.timeline
                    .zoom(1.0 / 1.4, self.session.position, duration);
            }
            if ui.button("+").on_hover_text("Zoom in").clicked() {
                self.timeline.zoom(1.4, self.session.position, duration);
            }
            if ui.button("Fit").clicked() {
                self.timeline.fit();
            }
            if ui
                .add_enabled(self.can_export(), egui::Button::new("Split"))
                .on_hover_text(self.tools.hint("Split"))
                .clicked()
            {
                self.split();
            }
            ui.separator();
            ui.label("FPS");
            let edit = &self.session.edit;
            let current = edit.sequence.manual_rate;
            let mut choice = current;
            let label = current.map(fps_label).unwrap_or_else(|| {
                edit.sequence.rate(&edit.sources).map_or_else(
                    || "Automatic".into(),
                    |r| format!("Automatic ({})", fps_label(r)),
                )
            });
            ui.add_enabled_ui(!self.busy() && !self.session.missing_media, |ui| {
                egui::ComboBox::from_id_salt("timeline-fps")
                    .selected_text(label)
                    .width(145.)
                    .height(320.)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut choice, None, "Automatic");
                        for rate in rate_presets() {
                            ui.selectable_value(&mut choice, Some(rate), fps_label(rate));
                        }
                    });
            });
            if choice != current {
                self.rate(choice);
            }
            if let Some((start, end)) = self.session.selected_cut() {
                ui.separator();
                ui.label(format!(
                    "In {:.3} s   Out {:.3} s",
                    start.seconds(),
                    end.seconds()
                ));
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(error) = &self.projects.error {
                ui.colored_label(ui.visuals().warn_fg_color, "Recovery warning")
                    .on_hover_text(error);
            }
            if let Some(task) = &self.task {
                ui.spinner();
                if !task.dialog && ui.button("Cancel").clicked() {
                    task.cancel.store(true, Ordering::Relaxed);
                    self.session.status = "Cancelling operation…".into();
                }
            }
            let status = if self.session.status.is_empty() {
                format!(
                    "{} source(s) · {} clip(s)",
                    self.session.edit.sources.len(),
                    self.session.edit.sequence.clips.len()
                )
            } else {
                self.session.status.clone()
            };
            ui.add(egui::Label::new(&status).truncate().selectable(true))
                .on_hover_text(&status)
                .context_menu(|ui| {
                    if ui.button("Copy status message").clicked() {
                        ui.ctx().copy_text(status);
                        ui.close();
                    }
                });
        });
    }
}

impl eframe::App for Editor {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if !self.diagnostics {
            self.tools.save(storage);
            self.projects.save_recent(storage);
            storage.set_string("timeline_waveforms", self.timeline.waveforms.to_string());
            storage.set_string("markers_visible", self.tools.markers.to_string());
            storage.set_string("timeline_animations", self.timeline.animations.to_string());
            storage.set_string("timeline_thumbnails", self.timeline.thumbnails.to_string());
            if let Some(format) = self.export_container {
                storage.set_string("export_container", format.extension().to_owned());
            }
        }
    }

    // Poll work and source identity independently of painting; callbacks
    // schedule UI passes rather than performing editor mutations themselves.
    fn logic(&mut self, ctx: &egui::Context, _: &mut Frame) {
        self.complete_task();
        self.advance_queue();
        self.guard_close(ctx);
        self.autosave(ctx);
        #[cfg(target_os = "linux")]
        if let Some(result) = self
            .wayland_drop
            .as_mut()
            .map(|receiver| receiver.receive())
        {
            // winit reads the display socket. The auxiliary event queue
            // needs dispatch even when a drag generates no winit events.
            ctx.request_repaint_after(Duration::from_millis(125));
            match result {
                Ok(paths) if !self.dialog_active() => self.drop_paths(paths),
                Ok(_) => {}
                Err(error) => self.session.status = error,
            }
        }
        if !self.session.edit.sources.is_empty() {
            let now = Instant::now();
            if now >= self.next_source_check {
                let was_missing = self.session.missing_media;
                self.session.refresh_sources(&self.preview.player);
                self.next_source_check = now + SOURCE_CHECK_INTERVAL;
                if was_missing && !self.session.spans.is_empty() {
                    self.timeline.fit();
                }
            }
            ctx.request_repaint_after(self.next_source_check.saturating_duration_since(now));
        }
        if !self.projects.modal()
            && let Some(paths) = self.project_import.take()
        {
            self.import(paths);
        }
        self.session.tick(
            &self.preview.player,
            self.validation.as_ref().is_some_and(Validation::counters),
        );
        if self.session.reversing() {
            ctx.request_repaint_after(Duration::from_millis(8));
        }
        if self.session.playing {
            // Video repaint comes from the mpv callback. This low-frequency
            // clock also handles the interval between audio/video events.
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame) {
        let ctx = ui.ctx().clone();
        self.project_dialogs(&ctx);
        self.confirm_close(&ctx);
        self.shortcuts(&ctx);
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect::<Vec<_>>()
        });
        if !self.dialog_active() {
            self.drop_paths(dropped);
        }
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("timeline")
            .resizable(true)
            .default_size(225.0)
            .min_size(182.0)
            .max_size(370.0)
            .show(ui, |ui| {
                // Keep the chosen height even when there is no scrollbar.
                // Otherwise egui shrinks the panel by its unused footer each frame.
                ui.set_min_height(ui.available_height());
                self.timeline_controls(ui);
                let busy = self.busy();
                let editing = !self.dialog_active() && !self.info;
                self.timeline
                    .show(ui, &mut self.session, &self.preview.player, editing, busy);
            });
        egui::Panel::left("media-bin")
            .resizable(true)
            .default_size(278.0)
            .min_size(174.0)
            .max_size(460.0)
            .show(ui, |ui| {
                if self.tools.markers {
                    let collapsed = self.tools.collapsed;
                    egui::Panel::bottom(if collapsed {
                        "markers-header"
                    } else {
                        "markers"
                    })
                    .resizable(!collapsed)
                    .default_size(if collapsed { 32. } else { 160. })
                    .min_size(if collapsed { 32. } else { 65. })
                    .max_size(if collapsed {
                        32.
                    } else {
                        (ui.available_height() * 0.6).max(65.)
                    })
                    .show(ui, |ui| self.marker_panel(ui));
                }
                egui::ScrollArea::vertical()
                    .id_salt("bin-column")
                    .show(ui, |ui| self.bin(ui));
            });
        egui::CentralPanel::default().show(ui, |ui| self.preview_panel(ui, frame));
        self.management_windows(&ctx);
        self.productivity_windows(&ctx);
        self.confirm_removal(&ctx);
        self.confirm_rate(&ctx);
        self.show_export_settings(&ctx, frame);
        self.queue_window(&ctx, frame);

        if self.info {
            let revision = crate::system::build_revision().map_or_else(String::new, |revision| {
                format!("Build revision: {revision}\n")
            });
            let mut text = format!(
                "{TITLE} {}\n{revision}Window backend: {}\n{}\n{}\nlibmpv API {}\nVideo decoding: CPU (hwdec=no)\nFFmpeg: {}\nFFprobe: {}\nViewport: {:?} pixels at {:.2} pixels/point",
                env!("CARGO_PKG_VERSION"),
                self.backend,
                crate::system::describe(),
                self.preview.info,
                self.preview.player.version,
                process::tool("ffmpeg").display(),
                process::tool("ffprobe").display(),
                self.preview.size,
                ctx.pixels_per_point()
            );
            egui::Window::new("System Information")
                .open(&mut self.info)
                .resizable(true)
                .show(&ctx, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text.as_str())
                            .desired_width(520.0)
                            .font(egui::TextStyle::Monospace),
                    );
                    if ui.button("Copy Information").clicked() {
                        ctx.copy_text(std::mem::take(&mut text));
                    }
                });
        }
        if self.startup && self.outcome.borrow().is_none() {
            tracing::info!(
                startup_ms = self.initial.elapsed().as_millis(),
                "first_paint"
            );
            self.finish(Ok(()));
        }
        if let Some(mut validation) = self.validation.take() {
            if self.outcome.borrow().is_none() {
                match validation.tick(self, &ctx, frame.info().cpu_usage) {
                    Ok(false) => {}
                    Ok(true) => self.finish(Ok(())),
                    Err(error) => self.finish(Err(error)),
                }
            }
            self.validation = Some(validation);
        }
    }

    // Join thumbnail and media work before GL teardown; native dialogs
    // may remain blocked, so do not synchronously join a picker on exit.
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.projects.finish_write();
        if self.discard || !self.dirty() {
            self.projects.clear_snapshot();
        }
        self.timeline.shutdown();
        #[cfg(target_os = "linux")]
        drop(self.wayland_drop.take());
        if let Some(task) = self.task.take() {
            task.cancel.store(true, Ordering::Relaxed);
            if !task.dialog {
                let _ = task.worker.join();
            }
        }
        self.preview.shutdown(gl);
    }
}

fn inspect_source(path: &Path, cancel: &AtomicBool) -> Result<Source> {
    let path = std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let media = Arc::new(media::inspect(&path, cancel)?);
    Ok(Source::new(path, Some(media), None))
}

pub fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn clock(time: Time) -> String {
    let millis = time
        .checked_mul(Time::integer(1000))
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

/// Give all media states a shared text layout and a fixed selection gutter.
fn bin_row(
    ui: &mut egui::Ui,
    label: &str,
    selected_item: bool,
    unavailable: bool,
) -> egui::Response {
    // Reserve the badge gutter even without selection so wrapping
    // and hit bounds stay identical across selection changes.
    let width = ui.available_width();
    let galley = ui.painter().layout(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        ui.visuals().text_color(),
        (width - 29.).max(1.),
    );
    let response = ui.add(
        egui::Button::new("")
            .selected(selected_item && !unavailable)
            .frame(!unavailable)
            .min_size(egui::vec2(width, (galley.size().y + 8.).max(26.)))
            .sense(egui::Sense::click_and_drag()),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(response.rect) {
        let painter = ui.painter_at(response.rect);
        if unavailable {
            paint_missing(&painter, response.rect, selected_item);
        }
        painter.galley(
            response.rect.left_center() + egui::vec2(22., -galley.size().y / 2.),
            galley,
            ui.visuals().text_color(),
        );
    }
    if selected_item {
        crate::timeline::source_badge(
            ui.painter(),
            response.rect.left_center() + egui::vec2(11., 0.),
        );
        ui.painter().rect_stroke(
            response.rect,
            2.,
            egui::Stroke::new(2., egui::Color32::from_rgb(36, 188, 187)),
            egui::StrokeKind::Inside,
        );
    }

    response
}

#[test]
fn selection_preserves_wrapped_and_single_line_bin_geometry() {
    egui::__run_test_ui(|ui| {
        ui.set_width(174.);
        for missing in [false, true] {
            for (label, wrapped) in [
                ("clip.mp4", false),
                (
                    "a very long filename with several words that wrap across multiple lines.mp4",
                    true,
                ),
            ] {
                let plain = bin_row(ui, label, false, missing).rect;
                let selected = bin_row(ui, label, true, missing).rect;
                assert_eq!(plain.size(), selected.size());
                assert_eq!(plain.height() > 26., wrapped);
            }
        }
    });
}
