//! SpeedyCharts engine.
//!
//! The engine never talks to the browser or OS directly. A host (a Web Worker, the
//! main thread, or a native window) owns the frame loop and the surface, feeds input
//! in, and calls [`Engine::frame`] once per display refresh. The engine decides
//! whether anything needs drawing; when nothing changed it does no GPU work.
//!
//! A chart is a stack of panes sharing one time axis: the price pane (candles, hollow
//! candles, OHLC, Heikin-Ashi, line, area or baseline; linear, log or percent scale)
//! and optionally a volume pane, with draggable separators. Input: drag with momentum,
//! wheel, keyboard, price-axis stretch, double-click reset. Bars are stored in chunks
//! and a level-of-detail pyramid, so a million bars cost the same per frame as a
//! hundred. Text is returned as [`Label`]s for the host's 2D layer.
//!
//! Indicators (from `speedycharts-ta`) draw over the price or in panes of their own.

mod data;
mod layout;
mod studies;
mod theme;

use data::{Chunk, Series};
pub use speedycharts_model::ScaleMode;
use speedycharts_model::{Bars, TimeScale, scale};
use speedycharts_render::{BarStyle, ChartFrame, Draw, Rect};
pub use speedycharts_render::{RenderError, Renderer, RendererInfo};
use std::borrow::Cow;
use studies::Study;
pub use theme::Theme;

/// Latest input as seen by the host. Positions are in CSS pixels relative to the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputState {
    pub pointer_x: f32,
    pub pointer_y: f32,
    pub pointer_inside: bool,
    pub buttons: u32,
    /// Canvas size in CSS pixels.
    pub css_width: f32,
    pub css_height: f32,
    pub device_pixel_ratio: f32,
    /// Running total of wheel delta (pixels); the engine applies the change since last frame.
    pub wheel_total: f64,
    /// Running count of double-clicks.
    pub double_clicks: u32,
    /// Running sum of horizontal movement with the primary button held (pixels).
    pub drag_total_x: f64,
    /// Running sum of vertical movement with the primary button held (pixels).
    pub drag_total_y: f64,
    /// Running sum of keyboard pan steps (+1 per → press, −1 per ←).
    pub key_pan: i32,
    /// Running sum of keyboard zoom steps (+1 zoom in, −1 zoom out).
    pub key_zoom: i32,
    /// Running count of Home presses (jump to the oldest bar).
    pub key_home: u32,
    /// Running count of End presses (jump to the latest bar).
    pub key_end: u32,
    /// Running count of primary-button presses.
    pub presses: u32,
    /// Where the latest press started (CSS px).
    pub press_x: f32,
    pub press_y: f32,
}

impl InputState {
    pub fn dpr(&self) -> f32 {
        if self.device_pixel_ratio > 0.0 {
            self.device_pixel_ratio
        } else {
            1.0
        }
    }

    /// Canvas size in physical pixels.
    pub fn physical_size(&self) -> (u32, u32) {
        let dpr = self.dpr();
        (
            (self.css_width * dpr).round().max(1.0) as u32,
            (self.css_height * dpr).round().max(1.0) as u32,
        )
    }
}

/// What happened in one call to [`Engine::frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOutcome {
    /// Nothing changed; no GPU work was done.
    Idle,
    /// A frame was rendered and presented.
    Rendered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    /// Left-aligned, `x` pixels after the end of the previous label (legend values).
    After,
}

/// A text label for the host's 2D text layer, in CSS pixels (y is the vertical centre).
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub align: Align,
    pub color: Cow<'static, str>,
    /// Background box colour, if any.
    pub background: Option<&'static str>,
    pub bold: bool,
}

/// Metadata shown in the legend.
#[derive(Clone, Debug, Default)]
pub struct SeriesInfo {
    pub symbol: String,
    /// e.g. "NSE · 1D · Kite"
    pub detail: String,
    /// Seconds to add to UTC for exchange-local dates (IST = 19800).
    pub utc_offset_secs: i64,
}

