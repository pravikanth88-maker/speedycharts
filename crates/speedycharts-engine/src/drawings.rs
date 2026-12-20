//! Drawings on the main price pane: the editor from `speedycharts-draw`, mapped
//! through this chart's time and price scales, drawn with the renderer's segment
//! and triangle pipelines, and driven by JSON commands from the host.

use serde::{Deserialize, Serialize};
use speedycharts_draw::{
    Align as DrawAlign, Anchor, BarSlice, Document, Drawing, Editor, Font, Kind, LineStyle, Magnet,
    Params, Scene, Snap, TimeAxis, Tool, View,
};
use speedycharts_model::{Bars, PriceScale, TimeScale, format};
use speedycharts_render::{Segment, ShapeVertex};

/// The main pane as drawings see it. Screen points are CSS px from the pane's
/// top-left corner.
pub(crate) struct ChartView<'a> {
    /// Open times of the bars on screen (the time axis is built from these).
    pub times: &'a [i64],
    /// The drawn bars (Heikin-Ashi when shown), for the magnet.
    pub bars: &'a Bars,
    /// The bars as stored, for drawings that compute from data (VWAP, profiles).
    pub raw: &'a Bars,
    pub axis: &'a TimeAxis,
    pub time: TimeScale,
    pub price: PriceScale,
    /// Pane top in the canvas, and plot width and pane height (CSS px).
    pub top: f64,
    pub w: f64,
    pub h: f64,
    pub decimals: usize,
}

impl View for ChartView<'_> {
    fn to_screen(&self, a: Anchor) -> [f64; 2] {
        [
            self.time.x_of(self.axis.index_of(self.times, a.time)),
            self.price.y_of(a.price) - self.top,
        ]
    }

    fn screen_anchor(&self, p: [f64; 2]) -> Anchor {
        Anchor {
            time: self.axis.time_at(self.times, self.time.index_at(p[0])),
            price: self.price.price_at(p[1] + self.top),
        }
    }

    fn index_of(&self, time: f64) -> f64 {
        self.axis.index_of(self.times, time)
    }

    fn size(&self) -> [f64; 2] {
        [self.w, self.h]
    }

    fn chart_of(&self, a: Anchor) -> [f64; 2] {
        [
            self.axis.index_of(self.times, a.time),
            self.price.to_units(a.price),
        ]
    }

    fn chart_at(&self, p: [f64; 2]) -> [f64; 2] {
        [
            self.time.index_at(p[0]),
            self.price.to_units(self.price.price_at(p[1] + self.top)),
        ]
    }

    fn price_text(&self, price: f64) -> String {
        format::price(price, self.decimals)
    }

    fn bars_in(&self, t0: f64, t1: f64) -> Option<BarSlice<'_>> {
        let b = self.raw;
        let n = b.time.len();
        let i = b.time.partition_point(|&t| (t as f64) < t0);
        let j = b.time.partition_point(|&t| (t as f64) <= t1).max(i).min(n);
        Some(BarSlice {
            time: &b.time[i..j],
            open: &b.open[i..j],
            high: &b.high[i..j],
            low: &b.low[i..j],
            close: &b.close[i..j],
            volume: &b.volume[i..j],
        })
    }
}

impl Snap for ChartView<'_> {
    fn snap(&self, p: [f64; 2]) -> Option<(Anchor, f64)> {
        let n = self.times.len().min(self.bars.len());
        let i = self.time.bar_at(p[0], n)?;
        let b = self.bars;
        [b.open[i], b.high[i], b.low[i], b.close[i]]
            .into_iter()
            .map(|v| (v, (self.price.y_of(v) - self.top - p[1]).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(price, d)| {
                (
                    Anchor {
                        time: self.times[i] as f64,
                        price,
                    },
                    d,
                )
            })
    }
}

