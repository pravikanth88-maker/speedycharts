//! The catalogue: each type with what it needs and an example, which the gallery shows and
//! the tests draw.

use crate::{
    Type, business as b, finance as f, flow as l, radial as r, space as p, stats as s, tree as t,
};
use serde_json::{Map, Value, json};

/// Made-up numbers that are the same every time.
fn rough(i: usize) -> f64 {
    let x = (i as f64 * 12.9898).sin() * 43_758.545_3;
    x - x.floor()
}

/// Roughly bell-shaped, around zero.
fn bell(i: usize) -> f64 {
    (0..6).map(|k| rough(i * 7 + k)).sum::<f64>() - 3.0
}

fn months() -> Value {
    let v = [
        (120, 90, 45),
        (132, 98, 50),
        (101, 110, 62),
        (134, 105, 58),
        (160, 121, 71),
        (190, 118, 80),
        (210, 130, 77),
        (182, 142, 91),
    ];
    let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug"];
    json!({ "x": "month", "data": names.iter().zip(v).map(|(m, v)| json!({ "month": m, "North": v.0, "South": v.1, "West": v.2 })).collect::<Vec<_>>() })
}

fn shares() -> Value {
    json!({ "label": "sector", "value": "weight", "data": [
        { "sector": "Finance", "weight": 34 }, { "sector": "Technology", "weight": 21 }, { "sector": "Energy", "weight": 14 },
        { "sector": "Consumer", "weight": 12 }, { "sector": "Health", "weight": 9 }, { "sector": "Metals", "weight": 6 }, { "sector": "Other", "weight": 4 }
    ] })
}

fn groups(n: usize, sets: usize) -> Value {
    let names = ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"];
    let rows: Vec<Value> = (0..sets).flat_map(|g| (0..n).map(move |i| json!({ "team": names[g], "score": ((bell(g * 1000 + i) * (6.0 + g as f64 * 2.0) + 50.0 + g as f64 * 7.0) * 10.0).round() / 10.0 }))).collect();
    json!({ "series": "team", "value": "score", "data": rows })
}

fn cloud() -> Value {
    let rows: Vec<Value> = (0..150)
        .map(|i| {
            let (a, g) = (bell(i) * 10.0 + 50.0, i % 3);
            json!({ "height": a.round(), "weight": (a * 0.8 + bell(i + 500) * 6.0 + g as f64 * 8.0).round(), "age": (rough(i + 900) * 60.0 + 10.0).round(), "score": (100.0 - a + bell(i + 700) * 9.0).round(), "kind": (["Red", "Green", "Blue"][g]) })
        })
        .collect();
    json!({ "x": "height", "y": "weight", "data": rows })
}

fn more(mut v: Value, extra: Value) -> Value {
    for (k, x) in extra.as_object().into_iter().flatten() {
        v[k] = x.clone();
    }
    v
}

/// Daily bars for some symbols that partly move together.
pub fn sample_bars(symbols: usize, n: usize) -> Value {
    let names = ["ALPHA", "BRAVO", "CEDAR", "DELTA", "EMBER", "FJORD"];
    let mut c: Map<String, Value> = Map::new();
    let mut col: [Vec<Value>; 7] = Default::default();
    for (k, name) in names.iter().enumerate().take(symbols) {
        let mut price = 100.0 + 40.0 * k as f64;
        // Weekdays from Monday 2 January 2023.
        for i in 0..n {
            let day = (i / 5 * 7 + i % 5) as f64;
            let (all, own) = (bell(i + 50), bell(i * 3 + 7000 * (k + 1)));
            let open = price * (1.0 + bell(i + 9000 * (k + 1)) * 0.002);
            price *= 1.0 + 0.0004 + all * 0.009 * (0.5 + 0.2 * k as f64) + own * 0.008;
            let (hi, lo) = (
                open.max(price) * (1.0 + rough(i + k) * 0.008),
                open.min(price) * (1.0 - rough(i + k + 77) * 0.008),
            );
            let cents = |v: f64| json!((v * 100.0).round() / 100.0);
            let row = [
                json!(1_672_617_600.0 + day * 86_400.0),
                json!(name),
                cents(open),
                cents(hi),
                cents(lo),
                cents(price),
                json!((rough(i + k * 31) * 9e5 + 2e5).round()),
            ];
            col.iter_mut().zip(row).for_each(|(c, v)| c.push(v));
        }
    }
    for (name, v) in ["time", "symbol", "open", "high", "low", "close", "volume"]
        .into_iter()
        .zip(col)
    {
        c.insert(name.into(), json!(v));
    }
    json!({ "data": c })
}

