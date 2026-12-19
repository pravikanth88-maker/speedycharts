//! Chart patterns (harmonics, head and shoulders, triangle, three drives), Elliott
//! waves with degrees and rule checks, and cycles.

use crate::geometry::{Align, Ctx, Font, Ink, Prim, RED, extend};
use crate::model::{Drawing, Kind, LineStyle};

/// Elliott degrees, largest first: (name, impulse labels, corrective labels).
pub const DEGREES: [(&str, [&str; 5], [&str; 5]); 9] = [
    (
        "Grand Supercycle",
        ["((I))", "((II))", "((III))", "((IV))", "((V))"],
        ["((a))", "((b))", "((c))", "((d))", "((e))"],
    ),
    (
        "Supercycle",
        ["(I)", "(II)", "(III)", "(IV)", "(V)"],
        ["(a)", "(b)", "(c)", "(d)", "(e)"],
    ),
    (
        "Cycle",
        ["I", "II", "III", "IV", "V"],
        ["a", "b", "c", "d", "e"],
    ),
    (
        "Primary",
        ["①", "②", "③", "④", "⑤"],
        ["Ⓐ", "Ⓑ", "Ⓒ", "Ⓓ", "Ⓔ"],
    ),
    (
        "Intermediate",
        ["(1)", "(2)", "(3)", "(4)", "(5)"],
        ["(A)", "(B)", "(C)", "(D)", "(E)"],
    ),
    (
        "Minor",
        ["1", "2", "3", "4", "5"],
        ["A", "B", "C", "D", "E"],
    ),
    (
        "Minute",
        ["(i)", "(ii)", "(iii)", "(iv)", "(v)"],
        ["(a)", "(b)", "(c)", "(d)", "(e)"],
    ),
    (
        "Minuette",
        ["i", "ii", "iii", "iv", "v"],
        ["a", "b", "c", "d", "e"],
    ),
    (
        "Subminuette",
        ["i", "ii", "iii", "iv", "v"],
        ["a", "b", "c", "d", "e"],
    ),
];

/// The default degree (Minor).
pub const DEFAULT_DEGREE: u8 = 5;

fn degree(d: &Drawing) -> usize {
    (d.params.degree.unwrap_or(DEFAULT_DEGREE) as usize).min(DEGREES.len() - 1)
}

/// Combination labels (W, X, Y, X, Z) in a degree's style.
fn combo(deg: usize, letter: &str) -> String {
    let (_, _, corr) = DEGREES[deg];
    // Style the letter as the degree styles "a"/"A".
    let sample = corr[0];
    let upper = sample.chars().any(|c| c.is_ascii_uppercase()) || sample == "Ⓐ";
    let l = if upper {
        letter.to_uppercase()
    } else {
        letter.to_lowercase()
    };
    match sample {
        s if s.starts_with("((") => format!("(({l}))"),
        s if s.starts_with('(') => format!("({l})"),
        "Ⓐ" => format!("({l})"),
        _ => l,
    }
}

/// Labels the points of a zigzag: above the highs, below the lows.
fn point_labels(c: &Ctx, out: &mut Vec<Prim>, p: &[[f64; 2]], names: &[String], bold: bool) {
    for (i, (q, name)) in p.iter().zip(names).enumerate() {
        if name.is_empty() {
            continue;
        }
        let prev = if i > 0 {
            p[i - 1][1]
        } else {
            p.get(1).map_or(q[1], |n| n[1])
        };
        let next = p.get(i + 1).map_or(prev, |n| n[1]);
        let high = q[1] <= prev.min(next) || (q[1] < prev && i + 1 == p.len());
        let y = if high { q[1] - 12.0 } else { q[1] + 12.0 };
        out.push(Prim::Label {
            p: [q[0], y],
            text: name.clone(),
            align: Align::Center,
            ink: Ink::Drawing,
            bg: None,
            font: Font {
                bold: bold || c.font.bold,
                ..c.font
            },
        });
    }
}

fn zigzag(c: &Ctx, out: &mut Vec<Prim>, p: &[[f64; 2]]) {
    for w in p.windows(2) {
        c.line(out, w[0], w[1]);
    }
}

fn ratio_label(c: &Ctx, out: &mut Vec<Prim>, a: [f64; 2], b: [f64; 2], r: f64) {
    out.push(Prim::Line {
        a,
        b,
        style: LineStyle::Dashed,
    });
    out.push(Prim::Label {
        p: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
        text: format!("{r:.3}"),
        align: Align::Center,
        ink: Ink::OnBox,
        bg: Some(Ink::Drawing),
        font: c.font,
    });
}

