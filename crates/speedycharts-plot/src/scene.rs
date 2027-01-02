//! What a chart becomes: filled and stroked shapes and text, in pixels from the top left.
//! Curves are already flattened, so whatever draws a scene needs lines, circles and text.

use serde::{Serialize, Serializer};

/// Red, green, blue, alpha. Written as `#rrggbbaa`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const fn hex(v: u32) -> Self {
        Self((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
    }
    /// `#rgb` or `#rrggbb`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().strip_prefix('#')?;
        let long = match s.len() {
            3 => s.chars().flat_map(|c| [c, c]).collect(),
            6 => s.to_string(),
            _ => return None,
        };
        u32::from_str_radix(&long, 16).ok().map(Self::hex)
    }
    pub fn alpha(self, a: f64) -> Self {
        Self(self.0, self.1, self.2, (a.clamp(0.0, 1.0) * 255.0) as u8)
    }
    /// `t` of the way to `to`.
    pub fn mix(self, to: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
        Self(m(self.0, to.0), m(self.1, to.1), m(self.2, to.2), 255)
    }
    /// Text that reads on this colour.
    pub fn ink(self) -> Self {
        let light = 0.299 * self.0 as f64 + 0.587 * self.1 as f64 + 0.114 * self.2 as f64;
        Self::hex(if light > 150.0 { 0x1d2230 } else { 0xffffff })
    }
    pub fn css(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.0, self.1, self.2, self.3)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.css())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    Center,
    Right,
}

pub type Point = (f64, f64);

/// Structured metadata for interactive click/hover hit-testing.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HitInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_name: Option<String>,
}

/// Series descriptor for interactive legend toggling and crosshair readouts.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesMeta {
    pub name: String,
    pub color: Color,
    pub axis: &'static str,
    pub hidden: bool,
}

/// A single sample along a series for shared x-axis crosshair lookup.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrosshairPoint {
    pub x: f64,
    pub px: f32,
    pub py: f32,
    pub x_label: String,
    pub y: f64,
}

/// Crosshair-searchable data for one visible series.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrosshairSeries {
    pub name: String,
    pub color: Color,
    pub axis: &'static str,
    pub points: Vec<CrosshairPoint>,
}

/// Cartesian plot geometry and axis bounds for zoom, pan, crosshair and legends.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotMeta {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub x_kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cats: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_max: Option<f64>,
    pub y_log: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_right_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_right_max: Option<f64>,
    pub y_right_log: bool,
    pub series: Vec<SeriesMeta>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crosshair: Vec<CrosshairSeries>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Mark {
    /// Rings filled by the even-odd rule, or open lines.
    Path {
        rings: Vec<Vec<[f32; 2]>>,
        closed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        fill: Option<Color>,
        #[serde(skip_serializing_if = "Option::is_none")]
        stroke: Option<Color>,
        width: f32,
        dash: bool,
        /// Shown under the pointer.
        #[serde(skip_serializing_if = "Option::is_none")]
        tip: Option<String>,
        /// Structured metadata for click/hover callbacks.
        #[serde(skip_serializing_if = "Option::is_none")]
        hit: Option<HitInfo>,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
        fill: Color,
        #[serde(skip_serializing_if = "Option::is_none")]
        tip: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hit: Option<HitInfo>,
    },
    /// `y` is the middle of the text.
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        align: Align,
        color: Color,
        bold: bool,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Theme {
    pub bg: Color,
    pub text: Color,
    pub muted: Color,
    pub grid: Color,
    pub up: Color,
    pub down: Color,
    #[serde(skip)]
    pub palette: Vec<Color>,
}

impl Theme {
    pub fn named(name: &str) -> Self {
        let light = name.eq_ignore_ascii_case("light");
        let c = |dark, bright| Color::hex(if light { bright } else { dark });
        Self {
            bg: c(0x111318, 0xffffff),
            text: c(0xd8dce4, 0x1d2230),
            muted: c(0x8a8f9c, 0x5d6370),
            grid: c(0x232834, 0xe0e3eb),
            up: c(0x22b07d, 0x0b8a5f),
            down: c(0xec5a72, 0xd23a55),
            palette: [
                0x4c8dff, 0xf5a623, 0x22b07d, 0xec5a72, 0xab7df6, 0x42c7e8, 0xe27ab8, 0x9ccc65,
                0xc78d5f, 0x90a4ae,
            ]
            .map(Color::hex)
            .to_vec(),
        }
    }
    /// Apply optional colour overrides from a JSON spec object.
    pub fn with_overrides(mut self, o: &serde_json::Map<String, serde_json::Value>) -> Self {
        let pick = |k: &str| o.get(k).and_then(|v| v.as_str()).and_then(Color::parse);
        if let Some(c) = pick("background").or_else(|| pick("bg")) {
            self.bg = c;
        }
        if let Some(c) = pick("textColor") {
            self.text = c;
        }
        if let Some(c) = pick("mutedColor") {
            self.muted = c;
        }
        if let Some(c) = pick("gridColor") {
            self.grid = c;
        }
        if let Some(c) = pick("upColor") {
            self.up = c;
        }
        if let Some(c) = pick("downColor") {
            self.down = c;
        }
        self
    }
    pub fn series(&self, i: usize) -> Color {
        self.palette[i % self.palette.len()]
    }
    /// Low to high.
    pub fn ramp(&self, t: f64) -> Color {
        self.grid
            .mix(self.palette[0], 0.12 + 0.88 * t.clamp(0.0, 1.0))
    }
    /// Falling (-1) through nothing (0) to rising (1).
    pub fn diverging(&self, t: f64) -> Color {
        self.grid
            .mix(if t < 0.0 { self.down } else { self.up }, t.abs())
    }
}

/// How wide a text is, near enough to lay out with.
pub fn text_width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.6
}

