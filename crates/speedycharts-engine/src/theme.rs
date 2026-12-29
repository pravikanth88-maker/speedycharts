//! Colour themes.

/// Colours for one look. GPU colours are linear RGBA; text colours are CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub bg: [f64; 4],
    pub grid: [f32; 4],
    pub grid_major: [f32; 4],
    pub border: [f32; 4],
    pub crosshair: [f32; 4],
    pub up: [f32; 4],
    pub down: [f32; 4],
    pub vol_up: [f32; 4],
    pub vol_down: [f32; 4],
    /// Line, area and baseline charts.
    pub line: [f32; 4],
    pub text: &'static str,
    pub text_strong: &'static str,
    pub up_css: &'static str,
    pub down_css: &'static str,
    pub tag_bg: &'static str,
    pub tag_text: &'static str,
}

const UP: [f32; 4] = [0.133, 0.69, 0.49, 1.0];
const DOWN: [f32; 4] = [0.925, 0.353, 0.447, 1.0];

impl Theme {
    pub const DARK: Theme = Theme {
        bg: [0.067, 0.075, 0.094, 1.0],
        grid: [0.13, 0.145, 0.18, 1.0],
        grid_major: [0.17, 0.19, 0.235, 1.0],
        border: [0.2, 0.22, 0.27, 1.0],
        crosshair: [0.45, 0.48, 0.56, 0.9],
        up: UP,
        down: DOWN,
        vol_up: [UP[0], UP[1], UP[2], 0.35],
        vol_down: [DOWN[0], DOWN[1], DOWN[2], 0.35],
        line: [0.133, 0.722, 0.839, 1.0],
        text: "#8a91a0",
        text_strong: "#d8dce4",
        up_css: "#22b07d",
        down_css: "#ec5a72",
        tag_bg: "#3a4050",
        tag_text: "#ffffff",
    };

    /// This theme with other up and down colours (`#rrggbb`).
    pub fn with_bar_colors(self, up: &str, down: &str) -> Theme {
        let mut t = self;
        if let Some((c, css)) = hex(up) {
            (t.up, t.up_css) = (c, css);
            t.vol_up = [c[0], c[1], c[2], self.vol_up[3]];
        }
        if let Some((c, css)) = hex(down) {
            (t.down, t.down_css) = (c, css);
            t.vol_down = [c[0], c[1], c[2], self.vol_down[3]];
        }
        t
    }

    pub const LIGHT: Theme = Theme {
        bg: [1.0, 1.0, 1.0, 1.0],
        grid: [0.93, 0.94, 0.95, 1.0],
        grid_major: [0.85, 0.87, 0.9, 1.0],
        border: [0.8, 0.82, 0.86, 1.0],
        crosshair: [0.45, 0.48, 0.55, 0.85],
        up: [0.043, 0.541, 0.373, 1.0],
        down: [0.824, 0.227, 0.333, 1.0],
        vol_up: [0.043, 0.541, 0.373, 0.3],
        vol_down: [0.824, 0.227, 0.333, 0.3],
        line: [0.031, 0.467, 0.58, 1.0],
        text: "#5f6673",
        text_strong: "#1d2230",
        up_css: "#0b8a5f",
        down_css: "#d23a55",
        tag_bg: "#4a5060",
        tag_text: "#ffffff",
    };
}

/// `#rrggbb` as a colour and its CSS text. Themes are `Copy` with static text, so each
/// distinct colour a user picks is kept once for the life of the program.
fn hex(s: &str) -> Option<([f32; 4], &'static str)> {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let c = rgb(s)?;
    let mut kept = KEPT.lock().ok()?;
    let css = match kept.get(s) {
        Some(k) => *k,
        None => {
            let k: &'static str = Box::leak(s.to_owned().into_boxed_str());
            kept.insert(k);
            k
        }
    };
    Some((c, css))
}

/// `#rrggbb` as an opaque colour.
pub(crate) fn rgb(s: &str) -> Option<[f32; 4]> {
    let h = s
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.is_ascii())?;
    let v = u32::from_str_radix(h, 16).ok()?;
    let part = |shift: u32| ((v >> shift) & 0xff) as f32 / 255.0;
    Some([part(16), part(8), part(0), 1.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_colours_replace_the_themes_own() {
        let t = Theme::DARK.with_bar_colors("#ff8000", "nonsense");
        assert_eq!(t.up_css, "#ff8000");
        assert!((t.up[1] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(t.vol_up[3], Theme::DARK.vol_up[3]);
        assert_eq!((t.down, t.down_css), (DOWN, "#ec5a72"));
        assert_eq!(rgb("#12345"), None);
        assert_eq!(rgb("#1234é"), None);
    }
}
