//! R-tree of drawings in chart space (bar index, price in scale units), which
//! does not change while the view pans and zooms. Lines that run to the plot edges
//! are few and kept in a list; drawings with labels or pixel-sized parts (arrows,
//! text) are queried with a wider box.

use rstar::{
    AABB, RTree,
    primitives::{GeomWithData, Rectangle},
};

use crate::geometry::{FIB_EXTENSION, View};
use crate::model::{Anchor, Document, Drawing, Kind};

type Item = GeomWithData<Rectangle<[f64; 2]>, u32>;

/// Pixels around a pixel-sized part (labels, arrows) the wide query covers.
const WIDE: [f64; 2] = [220.0, 48.0];

#[derive(Default)]
pub struct HitIndex {
    tight: RTree<Item>,
    wide: RTree<Item>,
    /// Items are positions in the document's drawing list (later is on top); the
    /// index is rebuilt whenever the document changes.
    unbounded: Vec<u32>,
    len: usize,
}

/// Runs to the plot edges, or is sized in pixels in a way chart space cannot bound
/// (circles, rotated rectangles, text boxes): kept in a list, checked one by one.
fn unbounded(d: &Drawing) -> bool {
    matches!(
        d.kind,
        Kind::Ray
            | Kind::ExtendedLine
            | Kind::HorizontalLine
            | Kind::HorizontalRay
            | Kind::VerticalLine
            | Kind::CrossLine
            | Kind::Circle
            | Kind::RotatedRectangle
            | Kind::Note
            | Kind::Comment
            | Kind::Table
            | Kind::RegressionTrend
            | Kind::Pitchfork
            | Kind::SchiffPitchfork
            | Kind::ModifiedSchiffPitchfork
            | Kind::InsidePitchfork
            | Kind::AnchoredVwap
            | Kind::FixedRangeVolumeProfile
            | Kind::AnchoredVolumeProfile
            | Kind::FibTimeZone
            | Kind::TrendFibTime
            | Kind::FibSpeedFan
            | Kind::FibCircles
            | Kind::FibSpiral
            | Kind::FibSpeedArcs
            | Kind::FibWedge
            | Kind::Pitchfan
            | Kind::GannFan
            | Kind::CyclicLines
            | Kind::TimeCycles
            | Kind::SineLine
            | Kind::HeadShoulders
            | Kind::TrianglePattern
            // extras: zones and option corridors run to the right edge, the
            // bars pattern is projected past its anchors, a sector's arc
            // leaves the anchors' box.
            | Kind::Sector
            | Kind::BarsPattern
            | Kind::SupplyZone
            | Kind::DemandZone
            | Kind::Straddle
            | Kind::Strangle
            | Kind::IronCondor
            | Kind::VerticalSpread
    ) || d.params.extend_left
        || d.params.extend_right
}

/// Has parts a few hundred pixels across at most around its anchors (labels,
/// markers): queried with the wide box.
fn wide(k: Kind) -> bool {
    !matches!(
        k,
        Kind::Trendline
            | Kind::Rectangle
            | Kind::ParallelChannel
            | Kind::Path
            | Kind::Polyline
            | Kind::Brush
            | Kind::Triangle
            | Kind::Ellipse
            | Kind::Arc
    )
}

impl HitIndex {
    /// Index the editable drawings (visible, unlocked layers).
    pub fn build(doc: &Document, v: &dyn View) -> Self {
        let mut tight = Vec::new();
        let mut wides = Vec::new();
        let mut unb = Vec::new();
        let mut len = 0;
        for (i, d) in doc.drawings.iter().enumerate() {
            if !doc.editable(d) {
                continue;
            }
            len += 1;
            let i = i as u32;
            if unbounded(d) {
                unb.push(i);
                continue;
            }
            let mut pts: Vec<[f64; 2]> = d.points.iter().map(|&a| v.chart_of(a)).collect();
            match d.kind {
                Kind::FibExtension => {
                    let (a, b, c) = (d.points[0].price, d.points[1].price, d.points[2].price);
                    let t = d.points[2].time;
                    let w = (pts[1][0] - pts[0][0]).abs();
                    for l in FIB_EXTENSION {
                        let mut q = v.chart_of(Anchor {
                            time: t,
                            price: c + (b - a) * l,
                        });
                        pts.push(q);
                        // Levels run right of point 3 by the A–B width.
                        q[0] += w;
                        pts.push(q);
                    }
                }
                Kind::ParallelChannel => {
                    let (a, b, c) = (pts[0], pts[1], pts[2]);
                    let on = if (b[0] - a[0]).abs() < 1e-12 {
                        a[1]
                    } else {
                        a[1] + (b[1] - a[1]) * (c[0] - a[0]) / (b[0] - a[0])
                    };
                    pts.push([a[0], a[1] + c[1] - on]);
                    pts.push([b[0], b[1] + c[1] - on]);
                }
                Kind::Arc => {
                    let (a, b, q) = (pts[0], pts[1], pts[2]);
                    pts.push([
                        2.0 * q[0] - (a[0] + b[0]) / 2.0,
                        2.0 * q[1] - (a[1] + b[1]) / 2.0,
                    ]);
                }
                _ => {}
            }
            let (mut lo, mut hi) = (pts[0], pts[0]);
            for p in &pts {
                for k in 0..2 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            if !(lo.iter().chain(&hi).all(|x| x.is_finite())) {
                unb.push(i);
                continue;
            }
            let item = GeomWithData::new(Rectangle::from_corners(lo, hi), i);
            if wide(d.kind) {
                wides.push(item);
            } else {
                tight.push(item);
            }
        }
        Self {
            tight: RTree::bulk_load(tight),
            wide: RTree::bulk_load(wides),
            unbounded: unb,
            len,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Positions of drawings that may lie within `tol` px of screen point `p`,
    /// topmost first.
    pub fn candidates(&self, v: &dyn View, p: [f64; 2], tol: f64, out: &mut Vec<u32>) {
        out.clear();
        let bx = |dx: f64, dy: f64| {
            let a = v.chart_at([p[0] - dx, p[1] - dy]);
            let b = v.chart_at([p[0] + dx, p[1] + dy]);
            AABB::from_corners(
                [a[0].min(b[0]), a[1].min(b[1])],
                [a[0].max(b[0]), a[1].max(b[1])],
            )
        };
        out.extend(
            self.tight
                .locate_in_envelope_intersecting(&bx(tol, tol))
                .map(|i| i.data),
        );
        out.extend(
            self.wide
                .locate_in_envelope_intersecting(&bx(WIDE[0] + tol, WIDE[1] + tol))
                .map(|i| i.data),
        );
        out.extend_from_slice(&self.unbounded);
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.dedup();
    }
}