/// `s` cut to a width, or nothing if not even two letters fit.
pub fn fit(s: &str, size: f64, width: f64) -> String {
    if text_width(s, size) <= width {
        return s.to_string();
    }
    let n = (width / (size * 0.6)) as usize;
    if n < 3 {
        return String::new();
    }
    s.chars().take(n - 1).chain(['…']).collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub theme: Theme,
    pub marks: Vec<Mark>,
    /// What a reader should know, such as how something was estimated.
    pub notes: Vec<String>,
    /// Cartesian frame metadata for interactive zoom, pan, crosshair and legends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plot: Option<PlotMeta>,
}

fn at((x, y): Point) -> [f32; 2] {
    let r = |v: f64| ((v * 100.0).round() / 100.0) as f32;
    [r(x), r(y)]
}

impl Scene {
    pub fn new(width: f64, height: f64, theme: Theme) -> Self {
        Self {
            width,
            height,
            theme,
            marks: Vec::new(),
            notes: Vec::new(),
            plot: None,
        }
    }

    pub fn set_plot(&mut self, meta: PlotMeta) {
        self.plot = Some(meta);
    }

    pub fn note(&mut self, s: impl Into<String>) {
        self.notes.push(s.into());
    }

    pub fn shape(
        &mut self,
        rings: &[Vec<Point>],
        fill: Color,
        edge: Option<Color>,
        tip: impl Into<Option<String>>,
    ) {
        self.shape_styled(rings, fill, edge, 1.0, tip, None);
    }

    pub fn shape_styled(
        &mut self,
        rings: &[Vec<Point>],
        fill: Color,
        edge: Option<Color>,
        edge_width: f64,
        tip: impl Into<Option<String>>,
        hit: Option<HitInfo>,
    ) {
        let rings = rings
            .iter()
            .map(|r| r.iter().map(|p| at(*p)).collect())
            .collect();
        self.marks.push(Mark::Path {
            rings,
            closed: true,
            fill: Some(fill),
            stroke: edge,
            width: edge_width as f32,
            dash: false,
            tip: tip.into(),
            hit,
        });
    }

    pub fn poly(&mut self, pts: &[Point], fill: Color, tip: impl Into<Option<String>>) {
        self.shape(&[pts.to_vec()], fill, None, tip);
    }

    pub fn rect(&mut self, a: Point, b: Point, fill: Color, tip: impl Into<Option<String>>) {
        self.rect_hit(a, b, fill, tip, None);
    }

