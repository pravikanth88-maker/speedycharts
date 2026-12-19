//! The drawing document: drawings anchored in (UTC time, price), and layers.
//! Serialised as JSON for the app store; unknown fields are ignored and missing ones
//! take defaults, so documents stay readable as the format grows.

use serde::{Deserialize, Serialize};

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
}

impl Kind {
    pub const ALL: [Kind; 16] = [
        Kind::Trendline,
        Kind::Ray,
        Kind::ExtendedLine,
        Kind::HorizontalLine,
        Kind::VerticalLine,
        Kind::Rectangle,
        Kind::ParallelChannel,
        Kind::FibRetracement,
        Kind::FibExtension,
        Kind::Text,
        Kind::Callout,
        Kind::ArrowUp,
        Kind::ArrowDown,
        Kind::Path,
        Kind::PriceRange,
        Kind::DateRange,
    ];

    /// Anchors a finished drawing has; None for open-ended ones (a path).
    pub fn anchors(self) -> Option<usize> {
        Some(match self {
            Kind::HorizontalLine
            | Kind::VerticalLine
            | Kind::Text
            | Kind::ArrowUp
            | Kind::ArrowDown => 1,
            Kind::ParallelChannel | Kind::FibExtension => 3,
            Kind::Path => return None,
            _ => 2,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Trendline => "trendline",
            Kind::Ray => "ray",
            Kind::ExtendedLine => "extended_line",
            Kind::HorizontalLine => "horizontal_line",
            Kind::VerticalLine => "vertical_line",
            Kind::Rectangle => "rectangle",
            Kind::ParallelChannel => "parallel_channel",
            Kind::FibRetracement => "fib_retracement",
            Kind::FibExtension => "fib_extension",
            Kind::Text => "text",
            Kind::Callout => "callout",
            Kind::ArrowUp => "arrow_up",
            Kind::ArrowDown => "arrow_down",
            Kind::Path => "path",
            Kind::PriceRange => "price_range",
            Kind::DateRange => "date_range",
        }
    }

    pub fn from_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Takes text (shown on the chart).
    pub fn has_text(self) -> bool {
        matches!(
            self,
            Kind::Text | Kind::Callout | Kind::ArrowUp | Kind::ArrowDown
        )
    }

    /// Drawn with a translucent fill.
    pub fn filled(self) -> bool {
        matches!(
            self,
            Kind::Rectangle
                | Kind::ParallelChannel
                | Kind::PriceRange
                | Kind::DateRange
                | Kind::FibRetracement
        )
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
    #[serde(default)]
    pub dashed: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub layer: u32,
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
        for k in Kind::ALL {
            assert_eq!(Kind::from_id(k.id()), Some(k));
        }
    }
}
