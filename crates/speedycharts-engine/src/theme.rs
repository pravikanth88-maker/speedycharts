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

const UP: [f32; 4] = [0.149, 0.651, 0.604, 1.0];
const DOWN: [f32; 4] = [0.937, 0.325, 0.314, 1.0];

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
        line: [0.259, 0.58, 0.98, 1.0],
        text: "#8a91a0",
        text_strong: "#d8dce4",
        up_css: "#26a69a",
        down_css: "#ef5350",
        tag_bg: "#3a4050",
        tag_text: "#ffffff",
    };

    pub const LIGHT: Theme = Theme {
        bg: [1.0, 1.0, 1.0, 1.0],
        grid: [0.93, 0.94, 0.95, 1.0],
        grid_major: [0.85, 0.87, 0.9, 1.0],
        border: [0.8, 0.82, 0.86, 1.0],
        crosshair: [0.45, 0.48, 0.55, 0.85],
        up: [0.03, 0.56, 0.5, 1.0],
        down: [0.89, 0.22, 0.21, 1.0],
        vol_up: [0.03, 0.56, 0.5, 0.3],
        vol_down: [0.89, 0.22, 0.21, 0.3],
        line: [0.15, 0.42, 0.9, 1.0],
        text: "#5f6673",
        text_strong: "#1d2230",
        up_css: "#08897f",
        down_css: "#d63a36",
        tag_bg: "#4a5060",
        tag_text: "#ffffff",
    };
}
