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
    Fibonacci,
    Forecasting,
    Shapes,
    Annotations,
    Measurers,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Lines,
        Category::Fibonacci,
        Category::Forecasting,
        Category::Shapes,
        Category::Annotations,
        Category::Measurers,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Lines => "Lines & channels",
            Category::Fibonacci => "Fibonacci",
            Category::Forecasting => "Forecasting & positions",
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
    // Fibonacci.
    fav(key(t(Kind::FibRetracement, "fib_retracement", "Fib retracement", C::Fibonacci, P::Points, 2, LINE | FILL | LEVELS | EXTEND), "Alt+F")),
    hint(t(Kind::FibExtension, "fib_extension", "Trend-based fib extension", C::Fibonacci, P::Points, 3, LINE | LEVELS | EXTEND), "Three points: the move, then where the next leg starts"),
    // Forecasting & positions.
    fav(hint(clicks(t(Kind::LongPosition, "long_position", "Long position", C::Forecasting, P::Points, 3, RISK | TEXT), 2), "Click the entry, then the target; drag the stop. Risk sizing in its properties")),
    hint(clicks(t(Kind::ShortPosition, "short_position", "Short position", C::Forecasting, P::Points, 3, RISK | TEXT), 2), "Click the entry, then the target; drag the stop. Risk sizing in its properties"),
    hint(t(Kind::ForecastBox, "forecast", "Position forecast", C::Forecasting, P::Points, 2, LINE), "From where you are to where you expect price to be"),
    hint(t(Kind::Path, "path", "Projection path", C::Forecasting, P::Open, 0, LINE), "Click points; double-click or Enter to finish"),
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
