//! Root viewport only. eframe 0.38 makes its context current before App::ui
//! and keeps it current until on_exit. No GL or mpv calls run in callbacks.
//! eframe owns the registered texture. Preview owns its framebuffer and
//! releases it and the mpv render context in on_exit before painter teardown.

use eframe::{Frame, egui, glow};
use glow::HasContext;
use spoolcut::mpv::{Player, PlayerLibrary, SoftwareFrame, SoftwarePixels};
use std::time::{Duration, Instant};

/// Requested video rendering policy, distinct from the window's GL backend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Auto,
    OpenGl,
    Software,
}

/// Couples the UI-thread mpv client with the selected texture upload path.
pub struct Preview {
    pub player: Player,
    pub info: String,
    pub frames: u64,
    pub size: [u32; 2],
    #[cfg(feature = "opengl")]
    mode: Mode,
    output: Output,
    force_draw: bool,
    pub profile: Option<RenderProfile>,
}

/// Benchmark counters separating video rendering and pixel upload.
#[derive(Debug, Default)]
pub struct RenderProfile {
    render: Duration,
    upload: Duration,
    upload_bytes: usize,
    software_image_allocations: u64,
    texture_allocations: u64,
}

enum Output {
    #[cfg(feature = "opengl")]
    Gl(GlTarget),
    Software(SoftwareTarget),
}

fn repaint(ctx: &egui::Context) -> impl Fn() + Send + Sync + 'static {
    let ctx = ctx.clone();
    // egui schedules a second pass after an immediate (zero-delay) request.
    // mpv notifications require a single pass. Its own update and event queues
    // merge work that arrives before the render thread takes it.
    move || {
        ctx.request_repaint_after_for(std::time::Duration::from_micros(1), egui::ViewportId::ROOT)
    }
}

