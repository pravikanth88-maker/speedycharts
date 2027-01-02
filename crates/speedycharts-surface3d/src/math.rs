//! Orbit camera, perspective projection, lighting normals and mesh builders
//! for an interactive N×M 3D surface. Pure CPU math — unit-tested without a GPU.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SurfaceVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// Normalized peak height factor (0..1) for subtle peak glow in the shader.
    pub glow: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WireVertex {
    pub pos: [f32; 3],
    pub color: [f32; 3],
    pub _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub light_dir: [f32; 4],
    pub fog_color: [f32; 4],
    /// x = fog_near, y = fog_far, z = glow_strength, w = ambient
    pub params: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub azimuth: f32,
    pub elevation: f32,
    pub distance: f32,
    pub target: [f32; 3],
    pub fov_rad: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            azimuth: 0.62,
            elevation: 0.78,
            distance: 3.1,
            target: [0.0, 0.0, 0.0],
            fov_rad: 34f32.to_radians(),
            near: 0.05,
            far: 50.0,
        }
    }
}

impl OrbitCamera {
    pub fn orbit(&mut self, d_az: f32, d_el: f32) {
        self.azimuth += d_az;
        self.elevation = (self.elevation + d_el).clamp(0.12, 1.48);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(1.0, 12.0);
    }

    pub fn eye(&self) -> [f32; 3] {
        let ce = self.elevation.cos();
        let se = self.elevation.sin();
        let sa = self.azimuth.sin();
        let ca = self.azimuth.cos();
        [
            self.target[0] + self.distance * ce * sa,
            self.target[1] + self.distance * se,
            self.target[2] + self.distance * ce * ca,
        ]
    }

    /// Column-major view-projection matrix (wgpu depth range 0..1).
    pub fn view_proj(&self, aspect: f32) -> [[f32; 4]; 4] {
        let view = look_at(self.eye(), self.target, [0.0, 1.0, 0.0]);
        let proj = perspective(self.fov_rad, aspect.max(0.01), self.near, self.far);
        mul4(proj, view)
    }

    /// Project a world point `(x, y, z)` to CSS pixels `(px, py, ndc_z)`.
    /// `ndc_z` outside `[0, 1]` means clipped behind or past the frustum.
    pub fn project(&self, point: [f32; 3], width: f32, height: f32) -> [f32; 3] {
        let m = self.view_proj(width / height.max(1.0));
        let [x, y, z] = point;
        let cx = m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0];
        let cy = m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1];
        let cz = m[0][2] * x + m[1][2] * y + m[2][2] * z + m[3][2];
        let cw = m[0][3] * x + m[1][3] * y + m[2][3] * z + m[3][3];
        if cw.abs() < 1e-6 {
            return [-9999.0, -9999.0, 2.0];
        }
        let nx = cx / cw;
        let ny = cy / cw;
        let nz = cz / cw;
        [(nx + 1.0) * 0.5 * width, (1.0 - ny) * 0.5 * height, nz]
    }
}

pub fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = dot3(v, v).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = norm3(sub3(target, eye));
    let s = norm3(cross3(f, up));
    let u = cross3(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot3(s, eye), -dot3(u, eye), dot3(f, eye), 1.0],
    ]
}

fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

