//! SpeedyCharts engine.
//!
//! The engine never talks to the browser or OS directly. A host (a Web Worker, the
//! main thread, or a native window) owns the frame loop and the surface, feeds input
//! in, and calls [`Engine::frame`] once per display refresh. The engine decides
//! whether anything needs drawing; when nothing changed it does no GPU work.
//!
//! M1: one price pane (candles, hollow candles or OHLC bars) with volume; pan by drag
//! with momentum, wheel and keyboard; zoom anchored at the pointer; price-axis drag to
//! stretch the price scale; double-click reset; auto-fitted price scale; grid,
//! crosshair, axis labels, legend; dark and light themes. Bars are stored in chunks and
//! a level-of-detail pyramid, so a million bars cost the same per frame as a hundred.
//! Text is returned as [`Label`]s for the host's 2D layer.

use speedycharts_model::{Bars, PriceScale, Pyramid, TimeScale, format, scale, time::Date};
use speedycharts_render::{BarDraw, BarInstance, ChartFrame, Rect, ViewUniform};
pub use speedycharts_render::{BarStyle, RenderError, Renderer, RendererInfo};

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
}

/// A text label for the host's 2D text layer, in CSS pixels (y is the vertical centre).
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub align: Align,
    pub color: &'static str,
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

/// Colours for one look. GPU colours are linear RGBA; text colours are CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub bg: [f64; 4],
    pub grid: [f32; 4],
    pub grid_major: [f32; 4],
    pub border: [f32; 4],
    pub crosshair: [f32; 4],
    pub up: [f32; 4],
    pub down: [f32; 4],
    pub vol_up: [f32; 4],
    pub vol_down: [f32; 4],
    pub text: &'static str,
    pub text_strong: &'static str,
    pub up_css: &'static str,
    pub down_css: &'static str,
    pub tag_bg: &'static str,
    pub tag_text: &'static str,
}

const UP: [f32; 4] = [0.149, 0.651, 0.604, 1.0];
const DOWN: [f32; 4] = [0.937, 0.325, 0.314, 1.0];

impl Theme {
    pub const DARK: Theme = Theme {
        bg: [0.067, 0.075, 0.094, 1.0],
        grid: [0.13, 0.145, 0.18, 1.0],
        grid_major: [0.17, 0.19, 0.235, 1.0],
        border: [0.2, 0.22, 0.27, 1.0],
        crosshair: [0.45, 0.48, 0.56, 0.9],
        up: UP,
        down: DOWN,
        vol_up: [UP[0], UP[1], UP[2], 0.35],
        vol_down: [DOWN[0], DOWN[1], DOWN[2], 0.35],
        text: "#8a91a0",
        text_strong: "#d8dce4",
        up_css: "#26a69a",
        down_css: "#ef5350",
        tag_bg: "#3a4050",
        tag_text: "#ffffff",
    };

    pub const LIGHT: Theme = Theme {
        bg: [1.0, 1.0, 1.0, 1.0],
        grid: [0.93, 0.94, 0.95, 1.0],
        grid_major: [0.85, 0.87, 0.9, 1.0],
        border: [0.8, 0.82, 0.86, 1.0],
        crosshair: [0.45, 0.48, 0.55, 0.85],
        up: [0.03, 0.56, 0.5, 1.0],
        down: [0.89, 0.22, 0.21, 1.0],
        vol_up: [0.03, 0.56, 0.5, 0.3],
        vol_down: [0.89, 0.22, 0.21, 0.3],
        text: "#5f6673",
        text_strong: "#1d2230",
        up_css: "#08897f",
        down_css: "#d63a36",
        tag_bg: "#4a5060",
        tag_text: "#ffffff",
    };
}

/// Layout constants in CSS pixels.
const AXIS_W: f64 = 84.0;
const AXIS_H: f64 = 28.0;
const LEGEND_H: f64 = 44.0;
const PRICE_BOTTOM: f64 = 0.80; // fraction of plot height
const VOLUME_TOP: f64 = 0.83;
const DEFAULT_BARS: f64 = 260.0;
/// Bars per GPU chunk.
const CHUNK: usize = 1 << 16;
/// Draw the pyramid level whose groups are at least this many CSS pixels wide.
const LOD_MIN_PX: f64 = 2.5;
/// Stop building the pyramid once a level has this few groups.
const LOD_MIN_GROUPS: usize = 256;