impl Preview {
    /// Creates the preview with the root viewport's current GL context.
    /// Auto can fall back to software video when GL initialization fails.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mode: Mode,
        library: PlayerLibrary,
        mute: bool,
        fast: bool,
    ) -> Result<Self, String> {
        let gl = cc.gl.as_ref().ok_or("eframe did not create a GL context")?;
        // CreationContext provides a current root GL context.
        // SAFETY: CreationContext supplies the current root GL context.
        let info = unsafe {
            format!(
                "{} / {}",
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION)
            )
        };
        let (mode, info) = if mode != Mode::Software
            && ["llvmpipe", "softpipe"]
                .iter()
                .any(|driver| info.contains(driver))
        {
            // Mesa's software GL can paint corrupt tiles when libmpv changes
            // clips or resizes its framebuffer. Keep the window's GL context
            // and feed its texture from libmpv's software renderer.
            let info = if mode == Mode::OpenGl {
                tracing::warn!(renderer = %info, "Using software video after detecting a Mesa software OpenGL driver");
                format!("{info} | OpenGL video disabled for Mesa software drivers")
            } else {
                info
            };
            (Mode::Software, info)
        } else {
            (mode, info)
        };
        let mut player = library.create(mute, fast)?;
        player.set_wakeup(repaint(&cc.egui_ctx));
        let mut preview = Self {
            player,
            info,
            frames: 0,
            size: [0, 0],
            #[cfg(feature = "opengl")]
            mode,
            output: software(),
            force_draw: true,
            profile: None,
        };

        if mode != Mode::Software {
            #[cfg(feature = "opengl")]
            let result = cc
                .get_proc_address
                .as_ref()
                .ok_or_else(|| "eframe did not expose the GL procedure resolver".to_owned())
                .and_then(|resolver| {
                    // libmpv changes dither at initialization. Restore the
                    // driver's existing setting before eframe starts painting.
                    // SAFETY: The root context is current during creation.
                    let dither = unsafe { gl.is_enabled(glow::DITHER) };
                    let result = preview.player.init_gl(&**resolver, repaint(&cc.egui_ctx));
                    if dither {
                        unsafe { gl.enable(glow::DITHER) };
                    }
                    result
                });
            #[cfg(not(feature = "opengl"))]
            let result: Result<(), String> = Err("OpenGL video disabled at build time".into());

            match result {
                #[cfg(feature = "opengl")]
                Ok(()) => {
                    preview.info.push_str(" | libmpv OpenGL video");
                    preview.output = Output::Gl(GlTarget::default());
                    return Ok(preview);
                }
                #[cfg(not(feature = "opengl"))]
                Ok(()) => unreachable!("OpenGL video disabled at build time"),
                Err(error) if mode == Mode::OpenGl => return Err(error),
                Err(error) => {
                    preview
                        .info
                        .push_str(&format!(" | OpenGL video failed ({error})"));
                }
            }
        }

        preview.init_software(&cc.egui_ctx)?;
        Ok(preview)
    }

    fn init_software(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.player.init_software(repaint(ctx))?;
        self.output = software();
        self.info.push_str(" | libmpv software video");
        self.force_draw = true;
        Ok(())
    }

    /// Consumes renderer updates and returns the texture to paint. Retains
    /// the old picture during a transition until the next frame is ready.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        _frame: &mut Frame,
        rect: egui::Rect,
        can_render: bool,
        keeps_picture: bool,
    ) -> Result<Option<egui::TextureId>, String> {
        let ppp = ctx.pixels_per_point();
        let size = bounded_size(rect.width() * ppp, rect.height() * ppp);
        self.force_draw |= self.player.update_renderer();
        if !keeps_picture {
            if self.size != [0, 0] {
                self.clear(_frame)?;
            }
            return Ok(None);
        }
        // Redraw only for a new frame, an invalidated target or a size change.
        if can_render && (self.force_draw || self.size != size) {
            let result = match &mut self.output {
                #[cfg(feature = "opengl")]
                Output::Gl(target) => {
                    let began = self.profile.as_ref().map(|_| Instant::now());
                    let resized = target.size != size;
                    let result = target.draw(&self.player, _frame, size);
                    if let Some((profile, began)) = self.profile.as_mut().zip(began) {
                        profile.render += began.elapsed();
                        profile.texture_allocations += u64::from(resized);
                    }
                    result
                }
                Output::Software(target) => target.draw(
                    &self.player,
                    ctx,
                    _frame,
                    self.size,
                    size,
                    self.profile.as_mut(),
                ),
            };
            // Auto can replace a failed GL renderer in the same window;
            // explicit OpenGL requests propagate draw errors instead.
            #[cfg(feature = "opengl")]
            if let Err(error) = &result
                && matches!(self.output, Output::Gl(_))
                && self.mode == Mode::Auto
            {
                self.clear(_frame)?;
                self.shutdown(_frame.gl().map(std::sync::Arc::as_ref));
                self.info
                    .push_str(&format!(" | OpenGL draw failed ({error})"));
                self.init_software(ctx)?;
                ctx.request_repaint();
                return Ok(None);
            }
            result?;
            self.force_draw = false;
            self.size = size;
            self.frames += 1;
        }
        Ok(match &self.output {
            #[cfg(feature = "opengl")]
            Output::Gl(target) => target.texture.map(|(_, id)| id),
            Output::Software(target) => target.id(),
        })
    }

    fn clear(&mut self, _frame: &Frame) -> Result<(), String> {
        match &mut self.output {
            #[cfg(feature = "opengl")]
            Output::Gl(target) => target.clear(_frame)?,
            Output::Software(target) => target.clear(_frame)?,
        }
        self.size = [0, 0];
        self.force_draw = true;
        Ok(())
    }

    /// Reports retained CPU-side software frame capacity, excluding GPU memory.
    pub fn buffer_bytes(&self) -> usize {
        match &self.output {
            #[cfg(feature = "opengl")]
            Output::Gl(_) => 0,
            Output::Software(target) => target.buffer.capacity_bytes(),
        }
    }

    /// Releases mpv rendering and preview-owned framebuffer resources with
    /// the root context current; registered textures remain painter-owned.
    pub fn shutdown(&mut self, _gl: Option<&glow::Context>) {
        self.player.free_render();
        #[cfg(feature = "opengl")]
        if let (Output::Gl(target), Some(gl)) = (&mut self.output, _gl) {
            target.release(gl);
        }
    }
}

fn software() -> Output {
    Output::Software(SoftwareTarget::default())
}

/// Uploads software-rendered pixels directly or through egui's managed
/// texture path depending on GL capabilities.
#[derive(Default)]
struct SoftwareTarget {
    buffer: SoftwareFrame,
    native: Option<(glow::NativeTexture, egui::TextureId)>,
    managed: Option<egui::TextureHandle>,
}

impl SoftwareTarget {
    fn id(&self) -> Option<egui::TextureId> {
        self.native
            .map(|(_, id)| id)
            .or_else(|| self.managed.as_ref().map(egui::TextureHandle::id))
    }

