//! Turn the marks of a `PlotScene`, as JSON, into a `PlotGpuBatch`.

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
    let same = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.05 && (a[1] - b[1]).abs() < 0.05;
    let n = 4;
    if ring.len() != n && !(ring.len() == 5 && same(ring[0], ring[4])) {
        return None;
    }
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

/// The size of the scene in physical pixels at `scale`.
pub fn scene_size(scene: &Value, scale: f32) -> Result<(u32, u32), String> {
    let side = |name: &str| {
        let v = scene.get(name).and_then(Value::as_f64);
        v.map(|v| ((v * scale as f64).round() as u32).max(1))
            .ok_or_else(|| format!("scene missing {name}"))
    };
    Ok((side("width")?, side("height")?))
}

/// How many times larger than shown to paint, so that every shown pixel averages about
/// 16 samples on an ordinary screen and no fewer than 4 on a sharp one.
pub fn oversample(scale: f32, msaa: u32, (width, height): (u32, u32), max_size: u32) -> u32 {
    const MAX_PIXELS: u64 = 16 << 20;
    let mut k = if scale < 2.0 { 2 } else { 1 } * if msaa < 4 { 2 } else { 1 };
    while k > 1
        && (width.max(height) * k > max_size
            || width as u64 * height as u64 * (k * k) as u64 > MAX_PIXELS)
    {
        k /= 2;
    }
    k
}

/// Build a [`PlotGpuBatch`] from the scene's shapes; text is left to the caller.
pub fn batch_from_scene(scene: &Value, scale: f32) -> PlotGpuBatch {
    let mut batch = PlotGpuBatch::default();
    batch.background = scene
        .pointer("/theme/bg")
        .and_then(Value::as_str)
        .map_or([0.067, 0.075, 0.094, 1.0], parse_color);
    let marks = scene.get("marks").and_then(Value::as_array);
    for m in marks.into_iter().flatten() {
        let num = |name: &str, or: f64| m.get(name).and_then(Value::as_f64).unwrap_or(or) as f32;
        let flag = |name: &str| m.get(name).and_then(Value::as_bool).unwrap_or(false);
        let color = |name: &str| m.get(name).and_then(Value::as_str).map(parse_color);
        match m.get("kind").and_then(Value::as_str) {
            Some("circle") => {
                if let Some(fill) = color("fill") {
                    let center = [num("x", 0.0) * scale, num("y", 0.0) * scale];
                    batch.push_disc(center, num("r", 0.0) * scale, fill);
                }
            }
            Some("path") => {
                let rings: Vec<Vec<[f32; 2]>> = m
                    .get("rings")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_array)
                    .map(|ring| {
                        ring.iter()
                            .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                            .map(|p| p.map(|v| v as f32 * scale))
                            .collect()
                    })
                    .collect();
                if let Some(fill) = color("fill") {
                    match &rings[..] {
                        [ring] if let Some(rect) = axis_aligned_rect(ring) => {
                            batch.push_rect(rect, fill);
                        }
                        _ => batch.push_rings(&rings, fill),
                    }
                }
                if let Some(stroke) = color("stroke") {
                    let dash = if flag("dash") { 4.0 * scale } else { 0.0 };
                    let width = num("width", 1.0) * scale;
                    batch.push_lines(&rings, flag("closed"), width, dash, stroke);
                }
            }
            _ => {}
        }
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_keep_their_order_and_text_is_left_out() {
        let scene = serde_json::json!({
            "width": 100.4, "height": 50, "theme": { "bg": "#000000" },
            "marks": [
                { "kind": "path", "rings": [[[0, 5], [9, 5]]], "closed": false, "stroke": "#333", "width": 1, "dash": false },
                { "kind": "path", "rings": [[[0, 0], [9, 0], [9, 9], [0, 9]]], "closed": true, "fill": "#f00", "width": 1, "dash": false },
                { "kind": "text", "x": 1, "y": 1, "text": "a" },
                { "kind": "circle", "x": 5, "y": 5, "r": 2, "fill": "#00ff00" },
            ],
        });
        assert_eq!(scene_size(&scene, 2.0), Ok((201, 100)));
        let batch = batch_from_scene(&scene, 2.0);
        assert_eq!(batch.layers(), 3);
        let colors: Vec<_> = [1.0, 2.0, 3.0]
            .iter()
            .map(|l| batch.tris.iter().find(|v| v.layer == *l).unwrap().color)
            .collect();
        assert_eq!(
            colors,
            [[51, 51, 51, 255], [255, 0, 0, 255], [0, 255, 0, 255]]
        );
    }

    #[test]
    fn oversampling_suits_the_screen_and_the_gpu() {
        assert_eq!(oversample(1.0, 4, (1000, 400), 8192), 2);
        assert_eq!(oversample(2.0, 4, (2000, 800), 8192), 1);
        assert_eq!(oversample(1.0, 1, (1000, 400), 8192), 4);
        assert_eq!(oversample(1.0, 4, (5000, 400), 8192), 1);
        assert_eq!(oversample(1.0, 1, (3800, 2000), 16384), 1);
    }
}
