use crate::Editor;
use crate::mpv::{Player, SoftwareFrame};
#[cfg(feature = "opengl")]
use slint::Image;
use slint::{ComponentHandle, Weak};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[cfg(feature = "opengl")]
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoMode {
    Auto,
    OpenGl,
    Software,
}

pub enum Presentation {
    Pending,
    Software(SoftwareFrame),
    #[cfg(feature = "opengl")]
    OpenGl(Box<gl::Output>),
    Failed,
}

pub struct Preview {
    pub player: Player,
    mode: VideoMode,
    output: Presentation,
    pub graphics: String,
    pub frames: u64,
    last_size: (u32, u32),
    refresh: bool,
    dirty: Arc<AtomicBool>,
    #[cfg(feature = "opengl")]
    redraw: RedrawRetry,
}

impl Preview {
    pub fn attach(
        ui: &Editor,
        mode: VideoMode,
        mute: bool,
        gui_software: bool,
    ) -> Result<Rc<RefCell<Self>>, String> {
        let preview = Rc::new(RefCell::new(Self {
            player: Player::new(mute)?,
            mode,
            output: Presentation::Pending,
            graphics: "Waiting for graphics setup".into(),
            last_size: (0, 0),
            refresh: true,
            dirty: Arc::new(AtomicBool::new(true)),
            frames: 0,
            #[cfg(feature = "opengl")]
            redraw: RedrawRetry::default(),
        }));
        if gui_software || !cfg!(feature = "opengl") {
            preview.borrow_mut().software(ui, "Slint software GUI");
        } else {
            #[cfg(feature = "opengl")]
            {
                let state = preview.clone();
                let window = ui.as_weak();
                if let Err(error) = ui.window().set_rendering_notifier(
                    move |phase, api: &slint::GraphicsAPI<'_>| {
                        let mut state = state.borrow_mut();
                        if matches!(phase, slint::RenderingState::RenderingTeardown) {
                            if let Some(ui) = window.upgrade() {
                                ui.set_frame(Image::default());
                            }
                            state.refresh = true;
                            state.redraw.next = None;
                            if let Presentation::OpenGl(mut output) =
                                std::mem::replace(&mut state.output, Presentation::Pending)
                            {
                                state.player.free_render();
                                output.clear();
                            } else {
                                state.player.free_render();
                            }
                        } else if let Some(ui) = window.upgrade() {
                            state.gl_notify(&ui, phase, api);
                        }
                    },
                ) {
                    preview
                        .borrow_mut()
                        .software(ui, &format!("Graphics notifier unavailable: {error}"));
                }
            }
        }
        Ok(preview)
    }

    fn callback(state: Weak<Editor>, dirty: Arc<AtomicBool>) -> impl Fn() + Send + Sync + 'static {
        let pending = Arc::new(AtomicBool::new(false));
        // Weak upgrades only on the UI thread. The worker can notify cheaply
        // even if Slint is busy resizing or rendering.
        move || {
            #[cfg(feature = "diagnostics")]
            crate::diagnostics::RENDER_CALLBACKS.fetch_add(1, Ordering::Relaxed);
            dirty.store(true, Ordering::Release);
            if !pending.swap(true, Ordering::AcqRel) {
                let pending = pending.clone();
                let reset = pending.clone();
                if state
                    .upgrade_in_event_loop(move |ui| {
                        #[cfg(feature = "diagnostics")]
                        crate::diagnostics::count("render_callback_ui_dispatch", 0);
                        pending.store(false, Ordering::Release);
                        ui.invoke_preview_update();
                    })
                    .is_err()
                {
                    reset.store(false, Ordering::Release);
                }
            }
        }
    }

    fn software(&mut self, ui: &Editor, context: &str) {
        if self.mode == VideoMode::OpenGl {
            self.fail(ui, format!("Forced OpenGL video unavailable: {context}"));
            return;
        }
        match self
            .player
            .init_software(Self::callback(ui.as_weak(), self.dirty.clone()))
        {
            Ok(()) => {
                self.output = Presentation::Software(SoftwareFrame::default());
                self.graphics = format!("{context} | libmpv software video");
                ui.set_renderer(self.graphics.clone().into());
            }
            Err(error) => self.fail(ui, error),
        }
    }

    fn fail(&mut self, ui: &Editor, error: String) {
        self.output = Presentation::Failed;
        self.graphics = error;
        ui.set_renderer(self.graphics.clone().into());
    }

    pub fn ready(&self) -> bool {
        !matches!(self.output, Presentation::Pending | Presentation::Failed)
    }

    pub fn failed(&self) -> bool {
        matches!(self.output, Presentation::Failed)
    }

    pub fn resize(&mut self, ui: &Editor) {
        self.refresh |= Self::size(ui) != self.last_size;
    }

    fn size(ui: &Editor) -> (u32, u32) {
        let scale = ui.window().scale_factor();
        let width = (ui.get_preview_width() * scale).max(32.0);
        let height = (ui.get_preview_height() * scale).max(32.0);
        let factor = (1280.0 / width).min(720.0 / height).min(1.0);
        (
            (width * factor).round() as u32,
            (height * factor).round() as u32,
        )
    }

    pub fn update(&mut self, ui: &Editor) {
        if let Presentation::Software(frame) = &mut self.output {
            let size = Self::size(ui);
            let changed = self.dirty.swap(false, Ordering::AcqRel) && self.player.update_renderer();
            if changed || self.refresh || size != self.last_size {
                let result = frame.draw(&self.player, size.0, size.1);
                self.last_size = size;
                self.refresh = false;
                match result {
                    Ok(image) => {
                        ui.set_frame(image);
                        self.frames += 1;
                    }
                    Err(error) => ui.set_status(error.into()),
                }
            }
        }
        #[cfg(feature = "opengl")]
        if self.gl_pending() && !self.redraw.occluded {
            self.redraw.arm(Instant::now());
            #[cfg(feature = "diagnostics")]
            crate::diagnostics::count("preview_redraw_request", 0);
            ui.window().request_redraw();
        }
    }

    #[cfg(feature = "opengl")]
    fn gl_pending(&self) -> bool {
        matches!(self.output, Presentation::OpenGl(_))
            && (self.refresh || self.dirty.load(Ordering::Acquire))
    }

    #[cfg(feature = "opengl")]
    pub fn retry_redraw(&mut self, ui: &Editor) {
        use slint::winit_030::WinitWindowAccessor;
        if self.redraw.due(Instant::now(), self.gl_pending()) && ui.window().is_visible() {
            // Slint coalesces subsequent requests until draw() clears its
            // pending bit. Reissue at the Winit boundary if a frame is still
            // outstanding. Winit still honors the compositor frame callback.
            let _ = ui.window().with_winit_window(|window| {
                if !window.is_minimized().unwrap_or(false) {
                    #[cfg(feature = "diagnostics")]
                    crate::diagnostics::count("native_redraw_retry", 0);
                    window.request_redraw();
                }
            });
        }
    }

    #[cfg(feature = "opengl")]
    pub fn set_occluded(&mut self, value: bool) {
        self.redraw.occluded = value;
        self.redraw.next = None;
    }

    #[cfg(feature = "opengl")]
    fn gl_notify(
        &mut self,
        ui: &Editor,
        phase: slint::RenderingState,
        api: &slint::GraphicsAPI<'_>,
    ) {
        match phase {
            slint::RenderingState::RenderingSetup => {
                if self.mode == VideoMode::Software {
                    let description = gl::driver(api).unwrap_or_else(|e| e);
                    self.software(ui, &format!("Slint FemtoVG OpenGL ({description})"));
                } else {
                    match gl::Output::new(
                        api,
                        &mut self.player,
                        Self::callback(ui.as_weak(), self.dirty.clone()),
                    ) {
                        Ok((output, driver)) => {
                            self.output = Presentation::OpenGl(Box::new(output));
                            self.graphics =
                                format!("Slint FemtoVG OpenGL ({driver}) | libmpv OpenGL video");
                            ui.set_renderer(self.graphics.clone().into());
                        }
                        Err(error) => self.software(
                            ui,
                            &format!("Slint FemtoVG | OpenGL video initialization failed: {error}"),
                        ),
                    }
                }
            }
            slint::RenderingState::BeforeRendering => {
                #[cfg(feature = "diagnostics")]
                crate::diagnostics::count("femtovg_before_rendering", 0);
                if let Presentation::OpenGl(output) = &mut self.output {
                    self.redraw.next = None;
                    let size = Self::size(ui);
                    let changed =
                        self.dirty.swap(false, Ordering::AcqRel) && self.player.update_renderer();
                    if changed || self.refresh || size != self.last_size {
                        match output.draw(&self.player, size) {
                            Ok(image) => {
                                if let Some(image) = image {
                                    ui.set_frame(image);
                                }
                                self.last_size = size;
                                self.refresh = false;
                                self.frames += 1;
                            }
                            Err(error) => {
                                ui.set_frame(Image::default());
                                self.player.free_render();
                                if let Presentation::OpenGl(output) = &mut self.output {
                                    output.clear();
                                }
                                self.software(
                                    ui,
                                    &format!(
                                        "Slint FemtoVG | OpenGL video presentation failed: {error}"
                                    ),
                                );
                                self.refresh = true;
                                if self.ready() {
                                    self.update(ui);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(feature = "opengl")]
#[derive(Default)]
struct RedrawRetry {
    next: Option<Instant>,
    occluded: bool,
}

#[cfg(feature = "opengl")]
impl RedrawRetry {
    const INTERVAL: Duration = Duration::from_millis(125);

    fn arm(&mut self, now: Instant) {
        self.next.get_or_insert(now + Self::INTERVAL);
    }

    fn due(&mut self, now: Instant, pending: bool) -> bool {
        if self.occluded || !pending {
            self.next = None;
            return false;
        }
        self.arm(now);
        if self.next.is_some_and(|next| now >= next) {
            self.next = Some(now + Self::INTERVAL);
            return true;
        }
        false
    }
}

#[cfg(all(test, feature = "opengl"))]
mod tests {
    use super::*;

    #[test]
    fn redraw_retry_waits_for_an_unconsumed_visible_update() {
        let start = Instant::now();
        let interval = RedrawRetry::INTERVAL;
        let mut state = RedrawRetry::default();
        assert!(!state.due(start, false));
        state.arm(start);
        state.arm(start + interval / 2);
        assert!(!state.due(start + interval / 2, true));
        assert!(state.due(start + interval, true));
        assert!(!state.due(start + interval, true));
        state.occluded = true;
        assert!(!state.due(start + interval * 2, true));
        state.occluded = false;
        assert!(!state.due(start + interval * 3, true));
        assert!(!state.due(start + interval * 4, false));
        assert_eq!(state.next, None);
    }
}

#[cfg(feature = "opengl")]
mod gl {
    //! All GL calls run inside Slint's notifier with its own context current.
    //! Each Image borrows its texture. Keep the same name through resize and
    //! release it only at teardown, after removing the UI image.
    use super::*;
    use glow::HasContext;

    pub struct Output {
        context: glow::Context,
        target: Option<(glow::NativeFramebuffer, glow::NativeTexture)>,
        size: (u32, u32),
    }

    fn context(api: &slint::GraphicsAPI<'_>) -> Result<glow::Context, String> {
        let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            return Err("Slint did not expose a native OpenGL context".into());
        };
        Ok(unsafe { glow::Context::from_loader_function_cstr(*get_proc_address) })
    }

    pub fn driver(api: &slint::GraphicsAPI<'_>) -> Result<String, String> {
        Ok(description(&context(api)?))
    }

    fn description(gl: &glow::Context) -> String {
        unsafe {
            format!(
                "{} / {}",
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION)
            )
        }
    }

    impl Output {
        pub fn new(
            api: &slint::GraphicsAPI<'_>,
            player: &mut Player,
            cb: impl Fn() + Send + Sync + 'static,
        ) -> Result<(Self, String), String> {
            let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                return Err("Slint did not expose a native OpenGL context".into());
            };
            let context = context(api)?;
            let driver = description(&context);
            player.init_gl(*get_proc_address, cb)?;
            Ok((
                Self {
                    context,
                    target: None,
                    size: (0, 0),
                },
                driver,
            ))
        }

        pub fn draw(&mut self, player: &Player, size: (u32, u32)) -> Result<Option<Image>, String> {
            let gl = &self.context;
            // FemtoVG's pending draw commands start after the notifier.
            unsafe {
                let (fbo, texture) = if let Some(target) = self.target {
                    target
                } else {
                    let fbo = gl.create_framebuffer()?;
                    let texture = gl
                        .create_texture()
                        .inspect_err(|_| gl.delete_framebuffer(fbo))?;
                    self.target = Some((fbo, texture));
                    (fbo, texture)
                };
                let mut viewport = [0; 4];
                let mut scissor = [0; 4];
                gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
                gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
                let previous = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
                let resized = self.size != size;
                if resized {
                    #[cfg(feature = "diagnostics")]
                    crate::diagnostics::count(
                        "gl_texture_storage",
                        size.0 as usize * size.1 as usize * 4,
                    );
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        size.0 as i32,
                        size.1 as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(None),
                    );
                    for (name, value) in [
                        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                    ] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                    }
                    gl.bind_texture(glow::TEXTURE_2D, None);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                    gl.framebuffer_texture_2d(
                        glow::FRAMEBUFFER,
                        glow::COLOR_ATTACHMENT0,
                        glow::TEXTURE_2D,
                        Some(texture),
                        0,
                    );
                    let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, previous);
                    if status != glow::FRAMEBUFFER_COMPLETE {
                        return Err(format!("Incomplete preview framebuffer: {status:#x}"));
                    }
                }
                gl.disable(glow::SCISSOR_TEST);
                gl.color_mask(true, true, true, true);
                let result = player.draw_gl(fbo.0.get(), size.0, size.1);
                gl.bind_framebuffer(glow::FRAMEBUFFER, previous);
                gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
                gl.scissor(scissor[0], scissor[1], scissor[2], scissor[3]);
                result?;
                self.size = size;
                Ok(resized.then(|| {
                    slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                        texture.0,
                        size.into(),
                    )
                    .origin(slint::BorrowedOpenGLTextureOrigin::TopLeft)
                    .build()
                }))
            }
        }

        pub fn clear(&mut self) {
            if let Some((fbo, texture)) = self.target.take() {
                unsafe {
                    self.context.delete_framebuffer(fbo);
                    self.context.delete_texture(texture);
                }
            }
        }
    }
}
