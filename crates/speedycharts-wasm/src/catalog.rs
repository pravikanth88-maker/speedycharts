//! The indicator catalog as JSON for the TypeScript UI (no serde dependency needed
//! for a few static tables).

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The indicator catalog as JSON, for the UI.
pub fn catalog_json() -> String {
    use speedycharts_ta::{Plot, catalog};
    let num = |v: f64| {
        if v.is_finite() {
            format!("{v}")
        } else {
            "null".into()
        }
    };
    let defs: Vec<String> = catalog()
        .iter()
        .map(|d| {
            let params: Vec<String> = d
                .params
                .iter()
                .map(|p| {
                    format!(
                        "{{\"name\":{},\"default\":{},\"min\":{},\"max\":{},\"integer\":{}}}",
                        json_str(p.name),
                        num(p.default),
                        num(p.min),
                        num(p.max),
                        p.integer
                    )
                })
                .collect();
            let outputs: Vec<String> = d
                .outputs
                .iter()
                .map(|o| {
                    format!(
                        "{{\"name\":{},\"plot\":{},\"color\":{}}}",
                        json_str(o.name),
                        json_str(match o.plot {
                            Plot::Line => "line",
                            Plot::Histogram => "histogram",
                        }),
                        json_str(o.color)
                    )
                })
                .collect();
            let levels: Vec<String> = d.levels.iter().map(|&v| num(v)).collect();
            let range = d
                .range
                .map(|(lo, hi)| format!("[{},{}]", num(lo), num(hi)))
                .unwrap_or_else(|| "null".into());
            format!(
                "{{\"id\":{},\"name\":{},\"group\":{},\"formula\":{},\"overlay\":{},\"params\":[{}],\"outputs\":[{}],\"levels\":[{}],\"range\":{}}}",
                json_str(d.id),
                json_str(d.name),
                json_str(d.group),
                json_str(d.formula),
                d.overlay,
                params.join(","),
                outputs.join(","),
                levels.join(","),
                range
            )
        })
        .collect();
    format!("[{}]", defs.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_json_is_well_formed() {
        let j = catalog_json();
        assert!(j.starts_with("[{") && j.ends_with("}]"));
        assert!(j.contains("\"id\":\"rsi\""));
        assert!(j.contains("\"range\":[0,100]"));
        assert!(j.contains("\"plot\":\"histogram\""));
        let depth = j.chars().try_fold(0i32, |d, c| {
            let d = d + match c {
                '{' | '[' => 1,
                '}' | ']' => -1,
                _ => 0,
            };
            (d >= 0).then_some(d)
        });
        assert_eq!(depth, Some(0));
        assert_eq!(json_str("a\"b"), "\"a\\\"b\"");
    }
}
