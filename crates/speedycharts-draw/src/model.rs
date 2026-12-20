//! The drawing document: drawings anchored in (UTC time, price), and layers.
//! Serialised as JSON for the app store; unknown fields are ignored and missing ones
//! take defaults, so documents stay readable as the format grows.

use serde::{Deserialize, Serialize};

use crate::registry::{self, Placement, TOOLS, ToolInfo, cap};

/// A point of a drawing: UTC time in seconds (fractional: inside a bar) and price.
/// Never a bar index, so a drawing sits at the same time and price on every timeframe.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub time: f64,
    pub price: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Trendline,
    Ray,
    ExtendedLine,
    HorizontalLine,
    VerticalLine,
    Rectangle,
    ParallelChannel,
    FibRetracement,
    FibExtension,
    Text,
    Callout,
    ArrowUp,
    ArrowDown,
    Path,
    PriceRange,
    DateRange,
    // M5b.
    InfoLine,
    TrendAngle,
    HorizontalRay,
    CrossLine,
    DatePriceRange,
    Brush,
    Highlighter,
    Arrow,
    ArrowMarker,
    RotatedRectangle,
    Circle,
    Ellipse,
    Triangle,
    Polyline,
    Arc,
    LongPosition,
    ShortPosition,
    #[serde(rename = "forecast")]
    ForecastBox,
    PriceLabel,
    PriceNote,
    Note,
    Pin,
    Comment,
    Signpost,
    Flag,
    Table,
    // M5b P1: channels, pitchforks, volume.
    RegressionTrend,
    FlatChannel,
    DisjointChannel,
    Pitchfork,
    SchiffPitchfork,
    ModifiedSchiffPitchfork,
    InsidePitchfork,
    AnchoredVwap,
    FixedRangeVolumeProfile,
    AnchoredVolumeProfile,
    // M5b P1: Fibonacci and Gann.
    FibChannel,
    FibTimeZone,
    FibSpeedFan,
    TrendFibTime,
    FibCircles,
    FibSpiral,
    FibSpeedArcs,
    FibWedge,
    Pitchfan,
    GannBox,
    GannSquare,
    GannSquareFixed,
    GannFan,
    // M5b P1: patterns, Elliott waves, cycles.
    Xabcd,
    Cypher,
    Abcd,
    HeadShoulders,
    TrianglePattern,
    ThreeDrives,
    ElliottImpulse,
    ElliottCorrection,
    ElliottTriangle,
    ElliottDoubleCombo,
    ElliottTripleCombo,
    CyclicLines,
    TimeCycles,
    SineLine,
    // M5b P2: projections, zones, local bookmark, options markers.
    Sector,
    BarsPattern,
    GhostFeed,
    SupplyZone,
    DemandZone,
    IdeaBookmark,
    LongCall,
    ShortPut,
    LongPut,
    ShortCall,
    // M5b P2: multi-leg options overlays.
    Straddle,
    Strangle,
    IronCondor,
    VerticalSpread,
}

impl Kind {
    /// Every kind, in toolbar order.
    pub fn all() -> impl Iterator<Item = Kind> {
        TOOLS.iter().map(|t| t.kind)
    }

    pub fn info(self) -> &'static ToolInfo {
        registry::info(self)
    }

    /// Anchors a finished drawing has; None for open-ended ones (paths, brushes).
    pub fn anchors(self) -> Option<usize> {
        let i = self.info();
        (i.placement == Placement::Points).then_some(i.anchors)
    }

    /// Clicks that place it (the rest of its anchors are derived).
    pub fn clicks(self) -> usize {
        self.info().clicks
    }

    /// Drawn by pressing and dragging.
    pub fn freehand(self) -> bool {
        self.info().placement == Placement::Freehand
    }

    /// Placed by clicking points until double-click or Enter.
    pub fn open(self) -> bool {
        self.info().placement == Placement::Open
    }

    pub fn id(self) -> &'static str {
        self.info().id
    }

    pub fn from_id(id: &str) -> Option<Kind> {
        TOOLS.iter().find(|t| t.id == id).map(|t| t.kind)
    }

    /// Takes text (shown on the chart).
    pub fn has_text(self) -> bool {
        self.info().caps & cap::TEXT != 0
    }

    /// Drawn with a translucent fill.
    pub fn filled(self) -> bool {
        self.info().caps & cap::FILL != 0
    }
}

