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

pub mod compute;
pub mod plot_gpu;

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

/// An anti-aliased line segment for drawings, in physical pixels. Ends are round, so
/// a zero-length segment is a dot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Segment {
    pub a: [f32; 2],
    pub b: [f32; 2],
    /// Full stroke width, px.
    pub width: f32,
    /// Dash length, px (0 = solid).
    pub dash: f32,
    /// Where a stroke goes on before the start and after the end: the direction halfway
    /// between the two segments, as an angle from this one's, plus 10. 0 for an end.
    pub cuts: [f32; 2],
    pub color: [f32; 4],
}

/// A vertex of a filled triangle for drawings, in physical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShapeVertex {
    pub pos: [f32; 2],
    pub _pad: [f32; 2],
    pub color: [f32; 4],
}

/// Drawings: fills, then segments, clipped to one rectangle (physical px).
#[derive(Clone, Copy, Debug, Default)]
pub struct Shapes<'a> {
    pub tris: &'a [ShapeVertex],
    pub segs: &'a [Segment],
    pub clip: [u32; 4],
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

/// The three kinds of GPU chunk store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    /// [`BarInstance`]s, for `Bars` and `Volume` draws.
    Bars = 0,
    /// [`LinePoint`]s, for `Line` and `Fill` draws.
    Lines = 1,
    /// One f32 per point, for `Series` and `Histogram` draws.
    Series = 2,
}

