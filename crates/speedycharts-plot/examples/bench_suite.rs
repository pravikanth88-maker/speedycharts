//! Reproducible CPU/plot benchmark harness.
//! Run with: `cargo run --release -p speedycharts-plot --example bench_suite`

use serde_json::json;
use speedycharts_plot::decimate::{bin_density, lttb};
use std::time::Instant;

fn make_series(n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            let y = (x * 0.013).sin() * 40.0 + (x * 0.0017).cos() * 25.0 + (x * 0.0001);
            (x, y)
        })
        .collect()
}

fn make_cloud(n: usize) -> Vec<(f64, f64)> {
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((s >> 33) as f64) / (u32::MAX as f64)
    };
    (0..n).map(|_| (next() * 100.0, next() * 100.0)).collect()
}

fn bench<F: FnOnce() -> R, R>(name: &str, f: F) -> R {
    let t0 = Instant::now();
    let r = f();
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("{name:<42} {ms:8.2} ms");
    r
}

fn main() {
    println!("SpeedyCharts plot & decimation benchmark (release)");
    println!("{}", "-".repeat(54));

    let s100k = make_series(100_000);
    let out100k = bench("LTTB 100,000 -> 2,000 pts", || lttb(&s100k, 2_000));
    assert_eq!(out100k.len(), 2_000);

    let s1m = make_series(1_000_000);
    let out1m = bench("LTTB 1,000,000 -> 2,000 pts", || lttb(&s1m, 2_000));
    assert_eq!(out1m.len(), 2_000);

    let c100k = make_cloud(100_000);
    let g100k = bench("bin_density 100,000 -> 128x64", || {
        bin_density(&c100k, 128, 64)
    });
    assert_eq!(g100k.unwrap().bins.iter().sum::<u32>(), 100_000);

    let c1m = make_cloud(1_000_000);
    let g1m = bench("bin_density 1,000,000 -> 128x64", || {
        bin_density(&c1m, 128, 64)
    });
    assert_eq!(g1m.unwrap().bins.iter().sum::<u32>(), 1_000_000);

    let cloud_rows: Vec<_> = c100k
        .iter()
        .take(50_000)
        .map(|&(x, y)| json!({ "x": x, "y": y }))
        .collect();
    let sd_spec = json!({
        "type": "scatter_density",
        "x": "x",
        "y": "y",
        "cols": 64,
        "rows": 48,
        "width": 640,
        "height": 400,
        "data": cloud_rows,
    });
    let sd_scene = bench("scatter_density scene (50k pts)", || {
        speedycharts_plot::draw(&sd_spec).expect("scatter_density")
    });
    println!("  -> {} marks", sd_scene.marks.len());

    let dashboard_types = [
        "line",
        "area",
        "bar",
        "stacked_bar",
        "combo",
        "scatter",
        "bubble",
        "scatter_density",
        "heatmap",
        "histogram",
        "donut",
        "waterfall",
    ];
    let specs: Vec<_> = dashboard_types
        .iter()
        .map(|t| speedycharts_plot::find(t).expect(t).example())
        .collect();
    let total_marks = bench("12-chart dashboard scene build", || {
        specs
            .iter()
            .map(|sp| speedycharts_plot::draw(sp).expect("draw").marks.len())
            .sum::<usize>()
    });
    println!("  -> {total_marks} total marks across 12 charts");
}