/// Line style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// What ends a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    #[default]
    None,
    Arrow,
    Dot,
}

/// Where text sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// A custom level (Fibonacci).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub value: f64,
    /// `#rrggbb`; the drawing's colour when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// Risk settings of a position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Risk {
    /// Account size, in the instrument's currency.
    pub account: f64,
    /// Risked per trade, % of the account.
    pub risk_pct: f64,
    /// Units per lot (quantity is rounded down to whole lots).
    pub lot: f64,
    /// Fixed quantity, overriding the risk sizing when above zero.
    pub qty: f64,
}

impl Default for Risk {
    fn default() -> Self {
        Self {
            account: 100_000.0,
            risk_pct: 1.0,
            lot: 1.0,
            qty: 0.0,
        }
    }
}

impl Risk {
    /// Units to trade for a stop `stop_dist` away (risk sizing, whole lots).
    pub fn quantity(&self, stop_dist: f64) -> f64 {
        if self.qty > 0.0 {
            return self.qty;
        }
        let lot = if self.lot > 0.0 { self.lot } else { 1.0 };
        if stop_dist <= 0.0 || !stop_dist.is_finite() {
            return 0.0;
        }
        ((self.account * self.risk_pct / 100.0 / stop_dist) / lot).floor() * lot
    }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Per-tool settings. Every field has a default and is left out of the JSON while it
/// has it, so documents saved before these existed load unchanged.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    #[serde(skip_serializing_if = "is_default")]
    pub line: LineStyle,
    #[serde(skip_serializing_if = "is_default")]
    pub start_cap: Cap,
    #[serde(skip_serializing_if = "is_default")]
    pub end_cap: Cap,
    #[serde(skip_serializing_if = "is_default")]
    pub extend_left: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub extend_right: bool,
    /// Fill colour, `#rrggbb` (the drawing's colour when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    /// Fill opacity 0..1 (the tool's default when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_opacity: Option<f32>,
    /// Custom levels (Fibonacci); the standard ones when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<Level>,
    /// Text size, px (12 when 0).
    #[serde(skip_serializing_if = "is_default")]
    pub text_size: u8,
    #[serde(skip_serializing_if = "is_default")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub italic: bool,
    /// Text background, `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_background: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub text_align: TextAlign,
    /// Polyline: join the last point to the first.
    #[serde(skip_serializing_if = "is_default")]
    pub closed: bool,
    /// Note: show only its marker.
    #[serde(skip_serializing_if = "is_default")]
    pub collapsed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
    /// Regression channel width, standard deviations (2 when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub std_dev: Option<f64>,
    /// Anchored VWAP bands, standard deviations (none when empty).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<f64>,
    /// Volume profile rows (24 when 0).
    #[serde(skip_serializing_if = "is_default")]
    pub rows: u16,
    /// Volume profile value area, share of the volume (0.7 when absent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_area: Option<f64>,
    /// Elliott wave degree, 0 (Grand Supercycle) to 8 (Subminuette); 5 (Minor) when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub degree: Option<u8>,
    /// Price per bar of a fixed-aspect Gann square, set when it is placed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
}

impl Params {
    pub fn risk(&self) -> Risk {
        self.risk.clone().unwrap_or_default()
    }
}

fn default_width() -> f32 {
    1.5
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    pub id: u32,
    pub kind: Kind,
    pub points: Vec<Anchor>,
    /// `#rrggbb`.
    pub color: String,
    /// Line width, CSS px.
    #[serde(default = "default_width")]
    pub width: f32,
    /// Kept for documents written before the line style; dashed when set and the
    /// style is solid.
    #[serde(default)]
    pub dashed: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub layer: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub params: Params,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: u32,
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Colour of new drawings in this layer, `#rrggbb`.
    pub color: String,
}

fn yes() -> bool {
    true
}

/// All drawings of one instrument (shown on every timeframe of it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default = "version")]
    pub version: u32,
    pub layers: Vec<Layer>,
    pub drawings: Vec<Drawing>,
}

fn version() -> u32 {
    1
}