/// One GPU chunk of one pyramid level.
#[derive(Clone, Copy, Debug)]
struct Chunk {
    id: u32,
    /// First group (of its level) in this chunk.
    first: usize,
    len: usize,
    /// Bar index subtracted from positions in this chunk.
    base: f64,
    /// Price subtracted from prices in this chunk.
    origin: f64,
}

/// Momentum after a drag is released.
#[derive(Clone, Copy, Debug, Default)]
struct Kinetic {
    /// Pixels per millisecond.
    velocity: f64,
    active: bool,
    last_drag_ms: f64,
}

pub struct Engine {
    renderer: Renderer,
    input: InputState,
    prev: InputState,
    dirty: bool,
    /// Render every frame (for frame-pacing measurement) instead of only on change.
    continuous: bool,
    bars: Bars,
    pyramid: Pyramid,
    /// Chunks of each level; index 0 is the raw series.
    chunks: Vec<Vec<Chunk>>,
    draws: Vec<BarDraw>,
    info: SeriesInfo,
    /// False for series without volume (e.g. indices): no volume pane or legend entry.
    has_volume: bool,
    time: TimeScale,
    has_view: bool,
    /// Price-axis stretch: 1 = fitted to the visible bars, > 1 = compressed.
    price_zoom: f64,
    /// Whether the current press started on the price axis.
    press_on_axis: bool,
    kinetic: Kinetic,
    last_frame_ms: f64,
    style: BarStyle,
    theme: Theme,
    labels: Vec<Label>,
    back: Vec<Rect>,
    front: Vec<Rect>,
}

impl Engine {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            input: InputState::default(),
            prev: InputState::default(),
            dirty: true,
            continuous: false,
            bars: Bars::default(),
            pyramid: Pyramid::default(),
            chunks: Vec::new(),
            draws: Vec::new(),
            info: SeriesInfo::default(),
            has_volume: false,
            time: TimeScale {
                right: 0.0,
                spacing: 6.0,
                width: 1.0,
            },
            has_view: false,
            price_zoom: 1.0,
            press_on_axis: false,
            kinetic: Kinetic::default(),
            last_frame_ms: 0.0,
            style: BarStyle::Candles,
            theme: Theme::DARK,
            labels: Vec::new(),
            back: Vec::new(),
            front: Vec::new(),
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

    pub fn bar_count(&self) -> usize {
        self.bars.len()
    }

    pub fn set_style(&mut self, style: BarStyle) {
        self.style = style;
        self.dirty = true;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.dirty = true;
    }

    /// Replace the series. Builds the LOD pyramid, uploads every level to the GPU once
    /// in chunks, and resets the view.
    pub fn set_bars(&mut self, bars: Bars, info: SeriesInfo) {
        let n = bars.len();
        self.pyramid = Pyramid::build(&bars, LOD_MIN_GROUPS);
        let mut uploads: Vec<Vec<BarInstance>> = Vec::new();
        self.chunks.clear();
        let levels = 1 + self.pyramid.levels.len();
        for level in 0..levels {
            let (k, o, h, l, c, v) = match level {
                0 => (
                    1,
                    &bars.open,
                    &bars.high,
                    &bars.low,
                    &bars.close,
                    &bars.volume,
                ),
                j => {
                    let lv = &self.pyramid.levels[j - 1];
                    (lv.k, &lv.open, &lv.high, &lv.low, &lv.close, &lv.volume)
                }
            };
            let groups = o.len();
            let mut list = Vec::new();
            for first in (0..groups).step_by(CHUNK) {
                let end = (first + CHUNK).min(groups);
                let base = (first * k) as f64;
                let origin = c[end - 1];
                let center = |g: usize| {
                    let start = g * k;
                    let stop = ((g + 1) * k).min(n);
                    (start + stop - 1) as f64 * 0.5
                };
                uploads.push(
                    (first..end)
                        .map(|g| BarInstance {
                            index: (center(g) - base) as f32,
                            open: (o[g] - origin) as f32,
                            high: (h[g] - origin) as f32,
                            low: (l[g] - origin) as f32,
                            close: (c[g] - origin) as f32,
                            volume: v[g] as f32,
                        })
                        .collect(),
                );
                list.push(Chunk {
                    id: (uploads.len() - 1) as u32,
                    first,
                    len: end - first,
                    base,
                    origin,
                });
            }
            self.chunks.push(list);
        }
        self.renderer.set_chunks(&uploads);
        self.has_volume = bars.max_volume(0, n) > 0.0;
        self.bars = bars;
        self.info = info;
        self.has_view = false;
        self.price_zoom = 1.0;
        self.kinetic = Kinetic::default();
        self.dirty = true;
    }

