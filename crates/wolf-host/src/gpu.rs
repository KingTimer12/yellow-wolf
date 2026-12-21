//! The game drawn on the GPU: the runtime's [`Scene`] goes into an offscreen
//! texture at the game's own size, which is then scaled into the letterboxed
//! window together with the controls layer. Images are uploaded once per
//! `Arc<Pixmap>` and freed when the runtime drops them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Weak};

use anyhow::Context as _;
use bytemuck::{Pod, Zeroable};
use tiny_skia::Pixmap;
use winit::window::Window;
use wolf_runtime::{Blend, Draw, Scene};

/// Where the canvas lands in the window: fitted, centered, aspect kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn letterbox(canvas: (u32, u32), window: (u32, u32)) -> Viewport {
    let (cw, ch) = (canvas.0.max(1) as f32, canvas.1.max(1) as f32);
    let (ww, wh) = (window.0 as f32, window.1 as f32);
    let scale = (ww / cw).min(wh / ch);
    let (w, h) = (cw * scale, ch * scale);
    Viewport { x: ((ww - w) / 2.0).floor(), y: ((wh - h) / 2.0).floor(), w, h }
}

/// Canvas position of a window position (outside the canvas it extrapolates).
pub fn window_to_canvas(v: &Viewport, canvas: (u32, u32), pos: (f32, f32)) -> (f32, f32) {
    let sx = canvas.0 as f32 / v.w.max(f32::EPSILON);
    let sy = canvas.1 as f32 / v.h.max(f32::EPSILON);
    ((pos.0 - v.x) * sx, (pos.1 - v.y) * sy)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

/// Which texture a draw samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TexKey {
    /// The 1x1 white texture solid fills use.
    White,
    /// An image, by the address of its `Arc<Pixmap>`.
    Image(usize),
}

pub fn key(draw: &Draw) -> (TexKey, Blend) {
    match draw {
        Draw::Image { region, blend, .. } => (TexKey::Image(Arc::as_ptr(&region.image) as usize), *blend),
        Draw::Fill { .. } => (TexKey::White, Blend::Normal),
    }
}

/// Corners in order top-left, top-right, bottom-left, bottom-right, in clip
/// space of a `target`-sized screen; `None` when nothing would show.
pub fn quad(draw: &Draw, target: (u32, u32)) -> Option<[Vertex; 4]> {
    let (tw, th) = (target.0.max(1) as f32, target.1.max(1) as f32);
    let clip = |x: f32, y: f32| [x / tw * 2.0 - 1.0, 1.0 - y / th * 2.0];
    let (corners, uvs, color) = match draw {
        Draw::Image { region, transform, opacity, .. } => {
            if *opacity <= 0.0 || region.w == 0 || region.h == 0 {
                return None;
            }
            let (w, h) = (region.w as f32, region.h as f32);
            let local = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
            let corners = local.map(|(x, y)| {
                let p = tiny_skia::Point::from_xy(x, y);
                let mut pts = [p];
                transform.map_points(&mut pts);
                (pts[0].x, pts[0].y)
            });
            let (iw, ih) = (region.image.width() as f32, region.image.height() as f32);
            let (u0, v0) = (region.x as f32 / iw, region.y as f32 / ih);
            let (u1, v1) = ((region.x + region.w) as f32 / iw, (region.y + region.h) as f32 / ih);
            let o = opacity.min(1.0);
            (corners, [[u0, v0], [u1, v0], [u0, v1], [u1, v1]], [o; 4])
        }
        Draw::Fill { rect, color: [r, g, b, a] } => {
            if *a == 0 {
                return None;
            }
            let a = f32::from(*a) / 255.0;
            let c = |v: u8| f32::from(v) / 255.0 * a;
            let corners = [(rect.left(), rect.top()), (rect.right(), rect.top()), (rect.left(), rect.bottom()), (rect.right(), rect.bottom())];
            (corners, [[0.5, 0.5]; 4], [c(*r), c(*g), c(*b), a])
        }
    };
    if corners.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return None;
    }
    let mut out = [Vertex { pos: [0.0; 2], uv: [0.0; 2], color }; 4];
    for (v, ((x, y), uv)) in out.iter_mut().zip(corners.into_iter().zip(uvs)) {
        v.pos = clip(x, y);
        v.uv = uv;
    }
    Some(out)
}

