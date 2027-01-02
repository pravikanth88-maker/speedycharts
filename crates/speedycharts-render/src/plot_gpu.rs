//! GPU painting of a flat 2D plot scene.
//!
//! A scene becomes one list of triangles in painting order. Every fill and every stroke
//! gets a layer of its own, which the shader turns into depth: later layers cover earlier
//! ones, and a sample takes each layer's colour only once. A line can therefore be made of
//! overlapping pieces (one per segment, plus round joints) and still be painted as one
//! shape. Blending soft-edged pieces over each other instead adds their edges up, which
//! makes long, dense lines look rough.
//!
//! Smooth edges come from multisampling, and from painting larger than shown.

use crate::ViewUniform;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers, math::point,
    path::Path,
};

/// How far a polygon may stray from the circle it stands for, px.
const TOLERANCE: f32 = 0.1;

/// A triangle corner, in physical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PlotVertex {
    pub pos: [f32; 2],
    /// Counts from 1; a whole number.
    pub layer: f32,
    pub color: [u8; 4],
}

/// A plot scene as triangles, in painting order.
#[derive(Default)]
pub struct PlotGpuBatch {
    pub background: [f32; 4],
    pub tris: Vec<PlotVertex>,
    layers: u32,
    tess: FillTessellator,
    buffers: VertexBuffers<[f32; 2], u32>,
}

fn arc_step(r: f32) -> f32 {
    // The angle whose chord stays within the tolerance, and is never wider than a
    // twelfth of a turn.
    2.0 * (1.0 - TOLERANCE / r.max(TOLERANCE * 2.0))
        .acos()
        .min(std::f32::consts::PI / 12.0)
}

impl PlotGpuBatch {
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// Start a layer; None if the colour can't be seen.
    fn layer(&mut self, color: [f32; 4]) -> Option<PlotVertex> {
        if color[3] <= 0.0 {
            return None;
        }
        self.layers += 1;
        Some(PlotVertex {
            pos: [0.0; 2],
            layer: self.layers as f32,
            color: color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
        })
    }

    fn tri(&mut self, v: PlotVertex, corners: [[f32; 2]; 3]) {
        self.tris.extend(corners.map(|pos| PlotVertex { pos, ..v }));
    }

    /// A pie slice around `c` from angle `from`, turning by `sweep`.
    fn slice(&mut self, v: PlotVertex, c: [f32; 2], r: f32, from: f32, sweep: f32) {
        let steps = (sweep.abs() / arc_step(r)).ceil().max(1.0);
        let at = |i: f32| {
            let (s, k) = (from + sweep * i / steps).sin_cos();
            [c[0] + r * k, c[1] + r * s]
        };
        for i in 0..steps as u32 {
            self.tri(v, [c, at(i as f32), at(i as f32 + 1.0)]);
        }
    }

    /// A filled axis-aligned rectangle.
    pub fn push_rect(&mut self, [x, y, w, h]: [f32; 4], color: [f32; 4]) {
        if !(w > 0.0 && h > 0.0) {
            return;
        }
        let Some(v) = self.layer(color) else { return };
        let (a, b, c, d) = ([x, y], [x + w, y], [x + w, y + h], [x, y + h]);
        self.tri(v, [a, b, c]);
        self.tri(v, [a, c, d]);
    }

    /// A filled circle.
    pub fn push_disc(&mut self, c: [f32; 2], r: f32, color: [f32; 4]) {
        if !(r > 0.0 && c[0].is_finite() && c[1].is_finite()) {
            return;
        }
        let Some(v) = self.layer(color) else { return };
        self.slice(v, c, r, 0.0, std::f32::consts::TAU);
    }

    /// Fill rings together by the even-odd rule: a ring inside another is a hole.
    pub fn push_rings(&mut self, rings: &[Vec<[f32; 2]>], color: [f32; 4]) {
        let mut path = Path::builder();
        for ring in rings.iter().filter(|r| r.len() >= 3) {
            path.begin(point(ring[0][0], ring[0][1]));
            for p in &ring[1..] {
                path.line_to(point(p[0], p[1]));
            }
            path.end(true);
        }
        let path = path.build();
        self.buffers.clear();
        let done = self.tess.tessellate_path(
            &path,
            &FillOptions::even_odd().with_tolerance(TOLERANCE),
            &mut BuffersBuilder::new(&mut self.buffers, |v: FillVertex| v.position().to_array()),
        );
        if done.is_err() || self.buffers.indices.is_empty() {
            return;
        }
        let Some(v) = self.layer(color) else { return };
        let corners = &self.buffers.vertices;
        self.tris
            .extend(self.buffers.indices.iter().map(|&i| PlotVertex {
                pos: corners[i as usize],
                ..v
            }));
    }