    /// Price range and highest volume over groups `[gf, gt)` of a pyramid level.
    fn level_range(&self, level: usize, gf: usize, gt: usize) -> (Option<(f64, f64)>, f64) {
        if level == 0 {
            let vol = if self.has_volume {
                self.bars.max_volume(gf, gt)
            } else {
                0.0
            };
            return (self.bars.price_range(gf, gt), vol);
        }
        let lv = &self.pyramid.levels[level - 1];
        let gt = gt.min(lv.len());
        let (mut lo, mut hi, mut vol) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        for g in gf.min(gt)..gt {
            if lv.low[g].is_finite() {
                lo = lo.min(lv.low[g]);
            }
            if lv.high[g].is_finite() {
                hi = hi.max(lv.high[g]);
            }
            if lv.volume[g].is_finite() {
                vol = vol.max(lv.volume[g]);
            }
        }
        if !self.has_volume {
            vol = 0.0;
        }
        ((lo <= hi).then_some((lo, hi)), vol)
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

    /// Zoom anchor: the right edge while the latest bar is on screen (so it stays put),
    /// otherwise `preferred`.
    fn zoom_anchor(&self, preferred: f64) -> f64 {
        let n = self.bars.len();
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
        let n = self.bars.len();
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
        if n == 0 {
            return;
        }
        let (px, py) = (inp.pointer_x as f64, inp.pointer_y as f64);
        let in_plot = inp.pointer_inside && px < pw && py < ph;
        let on_axis = inp.pointer_inside && px >= pw && py < ph;
        let pressed = inp.buttons & 1 != 0;
        let was_pressed = prev.buttons & 1 != 0;
        if pressed && !was_pressed {
            self.press_on_axis = on_axis;
            self.kinetic.active = false;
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
        if self.press_on_axis {
            if dy != 0.0 {
                // Drag down compresses the price scale, drag up stretches it.
                self.price_zoom = (self.price_zoom * (dy * 0.004).exp()).clamp(0.02, 50.0);
            }
        } else if dx != 0.0 {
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

        let released = !pressed && (was_pressed || dx != 0.0);
        if released && !self.press_on_axis {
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
            self.press_on_axis = false;
        }

        if inp.double_clicks != prev.double_clicks {
            self.price_zoom = 1.0;
            if !on_axis {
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
        let (canvas, show_volume) = self.layout();
        let frame = ChartFrame {
            clear: self.theme.bg,
            plot: self.plot_px(),
            canvas,
            draws: &self.draws,
            show_volume,
            back: &self.back,
            front: &self.front,
        };
        self.renderer.render(&frame)?;
        self.dirty = false;
        Ok(FrameOutcome::Rendered)
    }

    fn plot_px(&self) -> [u32; 4] {
        let dpr = self.input.dpr() as f64;
        let (pw, ph) = self.plot_size();
        [0, 0, (pw * dpr).round() as u32, (ph * dpr).round() as u32]
    }

    /// Compute the cameras and draw list, grid/crosshair rectangles and labels for this
    /// frame. Returns the canvas camera and whether to draw volume.
    fn layout(&mut self) -> (ViewUniform, bool) {
        self.labels.clear();
        self.back.clear();
        self.front.clear();
        self.draws.clear();
        let t = self.theme;

        let dpr = self.input.dpr() as f64;
        let (pw, ph) = self.plot_size();
        let (cw, ch) = self.input.physical_size();
        let n = self.bars.len();
        let (from, to) = self.time.visible(n);

        // Pick the pyramid level whose groups are a few pixels wide.
        let level = self.pyramid.level_for(self.time.spacing, LOD_MIN_PX);
        let k = 1usize << level;
        let (gf, gt) = (from / k, to.div_ceil(k));

        let price_top = LEGEND_H;
        let price_bottom = if self.has_volume {
            (ph * PRICE_BOTTOM).max(price_top + 10.0)
        } else {
            (ph - 12.0).max(price_top + 10.0)
        };
        let (range, vol_max) = self.level_range(level, gf, gt);
        let fallback = self.bars.close.last().copied().unwrap_or(0.0);
        let (lo, hi) = range.unwrap_or((fallback, fallback));
        let mut ps = PriceScale::fit(lo, hi, price_top, price_bottom, 0.04);
        if self.price_zoom != 1.0 {
            let mid = (ps.min + ps.max) * 0.5;
            let half = (ps.max - ps.min) * 0.5 * self.price_zoom;
            ps.min = mid - half;
            ps.max = mid + half;
        }
        let vol_top = ph * VOLUME_TOP;
        let vol_bottom = ph - 1.0;

        // --- Cameras (computed in f64, sent as f32 per chunk) ---
        // clip_x = bar_index * x_scale + x_offset; clip_y = price * y_scale + y_offset
        let x_scale = 2.0 * self.time.spacing / pw;
        let x_offset = 1.0 - 2.0 * self.time.right * self.time.spacing / pw;
        let span = (ps.max - ps.min).max(1e-12);
        let y_scale = 2.0 * (ps.bottom - ps.top) / (span * ph);
        let y_offset = 1.0 - 2.0 * ps.bottom / ph - ps.min * y_scale;
        let snap = |css: f64| ((css * dpr).round() / dpr).max(1.0 / dpr);
        let body_css = snap(self.time.spacing * k as f64 * 0.72);
        let line_css = snap(body_css * 0.14);
        let vol_scale = if vol_max > 0.0 {
            2.0 * (vol_bottom - vol_top) / (vol_max * ph)
        } else {
            0.0
        };
        let base_view = ViewUniform {
            xform: [0.0; 4],
            widths: [
                (body_css / pw) as f32,
                (1.0 / (dpr * pw)) as f32,
                (2.0 / (ph * dpr)) as f32,
                vol_scale as f32,
            ],
            misc: [
                (1.0 - 2.0 * vol_bottom / ph) as f32,
                cw as f32,
                ch as f32,
                0.0,
            ],
            up: t.up,
            down: t.down,
            vol_up: t.vol_up,
            vol_down: t.vol_down,
            style: [
                self.style.code(),
                (line_css / pw) as f32,
                (2.0 * line_css / ph) as f32,
                0.0,
            ],
        };
        if let Some(chunks) = self.chunks.get(level) {
            for c in chunks {
                let (s0, s1) = (gf.max(c.first), gt.min(c.first + c.len));
                if s0 >= s1 {
                    continue;
                }
                let mut view = base_view;
                view.xform = [
                    x_scale as f32,
                    (x_offset + c.base * x_scale) as f32,
                    y_scale as f32,
                    (y_offset + c.origin * y_scale) as f32,
                ];
                self.draws.push(BarDraw {
                    chunk: c.id,
                    instances: (s0 - c.first) as u32..(s1 - c.first) as u32,
                    view,
                });
            }
        }
        let canvas = base_view;

        let px = |v: f64| (v * dpr).round() as f32;
        let hline = |y: f64, x0: f64, x1: f64, color: [f32; 4]| Rect {
            x: px(x0),
            y: px(y),
            w: px(x1) - px(x0),
            h: 1.0,
            color,
        };
        let vline = |x: f64, y0: f64, y1: f64, color: [f32; 4]| Rect {
            x: px(x),
            y: px(y0),
            w: 1.0,
            h: px(y1) - px(y0),
            color,
        };

        // --- Price grid and axis labels ---
        let (step, ticks) = ps.ticks(48.0);
        let decimals = format::decimals_for_step(step);
        for &p in &ticks {
            let y = ps.y_of(p);
            if y < price_top - 4.0 || y > price_bottom + 4.0 {
                continue;
            }
            self.back.push(hline(y, 0.0, pw, t.grid));
            self.labels.push(Label {
                x: (pw + 8.0) as f32,
                y: y as f32,
                text: format::price(p, decimals),
                align: Align::Left,
                color: t.text,
                background: None,
                bold: false,
            });
        }

        // --- Time grid and axis labels ---
        let tticks =
            scale::time_ticks(&self.bars.time, &self.time, self.info.utc_offset_secs, 90.0);
        for tick in &tticks {
            let x = self.time.x_of(tick.index as f64);
            if !(0.0..=pw).contains(&x) {
                continue;
            }
            let color = if tick.major { t.grid_major } else { t.grid };
            self.back.push(vline(x, 0.0, ph, color));
            self.labels.push(Label {
                x: x as f32,
                y: (ph + AXIS_H * 0.5) as f32,
                text: tick.label.clone(),
                align: Align::Center,
                color: if tick.major { t.text_strong } else { t.text },
                background: None,
                bold: tick.major,
            });
        }

        // Axis borders and the price/volume separator.
        self.front.push(vline(pw, 0.0, ph + AXIS_H, t.border));
        self.front.push(hline(ph, 0.0, pw + AXIS_W, t.border));
        if vol_max > 0.0 {
            self.back
                .push(hline((price_bottom + vol_top) * 0.5, 0.0, pw, t.grid));
        }

        if n == 0 {
            self.labels.push(Label {
                x: (pw * 0.5) as f32,
                y: (ph * 0.5) as f32,
                text: "No data".into(),
                align: Align::Center,
                color: t.text,
                background: None,
                bold: false,
            });
            return (canvas, false);
        }

        // --- Last price tag ---
        let last = n - 1;
        let last_close = self.bars.close[last];
        let last_up = last == 0 || last_close >= self.bars.close[last - 1];
        let ly = ps.y_of(last_close);
        if (price_top..=price_bottom).contains(&ly) {
            let c = if last_up { t.up } else { t.down };
            self.back.push(hline(ly, 0.0, pw, [c[0], c[1], c[2], 0.35]));
            self.labels.push(Label {
                x: (pw + 4.0) as f32,
                y: ly as f32,
                text: format::price(last_close, decimals.max(2)),
                align: Align::Left,
                color: t.tag_text,
                background: Some(if last_up { t.up_css } else { t.down_css }),
                bold: true,
            });
        }

        // --- Crosshair ---
        let inp = self.input;
        let (mx, my) = (inp.pointer_x as f64, inp.pointer_y as f64);
        let hover = if inp.pointer_inside && mx < pw && my < ph {
            self.time.bar_at(mx, n)
        } else {
            None
        };
        if inp.pointer_inside && mx < pw && my < ph {
            let snap_x = hover.map(|i| self.time.x_of(i as f64)).unwrap_or(mx);
            self.front.push(vline(snap_x, 0.0, ph, t.crosshair));
            self.front.push(hline(my, 0.0, pw, t.crosshair));
            if my <= price_bottom + 4.0 {
                self.labels.push(Label {
                    x: (pw + 4.0) as f32,
                    y: my as f32,
                    text: format::price(ps.price_at(my), decimals.max(2)),
                    align: Align::Left,
                    color: t.tag_text,
                    background: Some(t.tag_bg),
                    bold: false,
                });
            }
            if let Some(i) = hover {
                self.labels.push(Label {
                    x: snap_x as f32,
                    y: (ph + AXIS_H * 0.5) as f32,
                    text: Date::from_unix(self.bars.time[i], self.info.utc_offset_secs).long(),
                    align: Align::Center,
                    color: t.tag_text,
                    background: Some(t.tag_bg),
                    bold: false,
                });
            }
        }

        // --- Legend ---
        let i = hover.unwrap_or(last);
        let b = &self.bars;
        let prev_close = if i > 0 { b.close[i - 1] } else { b.open[i] };
        let change = if prev_close != 0.0 {
            (b.close[i] / prev_close - 1.0) * 100.0
        } else {
            0.0
        };
        let up = b.close[i] >= prev_close;
        self.labels.push(Label {
            x: 10.0,
            y: 13.0,
            text: format!("{}  ·  {}", self.info.symbol, self.info.detail),
            align: Align::Left,
            color: t.text_strong,
            background: None,
            bold: true,
        });
        let f = |v: f64| format::price(v, 2);
        let mut text = format!(
            "{}   O {}  H {}  L {}  C {}  {}{:.2}%",
            Date::from_unix(b.time[i], self.info.utc_offset_secs).long(),
            f(b.open[i]),
            f(b.high[i]),
            f(b.low[i]),
            f(b.close[i]),
            if change >= 0.0 { "+" } else { "" },
            change,
        );
        if self.has_volume {
            text.push_str(&format!("   Vol {}", format::volume(b.volume[i])));
        }
        self.labels.push(Label {
            x: 10.0,
            y: 32.0,
            text,
            align: Align::Left,
            color: if up { t.up_css } else { t.down_css },
            background: None,
            bold: false,
        });

        (canvas, vol_max > 0.0)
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
}
