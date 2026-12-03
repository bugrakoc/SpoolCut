//! Thin bindings to the mpv client and render API. All calls and GL resources
//! belong to the UI thread. The update callback only queues a notification.
//! The library outlives both handles. Drop unregisters the callback before
//! freeing its userdata, then frees the renderer before terminating the client.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null_mut};

type Handle = c_void;
type Render = c_void;
type Callback = extern "C" fn(*mut c_void);
type Notification = Box<dyn Fn() + Send + Sync>;

extern "C" fn notify(data: *mut c_void) {
    // Registration owns the box until libmpv has stopped calling it.
    let callback = unsafe { &*data.cast::<Notification>() };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
}

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

impl Param {
    fn value<T>(kind: c_int, value: &mut T) -> Self {
        Self {
            kind,
            data: std::ptr::from_mut(value).cast(),
        }
    }

    fn string(kind: c_int, value: &CStr) -> Self {
        Self {
            kind,
            data: value.as_ptr().cast_mut().cast(),
        }
    }

    const END: Self = Self {
        kind: 0,
        data: null_mut(),
    };
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *const c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
    entry: i64,
}

#[repr(C)]
struct PropertyEvent {
    _name: *const c_char,
    format: c_int,
    data: *const c_void,
}

const CLOCK_PROPERTY: u64 = 2;
const EOF_PROPERTY: u64 = 3;

struct Api {
    _library: Library,
    version: unsafe extern "C" fn() -> std::ffi::c_ulong,
    create: unsafe extern "C" fn() -> *mut Handle,
    init: unsafe extern "C" fn(*mut Handle) -> c_int,
    destroy: unsafe extern "C" fn(*mut Handle),
    option: unsafe extern "C" fn(*mut Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(*mut Handle, u64, *const *const c_char) -> c_int,
    property: unsafe extern "C" fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int,
    property_async:
        unsafe extern "C" fn(*mut Handle, u64, *const c_char, c_int, *mut c_void) -> c_int,
    observe: unsafe extern "C" fn(*mut Handle, u64, *const c_char, c_int) -> c_int,
    wakeup: unsafe extern "C" fn(*mut Handle, Option<Callback>, *mut c_void),
    wait: unsafe extern "C" fn(*mut Handle, f64) -> *const Event,
    error: unsafe extern "C" fn(c_int) -> *const c_char,
    render_create: unsafe extern "C" fn(*mut *mut Render, *mut Handle, *mut Param) -> c_int,
    render_free: unsafe extern "C" fn(*mut Render),
    render_callback: unsafe extern "C" fn(*mut Render, Option<Callback>, *mut c_void),
    render_update: unsafe extern "C" fn(*mut Render) -> u64,
    render: unsafe extern "C" fn(*mut Render, *mut Param) -> c_int,
}

impl Api {
    fn load(path: &Path) -> Result<Self, String> {
        // The caller chooses a trusted absolute override or the adjacent/system
        // libmpv. Symbols below use the ABI in mpv 2.x client.h and render.h.
        #[cfg(windows)]
        let library = {
            use libloading::os::windows::{
                LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
                Library as WinLibrary,
            };
            // Load adjacent dependencies of the absolute, trusted libmpv path.
            // The Mesa process and the packaged media tools use sibling folders.
            unsafe {
                WinLibrary::load_with_flags(
                    path,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            }
            .map(Library::from)
        };
        #[cfg(not(windows))]
        let library = unsafe { Library::new(path) };
        let library = library.map_err(|e| format!("{}: {e}", path.display()))?;
        macro_rules! symbol {
            ($name:literal) => {
                unsafe {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| e.to_string())?
                }
            };
        }
        Ok(Self {
            version: symbol!("mpv_client_api_version"),
            create: symbol!("mpv_create"),
            init: symbol!("mpv_initialize"),
            destroy: symbol!("mpv_terminate_destroy"),
            option: symbol!("mpv_set_option_string"),
            command: symbol!("mpv_command_async"),
            property: symbol!("mpv_get_property"),
            property_async: symbol!("mpv_set_property_async"),
            observe: symbol!("mpv_observe_property"),
            wakeup: symbol!("mpv_set_wakeup_callback"),
            wait: symbol!("mpv_wait_event"),
            error: symbol!("mpv_error_string"),
            render_create: symbol!("mpv_render_context_create"),
            render_free: symbol!("mpv_render_context_free"),
            render_callback: symbol!("mpv_render_context_set_update_callback"),
            render_update: symbol!("mpv_render_context_update"),
            render: symbol!("mpv_render_context_render"),
            _library: library,
        })
    }