/// A command from the host, as JSON: `{"op": "tool", "tool": "trendline"}` and so on.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    /// "cursor" or a tool id ("trendline", "fib_retracement", …).
    Tool {
        tool: String,
        #[serde(default)]
        keep: bool,
    },
    /// "off", "weak" or "strong".
    Magnet {
        mode: String,
    },
    /// Replace the drawings (another instrument). JSON of a document, or null.
    /// `key` names where the host saves them; the state echoes it, so a host never
    /// saves one instrument's drawings under another's key.
    Load {
        doc: Option<String>,
        key: Option<String>,
    },
    /// Add a drawing (JSON of one, from the clipboard) as one undoable step
    /// and select it. Its id and layer are replaced.
    Paste {
        drawing: String,
    },
    Undo,
    Redo,
    /// Delete the selected drawing.
    Delete,
    /// Escape.
    Cancel,
    /// Enter: finish a path.
    Finish,
    Select {
        id: Option<u32>,
    },
    /// Change the selected drawing.
    Style {
        color: Option<String>,
        width: Option<f32>,
        dashed: Option<bool>,
        text: Option<String>,
        layer: Option<u32>,
        /// Replaces the per-tool settings (line style, caps, fill, levels, text style,
        /// risk, …).
        params: Option<Box<Params>>,
    },
    /// Delete every drawing (one undo step).
    Clear,
    /// Lock or unlock every layer.
    LockAll {
        locked: bool,
    },
    /// Hide or show every layer.
    HideAll {
        hidden: bool,
    },
    AddLayer {
        name: String,
        color: String,
    },
    UpdateLayer {
        id: u32,
        name: Option<String>,
        visible: Option<bool>,
        locked: Option<bool>,
        color: Option<String>,
    },
    RemoveLayer {
        id: u32,
    },
    /// The layer new drawings go to.
    ActiveLayer {
        id: u32,
    },
}

/// What the host needs to show the drawing UI and save the drawings.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StateOut<'a> {
    /// The key given with the last load.
    key: Option<&'a str>,
    /// Bumped on every saved change.
    revision: u64,
    doc: &'a Document,
    selected: Option<&'a Drawing>,
    tool: &'static str,
    magnet: &'static str,
    keep_tool: bool,
    can_undo: bool,
    can_redo: bool,
    active_layer: u32,
    /// Bumped when the text of the selected drawing should be edited (a text drawing
    /// was placed or double-clicked).
    text_request: u32,
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Sig {
    revision: u64,
    selected: Option<u32>,
    tool: Tool,
    magnet: Magnet,
    keep: bool,
    undo: bool,
    redo: bool,
    layer: u32,
    text_request: u32,
    loads: u32,
}

#[derive(Default)]
pub(crate) struct DrawState {
    pub editor: Editor,
    pub axis: TimeAxis,
    axis_key: (usize, Option<i64>, Option<i64>),
    /// The main pane's price scale and price decimals, from the last layout.
    pub scale: Option<PriceScale>,
    pub decimals: usize,
    scene: Scene,
    pub segs: Vec<Segment>,
    pub tris: Vec<ShapeVertex>,
    /// Physical px.
    pub clip: [u32; 4],
    pub text_request: u32,
    key: Option<String>,
    loads: u32,
    version: u64,
    sig: Sig,
}

fn tool_id(t: Tool) -> &'static str {
    match t {
        Tool::Cursor => "cursor",
        Tool::Draw(k) => k.id(),
    }
}

impl DrawState {
    /// Rebuild the time axis when the bars change (count or ends).
    pub fn sync_axis(&mut self, times: &[i64], utc_offset_secs: i64) {
        let key = (times.len(), times.first().copied(), times.last().copied());
        if key != self.axis_key {
            self.axis_key = key;
            self.axis = TimeAxis::infer(times, utc_offset_secs);
            self.editor.invalidate();
        }
    }

    /// Changes whenever anything the host shows changes.
    pub fn version(&mut self) -> u64 {
        let e = &self.editor;
        let sig = Sig {
            revision: e.revision,
            selected: e.selected,
            tool: e.tool,
            magnet: e.magnet,
            keep: e.keep_tool,
            undo: e.can_undo(),
            redo: e.can_redo(),
            layer: e.layer,
            text_request: self.text_request,
            loads: self.loads,
        };
        if sig != self.sig {
            self.sig = sig;
            self.version += 1;
        }
        self.version
    }

