//! Compute-shader pipelines (WebGPU path).
//!
//! WebGL2 does not expose compute shaders, so callers check
//! [`ScatterDensityCompute::supported`] and fall back to the identical CPU
//! binning implementation in `speedycharts_plot::decimate::bin_density`.

use crate::Gpu;

/// Uniform parameters passed to `shaders/density.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DensityParams {
    pub x_min: f32,
    pub y_min: f32,
    pub x_inv_span: f32,
    pub y_inv_span: f32,
    pub cols: u32,
    pub rows: u32,
    pub point_count: u32,
    pub _pad: u32,
}

impl DensityParams {
    pub fn from_bounds(
        x_min: f64,
        x_max: f64,
        y_min: f64,
        y_max: f64,
        cols: u32,
        rows: u32,
        point_count: u32,
    ) -> Self {
        let dx = (x_max - x_min).max(1e-12);
        let dy = (y_max - y_min).max(1e-12);
        Self {
            x_min: x_min as f32,
            y_min: y_min as f32,
            x_inv_span: (1.0 / dx) as f32,
            y_inv_span: (1.0 / dy) as f32,
            cols: cols.max(1),
            rows: rows.max(1),
            point_count,
            _pad: 0,
        }
    }
}

/// Reusable WebGPU compute pipeline for 2D scatter-density binning.
pub struct ScatterDensityCompute {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
}

impl ScatterDensityCompute {
    /// True when the active adapter exposes compute shaders (WebGPU / native).
    pub fn supported(gpu: &Gpu) -> bool {
        let backend = gpu.adapter.get_info().backend;
        !matches!(backend, wgpu::Backend::Gl)
            && gpu.device.limits().max_compute_workgroup_size_x >= 256
    }

    /// Create the compute pipeline on a shared [`Gpu`] device.
    /// Returns `None` on backends without compute support (e.g. WebGL2).
    pub fn new(gpu: &Gpu) -> Option<Self> {
        if !Self::supported(gpu) {
            return None;
        }
        let shader = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("shaders/density.wgsl"));
        let bgl = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("density-compute-bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<DensityParams>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("density-compute-layout"),
                bind_group_layouts: &[Some(&bgl)],
                ..Default::default()
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("density-compute"),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some("cs_bin_density"),
                compilation_options: Default::default(),
                cache: None,
            });
        Some(Self {
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
            pipeline,
            bgl,
        })
    }

    /// Encode a binning dispatch into `encoder` writing into `bins_buf` (`cols * rows` u32s).
    /// Callers clear `bins_buf` to zero before dispatching if accumulating a fresh frame.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        params: &DensityParams,
        points_buf: &wgpu::Buffer,
        bins_buf: &wgpu::Buffer,
    ) {
        if params.point_count == 0 {
            return;
        }
        let uniform_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("density-params"),
            size: std::mem::size_of::<DensityParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&uniform_buf, 0, bytemuck::bytes_of(params));
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("density-compute-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: points_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: bins_buf.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("density-bin"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(params.point_count.div_ceil(256), 1, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_shader_validates() {
        let src = include_str!("shaders/density.wgsl");
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("density.wgsl does not validate");
    }

    #[test]
    fn density_params_size_and_bounds() {
        assert_eq!(std::mem::size_of::<DensityParams>(), 32);
        let p = DensityParams::from_bounds(10.0, 20.0, -5.0, 5.0, 64, 32, 1000);
        assert_eq!(p.cols, 64);
        assert_eq!(p.rows, 32);
        assert!((p.x_inv_span - 0.1).abs() < 1e-6);
        assert!((p.y_inv_span - 0.1).abs() < 1e-6);
    }
}
