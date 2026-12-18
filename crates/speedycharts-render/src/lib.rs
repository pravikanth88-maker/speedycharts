//! wgpu rendering for SpeedyCharts.
//!
//! Owns the device and surface, reports which backend and adapter are in use,
//! survives resizes, notices device loss, and draws chart frames: candles and volume
//! from bar chunks uploaded once, plus pixel-space rectangles for the grid and
//! crosshair. Text is drawn by the host on a 2D layer (ARCHITECTURE.md 6.3, phase 1).
//! See docs/ARCHITECTURE.md section 6.
//!
//! Bars live in chunks. Each chunk stores bar positions relative to its own first bar
//! and prices relative to its own origin, and each draw gets its own camera uniform
//! (a dynamic offset into one uniform buffer), so f32 stays precise for any series
//! length and price level (ARCHITECTURE.md 5.3, 5.5).

use std::sync::{Arc, Mutex};

/// Information about the GPU path actually in use, shown in the debug overlay.
#[derive(Clone, Debug, Default)]
pub struct RendererInfo {
    /// "WebGPU", "WebGL2", "Vulkan", "Dx12", "Metal", …
    pub backend: String,
    pub adapter: String,
    pub driver: String,
    pub surface_format: String,
}

/// One bar as uploaded to the GPU: position (in bars, relative to the chunk's first bar)
/// and prices relative to the chunk's price origin.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BarInstance {
    pub index: f32,
    pub open: f32,
    pub high: f32,
    pub low: f32,
    pub close: f32,
    pub volume: f32,
}

/// One point of a line series as uploaded to the GPU: position (in bars, relative to
/// the chunk's first bar), value relative to the chunk's origin, and 1 if the point
/// exists (0 leaves a gap).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LinePoint {
    pub index: f32,
    pub value: f32,
    pub valid: f32,
}

/// Values above this (in magnitude) in a series chunk are gaps.
pub const SERIES_GAP: f32 = 3.0e38;

/// An axis-aligned rectangle in physical pixels of the canvas, with an RGBA colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: [f32; 4],
}

/// Camera and style for the bar pipelines. Coordinates are clip space of the plot viewport.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ViewUniform {
    /// clip_x = index * x_scale + x_offset; clip_y = rel_price * y_scale + y_offset
    pub xform: [f32; 4],
    /// body half-width, wick half-width, minimum height, volume y scale (clip units)
    pub widths: [f32; 4],
    /// volume base y (clip), canvas width px, canvas height px, unused
    pub misc: [f32; 4],
    pub up: [f32; 4],
    pub down: [f32; 4],
    pub vol_up: [f32; 4],
    pub vol_down: [f32; 4],
    /// bar style (0 candles, 1 hollow candles, 2 OHLC bars), OHLC line half-width
    /// (clip x), OHLC tick thickness (clip y), fill mode (0 area gradient, 1 baseline)
    pub style: [f32; 4],
    /// line half-thickness (px), viewport width (px), viewport height (px),
    /// fill base (clip y)
    pub line: [f32; 4],
    pub line_color: [f32; 4],
    /// Area: colour at the line. Baseline: colour above the base.
    pub fill_top: [f32; 4],
    /// Area: colour at the base. Baseline: colour below the base.
    pub fill_bottom: [f32; 4],
    /// 1 for a log price axis, the chunk's value origin, and for series draws the
    /// bar-index step between points and the bar index (in chunk coordinates) of the
    /// draw's first point
    pub yaxis: [f32; 4],
}

/// Bar drawing styles, matching `ViewUniform::style[0]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarStyle {
    #[default]
    Candles,
    /// Rising bars as outlines, falling bars filled.
    Hollow,
    /// Classic OHLC bars: high–low line with open tick left and close tick right.
    Ohlc,
}

impl BarStyle {
    pub fn code(self) -> f32 {
        match self {
            BarStyle::Candles => 0.0,
            BarStyle::Hollow => 1.0,
            BarStyle::Ohlc => 2.0,
        }
    }
}