    pub fn state_json(&self) -> String {
        let e = &self.editor;
        serde_json::to_string(&StateOut {
            key: self.key.as_deref(),
            revision: e.revision,
            doc: &e.doc,
            selected: e.selected.and_then(|id| e.doc.drawing(id)),
            tool: tool_id(e.tool),
            magnet: match e.magnet {
                Magnet::Off => "off",
                Magnet::Weak => "weak",
                Magnet::Strong => "strong",
            },
            keep_tool: e.keep_tool,
            can_undo: e.can_undo(),
            can_redo: e.can_redo(),
            active_layer: e.layer,
            text_request: self.text_request,
        })
        .expect("plain data serialises")
    }

    /// Apply a command that needs no view. Finish needs one and is handled by the
    /// engine.
    pub fn command(&mut self, c: Command) -> Result<(), String> {
        let e = &mut self.editor;
        match c {
            Command::Tool { tool, keep } => {
                let t = if tool == "cursor" {
                    Tool::Cursor
                } else {
                    Tool::Draw(
                        Kind::from_id(&tool).ok_or_else(|| format!("unknown tool '{tool}'"))?,
                    )
                };
                e.keep_tool = keep;
                e.set_tool(t);
            }
            Command::Magnet { mode } => {
                e.magnet = match mode.as_str() {
                    "off" => Magnet::Off,
                    "weak" => Magnet::Weak,
                    "strong" => Magnet::Strong,
                    other => return Err(format!("unknown magnet mode '{other}'")),
                }
            }
            Command::Load { doc, key } => {
                let doc = match doc {
                    Some(json) => Document::from_json(&json)?,
                    None => Document::default(),
                };
                e.load(doc);
                self.key = key;
                self.loads += 1;
            }
            Command::Paste { drawing } => {
                let d: Drawing =
                    serde_json::from_str(&drawing).map_err(|err| format!("bad drawing: {err}"))?;
                e.paste(d);
            }
            Command::Undo => e.undo(),
            Command::Redo => e.redo(),
            Command::Delete => e.delete_selected(),
            Command::Cancel => e.cancel(),
            Command::Finish => {}
            Command::Select { id } => {
                e.selected = id.filter(|&id| e.doc.drawing(id).is_some_and(|d| e.doc.editable(d)));
            }
            Command::Style {
                color,
                width,
                dashed,
                text,
                layer,
                params,
            } => {
                if let Some(l) = layer
                    && e.doc.layer(l).is_none()
                {
                    return Err(format!("no layer {l}"));
                }
                e.edit_selected(|d| {
                    if let Some(c) = color {
                        d.color = c;
                    }
                    if let Some(w) = width {
                        d.width = w.clamp(0.5, 8.0);
                    }
                    if let Some(x) = dashed {
                        d.dashed = x;
                        d.params.line = if x {
                            LineStyle::Dashed
                        } else {
                            LineStyle::Solid
                        };
                    }
                    if let Some(mut p) = params.map(|p| *p) {
                        p.text_size = p.text_size.clamp(0, 48);
                        if let Some(o) = &mut p.fill_opacity {
                            *o = o.clamp(0.0, 1.0);
                        }
                        d.dashed = p.line == LineStyle::Dashed;
                        d.params = p;
                    }
                    if let Some(t) = text {
                        d.text = t;
                    }
                    if let Some(l) = layer {
                        d.layer = l;
                    }
                });
            }
            Command::AddLayer { name, color } => {
                e.add_layer(&name, &color);
            }
            Command::UpdateLayer {
                id,
                name,
                visible,
                locked,
                color,
            } => e.edit(|doc| {
                if let Some(l) = doc.layers.iter_mut().find(|l| l.id == id) {
                    if let Some(n) = name {
                        l.name = n;
                    }
                    if let Some(v) = visible {
                        l.visible = v;
                    }
                    if let Some(k) = locked {
                        l.locked = k;
                    }
                    if let Some(c) = color {
                        l.color = c;
                    }
                }
            }),
            Command::RemoveLayer { id } => e.remove_layer(id),
            Command::Clear => {
                e.selected = None;
                e.edit(|doc| doc.drawings.clear());
            }
            Command::LockAll { locked } => e.edit(|doc| {
                for l in &mut doc.layers {
                    l.locked = locked;
                }
            }),
            Command::HideAll { hidden } => e.edit(|doc| {
                for l in &mut doc.layers {
                    l.visible = !hidden;
                }
            }),
            Command::ActiveLayer { id } => {
                if e.doc.layer(id).is_none() {
                    return Err(format!("no layer {id}"));
                }
                e.layer = id;
            }
        }
        Ok(())
    }

