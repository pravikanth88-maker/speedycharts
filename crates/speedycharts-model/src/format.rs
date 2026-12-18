//! Number formatting for axes and legends.

/// Format a price with `decimals` places and Indian digit grouping (12,34,567.89).
pub fn price(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (s, None),
    };
    let mut out = group_indian(&int);
    if let Some(f) = frac {
        out.push('.');
        out.push_str(&f);
    }
    if v < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.insert(0, '−');
    }
    out
}

fn group_indian(int: &str) -> String {
    if int.len() <= 3 {
        return int.to_string();
    }
    let (head, last3) = int.split_at(int.len() - 3);
    let mut groups: Vec<&str> = Vec::new();
    let mut rest = head;
    while rest.len() > 2 {
        let (a, b) = rest.split_at(rest.len() - 2);
        groups.push(b);
        rest = a;
    }
    if !rest.is_empty() {
        groups.push(rest);
    }
    groups.reverse();
    format!("{},{}", groups.join(","), last3)
}

/// Compact volume in Indian units: 950, 12.3K, 4.56L (lakh), 1.23Cr (crore).
pub fn volume(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let a = v.abs();
    if a >= 1e7 {
        format!("{:.2}Cr", v / 1e7)
    } else if a >= 1e5 {
        format!("{:.2}L", v / 1e5)
    } else if a >= 1e3 {
        format!("{:.1}K", v / 1e3)
    } else {
        format!("{v:.0}")
    }
}

/// Decimal places needed to show values on a grid of `step`.
pub fn decimals_for_step(step: f64) -> usize {
    if step <= 0.0 || !step.is_finite() {
        return 2;
    }
    // Smallest number of decimals at which the step is a whole number.
    (0..8)
        .find(|&d| {
            let scaled = step * 10f64.powi(d as i32);
            (scaled - scaled.round()).abs() < 1e-6 * scaled.max(1.0)
        })
        .unwrap_or(8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indian_grouping() {
        assert_eq!(price(1234567.891, 2), "12,34,567.89");
        assert_eq!(price(999.0, 0), "999");
        assert_eq!(price(1000.0, 0), "1,000");
        assert_eq!(price(-25500.5, 1), "−25,500.5");
        assert_eq!(price(-0.001, 2), "0.00");
    }

    #[test]
    fn volumes() {
        assert_eq!(volume(950.0), "950");
        assert_eq!(volume(12_345.0), "12.3K");
        assert_eq!(volume(456_000.0), "4.56L");
        assert_eq!(volume(12_300_000.0), "1.23Cr");
    }

    #[test]
    fn step_decimals() {
        assert_eq!(decimals_for_step(100.0), 0);
        assert_eq!(decimals_for_step(2.5), 1);
        assert_eq!(decimals_for_step(25.0), 0);
        assert_eq!(decimals_for_step(0.5), 1);
        assert_eq!(decimals_for_step(0.05), 2);
    }
}