/// A run of consecutive quads that share a texture and a blend.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub key: (TexKey, Blend),
    pub range: Range<usize>,
}

pub fn batches(keys: &[(TexKey, Blend)]) -> Vec<Batch> {
    let mut out: Vec<Batch> = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        match out.last_mut() {
            Some(b) if b.key == *k => b.range.end = i + 1,
            _ => out.push(Batch { key: *k, range: i..i + 1 }),
        }
    }
    out
}

/// Blend state for premultiplied colors; non-normal modes keep the destination alpha.
fn blend_state(blend: Blend) -> wgpu::BlendState {
    use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
    let keep_alpha = C { src_factor: F::Zero, dst_factor: F::One, operation: O::Add };
    let color = |src_factor, dst_factor, operation| C { src_factor, dst_factor, operation };
    match blend {
        Blend::Normal => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        Blend::Add => wgpu::BlendState { color: color(F::One, F::One, O::Add), alpha: keep_alpha },
        Blend::Subtract => wgpu::BlendState { color: color(F::One, F::One, O::ReverseSubtract), alpha: keep_alpha },
        Blend::Multiply => wgpu::BlendState { color: color(F::Dst, F::OneMinusSrcAlpha, O::Add), alpha: keep_alpha },
    }
}

const BLENDS: [Blend; 4] = [Blend::Normal, Blend::Add, Blend::Subtract, Blend::Multiply];
/// Format of the offscreen game texture: plain RGBA, like the CPU rasterizer.
const GAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A sampled texture and the bind group that binds it.
struct Tex {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// The window's GPU surface and everything needed to draw a scene into it.
pub struct Gpu {
    /// `None` for a headless renderer (tests).
    surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    /// Scene pipelines (game texture format), one per blend.
    scene_pipelines: HashMap<Blend, wgpu::RenderPipeline>,
    /// Pipeline that draws the game texture and the controls into the window.
    present_pipeline: wgpu::RenderPipeline,
    white: Tex,
    images: HashMap<usize, (Weak<Pixmap>, Tex)>,
    game: Option<(Tex, wgpu::TextureView, (u32, u32))>,
    controls: Option<(Tex, (u32, u32))>,
    vertices: Option<(wgpu::Buffer, u64)>,
    indices: Option<(wgpu::Buffer, u32)>,
}

impl Gpu {
    pub fn new(window: Arc<Window>) -> anyhow::Result<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { ..wgpu::InstanceDescriptor::new_without_display_handle().with_env() });
        let size = window.inner_size();
        let surface = instance.create_surface(window).context("creating the window surface")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            power_preference: wgpu::PowerPreference::from_env().unwrap_or_default(),
        }))
        .context("no GPU adapter")?;
        tracing::info!(adapter = ?adapter.get_info().name, backend = ?adapter.get_info().backend, "gpu");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..wgpu::DeviceDescriptor::default()
        }))
        .context("opening the GPU device")?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).or_else(|| caps.formats.first().copied()).context("surface has no format")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        Ok(Gpu::with_device(device, queue, Some((surface, config))))
    }

    fn with_device(device: wgpu::Device, queue: wgpu::Queue, surface: Option<(wgpu::Surface<'static>, wgpu::SurfaceConfiguration)>) -> Gpu {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("sprite.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |format: wgpu::TextureFormat, blend: Blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("sprite"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
                    }],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend_state(blend)), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let scene_pipelines = BLENDS.iter().map(|&b| (b, pipeline(GAME_FORMAT, b))).collect();
        let present_format = surface.as_ref().map_or(GAME_FORMAT, |(_, c)| c.format);
        let present_pipeline = pipeline(present_format, Blend::Normal);
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: filter, min_filter: filter, ..wgpu::SamplerDescriptor::default() })
        };
        let (nearest, linear) = (sampler(wgpu::FilterMode::Nearest), sampler(wgpu::FilterMode::Linear));
        let mut white_px = Pixmap::new(1, 1).unwrap_or_else(|| unreachable!("1x1 pixmap"));
        white_px.fill(tiny_skia::Color::WHITE);
        let white = upload(&device, &queue, &layout, &nearest, &white_px, wgpu::TextureUsages::empty());
        Gpu {
            surface,
            device,
            queue,
            layout,
            nearest,
            linear,
            scene_pipelines,
            present_pipeline,
            white,
            images: HashMap::new(),
            game: None,
            controls: None,
            vertices: None,
            indices: None,
        }
    }

    /// A renderer with no window, for tests: `None` without an adapter.
    #[cfg(test)]
    pub fn headless() -> Option<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        Some(Gpu::with_device(device, queue, None))
    }

    /// Follows a window resize; a zero size is skipped (minimized).
    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some((surface, config)) = &mut self.surface
            && width > 0
            && height > 0
        {
            config.width = width;
            config.height = height;
            surface.configure(&self.device, config);
        }
    }

    /// Uploads images the scene uses for the first time and frees those the runtime dropped.
    fn sync_images(&mut self, scene: &Scene) {
        self.images.retain(|_, (weak, _)| weak.strong_count() > 0);
        for draw in &scene.draws {
            let Draw::Image { region, .. } = draw else { continue };
            let ptr = Arc::as_ptr(&region.image) as usize;
            let fresh = self.images.get(&ptr).is_some_and(|(w, _)| w.upgrade().is_some_and(|a| Arc::ptr_eq(&a, &region.image)));
            if !fresh {
                let tex = upload(&self.device, &self.queue, &self.layout, &self.nearest, &region.image, wgpu::TextureUsages::empty());
                self.images.insert(ptr, (Arc::downgrade(&region.image), tex));
            }
        }
    }

    /// The offscreen game texture, (re)made at `size`.
    fn game_target(&mut self, size: (u32, u32)) {
        if self.game.as_ref().is_some_and(|(_, _, s)| *s == size) {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("game"),
            size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: GAME_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = bind(&self.device, &self.layout, &view, &self.linear);
        self.game = Some((Tex { texture, bind }, view, size));
    }

    /// Vertex and index buffers holding `verts` (6 indices per quad).
    fn buffers(&mut self, verts: &[Vertex]) {
        let bytes: &[u8] = bytemuck::cast_slice(verts);
        if self.vertices.as_ref().is_none_or(|(_, cap)| *cap < bytes.len() as u64) {
            let cap = (bytes.len() as u64).next_power_of_two().max(4096);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("quads"),
                size: cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertices = Some((buffer, cap));
        }
        if let Some((buffer, _)) = &self.vertices
            && !bytes.is_empty()
        {
            self.queue.write_buffer(buffer, 0, bytes);
        }
        let quads = (verts.len() / 4) as u32;
        if self.indices.as_ref().is_none_or(|(_, n)| *n < quads) {
            let n = quads.next_power_of_two().max(256);
            let idx: Vec<u32> = (0..n).flat_map(|q| [0, 1, 2, 2, 1, 3].map(|i| q * 4 + i)).collect();
            let buffer = wgpu::util::DeviceExt::create_buffer_init(
                &self.device,
                &wgpu::util::BufferInitDescriptor { label: Some("quad indices"), contents: bytemuck::cast_slice(&idx), usage: wgpu::BufferUsages::INDEX },
            );
            self.indices = Some((buffer, n));
        }
    }

    /// Draws `scene` into the game texture and, with a surface, presents it in
    /// the letterboxed `canvas` at `game_at`, with `controls` (when they changed) on top.
    pub fn frame(&mut self, scene: &Scene, canvas: (u32, u32), game_at: (u32, u32), controls: Option<&Pixmap>) {
        let _span = tracing::debug_span!("frame").entered();
        self.sync_images(scene);
        self.game_target(scene.size);
        if let Some(px) = controls {
            let size = (px.width(), px.height());
            match &self.controls {
                Some((tex, s)) if *s == size => write(&self.queue, &tex.texture, px),
                _ => {
                    let tex = upload(&self.device, &self.queue, &self.layout, &self.linear, px, wgpu::TextureUsages::empty());
                    self.controls = Some((tex, size));
                }
            }
        }
        let mut verts = Vec::with_capacity(scene.draws.len() * 4 + 8);
        let mut keys = Vec::with_capacity(scene.draws.len());
        for draw in &scene.draws {
            if let Some(q) = quad(draw, scene.size) {
                verts.extend_from_slice(&q);
                keys.push(key(draw));
            }
        }
        let scene_quads = keys.len();
        let present = self.surface.as_ref().map(|(_, c)| (c.width, c.height));
        if let Some(window) = present {
            let v = letterbox(canvas, window);
            let place = |x: f32, y: f32, w: f32, h: f32| {
                let at = |px: f32, py: f32| {
                    let (wx, wy) = (v.x + px / canvas.0 as f32 * v.w, v.y + py / canvas.1 as f32 * v.h);
                    [wx / window.0 as f32 * 2.0 - 1.0, 1.0 - wy / window.1 as f32 * 2.0]
                };
                let c = [1.0; 4];
                [
                    Vertex { pos: at(x, y), uv: [0.0, 0.0], color: c },
                    Vertex { pos: at(x + w, y), uv: [1.0, 0.0], color: c },
                    Vertex { pos: at(x, y + h), uv: [0.0, 1.0], color: c },
                    Vertex { pos: at(x + w, y + h), uv: [1.0, 1.0], color: c },
                ]
            };
            verts.extend_from_slice(&place(game_at.0 as f32, game_at.1 as f32, scene.size.0 as f32, scene.size.1 as f32));
            verts.extend_from_slice(&place(0.0, 0.0, canvas.0 as f32, canvas.1 as f32));
        }
        self.buffers(&verts);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if let (Some((_, view, _)), Some((vb, _)), Some((ib, _))) = (&self.game, &self.vertices, &self.indices) {
            let mut pass = begin(&mut encoder, view);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            for batch in batches(&keys) {
                let tex = match batch.key.0 {
                    TexKey::White => &self.white,
                    TexKey::Image(ptr) => match self.images.get(&ptr) {
                        Some((_, t)) => t,
                        None => continue,
                    },
                };
                let Some(pipeline) = self.scene_pipelines.get(&batch.key.1) else { continue };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &tex.bind, &[]);
                let (a, b) = (batch.range.start as u32 * 6, batch.range.end as u32 * 6);
                pass.draw_indexed(a..b, 0, 0..1);
            }
        }
        let mut output = None;
        if let Some((surface, config)) = &self.surface {
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => output = Some(t),
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    tracing::debug!("surface outdated; reconfiguring");
                    surface.configure(&self.device, config);
                }
                other => tracing::debug!(?other, "no surface texture this frame"),
            }
        }
        if let (Some(out), Some((vb, _)), Some((ib, _)), Some((game, _, _))) = (&output, &self.vertices, &self.indices, &self.game) {
            let view = out.texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut pass = begin(&mut encoder, &view);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.present_pipeline);
            let first = scene_quads as u32 * 6;
            pass.set_bind_group(0, &game.bind, &[]);
            pass.draw_indexed(first..first + 6, 0, 0..1);
            if let Some((tex, _)) = &self.controls {
                pass.set_bind_group(0, &tex.bind, &[]);
                pass.draw_indexed(first + 6..first + 12, 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
        if let Some(out) = output {
            out.present();
        }
    }

    /// Draws `scene` headless and reads the game texture back (parity tests).
    #[cfg(test)]
    pub fn render_offscreen(&mut self, scene: &Scene) -> Option<Pixmap> {
        self.frame(scene, scene.size, (0, 0), None);
        let (game, _, (w, h)) = self.game.as_ref()?;
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readback") });
        encoder.copy_texture_to_buffer(
            game.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = slice.get_mapped_range();
        let mut out = Pixmap::new(*w, *h)?;
        for (y, chunk) in data.chunks(row as usize).take(*h as usize).enumerate() {
            let dst = &mut out.data_mut()[y * (*w as usize) * 4..(y + 1) * (*w as usize) * 4];
            dst.copy_from_slice(&chunk[..*w as usize * 4]);
        }
        Some(out)
    }
}

fn begin<'e>(encoder: &'e mut wgpu::CommandEncoder, view: &'e wgpu::TextureView) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("draw"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, view: &wgpu::TextureView, sampler: &wgpu::Sampler) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sprite"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// A texture holding `px` (premultiplied RGBA8, as tiny-skia keeps it).
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, px: &Pixmap, extra: wgpu::TextureUsages) -> Tex {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("image"),
        size: wgpu::Extent3d { width: px.width(), height: px.height(), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: GAME_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | extra,
        view_formats: &[],
    });
    write(queue, &texture, px);
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind = bind(device, layout, &view, sampler);
    Tex { texture, bind }
}