/// How the main series is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartType {
    #[default]
    Candles,
    Hollow,
    Ohlc,
    /// Candles of Heikin-Ashi bars (a smoothed derived series).
    HeikinAshi,
    Line,
    /// Line with a gradient fill down to the bottom of the pane.
    Area,
    /// Line with fills above and below a base (the first visible close).
    Baseline,
}

impl ChartType {
    pub fn is_line(self) -> bool {
        matches!(
            self,
            ChartType::Line | ChartType::Area | ChartType::Baseline
        )
    }

    fn bar_style(self) -> BarStyle {
        match self {
            ChartType::Hollow => BarStyle::Hollow,
            ChartType::Ohlc => BarStyle::Ohlc,
            _ => BarStyle::Candles,
        }
    }
}

/// Where volume is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumeMode {
    /// Histogram along the bottom of the price pane.
    #[default]
    Overlay,
    /// Its own pane below the price pane.
    Pane,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaneKind {
    Price,
    Volume,
    /// An indicator in its own pane, by study id.
    Study(u32),
}

#[derive(Clone, Copy, Debug)]
struct Pane {
    kind: PaneKind,
    /// Share of the plot height.
    weight: f64,
    /// Price-axis stretch: 1 = fitted to the visible data, > 1 = compressed.
    zoom: f64,
}

/// What the current press started on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Press {
    #[default]
    None,
    Plot,
    /// The price axis of a pane.
    Axis(usize),
    /// The separator below a pane.
    Separator(usize),
}

/// Momentum after a drag is released.
#[derive(Clone, Copy, Debug, Default)]
struct Kinetic {
    /// Pixels per millisecond.
    velocity: f64,
    active: bool,
    last_drag_ms: f64,
}

/// Layout constants in CSS pixels.
const AXIS_W: f64 = 84.0;
const AXIS_H: f64 = 28.0;
const DEFAULT_BARS: f64 = 260.0;
/// Draw the pyramid level whose groups are at least this many CSS pixels wide.
const LOD_MIN_PX: f64 = 2.5;
/// How close to a separator (px) a press grabs it.
const SEPARATOR_GRAB: f64 = 4.0;
const MIN_PANE_H: f64 = 48.0;

pub struct Engine {
    renderer: Renderer,
    input: InputState,
    prev: InputState,
    dirty: bool,
    /// Render every frame (for frame-pacing measurement) instead of only on change.
    continuous: bool,
    /// The series as loaded.
    source: Series,
    /// A derived series drawn instead of `source` (Heikin-Ashi), if any.
    derived: Option<Series>,
    /// GPU chunks of the drawn bars, per level.
    bar_chunks: Vec<Vec<Chunk>>,
    /// GPU chunks of the closes as a line, per level; built on first use.
    line_chunks: Option<Vec<Vec<Chunk>>>,
    info: SeriesInfo,
    /// False for series without volume (e.g. indices): no volume pane or legend entry.
    has_volume: bool,
    intraday: bool,
    time: TimeScale,
    has_view: bool,
    panes: Vec<Pane>,
    press: Press,
    kinetic: Kinetic,
    last_frame_ms: f64,
    chart_type: ChartType,
    scale_mode: ScaleMode,
    volume_mode: VolumeMode,
    theme: Theme,
    cursor: &'static str,
    labels: Vec<Label>,
    back: Vec<Rect>,
    front: Vec<Rect>,
    draws: Vec<Draw>,
    studies: Vec<Study>,
    /// The last bar is still forming (live data): indicator values on it are drawn as
    /// provisional.
    forming: bool,
}

