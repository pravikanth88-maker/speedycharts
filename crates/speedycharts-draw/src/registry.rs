//! The tool registry: one row per drawing tool with everything the editor, the index
//! and the host's toolbar need (anchors, category, shortcut, capabilities). The host
//! builds its menus from [`catalog_json`], so a tool added here shows up there.

use serde::Serialize;

use crate::model::Kind;

/// How a tool is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// A fixed number of anchors, one click (or press-drag-release) each.
    Points,
    /// Click points; double-click or Enter finishes (two or more).
    Open,
    /// Press and drag; the stroke ends on release.
    Freehand,
}

/// Toolbar categories, in toolbar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Lines,
    Pitchforks,
    Fibonacci,
    Patterns,
    Forecasting,
    Options,
    Shapes,
    Annotations,
    Measurers,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Lines,
        Category::Pitchforks,
        Category::Fibonacci,
        Category::Patterns,
        Category::Forecasting,
        Category::Options,
        Category::Shapes,
        Category::Annotations,
        Category::Measurers,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Lines => "Lines & channels",
            Category::Pitchforks => "Pitchforks",
            Category::Fibonacci => "Fibonacci & Gann",
            Category::Patterns => "Patterns, waves & cycles",
            Category::Forecasting => "Forecasting & volume",
            Category::Options => "Options markers",
            Category::Shapes => "Brushes, arrows & shapes",
            Category::Annotations => "Annotations",
            Category::Measurers => "Measurers",
        }
    }
}