/// |b − a| / |d − c| in price, or 0.
fn r(prices: &[f64], (a, b): (usize, usize), (c0, d0): (usize, usize)) -> f64 {
    let den = (prices[d0] - prices[c0]).abs();
    if den > 0.0 {
        (prices[b] - prices[a]).abs() / den
    } else {
        0.0
    }
}

fn warn(c: &Ctx, out: &mut Vec<Prim>, p: &[[f64; 2]], msgs: &[&str]) {
    let bottom = p.iter().map(|q| q[1]).fold(f64::NEG_INFINITY, f64::max);
    let x = p.iter().map(|q| q[0]).sum::<f64>() / p.len() as f64;
    for (i, m) in msgs.iter().enumerate() {
        c.tag(
            out,
            [x, bottom + 34.0 + 20.0 * i as f64],
            format!("⚠ {m}"),
            Align::Center,
            RED,
        );
    }
}

/// The Elliott rules an impulse 0–5 breaks.
pub fn impulse_breaks(pr: &[f64]) -> Vec<&'static str> {
    let mut v = Vec::new();
    if pr.len() != 6 {
        return v;
    }
    let up = pr[1] > pr[0];
    let beyond = |x: f64, lim: f64| if up { x <= lim } else { x >= lim };
    if beyond(pr[2], pr[0]) {
        v.push("Wave 2 retraces more than all of wave 1");
    }
    let (w1, w3, w5) = (
        (pr[1] - pr[0]).abs(),
        (pr[3] - pr[2]).abs(),
        (pr[5] - pr[4]).abs(),
    );
    if w3 < w1 && w3 < w5 {
        v.push("Wave 3 is the shortest");
    }
    if beyond(pr[4], pr[1]) {
        v.push("Wave 4 overlaps wave 1");
    }
    v
}