fn write(queue: &wgpu::Queue, texture: &wgpu::Texture, px: &Pixmap) {
    queue.write_texture(
        texture.as_image_copy(),
        px.data(),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(px.width() * 4), rows_per_image: None },
        wgpu::Extent3d { width: px.width(), height: px.height(), depth_or_array_layers: 1 },
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tiny_skia::{Pixmap, Rect, Transform};
    use wolf_runtime::{Blend, Draw, Region};

    use super::{TexKey, Viewport, batches, key, letterbox, quad, window_to_canvas};

    fn image(w: u32, h: u32) -> Arc<Pixmap> {
        Arc::new(Pixmap::new(w, h).expect("pixmap"))
    }

    fn draw(img: &Arc<Pixmap>, blend: Blend) -> Draw {
        Draw::Image { region: Region::whole(Arc::clone(img)), transform: Transform::identity(), opacity: 1.0, blend }
    }

    #[test]
    fn letterbox_fits_and_centers() {
        assert_eq!(letterbox((1600, 720), (1000, 1000)), Viewport { x: 0.0, y: 275.0, w: 1000.0, h: 450.0 });
        assert_eq!(letterbox((100, 100), (300, 100)), Viewport { x: 100.0, y: 0.0, w: 100.0, h: 100.0 });
    }

    #[test]
    fn window_to_canvas_inverts_letterbox() {
        let v = letterbox((1600, 720), (1000, 1000));
        assert_eq!(window_to_canvas(&v, (1600, 720), (500.0, 500.0)), (800.0, 360.0));
        assert_eq!(window_to_canvas(&v, (1600, 720), (0.0, 275.0)), (0.0, 0.0));
    }

    #[test]
    fn quad_maps_region_uvs_and_corners() {
        let img = image(4, 2);
        let d = Draw::Image {
            region: Region { image: img, x: 2, y: 0, w: 2, h: 1 },
            transform: Transform::from_translate(10.0, 0.0),
            opacity: 0.5,
            blend: Blend::Normal,
        };
        let q = quad(&d, (20, 10)).expect("visible");
        // top-left: pixel (10,0) → clip (0,1); uv (0.5,0)
        assert_eq!(q[0].pos, [0.0, 1.0]);
        assert_eq!(q[0].uv, [0.5, 0.0]);
        // bottom-right: pixel (12,1) → clip (0.2, 0.8); uv (1, 0.5)
        assert!((q[3].pos[0] - 0.2).abs() < 1e-6 && (q[3].pos[1] - 0.8).abs() < 1e-6);
        assert_eq!(q[3].uv, [1.0, 0.5]);
        assert_eq!(q[0].color, [0.5; 4]);
        let fill = Draw::Fill { rect: Rect::from_xywh(0.0, 0.0, 10.0, 10.0).expect("rect"), color: [255, 0, 0, 128] };
        let f = quad(&fill, (20, 10)).expect("visible");
        let a = 128.0 / 255.0;
        assert_eq!(f[0].color, [a, 0.0, 0.0, a]);
    }

    #[test]
    fn quad_skips_invisible() {
        let img = image(2, 2);
        let mut d = draw(&img, Blend::Normal);
        if let Draw::Image { opacity, .. } = &mut d {
            *opacity = 0.0;
        }
        assert!(quad(&d, (10, 10)).is_none());
        let nan = Draw::Image { region: Region::whole(img), transform: Transform::from_scale(f32::NAN, 1.0), opacity: 1.0, blend: Blend::Normal };
        assert!(quad(&nan, (10, 10)).is_none());
    }

    #[test]
    fn batches_merge_same_texture_and_blend_only() {
        let (a, b) = (image(1, 1), image(1, 1));
        let draws = [draw(&a, Blend::Normal), draw(&a, Blend::Normal), draw(&a, Blend::Add), draw(&b, Blend::Add)];
        let keys: Vec<_> = draws.iter().map(key).collect();
        let runs: Vec<_> = batches(&keys).into_iter().map(|b| (b.key.1, b.range)).collect();
        assert_eq!(runs, vec![(Blend::Normal, 0..2), (Blend::Add, 2..3), (Blend::Add, 3..4)]);
        assert_eq!(key(&Draw::Fill { rect: Rect::from_xywh(0.0, 0.0, 1.0, 1.0).expect("rect"), color: [0; 4] }).0, TexKey::White);
    }

    /// Mean and max absolute channel difference between two same-size pixmaps.
    pub(crate) fn diff(a: &Pixmap, b: &Pixmap) -> (f64, u8) {
        let (mut sum, mut max) = (0u64, 0u8);
        for (x, y) in a.data().iter().zip(b.data()) {
            let d = x.abs_diff(*y);
            sum += u64::from(d);
            max = max.max(d);
        }
        (sum as f64 / a.data().len().max(1) as f64, max)
    }

    #[test]
    fn gpu_matches_cpu_on_blends() {
        let Some(mut gpu) = super::Gpu::headless() else {
            eprintln!("no GPU adapter; skipped");
            return;
        };
        let mut img = Pixmap::new(8, 8).expect("pixmap");
        for (i, px) in img.pixels_mut().iter_mut().enumerate() {
            *px = tiny_skia::ColorU8::from_rgba((i * 4) as u8, 200 - i as u8, 90, 255).premultiply();
        }
        let img = Arc::new(img);
        let mut scene = wolf_runtime::Scene::new((32, 32));
        scene.push(Draw::Fill { rect: Rect::from_xywh(0.0, 0.0, 32.0, 32.0).expect("rect"), color: [40, 60, 80, 255] });
        for (i, blend) in [Blend::Normal, Blend::Add, Blend::Multiply].into_iter().enumerate() {
            let transform = Transform::from_row(2.0, 0.0, 0.0, 2.0, (i * 10) as f32, (i * 8) as f32);
            scene.push(Draw::Image { region: Region { image: Arc::clone(&img), x: 2, y: 2, w: 4, h: 4 }, transform, opacity: 0.75, blend });
        }
        scene.push(Draw::Fill { rect: Rect::from_xywh(4.0, 20.0, 20.0, 6.0).expect("rect"), color: [255, 255, 255, 100] });
        let gpu_px = gpu.render_offscreen(&scene).expect("readback");
        let mut cpu_px = Pixmap::new(32, 32).expect("pixmap");
        cpu_px.fill(tiny_skia::Color::BLACK);
        wolf_runtime::rasterize(&scene, &mut cpu_px);
        let (mean, max) = diff(&gpu_px, &cpu_px);
        assert!(mean < 1.0 && max <= 3, "mean {mean} max {max}");
    }

    /// Title screen of a real game: GPU output matches the CPU, and the frame is cheap.
    /// Needs `WOLF_TEST_GPU=1` and `WOLF_TEST_EXTRACTED=<extracted game folder>`.
    #[test]
    fn real_game_frame_matches_cpu_and_is_fast() {
        let (Some(_), Some(dir)) = (std::env::var_os("WOLF_TEST_GPU"), std::env::var_os("WOLF_TEST_EXTRACTED")) else { return };
        let Some(mut gpu) = super::Gpu::headless() else { return };
        let dir = std::path::PathBuf::from(dir);
        let fs = wolf_vfs::GameFs::open(&dir).expect("game");
        let project = wolf_data::Project::load(|p| wolf_runtime::Files::read(&fs, p)).expect("project");
        let start = project.start().expect("start");
        let opts = wolf_runtime::RuntimeOptions { start, hero: None, screen: project.info.screen };
        let mut rt = wolf_runtime::Runtime::new(Box::new(fs), &project, &opts).expect("runtime");
        rt.set_fonts(wolf_runtime::Fonts::load(&[dir.as_path(), &dir.join("Data")], &project.info.font));
        for tick in 0..700 {
            rt.update(if tick == 600 { wolf_runtime::Buttons::CONFIRM } else { wolf_runtime::Buttons::empty() });
        }
        let mut scene = wolf_runtime::Scene::default();
        rt.scene(&mut scene);
        let gpu_px = gpu.render_offscreen(&scene).expect("readback");
        let (w, h) = rt.screen();
        let mut cpu_px = Pixmap::new(w, h).expect("pixmap");
        rt.render(&mut cpu_px);
        let (mean, max) = diff(&gpu_px, &cpu_px);
        eprintln!("parity: mean {mean:.3} max {max}");
        assert!(mean < 2.0, "mean {mean} max {max}");
        let frames = 120;
        let t = std::time::Instant::now();
        for _ in 0..frames {
            rt.update(wolf_runtime::Buttons::empty());
            rt.scene(&mut scene);
            gpu.frame(&scene, scene.size, (0, 0), None);
        }
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let per = t.elapsed() / frames;
        eprintln!("cpu per frame (update + scene + submit): {per:?}");
        let t = std::time::Instant::now();
        for _ in 0..10 {
            rt.render(&mut cpu_px);
        }
        eprintln!("old cpu render per frame: {:?}", t.elapsed() / 10);
    }
}
