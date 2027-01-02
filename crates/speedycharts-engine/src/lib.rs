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
//!
//! Live data: the host either replaces the newest bars ([`Engine::update_bars`]) or
//! streams trades ([`Engine::push_ticks`]) that are aggregated into bars here. Either
//! way only the changed tail is recomputed and re-uploaded, and a badge on the chart
//! says whether the data is live, delayed, a replay, stale or disconnected.

mod data;
mod drawings;
mod flow;
mod health;
mod layout;
pub mod patterns;
mod plan;
mod profiles;
mod studies;
mod theme;

use data::{Chunk, LOD_MIN_GROUPS, Series, free_levels};
use drawings::{ChartView, DrawState};
pub use flow::FlowStats;
/// The drawing tools and their categories, as JSON (for the host's toolbar).
pub use speedycharts_draw::catalog_json as drawing_catalog_json;
use speedycharts_feed::{BarBuilder, FeedStatus};
pub use speedycharts_feed::{DataState, FeedKind, Interval, Session, Tick};
pub use speedycharts_model::ScaleMode;
pub use speedycharts_model::flow::{Depth, FlowRule, Snapshot, Trade};
use speedycharts_model::{Bars, TimeScale, scale};
use speedycharts_render::{BarStyle, ChartFrame, ChunkKind, Draw, Rect, Shapes};
pub use speedycharts_render::{Gpu, RenderError, Renderer, RendererInfo};
use std::borrow::Cow;
use studies::{Study, Symbols};
pub use studies::{StudyOptions, StudyScale, StudySource};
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
    pub background: Option<Cow<'static, str>>,
    pub bold: bool,
    /// Size in px times 4, plus 2 when italic (0: the default 12 px upright).
    pub font: u16,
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

/// Visual shape of a chart mark on the price pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkKind {
    #[default]
    Flag,
    ArrowUp,
    ArrowDown,
    Dot,
}

/// An event on the time axis (a futures roll, a price adjustment, a target hit,
/// a signal arrow), marked on the price pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// UTC seconds; the mark sits on the bar containing it.
    pub time: i64,
    pub text: String,
    /// `#rrggbb`.
    pub color: String,
    /// Marker shape (default `Flag`: vertical line + foot square).
    pub kind: MarkKind,
    /// Optional price anchor (defaults to bar low for `ArrowUp`, high for `ArrowDown`/`Dot`).
    pub price: Option<f64>,
}

/// A horizontal reference/target price line on the price pane.
#[derive(Clone, Debug, PartialEq)]
pub struct PriceLine {
    pub price: f64,
    /// `#rrggbb`.
    pub color: String,
    /// Optional label shown on the price axis.
    pub title: String,
    pub dashed: bool,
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
    /// On a drawing, or placing one: the drawing editor has the pointer.
    Drawing,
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
/// The price axis before its labels are known; then it fits them, but is never narrower
/// than `AXIS_MIN_W`.
const AXIS_W: f64 = 84.0;
const AXIS_MIN_W: f64 = 44.0;
/// The axis gives room back only if it is this much too wide, so that a price moving
/// between 999.95 and 1,000.00 doesn't shift the chart.
const AXIS_SLACK: f64 = 16.0;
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
    /// Width of the price axis, and whether it may shrink to new data's labels.
    axis_w: f64,
    axis_fresh: bool,
    /// Width of a bold digit in the host's 12 px label font.
    digit_w: f64,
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
    /// Bars of the symbols that formulas read.
    symbols: Symbols,
    patterns: patterns::Patterns,
    /// The last bar is still forming (live data): indicator values on it are drawn as
    /// provisional.
    forming: bool,
    feed: Option<Feed>,
    /// Time of the frame being drawn (host clock, ms).
    now_ms: f64,
    drawings: DrawState,
    /// Linked charts: the time another chart's crosshair is on (UTC seconds).
    linked_time: Option<f64>,
    /// Time of the bar under this chart's own crosshair, for linked charts.
    hover_time: Option<f64>,
    /// Bumped when the user moves this chart's view (not when a linked chart does).
    view_version: u64,
    /// A visible time range to show once the view exists (left, right; UTC seconds).
    pending_view: Option<(f64, f64)>,
    /// Gaps and suspect bars, marked on the chart when on.
    health: health::Health,
    /// Events marked on the chart, by time.
    marks: Vec<Mark>,
    /// Horizontal reference/target lines on the price pane.
    price_lines: Vec<PriceLine>,
    profiles: profiles::Profiles,
    flow: flow::Flow,
    /// An option plan drawn to the right of the last bar.
    plan: Option<plan::PlanOverlay>,
}

/// A live or replayed stream feeding the chart.
struct Feed {
    /// Aggregates streamed trades; None when the host sends bars itself.
    builder: Option<BarBuilder>,
    status: FeedStatus,
    source: String,
    /// What the badge showed last frame (redraw only when it changes).
    badge: String,
    /// Trades received (for the debug overlay).
    ticks: u64,
}

/// The data-state badge, as drawn.
pub(crate) struct Badge {
    pub text: String,
    pub color: &'static str,
    /// The newest bar may be drawn as current.
    pub current: bool,
}

impl Engine {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            input: InputState::default(),
            prev: InputState::default(),
            dirty: true,
            axis_w: AXIS_W,
            axis_fresh: true,
            digit_w: 7.0,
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
            symbols: Symbols::new(),
            patterns: patterns::Patterns::default(),
            forming: false,
            feed: None,
            now_ms: 0.0,
            drawings: DrawState::default(),
            linked_time: None,
            hover_time: None,
            view_version: 0,
            pending_view: None,
            health: health::Health::default(),
            marks: Vec::new(),
            price_lines: Vec::new(),
            profiles: profiles::Profiles::default(),
            flow: flow::Flow::default(),
            plan: None,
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

