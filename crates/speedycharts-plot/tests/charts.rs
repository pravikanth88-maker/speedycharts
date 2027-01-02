//! Every type draws its example, and no odd data makes one panic or draw nonsense.

use serde_json::{Value, json};
use speedycharts_plot::finance::{Bars, breaks, bricks, figure, heikin, kagi_turns, ranges};
use speedycharts_plot::{Mark, Scene, TYPES, draw, find, stats};

fn check(sc: &Scene, what: &str, slack: f32) {
    let (w, h) = (sc.width as f32, sc.height as f32);
    let inside = |x: f32, y: f32| {
        x.is_finite()
            && y.is_finite()
            && x >= -slack
            && y >= -slack
            && x <= w + slack
            && y <= h + slack
    };
    for m in &sc.marks {
        let ok = match m {
            Mark::Path { rings, .. } => rings.iter().flatten().all(|p| inside(p[0], p[1])),
            Mark::Circle { x, y, r, .. } => inside(*x, *y) && r.is_finite() && *r >= 0.0,
            Mark::Text { x, y, size, .. } => inside(*x, *y) && *size > 0.0,
        };
        assert!(ok, "{what}: outside or not a number: {m:?}");
    }
}

/// Run a check on every type and name all that fail, not only the first.
fn all(f: impl Fn(&speedycharts_plot::Type) + std::panic::RefUnwindSafe) {
    let bad: Vec<&str> = TYPES
        .iter()
        .filter(|t| std::panic::catch_unwind(|| f(t)).is_err())
        .map(|t| t.id)
        .collect();
    assert!(bad.is_empty(), "failed: {bad:?}");
}

fn shapes(sc: &Scene) -> usize {
    sc.marks
        .iter()
        .filter(|m| !matches!(m, Mark::Text { .. }))
        .count()
}

#[test]
fn every_example_draws_inside_its_frame() {
    all(|t| {
        for (w, h) in [(900, 540), (420, 300)] {
            let mut e = t.example();
            e["width"] = json!(w);
            e["height"] = json!(h);
            let sc = draw(&e).unwrap_or_else(|x| panic!("{}: {x}", t.id));
            assert!(shapes(&sc) > 0, "{} drew nothing", t.id);
            check(&sc, t.id, 1.0);
            let svg = sc.svg();
            assert!(!svg.contains("NaN") && !svg.contains("inf"), "{}", t.id);
        }
    });
}

#[test]
fn names_are_unique_and_found_by_what_people_call_them() {
    let mut seen = std::collections::HashSet::new();
    for t in TYPES {
        for n in [t.id, t.name].iter().chain(t.also) {
            assert_eq!(find(n).map(|f| f.id), Some(t.id), "{n}");
        }
        assert!(seen.insert(t.id), "{} twice", t.id);
    }
    assert_eq!(find("Doughnut chart").unwrap().id, "donut");
    assert_eq!(find("P&F").unwrap().id, "point_figure");
    assert!(find("nonsense").is_none());
}