    fn draw(
        &mut self,
        player: &Player,
        ctx: &egui::Context,
        frame: &mut Frame,
        previous: [u32; 2],
        size: [u32; 2],
        mut profile: Option<&mut RenderProfile>,
    ) -> Result<(), String> {
        let gl = frame.gl().ok_or("Missing root GL context")?.clone();
        let version = gl.version();
        let began = profile.as_ref().map(|_| Instant::now());
        let SoftwarePixels { bytes, stride } = self.buffer.draw(player, size[0], size[1])?;
        let upload = began.map(|began| {
            if let Some(profile) = &mut profile {
                profile.render += began.elapsed();
            }
            Instant::now()
        });
        if (version.is_embedded && version.major >= 3) || (version.major, version.minor) >= (3, 3) {
            // GL 3.3 and ES 3.0 support row length and opaque alpha swizzle.
            // The input remains borrowed until the synchronous upload returns.
            // The painter owns the registered texture until context teardown.
            // SAFETY: The root context is current, the source slice is live
            // and its padded stride matches the unpack row length.
            unsafe {
                let bound = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
                let unpack_buffer = gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
                let alignment = gl.get_parameter_i32(glow::UNPACK_ALIGNMENT);
                let row_length = gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH);
                let (texture, _) = match self.native {
                    Some(pair) => pair,
                    None => {
                        let texture = gl.create_texture()?;
                        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                        configure_texture(&gl);
                        gl.tex_parameter_i32(
                            glow::TEXTURE_2D,
                            glow::TEXTURE_SWIZZLE_A,
                            glow::ONE as i32,
                        );
                        *self
                            .native
                            .insert((texture, frame.register_native_glow_texture(texture)))
                    }
                };
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, (stride / 4) as i32);
                let [w, h] = size.map(|value| value as i32);
                // Reuse texture storage at the same dimensions instead of
                // reallocating the image for each decoded frame.
                if previous == size {
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        0,
                        0,
                        w,
                        h,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(bytes)),
                    );
                } else {
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        w,
                        h,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(bytes)),
                    );
                }
                gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, row_length);
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, alignment);
                gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, unpack_buffer);
                gl.bind_texture(glow::TEXTURE_2D, bound);
            }
        } else {
            // Older GL contexts use managed textures: remove row padding
            // and convert RGB0 to opaque Color32 pixels before upload.
            if let Some(profile) = &mut profile {
                profile.software_image_allocations += 1;
            }
            let [width, height] = size.map(|value| value as usize);
            let pixels = bytes
                .chunks_exact(stride)
                .flat_map(|row| {
                    row[..width * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&[r, g, b, _]| egui::Color32::from_rgb(r, g, b))
                })
                .collect();
            let image = egui::ColorImage::new([width, height], pixels);
            let options = egui::TextureOptions::LINEAR;
            match &mut self.managed {
                Some(texture) if previous == size => texture.set_partial([0, 0], image, options),
                Some(texture) => texture.set(image, options),
                None => self.managed = Some(ctx.load_texture("video", image, options)),
            }
        }
        if let Some((profile, upload)) = profile.zip(upload) {
            profile.upload += upload.elapsed();
            profile.upload_bytes += (size[0] * size[1] * 4) as usize;
            profile.texture_allocations += u64::from(previous != size);
        }
        Ok(())
    }

    fn clear(&mut self, frame: &Frame) -> Result<(), String> {
        self.buffer = SoftwareFrame::default();
        self.managed = None;
        clear_texture(frame, self.native)
    }
}

/// Applies filtering and wrapping to the currently bound preview texture.
///
/// # Safety
/// The root GL context must be current and the intended texture bound.
unsafe fn configure_texture(gl: &glow::Context) {
    // The caller has the root context current and the preview texture bound.
    // SAFETY: The caller supplies the current context and bound texture.
    unsafe {
        for (parameter, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
        }
    }
}

fn clear_texture(
    frame: &Frame,
    texture: Option<(glow::NativeTexture, egui::TextureId)>,
) -> Result<(), String> {
    let gl = frame.gl().ok_or("Missing root GL context")?;
    if let Some((texture, _)) = texture {
        // Release image storage and preserve the painter-owned texture name.
        // SAFETY: The painter-owned texture is live in the current context;
        // unbind the unpack buffer before allocating without pixel data.
        unsafe {
            let bound = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let unpack_buffer = gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                1,
                1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, bound);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, unpack_buffer);
        }
    }
    Ok(())
}

/// Caps the target at 1920 by 1080 using one scale for both dimensions.
fn bounded_size(w: f32, h: f32) -> [u32; 2] {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let scale = (1920.0 / w).min(1080.0 / h).min(1.0);
    [
        (w * scale).round().max(1.0) as u32,
        (h * scale).round().max(1.0) as u32,
    ]
}

