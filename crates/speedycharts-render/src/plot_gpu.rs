//! GPU-accelerated Cartesian plot renderer helper.
//!
//! Reuses `speedycharts-render`'s existing `tri_pipeline` and anti-aliased `seg_pipeline`
//! on the same shared `wgpu::Device` so high-volume plot geometry (bars, fills, lines,
//! scatter dots, density heatmaps) can render on the GPU while text labels and static
//! SVG export remain crisp and identical.

use crate::{Rect, Segment, ShapeVertex};

/// A GPU-ready batch of primitives extracted from a flat 2D plot scene.
#[derive(Clone, Debug, Default)]
pub struct PlotGpuBatch {
    pub background: [f32; 4],
    pub rects: Vec<Rect>,
    pub tris: Vec<ShapeVertex>,
    pub segs: Vec<Segment>,
}

impl PlotGpuBatch {
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.tris.is_empty() && self.segs.is_empty()
    }

    /// Push a filled axis-aligned rectangle (physical px).
    pub fn push_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 || color[3] <= 0.0 {
            return;
        }
        self.rects.push(Rect { x, y, w, h, color });
    }

    /// Push a polyline as anti-aliased round-capped [`Segment`]s (physical px).
    pub fn push_polyline(&mut self, pts: &[[f32; 2]], width: f32, dash: f32, color: [f32; 4]) {
        if pts.len() < 2 || width <= 0.0 || color[3] <= 0.0 {
            return;
        }
        for pair in pts.windows(2) {
            self.segs.push(Segment {
                a: pair[0],
                b: pair[1],
                width,
                dash,
                _pad: [0.0; 2],
                color,
            });
        }
    }

    /// Push a circle marker as a zero-length round-capped [`Segment`] (radius `r` px).
    pub fn push_disc(&mut self, x: f32, y: f32, r: f32, color: [f32; 4]) {
        if r <= 0.0 || color[3] <= 0.0 {
            return;
        }
        self.segs.push(Segment {
            a: [x, y],
            b: [x, y],
            width: r * 2.0,
            dash: 0.0,
            _pad: [0.0; 2],
            color,
        });
    }

    /// Push a convex polygon as a fan of [`ShapeVertex`] triangles (physical px).
    pub fn push_convex_poly(&mut self, ring: &[[f32; 2]], color: [f32; 4]) {
        if ring.len() < 3 || color[3] <= 0.0 {
            return;
        }
        let p0 = ring[0];
        for i in 1..(ring.len() - 1) {
            self.tris.push(ShapeVertex {
                pos: p0,
                _pad: [0.0; 2],
                color,
            });
            self.tris.push(ShapeVertex {
                pos: ring[i],
                _pad: [0.0; 2],
                color,
            });
            self.tris.push(ShapeVertex {
                pos: ring[i + 1],
                _pad: [0.0; 2],
                color,
            });
        }
    }
}

/// True for Cartesian plot types that benefit most from shared-device GPU rendering.
pub fn is_gpu_plot_type(plot_type: &str) -> bool {
    matches!(
        plot_type,
        "line"
            | "spline"
            | "step"
            | "area"
            | "stacked_area"
            | "bar"
            | "stacked_bar"
            | "combo"
            | "scatter"
            | "bubble"
            | "scatter_density"
            | "heatmap"
            | "histogram"
            | "histogram2d"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_builds_primitives_and_skips_degenerate() {
        let mut b = PlotGpuBatch::default();
        b.push_rect(0.0, 0.0, 10.0, 20.0, [1.0, 0.0, 0.0, 1.0]);
        b.push_rect(0.0, 0.0, 0.0, 20.0, [1.0, 0.0, 0.0, 1.0]);
        b.push_polyline(
            &[[0.0, 0.0], [10.0, 5.0], [20.0, 2.0]],
            2.0,
            0.0,
            [0.0, 1.0, 0.0, 1.0],
        );
        b.push_disc(5.0, 5.0, 3.0, [0.0, 0.0, 1.0, 1.0]);
        b.push_convex_poly(
            &[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            [1.0, 1.0, 0.0, 0.5],
        );
        assert_eq!(b.rects.len(), 1);
        assert_eq!(b.segs.len(), 3); // 2 polyline segments + 1 disc
        assert_eq!(b.tris.len(), 6); // 2 triangles for quad
        assert!(is_gpu_plot_type("scatter_density"));
        assert!(!is_gpu_plot_type("org"));
    }
}