#[test]
fn odd_data_gives_a_message_or_a_sane_picture() {
    let odd = [
        json!([]),
        json!([{}]),
        json!([{ "x": 1 }]),
        json!([{ "x": "a", "y": null }]),
        json!([{ "x": "a", "y": 0, "value": 0, "z": 0 }]),
        json!([{ "x": 1, "y": 1, "z": 1 }, { "x": 1, "y": 1, "z": 1 }]),
        json!([{ "x": "a", "y": -5, "low": 3, "high": -3 }, { "x": "a", "y": 1e300, "low": null, "high": 2 }]),
        json!([{ "x": "a", "to": "b", "y": 5 }, { "x": "b", "to": "a", "y": 5 }]),
        json!([{ "label": "a", "parent": "a", "value": 1 }]),
        json!([{ "label": "", "parent": "", "value": 1, "x": "", "y": 3 }]),
        json!([{ "time": 1, "close": 0 }, { "time": 2, "close": 0 }, { "time": 3, "close": 0 }, { "time": 4, "close": 0 }]),
        json!([{ "time": "2026-01-01", "close": 5, "symbol": "A" }, { "time": "2026-01-02", "close": -5, "symbol": "A" }, { "time": "2026-01-01", "close": 5, "symbol": "B" }]),
        json!([{ "x": 1e-300, "y": 1e-300 }, { "x": 2e-300, "y": -1e-300 }, { "x": 3e-300, "y": 0 }]),
        json!((0..40).map(|i| json!({ "time": i * 86400, "close": 100, "symbol": if i % 2 == 0 { "A" } else { "B" } })).collect::<Vec<_>>()),
        json!((0..60).map(|i| json!({ "time": i / 3 * 86400, "close": 50 + i % 7, "symbol": (["A", "B", "C"][i % 3]) })).collect::<Vec<_>>()),
    ];
    all(|t| {
        for (i, d) in odd.iter().enumerate() {
            let e = json!({ "type": t.id, "data": d });
            if let Ok(sc) = draw(&e) {
                check(&sc, &format!("{} with data {i}", t.id), 2000.0);
            }
            // The type's own description, with columns it does not have.
            let mut e = t.example();
            e["data"] = d.clone();
            let _ = draw(&e);
        }
        // Options of the wrong kind or size.
        for bad in [
            json!(-1),
            json!(0),
            json!(1e18),
            json!("x"),
            json!([]),
            Value::Null,
        ] {
            let mut e = t.example();
            for o in [
                "bins", "box", "window", "levels", "radius", "max", "min", "hole", "steps",
                "paths", "lines", "reversal", "range", "percent", "rotate", "tilt", "hedge",
                "bars", "width", "colors", "value", "geo", "seed",
            ] {
                if !e.as_object().unwrap().contains_key(o) || t.group != "Price" {
                    e[o] = bad.clone();
                }
            }
            let _ = draw(&e);
        }
    });
}

#[test]
fn errors_say_what_to_change() {
    let says = |v: Value, part: &str| {
        let e = draw(&v).unwrap_err();
        assert!(e.contains(part), "{e}");
    };
    says(json!({ "data": [] }), "type");
    says(json!({ "type": "pie" }), "data");
    says(json!({ "type": "zebra", "data": [{ "a": 1 }] }), "zebra");
    says(
        json!({ "type": "line", "y": "price", "data": [{ "a": 1, "b": 2 }] }),
        "a, b",
    );
    says(
        json!({ "type": "ratio", "data": [{ "time": 1, "close": 2 }, { "time": 2, "close": 3 }] }),
        "2 symbols",
    );
    says(
        json!({ "type": "sankey", "data": [{ "source": "a", "target": "b", "value": 1 }, { "source": "b", "target": "a", "value": 1 }] }),
        "circle",
    );
    says(
        json!({ "type": "treemap", "data": [{ "label": "a", "parent": "b", "value": 1 }] }),
        "not a row",
    );
}

fn tips(v: Value) -> Vec<String> {
    let sc = draw(&v).unwrap();
    let tip = |m: &Mark| match m {
        Mark::Path { tip, .. } | Mark::Circle { tip, .. } => tip.clone(),
        Mark::Text { .. } => None,
    };
    sc.marks.iter().filter_map(tip).collect()
}

/// Filled areas by tip, from the outline.
fn areas(v: Value) -> Vec<(String, f64)> {
    let sc = draw(&v).unwrap();
    let area = |r: &Vec<[f32; 2]>| {
        (0..r.len())
            .map(|i| (r[i], r[(i + 1) % r.len()]))
            .map(|(a, b)| a[0] as f64 * b[1] as f64 - b[0] as f64 * a[1] as f64)
            .sum::<f64>()
            .abs()
            / 2.0
    };
    sc.marks
        .iter()
        .filter_map(|m| match m {
            Mark::Path {
                rings,
                tip: Some(t),
                closed: true,
                ..
            } => Some((t.clone(), area(&rings[0]))),
            _ => None,
        })
        .collect()
}

#[test]
fn areas_match_the_values() {
    let data = json!([{ "k": "a", "v": 60 }, { "k": "b", "v": 30 }, { "k": "c", "v": 10 }]);
    for t in ["treemap", "pie", "bar", "rose"] {
        let a = areas(json!({ "type": t, "data": data }));
        let of = |n: &str| a.iter().find(|x| x.0.starts_with(n)).unwrap().1;
        assert!((of("a") / of("b") - 2.0).abs() < 0.02, "{t}");
        assert!((of("b") / of("c") - 3.0).abs() < 0.05, "{t}");
    }
}