    /// Close of the last bar (the latest price on a live feed).
    pub fn last_close(&self) -> Option<f64> {
        self.source.bars.close.last().copied()
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.dirty = true;
    }

    /// The up and down colours (`#rrggbb`) of candles and volume, over the theme's own.
    /// Unreadable colours are left as they were.
    pub fn set_bar_colors(&mut self, up: &str, down: &str) {
        self.theme = self.theme.with_bar_colors(up, down);
        self.dirty = true;
    }

    /// Mark these events on the price pane (replacing earlier ones).
    pub fn set_marks(&mut self, mut marks: Vec<Mark>) {
        marks.sort_by_key(|m| m.time);
        self.marks = marks;
        self.dirty = true;
    }

    /// Show these horizontal reference/target lines on the price pane (replacing earlier ones).
    pub fn set_price_lines(&mut self, lines: Vec<PriceLine>) {
        self.price_lines = lines.into_iter().filter(|l| l.price.is_finite()).collect();
        self.dirty = true;
    }

    pub fn set_chart_type(&mut self, t: ChartType) {
        let wants_derived = t == ChartType::HeikinAshi;
        if wants_derived != self.derived.is_some() {
            self.derived = wants_derived.then(|| Series::new(self.source.bars.heikin_ashi()));
            self.upload_bars();
            self.drop_lines();
        }
        self.chart_type = t;
        self.ensure_lines();
        self.dirty = true;
    }