/// What a tool's properties panel offers.
pub mod cap {
    /// Line width and style.
    pub const LINE: u16 = 1;
    /// Fill colour and opacity.
    pub const FILL: u16 = 1 << 1;
    /// Text, with size, bold and italic.
    pub const TEXT: u16 = 1 << 2;
    /// Extend left / right.
    pub const EXTEND: u16 = 1 << 3;
    /// Arrow or dot at either end.
    pub const CAPS: u16 = 1 << 4;
    /// Custom levels (Fibonacci).
    pub const LEVELS: u16 = 1 << 5;
    /// Account size, risk and quantity (position tools).
    pub const RISK: u16 = 1 << 6;
    /// Closed outline (polyline).
    pub const CLOSE: u16 = 1 << 7;
    /// Collapsible (note).
    pub const COLLAPSE: u16 = 1 << 8;
    /// Multi-line text (note, table: rows on lines, cells split by `|`).
    pub const MULTILINE: u16 = 1 << 9;
    /// Asks for its text as soon as it is placed.
    pub const ASK: u16 = 1 << 10;
    /// Standard deviations (regression channel, VWAP bands).
    pub const DEVIATION: u16 = 1 << 11;
    /// Profile rows and value area.
    pub const PROFILE: u16 = 1 << 12;
    /// Elliott wave degree.
    pub const DEGREE: u16 = 1 << 13;
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ToolInfo {
    #[serde(skip)]
    pub kind: Kind,
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub placement: Placement,
    /// Anchors of a finished drawing (0 for open and freehand ones).
    pub anchors: usize,
    /// Clicks to place it; fewer than `anchors` when the rest are derived (positions).
    pub clicks: usize,
    /// Keyboard shortcut, as the host writes it ("Alt+T").
    pub shortcut: Option<&'static str>,
    /// Capability bits ([`cap`]).
    pub caps: u16,
    /// Shown on hover in the toolbar.
    pub hint: &'static str,
    /// The default toolbar favourites.
    pub favourite: bool,
}

const fn t(
    kind: Kind,
    id: &'static str,
    name: &'static str,
    category: Category,
    placement: Placement,
    anchors: usize,
    caps: u16,
) -> ToolInfo {
    ToolInfo {
        kind,
        id,
        name,
        category,
        placement,
        anchors,
        clicks: anchors,
        shortcut: None,
        caps,
        hint: "",
        favourite: false,
    }
}

const fn key(mut i: ToolInfo, k: &'static str) -> ToolInfo {
    i.shortcut = Some(k);
    i
}

const fn hint(mut i: ToolInfo, h: &'static str) -> ToolInfo {
    i.hint = h;
    i
}

const fn fav(mut i: ToolInfo) -> ToolInfo {
    i.favourite = true;
    i
}

const fn clicks(mut i: ToolInfo, n: usize) -> ToolInfo {
    i.clicks = n;
    i
}

use Category as C;
use Placement as P;
use cap::*;

/// Every tool, in toolbar order within its category.
#[rustfmt::skip]
pub const TOOLS: &[ToolInfo] = &[
    // Lines & channels.
    fav(key(t(Kind::Trendline, "trendline", "Trend line", C::Lines, P::Points, 2, LINE | EXTEND | CAPS | TEXT), "Alt+T")),
    t(Kind::Ray, "ray", "Ray", C::Lines, P::Points, 2, LINE),
    t(Kind::InfoLine, "info_line", "Info line", C::Lines, P::Points, 2, LINE | EXTEND),
    t(Kind::ExtendedLine, "extended_line", "Extended line", C::Lines, P::Points, 2, LINE),
    t(Kind::TrendAngle, "trend_angle", "Trend angle", C::Lines, P::Points, 2, LINE),
    fav(key(t(Kind::HorizontalLine, "horizontal_line", "Horizontal line", C::Lines, P::Points, 1, LINE | TEXT), "Alt+H")),
    key(t(Kind::HorizontalRay, "horizontal_ray", "Horizontal ray", C::Lines, P::Points, 1, LINE | TEXT), "Alt+J"),
    key(t(Kind::VerticalLine, "vertical_line", "Vertical line", C::Lines, P::Points, 1, LINE | TEXT), "Alt+V"),
    key(t(Kind::CrossLine, "cross_line", "Cross line", C::Lines, P::Points, 1, LINE), "Alt+C"),
    hint(t(Kind::ParallelChannel, "parallel_channel", "Parallel channel", C::Lines, P::Points, 3, LINE | FILL | EXTEND), "Three points: the line, then the channel width"),
    hint(t(Kind::RegressionTrend, "regression_trend", "Regression trend", C::Lines, P::Points, 2, LINE | FILL | EXTEND | DEVIATION), "From the first bar to the last: a least-squares fit of the closes, with ±σ bands and R²"),
    hint(t(Kind::FlatChannel, "flat_channel", "Flat top/bottom", C::Lines, P::Points, 3, LINE | FILL | EXTEND), "Two points for the sloped side, the third for the flat one"),
    hint(t(Kind::DisjointChannel, "disjoint_channel", "Disjoint channel", C::Lines, P::Points, 3, LINE | FILL), "Two points for one side; the other mirrors its slope from the third"),
    // Pitchforks.
    hint(t(Kind::Pitchfork, "pitchfork", "Pitchfork", C::Pitchforks, P::Points, 3, LINE | FILL), "Andrews' pitchfork: the pivot, then the two swings"),
    hint(t(Kind::SchiffPitchfork, "schiff_pitchfork", "Schiff pitchfork", C::Pitchforks, P::Points, 3, LINE | FILL), "The pivot moves halfway to the first swing"),
    hint(t(Kind::ModifiedSchiffPitchfork, "modified_schiff_pitchfork", "Modified Schiff pitchfork", C::Pitchforks, P::Points, 3, LINE | FILL), "The pivot moves halfway in time to the first swing"),
    hint(t(Kind::InsidePitchfork, "inside_pitchfork", "Inside pitchfork", C::Pitchforks, P::Points, 3, LINE | FILL), "Prongs halfway between the median line and the swings"),
    // Fibonacci.
    fav(key(t(Kind::FibRetracement, "fib_retracement", "Fib retracement", C::Fibonacci, P::Points, 2, LINE | FILL | LEVELS | EXTEND), "Alt+F")),
    hint(t(Kind::FibExtension, "fib_extension", "Trend-based fib extension", C::Fibonacci, P::Points, 3, LINE | LEVELS | EXTEND), "Three points: the move, then where the next leg starts"),
    hint(t(Kind::FibChannel, "fib_channel", "Fib channel", C::Fibonacci, P::Points, 3, LINE | FILL | LEVELS | EXTEND), "Two points for the base line, the third for the channel width"),
    hint(t(Kind::FibTimeZone, "fib_time_zone", "Fib time zone", C::Fibonacci, P::Points, 2, LINE | LEVELS), "Vertical lines at 1, 2, 3, 5, 8, 13… times the first span"),
    hint(t(Kind::TrendFibTime, "trend_fib_time", "Trend-based fib time", C::Fibonacci, P::Points, 3, LINE | LEVELS), "The move's duration, projected in ratios from the third point"),
    hint(t(Kind::FibSpeedFan, "fib_speed_fan", "Fib speed resistance fan", C::Fibonacci, P::Points, 2, LINE | LEVELS), "Rays from the first point through ratios of the box's price and time"),
    hint(t(Kind::FibSpeedArcs, "fib_speed_arcs", "Fib speed resistance arcs", C::Fibonacci, P::Points, 2, LINE | LEVELS), "Arcs around the second point at ratios of the move"),
    hint(t(Kind::FibCircles, "fib_circles", "Fib circles", C::Fibonacci, P::Points, 2, LINE | LEVELS), "Circles around the first point at ratios of the radius"),
    hint(t(Kind::FibSpiral, "fib_spiral", "Fib spiral", C::Fibonacci, P::Points, 2, LINE), "A golden spiral around the first point, through the second"),
    hint(t(Kind::FibWedge, "fib_wedge", "Fib wedge", C::Fibonacci, P::Points, 3, LINE | LEVELS), "The apex, then the two sides"),
    hint(t(Kind::Pitchfan, "pitchfan", "Pitchfan", C::Fibonacci, P::Points, 3, LINE | LEVELS), "Rays from the pivot through ratios between the two swings"),
    hint(t(Kind::GannBox, "gann_box", "Gann box", C::Fibonacci, P::Points, 2, LINE | FILL | LEVELS), "Price and time divided at Gann ratios"),
    hint(t(Kind::GannSquare, "gann_square", "Gann square", C::Fibonacci, P::Points, 2, LINE | FILL | LEVELS), "Box with diagonals, arcs and angle lines"),
    hint(t(Kind::GannSquareFixed, "gann_square_fixed", "Gann square fixed", C::Fibonacci, P::Points, 2, LINE | FILL | LEVELS), "A Gann square kept at the price-per-bar of its placing"),
    hint(t(Kind::GannFan, "gann_fan", "Gann fan", C::Fibonacci, P::Points, 2, LINE), "The pivot, then a point on the 1×1 line"),
    // Patterns, waves & cycles.
    hint(t(Kind::Xabcd, "xabcd", "XABCD pattern", C::Patterns, P::Points, 5, LINE | FILL), "Five points X, A, B, C, D; leg ratios shown"),
    hint(t(Kind::Cypher, "cypher", "Cypher pattern", C::Patterns, P::Points, 5, LINE | FILL), "Five points X, A, B, C, D; C as an extension of XA"),
    hint(t(Kind::Abcd, "abcd", "ABCD pattern", C::Patterns, P::Points, 4, LINE), "Four points; BC and CD ratios shown"),
    hint(t(Kind::TrianglePattern, "triangle_pattern", "Triangle pattern", C::Patterns, P::Points, 4, LINE), "Four swings; the sides run on to the apex"),
    hint(t(Kind::ThreeDrives, "three_drives", "Three drives", C::Patterns, P::Points, 7, LINE), "Seven points: the start, then three drives and their pullbacks"),
    hint(t(Kind::HeadShoulders, "head_shoulders", "Head and shoulders", C::Patterns, P::Points, 7, LINE | FILL), "Seven points: start, shoulder, neck, head, neck, shoulder, break; with the measured target"),
    hint(t(Kind::ElliottImpulse, "elliott_impulse", "Elliott impulse wave (1-2-3-4-5)", C::Patterns, P::Points, 6, LINE | DEGREE), "Six points from the start; breaks of the rules are flagged"),
    hint(t(Kind::ElliottCorrection, "elliott_correction", "Elliott correction wave (A-B-C)", C::Patterns, P::Points, 4, LINE | DEGREE), "Four points from the start"),
    hint(t(Kind::ElliottTriangle, "elliott_triangle", "Elliott triangle wave (A-B-C-D-E)", C::Patterns, P::Points, 6, LINE | DEGREE), "Six points from the start"),
    hint(t(Kind::ElliottDoubleCombo, "elliott_double_combo", "Elliott double combo (W-X-Y)", C::Patterns, P::Points, 4, LINE | DEGREE), "Four points from the start"),
    hint(t(Kind::ElliottTripleCombo, "elliott_triple_combo", "Elliott triple combo (W-X-Y-X-Z)", C::Patterns, P::Points, 6, LINE | DEGREE), "Six points from the start"),
    hint(t(Kind::CyclicLines, "cyclic_lines", "Cyclic lines", C::Patterns, P::Points, 2, LINE), "Vertical lines repeating every span"),
    hint(t(Kind::TimeCycles, "time_cycles", "Time cycles", C::Patterns, P::Points, 2, LINE), "Arcs repeating every span"),
    hint(t(Kind::SineLine, "sine_line", "Sine line", C::Patterns, P::Points, 2, LINE), "A peak, then the next trough (half a period)"),
    // Forecasting & positions.
    fav(hint(clicks(t(Kind::LongPosition, "long_position", "Long position", C::Forecasting, P::Points, 3, RISK | TEXT), 2), "Click the entry, then the target; drag the stop. Risk sizing in its properties")),
    hint(clicks(t(Kind::ShortPosition, "short_position", "Short position", C::Forecasting, P::Points, 3, RISK | TEXT), 2), "Click the entry, then the target; drag the stop. Risk sizing in its properties"),
    hint(t(Kind::ForecastBox, "forecast", "Position forecast", C::Forecasting, P::Points, 2, LINE), "From where you are to where you expect price to be"),
    hint(t(Kind::Path, "path", "Projection path", C::Forecasting, P::Open, 0, LINE), "Click points; double-click or Enter to finish"),
    hint(t(Kind::AnchoredVwap, "anchored_vwap", "Anchored VWAP", C::Forecasting, P::Points, 1, LINE | DEVIATION), "Volume-weighted average price from the anchor bar to the last"),
    hint(t(Kind::FixedRangeVolumeProfile, "fixed_range_volume_profile", "Fixed range volume profile", C::Forecasting, P::Points, 2, PROFILE), "Volume by price between two bars: POC, value area high and low"),
    hint(t(Kind::AnchoredVolumeProfile, "anchored_volume_profile", "Anchored volume profile", C::Forecasting, P::Points, 1, PROFILE), "Volume by price from the anchor bar to the last"),
    hint(t(Kind::BarsPattern, "bars_pattern", "Bars pattern", C::Forecasting, P::Points, 2, FILL), "Copies the bars in the range forward as a ghost projection"),
    hint(t(Kind::GhostFeed, "ghost_feed", "Ghost feed", C::Forecasting, P::Freehand, 0, LINE), "Press and drag to sketch projected bars"),
    hint(t(Kind::Sector, "sector", "Sector", C::Forecasting, P::Points, 3, LINE | FILL), "Centre, then two rays defining the wedge angle"),
    hint(t(Kind::SupplyZone, "supply_zone", "Supply zone", C::Forecasting, P::Points, 2, FILL | TEXT), "Extends right until a later bar breaks the top"),
    hint(t(Kind::DemandZone, "demand_zone", "Demand zone", C::Forecasting, P::Points, 2, FILL | TEXT), "Extends right until a later bar breaks the bottom"),
    // Options strategy markers.
    hint(t(Kind::LongCall, "long_call", "Long call", C::Options, P::Points, 1, TEXT), "Bullish call marker at the strike price"),
    hint(t(Kind::ShortPut, "short_put", "Short put", C::Options, P::Points, 1, TEXT), "Bullish short put marker at the strike price"),
    hint(t(Kind::LongPut, "long_put", "Long put", C::Options, P::Points, 1, TEXT), "Bearish put marker at the strike price"),
    hint(t(Kind::ShortCall, "short_call", "Short call", C::Options, P::Points, 1, TEXT), "Bearish short call marker at the strike price"),
    hint(t(Kind::Straddle, "straddle", "Straddle overlay", C::Options, P::Points, 1, TEXT), "ATM straddle marker with stylized payoff curve"),
    hint(t(Kind::Strangle, "strangle", "Strangle overlay", C::Options, P::Points, 2, FILL | TEXT), "Two strikes: shaded profit corridor between legs"),
    hint(t(Kind::IronCondor, "iron_condor", "Iron condor overlay", C::Options, P::Points, 3, FILL | TEXT), "Click the two short strikes, then one long strike: its distance sets both wings"),
    hint(t(Kind::VerticalSpread, "vertical_spread", "Vertical spread", C::Options, P::Points, 2, FILL | TEXT), "Click the bought strike, then the sold strike (above: bull, below: bear)"),
    // Brushes, arrows & shapes.
    hint(t(Kind::Brush, "brush", "Brush", C::Shapes, P::Freehand, 0, LINE | CAPS), "Press and drag to draw"),
    hint(t(Kind::Highlighter, "highlighter", "Highlighter", C::Shapes, P::Freehand, 0, LINE), "Press and drag to highlight"),
    t(Kind::Arrow, "arrow", "Arrow", C::Shapes, P::Points, 2, LINE | CAPS),
    t(Kind::ArrowMarker, "arrow_marker", "Arrow marker", C::Shapes, P::Points, 2, FILL | TEXT),
    t(Kind::ArrowUp, "arrow_up", "Arrow mark up (buy)", C::Shapes, P::Points, 1, TEXT),
    t(Kind::ArrowDown, "arrow_down", "Arrow mark down (sell)", C::Shapes, P::Points, 1, TEXT),
    fav(key(t(Kind::Rectangle, "rectangle", "Rectangle", C::Shapes, P::Points, 2, LINE | FILL | EXTEND | TEXT), "Alt+Shift+R")),
    hint(t(Kind::RotatedRectangle, "rotated_rectangle", "Rotated rectangle", C::Shapes, P::Points, 3, LINE | FILL), "Two points for one side, the third for the width"),
    hint(t(Kind::Circle, "circle", "Circle", C::Shapes, P::Points, 2, LINE | FILL), "The centre, then a point on the edge"),
    t(Kind::Ellipse, "ellipse", "Ellipse", C::Shapes, P::Points, 2, LINE | FILL),
    t(Kind::Triangle, "triangle", "Triangle", C::Shapes, P::Points, 3, LINE | FILL),
    hint(t(Kind::Polyline, "polyline", "Polyline", C::Shapes, P::Open, 0, LINE | FILL | CLOSE | CAPS), "Click points; double-click or Enter to finish"),
    hint(t(Kind::Arc, "arc", "Arc", C::Shapes, P::Points, 3, LINE), "Start, end, then how far it bends"),
    // Annotations.
    fav(key(t(Kind::Text, "text", "Text", C::Annotations, P::Points, 1, ASK | TEXT), "Alt+Shift+T")),
    t(Kind::Callout, "callout", "Callout", C::Annotations, P::Points, 2, ASK | TEXT),
    t(Kind::Note, "note", "Note", C::Annotations, P::Points, 1, ASK | TEXT | MULTILINE | COLLAPSE),
    t(Kind::Comment, "comment", "Comment", C::Annotations, P::Points, 1, ASK | TEXT | MULTILINE),
    t(Kind::PriceLabel, "price_label", "Price label", C::Annotations, P::Points, 1, TEXT),
    t(Kind::PriceNote, "price_note", "Price note", C::Annotations, P::Points, 2, TEXT),
    t(Kind::Pin, "pin", "Pin", C::Annotations, P::Points, 1, ASK | TEXT | MULTILINE),
    t(Kind::Signpost, "signpost", "Signpost", C::Annotations, P::Points, 1, ASK | TEXT),
    t(Kind::Flag, "flag", "Flag mark", C::Annotations, P::Points, 1, ASK | TEXT),
    hint(t(Kind::Table, "table", "Table", C::Annotations, P::Points, 1, ASK | TEXT | MULTILINE), "One row per line, cells split by |"),
    hint(t(Kind::IdeaBookmark, "idea_bookmark", "Idea / bookmark", C::Annotations, P::Points, 1, ASK | TEXT | MULTILINE), "Local note or URL bookmark card"),
    // Measurers.
    t(Kind::PriceRange, "price_range", "Price range", C::Measurers, P::Points, 2, FILL),
    t(Kind::DateRange, "date_range", "Date range", C::Measurers, P::Points, 2, FILL),
    fav(t(Kind::DatePriceRange, "date_price_range", "Date and price range", C::Measurers, P::Points, 2, FILL)),
];

/// The registry row of `kind`.
pub fn info(kind: Kind) -> &'static ToolInfo {
    TOOLS
        .iter()
        .find(|t| t.kind == kind)
        .expect("every kind is registered")
}