/// What one draw renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawKind {
    /// Bars from a bar chunk, in the style given by `ViewUniform::style`.
    Bars,
    /// Volume histogram from a bar chunk.
    Volume,
    /// Line stroke from a line chunk; instance i is the segment from point i to i + 1.
    Line,
    /// Area or baseline fill from a line chunk, same instances as `Line`.
    Fill,
    /// Line stroke from a series chunk (one value per point; positions from
    /// `ViewUniform::yaxis`). Instance i is the segment from point i to i + 1.
    Series,
    /// Histogram from a series chunk: a bar from zero to each value, coloured
    /// `fill_top` (positive) or `fill_bottom` (negative).
    Histogram,
}

/// One instanced draw from one chunk, with its own camera, inside one pane.
#[derive(Clone, Debug)]
pub struct Draw {
    pub kind: DrawKind,
    /// Index into the bar chunks (Bars, Volume), line chunks (Line, Fill) or series
    /// chunks (Series, Histogram).
    pub chunk: u32,
    pub instances: std::ops::Range<u32>,
    pub view: ViewUniform,
    /// Pane rectangle in physical pixels: x, y, width, height. Clip space of the
    /// draw is this rectangle.
    pub viewport: [u32; 4],
}

/// Everything needed to draw one chart frame.
pub struct ChartFrame<'a> {
    pub clear: [f64; 4],
    /// Camera for the pixel-space rectangles (only the canvas size is read).
    pub canvas: ViewUniform,
    /// Drawn in order, between `back` and `front`.
    pub draws: &'a [Draw],
    /// Drawn before the bars (grid).
    pub back: &'a [Rect],
    /// Drawn after the bars (crosshair, separators).
    pub front: &'a [Rect],
}

#[derive(Debug)]
pub enum RenderError {
    NoAdapter(String),
    Device(String),
    Surface(String),
    DeviceLost(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::NoAdapter(m) => write!(f, "no suitable GPU adapter: {m}"),
            RenderError::Device(m) => write!(f, "could not create GPU device: {m}"),
            RenderError::Surface(m) => write!(f, "surface error: {m}"),
            RenderError::DeviceLost(m) => write!(f, "GPU device lost: {m}"),
        }
    }
}

impl std::error::Error for RenderError {}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    candle_pipeline: wgpu::RenderPipeline,
    volume_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    fill_pipeline: wgpu::RenderPipeline,
    series_pipeline: wgpu::RenderPipeline,
    histogram_pipeline: wgpu::RenderPipeline,
    rect_pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    /// Uniform slots: slot 0 is the canvas camera, slot i + 1 is draw i.
    uniform_slots: u64,
    uniform_stride: u64,
    uniform_staging: Vec<u8>,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    chunks: Vec<(wgpu::Buffer, u32)>,
    line_chunks: Vec<(wgpu::Buffer, u32)>,
    /// Indicator data; slots are reused after removal.
    series_chunks: Vec<Option<(wgpu::Buffer, u32)>>,
    rect_buffer: wgpu::Buffer,
    rect_capacity: u64,
    info: RendererInfo,
    lost: Arc<Mutex<Option<String>>>,
}

impl Renderer {
    /// Create a renderer for an already-created surface.
    ///
    /// The caller picks the instance and surface because that is platform specific
    /// (OffscreenCanvas in a worker, a canvas element on the main thread, a native window).
    pub async fn new(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| RenderError::NoAdapter(e.to_string()))?;