    /// Build this frame's shapes (physical px) and text labels (CSS px, canvas).
    pub fn build(
        &mut self,
        view: Option<&ChartView<'_>>,
        dpr: f64,
        background: [f32; 4],
        mut text: impl FnMut(f64, f64, String, DrawAlign, String, Option<String>, Font),
    ) {
        self.segs.clear();
        self.tris.clear();
        let Some(v) = view else {
            self.clip = [0; 4];
            return;
        };
        self.editor.scene(v, &mut self.scene, background, "#ffffff");
        let s = dpr as f32;
        let top = v.top as f32;
        let at = |p: [f32; 2]| [p[0] * s, (p[1] + top) * s];
        self.segs.extend(self.scene.segs.iter().map(|g| Segment {
            a: at(g.a),
            b: at(g.b),
            width: g.width * s,
            dash: g.dash * s,
            _pad: [0.0; 2],
            color: g.color,
        }));
        self.tris
            .extend(self.scene.tris.iter().map(|&(p, color)| ShapeVertex {
                pos: at(p),
                _pad: [0.0; 2],
                color,
            }));
        for t in self.scene.texts.drain(..) {
            let (x, y) = (t.x as f64, t.y as f64);
            if y < 0.0 || y > v.h || x > v.w + 200.0 || x < -200.0 {
                continue;
            }
            text(x, y + v.top, t.text, t.align, t.color, t.background, t.font);
        }
        self.clip = [
            0,
            (v.top * dpr).round() as u32,
            (v.w * dpr).round() as u32,
            (v.h * dpr).round() as u32,
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::ScaleMode;

    const DAY: i64 = 86_400;
    // Monday 2026-01-05 00:00 UTC.
    const MON: i64 = 1_767_571_200;

    fn weekdays(from: i64, days: i64) -> Vec<i64> {
        (0..days)
            .map(|d| from + d * DAY)
            .filter(|t| ((t / DAY) + 3).rem_euclid(7) < 5)
            .collect()
    }

    fn bars(times: &[i64]) -> Bars {
        let n = times.len();
        let close: Vec<f64> = (0..n)
            .map(|i| 100.0 + (i as f64 * 0.3).sin() * 10.0)
            .collect();
        Bars {
            time: times.to_vec(),
            open: close.iter().map(|c| c - 1.0).collect(),
            high: close.iter().map(|c| c + 2.0).collect(),
            low: close.iter().map(|c| c - 2.0).collect(),
            close,
            volume: vec![1.0; n],
        }
    }

    fn view<'a>(
        times: &'a [i64],
        b: &'a Bars,
        axis: &'a TimeAxis,
        mode: ScaleMode,
    ) -> ChartView<'a> {
        let n = times.len() as f64;
        ChartView {
            times,
            bars: b,
            raw: b,
            axis,
            time: TimeScale {
                right: n - 1.0 + 5.0,
                spacing: 8.0,
                width: 800.0,
            },
            price: PriceScale::fit_mode(80.0, 120.0, 40.0, 440.0, 0.04, mode, 100.0),
            top: 20.0,
            w: 800.0,
            h: 440.0,
            decimals: 2,
        }
    }

    #[test]
    fn screen_round_trips_through_time_and_price_scales() {
        let times = weekdays(MON, 200);
        let b = bars(&times);
        let axis = TimeAxis::infer(&times, 19_800);
        for mode in [ScaleMode::Linear, ScaleMode::Log] {
            let v = view(&times, &b, &axis, mode);
            // Inside the data, at the right edge (future bars), and left of it.
            for p in [[400.0, 200.0], [790.0, 30.0], [5.0, 300.0], [403.3, 150.5]] {
                let back = v.to_screen(v.screen_anchor(p));
                assert!(
                    (back[0] - p[0]).abs() < 1e-6 && (back[1] - p[1]).abs() < 1e-6,
                    "{mode:?} {p:?} {back:?}"
                );
            }
        }
    }