    fn check(&self, code: c_int) -> Result<(), String> {
        if code >= 0 {
            return Ok(());
        }
        // mpv_error_string returns a static, NUL-terminated message.
        let message = unsafe { CStr::from_ptr((self.error)(code)) };
        Err(format!("libmpv: {}", message.to_string_lossy()))
    }
}

pub enum Notice {
    Started(i64),
    Loaded,
    Restarted,
    End(i64),
    Clock(f64),
    Eof,
    LoadError(String),
    Error(String),
}

pub struct Player {
    api: Api,
    handle: NonNull<Handle>,
    render: Option<NonNull<Render>>,
    render_notify: Option<Box<Notification>>,
    event_notify: Option<Box<Notification>>,
    pub version: String,
}

/// The dynamic library and immutable entry points can be loaded while eframe
/// creates the window. The mpv client and render handles stay on the UI thread.
pub struct PlayerLibrary {
    api: Api,
    version: String,
}

fn library_location() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("SPOOLCUT_EGUI_MPV") {
        return PathBuf::from(path)
            .canonicalize()
            .map_err(|e| e.to_string());
    }
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else {
        &["libmpv.so.2"]
    };
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let parent = executable.parent().ok_or("Missing executable directory")?;
    for name in names {
        for candidate in [
            parent.join(name),
            parent.join("../lib").join(name),
            parent.join("../bin").join(name),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if cfg!(windows) {
        return Err("Place libmpv-2.dll alongside the prototype or set SPOOLCUT_EGUI_MPV".into());
    }
    Ok(PathBuf::from(names[0]))
}

impl PlayerLibrary {
    pub fn load() -> Result<Self, String> {
        let path = library_location()?;
        let api = Api::load(&path)?;
        let version = unsafe { (api.version)() };
        if version >> 16 != 2 || version & 65535 < 3 {
            return Err(format!(
                "libmpv API 2.3+ required, found {}.{}",
                version >> 16,
                version & 65535
            ));
        }
        Ok(Self {
            api,
            version: format!("{}.{} ({})", version >> 16, version & 65535, path.display()),
        })
    }

    pub fn create(self, mute: bool, fast: bool) -> Result<Player, String> {
        // Player owns the non-null handle even if an option fails.
        let handle = NonNull::new(unsafe { (self.api.create)() }).ok_or("mpv_create failed")?;
        let player = Player {
            api: self.api,
            handle,
            render: None,
            render_notify: None,
            event_notify: None,
            version: self.version,
        };
        if fast {
            player.api.check(unsafe {
                (player.api.option)(handle.as_ptr(), c"profile".as_ptr(), c"fast".as_ptr())
            })?;
        }
        for (name, value) in [
            (c"vo", c"libmpv"),
            (c"hwdec", c"no"),
            (c"idle", c"yes"),
            (c"pause", c"yes"),
            (c"terminal", c"no"),
            (c"config", c"no"),
            (c"load-scripts", c"no"),
            (c"ytdl", c"no"),
            (c"autoload-files", c"no"),
            (c"sub-auto", c"no"),
            (c"audio-file-auto", c"no"),
            (c"video-timing-offset", c"0"),
            (c"keep-open", c"no"),
            (c"demuxer", c"lavf"),
            (c"demuxer-lavf-o", c"protocol_whitelist=file"),
            (c"hr-seek", c"yes"),
            (c"hr-seek-framedrop", c"no"),
            (c"mute", if mute { c"yes" } else { c"no" }),
        ] {
            player.api.check(unsafe {
                (player.api.option)(handle.as_ptr(), name.as_ptr(), value.as_ptr())
            })?;
        }
        // Smoke tests exercise decoding and the audio clock on hosted
        // workers that have no playback device.
        if mute {
            player.api.check(unsafe {
                (player.api.option)(handle.as_ptr(), c"ao".as_ptr(), c"null".as_ptr())
            })?;
        }
        player
            .api
            .check(unsafe { (player.api.init)(handle.as_ptr()) })?;
        for (id, name, format) in [
            (CLOCK_PROPERTY, c"time-pos", 5),
            (EOF_PROPERTY, c"eof-reached", 3),
        ] {
            player.api.check(unsafe {
                (player.api.observe)(handle.as_ptr(), id, name.as_ptr(), format)
            })?;
        }
        Ok(player)
    }
}

impl Player {
    fn init_render(
        &mut self,
        params: &mut [Param],
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        if self.render.is_some() {
            return Err("Preview renderer already initialized".into());
        }
        let mut context = null_mut();
        // A terminated parameter array is borrowed for the duration of this call.
        self.api.check(unsafe {
            (self.api.render_create)(&mut context, self.handle.as_ptr(), params.as_mut_ptr())
        })?;
        let context = NonNull::new(context).ok_or("libmpv did not create a renderer")?;
        let mut callback: Box<Notification> = Box::new(Box::new(notify));
        unsafe {
            (self.api.render_callback)(
                context.as_ptr(),
                Some(crate::mpv::notify),
                std::ptr::from_mut(callback.as_mut()).cast(),
            )
        };
        self.render = Some(context);
        self.render_notify = Some(callback);
        Ok(())
    }

    pub fn init_software(
        &mut self,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        self.init_render(&mut [Param::string(1, c"sw"), Param::END], notify)
    }

    #[cfg(feature = "opengl")]
    pub fn init_gl(
        &mut self,
        resolver: &dyn Fn(&CStr) -> *const c_void,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        #[repr(C)]
        struct GlInit {
            lookup: extern "C" fn(*mut c_void, *const c_char) -> *const c_void,
            ctx: *mut c_void,
        }
        extern "C" fn lookup(ctx: *mut c_void, name: *const c_char) -> *const c_void {
            // libmpv resolves entry points synchronously during render creation.
            let resolver = unsafe { &*ctx.cast::<&dyn Fn(&CStr) -> *const c_void>() };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                resolver(unsafe { CStr::from_ptr(name) })
            }))
            .unwrap_or(std::ptr::null())
        }
        let mut resolver = resolver;
        let mut params = GlInit {
            lookup,
            ctx: std::ptr::from_mut(&mut resolver).cast(),
        };
        self.init_render(
            &mut [
                Param::string(1, c"opengl"),
                Param::value(2, &mut params),
                Param::END,
            ],
            notify,
        )
    }

    pub fn free_render(&mut self) {
        if let Some(context) = self.render.take() {
            // For GL the caller must have the original context current.
            unsafe {
                (self.api.render_callback)(context.as_ptr(), None, null_mut());
                (self.api.render_free)(context.as_ptr());
            }
            self.render_notify = None;
        }
    }

    pub fn set_wakeup(&mut self, callback: impl Fn() + Send + Sync + 'static) {
        let mut callback: Box<Notification> = Box::new(Box::new(callback));
        unsafe {
            (self.api.wakeup)(
                self.handle.as_ptr(),
                Some(notify),
                std::ptr::from_mut(callback.as_mut()).cast(),
            )
        };
        self.event_notify = Some(callback);
    }

    pub fn update_renderer(&self) -> bool {
        self.render
            .is_some_and(|context| unsafe { (self.api.render_update)(context.as_ptr()) & 1 != 0 })
    }

    fn draw(&self, params: &mut [Param]) -> Result<(), String> {
        let context = self.render.ok_or("Preview renderer is unavailable")?;
        self.api
            .check(unsafe { (self.api.render)(context.as_ptr(), params.as_mut_ptr()) })
    }

    #[cfg(feature = "opengl")]
    pub fn draw_gl(&self, fbo: u32, width: u32, height: u32) -> Result<(), String> {
        #[repr(C)]
        struct Fbo {
            id: c_int,
            width: c_int,
            height: c_int,
            format: c_int,
        }
        let mut fbo = Fbo {
            id: fbo as c_int,
            width: width as c_int,
            height: height as c_int,
            format: eframe::glow::RGBA8 as c_int,
        };
        let mut no_block = 0;
        self.draw(&mut [
            Param::value(3, &mut fbo),
            Param::value(12, &mut no_block),
            Param::END,
        ])
    }

    pub fn command(&self, arguments: &[&str]) -> Result<(), String> {
        self.command_with_id(0, arguments)
    }

    fn command_with_id(&self, id: u64, arguments: &[&str]) -> Result<(), String> {
        let strings = arguments
            .iter()
            .map(|arg| CString::new(*arg))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut args: Vec<_> = strings.iter().map(|arg| arg.as_ptr()).collect();
        args.push(std::ptr::null());
        // The asynchronous client command copies arguments before returning.
        self.api
            .check(unsafe { (self.api.command)(self.handle.as_ptr(), id, args.as_ptr()) })
    }

    pub fn load(
        &self,
        path: &Path,
        start: f64,
        end: Option<f64>,
        speed: f64,
        paused: bool,
    ) -> Result<(), String> {
        let format = crate::process::media_format(path)?;
        let path = crate::process::local_input(path)?;
        let mut options = format!(
            "demuxer-lavf-format={format},start={start:.9},speed={speed:.12},pause={}",
            if paused { "yes" } else { "no" }
        );
        if let Some(end) = end {
            options.push_str(&format!(",end={end:.9}"));
        } else {
            // Source preview retains its decoder and image at EOF. Timeline
            // loads still emit end-file events to advance to the next cut.
            options.push_str(",keep-open=yes");
        }
        self.command_with_id(1, &["loadfile", &path, "replace", "-1", &options])
    }

    pub fn seek(&self, time: f64) -> Result<(), String> {
        self.command(&["seek", &format!("{time:.9}"), "absolute+exact"])
    }

    pub fn pause(&self, paused: bool) -> Result<(), String> {
        let mut flag: c_int = paused.into();
        self.api.check(unsafe {
            (self.api.property_async)(
                self.handle.as_ptr(),
                0,
                c"pause".as_ptr(),
                3,
                std::ptr::from_mut(&mut flag).cast(),
            )
        })
    }

    pub fn number(&self, name: &CStr) -> Option<f64> {
        let mut value = 0.0;
        self.api
            .check(unsafe {
                (self.api.property)(
                    self.handle.as_ptr(),
                    name.as_ptr(),
                    5,
                    std::ptr::from_mut(&mut value).cast(),
                )
            })
            .ok()?;
        Some(value)
    }

    pub fn next_event(&self) -> Option<Notice> {
        loop {
            // The event and data are owned by mpv until the next wait call.
            let event = unsafe { &*(self.api.wait)(self.handle.as_ptr(), 0.0) };
            let notice = match event.id {
                0 => return None,
                5 if event.reply == 1 && event.error < 0 => {
                    Notice::LoadError(self.api.check(event.error).unwrap_err())
                }
                4 | 5 if event.error < 0 => Notice::Error(self.api.check(event.error).unwrap_err()),
                6 if !event.data.is_null() => Notice::Started(unsafe { *event.data.cast::<i64>() }),
                7 if !event.data.is_null() => {
                    let end = unsafe { &*event.data.cast::<EndFile>() };
                    match end.reason {
                        0 => Notice::End(end.entry),
                        4 => Notice::LoadError(
                            self.api
                                .check(end.error)
                                .err()
                                .unwrap_or_else(|| "Playback failed".into()),
                        ),
                        _ => continue,
                    }
                }
                8 => Notice::Loaded,
                21 => Notice::Restarted,
                22 if !event.data.is_null() => {
                    let property = unsafe { &*event.data.cast::<PropertyEvent>() };
                    if property.data.is_null() {
                        continue;
                    }
                    match (event.reply, property.format) {
                        (CLOCK_PROPERTY, 5) => {
                            Notice::Clock(unsafe { *property.data.cast::<f64>() })
                        }
                        (EOF_PROPERTY, 3) if unsafe { *property.data.cast::<c_int>() != 0 } => {
                            Notice::Eof
                        }
                        _ => continue,
                    }
                }
                _ => continue,
            };
            return Some(notice);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.free_render();
        unsafe {
            (self.api.wakeup)(self.handle.as_ptr(), None, null_mut());
            (self.api.destroy)(self.handle.as_ptr());
        }
        self.event_notify = None;
    }
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct AlignedRow {
    _bytes: [u8; 64],
}

#[derive(Default)]
pub struct SoftwareFrame {
    storage: Vec<AlignedRow>,
}

pub struct SoftwarePixels<'a> {
    pub bytes: &'a [u8],
    pub stride: usize,
}

