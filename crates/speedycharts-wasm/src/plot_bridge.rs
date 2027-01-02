//! Convert a `PlotScene` JSON payload into a `PlotGpuBatch` rendered on the shared
//! `wgpu::Device` (4x MSAA on WebGPU, capsule SDF `fs_seg` anti-aliasing on both
//! WebGPU and WebGL2).

use serde_json::Value;
use speedycharts_render::plot_gpu::PlotGpuBatch;

/// Parse `#rgb`, `#rrggbb`, `#rrggbbaa`, or `rgba(r,g,b,a)` into `[r, g, b, a]` in `0.0..=1.0`.
pub fn parse_color(raw: &str) -> [f32; 4] {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let bytes = hex.as_bytes();
        let val = |i: usize| -> u8 {
            let d = |c: u8| match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => 0,
            };
            if i + 1 < bytes.len() {
                (d(bytes[i]) << 4) | d(bytes[i + 1])
            } else {
                0
            }
        };
        return match bytes.len() {
            3 => {
                let r = bytes[0];
                let g = bytes[1];
                let b = bytes[2];
                let expand = |c: u8| {
                    let v = match c {
                        b'0'..=b'9' => c - b'0',
                        b'a'..=b'f' => c - b'a' + 10,
                        b'A'..=b'F' => c - b'A' + 10,
                        _ => 0,
                    };
                    ((v << 4) | v) as f32 / 255.0
                };
                [expand(r), expand(g), expand(b), 1.0]
            }
            6 => [
                val(0) as f32 / 255.0,
                val(2) as f32 / 255.0,
                val(4) as f32 / 255.0,
                1.0,
            ],
            8 => [
                val(0) as f32 / 255.0,
                val(2) as f32 / 255.0,
                val(4) as f32 / 255.0,
                val(6) as f32 / 255.0,
            ],
            _ => [0.5, 0.5, 0.5, 1.0],
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|x| x.strip_suffix(')'))
    {
        let parts: Vec<f32> = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<f32>().ok())
            .collect();
        if parts.len() >= 3 {
            let a = parts.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            return [
                (parts[0] / 255.0).clamp(0.0, 1.0),
                (parts[1] / 255.0).clamp(0.0, 1.0),
                (parts[2] / 255.0).clamp(0.0, 1.0),
                a,
            ];
        }
    }
    [0.5, 0.5, 0.5, 1.0]
}

fn axis_aligned_rect(ring: &[[f32; 2]]) -> Option<[f32; 4]> {
    let n = if ring.len() == 5
        && (ring[0][0] - ring[4][0]).abs() < 0.05
        && (ring[0][1] - ring[4][1]).abs() < 0.05
    {
        4
    } else if ring.len() == 4 {
        4
    } else {
        return None;
    };
    let mut xs = [ring[0][0]; 4];
    let mut ys = [ring[0][1]; 4];
    for i in 0..n {
        xs[i] = ring[i][0];
        ys[i] = ring[i][1];
    }
    let min_x = xs.into_iter().fold(f32::INFINITY, f32::min);
    let max_x = xs.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let min_y = ys.into_iter().fold(f32::INFINITY, f32::min);
    let max_y = ys.into_iter().fold(f32::NEG_INFINITY, f32::max);
    for i in 0..n {
        let on_x = (xs[i] - min_x).abs() < 0.05 || (xs[i] - max_x).abs() < 0.05;
        let on_y = (ys[i] - min_y).abs() < 0.05 || (ys[i] - max_y).abs() < 0.05;
        if !on_x || !on_y {
            return None;
        }
    }
    Some([min_x, min_y, max_x - min_x, max_y - min_y])
}

/// Build a [`PlotGpuBatch`] from a serialized `PlotScene` JSON object at pixel `scale`.
pub fn batch_from_scene_json(
    scene: &Value,
    scale: f32,
) -> Result<(PlotGpuBatch, u32, u32), String> {
    let w = scene
        .get("width")
        .and_then(Value::as_f64)
        .ok_or("scene missing width")?;
    let h = scene
        .get("height")
        .and_then(Value::as_f64)
        .ok_or("scene missing height")?;
    let pw = ((w * scale as f64).round() as u32).max(1);
    let ph = ((h * scale as f64).round() as u32).max(1);
    let bg = scene
        .get("theme")
        .and_then(|t| t.get("bg"))
        .and_then(Value::as_str)
        .map(parse_color)
        .unwrap_or([0.067, 0.075, 0.094, 1.0]);
    let mut batch = PlotGpuBatch {
        background: bg,
        ..Default::default()
    };
    let Some(marks) = scene.get("marks").and_then(Value::as_array) else {
        return Ok((batch, pw, ph));
    };
    for m in marks {
        match m.get("kind").and_then(Value::as_str) {
            Some("circle") => {
                let x = m.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32 * scale;
                let y = m.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32 * scale;
                let r = m.get("r").and_then(Value::as_f64).unwrap_or(0.0) as f32 * scale;
                if let Some(fill) = m.get("fill").and_then(Value::as_str) {
                    batch.push_disc(x, y, r, parse_color(fill));
                }
            }
            Some("path") => {
                let closed = m.get("closed").and_then(Value::as_bool).unwrap_or(false);
                let dash = if m.get("dash").and_then(Value::as_bool).unwrap_or(false) {
                    4.0 * scale
                } else {
                    0.0
                };
                let stroke_w = m.get("width").and_then(Value::as_f64).unwrap_or(1.0) as f32 * scale;
                let fill = m.get("fill").and_then(Value::as_str).map(parse_color);
                let stroke = m.get("stroke").and_then(Value::as_str).map(parse_color);
                let Some(rings) = m.get("rings").and_then(Value::as_array) else {
                    continue;
                };
                for r_val in rings {
                    let Some(arr) = r_val.as_array() else {
                        continue;
                    };
                    let mut pts: Vec<[f32; 2]> =
                        Vec::with_capacity(arr.len() + usize::from(closed));
                    for p in arr {
                        if let Some(xy) = p.as_array()
                            && xy.len() >= 2
                            && let (Some(x), Some(y)) = (xy[0].as_f64(), xy[1].as_f64())
                        {
                            pts.push([x as f32 * scale, y as f32 * scale]);
                        }
                    }
                    if pts.is_empty() {
                        continue;
                    }
                    if let Some(fc) = fill {
                        if let Some([rx, ry, rw, rh]) = axis_aligned_rect(&pts) {
                            batch.push_rect(rx, ry, rw, rh, fc);
                        } else {
                            batch.push_poly(&pts, fc);
                        }
                    }
                    if let Some(sc) = stroke {
                        if closed && pts.len() >= 2 {
                            pts.push(pts[0]);
                        }
                        batch.push_polyline(&pts, stroke_w, dash, sc);
                    }
                }
            }
            _ => {}
        }
    }
    Ok((batch, pw, ph))
}