    /// Stroke lines as one shape, with round joints and ends. `dash` is the length of a
    /// dash and of the gap after it (0 for a solid line).
    pub fn push_lines(
        &mut self,
        lines: &[Vec<[f32; 2]>],
        closed: bool,
        width: f32,
        dash: f32,
        color: [f32; 4],
    ) {
        if width.is_nan() || width <= 0.0 {
            return;
        }
        let Some(v) = self.layer(color) else { return };
        for line in lines {
            let mut pts = line.clone();
            if closed && let Some(&first) = line.first() {
                pts.push(first);
            }
            pts.dedup();
            if dash > 0.0 {
                for part in dashes(&pts, dash) {
                    self.stroke(v, &part, false, width * 0.5);
                }
            } else {
                self.stroke(v, &pts, closed, width * 0.5);
            }
        }
    }

    /// `pts` has no repeated neighbours; a closed line ends where it began.
    fn stroke(&mut self, v: PlotVertex, pts: &[[f32; 2]], closed: bool, hw: f32) {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let [first, .., last] = pts else {
            if let [dot] = pts {
                self.slice(v, *dot, hw, 0.0, TAU);
            }
            return;
        };
        let angle = |a: [f32; 2], b: [f32; 2]| (b[1] - a[1]).atan2(b[0] - a[0]);
        let start = angle(pts[0], pts[1]);
        let mut before = None;
        for pair in pts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let dir = angle(a, b);
            if let Some(from) = before {
                self.joint(v, a, from, dir, hw);
            }
            before = Some(dir);
            let (s, c) = dir.sin_cos();
            let n = [-s * hw, c * hw];
            let side = |p: [f32; 2], k: f32| [p[0] + n[0] * k, p[1] + n[1] * k];
            self.tri(v, [side(a, 1.0), side(a, -1.0), side(b, -1.0)]);
            self.tri(v, [side(a, 1.0), side(b, -1.0), side(b, 1.0)]);
        }
        let end = before.unwrap_or(start);
        if closed {
            self.joint(v, *last, end, start, hw);
        } else {
            self.slice(v, *first, hw, start + FRAC_PI_2, PI);
            self.slice(v, *last, hw, end - FRAC_PI_2, PI);
        }
    }

    /// Fill the wedge on the outer side of a turn.
    fn joint(&mut self, v: PlotVertex, p: [f32; 2], from: f32, to: f32, hw: f32) {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let turn = (to - from + PI).rem_euclid(TAU) - PI;
        if turn.abs() > 1e-4 {
            self.slice(v, p, hw, from - FRAC_PI_2.copysign(turn), turn);
        }
    }
}

/// Cut a line into dashes of length `dash` with gaps as long between them.
fn dashes(pts: &[[f32; 2]], dash: f32) -> Vec<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    let mut part: Vec<[f32; 2]> = pts.first().copied().into_iter().collect();
    let (mut left, mut on) = (dash, true);
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut at = 0.0;
        while len - at > left {
            at += left;
            let t = at / len;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if on {
                part.push(p);
                out.push(std::mem::take(&mut part));
            } else {
                part = vec![p];
            }
            on = !on;
            left = dash;
        }
        left -= len - at;
        if on {
            part.push(b);
        }
    }
    if on && !part.is_empty() {
        out.push(part);
    }
    for p in &mut out {
        p.dedup();
    }
    out
}

/// The pipeline and targets for plot scenes, made when the first one is painted.
pub(crate) struct PlotPipeline {
    pub pipeline: wgpu::RenderPipeline,
    depth: Option<wgpu::Texture>,
    buffer: Option<wgpu::Buffer>,
    samples: u32,
}

impl PlotPipeline {
    const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    pub fn new(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/chart.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("plot"),
            bind_group_layouts: &[Some(bgl)],
            ..Default::default()
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Unorm8x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("plot"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_plot"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<PlotVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: Self::DEPTH,
                depth_write_enabled: Some(true),
                // Strictly nearer: the same layer never paints a sample twice.
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            depth: None,
            buffer: None,
            samples,
        }
    }

    /// A depth view of this size, and the batch's corners on the GPU.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (width, height): (u32, u32),
        tris: &[PlotVertex],
    ) -> wgpu::TextureView {
        if self
            .depth
            .as_ref()
            .is_none_or(|t| (t.width(), t.height()) != (width, height))
        {
            self.depth = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("plot depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: self.samples,
                dimension: wgpu::TextureDimension::D2,
                format: Self::DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }));
        }
        let bytes: &[u8] = bytemuck::cast_slice(tris);
        let need = (bytes.len() as u64).max(64);
        if self.buffer.as_ref().is_none_or(|b| b.size() < need) {
            self.buffer = Some(
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("plot triangles"),
                    size: need
                        .next_power_of_two()
                        .min(device.limits().max_buffer_size),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            );
        }
        let buffer = self.buffer.as_ref().expect("just made");
        if !bytes.is_empty() {
            queue.write_buffer(buffer, 0, bytes);
        }
        let depth = self.depth.as_ref().expect("just made");
        depth.create_view(&Default::default())
    }

    /// The corners `prepare` uploaded.
    pub fn corners(&self) -> &wgpu::Buffer {
        self.buffer.as_ref().expect("prepared first")
    }
}