impl SoftwareFrame {
    pub fn capacity_bytes(&self) -> usize {
        self.storage.capacity() * std::mem::size_of::<AlignedRow>()
    }

    pub fn draw(
        &mut self,
        player: &Player,
        width: u32,
        height: u32,
    ) -> Result<SoftwarePixels<'_>, String> {
        if !(1..=1920).contains(&width) || !(1..=1080).contains(&height) {
            return Err("Software preview size outside 1920 × 1080 limit".into());
        }
        let stride = (width as usize * 4).next_multiple_of(64);
        let len = stride * height as usize;
        self.storage
            .resize(len / 64, AlignedRow { _bytes: [0; 64] });
        // Release a much larger obsolete target after a window restore.
        if self.storage.capacity() > 2 * self.storage.len() {
            self.storage.shrink_to_fit();
        }
        let pointer = self.storage.as_mut_ptr().cast::<u8>();
        let mut dimensions = [width as c_int, height as c_int];
        let mut stride = stride;
        let mut no_block = 0;
        player.draw(&mut [
            Param::value(17, &mut dimensions),
            Param::string(18, c"rgb0"),
            Param::value(19, &mut stride),
            Param {
                kind: 20,
                data: pointer.cast(),
            },
            Param::value(12, &mut no_block),
            Param::END,
        ])?;
        // All blocks are contiguous, initialized and sized to the padded stride.
        let bytes = unsafe { std::slice::from_raw_parts(self.storage.as_ptr().cast::<u8>(), len) };
        Ok(SoftwarePixels { bytes, stride })
    }
}
