//! Fast downsampling (LTTB) and 2D scatter-density binning.
//!
//! Matches the exact coordinate mapping of `speedycharts-render/src/shaders/density.wgsl`
//! so WebGPU compute shaders and WebGL2 / Canvas2D / SVG produce identical density grids.

/// Largest Triangle Three Buckets (Sveinn Steinarsson, 2013).
/// Keeps first and last points and selects the single point per bucket that maximizes
/// the triangle area with the previous selected point and next bucket average.
pub fn lttb(points: &[(f64, f64)], threshold: usize) -> Vec<(f64, f64)> {
    let n = points.len();
    if threshold >= n || threshold < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(threshold);
    out.push(points[0]);

    let bucket_size = (n - 2) as f64 / (threshold - 2) as f64;
    let mut a = 0usize;

    for i in 0..(threshold - 2) {
        let range_start = ((i as f64) * bucket_size).floor() as usize + 1;
        let range_end = (((i + 1) as f64) * bucket_size).floor() as usize + 1;
        let range_end = range_end.min(n - 1);

        let avg_start = range_end;
        let avg_end = (((i + 2) as f64) * bucket_size).floor() as usize + 1;
        let avg_end = avg_end.min(n);

        let mut avg_x = 0.0;
        let mut avg_y = 0.0;
        let avg_len = avg_end.saturating_sub(avg_start);
        if avg_len > 0 {
            for &(x, y) in &points[avg_start..avg_end] {
                avg_x += x;
                avg_y += y;
            }
            avg_x /= avg_len as f64;
            avg_y /= avg_len as f64;
        } else {
            avg_x = points[n - 1].0;
            avg_y = points[n - 1].1;
        }

        let (ax, ay) = points[a];
        let mut best_area = -1.0;
        let mut best_idx = range_start;
        for (j, &(px, py)) in points[range_start..range_end].iter().enumerate() {
            let area = ((ax - avg_x) * (py - ay) - (ax - px) * (avg_y - ay)).abs();
            if area > best_area {
                best_area = area;
                best_idx = range_start + j;
            }
        }
        out.push(points[best_idx]);
        a = best_idx;
    }

    out.push(points[n - 1]);
    out
}

/// A 2D histogram grid produced by CPU binning (or read back from the GPU compute shader).
#[derive(Clone, Debug)]
pub struct DensityGrid {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub cols: usize,
    pub rows: usize,
    pub bins: Vec<u32>,
    pub max_count: u32,
}

/// Bin `(x, y)` points into a `cols × rows` histogram grid matching `density.wgsl`.
pub fn bin_density(points: &[(f64, f64)], cols: usize, rows: usize) -> Option<DensityGrid> {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut valid = 0usize;
    for &(x, y) in points {
        if x.is_finite() && y.is_finite() {
            x_min = x_min.min(x);
            x_max = x_max.max(x);
            y_min = y_min.min(y);
            y_max = y_max.max(y);
            valid += 1;
        }
    }
    if valid == 0 {
        return None;
    }
    let dx = (x_max - x_min).max(1e-12);
    let dy = (y_max - y_min).max(1e-12);
    let x_inv = 1.0 / dx;
    let y_inv = 1.0 / dy;
    let mut bins = vec![0u32; cols * rows];
    let mut max_count = 0u32;
    for &(x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let nx = (x - x_min) * x_inv;
        let ny = (y - y_min) * y_inv;
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            continue;
        }
        let col = ((nx * cols as f64) as usize).min(cols - 1);
        let row = ((ny * rows as f64) as usize).min(rows - 1);
        let idx = row * cols + col;
        let next = bins[idx] + 1;
        bins[idx] = next;
        if next > max_count {
            max_count = next;
        }
    }
    Some(DensityGrid {
        x_min,
        x_max,
        y_min,
        y_max,
        cols,
        rows,
        bins,
        max_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lttb_preserves_endpoints_and_spike() {
        let mut pts: Vec<(f64, f64)> = (0..1000)
            .map(|i| (i as f64, (i as f64 * 0.05).sin()))
            .collect();
        pts[420] = (420.0, 25.0); // prominent spike must survive
        let out = lttb(&pts, 50);
        assert_eq!(out.len(), 50);
        assert_eq!(out[0], pts[0]);
        assert_eq!(out[49], pts[999]);
        assert!(out.iter().any(|&(_, y)| (y - 25.0).abs() < 1e-9));
    }

    #[test]
    fn bin_density_counts_all_points() {
        let pts = vec![(0.0, 0.0), (0.0, 0.0), (10.0, 10.0), (5.0, 5.0)];
        let g = bin_density(&pts, 4, 4).unwrap();
        assert_eq!(g.bins.iter().sum::<u32>(), 4);
        assert_eq!(g.max_count, 2);
        assert_eq!(g.bins[0], 2);
    }
}
