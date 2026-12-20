//! The window: winit events in, fixed 60 Hz ticks, frames out through `pixels`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pixels::{Pixels, ScalingMode, SurfaceTexture};
use tiny_skia::{Pixmap, PixmapPaint, Transform};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};
use wolf_runtime::{Buttons, Runtime};

use crate::audio::Audio;
use crate::keymap::buttons_for;
use crate::overlay::Overlay;

const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// Ticks run at most per frame, so a stall does not turn into a burst.
const MAX_TICKS_PER_FRAME: u32 = 4;
/// Largest initial window, in logical pixels.
const MAX_WINDOW: (f64, f64) = (1600.0, 900.0);

struct Gfx {
    window: Arc<Window>,
    pixels: Pixels<'static>,
}

pub struct App {
    title: String,
    runtime: Runtime,
    audio: Audio,
    overlay: Overlay,
    game: Pixmap,
    canvas: Pixmap,
    gfx: Option<Gfx>,
    keys: Buttons,
    cursor: PhysicalPosition<f64>,
    mouse: Option<Buttons>,
    touches: HashMap<u64, Buttons>,
    last: Instant,
    pending: Duration,
}

impl App {
    pub fn new(title: String, runtime: Runtime, overlay: Overlay, audio: Audio) -> anyhow::Result<App> {
        let (gw, gh) = runtime.screen();
        let (cw, ch) = overlay.canvas_size();
        let game = Pixmap::new(gw, gh).ok_or_else(|| anyhow::anyhow!("bad game size {gw}x{gh}"))?;
        let canvas = Pixmap::new(cw, ch).ok_or_else(|| anyhow::anyhow!("bad canvas size {cw}x{ch}"))?;
        Ok(App {
            title,
            runtime,
            audio,
            overlay,
            game,
            canvas,
            gfx: None,
            keys: Buttons::empty(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            mouse: None,
            touches: HashMap::new(),
            last: Instant::now(),
            pending: Duration::ZERO,
        })
    }

    fn buttons(&self) -> Buttons {
        self.touches.values().fold(self.keys | self.mouse.unwrap_or_default(), |acc, b| acc | *b)
    }

    /// Overlay buttons under a window position.
    fn hit(&self, pos: PhysicalPosition<f64>) -> Buttons {
        let Some(gfx) = &self.gfx else { return Buttons::empty() };
        match gfx.pixels.window_pos_to_pixel((pos.x as f32, pos.y as f32)) {
            Ok((x, y)) => self.overlay.hit(x as f32, y as f32),
            Err(_) => Buttons::empty(),
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let (cw, ch) = self.overlay.canvas_size();
        let scale = (MAX_WINDOW.0 / f64::from(cw)).min(MAX_WINDOW.1 / f64::from(ch));
        let attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(f64::from(cw) * scale, f64::from(ch) * scale))
            .with_min_inner_size(LogicalSize::new(f64::from(cw) / 4.0, f64::from(ch) / 4.0));
        let window = Arc::new(event_loop.create_window(attrs)?);
        let size = window.inner_size();
        let surface = SurfaceTexture::new(size.width.max(1), size.height.max(1), Arc::clone(&window));
        let mut pixels = Pixels::new(cw, ch, surface)?;
        pixels.set_scaling_mode(ScalingMode::Fill);
        window.request_redraw();
        self.gfx = Some(Gfx { window, pixels });
        self.last = Instant::now();
        Ok(())
    }

    fn frame(&mut self) -> anyhow::Result<()> {
        let now = Instant::now();
        self.pending = (self.pending + (now - self.last)).min(TICK * MAX_TICKS_PER_FRAME);
        self.last = now;
        let buttons = self.buttons();
        while self.pending >= TICK {
            self.runtime.update(buttons);
            self.pending -= TICK;
        }
        self.audio.play(&mut self.runtime);
        self.runtime.render(&mut self.game);
        let (gx, gy) = self.overlay.game_origin();
        self.canvas.draw_pixmap(gx as i32, gy as i32, self.game.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        self.overlay.draw(&mut self.canvas, buttons);
        let Some(gfx) = &mut self.gfx else { return Ok(()) };
        // The canvas is opaque, so its premultiplied pixels are plain RGBA.
        gfx.pixels.frame_mut().copy_from_slice(self.canvas.data());
        gfx.pixels.render()?;
        gfx.window.request_redraw();
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_none()
            && let Err(e) = self.create_window(event_loop)
        {
            tracing::error!("cannot open window: {e:#}");
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0
                    && size.height > 0
                    && let Some(gfx) = &mut self.gfx
                    && let Err(e) = gfx.pixels.resize_surface(size.width, size.height)
                {
                    tracing::warn!("resize failed: {e}");
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let b = buttons_for(code);
                    self.keys.set(b, event.state == ElementState::Pressed);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                if self.mouse.is_some() {
                    self.mouse = Some(self.hit(position));
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.mouse = (state == ElementState::Pressed).then(|| self.hit(self.cursor));
            }
            WindowEvent::Touch(touch) => match touch.phase {
                TouchPhase::Started | TouchPhase::Moved => {
                    let b = self.hit(touch.location);
                    self.touches.insert(touch.id, b);
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    self.touches.remove(&touch.id);
                }
            },
            WindowEvent::Focused(false) => {
                self.keys = Buttons::empty();
                self.mouse = None;
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.frame() {
                    tracing::error!("render failed: {e:#}");
                    event_loop.exit();
                }
                if self.runtime.quit_requested() {
                    tracing::info!("game asked to quit");
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
}