    pub fn set_scale_mode(&mut self, m: ScaleMode) {
        // Hit-testing works in scale units (log prices on a log scale).
        self.drawings.editor.invalidate();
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
    /// volume panes. A study computed from another one on the chart joins its pane.
    fn sync_study_panes(&mut self) {
        for i in 0..self.studies.len() {
            let s = &self.studies[i];
            let host = |h: &&Study| !s.overlay && !h.overlay && h.id != s.id && h.feeds(s);
            self.studies[i].host = self.studies.iter().find(host).map(|h| h.id);
        }
        let ids: Vec<u32> = self
            .studies
            .iter()
            .filter(|s| !s.overlay && s.host.is_none())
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

    /// Show an indicator (`kind` is an id from `speedycharts_ta::catalog`, or `formula`) under
    /// the caller's `id`, replacing what that id showed before. Missing parameters and
    /// colours take their defaults. Values are recomputed only when what it computes changes.
    pub fn set_study(
        &mut self,
        id: u32,
        kind: &str,
        params: &[f64],
        colors: &[String],
        options: &StudyOptions,
    ) -> Result<(), String> {
        let mut next = Study::new(id, kind, params, colors, options, &mut self.symbols)?;
        match self.studies.iter().position(|s| s.id == id) {
            Some(i)
                if self.studies[i].def.id == next.def.id
                    && self.studies[i].def.name == next.def.name
                    && self.studies[i].params == next.params
                    && self.studies[i].same_source(&next) =>
            {
                next.live = self.studies[i].live.take();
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

    /// The bars of another symbol, for the formulas that read it.
    pub fn set_symbol(&mut self, name: &str, bars: Bars) {
        self.symbols.entry(name.to_string()).or_default().set(bars);
        for i in 0..self.studies.len() {
            if self.studies[i].reads(name) {
                self.compute_study(i);
            }
        }
        self.dirty = true;
    }

    /// Newer bars of another symbol: replaces its bars from `tail`'s first time on. Ignored
    /// before [`Engine::set_symbol`].
    pub fn update_symbol(&mut self, name: &str, tail: &Bars) {
        let (Some(&first), Some(o)) = (tail.time.first(), self.symbols.get(name)) else {
            return;
        };
        if o.is_empty() {
            return;
        }
        o.update(tail);
        let from = first - o.slack();
        let bars = &self.source.bars;
        let Some(last) = bars.len().checked_sub(1) else {
            return;
        };
        let from = bars.time.partition_point(|&t| t < from).min(last);
        let ks = self.level_ks();
        for s in self.studies.iter_mut().filter(|s| s.reads(name)) {
            s.update(&self.source.bars, &ks, from, &mut self.renderer);
        }
        self.dirty = true;
    }

    /// Name candlestick patterns on the chart, as JSON ([`patterns::PatternConfig`]).
    pub fn set_patterns(&mut self, json: &str) -> Result<(), String> {
        self.patterns.config = serde_json::from_str(json).map_err(|e| e.to_string())?;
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

    fn upload_bars(&mut self) {
        free_levels(&mut self.bar_chunks, ChunkKind::Bars, &mut self.renderer);
        let series = self.derived.as_ref().unwrap_or(&self.source);
        series.sync_bar_chunks(&mut self.bar_chunks, 0, &mut self.renderer);
    }

    fn drop_lines(&mut self) {
        if let Some(mut l) = self.line_chunks.take() {
            free_levels(&mut l, ChunkKind::Lines, &mut self.renderer);
        }
    }

    fn ensure_lines(&mut self) {
        if self.chart_type.is_line() && self.line_chunks.is_none() {
            let mut chunks = Vec::new();
            self.source
                .sync_line_chunks(&mut chunks, 0, &mut self.renderer);
            self.line_chunks = Some(chunks);
        }
    }

    /// Replace the newest bars: every bar from `tail`'s first time on is replaced by
    /// `tail` (a forming bar edited in place, new bars appended, or a backfilled
    /// stretch). Only the changed tail of the pyramid, the GPU chunks and the
    /// indicators is recomputed. If the newest bar was in view, the view follows.
    pub fn update_bars(&mut self, tail: &Bars) {
        if tail.is_empty() {
            return;
        }
        let reaches_end = self
            .source
            .bars
            .time
            .last()
            .is_none_or(|&t| tail.time[tail.len() - 1] >= t);
        if let Some(builder) = self.feed.as_mut().and_then(|f| f.builder.as_mut())
            && reaches_end
        {
            // Continue from the newest bar the host sent.
            let i = tail.len() - 1;
            builder.seed(speedycharts_feed::Bar {
                time: tail.time[i],
                open: tail.open[i],
                high: tail.high[i],
                low: tail.low[i],
                close: tail.close[i],
                volume: tail.volume[i],
            });
        }
        self.apply_tail(tail);
    }

    fn apply_tail(&mut self, tail: &Bars) {
        let old_n = self.source.bars.len();
        if old_n == 0 {
            let info = self.info.clone();
            return self.set_bars_keep_view(tail.clone(), info, false);
        }
        let following = self.time.right >= old_n as f64 - 1.0;
        let from = self.source.bars.splice_tail(tail);
        self.profiles.changed(from);
        self.patterns.changed(from);
        self.flow.bars_changed(from);
        let n = self.source.bars.len();
        self.source
            .pyramid
            .update_from(&self.source.bars, from, LOD_MIN_GROUPS);
        if let Some(d) = self.derived.as_mut() {
            self.source.bars.heikin_ashi_update(&mut d.bars, from);
            d.pyramid.update_from(&d.bars, from, LOD_MIN_GROUPS);
        }
        let series = self.derived.as_ref().unwrap_or(&self.source);
        series.sync_bar_chunks(&mut self.bar_chunks, from, &mut self.renderer);
        if let Some(l) = self.line_chunks.as_mut() {
            self.source.sync_line_chunks(l, from, &mut self.renderer);
        }
        let ks = self.level_ks();
        for s in &mut self.studies {
            s.update(&self.source.bars, &ks, from, &mut self.renderer);
        }
        if !self.has_volume {
            self.has_volume = self.source.bars.max_volume(from, n) > 0.0;
        }
        if following && self.has_view {
            self.time.right += n as f64 - old_n as f64;
        }
        self.drawings
            .sync_axis(&self.source.bars.time, self.info.utc_offset_secs);
        self.dirty = true;
    }

    /// Apply a drawing command (JSON, see `drawings::Command`).
    pub fn drawing_command(&mut self, json: &str) -> Result<(), String> {
        let c: drawings::Command = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if matches!(c, drawings::Command::Finish) {
            self.with_editor(|e, v| e.finish(v));
        } else {
            self.drawings.command(c)?;
        }
        self.dirty = true;
        Ok(())
    }

    /// Changes whenever the drawing state the host shows changes.
    pub fn drawing_version(&mut self) -> u64 {
        self.drawings.version()
    }

    /// Drawings, selection, tool and history flags as JSON, for the host's UI and
    /// for saving.
    pub fn drawing_state(&self) -> String {
        self.drawings.state_json()
    }

    /// Show a vertical line at `time` (UTC seconds) for a linked chart's crosshair, or
    /// clear it with None.
    pub fn set_linked_time(&mut self, time: Option<f64>) {
        if self.linked_time != time {
            self.linked_time = time;
            self.dirty = true;
        }
    }

    /// Time of the bar under the crosshair, while the pointer is over the plot.
    pub fn hover_time(&self) -> Option<f64> {
        self.hover_time
    }

    /// Structured OHLCV + indicator readout for the bar under the crosshair, as JSON.
    pub fn hover_info_json(&self) -> Option<String> {
        let t = self.hover_time?;
        let b = &self.source.bars;
        if b.is_empty() {
            return None;
        }
        let i = b
            .time
            .partition_point(|&x| (x as f64) <= t)
            .checked_sub(1)?;
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let num = |v: f64| {
            if v.is_finite() {
                format!("{v}")
            } else {
                "null".into()
            }
        };
        let mut studies = Vec::new();
        for s in &self.studies {
            let vals: Vec<String> = s
                .columns()
                .iter()
                .map(|c| c.get(i).copied().map(num).unwrap_or_else(|| "null".into()))
                .collect();
            studies.push(format!(
                r#"{{"title":"{}","values":[{}]}}"#,
                esc(&s.title()),
                vals.join(",")
            ));
        }
        Some(format!(
            r#"{{"time":{},"index":{},"open":{},"high":{},"low":{},"close":{},"volume":{},"studies":[{}]}}"#,
            b.time[i],
            i,
            num(b.open[i]),
            num(b.high[i]),
            num(b.low[i]),
            num(b.close[i]),
            num(b.volume[i]),
            studies.join(","),
        ))
    }

    /// The bar `step` bars from the one containing `time` (from the newest when None), and
    /// what it shows in words: date, prices, volume and indicator values. For keyboard
    /// use and screen readers.
    pub fn describe(&self, time: Option<f64>, step: i64) -> Option<(i64, String)> {
        let b = &self.source.bars;
        let last = b.len().checked_sub(1)?;
        let i = match time {
            Some(t) => b.time.partition_point(|&x| x as f64 <= t).saturating_sub(1),
            None => last,
        };
        let i = (i as i64 + step).clamp(0, last as i64) as usize;
        let (t, off) = (b.time[i], self.info.utc_offset_secs);
        let mut out = speedycharts_model::time::Date::from_unix(t, off).long();
        if self.intraday {
            out += &format!(" {}", speedycharts_model::time::hhmm(t, off));
        }
        let p = |v: f64| speedycharts_model::format::price(v, 2);
        out += &format!(
            ": open {}, high {}, low {}, close {}",
            p(b.open[i]),
            p(b.high[i]),
            p(b.low[i]),
            p(b.close[i])
        );
        if i > 0 && b.close[i - 1] > 0.0 {
            let ch = (b.close[i] / b.close[i - 1] - 1.0) * 100.0;
            let way = if ch < 0.0 { "down" } else { "up" };
            out += &format!(", {way} {:.2}%", ch.abs());
        }
        if self.has_volume {
            out += &format!(
                ", volume {}",
                speedycharts_model::format::volume(b.volume[i])
            );
        }
        for s in &self.studies {
            let v: Vec<String> = s
                .columns()
                .iter()
                .filter_map(|c| c.get(i).filter(|v| v.is_finite()))
                .map(|&v| p(v))
                .collect();
            if !v.is_empty() {
                out += &format!("; {} {}", s.title(), v.join(", "));
            }
        }
        let names = self.patterns.at(&self.source.bars, i);
        if !names.is_empty() {
            out += &format!("; patterns {}", names.join(", "));
        }
        Some((t, out))
    }

    /// Draw the next frame even if nothing changed (to capture it).
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Bar positions of UTC times on the chart's axis, fractional between bars and
    /// running on past the last one. A time that is not finite means the last bar.
    pub fn indices_of(&self, times: &[f64]) -> Vec<f64> {
        let bars = &self.source.bars.time;
        times
            .iter()
            .map(|&t| {
                if t.is_finite() {
                    self.drawings.axis.index_of(bars, t)
                } else {
                    bars.len() as f64 - 1.0
                }
            })
            .collect()
    }

    /// UTC times of bar positions: the inverse of `indices_of`.
    pub fn times_at(&self, indices: &[f64]) -> Vec<f64> {
        let bars = &self.source.bars.time;
        indices
            .iter()
            .map(|&i| self.drawings.axis.time_at(bars, i))
            .collect()
    }

    /// Draw an option plan (JSON of `PlanOverlay`), or none.
    pub fn set_plan(&mut self, json: Option<&str>) -> Result<(), String> {
        self.plan = json.map(plan::PlanOverlay::parse).transpose()?;
        self.dirty = true;
        Ok(())
    }

    /// Order-flow charts, as JSON (`FlowConfig`).
    pub fn set_flow(&mut self, json: &str) -> Result<(), String> {
        let c = serde_json::from_str(json).map_err(|e| format!("order flow: {e}"))?;
        self.flow.set_config(c);
        self.sync_flow_studies();
        self.dirty = true;
        Ok(())
    }

    /// Build the bars from the trades by a rule ("trades:500", "volume:100", "range:50",
    /// "delta:20", "imbalance:200") instead of the clock; None: bars come as usual.
    /// Call after `set_bars` with an empty series.
    pub fn set_flow_rule(&mut self, rule: Option<&str>) -> Result<(), String> {
        let rule = rule
            .map(|r| FlowRule::parse(r).ok_or_else(|| format!("bad bar rule '{r}'")))
            .transpose()?;
        self.flow.set_rule(rule);
        Ok(())
    }

    /// Trades with their side, oldest first; older ones than before are a backfill.
    /// They do not change the bars (unless a rule builds those).
    pub fn push_flow(&mut self, trades: impl IntoIterator<Item = Trade>, estimated: bool) {
        self.flow.estimated |= estimated;
        self.flow.push(trades);
        self.dirty |= self.flow.wanted();
    }

    /// Snapshots of a source that does not send every trade: sides are estimated.
    pub fn push_flow_snapshot(&mut self, s: Snapshot) {
        self.flow.push_snapshot(s);
        self.dirty |= self.flow.wanted();
    }

    pub fn push_depth(&mut self, d: Depth) {
        self.flow.push_depth(d);
        self.dirty |= self.flow.wanted();
    }

    /// Spans (ms) in which nothing was recorded, marked on the chart.
    pub fn set_flow_gaps(&mut self, gaps: Vec<(i64, i64)>) {
        self.flow.gaps = gaps;
        self.dirty = true;
    }

    pub fn flow_stats(&self) -> FlowStats {
        self.flow.stats()
    }

    /// One pane per value asked for.
    fn sync_flow_studies(&mut self) {
        use flow::*;
        let c = &self.flow.config;
        let note = if self.flow.estimated {
            " (estimated)"
        } else {
            ""
        };
        let want: [(u32, Option<&'static speedycharts_ta::Def>, bool); 3] = [
            (
                CVD_ID,
                match c.cvd {
                    CvdMode::Off => None,
                    CvdMode::Line => Some(&CVD),
                    CvdMode::Candles => Some(&CVD_CANDLES),
                },
                c.cvd == CvdMode::Line,
            ),
            (DELTA_ID, c.delta.then_some(&DELTA), true),
            (SPREAD_ID, c.spread.then_some(&SPREAD), true),
        ];
        for (id, def, drawn) in want {
            let have = self.studies.iter().position(|s| s.id == id);
            match (def, have) {
                (Some(d), Some(i))
                    if self.studies[i].def.id == d.id && self.studies[i].note == note => {}
                (def, have) => {
                    if let Some(i) = have {
                        let mut s = self.studies.remove(i);
                        s.release(&mut self.renderer);
                    }
                    if let Some(d) = def {
                        self.studies.push(Study::given(id, d, note, drawn));
                        self.flow.dirty = Some(0);
                    }
                }
            }
        }
        self.sync_study_panes();
    }

    /// Count new trades into the bars and bring the order-flow panes up to date.
    fn sync_flow(&mut self) {
        if !self.flow.wanted() {
            return;
        }
        if let Some(tail) = self.flow.build_bars() {
            self.apply_tail(&tail);
        }
        let estimated = self.flow.estimated;
        self.flow.apply(&self.source.bars);
        if self
            .studies
            .iter()
            .any(|s| s.given.is_some() && s.note.is_empty() == estimated)
        {
            self.sync_flow_studies();
        }
        let Some(from) = self.flow.dirty.take() else {
            return;
        };
        let ks = self.level_ks();
        let (bars, offset) = (&self.source.bars, self.info.utc_offset_secs);
        for s in &mut self.studies {
            if let Some(cols) = s.given.as_mut() {
                let from = from.min(cols.first().map_or(0, Vec::len));
                self.flow.fill(s.id, cols, bars, offset, from);
                if !bars.is_empty() {
                    s.sync_chunks(bars.len(), &ks, from, &mut self.renderer);
                }
            }
        }
        self.dirty = true;
    }

    /// Volume profiles and Market Profile, as JSON (`ProfileConfig`).
    pub fn set_profiles(&mut self, json: &str) -> Result<(), String> {
        let c = serde_json::from_str(json).map_err(|e| format!("profiles: {e}"))?;
        self.profiles.set_config(c);
        self.dirty = true;
        Ok(())
    }

    /// Finer bars of the same instrument for the profiles (1-minute bars under a daily
    /// chart); None: the chart's own. A new series clears them.
    pub fn set_profile_bars(&mut self, bars: Option<Bars>) {
        self.profiles.set_fine(bars);
        self.dirty = true;
    }

    /// Mark gaps and suspect bars on the chart.
    pub fn set_data_health(&mut self, on: bool) {
        if self.health.on != on {
            self.health.on = on;
            self.dirty = true;
        }
    }

    /// (gaps, suspect bars) in the loaded series; computed while the marks are on.
    pub fn data_health_counts(&self) -> (usize, usize) {
        self.health.counts()
    }

    /// Changes when the user pans or zooms this chart.
    pub fn view_version(&self) -> u64 {
        self.view_version
    }

    /// The times at the left and right edges of the plot (UTC seconds; beyond the
    /// last bar, projected from the exchange calendar).
    pub fn view_times(&self) -> Option<(f64, f64)> {
        let times = &self.source.bars.time;
        if times.is_empty() || !self.has_view {
            return None;
        }
        let axis = &self.drawings.axis;
        Some((
            axis.time_at(times, self.time.index_at(0.0)),
            axis.time_at(times, self.time.right),
        ))
    }

    /// Show the time range from `left` to `right` (UTC seconds), e.g. to match a
    /// linked chart. Applied when the chart has data and a size.
    pub fn set_view_times(&mut self, left: f64, right: f64) {
        if !(left.is_finite() && right.is_finite() && right > left) {
            return;
        }
        self.pending_view = Some((left, right));
        self.apply_pending_view();
        self.dirty = true;
    }

    fn apply_pending_view(&mut self) -> bool {
        let n = self.bar_count();
        if !self.has_view || n == 0 {
            return false;
        }
        let Some((left, right)) = self.pending_view.take() else {
            return false;
        };
        let times = &self.source.bars.time;
        let axis = &self.drawings.axis;
        let (i0, i1) = (axis.index_of(times, left), axis.index_of(times, right));
        if i1 - i0 > 1e-9 {
            self.time.spacing = (self.time.width / (i1 - i0)).clamp(
                self.time.min_spacing(n),
                speedycharts_model::scale::MAX_SPACING,
            );
            self.time.right = i1;
            self.time.clamp(n);
            self.kinetic.active = false;
        }
        true
    }

    /// The main price pane: top and height (CSS px).
    fn main_pane(&self) -> Option<(f64, f64)> {
        let i = self.panes.iter().position(|p| p.kind == PaneKind::Price)?;
        let (top, h) = self.pane_rects()[i];
        (h > 0.0).then_some((top, h))
    }

    /// Run `f` with the drawing editor and the main pane's view, if there is one.
    fn with_editor<R>(
        &mut self,
        f: impl FnOnce(&mut speedycharts_draw::Editor, &ChartView<'_>) -> R,
    ) -> Option<R> {
        let (top, h) = self.main_pane()?;
        let price = self.drawings.scale?;
        if self.source.bars.is_empty() {
            return None;
        }
        let (pw, _) = self.plot_size();
        let drawn = self.derived.as_ref().unwrap_or(&self.source);
        let view = ChartView {
            times: &self.source.bars.time,
            bars: &drawn.bars,
            raw: &self.source.bars,
            axis: &self.drawings.axis,
            time: self.time,
            price,
            top,
            w: pw,
            h,
            decimals: self.drawings.decimals,
        };
        Some(f(&mut self.drawings.editor, &view))
    }

    fn build_drawings(&mut self) {
        let dpr = self.input.dpr() as f64;
        let bg = self.theme.bg.map(|c| c as f32);
        let main = self.main_pane().filter(|_| !self.source.bars.is_empty());
        let (pw, _) = self.plot_size();
        // The view borrows the axis while the drawing state is built: lend it out.
        let axis = std::mem::take(&mut self.drawings.axis);
        let drawn = self.derived.as_ref().unwrap_or(&self.source);
        let view = match (main, self.drawings.scale) {
            (Some((top, h)), Some(price)) => Some(ChartView {
                times: &self.source.bars.time,
                bars: &drawn.bars,
                raw: &self.source.bars,
                axis: &axis,
                time: self.time,
                price,
                top,
                w: pw,
                h,
                decimals: self.drawings.decimals,
            }),
            _ => None,
        };
        let labels = &mut self.labels;
        self.drawings.build(
            view.as_ref(),
            dpr,
            bg,
            |x, y, text, align, color, background, f| {
                labels.push(Label {
                    x: x as f32,
                    y: y as f32,
                    text,
                    align: match align {
                        speedycharts_draw::Align::Left => Align::Left,
                        speedycharts_draw::Align::Center => Align::Center,
                        speedycharts_draw::Align::Right => Align::Right,
                    },
                    color: Cow::Owned(color),
                    background: background.map(Cow::Owned),
                    bold: f.bold,
                    font: f.size as u16 * 4 + if f.italic { 2 } else { 0 },
                })
            },
        );
        if let (Some((top, h)), Some(price)) = (main, self.drawings.scale) {
            let n = self.source.bars.len();
            let (from, to) = self.time.visible(n);
            self.flow.bubbles(
                &profiles::ProfileFrame {
                    source: &self.source.bars,
                    time: self.time,
                    from,
                    to,
                    price,
                    top,
                    height: h,
                    width: pw,
                    dpr,
                    offset: 0,
                    decimals: 2,
                    text: "",
                },
                &mut self.drawings.segs,
            );
        }
        self.drawings.axis = axis;
    }

    /// Start a live or replayed stream. With an `interval`, trades sent with
    /// [`Engine::push_ticks`] are aggregated into bars of that interval (continuing
    /// from the newest bar); without, the host sends bars with [`Engine::update_bars`].
    /// The stream counts as stale after `stale_after_ms` without a message.
    pub fn start_feed(
        &mut self,
        kind: FeedKind,
        source: &str,
        interval: Option<(Interval, Session, bool)>,
        stale_after_ms: f64,
        now_ms: f64,
    ) {
        let builder = interval.map(|(iv, session, fill)| {
            let mut b = BarBuilder::new(iv, session, fill);
            let bars = &self.source.bars;
            if let Some(i) = bars.len().checked_sub(1) {
                b.seed(speedycharts_feed::Bar {
                    time: bars.time[i],
                    open: bars.open[i],
                    high: bars.high[i],
                    low: bars.low[i],
                    close: bars.close[i],
                    volume: bars.volume[i],
                });
            }
            b
        });
        self.feed = Some(Feed {
            builder,
            status: FeedStatus {
                kind,
                connected: false,
                last_message_ms: now_ms,
                stale_after_ms,
            },
            source: source.to_string(),
            badge: String::new(),
            ticks: 0,
        });
        self.forming = true;
        self.dirty = true;
    }

    /// Stop showing a stream (the chart becomes a plain historical chart).
    pub fn stop_feed(&mut self) {
        self.feed = None;
        self.forming = false;
        self.dirty = true;
    }

    /// The stream connected or dropped. A connect counts as a message.
    pub fn set_feed_connected(&mut self, connected: bool, now_ms: f64) {
        if let Some(f) = self.feed.as_mut() {
            f.status.connected = connected;
            if !connected {
                self.flow.break_off();
            }
            if connected {
                f.status.last_message_ms = now_ms;
            }
        }
    }

    /// A message (trades or a heartbeat) arrived: the stream is alive.
    pub fn feed_heartbeat(&mut self, now_ms: f64) {
        if let Some(f) = self.feed.as_mut() {
            f.status.last_message_ms = now_ms;
        }
    }

    /// Trades from the stream, oldest first. They are aggregated right away (O(1)
    /// each) and drawn once at the next frame, however many arrive.
    pub fn push_ticks(&mut self, ticks: &[Tick], now_ms: f64) {
        let Some(f) = self.feed.as_mut() else {
            return;
        };
        f.status.last_message_ms = now_ms;
        f.ticks += ticks.len() as u64;
        if let Some(b) = f.builder.as_mut() {
            for t in ticks {
                b.push(t);
            }
        }
    }

    /// Trades received since the feed started.
    pub fn feed_ticks(&self) -> u64 {
        self.feed.as_ref().map_or(0, |f| f.ticks)
    }

    /// Bars the builder produced since the last frame, applied as one update.
    fn drain_feed(&mut self) {
        let Some(updates) = self
            .feed
            .as_mut()
            .and_then(|f| f.builder.as_mut())
            .map(BarBuilder::take)
        else {
            return;
        };
        if updates.is_empty() {
            return;
        }
        let mut tail = Bars::default();
        for b in updates.closed.iter().chain(updates.forming.iter()) {
            tail.push(b.time, b.open, b.high, b.low, b.close, b.volume);
        }
        // A forming bar that did not change this frame is still the newest bar: keep it.
        if updates.forming.is_none()
            && let Some(f) = self
                .feed
                .as_ref()
                .and_then(|f| f.builder.as_ref())
                .and_then(BarBuilder::forming)
            && tail.time.last().is_some_and(|&t| t < f.time)
        {
            tail.push(f.time, f.open, f.high, f.low, f.close, f.volume);
        }
        self.apply_tail(&tail);
    }

    /// The badge for the current data state, if a stream is attached.
    pub(crate) fn badge(&self, now_ms: f64) -> Option<Badge> {
        let f = self.feed.as_ref()?;
        let state = f.status.state(now_ms);
        let age = ((now_ms - f.status.last_message_ms) / 1000.0).max(0.0);
        let (color, extra) = match state {
            DataState::Live => ("#22b07d", String::new()),
            DataState::Delayed => ("#f5a623", String::new()),
            DataState::Replay => ("#0891b2", String::new()),
            DataState::Stale => ("#ec5a72", format!(" · no data for {}", age_text(age))),
            DataState::Disconnected => ("#ec5a72", format!(" · last data {} ago", age_text(age))),
        };
        Some(Badge {
            text: format!("● {} · {}{extra}", state.label(), f.source),
            color,
            current: state.is_current(),
        })
    }

    /// Replace the series. Builds the LOD pyramid, uploads every level to the GPU once
    /// in chunks, and resets the view.
    pub fn set_bars(&mut self, bars: Bars, info: SeriesInfo) {
        // A new series ends any stream that fed the old one.
        self.feed = None;
        self.forming = false;
        self.profiles.set_fine(None);
        self.flow.reset();
        self.flow.dirty = Some(0);
        self.set_bars_keep_view(bars, info, true);
    }

    fn set_bars_keep_view(&mut self, bars: Bars, info: SeriesInfo, reset_view: bool) {
        self.profiles.reset();
        self.patterns.changed(0);
        self.flow.bars_changed(0);
        self.has_volume = bars.max_volume(0, bars.len()) > 0.0;
        self.intraday = scale::is_intraday(&bars.time);
        self.source = Series::new(bars);
        self.derived = (self.chart_type == ChartType::HeikinAshi)
            .then(|| Series::new(self.source.bars.heikin_ashi()));
        self.drop_lines();
        self.upload_bars();
        self.ensure_lines();
        for i in 0..self.studies.len() {
            self.compute_study(i);
        }
        self.info = info;
        self.drawings
            .sync_axis(&self.source.bars.time, self.info.utc_offset_secs);
        self.dirty = true;
        if !reset_view {
            return;
        }
        self.has_view = false;
        self.axis_fresh = true;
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

    /// How wide the host draws a bold digit at 12 px, to size the price axis by.
    pub fn set_digit_width(&mut self, w: f64) {
        if w.is_finite() && (4.0..=16.0).contains(&w) {
            self.digit_w = w;
            self.axis_fresh = true;
            self.dirty = true;
        }
    }

    /// Make the price axis as wide as its labels need. True if its width changed.
    fn fit_axis(&mut self) -> bool {
        if self.source.bars.is_empty() || self.input.css_width <= 0.0 {
            return false;
        }
        let (pw, _) = self.plot_size();
        let need = self
            .labels
            .iter()
            .filter(|l| l.align == Align::Left && l.x as f64 >= pw - 0.5)
            .map(|l| {
                let boxed = if l.background.is_some() { 10.0 } else { 0.0 };
                l.x as f64 - pw + boxed + text_width(l, self.digit_w)
            })
            .fold(0.0, f64::max);
        // Not more than a third of a small chart, unless it was that wide anyway.
        let most = (self.input.css_width as f64 / 3.0).max(AXIS_W);
        let need = (need + 5.0).ceil().clamp(AXIS_MIN_W, most);
        let shrink =
            self.axis_fresh || (!self.input.pointer_inside && need + AXIS_SLACK <= self.axis_w);
        let fresh = std::mem::take(&mut self.axis_fresh);
        if need == self.axis_w || (need < self.axis_w && !shrink) {
            return false;
        }
        self.axis_w = need;
        let (now, _) = self.plot_size();
        // New data keeps the range it was opened with; later the bars keep their size.
        if fresh {
            self.time.spacing *= now / pw;
        }
        self.time.set_width(now);
        true
    }

    fn plot_size(&self) -> (f64, f64) {
        (
            (self.input.css_width as f64 - self.axis_w).max(1.0),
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
            // A linked chart's range, if one was asked for before the view existed.
            self.apply_pending_view();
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

        // Drawings: the editor sees presses, moves and releases on the main pane.
        let main = self.main_pane();
        let local = |y: f64| main.map_or(y, |(top, _)| y - top);
        let in_main =
            |x: f64, y: f64| main.is_some_and(|(top, h)| x < pw && y >= top && y < top + h);
        let rev = self.drawings.editor.revision;
        let count = self.drawings.editor.doc.drawings.len();
        if inp.presses != prev.presses && self.press == Press::Plot {
            let (sx, sy) = (inp.press_x as f64, inp.press_y as f64);
            if in_main(sx, sy)
                && self.with_editor(|e, v| e.pointer_down(v, Some(v), [sx, local(sy)]))
                    == Some(true)
            {
                self.press = Press::Drawing;
            } else if self.drawings.editor.busy() {
                // A press off the main pane ends a drawing being placed.
                self.drawings.editor.cancel();
            }
        }
        let moved = inp.pointer_x != prev.pointer_x || inp.pointer_y != prev.pointer_y;
        let panning = pressed
            && matches!(
                self.press,
                Press::Plot | Press::Axis(_) | Press::Separator(_)
            );
        if moved && !panning {
            if in_main(px, py) || self.press == Press::Drawing || self.drawings.editor.busy() {
                self.with_editor(|e, v| e.pointer_move(v, Some(v), [px, local(py)]));
            } else {
                self.drawings.editor.hover = None;
            }
        }
        // The press stays Drawing until the pan step below has seen it, so a quick
        // drag (pressed and released within one frame) never pans the chart.
        if self.press == Press::Drawing && !pressed {
            self.with_editor(|e, v| e.pointer_up(v, Some(v), [px, local(py)]));
        }
        // A text drawing just placed: ask the host for its text.
        let e = &self.drawings.editor;
        if e.revision != rev
            && e.doc.drawings.len() > count
            && e.selected
                .and_then(|id| e.doc.drawing(id))
                .is_some_and(|d| d.kind.info().caps & speedycharts_draw::registry::cap::ASK != 0)
        {
            self.drawings.text_request += 1;
        }
        let editor_cursor = self.drawings.editor.cursor();

        self.cursor = match self.press {
            Press::Axis(_) if pressed => "ns-resize",
            Press::Separator(_) if pressed => "row-resize",
            Press::Plot if pressed => "grabbing",
            _ if editor_cursor.is_some() && (in_main(px, py) || self.press == Press::Drawing) => {
                editor_cursor.unwrap_or("default")
            }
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
        let (dx, dy) = if self.press == Press::Drawing {
            (0.0, 0.0)
        } else {
            (dx, dy)
        };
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
            Press::Drawing => {}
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
        if (!pressed && !was_pressed && dx == 0.0 && dy == 0.0)
            || (self.press == Press::Drawing && !pressed)
        {
            self.press = Press::None;
        }

        let mut double = inp.double_clicks != prev.double_clicks;
        if double && in_main(px, py) {
            // Finishes a path, or opens a text drawing's text; either way the view stays.
            if self.drawings.editor.busy() {
                self.with_editor(|e, v| e.finish(v));
                double = false;
            } else if let Some(hit) = self.with_editor(|e, v| e.hit(v, [px, local(py)])).flatten() {
                let e = &mut self.drawings.editor;
                e.selected = Some(hit.id);
                if e.doc.drawing(hit.id).is_some_and(|d| d.kind.has_text()) {
                    self.drawings.text_request += 1;
                }
                double = false;
            }
        }
        if double {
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
        self.now_ms = now_ms;
        self.drain_feed();
        self.sync_flow();
        // The badge's state and age change with time alone: redraw when its text does.
        if let Some(text) = self.badge(now_ms).map(|b| b.text)
            && let Some(f) = self.feed.as_mut()
            && f.badge != text
        {
            f.badge = text;
            self.dirty = true;
        }
        if !self.dirty {
            self.last_frame_ms = now_ms;
            return Ok(FrameOutcome::Idle);
        }
        let (had_view, before) = (self.has_view, (self.time.right, self.time.spacing));
        self.apply_input(now_ms);
        if had_view && before != (self.time.right, self.time.spacing) {
            self.view_version += 1;
        }

        let (w, h) = self.input.physical_size();
        self.renderer.resize(w, h);
        let mut canvas = self.layout();
        self.build_drawings();
        if self.fit_axis() {
            canvas = self.layout();
            self.build_drawings();
        }
        let frame = ChartFrame {
            clear: self.theme.bg,
            canvas,
            draws: &self.draws,
            back: &self.back,
            front: &self.front,
            shapes: Shapes {
                tris: &self.drawings.tris,
                segs: &self.drawings.segs,
                clip: self.drawings.clip,
            },
        };
        self.renderer.render(&frame)?;
        self.dirty = false;
        Ok(FrameOutcome::Rendered)
    }
}

/// About how wide a label is drawn, given the width of a bold 12 px digit.
fn text_width(l: &Label, digit: f64) -> f64 {
    let size = match l.font >> 2 {
        0 => 1.0,
        px => px as f64 / 12.0,
    };
    let chars = l.text.chars().map(|c| match c {
        ',' | '.' | ':' | ' ' | '\'' | 'i' | 'l' => 0.5,
        '%' | 'M' | 'W' | 'm' | 'w' => 1.55,
        '+' | '−' | '×' => 1.25,
        c if c.is_ascii_uppercase() => 1.25,
        _ => 1.0,
    });
    chars.sum::<f64>() * digit * size
}

/// "4 s", "3 min", "2 h".
fn age_text(secs: f64) -> String {
    if secs < 90.0 {
        format!("{:.0} s", secs.floor())
    } else if secs < 5400.0 {
        format!("{:.0} min", (secs / 60.0).floor())
    } else {
        format!("{:.0} h", (secs / 3600.0).floor())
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
    fn labels_are_measured_by_their_digits() {
        let label = |text: &str, font| Label {
            x: 0.0,
            y: 0.0,
            text: text.into(),
            align: Align::Left,
            color: "#fff".into(),
            background: None,
            bold: true,
            font,
        };
        assert_eq!(text_width(&label("392.21", 0), 7.0), 38.5);
        assert_eq!(text_width(&label("1,230.40", 0), 7.0), 49.0);
        assert_eq!(text_width(&label("392.21", 24 << 2), 7.0), 77.0);
    }

    #[test]
    fn line_types() {
        assert!(ChartType::Area.is_line());
        assert!(!ChartType::HeikinAshi.is_line());
        assert_eq!(ChartType::HeikinAshi.bar_style(), BarStyle::Candles);
    }
}
