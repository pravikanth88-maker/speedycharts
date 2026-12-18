//! wgpu rendering for SpeedyCharts.
//!
//! Owns the device and surface, reports which backend and adapter are in use,
//! survives resizes, notices device loss, and draws chart frames: candles and volume
//! from a bar buffer uploaded once, plus pixel-space rectangles for the grid and
//! crosshair. Text is drawn by the host on a 2D layer (ARCHITECTURE.md 6.3, phase 1).
//! LOD and chunked buffers come in M2. See docs/ARCHITECTURE.md section 6.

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

/// One bar as uploaded to the GPU: index and prices relative to a price origin.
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
}

/// Everything needed to draw one chart frame.
pub struct ChartFrame<'a> {
    pub clear: [f64; 4],
    /// Plot area in physical pixels: x, y, width, height.
    pub plot: [u32; 4],
    pub view: ViewUniform,
    /// Range of uploaded bars to draw (the visible ones).
    pub bars: std::ops::Range<u32>,
    pub show_volume: bool,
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
    rect_pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    bar_buffer: Option<(wgpu::Buffer, u32)>,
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
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view uniform"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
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
        let make = |label: &str, entry: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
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
                    entry_point: Some("fs_main"),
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
        let candle_pipeline = make("candles", "vs_candle", &[Some(bar_layout.clone())]);
        let volume_pipeline = make("volume", "vs_volume", &[Some(bar_layout.clone())]);
        let rect_pipeline = make("rects", "vs_rect", &[Some(rect_layout)]);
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
            rect_pipeline,
            uniform,
            bind_group,
            bar_buffer: None,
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

    /// Upload the bar series. Done once per dataset, not per frame.
    pub fn set_bars(&mut self, bars: &[BarInstance]) {
        if bars.is_empty() {
            self.bar_buffer = None;
            return;
        }
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bars"),
            size: std::mem::size_of_val(bars) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&buffer, 0, bytemuck::cast_slice(bars));
        self.bar_buffer = Some((buffer, bars.len() as u32));
    }

    pub fn render(&mut self, frame: &ChartFrame<'_>) -> Result<(), RenderError> {
        if let Some(reason) = self.device_lost() {
            return Err(RenderError::DeviceLost(reason));
        }
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame.view));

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
            pass.set_bind_group(0, &self.bind_group, &[]);
            let (cw, ch) = (self.config.width, self.config.height);

            if !frame.back.is_empty() {
                pass.set_pipeline(&self.rect_pipeline);
                pass.set_vertex_buffer(0, self.rect_buffer.slice(..));
                pass.draw(0..6, 0..frame.back.len() as u32);
            }

            let [px, py, pw, ph] = frame.plot;
            let pw = pw.min(cw.saturating_sub(px));
            let ph = ph.min(ch.saturating_sub(py));
            if let Some((buffer, count)) = &self.bar_buffer
                && pw > 0
                && ph > 0
            {
                let start = frame.bars.start.min(*count);
                let end = frame.bars.end.min(*count);
                if start < end {
                    pass.set_viewport(px as f32, py as f32, pw as f32, ph as f32, 0.0, 1.0);
                    pass.set_scissor_rect(px, py, pw, ph);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    if frame.show_volume {
                        pass.set_pipeline(&self.volume_pipeline);
                        pass.draw(0..6, start..end);
                    }
                    pass.set_pipeline(&self.candle_pipeline);
                    pass.draw(0..12, start..end);
                    pass.set_viewport(0.0, 0.0, cw as f32, ch as f32, 0.0, 1.0);
                    pass.set_scissor_rect(0, 0, cw, ch);
                }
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
