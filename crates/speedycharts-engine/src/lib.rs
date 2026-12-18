//! SpeedyCharts engine.
//!
//! The engine never talks to the browser or OS directly. A host (a Web Worker, the
//! main thread, or a native window) owns the frame loop and the surface, feeds input
//! in, and calls [`Engine::frame`] once per display refresh. The engine decides
//! whether anything needs drawing; when nothing changed it does no GPU work.
//!
//! M1 (first cut): one candlestick pane with volume, pan (drag), zoom (wheel, anchored
//! at the pointer), reset (double-click), auto-fitted price scale, grid, crosshair,
//! axis labels and a legend. Text is returned as [`Label`]s for the host's 2D layer.

use speedycharts_model::{Bars, PriceScale, TimeScale, format, scale, time::Date};
use speedycharts_render::{BarInstance, ChartFrame, Rect, ViewUniform};
pub use speedycharts_render::{RenderError, Renderer, RendererInfo};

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

mod theme {
    pub const BG: [f64; 4] = [0.067, 0.075, 0.094, 1.0];
    pub const GRID: [f32; 4] = [0.13, 0.145, 0.18, 1.0];
    pub const GRID_MAJOR: [f32; 4] = [0.17, 0.19, 0.235, 1.0];
    pub const BORDER: [f32; 4] = [0.2, 0.22, 0.27, 1.0];
    pub const CROSSHAIR: [f32; 4] = [0.45, 0.48, 0.56, 0.9];
    pub const UP: [f32; 4] = [0.149, 0.651, 0.604, 1.0];
    pub const DOWN: [f32; 4] = [0.937, 0.325, 0.314, 1.0];
    pub const VOL_UP: [f32; 4] = [0.149, 0.651, 0.604, 0.35];
    pub const VOL_DOWN: [f32; 4] = [0.937, 0.325, 0.314, 0.35];
    pub const TEXT: &str = "#8a91a0";
    pub const TEXT_STRONG: &str = "#d8dce4";
    pub const UP_CSS: &str = "#26a69a";
    pub const DOWN_CSS: &str = "#ef5350";
    pub const TAG_BG: &str = "#3a4050";
    pub const WHITE: &str = "#ffffff";
}

/// Layout constants in CSS pixels.
const AXIS_W: f64 = 84.0;
const AXIS_H: f64 = 28.0;
const LEGEND_H: f64 = 44.0;
const PRICE_BOTTOM: f64 = 0.80; // fraction of plot height
const VOLUME_TOP: f64 = 0.83;
const DEFAULT_BARS: f64 = 260.0;

pub struct Engine {
    renderer: Renderer,
    input: InputState,
    prev: InputState,
    dirty: bool,
    /// Render every frame (for frame-pacing measurement) instead of only on change.
    continuous: bool,
    bars: Bars,
    info: SeriesInfo,
    price_origin: f64,
    /// False for series without volume (e.g. indices): no volume pane or legend entry.
    has_volume: bool,
    time: TimeScale,
    has_view: bool,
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
            info: SeriesInfo::default(),
            price_origin: 0.0,
            has_volume: false,
            time: TimeScale {
                right: 0.0,
                spacing: 6.0,
                width: 1.0,
            },
            has_view: false,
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