#[test]
fn a_waterfall_totals_and_a_pareto_adds_up() {
    let t = tips(
        json!({ "type": "waterfall", "data": [{ "x": "in", "y": 10 }, { "x": "out", "y": -4 }, { "x": "left", "y": null, "total": true }] }),
    );
    assert_eq!(t, ["in: +10\nso far 10", "out: -4\nso far 6", "left: 6"]);
    let t = tips(json!({ "type": "pareto", "data": [{ "x": "a", "y": 1 }, { "x": "b", "y": 3 }] }));
    assert_eq!(
        t,
        [
            "b: 3 (75%)\nwith those before: 75%",
            "a: 1 (25%)\nwith those before: 100%"
        ]
    );
}

#[test]
fn a_waffle_always_has_a_hundred_squares() {
    let t = tips(
        json!({ "type": "waffle", "data": [{ "x": "a", "y": 1 }, { "x": "b", "y": 1 }, { "x": "c", "y": 1 }] }),
    );
    assert_eq!(t.len(), 100);
    assert_eq!(t.iter().filter(|t| t.starts_with("a")).count(), 34);
}

#[test]
fn statistics() {
    let v = [1.0, 2.0, 3.0, 4.0];
    assert_eq!(stats::quantile(&v, 0.25), 1.75);
    assert!((stats::deviation(&v) - 1.290_994_4).abs() < 1e-6);
    assert!((stats::correlation(&v, &[2.0, 4.0, 6.0, 8.0]) - 1.0).abs() < 1e-12);
    assert!((stats::correlation(&v, &[4.0, 3.0, 2.0, 1.0]) + 1.0).abs() < 1e-12);
    // Values from tables of the normal distribution.
    for (p, z) in [
        (0.5, 0.0),
        (0.975, 1.959_964),
        (0.01, -2.326_348),
        (0.99, 2.326_348),
    ] {
        assert!((stats::normal_quantile(p) - z).abs() < 1e-5, "{p}");
    }
    // A density holds everything exactly once.
    let xs: Vec<f64> = (0..=2000).map(|i| -20.0 + i as f64 * 0.025).collect();
    let sum: f64 = stats::density_at(&v, &xs).iter().sum::<f64>() * 0.025;
    assert!((sum - 1.0).abs() < 1e-6);
    let e = stats::bins(0.0, 10.0, 5.0);
    assert!(e[0] <= 0.0 && e[e.len() - 1] > 10.0);
}

fn closes(c: &[f64]) -> Bars {
    let c = c.to_vec();
    Bars {
        name: "T".into(),
        t: (0..c.len()).map(|i| i as f64).collect(),
        o: c.clone(),
        h: c.clone(),
        l: c.clone(),
        v: vec![1.0; c.len()],
        c,
    }
}

#[test]
fn bricks_turn_only_after_two_sizes() {
    let b = bricks(&closes(&[100.0, 121.0, 111.0, 109.0, 99.0]), 10.0);
    let ends: Vec<(f64, f64)> = b.iter().map(|b| (b.1, b.2)).collect();
    // Up two; 109 is not a whole brick below 110; 99 is.
    assert_eq!(ends, [(100.0, 110.0), (110.0, 120.0), (110.0, 100.0)]);
}

#[test]
fn a_line_break_needs_the_whole_of_the_last_lines_to_turn() {
    let b = breaks(&closes(&[10.0, 11.0, 12.0, 13.0, 11.5, 10.5, 9.0, 8.0]), 3);
    let ends: Vec<(f64, f64)> = b.iter().map(|b| (b.1, b.2)).collect();
    assert_eq!(
        ends,
        [
            (10.0, 11.0),
            (11.0, 12.0),
            (12.0, 13.0),
            (12.0, 9.0),
            (9.0, 8.0)
        ]
    );
}

#[test]
fn kagi_goes_on_until_it_reverses() {
    let p = kagi_turns(
        &closes(&[10.0, 12.0, 15.0, 14.0, 16.0, 12.0, 13.0, 9.0]),
        |_| 3.0,
    );
    assert_eq!(p.iter().map(|p| p.1).collect::<Vec<_>>(), [10.0, 16.0, 9.0]);
}

#[test]
fn point_and_figure_columns() {
    let p = figure(&closes(&[10.0, 13.0, 14.5, 12.0, 11.0, 12.0, 14.0]), 1.0, 3);
    let c: Vec<(bool, i64, i64)> = p.iter().map(|c| (c.0, c.1, c.2)).collect();
    assert_eq!(c, [(true, 10, 14), (false, 11, 13), (true, 12, 14)]);
}