impl Default for Document {
    fn default() -> Self {
        Self {
            version: 1,
            layers: vec![Layer {
                id: 0,
                name: "Drawings".into(),
                visible: true,
                locked: false,
                color: "#2962ff".into(),
            }],
            drawings: Vec::new(),
        }
    }
}

impl Document {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("plain data serialises")
    }

    /// Parse a document; a drawing with too few anchors, or on a layer that does not
    /// exist, is dropped (to the first layer, for the latter) rather than failing.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let mut doc: Document = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if doc.layers.is_empty() {
            doc.layers = Document::default().layers;
        }
        let first = doc.layers[0].id;
        let ids: Vec<u32> = doc.layers.iter().map(|l| l.id).collect();
        doc.drawings.retain(|d| match d.kind.anchors() {
            Some(n) => d.points.len() == n,
            None => d.points.len() >= 2,
        });
        for d in &mut doc.drawings {
            if !ids.contains(&d.layer) {
                d.layer = first;
            }
        }
        Ok(doc)
    }

    pub fn layer(&self, id: u32) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn drawing(&self, id: u32) -> Option<&Drawing> {
        self.drawings.iter().find(|d| d.id == id)
    }

    pub fn drawing_mut(&mut self, id: u32) -> Option<&mut Drawing> {
        self.drawings.iter_mut().find(|d| d.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.drawings.iter().map(|d| d.id + 1).max().unwrap_or(1)
    }

    /// Shown (its layer is visible).
    pub fn visible(&self, d: &Drawing) -> bool {
        self.layer(d.layer).is_none_or(|l| l.visible)
    }

    /// Can be edited (its layer is visible and unlocked).
    pub fn editable(&self, d: &Drawing) -> bool {
        self.layer(d.layer).is_none_or(|l| l.visible && !l.locked)
    }
}

/// `#rrggbb` to RGBA in 0..1 with `alpha`.
pub fn rgba(css: &str, alpha: f32) -> [f32; 4] {
    let h = css.trim_start_matches('#');
    let byte = |i: usize| {
        h.get(i..i + 2)
            .and_then(|x| u8::from_str_radix(x, 16).ok())
            .map_or(0.5, |v| v as f32 / 255.0)
    };
    [byte(0), byte(2), byte(4), alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_repairs() {
        let mut doc = Document::default();
        doc.drawings.push(Drawing {
            id: 3,
            kind: Kind::FibRetracement,
            points: vec![
                Anchor {
                    time: 1.0,
                    price: 2.0,
                },
                Anchor {
                    time: 3.0,
                    price: 4.0,
                },
            ],
            color: "#ff0000".into(),
            width: 2.0,
            dashed: true,
            text: String::new(),
            layer: 0,
            params: Params::default(),
        });
        let back = Document::from_json(&doc.to_json()).unwrap();
        assert_eq!(back, doc);
        assert!(doc.to_json().contains("\"fib_retracement\""));
        // Missing fields default; bad drawings and layers are repaired.
        let j = r##"{"layers":[{"id":5,"name":"A","color":"#000000"}],
            "drawings":[{"id":1,"kind":"ray","points":[{"time":0,"price":1}],"color":"#fff"},
                        {"id":2,"kind":"text","points":[{"time":0,"price":1}],"color":"#fff","layer":9}]}"##;
        let d = Document::from_json(j).unwrap();
        assert_eq!(d.drawings.len(), 1);
        assert_eq!(d.drawings[0].layer, 5);
        assert_eq!(d.drawings[0].width, 1.5);
        assert!(d.layers[0].visible);
        assert_eq!(d.next_id(), 3);
        for k in Kind::all() {
            assert_eq!(Kind::from_id(k.id()), Some(k));
        }
        // Params are left out while default, and round-trip when set.
        assert!(!doc.to_json().contains("params"));
        let mut d2 = doc.clone();
        d2.drawings[0].params.levels = vec![Level {
            value: 0.65,
            color: Some("#00ff00".into()),
            enabled: true,
        }];
        d2.drawings[0].params.risk = Some(Risk::default());
        d2.drawings[0].params.line = LineStyle::Dotted;
        assert_eq!(Document::from_json(&d2.to_json()).unwrap(), d2);
        assert_eq!(Risk::default().quantity(25.0), 40.0);
    }
}