    /// Replace the series. Uploads it to the GPU once and resets the view.
    pub fn set_bars(&mut self, bars: Bars, info: SeriesInfo) {
        self.price_origin = bars.close.last().copied().unwrap_or(0.0);
        let origin = self.price_origin;
        let instances: Vec<BarInstance> = (0..bars.len())
            .map(|i| BarInstance {
                index: i as f32,
                open: (bars.open[i] - origin) as f32,
                high: (bars.high[i] - origin) as f32,
                low: (bars.low[i] - origin) as f32,
                close: (bars.close[i] - origin) as f32,
                volume: bars.volume[i] as f32,
            })
            .collect();
        self.renderer.set_bars(&instances);
        self.has_volume = bars.max_volume(0, bars.len()) > 0.0;
        self.bars = bars;
        self.info = info;
        self.has_view = false;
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

    /// Apply input changes since the last frame to the camera.
    fn apply_input(&mut self) {
        let (pw, _) = self.plot_size();
        let n = self.bars.len();
        self.time.set_width(pw);
        if !self.has_view && n > 0 && self.input.css_width > 0.0 {
            self.time = TimeScale::fit_last(n, DEFAULT_BARS, pw);
            self.has_view = true;
        }
        let (inp, prev) = (self.input, self.prev);
        let px = inp.pointer_x as f64;
        let in_plot = inp.pointer_inside && px < pw && (inp.pointer_y as f64) < self.plot_size().1;

        let wheel = inp.wheel_total - prev.wheel_total;
        if wheel != 0.0 && n > 0 {
            // While the latest bar is on screen, zoom around the right edge so it stays
            // in place; otherwise zoom around the pointer.
            let last_visible = self.time.x_of((n - 1) as f64) <= pw;
            let anchor = if in_plot && !last_visible { px } else { pw };
            self.time.zoom((-wheel * 0.0015).exp(), anchor);
        }

        // Drag is a running total, so a drag that starts and ends within one frame
        // still pans by the right amount.
        let dx = inp.drag_total_x - prev.drag_total_x;
        if dx != 0.0 && n > 0 {
            self.time.pan(dx);
        }

        if inp.double_clicks != prev.double_clicks && n > 0 {
            self.time = TimeScale::fit_last(n, DEFAULT_BARS, pw);
        }
        self.time.clamp(n);
        self.prev = inp;
    }

    /// Called once per display refresh by the host.
    pub fn frame(&mut self, _now_ms: f64) -> Result<FrameOutcome, RenderError> {
        if self.continuous {
            self.dirty = true;
        }
        if !self.dirty {
            return Ok(FrameOutcome::Idle);
        }
        self.apply_input();

        let (w, h) = self.input.physical_size();
        self.renderer.resize(w, h);
        let (view, range, show_volume) = self.layout();
        let frame = ChartFrame {
            clear: theme::BG,
            plot: self.plot_px(),
            view,
            bars: range,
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

    /// Compute the camera uniform, grid/crosshair rectangles and labels for this frame.
    fn layout(&mut self) -> (ViewUniform, std::ops::Range<u32>, bool) {
        self.labels.clear();
        self.back.clear();
        self.front.clear();

        let dpr = self.input.dpr() as f64;
        let (pw, ph) = self.plot_size();
        let (cw, ch) = self.input.physical_size();
        let n = self.bars.len();
        let (from, to) = self.time.visible(n);

        let price_top = LEGEND_H;
        let price_bottom = if self.has_volume {
            (ph * PRICE_BOTTOM).max(price_top + 10.0)
        } else {
            (ph - 12.0).max(price_top + 10.0)
        };
        let (lo, hi) = self
            .bars
            .price_range(from, to)
            .unwrap_or((self.price_origin, self.price_origin));
        let ps = PriceScale::fit(lo, hi, price_top, price_bottom, 0.04);
        let vol_max = if self.has_volume {
            self.bars.max_volume(from, to)
        } else {
            0.0
        };
        let vol_top = ph * VOLUME_TOP;
        let vol_bottom = ph - 1.0;

        // --- Camera uniform (computed in f64, sent as f32) ---
        let x_scale = 2.0 * self.time.spacing / pw;
        let x_offset = 1.0 - 2.0 * self.time.right * self.time.spacing / pw;
        let span = (ps.max - ps.min).max(1e-12);
        let y_scale = 2.0 * (ps.bottom - ps.top) / (span * ph);
        let y_offset = 1.0
            - 2.0 * (ps.bottom - (self.price_origin - ps.min) / span * (ps.bottom - ps.top)) / ph;
        let body_css = ((self.time.spacing * 0.72 * dpr).round() / dpr).max(1.0 / dpr);
        let vol_scale = if vol_max > 0.0 {
            2.0 * (vol_bottom - vol_top) / (vol_max * ph)
        } else {
            0.0
        };
        let view = ViewUniform {
            xform: [
                x_scale as f32,
                x_offset as f32,
                y_scale as f32,
                y_offset as f32,
            ],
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
            up: theme::UP,
            down: theme::DOWN,
            vol_up: theme::VOL_UP,
            vol_down: theme::VOL_DOWN,
        };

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
            self.back.push(hline(y, 0.0, pw, theme::GRID));
            self.labels.push(Label {
                x: (pw + 8.0) as f32,
                y: y as f32,
                text: format::price(p, decimals),
                align: Align::Left,
                color: theme::TEXT,
                background: None,
                bold: false,
            });
        }

        // --- Time grid and axis labels ---
        let tticks =
            scale::time_ticks(&self.bars.time, &self.time, self.info.utc_offset_secs, 90.0);
        for t in &tticks {
            let x = self.time.x_of(t.index as f64);
            if !(0.0..=pw).contains(&x) {
                continue;
            }
            let color = if t.major {
                theme::GRID_MAJOR
            } else {
                theme::GRID
            };
            self.back.push(vline(x, 0.0, ph, color));
            self.labels.push(Label {
                x: x as f32,
                y: (ph + AXIS_H * 0.5) as f32,
                text: t.label.clone(),
                align: Align::Center,
                color: if t.major {
                    theme::TEXT_STRONG
                } else {
                    theme::TEXT
                },
                background: None,
                bold: t.major,
            });
        }

        // Axis borders and the price/volume separator.
        self.front.push(vline(pw, 0.0, ph + AXIS_H, theme::BORDER));
        self.front.push(hline(ph, 0.0, pw + AXIS_W, theme::BORDER));
        if vol_max > 0.0 {
            self.back
                .push(hline((price_bottom + vol_top) * 0.5, 0.0, pw, theme::GRID));
        }

        if n == 0 {
            self.labels.push(Label {
                x: (pw * 0.5) as f32,
                y: (ph * 0.5) as f32,
                text: "No data".into(),
                align: Align::Center,
                color: theme::TEXT,
                background: None,
                bold: false,
            });
            return (view, 0..0, false);
        }

        // --- Last price tag ---
        let last = n - 1;
        let last_close = self.bars.close[last];
        let last_up = last == 0 || last_close >= self.bars.close[last - 1];
        let ly = ps.y_of(last_close);
        if (price_top..=price_bottom).contains(&ly) {
            let c = if last_up { theme::UP } else { theme::DOWN };
            self.back.push(hline(ly, 0.0, pw, [c[0], c[1], c[2], 0.35]));
            self.labels.push(Label {
                x: (pw + 4.0) as f32,
                y: ly as f32,
                text: format::price(last_close, decimals.max(2)),
                align: Align::Left,
                color: theme::WHITE,
                background: Some(if last_up {
                    theme::UP_CSS
                } else {
                    theme::DOWN_CSS
                }),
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
            self.front.push(vline(snap_x, 0.0, ph, theme::CROSSHAIR));
            self.front.push(hline(my, 0.0, pw, theme::CROSSHAIR));
            if my <= price_bottom + 4.0 {
                self.labels.push(Label {
                    x: (pw + 4.0) as f32,
                    y: my as f32,
                    text: format::price(ps.price_at(my), decimals.max(2)),
                    align: Align::Left,
                    color: theme::WHITE,
                    background: Some(theme::TAG_BG),
                    bold: false,
                });
            }
            if let Some(i) = hover {
                self.labels.push(Label {
                    x: snap_x as f32,
                    y: (ph + AXIS_H * 0.5) as f32,
                    text: Date::from_unix(self.bars.time[i], self.info.utc_offset_secs).long(),
                    align: Align::Center,
                    color: theme::WHITE,
                    background: Some(theme::TAG_BG),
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
            color: theme::TEXT_STRONG,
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
            color: if up { theme::UP_CSS } else { theme::DOWN_CSS },
            background: None,
            bold: false,
        });

        (view, from as u32..to as u32, vol_max > 0.0)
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