/// OpenGL target with a preview-owned framebuffer and painter-owned texture.
#[cfg(feature = "opengl")]
#[derive(Default)]
struct GlTarget {
    fbo: Option<glow::NativeFramebuffer>,
    texture: Option<(glow::NativeTexture, egui::TextureId)>,
    size: [u32; 2],
}

#[cfg(feature = "opengl")]
impl GlTarget {
    fn clear(&mut self, frame: &Frame) -> Result<(), String> {
        let gl = frame.gl().ok_or("Missing root GL context")?;
        self.release(gl);
        clear_texture(frame, self.texture)?;
        self.size = [0, 0];
        Ok(())
    }

    fn release(&mut self, gl: &glow::Context) {
        // Texture remains owned by eframe and may still be in its paint list.
        // SAFETY: The framebuffer belongs to the current root context and
        // is taken from the Option so it cannot be deleted twice.
        unsafe {
            if let Some(fbo) = self.fbo.take() {
                gl.delete_framebuffer(fbo);
            }
        }
    }

    fn draw(&mut self, player: &Player, frame: &mut Frame, size: [u32; 2]) -> Result<(), String> {
        let gl = frame.gl().ok_or("Missing root GL context")?.clone();
        // eframe's pre-paint clear leaves the root context current. The
        // native texture name remains stable for the life of the painter.
        // SAFETY: GL objects used here belong to the current root context.
        // The painter retains ownership of the registered texture.
        unsafe {
            let fbo = match self.fbo {
                Some(fbo) => fbo,
                None => *self.fbo.insert(gl.create_framebuffer()?),
            };
            let (texture, _) = match self.texture {
                Some(pair) => pair,
                None => {
                    let texture = gl.create_texture()?;
                    let id = frame.register_native_glow_texture(texture);
                    *self.texture.insert((texture, id))
                }
            };

            let read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            gl.active_texture(glow::TEXTURE0);
            let bound = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let unpack_alignment = gl.get_parameter_i32(glow::UNPACK_ALIGNMENT);
            let unpack_row_length = gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH);
            let unpack_buffer = gl.get_parameter_buffer(glow::PIXEL_UNPACK_BUFFER_BINDING);
            let mut viewport = [0; 4];
            let mut scissor = [0; 4];
            let mut clear = [0.0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
            gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear);
            let blend: [u32; 4] = [
                glow::BLEND_SRC_RGB,
                glow::BLEND_DST_RGB,
                glow::BLEND_SRC_ALPHA,
                glow::BLEND_DST_ALPHA,
            ]
            .map(|p| gl.get_parameter_i32(p) as u32);
            let scissor_enabled = gl.is_enabled(glow::SCISSOR_TEST);
            let blend_enabled = gl.is_enabled(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // egui uploads its atlas with byte alignment and leaves its
            // painter bindings in the shared context. libmpv's OpenGL
            // contract requires standard defaults on entry.
            gl.use_program(None);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            // Capture errors so the state restoration below runs even if
            // framebuffer allocation or drawing fails.
            let result = (|| {
                let [w, h] = size.map(|axis| axis as i32);
                if self.size != size {
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        w,
                        h,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(None),
                    );
                    configure_texture(&gl);
                    let version = gl.version();
                    if version.is_embedded && version.major >= 3
                        || (version.major, version.minor) >= (3, 3)
                    {
                        // The preview is an opaque video image. The egui
                        // painter interprets native textures as premultiplied.
                        gl.tex_parameter_i32(
                            glow::TEXTURE_2D,
                            glow::TEXTURE_SWIZZLE_A,
                            glow::ONE as i32,
                        );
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
                    if status != glow::FRAMEBUFFER_COMPLETE {
                        return Err(format!("Incomplete preview FBO ({status:#x})"));
                    }
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    self.size = size;
                }
                player.draw_gl(fbo.0.get(), size[0], size[1])
            })();
            // Restore the framebuffer and the state libmpv's GL contract
            // explicitly leaves unspecified. egui_glow establishes its own
            // pipeline, VAO, blend and scissor state before drawing meshes.
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, draw);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, bound);
            gl.active_texture(active);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, unpack_buffer);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, unpack_row_length);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, unpack_alignment);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            gl.scissor(scissor[0], scissor[1], scissor[2], scissor[3]);
            gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
            gl.blend_func_separate(blend[0], blend[1], blend[2], blend[3]);
            if blend_enabled {
                gl.enable(glow::BLEND);
            }
            if scissor_enabled {
                gl.enable(glow::SCISSOR_TEST);
            }
            result
        }
    }
}