#[derive(Serialize)]
struct CategoryOut {
    id: Category,
    name: &'static str,
}

#[derive(Serialize)]
struct CatalogOut {
    categories: Vec<CategoryOut>,
    tools: &'static [ToolInfo],
}

/// The catalog for the host's toolbar, as JSON.
pub fn catalog_json() -> String {
    serde_json::to_string(&CatalogOut {
        categories: Category::ALL
            .iter()
            .map(|&c| CategoryOut {
                id: c,
                name: c.name(),
            })
            .collect(),
        tools: TOOLS,
    })
    .expect("plain data serialises")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_kind_once_with_unique_ids_and_shortcuts() {
        let kinds: HashSet<Kind> = TOOLS.iter().map(|t| t.kind).collect();
        assert_eq!(kinds.len(), TOOLS.len());
        let ids: HashSet<&str> = TOOLS.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), TOOLS.len());
        let keys: Vec<&str> = TOOLS.iter().filter_map(|t| t.shortcut).collect();
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
        for t in TOOLS {
            assert_eq!(Kind::from_id(t.id), Some(t.kind));
            assert_eq!(t.placement == Placement::Points, t.anchors > 0, "{}", t.id);
            assert!(t.clicks <= t.anchors);
        }
        let json = catalog_json();
        assert!(json.contains("\"long_position\"") && json.contains("\"Alt+J\""));
    }
}