#[test]
fn range_bars_all_cover_the_range() {
    let b = Bars {
        name: "T".into(),
        t: vec![0.0],
        o: vec![100.0],
        h: vec![104.0],
        l: vec![99.0],
        c: vec![103.0],
        v: vec![1.0],
    };
    // Down to 99, up to 104 in steps of two from there, then down.
    let ends: Vec<(f64, f64)> = ranges(&b, 2.0).iter().map(|r| (r.1, r.2)).collect();
    assert_eq!(ends, [(100.0, 101.0), (101.0, 103.0)]);
}

#[test]
fn heikin_ashi_averages() {
    let b = Bars {
        name: "T".into(),
        t: vec![0.0, 1.0],
        o: vec![10.0, 12.0],
        h: vec![14.0, 15.0],
        l: vec![9.0, 11.0],
        c: vec![12.0, 14.0],
        v: vec![1.0; 2],
    };
    let h = heikin(&b);
    assert_eq!(
        (h.c[0], h.o[0], h.o[1], h.c[1]),
        (11.25, 11.0, 11.125, 13.0)
    );
}

#[test]
fn a_drawdown_is_measured_from_the_high() {
    let rows: Vec<Value> = [100.0, 120.0, 90.0, 120.0]
        .iter()
        .enumerate()
        .map(|(i, c)| json!({ "time": 1_700_000_000 + i * 86_400, "close": c }))
        .collect();
    let t = tips(json!({ "type": "drawdown", "data": rows }));
    assert!(t.iter().any(|t| t.ends_with("-25")), "{t:?}");
}

#[test]
fn simulations_are_the_same_every_time() {
    for id in ["monte_carlo", "efficient_frontier"] {
        let e = find(id).unwrap().example();
        assert_eq!(draw(&e).unwrap().svg(), draw(&e).unwrap().svg());
    }
}