    #[test]
    fn a_daily_drawing_sits_at_the_same_time_and_price_on_weekly() {
        let daily = weekdays(MON, 210);
        let weekly: Vec<i64> = (0..30).map(|k| MON + k * 7 * DAY).collect();
        let (bd, bw) = (bars(&daily), bars(&weekly));
        let (ad, aw) = (
            TimeAxis::infer(&daily, 19_800),
            TimeAxis::infer(&weekly, 19_800),
        );
        let vd = view(&daily, &bd, &ad, ScaleMode::Linear);
        let vw = view(&weekly, &bw, &aw, ScaleMode::Linear);
        // A trendline drawn on daily between two bars' closes.
        let (i, j) = (100, 130);
        let a = Anchor {
            time: daily[i] as f64,
            price: bd.close[i],
        };
        let b = Anchor {
            time: daily[j] as f64,
            price: bd.close[j],
        };
        for (anchor, k) in [(a, i), (b, j)] {
            // On weekly it falls in the week that holds that day, at the same price.
            let x = vw.index_of(anchor.time);
            let week = ((daily[k] - MON) / (7 * DAY)) as f64;
            assert!(x >= week && x < week + 1.0, "{x} not in week {week}");
            let sw = vw.to_screen(anchor);
            assert!((vw.screen_anchor(sw).time - anchor.time).abs() < 1e-3);
            assert!((vw.price.price_at(sw[1] + vw.top) - anchor.price).abs() < 1e-9);
            // And still at its own bar on daily.
            assert!((vd.index_of(anchor.time) - k as f64).abs() < 1e-12);
        }
    }