fn one() -> Value {
    sample_bars(1, 90)
}
fn long() -> Value {
    sample_bars(1, 520)
}
fn two() -> Value {
    sample_bars(2, 260)
}
fn many() -> Value {
    sample_bars(5, 260)
}

fn files() -> Value {
    let rows = [
        ("Equity", "Banks", "HDFC", 30, 1.2),
        ("Equity", "Banks", "ICICI", 22, -0.8),
        ("Equity", "Banks", "SBI", 14, 2.1),
        ("Equity", "IT", "Infosys", 18, -1.9),
        ("Equity", "IT", "TCS", 20, 0.4),
        ("Equity", "Energy", "Reliance", 28, 1.0),
        ("Debt", "Government", "10 year", 24, 0.1),
        ("Debt", "Government", "5 year", 12, 0.2),
        ("Debt", "Company", "AAA", 10, -0.3),
        ("Gold", "", "", 16, 1.6),
    ];
    let data: Vec<Value> = rows
        .iter()
        .map(|r| json!({ "class": r.0, "group": r.1, "name": r.2, "value": r.3, "change": r.4 }))
        .collect();
    json!({ "levels": ["class", "group", "name"], "value": "value", "data": data })
}

fn staff() -> Value {
    json!({ "label": "name", "parent": "boss", "data": [
        { "name": "Chief", "boss": "" }, { "name": "Research", "boss": "Chief" }, { "name": "Trading", "boss": "Chief" }, { "name": "Risk", "boss": "Chief" },
        { "name": "Data", "boss": "Research" }, { "name": "Models", "boss": "Research" }, { "name": "Equity", "boss": "Trading" }, { "name": "Options", "boss": "Trading" }, { "name": "Limits", "boss": "Risk" }
    ] })
}

fn flows() -> Value {
    json!({ "source": "from", "target": "to", "value": "amount", "data": [
        { "from": "Salary", "to": "Income", "amount": 80 }, { "from": "Dividends", "to": "Income", "amount": 12 }, { "from": "Income", "to": "Tax", "amount": 20 },
        { "from": "Income", "to": "Savings", "amount": 27 }, { "from": "Income", "to": "Spending", "amount": 45 }, { "from": "Spending", "to": "Rent", "amount": 22 },
        { "from": "Spending", "to": "Food", "amount": 14 }, { "from": "Spending", "to": "Travel", "amount": 9 }
    ] })
}

fn web() -> Value {
    let n = ["Ann", "Bo", "Cy", "Di", "Ed", "Flo", "Gus", "Hal"];
    let rows: Vec<Value> = (0..16)
        .map(|i| (i % 8, (i * 3 + 1 + i / 8) % 8, 1 + (rough(i) * 9.0) as i32))
        .filter(|r| r.0 != r.1)
        .map(|r| json!({ "from": n[r.0], "to": n[r.1], "calls": r.2 }))
        .collect();
    json!({ "source": "from", "target": "to", "value": "calls", "data": rows })
}

fn grid() -> Value {
    let rows: Vec<Value> = (0..21 * 21)
        .map(|i| ((i % 21) as f64 / 2.0 - 5.0, (i / 21) as f64 / 2.0 - 5.0))
        .map(|(x, y): (f64, f64)| json!({ "x": x, "y": y, "z": ((x.hypot(y)).cos() * 40.0 / (1.0 + x.hypot(y) * 0.4)).round() / 10.0 }))
        .collect();
    json!({ "x": "x", "y": "y", "value": "z", "data": rows })
}

