//! Root viewport only. eframe 0.38 makes its context current before App::ui
//! and keeps it current until on_exit. No GL or mpv calls run in callbacks.
//! eframe owns the registered texture. Preview owns its framebuffer and
//! releases it and the mpv render context in on_exit before painter teardown.

use eframe::{Frame, egui, glow};
use glow::HasContext;
use spoolcut_egui_prototype::mpv::{Player, SoftwareFrame};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Auto,
    OpenGl,
    Software,
}

pub struct Preview {
    pub player: Player,
    pub info: String,
    pub frames: u64,
    pub size: [u32; 2],
    #[cfg(feature = "opengl")]
    mode: Mode,
    output: Output,
    force_draw: bool,
}

enum Output {
    #[cfg(feature = "opengl")]
    Gl(GlTarget),
    Software {
        buffer: SoftwareFrame,
        rgb: Vec<u8>,
        texture: Option<egui::TextureHandle>,
    },
}

fn repaint(ctx: &egui::Context) -> impl Fn() + Send + Sync + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

impl Preview {
    pub fn new(cc: &eframe::CreationContext<'_>, mode: Mode, mute: bool) -> Result<Self, String> {
        let gl = cc.gl.as_ref().ok_or("eframe did not create a GL context")?;
        // CreationContext provides a current root GL context.
        let info = unsafe {
            format!(
                "{} / {}",
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION)
            )
        };
        let mode = if mode == Mode::Auto && info.contains("llvmpipe") {
            Mode::Software
        } else {
            mode
        };
        let mut player = Player::new(mute)?;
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

    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        _frame: &mut Frame,
        rect: egui::Rect,
    ) -> Result<Option<egui::TextureId>, String> {
        let ppp = ctx.pixels_per_point();
        let size = bounded_size(rect.width() * ppp, rect.height() * ppp);
        let video_dirty = self.player.update_renderer();
        if self.force_draw || self.size != size || video_dirty {
            let result = match &mut self.output {
                #[cfg(feature = "opengl")]
                Output::Gl(target) => target.draw(&self.player, _frame, size),
                Output::Software {
                    buffer,
                    rgb,
                    texture,
                } => buffer.draw(&self.player, size[0], size[1], rgb).map(|()| {
                    let image = egui::ColorImage::from_rgb(size.map(|n| n as usize), rgb);
                    if let Some(texture) = texture {
                        texture.set(image, egui::TextureOptions::LINEAR);
                    } else {
                        *texture =
                            Some(ctx.load_texture("video", image, egui::TextureOptions::LINEAR));
                    }
                }),
            };
            if let Err(error) = result {
                #[cfg(feature = "opengl")]
                if matches!(self.output, Output::Gl(_)) && self.mode == Mode::Auto {
                    self.shutdown(_frame.gl().map(|gl| &**gl));
                    self.info
                        .push_str(&format!(" | OpenGL draw failed ({error})"));
                    self.init_software(ctx)?;
                    ctx.request_repaint();
                    return Ok(None);
                }
                return Err(error);
            }
            self.force_draw = false;
            self.size = size;
            self.frames += 1;
        }
        Ok(match &self.output {
            #[cfg(feature = "opengl")]
            Output::Gl(target) => target.texture.map(|(_, id)| id),
            Output::Software { texture, .. } => texture.as_ref().map(egui::TextureHandle::id),
        })
    }

    pub fn shutdown(&mut self, _gl: Option<&glow::Context>) {
        self.player.free_render();
        #[cfg(feature = "opengl")]
        if let (Output::Gl(target), Some(gl)) = (&mut self.output, _gl)
            && let Some(fbo) = target.fbo.take()
        {
            // Texture remains owned by eframe and may still be in its paint list.
            unsafe { gl.delete_framebuffer(fbo) };
        }
    }
}

fn software() -> Output {
    Output::Software {
        buffer: SoftwareFrame::default(),
        rgb: Vec::new(),
        texture: None,
    }
}

fn bounded_size(w: f32, h: f32) -> [u32; 2] {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let scale = (1920.0 / w).min(1080.0 / h).min(1.0);
    [
        (w * scale).round().max(1.0) as u32,
        (h * scale).round().max(1.0) as u32,
    ]
}

#[cfg(feature = "opengl")]
#[derive(Default)]
struct GlTarget {
    fbo: Option<glow::NativeFramebuffer>,
    texture: Option<(glow::NativeTexture, egui::TextureId)>,
    size: [u32; 2],
}

#[cfg(feature = "opengl")]
impl GlTarget {
    fn draw(&mut self, player: &Player, frame: &mut Frame, size: [u32; 2]) -> Result<(), String> {
        let gl = frame.gl().ok_or("Missing root GL context")?.clone();
        // eframe's pre-paint clear leaves the root context current. The
        // native texture name remains stable for the life of the painter.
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
            gl.bind_texture(glow::TEXTURE_2D, None);
            let result = (|| {
                if self.size != size {
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        size[0] as i32,
                        size[1] as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(None),
                    );
                    for (parameter, value) in [
                        (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                        (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                    ] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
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