    #[test]
    fn commands_drive_the_editor_and_state() {
        let mut ds = DrawState::default();
        let run = |ds: &mut DrawState, j: &str| {
            let c: Command = serde_json::from_str(j).unwrap();
            ds.command(c)
        };
        run(
            &mut ds,
            r#"{"op":"tool","tool":"fib_retracement","keep":true}"#,
        )
        .unwrap();
        assert_eq!(ds.editor.tool, Tool::Draw(Kind::FibRetracement));
        assert!(ds.editor.keep_tool);
        assert!(run(&mut ds, r#"{"op":"tool","tool":"nope"}"#).is_err());
        run(&mut ds, r#"{"op":"magnet","mode":"strong"}"#).unwrap();
        let doc = r##"{"layers":[{"id":0,"name":"A","color":"#ff0000"}],"drawings":[{"id":4,"kind":"trendline","points":[{"time":0,"price":1},{"time":60,"price":2}],"color":"#ff0000"}]}"##;
        let v0 = ds.version();
        run(
            &mut ds,
            &serde_json::json!({"op":"load","doc":doc,"key":"kite/NIFTY 50"}).to_string(),
        )
        .unwrap();
        run(&mut ds, r#"{"op":"select","id":4}"#).unwrap();
        run(
            &mut ds,
            r##"{"op":"style","color":"#00ff00","width":3,"dashed":true,"text":"hi"}"##,
        )
        .unwrap();
        let d = ds.editor.doc.drawing(4).unwrap();
        assert_eq!(
            (d.color.as_str(), d.width, d.dashed, d.text.as_str()),
            ("#00ff00", 3.0, true, "hi")
        );
        run(
            &mut ds,
            r##"{"op":"addLayer","name":"Waves","color":"#ff9800"}"##,
        )
        .unwrap();
        run(&mut ds, r#"{"op":"updateLayer","id":1,"locked":true}"#).unwrap();
        run(&mut ds, r#"{"op":"style","layer":1}"#).unwrap();
        // Moved to a locked layer: no longer selectable.
        assert_eq!(ds.editor.selected, None);
        assert!(ds.version() > v0);
        let state: serde_json::Value = serde_json::from_str(&ds.state_json()).unwrap();
        assert_eq!(state["tool"], "fib_retracement");
        assert_eq!(state["key"], "kite/NIFTY 50");
        assert_eq!(state["magnet"], "strong");
        assert_eq!(state["canUndo"], true);
        assert_eq!(state["doc"]["layers"][1]["locked"], true);
        // Paste: a new id on the active layer, undoable on its own.
        let undo_before = ds.editor.can_undo();
        let clip = serde_json::to_string(ds.editor.doc.drawing(4).unwrap()).unwrap();
        run(
            &mut ds,
            &serde_json::json!({"op":"paste","drawing":clip}).to_string(),
        )
        .unwrap();
        assert_eq!(ds.editor.doc.drawings.len(), 2);
        assert!(ds.editor.selected.is_some_and(|id| id != 4));
        run(&mut ds, r#"{"op":"undo"}"#).unwrap();
        assert_eq!(ds.editor.doc.drawings.len(), 1);
        assert_eq!(ds.editor.can_undo(), undo_before);
        assert!(run(&mut ds, r#"{"op":"paste","drawing":"{"}"#).is_err());
        run(&mut ds, r#"{"op":"undo"}"#).unwrap();
        run(&mut ds, r#"{"op":"removeLayer","id":1}"#).unwrap();
        assert_eq!(ds.editor.doc.layers.len(), 1);
        run(&mut ds, r#"{"op":"load","doc":null}"#).unwrap();
        assert!(ds.editor.doc.drawings.is_empty());
        assert!(!ds.editor.can_undo());
    }

    #[test]
    fn pastes_the_json_the_app_copies() {
        // As the app's clipboard holds it: no params, fractional times.
        let clip = r##"{"id":1,"kind":"supply_zone","points":[{"time":1766420010.687023,"price":1593.6},{"time":1767823735.8778625,"price":1534.9}],"color":"#2962ff","width":1.5,"dashed":false,"text":"","layer":0}"##;
        let mut ds = DrawState::default();
        let c: Command = serde_json::from_str(&serde_json::json!({"op":"load","doc":format!(r##"{{"layers":[{{"id":0,"name":"Drawings","color":"#2962ff"}}],"drawings":[{clip}]}}"##),"key":"k"}).to_string()).unwrap();
        ds.command(c).unwrap();
        let v0 = ds.version();
        let c: Command =
            serde_json::from_str(&serde_json::json!({"op":"paste","drawing":clip}).to_string())
                .unwrap();
        ds.command(c).unwrap();
        assert_eq!(ds.editor.doc.drawings.len(), 2);
        assert!(ds.version() > v0);
        let state: serde_json::Value = serde_json::from_str(&ds.state_json()).unwrap();
        assert_eq!(state["doc"]["drawings"].as_array().unwrap().len(), 2);
        assert_eq!(state["selected"]["id"], 2);
    }

    #[test]
    fn builds_shapes_in_physical_pixels() {
        let times = weekdays(MON, 200);
        let b = bars(&times);
        let axis = TimeAxis::infer(&times, 0);
        let v = view(&times, &b, &axis, ScaleMode::Linear);
        let mut ds = DrawState::default();
        ds.editor.set_tool(Tool::Draw(Kind::Rectangle));
        ds.editor.pointer_down(&v, Some(&v), [100.0, 100.0]);
        ds.editor.pointer_up(&v, Some(&v), [300.0, 200.0]);
        ds.editor.set_tool(Tool::Draw(Kind::HorizontalLine));
        ds.editor.pointer_down(&v, Some(&v), [10.0, 50.0]);
        let mut texts = Vec::new();
        ds.build(Some(&v), 2.0, [0.0; 4], |x, y, t, _, _, bg, _| {
            texts.push((x, y, t, bg))
        });
        // Rectangle: 2 fill triangles, 4 edges; line: 1 segment; handles: 2 dots.
        assert_eq!(ds.tris.len(), 6);
        assert_eq!(ds.segs.len(), 4 + 1 + 2);
        let s = ds.segs[0];
        assert_eq!((s.a, s.width), ([200.0, 240.0], 3.0));
        assert_eq!(ds.clip, [0, 40, 1600, 880]);
        // The line's price tag, in canvas CSS px.
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].1, 70.0);
        assert!(texts[0].3.is_some());
    }
}
