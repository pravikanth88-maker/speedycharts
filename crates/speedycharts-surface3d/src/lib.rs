//! GPU-accelerated interactive 3D heightfield/surface renderer (WebGPU + WebGL2 via wgpu).
//!
//! Draws a lit N×M surface mesh with optional extruded slab walls (skirt), wireframe overlay,
//! subtle peak emissive glow, distance fog, and a damped orbit camera. Exposes `project()`
//! so host apps can draw crisp 2D callout labels and markers above the GPU canvas.

pub mod math;

pub use math::{
    CameraUniform, OrbitCamera, SurfaceMesh, SurfaceVertex, WireVertex, build_surface_mesh,
};

use wgpu::util::DeviceExt;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;

pub struct SurfaceStyle {
    pub background: [f32; 4],
    pub skirt_color: [f32; 3],
    pub z_scale: f32,
    pub base_y: f32,
    pub wire_step: usize,
    pub skirt: bool,
    pub glow_strength: f32,
    pub ambient: f32,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            background: [0.027, 0.039, 0.063, 1.0],
            skirt_color: [0.043, 0.067, 0.106],
            z_scale: 0.24,
            base_y: -0.16,
            wire_step: 4,
            skirt: true,
            glow_strength: 0.45,
            ambient: 0.36,
        }
    }
}

/// What a frame is painted on before it reaches the surface.
struct Targets {
    depth: wgpu::TextureView,
    /// The multisampled colours, if there are any.
    color: Option<wgpu::TextureView>,
}

pub struct SurfaceRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    samples: u32,
    targets: Targets,
    surf_pipeline: wgpu::RenderPipeline,
    wire_pipeline: wgpu::RenderPipeline,
    camera_buf: wgpu::Buffer,
    camera_bg: wgpu::BindGroup,
    vertex_buf: Option<wgpu::Buffer>,
    index_buf: Option<wgpu::Buffer>,
    index_count: u32,
    wire_buf: Option<wgpu::Buffer>,
    wire_count: u32,
    pub camera: OrbitCamera,
    pub style: SurfaceStyle,
    pub backend: String,
}

impl SurfaceRenderer {
    pub async fn new(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("no GPU adapter for 3D surface: {e}"))?;
        let backend = format!("{:?}", adapter.get_info().backend);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("speedycharts-surface3d"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            // The shader's colours are ready for the screen; WebGL2 would brighten them again.
            .find(|f| *f == f.remove_srgb_suffix())
            .or(caps.formats.first().copied())
            .ok_or_else(|| "surface reports no formats".to_string())?;
        let width = width.max(1);
        let height = height.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            color_space: wgpu::SurfaceColorSpace::Auto,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let flags = adapter.get_texture_format_features(format).flags;
        let samples = if flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4) {
            4
        } else {
            1
        };
        let multisample = wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        };
        let targets = make_targets(&device, format, width, height, samples);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surface3d.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("surface.wgsl").into()),
        });

        let camera_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("surface3d-camera"),
            contents: bytemuck::bytes_of(&CameraUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surface3d-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surface3d-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("surface3d-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let surf_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("surface3d-mesh"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_surface"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SurfaceVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x3,
                        2 => Float32x3,
                        3 => Float32
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_surface"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            multiview_mask: None,
            cache: None,
        });

        let wire_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("surface3d-wire"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_wire"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<WireVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x3
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_wire"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            device,
            queue,
            surface,
            config,
            samples,
            targets,
            surf_pipeline,
            wire_pipeline,
            camera_buf,
            camera_bg,
            vertex_buf: None,
            index_buf: None,
            index_count: 0,
            wire_buf: None,
            wire_count: 0,
            camera: OrbitCamera::default(),
            style: SurfaceStyle::default(),
            backend,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width == w && self.config.height == h {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.targets = make_targets(&self.device, self.config.format, w, h, self.samples);
    }

    pub fn upload_grid(
        &mut self,
        cols: usize,
        rows: usize,
        heights: &[f32],
        colors_rgb: &[f32],
    ) -> Result<(), String> {
        let mesh = build_surface_mesh(
            cols,
            rows,
            heights,
            colors_rgb,
            self.style.z_scale,
            self.style.base_y,
            self.style.wire_step,
            self.style.skirt,
            self.style.skirt_color,
        )?;
        self.vertex_buf = Some(
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("surface3d-vb"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
        );
        self.index_buf = Some(
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("surface3d-ib"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
        );
        self.index_count = mesh.indices.len() as u32;
        if !mesh.wire.is_empty() {
            self.wire_buf = Some(self.device.create_buffer_init(
                &wgpu::util::BufferInitDescriptor {
                    label: Some("surface3d-wb"),
                    contents: bytemuck::cast_slice(&mesh.wire),
                    usage: wgpu::BufferUsages::VERTEX,
                },
            ));
            self.wire_count = mesh.wire.len() as u32;
        } else {
            self.wire_buf = None;
            self.wire_count = 0;
        }
        Ok(())
    }

    pub fn render(&mut self) -> Result<(), String> {
        let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        let u = CameraUniform {
            view_proj: self.camera.view_proj(aspect),
            light_dir: [-0.45, 0.80, -0.40, 0.0],
            fog_color: self.style.background,
            params: [4.8, 10.5, self.style.glow_strength, self.style.ambient],
        };
        self.queue
            .write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&u));

        let frame = {
            use wgpu::CurrentSurfaceTexture as C;
            match self.surface.get_current_texture() {
                C::Success(t) | C::Suboptimal(t) => t,
                C::Outdated | C::Lost | C::Timeout | C::Occluded => {
                    self.surface.configure(&self.device, &self.config);
                    match self.surface.get_current_texture() {
                        C::Success(t) | C::Suboptimal(t) => t,
                        _ => return Err("could not acquire a surface texture".into()),
                    }
                }
                #[allow(unreachable_patterns)]
                _ => return Err("could not acquire a surface texture".into()),
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("surface3d-enc"),
            });
        {
            let bg = self.style.background;
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("surface3d-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.targets.color.as_ref().unwrap_or(&view),
                    depth_slice: None,
                    resolve_target: self.targets.color.is_some().then_some(&view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0] as f64,
                            g: bg[1] as f64,
                            b: bg[2] as f64,
                            a: bg[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            rp.set_bind_group(0, &self.camera_bg, &[]);
            if let (Some(vb), Some(ib)) = (&self.vertex_buf, &self.index_buf) {
                rp.set_pipeline(&self.surf_pipeline);
                rp.set_vertex_buffer(0, vb.slice(..));
                rp.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(0..self.index_count, 0, 0..1);
            }
            if let Some(wb) = &self.wire_buf {
                rp.set_pipeline(&self.wire_pipeline);
                rp.set_vertex_buffer(0, wb.slice(..));
                rp.draw(0..self.wire_count, 0..1);
            }
        }
        self.queue.submit(Some(enc.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

fn make_targets(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    samples: u32,
) -> Targets {
    let make = |label, format| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default())
    };
    Targets {
        depth: make("surface3d-depth", DEPTH_FORMAT),
        color: (samples > 1).then(|| make("surface3d-color", format)),
    }
}
