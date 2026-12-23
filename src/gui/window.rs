//! Minimal native window for egui: winit (window + events), glutin (OpenGL context) and
//! egui_glow (rendering).
//!
//! This replaces eframe, which always enables clipboard support and thereby pulls in
//! BSL-1.0 licensed crates on Windows. Adapted from egui_glow's `pure_glow` example
//! (MIT OR Apache-2.0), with errors reported instead of panics so that a missing display ends
//! in a readable message.

use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext as _};
use glutin::display::{GetGlDisplay as _, GlDisplay as _};
use glutin::prelude::GlSurface as _;
use glutin::surface::{SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::HasWindowHandle as _;
use winit::window::{Window, WindowAttributes, WindowId};

pub struct WindowConfig {
    pub title: &'static str,
    /// Initial inner size in logical pixels.
    pub size: [f64; 2],
    /// Minimum inner size in logical pixels.
    pub min_size: [f64; 2],
}

/// Open a window and call `ui` for every frame until the window is closed.
pub fn run(config: WindowConfig, ui: impl FnMut(&egui::Context) + 'static) -> Result<(), String> {
    let event_loop = EventLoop::<RepaintRequest>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let mut shell = Shell {
        config,
        ui: Box::new(ui),
        proxy: event_loop.create_proxy(),
        gl: None,
        repaint_delay: Duration::MAX,
        error: None,
    };
    event_loop.run_app(&mut shell).map_err(|e| e.to_string())?;
    match shell.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// egui asks for a repaint after the given delay (sent from any thread).
#[derive(Debug)]
struct RepaintRequest(Duration);

struct Shell {
    config: WindowConfig,
    ui: Box<dyn FnMut(&egui::Context)>,
    proxy: EventLoopProxy<RepaintRequest>,
    gl: Option<GlWindow>,
    repaint_delay: Duration,
    error: Option<String>,
}

struct GlWindow {
    window: Window,
    context: glutin::context::PossiblyCurrentContext,
    surface: glutin::surface::Surface<WindowSurface>,
    egui_glow: egui_glow::EguiGlow,
}

impl Shell {
    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.error.get_or_insert(message);
        event_loop.exit();
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let Some(gl) = &mut self.gl else { return };
        let ui = &mut self.ui;
        gl.egui_glow.run(&gl.window, |ctx| ui(ctx));

        event_loop.set_control_flow(if self.repaint_delay.is_zero() {
            gl.window.request_redraw();
            ControlFlow::Poll
        } else if let Some(at) = Instant::now().checked_add(self.repaint_delay) {
            ControlFlow::WaitUntil(at)
        } else {
            ControlFlow::Wait
        });

        // SAFETY: the GL context is current on this thread for the window's lifetime.
        unsafe {
            use glow::HasContext as _;
            let gl_ctx = &gl.egui_glow.painter.gl();
            gl_ctx.clear_color(0.1, 0.1, 0.1, 1.0);
            gl_ctx.clear(glow::COLOR_BUFFER_BIT);
        }
        gl.egui_glow.paint(&gl.window);
        if let Err(e) = gl.surface.swap_buffers(&gl.context) {
            let message = format!("OpenGL error: {e}");
            self.fail(event_loop, message);
            return;
        }
        if let Some(gl) = &self.gl {
            gl.window.set_visible(true);
        }
    }
}

impl ApplicationHandler<RepaintRequest> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        match create_window(event_loop, &self.config) {
            Ok(gl) => {
                let proxy = egui::mutex::Mutex::new(self.proxy.clone());
                gl.egui_glow
                    .egui_ctx
                    .set_request_repaint_callback(move |info| {
                        let _ = proxy.lock().send_event(RepaintRequest(info.delay));
                    });
                gl.window.request_redraw();
                self.gl = Some(gl);
                // Windows sends no redraw events (WM_PAINT) to hidden windows, and the window
                // is hidden until its first frame is painted. So paint that frame right away.
                if cfg!(windows) {
                    self.redraw(event_loop);
                }
            }
            Err(e) => self.fail(event_loop, e),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.redraw(event_loop);
                return;
            }
            _ => {}
        }
        let Some(gl) = &mut self.gl else { return };
        if let WindowEvent::Resized(size) = &event {
            if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            {
                gl.surface.resize(&gl.context, w, h);
            }
        }
        if gl.egui_glow.on_window_event(&gl.window, &event).repaint {
            gl.window.request_redraw();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: RepaintRequest) {
        self.repaint_delay = event.0;
        if event.0.is_zero() {
            if let Some(gl) = &self.gl {
                gl.window.request_redraw();
            }
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            if let Some(gl) = &self.gl {
                gl.window.request_redraw();
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gl) = &mut self.gl {
            gl.egui_glow.destroy();
        }
    }
}