#[test]
fn a_single_top_is_the_root_itself() {
    let sc = draw(&find("org").unwrap().example()).unwrap();
    let words: Vec<&str> = sc
        .marks
        .iter()
        .filter_map(|m| {
            if let Mark::Text {
                text, bold: false, ..
            } = m
            {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(words.len(), 9, "{words:?}");
    assert_eq!(tips(find("org").unwrap().example()).len(), 9);
}

#[test]
fn dual_axis_bands_ref_lines_and_null_gaps() {
    let spec = json!({
        "type": "line",
        "x": "date",
        "y": ["price", "yield"],
        "yRight": ["yield"],
        "dashed": ["yield"],
        "bands": [{ "from": "2026-01-02", "to": "2026-01-04", "label": "Window" }],
        "refLines": [{ "value": 105, "axis": "y", "label": "Target" }],
        "data": [
            { "date": "2026-01-01", "price": 100.0, "yield": 4.1 },
            { "date": "2026-01-02", "price": 104.0, "yield": 4.3 },
            { "date": "2026-01-03", "price": null,  "yield": 4.5 },
            { "date": "2026-01-04", "price": 108.0, "yield": 4.7 },
            { "date": "2026-01-05", "price": 110.0, "yield": 4.8 }
        ]
    });
    let sc = draw(&spec).unwrap();
    let meta = sc.plot.as_ref().expect("plot metadata should be populated");
    assert_eq!(meta.x_kind, "time");
    assert!(meta.y_right_min.is_some() && meta.y_right_max.is_some());
    assert_eq!(meta.series.len(), 2);
    assert_eq!(meta.series[0].axis, "left");
    assert_eq!(meta.series[1].axis, "right");
    assert_eq!(meta.crosshair.len(), 2);

    // spanGaps defaults to false: "price" splits into two open line segments.
    let price_segs = sc
        .marks
        .iter()
        .filter(|m| matches!(m, Mark::Path { closed: false, width, dash: false, .. } if (*width - 2.0).abs() < 0.01))
        .count();
    assert_eq!(price_segs, 2, "expected 2 segments when spanGaps is false");

    let mut bridged = spec.clone();
    bridged["spanGaps"] = json!(true);
    let sc_bridged = draw(&bridged).unwrap();
    let bridged_segs = sc_bridged
        .marks
        .iter()
        .filter(|m| matches!(m, Mark::Path { closed: false, width, dash: false, .. } if (*width - 2.0).abs() < 0.01))
        .count();
    assert_eq!(bridged_segs, 1, "expected 1 segment when spanGaps is true");

    // Legend hidden series keeps legend entry while omitting crosshair readout.
    let mut hidden = spec.clone();
    hidden["hidden"] = json!(["yield"]);
    let sc_hidden = draw(&hidden).unwrap();
    let hm = sc_hidden.plot.as_ref().unwrap();
    assert!(hm.series.iter().any(|s| s.name == "yield" && s.hidden));
    assert_eq!(hm.crosshair.len(), 1);
}

#[test]
fn topojson_projections_geo_cache_and_selected_highlight() {
    let topo = json!({
        "type": "Topology",
        "transform": { "scale": [0.1, 0.1], "translate": [70.0, 10.0] },
        "objects": {
            "regions": {
                "type": "GeometryCollection",
                "geometries": [
                    { "type": "Polygon", "id": "R1", "properties": { "name": "Alpha" }, "arcs": [[0, 1]] },
                    { "type": "Polygon", "id": "R2", "properties": { "name": "Beta"  }, "arcs": [[-1, 2]] }
                ]
            }
        },
        "arcs": [
            [[0, 0], [0, 50]],
            [[0, 50], [-40, 0], [0, -50], [40, 0]],
            [[0, 0], [40, 0], [0, 50], [-40, 0]]
        ]
    });
    speedycharts_plot::register_geo("test_topo", topo);
    assert!(speedycharts_plot::list_geo().contains(&"test_topo".to_string()));
    for proj in ["equirectangular", "mercator", "natural_earth", "identity"] {
        let sc = draw(&json!({
            "type": "choropleth",
            "geoRef": "test_topo",
            "projection": proj,
            "scaleMode": "sqrt",
            "selected": "Alpha",
            "selectedColor": "#ffffff",
            "label": "region",
            "value": "val",
            "data": [{ "region": "Alpha", "val": 10 }, { "region": "Beta", "val": 40 }]
        }))
        .unwrap_or_else(|e| panic!("{proj}: {e}"));
        check(&sc, proj, 1.0);
        let hits: Vec<_> = sc
            .marks
            .iter()
            .filter_map(|m| match m {
                Mark::Path {
                    hit: Some(h),
                    width,
                    ..
                } if h.feature_name.is_some() => Some((h.feature_name.clone().unwrap(), *width)),
                _ => None,
            })
            .collect();
        assert_eq!(hits.len(), 2, "{proj}");
        assert!(
            hits.iter().any(|(n, w)| n == "Alpha" && *w > 2.0),
            "selected border missing on {proj}"
        );
    }
    assert!(speedycharts_plot::unregister_geo("test_topo"));
}

#[test]
fn labels_are_whole_and_clear_of_the_shapes() {
    let scene = |id: &str, w: u32| {
        let mut e = find(id).unwrap().example();
        e["width"] = json!(w);
        e["height"] = json!(320);
        draw(&e).unwrap()
    };
    let texts = |sc: &Scene| -> Vec<(String, f32)> {
        sc.marks
            .iter()
            .filter_map(|m| match m {
                Mark::Text { text, x, .. } => Some((text.to_string(), *x)),
                _ => None,
            })
            .collect()
    };
    for id in ["candlestick", "ohlc", "renko", "heikin_ashi"] {
        for (t, _) in texts(&scene(id, 480)) {
            assert!(!t.contains('…'), "{id}: {t}");
        }
    }
    let t = texts(&scene("seasonality", 480));
    let numbers = t.iter().filter(|t| t.0.parse::<f64>().is_ok()).count();
    assert!(numbers >= 36, "every month has its number: {numbers}");
    assert!(
        texts(&scene("spread", 480))
            .iter()
            .all(|t| !t.0.contains("- -"))
    );

    let sc = scene("pyramid", 480);
    let edge = sc
        .marks
        .iter()
        .filter_map(|m| match m {
            Mark::Path { rings, .. } => Some(rings),
            _ => None,
        })
        .flatten()
        .flatten()
        .map(|p| p[0])
        .fold(0.0, f32::max);
    let (name, x) = texts(&sc)
        .into_iter()
        .find(|t| t.0 == "Technology")
        .unwrap();
    assert!(
        x - name.len() as f32 * 3.6 > edge,
        "{name} at {x}, shape to {edge}"
    );
}