        let ainfo = adapter.get_info();
        let backend = match ainfo.backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU".to_string(),
            wgpu::Backend::Gl if cfg!(target_arch = "wasm32") => "WebGL2".to_string(),
            other => format!("{other:?}"),
        };

        // Ask only for what WebGL2 can give, so both web backends behave the same.
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("SpeedyCharts"),
                required_limits: limits,
                ..Default::default()
            })
            .await
            .map_err(|e| RenderError::Device(e.to_string()))?;

        let lost: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        {
            let lost = lost.clone();
            device.set_device_lost_callback(move |reason, message| {
                if let Ok(mut slot) = lost.lock() {
                    *slot = Some(format!("{reason:?}: {message}"));
                }
            });
        }

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.remove_srgb_suffix() == *f)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| RenderError::Surface("surface reports no formats".into()))?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            color_space: wgpu::SurfaceColorSpace::Auto,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/chart.wgsl"));
        let view_size = std::mem::size_of::<ViewUniform>() as u64;
        let align = device.limits().min_uniform_buffer_offset_alignment as u64;
        let uniform_stride = view_size.div_ceil(align) * align;
        let uniform_slots = 16u64;
        let uniform = Self::uniform_buffer(&device, uniform_slots * uniform_stride);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(view_size),
                },
                count: None,
            }],
        });
        let bind_group = Self::view_bind_group(&device, &bgl, &uniform);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("chart"),
            bind_group_layouts: &[Some(&bgl)],
            ..Default::default()
        });

        let bar_attrs = wgpu::vertex_attr_array![0 => Float32, 1 => Float32x4, 2 => Float32];
        let bar_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BarInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &bar_attrs,
        };
        let rect_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let rect_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Rect>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &rect_attrs,
        };
        // A line chunk is bound twice, the second time one point later, so instance i
        // sees points i and i + 1.
        let point_a = wgpu::vertex_attr_array![0 => Float32x3];
        let point_b = wgpu::vertex_attr_array![1 => Float32x3];
        let point_layout = |attributes| wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LinePoint>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes,
        };
        let segment = [Some(point_layout(&point_a)), Some(point_layout(&point_b))];
        let value_a = wgpu::vertex_attr_array![0 => Float32];
        let value_b = wgpu::vertex_attr_array![1 => Float32];
        let value_layout = |attributes| wgpu::VertexBufferLayout {
            array_stride: 4,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes,
        };
        let series_segment = [Some(value_layout(&value_a)), Some(value_layout(&value_b))];
        let make = |label: &str,
                    entry: &str,
                    fragment: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let candle_pipeline = make(
            "candles",
            "vs_candle",
            "fs_main",
            &[Some(bar_layout.clone())],
        );
        let volume_pipeline = make(
            "volume",
            "vs_volume",
            "fs_main",
            &[Some(bar_layout.clone())],
        );
        let line_pipeline = make("line", "vs_line", "fs_main", &segment);
        let fill_pipeline = make("fill", "vs_fill", "fs_fill", &segment);
        let series_pipeline = make("series", "vs_series", "fs_main", &series_segment);
        let histogram_pipeline = make(
            "histogram",
            "vs_histogram",
            "fs_main",
            &[Some(value_layout(&value_a))],
        );
        let rect_pipeline = make("rects", "vs_rect", "fs_main", &[Some(rect_layout)]);
        let rect_capacity = 256u64;
        let rect_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rects"),
            size: rect_capacity * std::mem::size_of::<Rect>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let info = RendererInfo {
            backend,
            adapter: ainfo.name.clone(),
            driver: format!("{} {}", ainfo.driver, ainfo.driver_info)
                .trim()
                .to_string(),
            surface_format: format!("{format:?}"),
        };
        log::info!("SpeedyCharts renderer: {info:?}");

        Ok(Self {
            surface,
            device,
            queue,
            config,
            candle_pipeline,
            volume_pipeline,
            line_pipeline,
            fill_pipeline,
            series_pipeline,
            histogram_pipeline,
            rect_pipeline,
            uniform,
            uniform_slots,
            uniform_stride,
            uniform_staging: Vec::new(),
            bgl,
            bind_group,
            chunks: Vec::new(),
            line_chunks: Vec::new(),
            series_chunks: Vec::new(),
            rect_buffer,
            rect_capacity,
            info,
            lost,
        })
    }

    pub fn info(&self) -> &RendererInfo {
        &self.info
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Set when the browser or driver took the GPU device away.
    pub fn device_lost(&self) -> Option<String> {
        self.lost.lock().ok().and_then(|g| g.clone())
    }

    /// Reconfigure the surface for a new size in physical pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = (width.max(1), height.max(1));
        if (w, h) == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    fn uniform_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view uniforms"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn view_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniform,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<ViewUniform>() as u64),
                }),
            }],
        })
    }

    fn upload<T: bytemuck::Pod>(&self, label: &str, items: &[T]) -> (wgpu::Buffer, u32) {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            // Room for one extra element, so a second binding can start one later.
            size: (std::mem::size_of_val(items) + std::mem::size_of::<T>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !items.is_empty() {
            self.queue
                .write_buffer(&buffer, 0, bytemuck::cast_slice(items));
        }
        (buffer, items.len() as u32)
    }

    /// Replace all bar chunks. Done once per dataset, not per frame; chunk `i` of the
    /// slice is referred to as `Draw::chunk == i` for bar and volume draws.
    pub fn set_chunks(&mut self, chunks: &[Vec<BarInstance>]) {
        self.chunks = chunks.iter().map(|c| self.upload("bar chunk", c)).collect();
    }

    /// Replace all line chunks (for line and fill draws). Each chunk should repeat the
    /// next chunk's first point at its end, so lines continue across chunks.
    pub fn set_line_chunks(&mut self, chunks: &[Vec<LinePoint>]) {
        self.line_chunks = chunks
            .iter()
            .map(|c| self.upload("line chunk", c))
            .collect();
    }

    /// Upload one series chunk (indicator values relative to an origin, `SERIES_GAP`
    /// for gaps) and return its id for `Draw::chunk`. A chunk should repeat the next
    /// chunk's first value at its end, so lines continue across chunks.
    pub fn add_series_chunk(&mut self, values: &[f32]) -> u32 {
        let entry = Some(self.upload("series chunk", values));
        if let Some(i) = self.series_chunks.iter().position(Option::is_none) {
            self.series_chunks[i] = entry;
            i as u32
        } else {
            self.series_chunks.push(entry);
            (self.series_chunks.len() - 1) as u32
        }
    }

    /// Free a series chunk; its id may be reused.
    pub fn remove_series_chunk(&mut self, id: u32) {
        if let Some(slot) = self.series_chunks.get_mut(id as usize) {
            *slot = None;
        }
    }

    /// Write slot 0 (canvas camera) and one slot per draw, growing the buffer if needed.
    fn write_uniforms(&mut self, frame: &ChartFrame<'_>) {
        let slots = 1 + frame.draws.len() as u64;
        if slots > self.uniform_slots {
            self.uniform_slots = slots.next_power_of_two();
            self.uniform =
                Self::uniform_buffer(&self.device, self.uniform_slots * self.uniform_stride);
            self.bind_group = Self::view_bind_group(&self.device, &self.bgl, &self.uniform);
        }
        let stride = self.uniform_stride as usize;
        self.uniform_staging.clear();
        self.uniform_staging.resize(slots as usize * stride, 0);
        let views = std::iter::once(&frame.canvas).chain(frame.draws.iter().map(|d| &d.view));
        for (i, v) in views.enumerate() {
            let bytes = bytemuck::bytes_of(v);
            self.uniform_staging[i * stride..i * stride + bytes.len()].copy_from_slice(bytes);
        }
        self.queue
            .write_buffer(&self.uniform, 0, &self.uniform_staging);
    }

    pub fn render(&mut self, frame: &ChartFrame<'_>) -> Result<(), RenderError> {
        if let Some(reason) = self.device_lost() {
            return Err(RenderError::DeviceLost(reason));
        }
        self.write_uniforms(frame);

        let rect_count = (frame.back.len() + frame.front.len()) as u64;
        if rect_count > self.rect_capacity {
            self.rect_capacity = rect_count.next_power_of_two();
            self.rect_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rects"),
                size: self.rect_capacity * std::mem::size_of::<Rect>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let rect_size = std::mem::size_of::<Rect>() as u64;
        if !frame.back.is_empty() {
            self.queue
                .write_buffer(&self.rect_buffer, 0, bytemuck::cast_slice(frame.back));
        }
        if !frame.front.is_empty() {
            self.queue.write_buffer(
                &self.rect_buffer,
                frame.back.len() as u64 * rect_size,
                bytemuck::cast_slice(frame.front),
            );
        }

        let target = self.acquire()?;
        let view = target
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let [r, g, b, a] = frame.clear;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, &self.bind_group, &[0]);
            let (cw, ch) = (self.config.width, self.config.height);

            if !frame.back.is_empty() {
                pass.set_pipeline(&self.rect_pipeline);
                pass.set_vertex_buffer(0, self.rect_buffer.slice(..));
                pass.draw(0..6, 0..frame.back.len() as u32);
            }

            let mut current: Option<DrawKind> = None;
            let mut viewport: Option<[u32; 4]> = None;
            let point = std::mem::size_of::<LinePoint>() as u64;
            for (i, d) in frame.draws.iter().enumerate() {
                let [vx, vy, vw, vh] = d.viewport;
                let vw = vw.min(cw.saturating_sub(vx));
                let vh = vh.min(ch.saturating_sub(vy));
                if vw == 0 || vh == 0 {
                    continue;
                }
                let chunk = match d.kind {
                    DrawKind::Bars | DrawKind::Volume => self.chunks.get(d.chunk as usize),
                    DrawKind::Line | DrawKind::Fill => self.line_chunks.get(d.chunk as usize),
                    DrawKind::Series | DrawKind::Histogram => self
                        .series_chunks
                        .get(d.chunk as usize)
                        .and_then(Option::as_ref),
                };
                let needs_next =
                    matches!(d.kind, DrawKind::Line | DrawKind::Fill | DrawKind::Series) as u32;
                let Some((buffer, count)) = chunk else {
                    continue;
                };
                let end = d.instances.end.min(count.saturating_sub(needs_next));
                let start = d.instances.start.min(end);
                if start >= end {
                    continue;
                }
                if viewport != Some([vx, vy, vw, vh]) {
                    pass.set_viewport(vx as f32, vy as f32, vw as f32, vh as f32, 0.0, 1.0);
                    pass.set_scissor_rect(vx, vy, vw, vh);
                    viewport = Some([vx, vy, vw, vh]);
                }
                if current != Some(d.kind) {
                    pass.set_pipeline(match d.kind {
                        DrawKind::Bars => &self.candle_pipeline,
                        DrawKind::Volume => &self.volume_pipeline,
                        DrawKind::Line => &self.line_pipeline,
                        DrawKind::Fill => &self.fill_pipeline,
                        DrawKind::Series => &self.series_pipeline,
                        DrawKind::Histogram => &self.histogram_pipeline,
                    });
                    current = Some(d.kind);
                }
                let offset = ((i as u64 + 1) * self.uniform_stride) as u32;
                pass.set_bind_group(0, &self.bind_group, &[offset]);
                let vertices = match d.kind {
                    DrawKind::Bars => 36,
                    _ => 6,
                };
                if matches!(d.kind, DrawKind::Series | DrawKind::Histogram) {
                    // Bound from the first point, so instances count from zero on every
                    // backend (WebGL2 has no base instance); the uniform says where
                    // the first point sits.
                    let first = start as u64 * 4;
                    pass.set_vertex_buffer(0, buffer.slice(first..));
                    if needs_next == 1 {
                        pass.set_vertex_buffer(1, buffer.slice(first + 4..));
                    }
                    pass.draw(0..vertices, 0..end - start);
                    continue;
                }
                pass.set_vertex_buffer(0, buffer.slice(..));
                if needs_next == 1 {
                    pass.set_vertex_buffer(1, buffer.slice(point..));
                }
                pass.draw(0..vertices, start..end);
            }
            if viewport.is_some() {
                pass.set_bind_group(0, &self.bind_group, &[0]);
                pass.set_viewport(0.0, 0.0, cw as f32, ch as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, cw, ch);
            }

            if !frame.front.is_empty() {
                let first = frame.back.len() as u32;
                pass.set_pipeline(&self.rect_pipeline);
                pass.set_vertex_buffer(0, self.rect_buffer.slice(..));
                pass.draw(0..6, first..first + frame.front.len() as u32);
            }
        }
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(target);
        Ok(())
    }

    fn acquire(&mut self) -> Result<wgpu::SurfaceTexture, RenderError> {
        use wgpu::CurrentSurfaceTexture as C;
        match self.surface.get_current_texture() {
            C::Success(t) | C::Suboptimal(t) => Ok(t),
            // Outdated surfaces happen on resize and tab switches: reconfigure once and retry.
            C::Outdated | C::Lost | C::Timeout | C::Occluded => {
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    C::Success(t) | C::Suboptimal(t) => Ok(t),
                    _ => Err(RenderError::Surface(
                        "could not acquire a surface texture".into(),
                    )),
                }
            }
            #[allow(unreachable_patterns)]
            _ => Err(RenderError::Surface(
                "could not acquire a surface texture".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader is otherwise only checked when a GPU device is created.
    #[test]
    fn shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(include_str!("shaders/chart.wgsl"))
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(include_str!("shaders/chart.wgsl"))));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("chart.wgsl does not validate");
    }

    #[test]
    fn view_uniform_layout_matches_shader() {
        // 13 vec4<f32> in the WGSL struct.
        assert_eq!(std::mem::size_of::<ViewUniform>(), 13 * 16);
        assert_eq!(std::mem::size_of::<LinePoint>(), 12);
        assert_eq!(std::mem::size_of::<BarInstance>(), 24);
    }
}
