//! The window: winit events in, fixed 60 Hz ticks, frames out through the GPU (see `gpu`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};
use wolf_runtime::{Buttons, Runtime, Scene};

use crate::audio::Audio;
use crate::controls::Controls;
use crate::gpu::{Gpu, letterbox, window_to_canvas};
use crate::keymap::buttons_for;

const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// Ticks run at most per frame, so a stall does not turn into a burst.
const MAX_TICKS_PER_FRAME: u32 = 4;
/// Ticks per tick while fast forward is held.
const FAST_FORWARD: u32 = 3;
/// Largest initial window without controls, in logical pixels.
const MAX_WINDOW: (f64, f64) = (1600.0, 900.0);
/// A phone held sideways, in dp: the initial window when the controls are on.
const PHONE_WINDOW: (f64, f64) = (915.0, 412.0);
/// Pointer id of the mouse, which acts as one finger.
const MOUSE: u64 = u64::MAX;

/// How many updates `pending` time is worth (capped, so a stall does not turn
/// into a burst; tripled under fast forward) and the time left over.
fn ticks_for(pending: Duration, fast: bool) -> (u32, Duration) {
    let whole = u32::try_from(pending.as_nanos() / TICK.as_nanos()).unwrap_or(u32::MAX);
    let (used, rest) = if whole > MAX_TICKS_PER_FRAME { (MAX_TICKS_PER_FRAME, Duration::ZERO) } else { (whole, pending - TICK * whole) };
    (used * if fast { FAST_FORWARD } else { 1 }, rest)
}

struct Gfx {
    window: Arc<Window>,
    gpu: Gpu,
}

pub struct App {
    title: String,
    runtime: Runtime,
    audio: Audio,
    controls: Controls,
    scene: Scene,
    /// The controls layer, redrawn only when the controls change.
    overlay: Pixmap,
    gfx: Option<Gfx>,
    keys: Buttons,
    cursor: PhysicalPosition<f64>,
    mouse_down: bool,
    last: Instant,
    pending: Duration,
}

impl App {
    pub fn new(title: String, runtime: Runtime, controls: Controls, audio: Audio) -> anyhow::Result<App> {
        let (gw, gh) = runtime.screen();
        let (cw, ch) = controls.layout().canvas_size();
        anyhow::ensure!(gw > 0 && gh > 0, "bad game size {gw}x{gh}");
        let overlay = Pixmap::new(cw, ch).ok_or_else(|| anyhow::anyhow!("bad canvas size {cw}x{ch}"))?;
        Ok(App {
            title,
            runtime,
            audio,
            controls,
            scene: Scene::default(),
            overlay,
            gfx: None,
            keys: Buttons::empty(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            mouse_down: false,
            last: Instant::now(),
            pending: Duration::ZERO,
        })
    }

    fn buttons(&self) -> Buttons {
        self.keys | self.controls.buttons()
    }

    /// Canvas position of a window position; outside the canvas it is extrapolated,
    /// so a joystick finger past the edge still points that way.
    fn canvas_pos(&self, pos: PhysicalPosition<f64>) -> Option<(f32, f32)> {
        let gfx = self.gfx.as_ref()?;
        let size = gfx.window.inner_size();
        let canvas = self.controls.layout().canvas_size();
        Some(window_to_canvas(&letterbox(canvas, (size.width, size.height)), canvas, (pos.x as f32, pos.y as f32)))
    }

    fn pointer_down(&mut self, id: u64, pos: PhysicalPosition<f64>) {
        if let Some((x, y)) = self.canvas_pos(pos) {
            self.controls.down(id, x, y);
        }
    }

    fn pointer_moved(&mut self, id: u64, pos: PhysicalPosition<f64>) {
        if let Some((x, y)) = self.canvas_pos(pos) {
            self.controls.moved(id, x, y);
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let (cw, ch) = self.controls.layout().canvas_size();
        let (w, h) = if self.controls.layout().has_controls() {
            PHONE_WINDOW
        } else {
            let scale = (MAX_WINDOW.0 / f64::from(cw)).min(MAX_WINDOW.1 / f64::from(ch));
            (f64::from(cw) * scale, f64::from(ch) * scale)
        };
        let attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(w / 3.0, h / 3.0));
        let window = Arc::new(event_loop.create_window(attrs)?);
        let gpu = Gpu::new(Arc::clone(&window))?;
        window.request_redraw();
        self.gfx = Some(Gfx { window, gpu });
        self.last = Instant::now();
        Ok(())
    }

    fn frame(&mut self) -> anyhow::Result<()> {
        let now = Instant::now();
        self.pending = (self.pending + (now - self.last)).min(TICK * MAX_TICKS_PER_FRAME);
        self.last = now;
        let buttons = self.buttons();
        let (ticks, rest) = ticks_for(self.pending, self.controls.fast());
        self.pending = rest;
        for _ in 0..ticks {
            self.runtime.update(buttons);
        }
        self.audio.play(&mut self.runtime);
        self.runtime.scene(&mut self.scene);
        let changed = self.controls.take_changed();
        if changed {
            self.overlay.fill(tiny_skia::Color::TRANSPARENT);
            self.controls.draw(&mut self.overlay);
        }
        let Some(gfx) = &mut self.gfx else { return Ok(()) };
        let layout = self.controls.layout();
        gfx.gpu.frame(&self.scene, layout.canvas_size(), layout.game_origin(), changed.then_some(&self.overlay));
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
                if let Some(gfx) = &mut self.gfx {
                    gfx.gpu.resize(size.width, size.height);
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
                if self.mouse_down {
                    self.pointer_moved(MOUSE, position);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.mouse_down = state == ElementState::Pressed;
                if self.mouse_down {
                    self.pointer_down(MOUSE, self.cursor);
                } else {
                    self.controls.up(MOUSE);
                }
            }
            WindowEvent::Touch(touch) => match touch.phase {
                TouchPhase::Started => self.pointer_down(touch.id, touch.location),
                TouchPhase::Moved => self.pointer_moved(touch.id, touch.location),
                TouchPhase::Ended | TouchPhase::Cancelled => self.controls.up(touch.id),
            },
            WindowEvent::Focused(false) => {
                self.keys = Buttons::empty();
                self.mouse_down = false;
                self.controls.release_all();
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

#[cfg(test)]
mod tests {
    use super::{TICK, ticks_for};
    use std::time::Duration;

    #[test]
    fn fast_forward_triples_ticks() {
        assert_eq!(ticks_for(TICK * 2 + Duration::from_millis(1), false), (2, Duration::from_millis(1)));
        assert_eq!(ticks_for(TICK * 2, true), (6, Duration::ZERO));
        // A stall does not turn into a burst.
        assert_eq!(ticks_for(TICK * 100, false).0, 4);
        assert_eq!(ticks_for(TICK * 100, true).0, 12);
    }
}
