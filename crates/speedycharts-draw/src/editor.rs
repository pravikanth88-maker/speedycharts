//! Creating and editing drawings: tools, selection, moving, handles, magnet,
//! undo/redo and layers. Works in screen space through a [`View`].

use crate::geometry::{Prim, Scene, View, derive, prims, touches};
use crate::index::HitIndex;
use crate::model::{Anchor, Document, Drawing, Kind, Layer};

/// How close (px) a press must be to a drawing to pick it.
pub const HIT_TOL: f64 = 6.0;
/// How close (px) to an anchor a press grabs its handle.
pub const HANDLE_TOL: f64 = 8.0;
/// Weak magnet range (px).
pub const MAGNET_PX: f64 = 16.0;
const UNDO_DEPTH: usize = 100;
/// A press that moves less than this is a click (px).
const CLICK_PX: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Cursor,
    Draw(Kind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Magnet {
    #[default]
    Off,
    /// Snap to the nearest open, high, low or close within a few pixels.
    Weak,
    /// Always snap to the nearest open, high, low or close.
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Handle(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: u32,
    pub part: Part,
}

/// What the bar under the pointer offers the magnet.
pub trait Snap {
    /// Nearest of the open, high, low and close of the bar under `p`, at that bar's
    /// time, and its distance from `p` in px.
    fn snap(&self, p: [f64; 2]) -> Option<(Anchor, f64)>;
}

#[derive(Debug, Default)]
enum Mode {
    #[default]
    Idle,
    Creating {
        id: u32,
        /// Anchors fixed so far; the rest follow the pointer.
        placed: usize,
        down: [f64; 2],
        before: Box<Document>,
    },
    Dragging {
        id: u32,
        part: Part,
        start: [f64; 2],
        orig: Vec<Anchor>,
        moved: bool,
        before: Box<Document>,
    },
}

#[derive(Default)]
pub struct Editor {
    pub doc: Document,
    pub tool: Tool,
    pub magnet: Magnet,
    pub selected: Option<u32>,
    pub hover: Option<Hit>,
    /// Layer new drawings go to.
    pub layer: u32,
    /// Stay in the drawing tool after finishing a drawing.
    pub keep_tool: bool,
    /// Bumped on every committed change, so hosts know when to save.
    pub revision: u64,
    mode: Mode,
    undo: Vec<Document>,
    redo: Vec<Document>,
    index: Option<HitIndex>,
    scratch: Vec<u32>,
    prims: Vec<Prim>,
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Indices of the points Ramer–Douglas–Peucker keeps at `tol` px.
fn simplify(pts: &[[f64; 2]], tol: f64) -> Vec<usize> {
    let n = pts.len();
    if n < 3 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0, n - 1)];
    while let Some((i, j)) = stack.pop() {
        let (mut best, mut at) = (0.0, 0);
        for k in i + 1..j {
            let d = crate::geometry::seg_dist(pts[k], pts[i], pts[j]);
            if d > best {
                (best, at) = (d, k);
            }
        }
        if best > tol {
            keep[at] = true;
            stack.push((i, at));
            stack.push((at, j));
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

/// Cheap reject for lines that run to the plot edges (the R-tree cannot narrow
/// them), before building their primitives.
fn far(d: &Drawing, v: &dyn View, p: [f64; 2]) -> bool {
    let a = v.to_screen(d.points[0]);
    match d.kind {
        // The price label sits on the line, 10 px either side.
        Kind::HorizontalLine => (a[1] - p[1]).abs() > HIT_TOL.max(10.0),
        Kind::HorizontalRay => (a[1] - p[1]).abs() > HIT_TOL.max(10.0) || p[0] < a[0] - 120.0,
        Kind::VerticalLine => (a[0] - p[0]).abs() > HIT_TOL,
        Kind::CrossLine => (a[0] - p[0]).abs() > HIT_TOL && (a[1] - p[1]).abs() > HIT_TOL.max(10.0),
        Kind::Circle => {
            let r = dist(a, v.to_screen(d.points[1]));
            dist(a, p) > r + HIT_TOL
        }
        Kind::Ray | Kind::ExtendedLine => {
            let b = v.to_screen(d.points[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt();
            len > 0.0 && ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len > HIT_TOL
        }
        _ => false,
    }
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        let layer = doc.layers.first().map_or(0, |l| l.id);
        Self {
            doc,
            layer,
            ..Default::default()
        }
    }

    /// Replace the document (another instrument loaded). Clears history.
    pub fn load(&mut self, doc: Document) {
        let keep = (self.tool, self.magnet, self.keep_tool);
        *self = Editor::new(doc);
        (self.tool, self.magnet, self.keep_tool) = keep;
    }

    /// The chart's mapping changed (bars, scale mode): rebuild the hit index lazily.
    pub fn invalidate(&mut self) {
        self.index = None;
    }

    /// Drawing or dragging (the pointer belongs to the editor).
    pub fn busy(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.cancel_create();
        self.tool = tool;
        if tool != Tool::Cursor {
            self.selected = None;
        }
    }

    fn commit(&mut self, before: Document) {
        if before == self.doc {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.changed();
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.index = None;
        if let Some(id) = self.selected
            && !self.doc.drawing(id).is_some_and(|d| self.doc.editable(d))
        {
            self.selected = None;
        }
        if self.doc.layer(self.layer).is_none() {
            self.layer = self.doc.layers.first().map_or(0, |l| l.id);
        }
    }

    /// Apply a change to the document as one undoable step.
    pub fn edit(&mut self, f: impl FnOnce(&mut Document)) {
        self.cancel_create();
        let before = self.doc.clone();
        f(&mut self.doc);
        self.commit(before);
    }

    /// Change the selected drawing as one undoable step.
    pub fn edit_selected(&mut self, f: impl FnOnce(&mut Drawing)) {
        let Some(id) = self.selected else { return };
        self.edit(|doc| {
            if let Some(d) = doc.drawing_mut(id) {
                f(d);
            }
        });
    }

    /// Add a copy of `d` (from the clipboard) as one undoable step, on the
    /// active layer with a fresh id, and select it. Returns the new id.
    pub fn paste(&mut self, mut d: Drawing) -> u32 {
        let id = self
            .doc
            .drawings
            .iter()
            .map(|d| d.id + 1)
            .max()
            .unwrap_or(1);
        d.id = id;
        d.layer = self.layer;
        self.edit(|doc| doc.drawings.push(d));
        self.selected = Some(id);
        id
    }

    pub fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.edit(|doc| doc.drawings.retain(|d| d.id != id));
        }
    }

    pub fn undo(&mut self) {
        self.cancel_create();
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, prev));
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        self.cancel_create();
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, next));
            self.changed();
        }
    }

    pub fn add_layer(&mut self, name: &str, color: &str) -> u32 {
        let id = self.doc.layers.iter().map(|l| l.id + 1).max().unwrap_or(0);
        self.edit(|doc| {
            doc.layers.push(Layer {
                id,
                name: name.into(),
                visible: true,
                locked: false,
                color: color.into(),
            })
        });
        self.layer = id;
        id
    }

    /// Remove a layer and its drawings. The last layer stays.
    pub fn remove_layer(&mut self, id: u32) {
        if self.doc.layers.len() <= 1 {
            return;
        }
        self.edit(|doc| {
            doc.layers.retain(|l| l.id != id);
            doc.drawings.retain(|d| d.layer != id);
        });
    }

    /// Finish a path being drawn (Enter or double-click).
    pub fn finish(&mut self, v: &dyn View) {
        let Mode::Creating { id, .. } = self.mode else {
            return;
        };
        let Some(d) = self.doc.drawing_mut(id) else {
            return;
        };
        if !d.kind.open() {
            return;
        }
        // Drop the trailing point that follows the pointer, and repeats.
        let mut pts: Vec<Anchor> = Vec::new();
        let n = d.points.len().saturating_sub(1);
        for &a in &d.points[..n] {
            if pts
                .last()
                .is_none_or(|&b| dist(v.to_screen(a), v.to_screen(b)) > 2.0)
            {
                pts.push(a);
            }
        }
        if pts.len() >= 2 {
            d.points = pts;
            self.done_creating();
        } else {
            self.cancel_create();
        }
    }

    /// A freehand stroke ended: thin its points, keep it if it has length.
    fn end_stroke(&mut self, v: &dyn View) {
        let Mode::Creating { id, .. } = self.mode else {
            return;
        };
        let Some(d) = self.doc.drawing_mut(id) else {
            return;
        };
        let screen: Vec<[f64; 2]> = d.points.iter().map(|&a| v.to_screen(a)).collect();
        let keep = simplify(&screen, 0.75);
        d.points = keep.iter().map(|&i| d.points[i]).collect();
        let long = screen.iter().any(|&q| dist(q, screen[0]) > CLICK_PX);
        if d.points.len() >= 2 && long {
            self.done_creating();
        } else {
            self.cancel_create();
        }
    }

    fn done_creating(&mut self) {
        if let Mode::Creating { id, before, .. } = std::mem::take(&mut self.mode) {
            self.commit(*before);
            self.selected = Some(id);
            if !self.keep_tool {
                self.tool = Tool::Cursor;
            }
        }
    }

    /// Escape: stop drawing (dropping the unfinished drawing) or dragging, else
    /// leave the tool, else deselect.
    pub fn cancel(&mut self) {
        match std::mem::take(&mut self.mode) {
            Mode::Creating { before, .. } => {
                self.doc = *before;
                self.index = None;
            }
            Mode::Dragging { id, orig, .. } => {
                if let Some(d) = self.doc.drawing_mut(id) {
                    d.points = orig;
                }
                self.index = None;
            }
            Mode::Idle if self.tool != Tool::Cursor => self.tool = Tool::Cursor,
            Mode::Idle => self.selected = None,
        }
    }

    fn cancel_create(&mut self) {
        if matches!(self.mode, Mode::Creating { .. }) {
            self.cancel();
        }
    }

    fn anchor_at(&self, v: &dyn View, s: Option<&dyn Snap>, p: [f64; 2]) -> Anchor {
        let free = v.screen_anchor(p);
        if self.magnet == Magnet::Off {
            return free;
        }
        match (self.magnet, s.and_then(|s| s.snap(p))) {
            (Magnet::Strong, Some((a, _))) => a,
            (Magnet::Weak, Some((a, d))) if d <= MAGNET_PX => a,
            _ => free,
        }
    }

    /// What is under screen point `p`: a handle of the selected drawing, else the
    /// topmost drawing within reach.
    pub fn hit(&mut self, v: &dyn View, p: [f64; 2]) -> Option<Hit> {
        if let Some(d) = self.selected.and_then(|id| self.doc.drawing(id))
            && self.doc.editable(d)
            && !d.kind.freehand()
        {
            let near = d
                .points
                .iter()
                .enumerate()
                .map(|(i, &a)| (i, dist(v.to_screen(a), p)))
                .filter(|&(_, x)| x <= HANDLE_TOL)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = near {
                return Some(Hit {
                    id: d.id,
                    part: Part::Handle(i),
                });
            }
        }
        if self.index.is_none() {
            self.index = Some(HitIndex::build(&self.doc, v));
        }
        let mut cands = std::mem::take(&mut self.scratch);
        if let Some(index) = &self.index {
            index.candidates(v, p, HIT_TOL, &mut cands);
        }
        let mut found = None;
        for &pos in &cands {
            let Some(d) = self.doc.drawings.get(pos as usize) else {
                continue;
            };
            let id = d.id;
            if far(d, v, p) {
                continue;
            }
            self.prims.clear();
            prims(d, v, &mut self.prims);
            if touches(d.kind, &self.prims, p, HIT_TOL) {
                found = Some(Hit {
                    id,
                    part: Part::Body,
                });
                break;
            }
        }
        self.scratch = cands;
        found
    }

    /// A press at `p`. Returns true when the editor takes it (no panning).
    pub fn pointer_down(&mut self, v: &dyn View, s: Option<&dyn Snap>, p: [f64; 2]) -> bool {
        let a = self.anchor_at(v, s, p);
        if let Mode::Creating {
            id, placed, down, ..
        } = &mut self.mode
        {
            *down = p;
            let Some(d) = self.doc.drawing_mut(*id) else {
                self.mode = Mode::Idle;
                return true;
            };
            match d.kind.anchors() {
                // A stroke whose release was lost: end it here.
                None if d.kind.freehand() => {
                    self.index = None;
                    self.end_stroke(v);
                    return true;
                }
                None => {
                    // Path: fix this point, keep a moving one after it.
                    if let Some(last) = d.points.last_mut() {
                        *last = a;
                    }
                    d.points.push(a);
                }
                Some(n) => {
                    *placed += 1;
                    let k = *placed;
                    for q in &mut d.points[(k - 1).min(n - 1)..] {
                        *q = a;
                    }
                    derive(d, true, None);
                    crate::fibgann::constrain(d, v, true);
                    if k >= d.kind.clicks() {
                        self.done_creating();
                    }
                }
            }
            self.index = None;
            return true;
        }
        if matches!(self.mode, Mode::Dragging { .. }) {
            return true;
        }
        match self.tool {
            Tool::Draw(kind) => {
                let before = Box::new(self.doc.clone());
                let id = self.doc.next_id();
                let color = self
                    .doc
                    .layer(self.layer)
                    .map_or_else(|| "#2962ff".to_string(), |l| l.color.clone());
                let n = kind.anchors().unwrap_or(2);
                let mut d = Drawing {
                    id,
                    kind,
                    points: vec![a; n],
                    color,
                    width: if kind == Kind::Highlighter { 2.0 } else { 1.5 },
                    dashed: false,
                    text: String::new(),
                    layer: self.layer,
                    params: Default::default(),
                };
                derive(&mut d, true, None);
                self.doc.drawings.push(d);
                self.index = None;
                self.mode = Mode::Creating {
                    id,
                    placed: 1,
                    down: p,
                    before,
                };
                if kind.clicks() == 1 {
                    self.done_creating();
                }
                true
            }
            Tool::Cursor => match self.hit(v, p) {
                Some(h) => {
                    self.selected = Some(h.id);
                    let orig = self
                        .doc
                        .drawing(h.id)
                        .map(|d| d.points.clone())
                        .unwrap_or_default();
                    self.mode = Mode::Dragging {
                        id: h.id,
                        part: h.part,
                        start: p,
                        orig,
                        moved: false,
                        before: Box::new(self.doc.clone()),
                    };
                    true
                }
                None => {
                    self.selected = None;
                    false
                }
            },
        }
    }

    /// The pointer moved to `p` (pressed or not).
    pub fn pointer_move(&mut self, v: &dyn View, s: Option<&dyn Snap>, p: [f64; 2]) {
        match &mut self.mode {
            Mode::Creating { id, placed, .. } => {
                let (id, placed) = (*id, *placed);
                let a = self.anchor_at(v, s, p);
                if let Some(d) = self.doc.drawing_mut(id) {
                    if d.kind.freehand() {
                        // Add a point once the pointer has moved a little.
                        let far = d
                            .points
                            .last()
                            .is_none_or(|&l| dist(v.to_screen(l), p) >= 2.0);
                        if far {
                            d.points.push(a);
                        }
                    } else if d.kind.open() {
                        if let Some(last) = d.points.last_mut() {
                            *last = a;
                        }
                    } else {
                        let from = placed.min(d.points.len());
                        for q in &mut d.points[from..] {
                            *q = a;
                        }
                        derive(d, true, None);
                        crate::fibgann::constrain(d, v, true);
                    }
                }
                self.index = None;
            }
            Mode::Dragging {
                id,
                part,
                start,
                orig,
                moved,
                ..
            } => {
                if dist(p, *start) > 2.0 {
                    *moved = true;
                }
                if !*moved {
                    return;
                }
                let (id, part, start) = (*id, *part, *start);
                let new: Vec<Anchor> = match part {
                    Part::Handle(i) => {
                        let mut pts = orig.clone();
                        let a = {
                            let free = v.screen_anchor(p);
                            match (self.magnet, s.and_then(|s| s.snap(p))) {
                                (Magnet::Strong, Some((a, _))) => a,
                                (Magnet::Weak, Some((a, d))) if d <= MAGNET_PX => a,
                                _ => free,
                            }
                        };
                        if let Some(q) = pts.get_mut(i) {
                            *q = a;
                        }
                        pts
                    }
                    Part::Body => orig
                        .iter()
                        .map(|&q| {
                            let s = v.to_screen(q);
                            v.screen_anchor([s[0] + p[0] - start[0], s[1] + p[1] - start[1]])
                        })
                        .collect(),
                };
                if let Some(d) = self.doc.drawing_mut(id) {
                    d.points = new;
                    let moved = match part {
                        Part::Handle(i) => Some(i),
                        Part::Body => None,
                    };
                    derive(d, false, moved);
                    crate::fibgann::constrain(d, v, false);
                }
                self.index = None;
            }
            Mode::Idle => {
                self.hover = if self.tool == Tool::Cursor {
                    self.hit(v, p)
                } else {
                    None
                };
            }
        }
    }

    /// The press ended at `p`.
    pub fn pointer_up(&mut self, v: &dyn View, s: Option<&dyn Snap>, p: [f64; 2]) {
        if let Mode::Creating {
            id, placed, down, ..
        } = &self.mode
        {
            let (id, placed, down) = (*id, *placed, *down);
            let kind = self.doc.drawing(id).map(|d| d.kind);
            if kind.is_some_and(|k| k.freehand()) {
                self.end_stroke(v);
                return;
            }
            // Press, drag, release places the second point (drag to draw).
            let open = kind.is_some_and(|k| k.open());
            if placed == 1 && !open && dist(p, down) > CLICK_PX {
                self.pointer_down(v, s, p);
            }
            return;
        }
        if let Mode::Dragging { moved, before, .. } = std::mem::take(&mut self.mode)
            && moved
        {
            self.commit(*before);
        }
    }

    /// Pointer cursor the editor wants, if any.
    pub fn cursor(&self) -> Option<&'static str> {
        match (&self.mode, self.tool) {
            (Mode::Dragging { .. }, _) => Some("grabbing"),
            (Mode::Creating { .. }, _) | (_, Tool::Draw(_)) => Some("crosshair"),
            _ => match self.hover {
                Some(Hit {
                    part: Part::Handle(_),
                    ..
                }) => Some("pointer"),
                Some(_) => Some("move"),
                None => None,
            },
        }
    }

    /// Draw the visible drawings into `scene`.
    pub fn scene(
        &mut self,
        v: &dyn View,
        scene: &mut Scene,
        background: [f32; 4],
        text_on_box: &str,
    ) {
        scene.clear();
        let mut buf = std::mem::take(&mut self.prims);
        let hover = self.hover.map(|h| h.id);
        for d in &self.doc.drawings {
            if !self.doc.visible(d) {
                continue;
            }
            buf.clear();
            prims(d, v, &mut buf);
            let emph = Some(d.id) == hover || Some(d.id) == self.selected;
            scene.add(d, &buf, emph, text_on_box);
        }
        scene.declutter();
        if let Some(d) = self.selected.and_then(|id| self.doc.drawing(id)) {
            scene.handles(d, v, background);
        }
        self.prims = buf;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::tests::Flat;

    fn click(e: &mut Editor, p: [f64; 2]) {
        e.pointer_down(&Flat, None, p);
        e.pointer_up(&Flat, None, p);
    }

    fn screen(e: &Editor, i: usize, k: usize) -> [f64; 2] {
        Flat.to_screen(e.doc.drawings[i].points[k])
    }

    #[test]
    fn create_by_clicks_and_by_drag() {
        let mut e = Editor::new(Document::default());
        e.set_tool(Tool::Draw(Kind::Trendline));
        click(&mut e, [100.0, 100.0]);
        assert!(e.busy());
        e.pointer_move(&Flat, None, [200.0, 150.0]);
        click(&mut e, [200.0, 150.0]);
        assert!(!e.busy());
        assert_eq!(e.doc.drawings.len(), 1);
        assert_eq!(e.tool, Tool::Cursor);
        assert_eq!(e.selected, Some(e.doc.drawings[0].id));
        assert_eq!(screen(&e, 0, 0), [100.0, 100.0]);
        assert_eq!(screen(&e, 0, 1), [200.0, 150.0]);

        e.set_tool(Tool::Draw(Kind::Rectangle));
        e.pointer_down(&Flat, None, [300.0, 300.0]);
        e.pointer_move(&Flat, None, [350.0, 340.0]);
        e.pointer_up(&Flat, None, [400.0, 350.0]);
        assert!(!e.busy());
        assert_eq!(e.doc.drawings.len(), 2);
        assert_eq!(screen(&e, 1, 1), [400.0, 350.0]);

        // Three points; one point.
        e.set_tool(Tool::Draw(Kind::ParallelChannel));
        for p in [[10.0, 10.0], [50.0, 20.0], [30.0, 60.0]] {
            click(&mut e, p);
        }
        assert_eq!(screen(&e, 2, 2), [30.0, 60.0]);
        e.set_tool(Tool::Draw(Kind::HorizontalLine));
        click(&mut e, [10.0, 400.0]);
        assert_eq!(e.doc.drawings.len(), 4);
        assert_eq!(e.revision, 4);
    }

    #[test]
    fn freehand_strokes_and_positions() {
        let mut e = Editor::default();
        e.set_tool(Tool::Draw(Kind::Brush));
        e.pointer_down(&Flat, None, [100.0, 100.0]);
        for i in 1..=50 {
            let x = 100.0 + i as f64 * 2.0;
            e.pointer_move(&Flat, None, [x, 100.0 + (x / 10.0).sin() * 20.0]);
        }
        e.pointer_up(&Flat, None, [200.0, 100.0]);
        let d = &e.doc.drawings[0];
        assert_eq!(d.kind, Kind::Brush);
        // Thinned, but still a curve.
        assert!(
            d.points.len() > 4 && d.points.len() < 50,
            "{}",
            d.points.len()
        );
        assert_eq!(e.tool, Tool::Cursor);
        assert_eq!(e.selected, Some(d.id));
        // A click with the brush leaves nothing.
        e.set_tool(Tool::Draw(Kind::Highlighter));
        click(&mut e, [300.0, 300.0]);
        assert_eq!(e.doc.drawings.len(), 1);

        // A long position: entry, then target; the stop mirrors the target.
        e.set_tool(Tool::Draw(Kind::LongPosition));
        click(&mut e, [100.0, 300.0]);
        click(&mut e, [200.0, 250.0]);
        let d = e.doc.drawings.last().unwrap().clone();
        assert_eq!(d.points.len(), 3);
        let (entry, target, stop) = (d.points[0].price, d.points[1].price, d.points[2].price);
        assert!((entry - stop - (target - entry)).abs() < 1e-9);
        assert_eq!(d.points[2].time, d.points[1].time);
        // Dragging the stop's handle sideways moves the target's time with it.
        e.selected = Some(d.id);
        let s = Flat.to_screen(d.points[2]);
        e.pointer_down(&Flat, None, s);
        e.pointer_move(&Flat, None, [s[0] + 60.0, s[1] + 20.0]);
        e.pointer_up(&Flat, None, [s[0] + 60.0, s[1] + 20.0]);
        let d = e.doc.drawings.last().unwrap();
        assert_eq!(d.points[1].time, d.points[2].time);
        assert!(d.points[2].price < stop);
    }

    #[test]
    fn paths_finish_and_escape_cancels() {
        let mut e = Editor::new(Document::default());
        e.set_tool(Tool::Draw(Kind::Path));
        for p in [[10.0, 10.0], [50.0, 20.0], [90.0, 60.0]] {
            e.pointer_move(&Flat, None, p);
            click(&mut e, p);
        }
        // A double-click adds the same point again; finishing drops repeats.
        click(&mut e, [90.0, 60.0]);
        e.finish(&Flat);
        assert!(!e.busy());
        assert_eq!(e.doc.drawings[0].points.len(), 3);
        e.set_tool(Tool::Draw(Kind::Trendline));
        click(&mut e, [100.0, 100.0]);
        e.cancel();
        assert_eq!(e.doc.drawings.len(), 1);
        assert!(!e.busy());
        e.cancel();
        assert_eq!(e.tool, Tool::Cursor);
    }

    #[test]
    fn select_move_resize_undo_redo() {
        let mut e = Editor::new(Document::default());
        e.set_tool(Tool::Draw(Kind::Trendline));
        click(&mut e, [100.0, 100.0]);
        click(&mut e, [300.0, 100.0]);
        e.selected = None;
        // Miss, then grab the middle and drag it down 50 px.
        assert!(!e.pointer_down(&Flat, None, [200.0, 140.0]));
        e.pointer_up(&Flat, None, [200.0, 140.0]);
        assert!(e.pointer_down(&Flat, None, [200.0, 103.0]));
        e.pointer_move(&Flat, None, [200.0, 153.0]);
        e.pointer_up(&Flat, None, [200.0, 153.0]);
        assert_eq!(screen(&e, 0, 0), [100.0, 150.0]);
        // Drag the second handle.
        e.pointer_down(&Flat, None, [302.0, 151.0]);
        e.pointer_move(&Flat, None, [400.0, 300.0]);
        e.pointer_up(&Flat, None, [400.0, 300.0]);
        assert_eq!(screen(&e, 0, 1), [400.0, 300.0]);
        assert_eq!(screen(&e, 0, 0), [100.0, 150.0]);
        e.undo();
        assert_eq!(screen(&e, 0, 1), [300.0, 150.0]);
        e.undo();
        e.undo();
        assert!(e.doc.drawings.is_empty());
        e.redo();
        assert_eq!(e.doc.drawings.len(), 1);
        // A click without movement changes nothing.
        let rev = e.revision;
        e.selected = None;
        click(&mut e, [200.0, 100.0]);
        assert_eq!(e.revision, rev);
        assert!(e.selected.is_some());
        e.delete_selected();
        assert!(e.doc.drawings.is_empty());
    }

    struct Bars;
    impl Snap for Bars {
        fn snap(&self, p: [f64; 2]) -> Option<(Anchor, f64)> {
            // A bar every 10 px with high and low at screen y 200 and 400.
            let x = (p[0] / 10.0).round() * 10.0;
            let y = [200.0, 400.0]
                .into_iter()
                .min_by(|a: &f64, b: &f64| (a - p[1]).abs().total_cmp(&(b - p[1]).abs()))?;
            Some((Flat.screen_anchor([x, y]), (y - p[1]).abs()))
        }
    }

    #[test]
    fn magnet_snaps_to_ohlc() {
        let mut e = Editor::new(Document::default());
        e.magnet = Magnet::Weak;
        e.set_tool(Tool::Draw(Kind::HorizontalLine));
        e.pointer_down(&Flat, Some(&Bars), [103.0, 210.0]);
        assert_eq!(screen(&e, 0, 0), [100.0, 200.0]);
        e.set_tool(Tool::Draw(Kind::HorizontalLine));
        e.pointer_down(&Flat, Some(&Bars), [103.0, 300.0]);
        assert_eq!(screen(&e, 1, 0), [103.0, 300.0]);
        e.magnet = Magnet::Strong;
        e.set_tool(Tool::Draw(Kind::HorizontalLine));
        e.pointer_down(&Flat, Some(&Bars), [103.0, 310.0]);
        assert_eq!(screen(&e, 2, 0), [100.0, 400.0]);
    }

    #[test]
    fn layers_hide_and_lock() {
        let mut e = Editor::new(Document::default());
        e.set_tool(Tool::Draw(Kind::Trendline));
        click(&mut e, [100.0, 100.0]);
        click(&mut e, [300.0, 100.0]);
        let first = e.doc.layers[0].id;
        assert!(e.hit(&Flat, [200.0, 100.0]).is_some());
        e.edit(|d| d.layers[0].locked = true);
        assert!(e.selected.is_none());
        assert!(e.hit(&Flat, [200.0, 100.0]).is_none());
        e.edit(|d| {
            d.layers[0].locked = false;
            d.layers[0].visible = false;
        });
        let mut scene = Scene::default();
        e.scene(&Flat, &mut scene, [0.0; 4], "#fff");
        assert!(scene.segs.is_empty());
        let id = e.add_layer("Waves", "#ff9800");
        assert_eq!(e.layer, id);
        e.set_tool(Tool::Draw(Kind::Text));
        click(&mut e, [50.0, 50.0]);
        assert_eq!(e.doc.drawings[1].color, "#ff9800");
        e.remove_layer(id);
        assert_eq!(e.doc.drawings.len(), 1);
        assert_eq!(e.layer, first);
    }

    #[test]
    fn paste_is_one_undo_step_and_keeps_history() {
        let mut e = Editor::new(Document::default());
        e.set_tool(Tool::Draw(Kind::Trendline));
        click(&mut e, [100.0, 100.0]);
        click(&mut e, [300.0, 100.0]);
        let mut copy = e.doc.drawings[0].clone();
        copy.layer = 99; // a layer this document does not have
        let id = e.paste(copy);
        assert_eq!(e.doc.drawings.len(), 2);
        assert_ne!(id, e.doc.drawings[0].id);
        assert_eq!(e.doc.drawings[1].layer, e.layer);
        assert_eq!(e.selected, Some(id));
        e.undo();
        assert_eq!(e.doc.drawings.len(), 1);
        // The trendline's own creation is still undoable.
        assert!(e.can_undo());
    }

    #[test]
    fn extended_overlays_select_far_from_their_anchors() {
        // Zones and option corridors run to the right edge: a click there,
        // hundreds of px past the anchors, selects them.
        for kind in [Kind::SupplyZone, Kind::Strangle, Kind::VerticalSpread] {
            let mut e = Editor::new(Document::default());
            e.set_tool(Tool::Draw(kind));
            click(&mut e, [50.0, 100.0]);
            click(&mut e, [80.0, 140.0]);
            e.selected = None;
            assert!(e.hit(&Flat, [700.0, 120.0]).is_some(), "{kind:?}");
        }
    }

    #[test]
    fn hit_testing_a_thousand_drawings_is_fast() {
        let mut doc = Document::default();
        let mut seed = 7u64;
        let mut rnd = |m: f64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as f64 / (1u64 << 31) as f64 * m
        };
        for i in 0..1000u32 {
            let kind = Kind::all().nth(i as usize % Kind::all().count()).unwrap();
            let n = kind.anchors().unwrap_or(4);
            // Spread over 10x the screen, mostly off it, like a long history.
            let points = (0..n)
                .map(|_| Flat.screen_anchor([rnd(8000.0) - 3600.0, rnd(5000.0) - 2250.0]))
                .collect();
            doc.drawings.push(Drawing {
                id: i + 1,
                kind,
                points,
                color: "#2962ff".into(),
                width: 1.5,
                dashed: false,
                text: String::new(),
                layer: 0,
                params: Default::default(),
            });
        }
        let mut e = Editor::new(doc);
        e.hit(&Flat, [0.0, 0.0]);
        let probes = 2_000;
        let t = std::time::Instant::now();
        let mut found = 0;
        for k in 0..probes {
            let p = [(k * 37 % 800) as f64, (k * 91 % 500) as f64];
            found += usize::from(e.hit(&Flat, p).is_some());
        }
        let per = t.elapsed().as_secs_f64() / probes as f64;
        println!(
            "hit-test over 1000 drawings: {:.1} us per probe, {found} hits",
            per * 1e6
        );
        assert!(found > 0);
        if !cfg!(debug_assertions) {
            assert!(per < 100e-6, "{per}");
        }
    }
}