fn create_window(event_loop: &ActiveEventLoop, config: &WindowConfig) -> Result<GlWindow, String> {
    let attributes = window_attributes(config);
    let template = glutin::config::ConfigTemplateBuilder::new()
        .prefer_hardware_accelerated(None)
        .with_depth_size(0)
        .with_stencil_size(0)
        .with_transparency(false);

    let (window, gl_config) = glutin_winit::DisplayBuilder::new()
        // See https://github.com/emilk/egui/issues/2520
        .with_preference(glutin_winit::ApiPreference::FallbackEgl)
        .with_window_attributes(Some(attributes.clone()))
        .build(event_loop, template, |mut configs| {
            // glutin only calls this with at least one matching configuration.
            configs.next().expect("no OpenGL configuration")
        })
        .map_err(|e| format!("cannot set up OpenGL: {e}"))?;
    let display = gl_config.display();

    let window = match window {
        Some(w) => w,
        None => glutin_winit::finalize_window(event_loop, attributes, &gl_config)
            .map_err(|e| format!("cannot create the window: {e}"))?,
    };
    let raw_handle = window
        .window_handle()
        .map_err(|e| format!("cannot access the window: {e}"))?
        .as_raw();

    // Prefer desktop OpenGL; fall back to OpenGL ES.
    let context_attributes = ContextAttributesBuilder::new().build(Some(raw_handle));
    let fallback_attributes = ContextAttributesBuilder::new()
        .with_context_api(ContextApi::Gles(None))
        .build(Some(raw_handle));
    // SAFETY: `raw_handle` belongs to `window`, which outlives the context (both in GlWindow).
    let not_current = unsafe {
        display
            .create_context(&gl_config, &context_attributes)
            .or_else(|_| display.create_context(&gl_config, &fallback_attributes))
            .map_err(|e| format!("cannot create an OpenGL context: {e}"))?
    };

    let (width, height): (u32, u32) = window.inner_size().into();
    let surface_attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
        raw_handle,
        NonZeroU32::new(width).unwrap_or(NonZeroU32::MIN),
        NonZeroU32::new(height).unwrap_or(NonZeroU32::MIN),
    );
    // SAFETY: as above, the window outlives the surface.
    let surface = unsafe {
        display
            .create_window_surface(&gl_config, &surface_attributes)
            .map_err(|e| format!("cannot create an OpenGL surface: {e}"))?
    };
    let context = not_current
        .make_current(&surface)
        .map_err(|e| format!("cannot activate the OpenGL context: {e}"))?;
    // V-sync; not fatal if unsupported.
    let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::MIN));

    // SAFETY: the context is current; function pointers are loaded from the same display.
    let glow_context =
        unsafe { glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name)) };
    // egui_glow panics without giving the reason if the version is too old. Typical on Windows
    // without a graphics driver, where only Microsoft's OpenGL 1.1 is available.
    let version = glow::HasContext::version(&glow_context);
    if version.major < 2 {
        return Err(format!(
            "this computer only offers OpenGL {}.{}, but the window needs OpenGL 2.0 or newer. \
             Installing the driver for your graphics card may help. In virtual machines and \
             remote desktop sessions, OpenGL is often not available.",
            version.major, version.minor
        ));
    }
    let egui_glow = egui_glow::EguiGlow::new(event_loop, Arc::new(glow_context), None, None, true);

    Ok(GlWindow {
        window,
        context,
        surface,
        egui_glow,
    })
}

fn window_attributes(config: &WindowConfig) -> WindowAttributes {
    let attributes = WindowAttributes::default()
        .with_title(config.title)
        .with_inner_size(LogicalSize::new(config.size[0], config.size[1]))
        .with_min_inner_size(LogicalSize::new(config.min_size[0], config.min_size[1]))
        .with_resizable(true)
        // Stay hidden until the first frame is painted (avoids a flash of garbage).
        .with_visible(false);
    // Linux: app id / WM class "compacth5p".
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    let attributes = winit::platform::wayland::WindowAttributesExtWayland::with_name(
        attributes,
        "compacth5p",
        "compacth5p",
    );
    attributes
}