fn lands() -> Value {
    let names = ["North", "East", "South", "West", "Middle", "Coast"];
    let areas: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (x, y) = (72.0 + (i % 3) as f64 * 4.0, 12.0 + (i / 3) as f64 * 5.0);
            let k = i as f64 * 0.3;
            json!({ "type": "Feature", "properties": { "name": n }, "geometry": { "type": "Polygon", "coordinates": [[[x, y], [x + 4.0, y + k * 0.2], [x + 4.0, y + 5.0], [x + 2.0, y + 5.0 + k * 0.3], [x, y + 5.0], [x, y]]] } })
        })
        .collect();
    json!({ "type": "FeatureCollection", "features": areas })
}

macro_rules! types {
    ($($group:literal { $($id:literal $name:literal [$($also:literal)*] $about:literal, $needs:literal, $example:expr, $draw:expr;)* })*) => {
        pub static TYPES: &[Type] = &[$($(Type {
            id: $id, name: $name, group: $group, about: $about, needs: $needs, also: &[$($also),*], example: || $example, draw: $draw,
        }),*),*];
    };
}

types! {
    "Lines and areas" {
        "line" "Line" [] "Values along an order or over time.", "x, y (one or more), or y + series; options smooth, points, log", months(), b::line;
        "spline" "Smooth line" ["curve"] "A line rounded through its points.", "the same as line", months(), b::spline;
        "step" "Step line" ["stepped"] "Values that hold until they change.", "the same as line", months(), b::step;
        "area" "Area" [] "Lines filled to zero.", "the same as line", months(), b::area;
        "stacked_area" "Stacked area" [] "Parts that add up to a total over time.", "the same as line, values of zero or more", months(), b::stacked_area;
        "percent_area" "100% area" ["normalized area"] "Shares of the total over time.", "the same as line, values of zero or more", months(), b::percent_area;
        "stream" "Stream graph" ["themeriver" "streamgraph"] "Stacked parts around a middle line.", "the same as line, values of zero or more", months(), b::stream;
        "range_area" "Range area" ["band" "difference"] "A band between a low and a high.", "x, low, high, optional y", json!({ "x": "day", "data": (0..20).map(|i| json!({ "day": i + 1, "low": 20.0 + bell(i) * 2.0, "high": 28.0 + bell(i + 40) * 2.0, "y": 24.0 + bell(i + 90) })).collect::<Vec<_>>() }), b::range_area;
        "sparklines" "Sparklines" ["sparkline"] "A small line per column or symbol, with its last value and change.", "columns of numbers, or price bars", many(), f::sparklines;
    }
    "Bars" {
        "bar" "Bar" ["column" "grouped bar"] "Amounts by category, side by side.", "x, y (one or more), or y + series; options horizontal, sort (desc|asc)", months(), b::bar;
        "stacked_bar" "Stacked bar" ["stacked column"] "Amounts by category, split into parts.", "the same as bar", months(), b::stacked_bar;
        "percent_bar" "100% bar" ["normalized bar"] "Shares by category.", "the same as bar", more(months(), json!({ "horizontal": true })), b::percent_bar;
        "combo" "Bars and lines" ["mixed" "bar and line"] "Bars for the first column, lines for the others on their own scale.", "x, two or more y", months(), b::combo;
        "range_bar" "Range bar" ["floating bar"] "From a low to a high per category.", "x, low, high; option horizontal", json!({ "x": "city", "data": [{ "city": "Delhi", "low": 8, "high": 41 }, { "city": "Mumbai", "low": 17, "high": 35 }, { "city": "Pune", "low": 11, "high": 38 }] }), b::range_bar;
        "waterfall" "Waterfall" ["bridge"] "How gains and losses lead from one total to the next.", "x, y, optional total (true on totals)", json!({ "x": "step", "value": "amount", "data": [{ "step": "Revenue", "amount": 420, "total": true }, { "step": "Costs", "amount": -180 }, { "step": "Staff", "amount": -90 }, { "step": "Interest", "amount": 25 }, { "step": "Tax", "amount": -40 }, { "step": "Profit", "amount": null, "total": true }] }), b::waterfall;
        "pareto" "Pareto" [] "Causes from most to least, with the share they add up to.", "x, y", shares(), b::pareto;
        "lollipop" "Lollipop" [] "Bars as dots on sticks.", "x, y; options horizontal, sort", more(shares(), json!({ "x": "sector", "horizontal": true })), b::lollipop;
        "dumbbell" "Dumbbell" ["dot plot" "connected dot plot"] "The gap between two values per category.", "x, two or more y", json!({ "x": "team", "data": [{ "team": "Alpha", "Before": 40, "After": 62 }, { "team": "Beta", "Before": 55, "After": 51 }, { "team": "Gamma", "Before": 30, "After": 58 }] }), b::dumbbell;
        "slope" "Slope" ["slopegraph"] "Change between a few moments, named at the end.", "x, y + series, or several y", more(months(), json!({ "x": "month" })), b::slope;
        "bump" "Bump" ["rank"] "Rank over time.", "x, y + series, or several y", months(), b::bump;
        "marimekko" "Marimekko" ["mekko" "mosaic"] "Shares whose widths are shares too.", "x, several y, or y + series", months(), b::marimekko;
        "bullet" "Bullet" [] "A measure against its target.", "label, value, optional target and max", json!({ "label": "goal", "data": [{ "goal": "Revenue", "value": 270, "target": 260, "max": 320 }, { "goal": "Profit", "value": 21, "target": 27, "max": 30 }, { "goal": "Clients", "value": 1600, "target": 2100, "max": 2500 }] }), b::bullet;
        "gantt" "Gantt" ["timeline"] "Tasks over time.", "label, start, end, optional series and progress", json!({ "label": "task", "series": "team", "data": [{ "task": "Design", "start": "2026-01-05", "end": "2026-01-23", "team": "A", "progress": 100 }, { "task": "Build", "start": "2026-01-19", "end": "2026-03-06", "team": "B", "progress": 60 }, { "task": "Test", "start": "2026-02-16", "end": "2026-03-20", "team": "A", "progress": 10 }, { "task": "Launch", "start": "2026-03-23", "end": "2026-03-23", "team": "B" }] }), b::gantt;
    }
    "Shares" {
        "pie" "Pie" [] "Shares of a whole.", "label, value", shares(), r::pie;
        "donut" "Donut" ["doughnut" "ring"] "A pie with the total in the middle.", "label, value; option hole (0-1)", shares(), r::donut;
        "rose" "Rose" ["nightingale" "coxcomb"] "Equal slices whose areas show the values.", "label, value", shares(), r::rose;
        "waffle" "Waffle" ["pictorial" "icon array"] "A hundred squares shared out.", "label, value; option dots", shares(), s::waffle;
        "funnel" "Funnel" [] "How many remain at each stage.", "label, value, in order", json!({ "data": [{ "stage": "Visits", "people": 5200 }, { "stage": "Sign-ups", "people": 1800 }, { "stage": "Trials", "people": 760 }, { "stage": "Paid", "people": 310 }] }), l::funnel;
        "pyramid" "Pyramid" [] "Levels from the fewest to the most.", "label, value", shares(), l::pyramid;
        "venn" "Venn" ["euler"] "What two or three sets share.", "label (overlaps as \"A&B\"), value", json!({ "data": [{ "set": "Traders", "people": 120 }, { "set": "Coders", "people": 80 }, { "set": "Writers", "people": 50 }, { "set": "Traders&Coders", "people": 35 }, { "set": "Coders&Writers", "people": 15 }, { "set": "Traders&Writers", "people": 10 }] }), s::venn;
    }
    "Round" {
        "radar" "Radar" ["spider" "star"] "Several measures of a few things.", "x (measure), several y, or y + series; option max", json!({ "x": "skill", "data": [{ "skill": "Speed", "Ann": 8, "Bo": 6 }, { "skill": "Power", "Ann": 5, "Bo": 9 }, { "skill": "Skill", "Ann": 9, "Bo": 6 }, { "skill": "Range", "Ann": 6, "Bo": 7 }, { "skill": "Focus", "Ann": 7, "Bo": 5 }] }), r::radar;
        "polar_bar" "Polar bar" ["wind rose" "barpolar" "polar area"] "Amounts by direction, stacked by series.", "x (direction), one or more y", json!({ "x": "from", "data": (["N", "NE", "E", "SE", "S", "SW", "W", "NW"]).iter().enumerate().map(|(i, d)| json!({ "from": d, "Light": (rough(i) * 8.0).round() + 3.0, "Fresh": (rough(i + 9) * 6.0).round(), "Strong": (rough(i + 30) * 4.0).round() })).collect::<Vec<_>>() }), r::polar_bar;
        "radial_bar" "Radial bar" ["circular bar"] "Bars bent into rings.", "label, value; option max", shares(), r::radial_bar;
        "polar_scatter" "Polar scatter" ["scatterpolar" "polar line"] "Points by angle and distance.", "x (degrees), y (distance); option line", json!({ "x": "angle", "y": "r", "line": true, "data": (0..72).map(|i| json!({ "angle": i * 5, "r": 6.0 + 4.0 * (i as f64 * 0.35).sin() })).collect::<Vec<_>>() }), r::polar_scatter;
        "gauge" "Gauge" ["speedometer" "dial"] "One number on a dial.", "value (option or last row); options min, max, unit, plain", json!({ "value": 68, "unit": "%", "data": [{ "v": 68 }] }), r::gauge;
        "liquid" "Liquid fill" ["liquid gauge"] "One share as the level in a glass.", "value (option or last row); option max", json!({ "value": 0.62, "data": [{ "v": 0.62 }] }), r::liquid;
        "ternary" "Ternary" ["triangle"] "Three shares that add up to a whole.", "three number columns, optional label", json!({ "y": ["Sand", "Silt", "Clay"], "data": (0..30).map(|i| json!({ "Sand": rough(i) * 60.0 + 5.0, "Silt": rough(i + 50) * 50.0 + 5.0, "Clay": rough(i + 99) * 40.0 + 5.0 })).collect::<Vec<_>>() }), r::ternary;
    }
    "Points" {
        "scatter" "Scatter" ["points" "quadrant" "regression"] "How two measures relate.", "x, y, optional series and label; options trend, xSplit, ySplit (quadrants)", more(cloud(), json!({ "series": "kind", "trend": true })), s::scatter;
        "bubble" "Bubble" [] "A scatter whose dots have sizes.", "x, y, size, optional series and label", json!({ "x": "income", "y": "life", "size": "people", "label": "place", "data": [{ "place": "Aland", "income": 12, "life": 68, "people": 40 }, { "place": "Borna", "income": 30, "life": 76, "people": 120 }, { "place": "Cetia", "income": 45, "life": 81, "people": 65 }, { "place": "Dorne", "income": 22, "life": 72, "people": 210 }] }), s::bubble;
        "connected_scatter" "Connected scatter" [] "How two measures moved together, in order.", "x, y", json!({ "x": "jobs", "y": "prices", "data": (0..16).map(|i| json!({ "jobs": 5.0 + (i as f64 * 0.5).sin() * 2.0 + i as f64 * 0.1, "prices": 3.0 + (i as f64 * 0.6).cos() * 1.5 })).collect::<Vec<_>>() }), s::connected;
        "error_bars" "Error bars" [] "Values with their uncertainty.", "x, y, error", json!({ "x": "dose", "y": "effect", "data": (1..9).map(|i| json!({ "dose": i, "effect": (i as f64).sqrt() * 10.0, "error": 1.0 + rough(i) * 3.0 })).collect::<Vec<_>>() }), s::error_bars;
        "hexbin" "Hexbin" ["hexgrid"] "Where many points crowd, in hexagons.", "x, y; option radius (pixels)", more(cloud(), json!({ "radius": 16 })), s::hexbin;
        "scatter_density" "Scatter density" ["density scatter" "point cloud heatmap"] "Large point clouds binned into a perceptual log-density grid.", "x, y; options cols, rows (or bins)", more(cloud(), json!({ "cols": 32, "rows": 24 })), s::scatter_density;
        "histogram2d" "2D histogram" ["density heatmap"] "Counts of points over a grid.", "x, y; option bins", more(cloud(), json!({ "bins": 12 })), s::histogram2d;
        "contour" "Contour" ["density contour" "isolines"] "Lines of equal density, or of equal value over a grid.", "x, y; with value: a full grid; option levels", cloud(), s::contour;
        "splom" "Scatter matrix" ["pair plot"] "Every pair of measures.", "two to eight number columns, optional series", more(cloud(), json!({ "y": ["height", "weight", "age", "score"], "series": "kind" })), s::splom;
        "parallel" "Parallel coordinates" [] "Many measures per row, one line each.", "several number columns, optional series and label", more(cloud(), json!({ "y": ["height", "weight", "age", "score"], "series": "kind" })), s::parallel;
        "vector" "Vector field" ["quiver" "wind"] "Directions and strengths.", "x, y, u, v", json!({ "data": (0..100).map(|i| ((i % 10) as f64, (i / 10) as f64)).map(|(x, y)| json!({ "x": x, "y": y, "u": -(y - 4.5), "v": x - 4.5 })).collect::<Vec<_>>() }), s::vector;
        "voronoi" "Voronoi" ["delaunay"] "The area nearest to each point.", "x, y (at most 600 rows)", json!({ "x": "x", "y": "y", "data": (0..40).map(|i| json!({ "x": rough(i) * 100.0, "y": rough(i + 60) * 100.0 })).collect::<Vec<_>>() }), s::voronoi;
    }
    "Distributions" {
        "histogram" "Histogram" [] "How often values fall in each range.", "value, optional series; or several y; option bins", groups(200, 1), s::histogram;
        "density" "Density" ["kde"] "A smooth histogram.", "value, optional series", groups(120, 3), s::density;
        "ecdf" "Cumulative" ["cdf"] "The share of values up to each point.", "value, optional series", groups(80, 3), s::ecdf;
        "box" "Box plot" ["boxplot" "box and whisker"] "Median, middle half, reach and outliers.", "value, optional series; option horizontal", groups(80, 5), s::boxplot;
        "violin" "Violin" [] "A box plot with its density.", "value, optional series; option horizontal", groups(80, 4), s::violin;
        "strip" "Strip" ["jitter"] "Every value as a dot.", "value, optional series; option horizontal", groups(80, 4), s::strip;
        "beeswarm" "Beeswarm" ["swarm" "swarmplot"] "Every value as a dot, without overlap.", "value, optional series; option horizontal", groups(70, 4), s::beeswarm;
        "ridgeline" "Ridgeline" ["joyplot"] "Densities of many groups, one above the other.", "value, series", groups(100, 5), s::ridgeline;
        "qq" "Q-Q" ["quantile quantile" "normal probability"] "How far values are from a normal distribution.", "value, optional series", groups(120, 1), s::qq;
    }
    "Grids" {
        "heatmap" "Heatmap" ["matrix"] "Colour for the value of each pair.", "x, y, value; or x and several number columns", json!({ "x": "hour", "y": "day", "value": "visits", "data": (0..60).map(|i| json!({ "hour": format!("{}:00", 9 + i % 12), "day": (["Mon", "Tue", "Wed", "Thu", "Fri"][i / 12]), "visits": (rough(i) * 90.0).round() })).collect::<Vec<_>>() }), s::heatmap;
        "calendar" "Calendar" [] "A value for every day of the year.", "x (date), value", json!({ "x": "date", "value": "count", "height": 260, "data": (0..300).map(|i| json!({ "date": 1_767_225_600i64 + i as i64 * 86_400, "count": (rough(i) * 20.0).round() })).collect::<Vec<_>>() }), s::calendar;
        "correlation" "Correlation matrix" ["correlogram"] "How strongly columns move together.", "two or more number columns", more(cloud(), json!({ "y": ["height", "weight", "age", "score"] })), s::correlations;
        "table" "Table" [] "The rows, with bars behind numbers.", "any columns", months(), l::table;
        "kpi" "Key numbers" ["scorecard" "stat" "big number" "indicator"] "Large numbers with their change.", "label, value, optional previous", json!({ "label": "what", "value": "now", "data": [{ "what": "Revenue", "now": 5230, "previous": 4800 }, { "what": "Users", "now": 812, "previous": 850 }, { "what": "Margin", "now": 21.4, "previous": 20.1 }] }), l::kpi;
    }
    "Hierarchies" {
        "treemap" "Treemap" [] "Nested parts as rectangles.", "levels (outer to inner) or label + parent; value; option tint (a column that colours, falling to rising)", more(files(), json!({ "tint": "change" })), t::treemap;
        "sunburst" "Sunburst" [] "Nested parts as rings.", "the same as treemap", files(), t::sunburst;
        "icicle" "Icicle" ["partition" "flame graph"] "Nested parts as rows.", "the same as treemap", files(), t::icicle;
        "circle_packing" "Circle packing" ["pack" "circlepack"] "Nested parts as circles.", "the same as treemap", files(), t::circle_pack;
        "tree" "Tree" ["mind map"] "What belongs to what.", "label + parent, or levels", staff(), t::tree;
        "dendrogram" "Dendrogram" ["cluster"] "A tree with square branches.", "label + parent, or levels", files(), t::dendrogram;
        "org" "Organisation" ["org chart" "organization"] "Who reports to whom.", "label + parent, or levels", staff(), t::org;
    }
    "Links" {
        "sankey" "Sankey" ["alluvial"] "Where amounts flow.", "source, target, value", flows(), l::sankey;
        "chord" "Chord" [] "Flows between things, around a circle.", "source, target, value", web(), l::chord;
        "arc" "Arc" [] "Links as arcs over a line.", "source, target, optional value", web(), l::arc;
        "network" "Network" ["graph" "force" "force graph"] "What is linked to what.", "source, target, optional value (at most 400 names)", web(), l::network;
        "parallel_sets" "Parallel sets" ["parcats" "parallel categories"] "How groups divide across categories.", "levels (two or more text columns), optional value", json!({ "levels": ["class", "sex", "fate"], "value": "people", "data": [{ "class": "First", "sex": "Women", "fate": "Saved", "people": 141 }, { "class": "First", "sex": "Men", "fate": "Lost", "people": 118 }, { "class": "First", "sex": "Men", "fate": "Saved", "people": 62 }, { "class": "Third", "sex": "Women", "fate": "Saved", "people": 90 }, { "class": "Third", "sex": "Women", "fate": "Lost", "people": 106 }, { "class": "Third", "sex": "Men", "fate": "Lost", "people": 422 }, { "class": "Third", "sex": "Men", "fate": "Saved", "people": 88 }] }), l::parallel_sets;
        "word_cloud" "Word cloud" ["wordcloud" "tag cloud"] "Words sized by weight.", "label, value", json!({ "data": (["market", "price", "trend", "volume", "risk", "return", "signal", "noise", "model", "chart", "order", "spread", "hedge", "alpha", "beta"]).iter().enumerate().map(|(i, w)| json!({ "word": w, "count": 60 / (i + 1) + 4 })).collect::<Vec<_>>() }), l::words;
    }
    "3D" {
        "surface" "3D surface" ["surface3d"] "Heights over a grid.", "x, y, value (a full grid); options rotate, tilt (degrees)", grid(), p::surface;
        "scatter3d" "3D scatter" ["3dscatter"] "Points by three measures.", "x, y, z, optional series and label; options rotate, tilt", more(cloud(), json!({ "z": "age", "series": "kind" })), p::scatter3;
        "bar3d" "3D bars" ["3dbar" "lego"] "Amounts by two categories.", "x, several y, or y + series; options rotate, tilt", months(), p::bars3;
    }
    "Maps" {
        "choropleth" "Choropleth" ["map" "filled map" "geo"] "Areas coloured by value.", "label, value; geo (a GeoJSON FeatureCollection); option key (the property with the names)", json!({ "label": "area", "value": "rain", "geo": lands(), "data": [{ "area": "North", "rain": 80 }, { "area": "East", "rain": 140 }, { "area": "South", "rain": 210 }, { "area": "West", "rain": 60 }, { "area": "Middle", "rain": 110 }] }), p::choropleth;
        "point_map" "Point map" ["bubble map" "symbol map" "flow map"] "Places, and routes with toLon and toLat.", "lon, lat, optional size, label, toLon, toLat; option geo", json!({ "geo": lands(), "label": "city", "size": "people", "data": [{ "city": "One", "lon": 73.5, "lat": 14, "people": 20 }, { "city": "Two", "lon": 78, "lat": 19, "people": 9 }, { "city": "Three", "lon": 82, "lat": 14.5, "people": 14 }] }), p::point_map;
    }
    "Price" {
        "candlestick" "Candlestick" ["candle"] "Open, high, low and close per bar.", "price bars; option hollow", one(), f::candlestick;
        "ohlc" "OHLC bars" [] "Bars with ticks for open and close.", "price bars", one(), f::ohlc;
        "high_low" "High-low" ["hilo"] "Each bar's reach.", "price bars", one(), f::high_low;
        "price_columns" "Price columns" [] "Closes as columns, coloured by change.", "price bars", one(), f::columns;
        "heikin_ashi" "Heikin-Ashi" ["heikinashi"] "Averaged candles that show trends.", "price bars", one(), f::heikin_ashi;
        "equivolume" "Equivolume" ["volume candles"] "Bars as wide as their volume.", "price bars with volume", one(), f::equivolume;
        "renko" "Renko" [] "Bricks of equal size, without time.", "price bars; option box", long(), f::renko;
        "line_break" "Line break" ["three line break"] "A new line only past the last ones.", "price bars; option lines (3)", long(), f::line_break;
        "kagi" "Kagi" [] "A line that turns after a set reversal.", "price bars; options reversal or percent", long(), f::kagi;
        "point_figure" "Point and figure" ["p&f" "pnf"] "Columns of X and O.", "price bars; options box, reversal (3)", long(), f::point_figure;
        "range_bars" "Range bars" [] "Bars that each cover the same distance.", "price bars; option range", one(), f::range_bars;
        "comparison" "Comparison" ["relative performance"] "Symbols from the same start, in percent.", "price bars of one or more symbols", many(), f::comparison;
        "ratio" "Ratio" ["relative strength"] "The first symbol's price over the second's.", "price bars of two symbols", two(), f::ratio;
        "spread" "Spread" ["pairs"] "The first price less a multiple of the second.", "price bars of two symbols; option hedge", two(), f::spread;
        "rolling_correlation" "Rolling correlation" [] "How closely returns followed the last symbol's.", "price bars of two or more symbols; option window", many(), f::rolling_correlation;
        "rolling_beta" "Rolling beta" ["beta"] "How strongly returns followed the last symbol's.", "price bars of two or more symbols; option window", two(), f::rolling_beta;
        "volatility" "Volatility" ["realized volatility"] "How much returns varied, over a moving window.", "price bars; option window", two(), f::volatility;
        "drawdown" "Drawdown" ["underwater"] "How far below the high so far.", "price bars of one or more symbols", two(), f::drawdown;
        "returns_histogram" "Returns histogram" ["return distribution"] "How often each size of return came.", "price bars; option bins", long(), f::returns_histogram;
        "seasonality" "Seasonality" ["monthly returns"] "Each month's return, by year.", "price bars", long(), f::seasonality;
        "symbol_correlation" "Symbol correlation" [] "How closely symbols' returns move together.", "price bars of two or more symbols", many(), f::symbol_correlation;
        "risk_return" "Risk and return" [] "Each symbol's yearly volatility and return.", "price bars of two or more symbols", many(), f::risk_scatter;
        "efficient_frontier" "Efficient frontier" ["markowitz"] "Random mixes of the symbols, by risk and return.", "price bars of two or more symbols; options riskFree (%), seed", many(), f::frontier;
        "monte_carlo" "Monte Carlo" ["fan chart" "simulation"] "Paths from past returns in random order.", "price bars; options steps (60), paths (1000), seed", long(), f::monte_carlo;
        "market_map" "Market map" ["heat map of symbols"] "Symbols by traded value and change.", "price bars of several symbols; option bars (1)", many(), f::market_map;
    }
}