    pub fn rect_hit(
        &mut self,
        a: Point,
        b: Point,
        fill: Color,
        tip: impl Into<Option<String>>,
        hit: Option<HitInfo>,
    ) {
        let ((x0, y0), (x1, y1)) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        self.shape_styled(
            &[vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]],
            fill,
            None,
            1.0,
            tip,
            hit,
        );
    }

    fn stroke(
        &mut self,
        pts: &[Point],
        color: Color,
        width: f64,
        dash: bool,
        tip: Option<String>,
        hit: Option<HitInfo>,
    ) {
        if pts.len() > 1 {
            let rings = vec![pts.iter().map(|p| at(*p)).collect()];
            self.marks.push(Mark::Path {
                rings,
                closed: false,
                fill: None,
                stroke: Some(color),
                width: width as f32,
                dash,
                tip,
                hit,
            });
        }
    }

    pub fn line(&mut self, pts: &[Point], color: Color, width: f64) {
        self.stroke(pts, color, width, false, None, None);
    }

    pub fn line_styled(&mut self, pts: &[Point], color: Color, width: f64, dash: bool) {
        self.stroke(pts, color, width, dash, None, None);
    }

    pub fn line_tip(&mut self, pts: &[Point], color: Color, width: f64, tip: String) {
        self.stroke(pts, color, width, false, Some(tip), None);
    }

    pub fn dashed(&mut self, pts: &[Point], color: Color) {
        self.stroke(pts, color, 1.0, true, None, None);
    }

    pub fn dashed_w(&mut self, pts: &[Point], color: Color, width: f64) {
        self.stroke(pts, color, width, true, None, None);
    }

    pub fn circle(&mut self, c: Point, r: f64, fill: Color, tip: impl Into<Option<String>>) {
        self.circle_hit(c, r, fill, tip, None);
    }

    pub fn circle_hit(
        &mut self,
        c: Point,
        r: f64,
        fill: Color,
        tip: impl Into<Option<String>>,
        hit: Option<HitInfo>,
    ) {
        let [x, y] = at(c);
        self.marks.push(Mark::Circle {
            x,
            y,
            r: r as f32,
            fill,
            tip: tip.into(),
            hit,
        });
    }

    pub fn text(&mut self, p: Point, s: impl Into<String>, size: f64, align: Align, color: Color) {
        self.label(p, s.into(), size, align, color, false);
    }

    pub fn label(
        &mut self,
        p: Point,
        text: String,
        size: f64,
        align: Align,
        color: Color,
        bold: bool,
    ) {
        if !text.is_empty() {
            let [x, y] = at(p);
            self.marks.push(Mark::Text {
                x,
                y,
                text,
                size: size as f32,
                align,
                color,
                bold,
            });
        }
    }

    /// The scene as an SVG document.
    pub fn svg(&self) -> String {
        use std::fmt::Write;
        let esc = |s: &str| {
            s.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let (w, h) = (self.width, self.height);
        let mut o = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="system-ui, 'Segoe UI', sans-serif"><rect width="100%" height="100%" fill="{}"/>"#,
            self.theme.bg.css()
        );
        let title = |t: &Option<String>| {
            t.as_ref()
                .map_or(String::new(), |t| format!("<title>{}</title>", esc(t)))
        };
        for m in &self.marks {
            let _ = match m {
                Mark::Path {
                    rings,
                    closed,
                    fill,
                    stroke,
                    width,
                    dash,
                    tip,
                    ..
                } => {
                    let mut d = String::new();
                    for r in rings {
                        for (i, [x, y]) in r.iter().enumerate() {
                            let _ = write!(d, "{}{x},{y}", if i == 0 { 'M' } else { 'L' });
                        }
                        if *closed {
                            d.push('Z');
                        }
                    }
                    write!(
                        o,
                        r#"<path d="{d}" fill="{}" stroke="{}" stroke-width="{width}" stroke-linejoin="round" fill-rule="evenodd"{}>{}</path>"#,
                        fill.map_or("none".into(), Color::css),
                        stroke.map_or("none".into(), Color::css),
                        if *dash {
                            r#" stroke-dasharray="4 4""#
                        } else {
                            ""
                        },
                        title(tip)
                    )
                }
                Mark::Circle {
                    x, y, r, fill, tip, ..
                } => {
                    write!(
                        o,
                        r#"<circle cx="{x}" cy="{y}" r="{r}" fill="{}">{}</circle>"#,
                        fill.css(),
                        title(tip)
                    )
                }
                Mark::Text {
                    x,
                    y,
                    text,
                    size,
                    align,
                    color,
                    bold,
                } => write!(
                    o,
                    r#"<text x="{x}" y="{y}" dy="0.35em" font-size="{size}" text-anchor="{}" fill="{}"{}>{}</text>"#,
                    match align {
                        Align::Left => "start",
                        Align::Center => "middle",
                        Align::Right => "end",
                    },
                    color.css(),
                    if *bold { r#" font-weight="600""# } else { "" },
                    esc(text)
                ),
            };
        }
        o + "</svg>"
    }
}