/// What the shader needs to place a batch on a canvas of this size.
pub(crate) fn view(batch: &PlotGpuBatch, width: u32, height: u32) -> ViewUniform {
    ViewUniform {
        misc: [
            0.0,
            width as f32,
            height as f32,
            batch.layers() as f32 + 1.0,
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: [f32; 4] = [0.2, 0.6, 0.9, 1.0];

    fn area(b: &PlotGpuBatch) -> f32 {
        b.tris
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [t[0].pos, t[1].pos, t[2].pos];
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5
            })
            .sum()
    }

    fn square(at: f32, size: f32) -> Vec<[f32; 2]> {
        let to = at + size;
        vec![[at, at], [to, at], [to, to], [at, to]]
    }

    /// Whether a point is inside any triangle.
    fn painted(b: &PlotGpuBatch, p: [f32; 2]) -> bool {
        b.tris.chunks(3).any(|t| {
            let side = |a: [f32; 2], b: [f32; 2]| {
                (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
            };
            let s = [
                side(t[0].pos, t[1].pos),
                side(t[1].pos, t[2].pos),
                side(t[2].pos, t[0].pos),
            ];
            s.iter().all(|&x| x >= 0.0) || s.iter().all(|&x| x <= 0.0)
        })
    }

    #[test]
    fn a_ring_inside_a_ring_is_a_hole() {
        let mut b = PlotGpuBatch::default();
        b.push_rings(&[square(0.0, 10.0), square(2.0, 4.0)], INK);
        assert!((area(&b) - 84.0).abs() < 0.01);
        assert!(!painted(&b, [4.0, 4.0]) && painted(&b, [8.0, 8.0]));
    }

    #[test]
    fn concave_shapes_keep_their_outline() {
        let mut b = PlotGpuBatch::default();
        let l = vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [4.0, 4.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ];
        b.push_rings(&[l], INK);
        assert!((area(&b) - 64.0).abs() < 0.01);
    }

    #[test]
    fn a_line_is_one_layer_with_round_joints_and_ends() {
        let mut b = PlotGpuBatch::default();
        b.push_lines(
            &[vec![[0.0, 0.0], [20.0, 0.0], [20.0, 0.0], [20.0, 20.0]]],
            false,
            4.0,
            0.0,
            INK,
        );
        assert_eq!(b.layers(), 1);
        assert!(b.tris.iter().all(|v| v.layer == 1.0));
        assert!(painted(&b, [-1.8, 0.0]) && !painted(&b, [-2.2, 0.0])); // start
        assert!(painted(&b, [20.0, 21.8]) && !painted(&b, [20.0, 22.2])); // end
        assert!(painted(&b, [21.3, -1.3]) && !painted(&b, [21.9, -1.9])); // outer corner
    }

    #[test]
    fn a_closed_line_is_joined_where_it_began() {
        let mut b = PlotGpuBatch::default();
        b.push_lines(&[square(0.0, 20.0)], true, 4.0, 0.0, INK);
        assert!(painted(&b, [-1.3, -1.3]) && painted(&b, [0.0, 10.0]));
        assert!(!painted(&b, [10.0, 10.0]));
    }

    #[test]
    fn dashes_go_on_around_corners() {
        let d = dashes(&[[0.0, 0.0], [6.0, 0.0], [6.0, 10.0]], 4.0);
        assert_eq!(
            d,
            [vec![[0.0, 0.0], [4.0, 0.0]], vec![[6.0, 2.0], [6.0, 6.0]]]
        );
    }

    #[test]
    fn later_shapes_get_later_layers_and_unseen_ones_none() {
        let mut b = PlotGpuBatch::default();
        b.push_rect([0.0, 0.0, 5.0, 5.0], INK);
        b.push_rect([0.0, 0.0, 0.0, 5.0], INK);
        b.push_disc([5.0, 5.0], 3.0, [1.0, 0.0, 0.0, 0.0]);
        b.push_lines(&[], false, 1.0, 0.0, [0.0; 4]);
        b.push_disc([5.0, 5.0], 3.0, INK);
        assert_eq!(b.layers(), 2);
        assert_eq!(b.tris[0].layer, 1.0);
        assert_eq!(b.tris.last().unwrap().layer, 2.0);
    }

    #[test]
    fn a_disc_is_round() {
        for r in [1.0, 4.0, 90.0] {
            let mut b = PlotGpuBatch::default();
            b.push_disc([0.0, 0.0], r, INK);
            let want = std::f32::consts::PI * r * r;
            assert!((area(&b) / want - 1.0).abs() < 0.05, "r {r}");
        }
    }
}
