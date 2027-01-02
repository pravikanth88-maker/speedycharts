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

    /// Push a simple (convex or concave) polygon via ear clipping (physical px).
    pub fn push_poly(&mut self, ring: &[[f32; 2]], color: [f32; 4]) {
        if ring.len() < 3 || color[3] <= 0.0 {
            return;
        }
        // Drop duplicate closing point if present.
        let mut pts: Vec<[f32; 2]> = ring.to_vec();
        if pts.len() > 3 {
            let a = pts[0];
            let b = *pts.last().unwrap();
            if (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3 {
                pts.pop();
            }
        }
        if pts.len() < 3 {
            return;
        }
        // Ensure positive signed area (CCW in standard y-up coordinates).
        let area2: f32 = (0..pts.len())
            .map(|i| {
                let p0 = pts[i];
                let p1 = pts[(i + 1) % pts.len()];
                p0[0] * p1[1] - p1[0] * p0[1]
            })
            .sum();
        if area2.abs() < 1e-3 {
            return;
        }
        if area2 < 0.0 {
            pts.reverse();
        }
        // Fast path: 3 or 4 vertices.
        if pts.len() == 3 {
            for &pos in &pts {
                self.tris.push(ShapeVertex {
                    pos,
                    _pad: [0.0; 2],
                    color,
                });
            }
            return;
        }
        let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let point_in_tri = |p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            let c1 = cross(a, b, p);
            let c2 = cross(b, c, p);
            let c3 = cross(c, a, p);
            c1 >= -1e-4 && c2 >= -1e-4 && c3 >= -1e-4
        };
        let mut idx: Vec<usize> = (0..pts.len()).collect();
        let mut guard = idx.len() * idx.len() + 4;
        while idx.len() > 2 && guard > 0 {
            guard -= 1;
            let m = idx.len();
            let mut clipped = false;
            for i in 0..m {
                let ia = idx[(i + m - 1) % m];
                let ib = idx[i];
                let ic = idx[(i + 1) % m];
                let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
                if cross(a, b, c) <= 1e-5 {
                    continue;
                }
                let has_inside = idx
                    .iter()
                    .copied()
                    .any(|k| k != ia && k != ib && k != ic && point_in_tri(pts[k], a, b, c));
                if has_inside {
                    continue;
                }
                for pos in [a, b, c] {
                    self.tris.push(ShapeVertex {
                        pos,
                        _pad: [0.0; 2],
                        color,
                    });
                }
                idx.remove(i);
                clipped = true;
                break;
            }
            if !clipped {
                // Degenerate / self-intersecting ring fallback: fan from vertex 0.
                let p0 = pts[idx[0]];
                for j in 1..(idx.len() - 1) {
                    for pos in [p0, pts[idx[j]], pts[idx[j + 1]]] {
                        self.tris.push(ShapeVertex {
                            pos,
                            _pad: [0.0; 2],
                            color,
                        });
                    }
                }
                break;
            }
        }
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

    #[test]
    fn ear_clipping_triangulates_concave_l_shape() {
        let mut b = PlotGpuBatch::default();
        let l_shape = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [4.0, 4.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ];
        b.push_poly(&l_shape, [0.2, 0.6, 0.9, 1.0]);
        // 6-vertex simple polygon => 4 triangles => 12 vertices.
        assert_eq!(b.tris.len(), 12);
    }
}