fn mul4(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

/// Generated triangle + wireframe geometry for a heightfield surface.
pub struct SurfaceMesh {
    pub vertices: Vec<SurfaceVertex>,
    pub indices: Vec<u32>,
    pub wire: Vec<WireVertex>,
}

/// Build an N×M heightfield surface on `[-1, 1] × [-1, 1]` with optional skirt walls
/// down to `base_y`, computed normals, linear vertex colours, and wireframe lines.
#[allow(clippy::too_many_arguments)]
pub fn build_surface_mesh(
    cols: usize,
    rows: usize,
    heights: &[f32],
    colors_rgb: &[f32],
    z_scale: f32,
    base_y: f32,
    wire_step: usize,
    skirt: bool,
    skirt_color: [f32; 3],
) -> Result<SurfaceMesh, String> {
    if cols < 2 || rows < 2 {
        return Err("surface requires at least a 2x2 grid".into());
    }
    let count = cols * rows;
    if heights.len() != count {
        return Err(format!("expected {count} heights, got {}", heights.len()));
    }
    if colors_rgb.len() != count * 3 {
        return Err(format!(
            "expected {} colour floats (RGB), got {}",
            count * 3,
            colors_rgb.len()
        ));
    }

    let mut pos = vec![[0.0f32; 3]; count];
    let mut max_h = 0.0f32;
    for r in 0..rows {
        let z = -1.0 + 2.0 * (r as f32 / (rows - 1) as f32);
        for c in 0..cols {
            let x = -1.0 + 2.0 * (c as f32 / (cols - 1) as f32);
            let h = heights[r * cols + c];
            let y = if h.is_finite() { h * z_scale } else { 0.0 };
            max_h = max_h.max(y.abs());
            pos[r * cols + c] = [x, y, z];
        }
    }
    let max_h = max_h.max(1e-4);

    // Smooth vertex normals from finite differences.
    let mut normals = vec![[0.0f32, 1.0, 0.0]; count];
    for r in 0..rows {
        for c in 0..cols {
            let l = pos[r * cols + c.saturating_sub(1)];
            let ri = pos[r * cols + (c + 1).min(cols - 1)];
            let u = pos[r.saturating_sub(1) * cols + c];
            let d = pos[(r + 1).min(rows - 1) * cols + c];
            let dx = sub3(ri, l);
            let dz = sub3(d, u);
            normals[r * cols + c] = norm3(cross3(dz, dx));
        }
    }

    let mut vertices = Vec::with_capacity(count + if skirt { (cols + rows) * 4 } else { 0 });
    for i in 0..count {
        let p = pos[i];
        let glow = (p[1].abs() / max_h).clamp(0.0, 1.0);
        vertices.push(SurfaceVertex {
            pos: p,
            normal: normals[i],
            color: [
                colors_rgb[i * 3],
                colors_rgb[i * 3 + 1],
                colors_rgb[i * 3 + 2],
            ],
            glow,
        });
    }

    let mut indices = Vec::with_capacity((rows - 1) * (cols - 1) * 6);
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            let a = (r * cols + c) as u32;
            let b = a + 1;
            let d = a + cols as u32;
            let e = d + 1;
            indices.extend_from_slice(&[a, d, b, b, d, e]);
        }
    }

    if skirt {
        let mut ring = Vec::with_capacity((cols + rows) * 2);
        for c in 0..cols {
            ring.push((0, c));
        }
        for r in 1..rows {
            ring.push((r, cols - 1));
        }
        for c in (0..cols - 1).rev() {
            ring.push((rows - 1, c));
        }
        for r in (0..rows - 1).rev() {
            ring.push((r, 0));
        }
        let start = vertices.len() as u32;
        for &(r, c) in &ring {
            let p = pos[r * cols + c];
            let n = if r == 0 {
                [0.0, 0.0, -1.0]
            } else if r == rows - 1 {
                [0.0, 0.0, 1.0]
            } else if c == 0 {
                [-1.0, 0.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            vertices.push(SurfaceVertex {
                pos: p,
                normal: n,
                color: skirt_color,
                glow: 0.0,
            });
            vertices.push(SurfaceVertex {
                pos: [p[0], base_y, p[2]],
                normal: n,
                color: [
                    skirt_color[0] * 0.55,
                    skirt_color[1] * 0.55,
                    skirt_color[2] * 0.55,
                ],
                glow: 0.0,
            });
        }
        for k in 0..ring.len() - 1 {
            let a = start + (k * 2) as u32;
            indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }

    let mut wire = Vec::new();
    let step = wire_step.max(1);
    let push_seg = |wire: &mut Vec<WireVertex>, a: usize, b: usize| {
        for idx in [a, b] {
            let p = pos[idx];
            wire.push(WireVertex {
                pos: [p[0], p[1] + 0.003, p[2]],
                color: [
                    (colors_rgb[idx * 3] * 1.35 + 0.03).min(1.0),
                    (colors_rgb[idx * 3 + 1] * 1.35 + 0.04).min(1.0),
                    (colors_rgb[idx * 3 + 2] * 1.35 + 0.06).min(1.0),
                ],
                _pad: 0.0,
            });
        }
    };
    for r in (0..rows).step_by(step) {
        for c in 0..cols - 1 {
            push_seg(&mut wire, r * cols + c, r * cols + c + 1);
        }
    }
    for c in (0..cols).step_by(step) {
        for r in 0..rows - 1 {
            push_seg(&mut wire, r * cols + c, (r + 1) * cols + c);
        }
    }

    Ok(SurfaceMesh {
        vertices,
        indices,
        wire,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_heightfield_normals_skirt_and_wireframe() {
        let (cols, rows) = (5, 5);
        let heights = vec![0.25f32; cols * rows];
        let colors = vec![0.5f32; cols * rows * 3];
        let mesh = build_surface_mesh(
            cols,
            rows,
            &heights,
            &colors,
            0.2,
            -0.15,
            2,
            true,
            [0.05, 0.07, 0.12],
        )
        .unwrap();
        assert!(mesh.vertices.len() > cols * rows);
        assert!(mesh.indices.len() > (cols - 1) * (rows - 1) * 6);
        assert!(!mesh.wire.is_empty());
        // Flat sheet normals point upward.
        assert!(mesh.vertices[12].normal[1] > 0.99);
    }

    #[test]
    fn orbit_camera_projects_origin_to_center() {
        let cam = OrbitCamera::default();
        let [sx, sy, sz] = cam.project([0.0, 0.0, 0.0], 800.0, 600.0);
        assert!((sx - 400.0).abs() < 1.0, "sx={sx}");
        assert!((sy - 300.0).abs() < 1.0, "sy={sy}");
        assert!(sz > 0.0 && sz < 1.0, "sz={sz}");
    }
}