/// Primitives of the tools in this module; false for any other kind.
pub(crate) fn prims(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) -> bool {
    let d = c.d;
    let size = c.v.size();
    let pr: Vec<f64> = d.points.iter().map(|a| a.price).collect();
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match d.kind {
        Kind::Xabcd | Kind::Cypher => {
            c.fill(out, vec![p[0], p[1], p[2]], 0.12);
            c.fill(out, vec![p[2], p[3], p[4]], 0.12);
            zigzag(c, out, p);
            if d.kind == Kind::Xabcd {
                ratio_label(c, out, p[0], p[2], r(&pr, (1, 2), (0, 1)));
                ratio_label(c, out, p[1], p[3], r(&pr, (2, 3), (1, 2)));
                ratio_label(c, out, p[2], p[4], r(&pr, (3, 4), (2, 3)));
                ratio_label(c, out, p[0], p[4], r(&pr, (1, 4), (0, 1)));
            } else {
                // Cypher: B of XA, C as an extension of XA, D as a retracement of XC.
                ratio_label(c, out, p[0], p[2], r(&pr, (1, 2), (0, 1)));
                ratio_label(c, out, p[1], p[3], r(&pr, (0, 3), (0, 1)));
                ratio_label(c, out, p[0], p[4], r(&pr, (3, 4), (0, 3)));
            }
            point_labels(c, out, p, &names(&["X", "A", "B", "C", "D"]), true);
        }
        Kind::Abcd => {
            zigzag(c, out, p);
            ratio_label(c, out, p[0], p[2], r(&pr, (1, 2), (0, 1)));
            ratio_label(c, out, p[1], p[3], r(&pr, (2, 3), (1, 2)));
            point_labels(c, out, p, &names(&["A", "B", "C", "D"]), true);
        }
        Kind::ThreeDrives => {
            zigzag(c, out, p);
            ratio_label(c, out, p[1], p[3], r(&pr, (2, 3), (1, 2)));
            ratio_label(c, out, p[3], p[5], r(&pr, (4, 5), (3, 4)));
            ratio_label(c, out, p[1], p[2], r(&pr, (1, 2), (0, 1)));
            ratio_label(c, out, p[3], p[4], r(&pr, (3, 4), (2, 3)));
            point_labels(
                c,
                out,
                p,
                &names(&["", "Drive 1", "", "Drive 2", "", "Drive 3", ""]),
                true,
            );
        }
        Kind::HeadShoulders => {
            // 0 start, 1 left shoulder, 2 neck, 3 head, 4 neck, 5 right shoulder, 6 end.
            c.fill(out, vec![p[1], p[2], p[0]], 0.1);
            c.fill(out, vec![p[2], p[3], p[4]], 0.1);
            c.fill(out, vec![p[4], p[5], p[6]], 0.1);
            zigzag(c, out, p);
            let (n1, n2) = (p[2], p[4]);
            let (a, b) = extend(n1, n2, false, true, size);
            out.push(Prim::Line {
                a,
                b,
                style: LineStyle::Dashed,
            });
            // Measured target: the head's height off the neckline, from the break.
            let at = |x: f64, a: [f64; 2], b: [f64; 2], pa: f64, pb: f64| {
                if (b[0] - a[0]).abs() < 1e-9 {
                    pa
                } else {
                    pa + (pb - pa) * (x - a[0]) / (b[0] - a[0])
                }
            };
            let neck_at = |x: f64| at(x, n1, n2, pr[2], pr[4]);
            let height = pr[3] - neck_at(p[3][0]);
            let target = neck_at(p[6][0]) - height;
            let ty = c.v.to_screen(crate::model::Anchor {
                time: d.points[6].time,
                price: target,
            })[1];
            out.push(Prim::Line {
                a: p[6],
                b: [p[6][0], ty],
                style: LineStyle::Dotted,
            });
            c.label(
                out,
                [p[6][0] + 6.0, ty],
                format!("Target {}", c.price(target)),
                Align::Left,
                Some(Ink::Drawing),
            );
            point_labels(
                c,
                out,
                p,
                &names(&["", "Left shoulder", "", "Head", "", "Right shoulder", ""]),
                false,
            );
        }
        Kind::TrianglePattern => {
            zigzag(c, out, p);
            // Sides A–C and B–D run on to where they meet (when ahead).
            let (a, b, q, e) = (p[0], p[1], p[2], p[3]);
            let cross = |a: [f64; 2], b: [f64; 2], q: [f64; 2], e: [f64; 2]| {
                let (d1, d2) = ([b[0] - a[0], b[1] - a[1]], [e[0] - q[0], e[1] - q[1]]);
                let den = d1[0] * d2[1] - d1[1] * d2[0];
                if den.abs() < 1e-9 {
                    return None;
                }
                let t = ((q[0] - a[0]) * d2[1] - (q[1] - a[1]) * d2[0]) / den;
                Some([a[0] + d1[0] * t, a[1] + d1[1] * t])
            };
            let apex = cross(a, q, b, e).filter(|x| x[0] > q[0].max(e[0]) && x[0] < size[0] * 3.0);
            let (end1, end2) = match apex {
                Some(x) => (x, x),
                None => (
                    extend(a, q, false, true, size).1,
                    extend(b, e, false, true, size).1,
                ),
            };
            out.push(Prim::Line {
                a,
                b: end1,
                style: LineStyle::Dashed,
            });
            out.push(Prim::Line {
                a: b,
                b: end2,
                style: LineStyle::Dashed,
            });
            c.fill(out, vec![a, end1, b], 0.08);
            point_labels(c, out, p, &names(&["A", "B", "C", "D"]), true);
        }
        Kind::CyclicLines => {
            let step = p[1][0] - p[0][0];
            if step.abs() < 2.0 {
                c.line(out, [p[0][0], 0.0], [p[0][0], size[1]]);
                return true;
            }
            let mut x = p[0][0];
            let mut n = 0;
            while x <= size[0] + 2.0 && n < 2000 {
                if x >= -2.0 {
                    c.line(out, [x, 0.0], [x, size[1]]);
                }
                x += step.abs();
                n += 1;
            }
        }
        Kind::TimeCycles => {
            // Half circles on the first point's level, one cycle wide each.
            let (step, y) = ((p[1][0] - p[0][0]).abs(), p[0][1]);
            let h = (p[1][1] - p[0][1]).abs().max(step / 2.0);
            if step < 2.0 {
                return true;
            }
            let mut x = p[0][0].min(p[1][0]);
            let mut n = 0;
            while x <= size[0] && n < 500 {
                if x + step >= 0.0 {
                    let cx = x + step / 2.0;
                    let pts: Vec<[f64; 2]> = (0..=32)
                        .map(|i| {
                            let t = std::f64::consts::PI * i as f64 / 32.0;
                            [cx - step / 2.0 * t.cos(), y - h * t.sin()]
                        })
                        .collect();
                    for w in pts.windows(2) {
                        c.line(out, w[0], w[1]);
                    }
                }
                x += step;
                n += 1;
            }
            c.line(out, [p[0][0].min(p[1][0]), y], [size[0], y]);
        }
        Kind::SineLine => {
            // From a peak (or trough) to the next trough (or peak): half a period.
            let (a, b) = (p[0], p[1]);
            let half = (b[0] - a[0]).abs().max(2.0);
            let (mid, amp) = ((a[1] + b[1]) / 2.0, (a[1] - b[1]) / 2.0);
            let mut pts = Vec::new();
            let mut x = 0.0;
            while x <= size[0] {
                let t = (x - a[0]) / half * std::f64::consts::PI;
                pts.push([x, mid + amp * t.cos()]);
                x += (half / 16.0).clamp(1.0, 6.0);
            }
            for w in pts.windows(2) {
                c.line(out, w[0], w[1]);
            }
        }
        Kind::ElliottImpulse
        | Kind::ElliottCorrection
        | Kind::ElliottTriangle
        | Kind::ElliottDoubleCombo
        | Kind::ElliottTripleCombo => {
            zigzag(c, out, p);
            let deg = degree(d);
            let (_, imp, corr) = DEGREES[deg];
            let mut labels = vec![String::new()];
            match d.kind {
                Kind::ElliottImpulse => labels.extend(imp.iter().map(|s| s.to_string())),
                Kind::ElliottCorrection => labels.extend(corr[..3].iter().map(|s| s.to_string())),
                Kind::ElliottTriangle => labels.extend(corr.iter().map(|s| s.to_string())),
                Kind::ElliottDoubleCombo => labels.extend(["W", "X", "Y"].map(|l| combo(deg, l))),
                _ => labels.extend(["W", "X", "Y", "X", "Z"].map(|l| combo(deg, l))),
            }
            point_labels(c, out, p, &labels, true);
            if d.kind == Kind::ElliottImpulse {
                let breaks = impulse_breaks(&pr);
                if !breaks.is_empty() {
                    warn(c, out, p, &breaks);
                }
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::prims as all_prims;
    use crate::geometry::tests::{Flat, drawing};

    fn texts(out: &[Prim]) -> Vec<String> {
        out.iter()
            .filter_map(|p| match p {
                Prim::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn elliott_rules_and_degrees() {
        // A clean impulse up: 0, 1 = 10, 2 = 5, 3 = 25, 4 = 15, 5 = 30.
        assert!(impulse_breaks(&[0.0, 10.0, 5.0, 25.0, 15.0, 30.0]).is_empty());
        // Wave 2 below 0, wave 3 shortest, wave 4 into wave 1.
        assert_eq!(impulse_breaks(&[0.0, 10.0, -1.0, 5.0, 8.0, 30.0]).len(), 3);
        // Prices are 500 − y on Flat: y 500, 490, 495, 475, 485, 470.
        let pts = [
            (0.0, 500.0),
            (50.0, 490.0),
            (100.0, 495.0),
            (150.0, 475.0),
            (200.0, 485.0),
            (250.0, 470.0),
        ];
        let mut d = drawing(1, Kind::ElliottImpulse, &pts);
        let mut out = Vec::new();
        all_prims(&d, &Flat, &mut out);
        assert_eq!(texts(&out), ["1", "2", "3", "4", "5"]);
        d.params.degree = Some(3);
        out.clear();
        all_prims(&d, &Flat, &mut out);
        assert_eq!(texts(&out), ["①", "②", "③", "④", "⑤"]);
        assert_eq!(combo(4, "w"), "(W)");
        assert_eq!(combo(7, "W"), "w");
    }

    #[test]
    fn head_and_shoulders_measures_its_target() {
        // Neckline flat at price 100 (y 400); head at 160 (y 340): target 40 (y 460).
        let pts = [
            (0.0, 420.0),
            (50.0, 360.0),
            (100.0, 400.0),
            (150.0, 340.0),
            (200.0, 400.0),
            (250.0, 360.0),
            (300.0, 420.0),
        ];
        let d = drawing(1, Kind::HeadShoulders, &pts);
        let mut out = Vec::new();
        all_prims(&d, &Flat, &mut out);
        assert!(
            texts(&out).contains(&"Target 40.00".to_string()),
            "{:?}",
            texts(&out)
        );
    }

    #[test]
    fn harmonic_ratios() {
        // X 0, A 100, B 38.2, C 80, D 21.4 (prices); y = 500 − price.
        let pts = [
            (0.0, 500.0),
            (50.0, 400.0),
            (100.0, 461.8),
            (150.0, 420.0),
            (200.0, 478.6),
        ];
        let d = drawing(1, Kind::Xabcd, &pts);
        let mut out = Vec::new();
        all_prims(&d, &Flat, &mut out);
        let t = texts(&out);
        assert!(
            t.contains(&"0.618".to_string()) && t.contains(&"0.786".to_string()),
            "{t:?}"
        );
    }
}