impl Engine {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            input: InputState::default(),
            prev: InputState::default(),
            dirty: true,
            continuous: false,
            source: Series::default(),
            derived: None,
            bar_chunks: Vec::new(),
            line_chunks: None,
            info: SeriesInfo::default(),
            has_volume: false,
            intraday: false,
            time: TimeScale {
                right: 0.0,
                spacing: 6.0,
                width: 1.0,
            },
            has_view: false,
            panes: vec![Pane {
                kind: PaneKind::Price,
                weight: 1.0,
                zoom: 1.0,
            }],
            press: Press::None,
            kinetic: Kinetic::default(),
            last_frame_ms: 0.0,
            chart_type: ChartType::Candles,
            scale_mode: ScaleMode::Linear,
            volume_mode: VolumeMode::Overlay,
            theme: Theme::DARK,
            cursor: "crosshair",
            labels: Vec::new(),
            back: Vec::new(),
            front: Vec::new(),
            draws: Vec::new(),
            studies: Vec::new(),
            forming: false,
        }
    }

    pub fn info(&self) -> &RendererInfo {
        self.renderer.info()
    }

    pub fn device_lost(&self) -> Option<String> {
        self.renderer.device_lost()
    }

    pub fn set_continuous(&mut self, on: bool) {
        self.continuous = on;
        self.dirty = true;
    }

    pub fn continuous(&self) -> bool {
        self.continuous
    }

    /// Labels for the frame just rendered.
    pub fn labels(&self) -> &[Label] {
        &self.labels
    }

    /// CSS cursor for the pointer's current position.
    pub fn cursor(&self) -> &'static str {
        self.cursor
    }

    pub fn bar_count(&self) -> usize {
        self.source.bars.len()
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.dirty = true;
    }

    pub fn set_chart_type(&mut self, t: ChartType) {
        let wants_derived = t == ChartType::HeikinAshi;
        if wants_derived != self.derived.is_some() {
            self.derived = wants_derived.then(|| Series::new(self.source.bars.heikin_ashi()));
            self.upload_bars();
        }
        self.chart_type = t;
        self.ensure_lines();
        self.dirty = true;
    }

    pub fn set_scale_mode(&mut self, m: ScaleMode) {
        self.scale_mode = m;
        self.dirty = true;
    }

    pub fn set_volume_mode(&mut self, m: VolumeMode) {
        self.volume_mode = m;
        let has_pane = self.panes.iter().any(|p| p.kind == PaneKind::Volume);
        if m == VolumeMode::Pane && !has_pane {
            // Right below the price pane, above any indicator panes.
            self.panes.insert(
                1,
                Pane {
                    kind: PaneKind::Volume,
                    weight: 0.3,
                    zoom: 1.0,
                },
            );
        } else if m != VolumeMode::Pane && has_pane {
            self.panes.retain(|p| p.kind != PaneKind::Volume);
        }
        self.dirty = true;
    }

    /// Bars per group of each pyramid level.
    fn level_ks(&self) -> Vec<usize> {
        (0..self.source.levels())
            .map(|j| self.source.level(j).k)
            .collect()
    }

    fn compute_study(&mut self, i: usize) {
        let ks = self.level_ks();
        self.studies[i].compute(&self.source.bars, &ks, &mut self.renderer);
    }

    /// Keep one pane per non-overlay study, in study order, after the price and
    /// volume panes.
    fn sync_study_panes(&mut self) {
        let ids: Vec<u32> = self
            .studies
            .iter()
            .filter(|s| !s.overlay)
            .map(|s| s.id)
            .collect();
        self.panes.retain(|p| match p.kind {
            PaneKind::Study(id) => ids.contains(&id),
            _ => true,
        });
        for id in ids {
            if !self.panes.iter().any(|p| p.kind == PaneKind::Study(id)) {
                self.panes.push(Pane {
                    kind: PaneKind::Study(id),
                    weight: 0.28,
                    zoom: 1.0,
                });
            }
        }
    }

    /// Show an indicator (`kind` is an id from `speedycharts_ta::catalog`) under the
    /// caller's `id`, replacing what that id showed before. Missing parameters and
    /// colours take their defaults; `overlay` overrides where it is drawn. Values are
    /// recomputed only when the kind or parameters change.
    pub fn set_study(
        &mut self,
        id: u32,
        kind: &str,
        params: &[f64],
        colors: &[String],
        overlay: Option<bool>,
    ) -> Result<(), String> {
        let mut next = Study::new(id, kind, params, colors, overlay)?;
        match self.studies.iter().position(|s| s.id == id) {
            Some(i)
                if self.studies[i].def.id == next.def.id
                    && self.studies[i].params == next.params =>
            {
                next.columns = std::mem::take(&mut self.studies[i].columns);
                next.chunks = std::mem::take(&mut self.studies[i].chunks);
                self.studies[i] = next;
            }
            Some(i) => {
                self.studies[i].release(&mut self.renderer);
                self.studies[i] = next;
                self.compute_study(i);
            }
            None => {
                self.studies.push(next);
                self.compute_study(self.studies.len() - 1);
            }
        }
        self.sync_study_panes();
        self.dirty = true;
        Ok(())
    }

    pub fn remove_study(&mut self, id: u32) {
        if let Some(i) = self.studies.iter().position(|s| s.id == id) {
            let mut s = self.studies.remove(i);
            s.release(&mut self.renderer);
            self.sync_study_panes();
            self.dirty = true;
        }
    }

    /// Mark the last bar as forming (live) or closed.
    pub fn set_last_bar_forming(&mut self, forming: bool) {
        self.forming = forming;
        self.dirty = true;
    }

    /// The series being drawn as bars (derived if there is one).
    fn drawn(&self) -> &Series {
        self.derived.as_ref().unwrap_or(&self.source)
    }

    fn upload_bars(&mut self) {
        let mut uploads = Vec::new();
        self.bar_chunks = self.drawn().bar_chunks(&mut uploads);
        self.renderer.set_chunks(&uploads);
    }

    fn ensure_lines(&mut self) {
        if self.chart_type.is_line() && self.line_chunks.is_none() {
            let mut uploads = Vec::new();
            self.line_chunks = Some(self.source.line_chunks(&mut uploads));
            self.renderer.set_line_chunks(&uploads);
        }
    }

    /// Replace the series. Builds the LOD pyramid, uploads every level to the GPU once
    /// in chunks, and resets the view.
    pub fn set_bars(&mut self, bars: Bars, info: SeriesInfo) {
        self.has_volume = bars.max_volume(0, bars.len()) > 0.0;
        self.intraday = scale::is_intraday(&bars.time);
        self.source = Series::new(bars);
        self.derived = (self.chart_type == ChartType::HeikinAshi)
            .then(|| Series::new(self.source.bars.heikin_ashi()));
        self.line_chunks = None;
        self.upload_bars();
        self.ensure_lines();
        for i in 0..self.studies.len() {
            self.compute_study(i);
        }
        self.info = info;
        self.has_view = false;
        for p in &mut self.panes {
            p.zoom = 1.0;
        }
        self.kinetic = Kinetic::default();
        self.dirty = true;
    }

    /// Update input. Marks the engine dirty only if something visible changed.
    pub fn set_input(&mut self, input: InputState) {
        if input != self.input {
            self.input = input;
            self.dirty = true;
        }
    }

    fn plot_size(&self) -> (f64, f64) {
        (
            (self.input.css_width as f64 - AXIS_W).max(1.0),
            (self.input.css_height as f64 - AXIS_H).max(1.0),
        )
    }

    fn pane_visible(&self, p: &Pane) -> bool {
        p.kind != PaneKind::Volume || self.has_volume
    }

    /// Top and height (CSS px) of each pane; hidden panes get zero height.
    fn pane_rects(&self) -> Vec<(f64, f64)> {
        let (_, ph) = self.plot_size();
        let total: f64 = self
            .panes
            .iter()
            .filter(|p| self.pane_visible(p))
            .map(|p| p.weight)
            .sum::<f64>()
            .max(1e-9);
        let mut y = 0.0;
        self.panes
            .iter()
            .map(|p| {
                let h = if self.pane_visible(p) {
                    ph * p.weight / total
                } else {
                    0.0
                };
                let r = (y, h);
                y += h;
                r
            })
            .collect()
    }

    fn pane_at(&self, y: f64) -> usize {
        let rects = self.pane_rects();
        rects
            .iter()
            .position(|&(top, h)| h > 0.0 && y >= top && y < top + h)
            .unwrap_or(0)
    }

    /// The separator under (x, y): the index of the pane above it.
    fn separator_at(&self, x: f64, y: f64) -> Option<usize> {
        let (pw, _) = self.plot_size();
        if x >= pw {
            return None;
        }
        let rects = self.pane_rects();
        let visible: Vec<usize> = (0..rects.len()).filter(|&i| rects[i].1 > 0.0).collect();
        visible.windows(2).find_map(|w| {
            let (top, h) = rects[w[0]];
            ((y - (top + h)).abs() <= SEPARATOR_GRAB).then_some(w[0])
        })
    }

    /// Move the separator below pane `i` by `dy` pixels.
    fn drag_separator(&mut self, i: usize, dy: f64) {
        let rects = self.pane_rects();
        let Some(j) = (i + 1..self.panes.len()).find(|&j| rects[j].1 > 0.0) else {
            return;
        };
        let (hi, hj) = (rects[i].1, rects[j].1);
        let d = dy.clamp(MIN_PANE_H - hi, hj - MIN_PANE_H);
        if hi + hj <= 2.0 * MIN_PANE_H {
            return;
        }
        let sum = self.panes[i].weight + self.panes[j].weight;
        self.panes[i].weight = sum * (hi + d) / (hi + hj);
        self.panes[j].weight = sum * (hj - d) / (hi + hj);
    }

    /// Zoom anchor: the right edge while the latest bar is on screen (so it stays put),
    /// otherwise `preferred`.
    fn zoom_anchor(&self, preferred: f64) -> f64 {
        let n = self.bar_count();
        let pw = self.time.width;
        if n > 0 && self.time.x_of((n - 1) as f64) <= pw {
            pw
        } else {
            preferred
        }
    }

    /// Apply input changes since the last frame to the camera.
    fn apply_input(&mut self, now_ms: f64) {
        let (pw, ph) = self.plot_size();
        let n = self.bar_count();
        self.time.set_width(pw);
        if !self.has_view && n > 0 && self.input.css_width > 0.0 {
            self.time = TimeScale::fit_last(n, DEFAULT_BARS, pw);
            self.has_view = true;
        }
        let dt = if self.last_frame_ms > 0.0 {
            (now_ms - self.last_frame_ms).clamp(1.0, 100.0)
        } else {
            16.7
        };
        self.last_frame_ms = now_ms;
        let (inp, prev) = (self.input, self.prev);
        self.prev = inp;
        let (px, py) = (inp.pointer_x as f64, inp.pointer_y as f64);
        let inside = inp.pointer_inside;
        let in_plot = inside && px < pw && py < ph;
        let on_axis = inside && px >= pw && py < ph;
        let pressed = inp.buttons & 1 != 0;
        let was_pressed = prev.buttons & 1 != 0;
        if inp.presses != prev.presses {
            // Decide from where the press started, which the host records, so a drag
            // that begins and ends between two frames still does the right thing.
            let (sx, sy) = (inp.press_x as f64, inp.press_y as f64);
            self.press = if let Some(i) = self.separator_at(sx, sy) {
                Press::Separator(i)
            } else if sx >= pw && sy < ph {
                Press::Axis(self.pane_at(sy))
            } else {
                Press::Plot
            };
            self.kinetic.active = false;
        }
        self.cursor = match self.press {
            Press::Axis(_) if pressed => "ns-resize",
            Press::Separator(_) if pressed => "row-resize",
            Press::Plot if pressed => "grabbing",
            _ if !inside => "default",
            _ if self.separator_at(px, py).is_some() => "row-resize",
            _ if on_axis => "ns-resize",
            _ if in_plot => "crosshair",
            _ => "default",
        };
        if n == 0 {
            return;
        }

        let wheel = inp.wheel_total - prev.wheel_total;
        if wheel != 0.0 {
            let anchor = self.zoom_anchor(if in_plot { px } else { pw });
            self.time.zoom((-wheel * 0.0015).exp(), anchor, n);
            self.kinetic.active = false;
        }
        let key_zoom = inp.key_zoom - prev.key_zoom;
        if key_zoom != 0 {
            let anchor = self.zoom_anchor(pw * 0.5);
            self.time.zoom(1.25f64.powi(key_zoom), anchor, n);
            self.kinetic.active = false;
        }
        let key_pan = inp.key_pan - prev.key_pan;
        if key_pan != 0 {
            self.time.pan(-(key_pan as f64) * pw * 0.1);
            self.kinetic.active = false;
        }
        if inp.key_home != prev.key_home {
            self.time.right = self.time.width / self.time.spacing - 1.0;
            self.kinetic.active = false;
        }
        if inp.key_end != prev.key_end {
            self.time.right = n as f64 - 1.0 + 3.0;
            self.kinetic.active = false;
        }

        // Drags are running totals, so a drag that starts and ends within one frame
        // still counts in full.
        let dx = inp.drag_total_x - prev.drag_total_x;
        let dy = inp.drag_total_y - prev.drag_total_y;
        let plot_drag = matches!(self.press, Press::Plot | Press::None);
        match self.press {
            Press::Axis(p) => {
                if dy != 0.0
                    && let Some(pane) = self.panes.get_mut(p)
                {
                    // Drag down compresses the scale, drag up stretches it.
                    pane.zoom = (pane.zoom * (dy * 0.004).exp()).clamp(0.02, 50.0);
                }
            }
            Press::Separator(i) => {
                if dy != 0.0 {
                    self.drag_separator(i, dy);
                }
            }
            Press::Plot | Press::None => {
                if dx != 0.0 {
                    self.time.pan(dx);
                    let v = dx / dt;
                    let k = &mut self.kinetic;
                    k.velocity = if now_ms - k.last_drag_ms < 80.0 {
                        0.5 * v + 0.5 * k.velocity
                    } else {
                        v
                    };
                    k.last_drag_ms = now_ms;
                    k.active = false;
                }
            }
        }

        let released = !pressed && (was_pressed || dx != 0.0);
        if released && plot_drag {
            let k = &mut self.kinetic;
            k.active = now_ms - k.last_drag_ms < 60.0 && k.velocity.abs() > 0.2;
        } else if pressed && dx == 0.0 && now_ms - self.kinetic.last_drag_ms > 60.0 {
            // Holding still before letting go means no fling.
            self.kinetic.velocity = 0.0;
        } else if self.kinetic.active && !pressed {
            self.time.pan(self.kinetic.velocity * dt);
            self.kinetic.velocity *= (-dt / 325.0).exp();
            if self.kinetic.velocity.abs() < 0.02 {
                self.kinetic.active = false;
            }
        }
        if !pressed && !was_pressed && dx == 0.0 && dy == 0.0 {
            self.press = Press::None;
        }

        if inp.double_clicks != prev.double_clicks {
            if on_axis {
                let p = self.pane_at(py);
                self.panes[p].zoom = 1.0;
            } else {
                for p in &mut self.panes {
                    p.zoom = 1.0;
                }
                self.time = TimeScale::fit_last(n, DEFAULT_BARS, pw);
            }
            self.kinetic.active = false;
        }
        let before = self.time.right;
        self.time.clamp(n);
        if self.time.right != before {
            // Hit the end of the data: stop the fling there.
            self.kinetic.active = false;
        }
    }

    /// Called once per display refresh by the host.
    pub fn frame(&mut self, now_ms: f64) -> Result<FrameOutcome, RenderError> {
        if self.continuous || self.kinetic.active {
            self.dirty = true;
        }
        if !self.dirty {
            self.last_frame_ms = now_ms;
            return Ok(FrameOutcome::Idle);
        }
        self.apply_input(now_ms);

        let (w, h) = self.input.physical_size();
        self.renderer.resize(w, h);
        let canvas = self.layout();
        let frame = ChartFrame {
            clear: self.theme.bg,
            canvas,
            draws: &self.draws,
            back: &self.back,
            front: &self.front,
        };
        self.renderer.render(&frame)?;
        self.dirty = false;
        Ok(FrameOutcome::Rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_rounds_and_never_zero() {
        let i = InputState {
            css_width: 100.4,
            css_height: 0.0,
            device_pixel_ratio: 1.5,
            ..Default::default()
        };
        assert_eq!(i.physical_size(), (151, 1));
    }

    #[test]
    fn dpr_defaults_to_one() {
        assert_eq!(InputState::default().dpr(), 1.0);
    }

    #[test]
    fn line_types() {
        assert!(ChartType::Area.is_line());
        assert!(!ChartType::HeikinAshi.is_line());
        assert_eq!(ChartType::HeikinAshi.bar_style(), BarStyle::Candles);
    }
}