/// Where chunk data goes. The renderer is one; tests use a plain in-memory one.
pub trait ChunkSink {
    /// Write `items` (elements of `stride` bytes) at element `offset` of chunk `id`,
    /// or of a new chunk when `id` is None, and set its length to `len` elements.
    /// The chunk grows as needed, keeping what is before `offset`. Returns the id.
    fn write_chunk(
        &mut self,
        kind: ChunkKind,
        id: Option<u32>,
        offset: u32,
        items: &[u8],
        stride: u32,
        len: u32,
    ) -> u32;
    /// Free a chunk; its id may be reused.
    fn free_chunk(&mut self, kind: ChunkKind, id: u32);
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
    /// Drawings, between the draws and `front`.
    pub shapes: Shapes<'a>,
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

/// A GPU device, shared by every renderer made with it. Clones are the same device.
#[derive(Clone)]
pub struct Gpu {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    lost: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    pub async fn request(
        instance: &wgpu::Instance,
        surface: &wgpu::Surface<'static>,
    ) -> Result<Self, RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| RenderError::NoAdapter(e.to_string()))?;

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
        Ok(Self {
            adapter,
            device,
            queue,
            lost,
        })
    }

    pub fn is_lost(&self) -> bool {
        self.lost.lock().is_ok_and(|l| l.is_some())
    }
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    msaa_samples: u32,
    msaa_texture: Option<wgpu::Texture>,
    candle_pipeline: wgpu::RenderPipeline,
    volume_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    fill_pipeline: wgpu::RenderPipeline,
    series_pipeline: wgpu::RenderPipeline,
    histogram_pipeline: wgpu::RenderPipeline,
    rect_pipeline: wgpu::RenderPipeline,
    seg_pipeline: wgpu::RenderPipeline,
    tri_pipeline: wgpu::RenderPipeline,
    plot: Option<plot_gpu::PlotPipeline>,
    shape_buffer: wgpu::Buffer,
    shape_capacity: u64,
    uniform: wgpu::Buffer,
    /// Uniform slots: slot 0 is the canvas camera, slot i + 1 is draw i.
    uniform_slots: u64,
    uniform_stride: u64,
    uniform_staging: Vec<u8>,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    /// Chunk stores by [`ChunkKind`]: buffer and length in elements. Slots are
    /// reused after a chunk is freed.
    stores: [Vec<Option<(wgpu::Buffer, u32)>>; 3],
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
        let gpu = Gpu::request(instance, &surface).await?;
        Self::with_gpu(&gpu, surface, width, height)
    }

    /// As [`Renderer::new`], on a device other renderers may use too. The surface must
    /// come from the instance the device does.
    pub fn with_gpu(
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let Gpu {
            adapter,
            device,
            queue,
            lost,
        } = gpu.clone();
        let ainfo = adapter.get_info();
        let backend = match ainfo.backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU".to_string(),
            wgpu::Backend::Gl if cfg!(target_arch = "wasm32") => "WebGL2".to_string(),
            other => format!("{other:?}"),
        };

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

        // Enable 4x MSAA on WebGPU and native GPU backends; keep 1x on WebGL2 for compatibility.
        let msaa_samples = if matches!(ainfo.backend, wgpu::Backend::Gl) {
            1
        } else {
            let flags = adapter.get_texture_format_features(format).flags;
            if flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4) {
                4
            } else {
                1
            }
        };
        let msaa_texture =
            Self::make_msaa_texture(&device, format, config.width, config.height, msaa_samples);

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
                multisample: wgpu::MultisampleState {
                    count: msaa_samples,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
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
        let line_pipeline = make("line", "vs_line", "fs_line_aa", &segment);
        let fill_pipeline = make("fill", "vs_fill", "fs_fill", &segment);
        let series_pipeline = make("series", "vs_series", "fs_line_aa", &series_segment);
        let histogram_pipeline = make(
            "histogram",
            "vs_histogram",
            "fs_main",
            &[Some(value_layout(&value_a))],
        );
        let rect_pipeline = make("rects", "vs_rect", "fs_main", &[Some(rect_layout)]);
        let seg_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let seg_pipeline = make(
            "segments",
            "vs_seg",
            "fs_seg",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Segment>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &seg_attrs,
            })],
        );
        let tri_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let tri_pipeline = make(
            "triangles",
            "vs_tri",
            "fs_main",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<ShapeVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &tri_attrs,
            })],
        );
        let shape_capacity = 64 * 1024u64;
        let shape_buffer = Self::shape_buffer(&device, shape_capacity);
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
            msaa_samples,
            msaa_texture,
            candle_pipeline,
            volume_pipeline,
            line_pipeline,
            fill_pipeline,
            series_pipeline,
            histogram_pipeline,
            rect_pipeline,
            seg_pipeline,
            tri_pipeline,
            plot: None,
            shape_buffer,
            shape_capacity,
            uniform,
            uniform_slots,
            uniform_stride,
            uniform_staging: Vec::new(),
            bgl,
            bind_group,
            stores: [Vec::new(), Vec::new(), Vec::new()],
            rect_buffer,
            rect_capacity,
            info,
            lost,
        })
    }

    fn make_msaa_texture(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        samples: u32,
    ) -> Option<wgpu::Texture> {
        if samples <= 1 {
            return None;
        }
        Some(device.create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa-color"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        }))
    }

    pub fn msaa_samples(&self) -> u32 {
        self.msaa_samples
    }

    /// The widest or tallest canvas the GPU can paint, px.
    pub fn max_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    fn shape_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shapes"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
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
        self.msaa_texture =
            Self::make_msaa_texture(&self.device, self.config.format, w, h, self.msaa_samples);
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

    /// Chunks currently held, per kind (for tests and the debug overlay).
    pub fn chunk_count(&self, kind: ChunkKind) -> usize {
        self.stores[kind as usize].iter().flatten().count()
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

        // Fills first, segments after them in the same buffer.
        let shapes = &frame.shapes;
        let tri_bytes = std::mem::size_of_val(shapes.tris) as u64;
        let seg_bytes = std::mem::size_of_val(shapes.segs) as u64;
        let seg_offset = tri_bytes.div_ceil(256) * 256;
        if seg_offset + seg_bytes > self.shape_capacity {
            self.shape_capacity = (seg_offset + seg_bytes).next_power_of_two();
            self.shape_buffer = Self::shape_buffer(&self.device, self.shape_capacity);
        }
        if tri_bytes > 0 {
            self.queue
                .write_buffer(&self.shape_buffer, 0, bytemuck::cast_slice(shapes.tris));
        }
        if seg_bytes > 0 {
            self.queue.write_buffer(
                &self.shape_buffer,
                seg_offset,
                bytemuck::cast_slice(shapes.segs),
            );
        }

        let target = self.acquire()?;
        let view = target
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_view = self
            .msaa_texture
            .as_ref()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        let (color_view, resolve_target) = match msaa_view.as_ref() {
            Some(mv) => (mv, Some(&view)),
            None => (&view, None),
        };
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
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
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
                let kind = match d.kind {
                    DrawKind::Bars | DrawKind::Volume => ChunkKind::Bars,
                    DrawKind::Line | DrawKind::Fill => ChunkKind::Lines,
                    DrawKind::Series | DrawKind::Histogram => ChunkKind::Series,
                };
                let chunk = self.stores[kind as usize]
                    .get(d.chunk as usize)
                    .and_then(Option::as_ref);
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

            let [sx, sy, sw, sh] = shapes.clip;
            let (sw, sh) = (sw.min(cw.saturating_sub(sx)), sh.min(ch.saturating_sub(sy)));
            if (tri_bytes > 0 || seg_bytes > 0) && sw > 0 && sh > 0 {
                pass.set_scissor_rect(sx, sy, sw, sh);
                if tri_bytes > 0 {
                    pass.set_pipeline(&self.tri_pipeline);
                    pass.set_vertex_buffer(0, self.shape_buffer.slice(..tri_bytes));
                    pass.draw(0..shapes.tris.len() as u32, 0..1);
                }
                if seg_bytes > 0 {
                    pass.set_pipeline(&self.seg_pipeline);
                    pass.set_vertex_buffer(
                        0,
                        self.shape_buffer.slice(seg_offset..seg_offset + seg_bytes),
                    );
                    pass.draw(0..6, 0..shapes.segs.len() as u32);
                }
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

    /// Paint a [`plot_gpu::PlotGpuBatch`] over the whole surface.
    pub fn render_plot_batch(&mut self, batch: &plot_gpu::PlotGpuBatch) -> Result<(), RenderError> {
        if std::mem::size_of_val(&batch.tris[..]) as u64 > self.device.limits().max_buffer_size {
            return Err(RenderError::Surface("the plot has too many shapes".into()));
        }
        let target = self.acquire()?;
        let view = target.texture.create_view(&Default::default());
        let msaa_view = self
            .msaa_texture
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        let (color_view, resolve_target) = match &msaa_view {
            Some(mv) => (mv, Some(&view)),
            None => (&view, None),
        };
        let (width, height) = (self.config.width, self.config.height);
        let canvas = plot_gpu::view(batch, width, height);
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&canvas));
        let plot = self.plot.get_or_insert_with(|| {
            plot_gpu::PlotPipeline::new(
                &self.device,
                &self.bgl,
                self.config.format,
                self.msaa_samples,
            )
        });
        let depth = plot.prepare(&self.device, &self.queue, (width, height), &batch.tris);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let [r, g, b, a] = batch.background.map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("plot"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if !batch.tris.is_empty() {
                pass.set_pipeline(&plot.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[0]);
                pass.set_vertex_buffer(0, plot.corners().slice(..));
                pass.draw(0..batch.tris.len() as u32, 0..1);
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

impl ChunkSink for Renderer {
    fn write_chunk(
        &mut self,
        kind: ChunkKind,
        id: Option<u32>,
        offset: u32,
        items: &[u8],
        stride: u32,
        len: u32,
    ) -> u32 {
        let store = &mut self.stores[kind as usize];
        let id = match id {
            Some(id) => id,
            None => match store.iter().position(Option::is_none) {
                Some(i) => i as u32,
                None => {
                    store.push(None);
                    (store.len() - 1) as u32
                }
            },
        };
        let stride = stride as u64;
        let offset_bytes = offset as u64 * stride;
        // Room for one element past the end, so a second binding can start one later.
        let need = (offset_bytes + items.len() as u64).max(len as u64 * stride) + stride;
        let slot = &mut store[id as usize];
        let fits = slot.as_ref().is_some_and(|(b, _)| b.size() >= need);
        if !fits {
            // Grow geometrically so a live tail re-allocates rarely; keep the prefix.
            let old = slot.take();
            let size = old
                .as_ref()
                .map_or(need, |(b, _)| need.max(b.size() * 2))
                .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(match kind {
                    ChunkKind::Bars => "bar chunk",
                    ChunkKind::Lines => "line chunk",
                    ChunkKind::Series => "series chunk",
                }),
                size,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            if let Some((prev, _)) = old {
                let keep = offset_bytes.min(prev.size()) / 4 * 4;
                if keep > 0 {
                    let mut enc =
                        self.device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("chunk grow"),
                            });
                    enc.copy_buffer_to_buffer(&prev, 0, &buffer, 0, keep);
                    self.queue.submit([enc.finish()]);
                }
            }
            *slot = Some((buffer, 0));
        }
        let (buffer, count) = slot.as_mut().expect("just ensured");
        if !items.is_empty() {
            self.queue.write_buffer(buffer, offset_bytes, items);
        }
        *count = len;
        id
    }

    fn free_chunk(&mut self, kind: ChunkKind, id: u32) {
        if let Some(slot) = self.stores[kind as usize].get_mut(id as usize) {
            *slot = None;
        }
    }
}

/// An in-memory [`ChunkSink`], for tests of chunk bookkeeping without a GPU.
#[derive(Default)]
pub struct MemorySink {
    /// Bytes per chunk, per kind; `None` once freed.
    pub stores: [Vec<Option<Vec<u8>>>; 3],
    pub lens: [Vec<u32>; 3],
}

impl MemorySink {
    /// Elements of a chunk, decoded.
    pub fn read<T: bytemuck::Pod>(&self, kind: ChunkKind, id: u32) -> Vec<T> {
        let k = kind as usize;
        let bytes = self.stores[k][id as usize].as_ref().expect("live chunk");
        let n = self.lens[k][id as usize] as usize;
        bytemuck::pod_collect_to_vec::<u8, T>(&bytes[..n * std::mem::size_of::<T>()])
    }

    pub fn live(&self, kind: ChunkKind) -> usize {
        self.stores[kind as usize].iter().flatten().count()
    }
}

impl ChunkSink for MemorySink {
    fn write_chunk(
        &mut self,
        kind: ChunkKind,
        id: Option<u32>,
        offset: u32,
        items: &[u8],
        stride: u32,
        len: u32,
    ) -> u32 {
        let k = kind as usize;
        let id = id.unwrap_or_else(|| match self.stores[k].iter().position(Option::is_none) {
            Some(i) => i as u32,
            None => {
                self.stores[k].push(None);
                self.lens[k].push(0);
                (self.stores[k].len() - 1) as u32
            }
        });
        let buf = self.stores[k][id as usize].get_or_insert_with(Vec::new);
        let at = (offset * stride) as usize;
        let need = (at + items.len()).max((len * stride) as usize);
        if buf.len() < need {
            buf.resize(need, 0);
        }
        buf[at..at + items.len()].copy_from_slice(items);
        self.lens[k][id as usize] = len;
        id
    }

    fn free_chunk(&mut self, kind: ChunkKind, id: u32) {
        self.stores[kind as usize][id as usize] = None;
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
