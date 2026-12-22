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
        Self::hex(if light > 150.0 { 0x131722 } else { 0xffffff })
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
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
        fill: Color,
        #[serde(skip_serializing_if = "Option::is_none")]
        tip: Option<String>,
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
            bg: c(0x131722, 0xffffff),
            text: c(0xd1d4dc, 0x131722),
            muted: c(0x8a8f9c, 0x5d6370),
            grid: c(0x2a2e39, 0xe0e3eb),
            up: c(0x26a69a, 0x089981),
            down: c(0xef5350, 0xf23645),
            palette: [
                0x4c8dff, 0xf5a623, 0x26a69a, 0xef5350, 0xab7df6, 0x42c7e8, 0xe27ab8, 0x9ccc65,
                0xc78d5f, 0x90a4ae,
            ]
            .map(Color::hex)
            .to_vec(),
        }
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
        }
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
        let rings = rings
            .iter()
            .map(|r| r.iter().map(|p| at(*p)).collect())
            .collect();
        self.marks.push(Mark::Path {
            rings,
            closed: true,
            fill: Some(fill),
            stroke: edge,
            width: 1.0,
            dash: false,
            tip: tip.into(),
        });
    }

    pub fn poly(&mut self, pts: &[Point], fill: Color, tip: impl Into<Option<String>>) {
        self.shape(&[pts.to_vec()], fill, None, tip);
    }

    pub fn rect(&mut self, a: Point, b: Point, fill: Color, tip: impl Into<Option<String>>) {
        let ((x0, y0), (x1, y1)) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        self.poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], fill, tip);
    }

    fn stroke(&mut self, pts: &[Point], color: Color, width: f64, dash: bool, tip: Option<String>) {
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
            });
        }
    }

    pub fn line(&mut self, pts: &[Point], color: Color, width: f64) {
        self.stroke(pts, color, width, false, None);
    }

    pub fn line_tip(&mut self, pts: &[Point], color: Color, width: f64, tip: String) {
        self.stroke(pts, color, width, false, Some(tip));
    }

    pub fn dashed(&mut self, pts: &[Point], color: Color) {
        self.stroke(pts, color, 1.0, true, None);
    }

    pub fn circle(&mut self, c: Point, r: f64, fill: Color, tip: impl Into<Option<String>>) {
        let [x, y] = at(c);
        self.marks.push(Mark::Circle {
            x,
            y,
            r: r as f32,
            fill,
            tip: tip.into(),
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
                Mark::Circle { x, y, r, fill, tip } => {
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
