//! Per-frame layout: pane rectangles, one camera per pane and chunk, draw list, grid,
//! axis labels, crosshair and legend.

use crate::data::{Chunk, Series};
use crate::{AXIS_H, AXIS_W, Align, ChartType, Engine, LOD_MIN_PX, Label, PaneKind, VolumeMode};
use speedycharts_model::{PriceScale, ScaleMode, format, scale, time::Date};
use speedycharts_render::{Draw, DrawKind, Rect, ViewUniform};

/// Room for the two legend lines at the top of the first pane.
const LEGEND_H: f64 = 44.0;
/// Share of the price pane used by overlaid volume.
const VOLUME_OVERLAY: f64 = 0.17;

/// How a pane maps values to y, for the crosshair tag.
#[derive(Clone, Copy)]
enum PaneScale {
    Price(PriceScale),
    /// Bottom y, top y and value at the top.
    Volume(f64, f64, f64),
}

fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// Text for a price on a pane's axis: % change in percent mode, the price otherwise.
fn axis_text(ps: &PriceScale, price: f64, decimals: usize) -> String {
    if ps.mode == ScaleMode::Percent {
        let q = (price / ps.reference - 1.0) * 100.0;
        format!("{}{:.2}%", if q >= 0.0 { "+" } else { "" }, q)
    } else {
        format::price(price, decimals)
    }
}

/// Chunks of a level that overlap groups `[gf, gt)`, with the local instance range.
fn visible_chunks(
    chunks: &[Chunk],
    gf: usize,
    gt: usize,
) -> impl Iterator<Item = (&Chunk, u32, u32)> {
    chunks.iter().filter_map(move |c| {
        let (s0, s1) = (gf.max(c.first), gt.min(c.first + c.len));
        (s0 < s1).then(|| (c, (s0 - c.first) as u32, (s1 - c.first) as u32))
    })
}

impl Engine {
    /// Compute the cameras and draw list, grid/crosshair rectangles and labels for this
    /// frame. Returns the canvas camera (for the pixel-space rectangles).
    pub(crate) fn layout(&mut self) -> ViewUniform {
        self.labels.clear();
        self.back.clear();
        self.front.clear();
        self.draws.clear();
        let t = self.theme;
        let dpr = self.input.dpr() as f64;
        let (pw, ph) = self.plot_size();
        let (cw, ch) = self.input.physical_size();
        let rects = self.pane_rects();
        let n = self.source.bars.len();
        let (from, to) = self.time.visible(n);
        let drawn: &Series = self.derived.as_ref().unwrap_or(&self.source);
        let is_line = self.chart_type.is_line();
        let overlay_volume = self.volume_mode == VolumeMode::Overlay && self.has_volume;

        // The pyramid level whose groups are a few pixels wide.
        let level = drawn.pyramid.level_for(self.time.spacing, LOD_MIN_PX);
        let k = 1usize << level;
        let (gf, gt) = (from / k, to.div_ceil(k));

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

        // Shared camera parts. clip_x = bar_index * x_scale + x_offset.
        let x_scale = 2.0 * self.time.spacing / pw;
        let x_offset = 1.0 - 2.0 * self.time.right * self.time.spacing / pw;
        let snap = |css: f64| ((css * dpr).round() / dpr).max(1.0 / dpr);
        let body_css = snap(self.time.spacing * k as f64 * 0.72);
        let line_css = snap(body_css * 0.14);
        let base_view = ViewUniform {
            xform: [0.0; 4],
            widths: [(body_css / pw) as f32, (1.0 / (dpr * pw)) as f32, 0.0, 0.0],
            misc: [0.0, cw as f32, ch as f32, 0.0],
            up: t.up,
            down: t.down,
            vol_up: t.vol_up,
            vol_down: t.vol_down,
            style: [
                self.chart_type.bar_style().code(),
                (line_css / pw) as f32,
                0.0,
                0.0,
            ],
            line: [(1.6 * dpr * 0.5) as f32, (pw * dpr) as f32, 0.0, -1.0],
            line_color: t.line,
            fill_top: with_alpha(t.line, 0.28),
            fill_bottom: with_alpha(t.line, 0.02),
            yaxis: [0.0; 4],
        };

        let reference = if n > 0 {
            self.source.bars.close[from.min(n - 1)]
        } else {
            0.0
        };
        let (_, vol_max) = drawn.range(level, gf, gt, false);
        let mut scales: Vec<Option<PaneScale>> = Vec::with_capacity(self.panes.len());
        let mut price_decimals = 2;

        for (pi, pane) in self.panes.iter().enumerate() {
            let (top, height) = rects[pi];
            if height <= 0.0 || n == 0 {
                scales.push(None);
                continue;
            }
            let vy0 = px(top).max(0.0) as u32;
            let vy1 = px(top + height).max(0.0) as u32;
            let viewport = [0, vy0, px(pw) as u32, vy1.saturating_sub(vy0)];
            let clip_y = |y: f64| 1.0 - 2.0 * (y - top) / height;
            let mut view = base_view;
            view.widths[2] = (2.0 / (height * dpr)) as f32;
            view.line[2] = (height * dpr) as f32;

            match pane.kind {
                PaneKind::Price => {
                    let area_top = top + if pi == 0 { LEGEND_H } else { 10.0 };
                    let area_bottom = (top + height
                        - if overlay_volume {
                            height * (VOLUME_OVERLAY + 0.03)
                        } else {
                            12.0
                        })
                    .max(area_top + 10.0);
                    let (range, _) = drawn.range(level, gf, gt, is_line);
                    let fallback = self.source.bars.close[n - 1];
                    let (lo, hi) = range.unwrap_or((fallback, fallback));
                    let mut ps = PriceScale::fit_mode(
                        lo,
                        hi,
                        area_top,
                        area_bottom,
                        0.04,
                        self.scale_mode,
                        reference,
                    );
                    ps.stretch(pane.zoom);
                    let log = ps.mode == ScaleMode::Log;
                    let span = (ps.max - ps.min).max(1e-12);
                    let y_scale = 2.0 * (ps.bottom - ps.top) / (span * height);
                    let y_offset = clip_y(ps.bottom) - ps.min * y_scale;
                    let camera = |c: &Chunk, view: &ViewUniform| {
                        let mut v = *view;
                        v.xform = [
                            x_scale as f32,
                            (x_offset + c.base * x_scale) as f32,
                            y_scale as f32,
                            if log {
                                y_offset as f32
                            } else {
                                (y_offset + c.origin * y_scale) as f32
                            },
                        ];
                        v.yaxis = [if log { 1.0 } else { 0.0 }, c.origin as f32, 0.0, 0.0];
                        v
                    };

                    // Volume along the bottom of the pane, behind the price.
                    if overlay_volume && vol_max > 0.0 {
                        let vb = top + height - 1.0;
                        let vt = top + height * (1.0 - VOLUME_OVERLAY);
                        let mut v = view;
                        v.misc[0] = clip_y(vb) as f32;
                        v.widths[3] = (2.0 * (vb - vt) / (vol_max * height)) as f32;
                        for (c, s0, s1) in visible_chunks(&self.bar_chunks[level], gf, gt) {
                            self.draws.push(Draw {
                                kind: DrawKind::Volume,
                                chunk: c.id,
                                instances: s0..s1,
                                view: camera(c, &v),
                                viewport,
                            });
                        }
                    }

                    if is_line {
                        if let Some(line_chunks) = &self.line_chunks {
                            let mut v = view;
                            match self.chart_type {
                                ChartType::Area => {
                                    v.line[3] = -1.0;
                                }
                                ChartType::Baseline => {
                                    v.line[3] = clip_y(ps.y_of(reference)) as f32;
                                    v.style[3] = 1.0;
                                    v.fill_top = with_alpha(t.up, 0.22);
                                    v.fill_bottom = with_alpha(t.down, 0.22);
                                }
                                _ => {}
                            }
                            // Segment i joins points i and i + 1; start one early so the
                            // line enters from the left edge.
                            let sf = gf.saturating_sub(1);
                            let kinds: &[DrawKind] = if self.chart_type == ChartType::Line {
                                &[DrawKind::Line]
                            } else {
                                &[DrawKind::Fill, DrawKind::Line]
                            };
                            for &kind in kinds {
                                for (c, s0, s1) in visible_chunks(&line_chunks[level], sf, gt) {
                                    self.draws.push(Draw {
                                        kind,
                                        chunk: c.id,
                                        instances: s0..s1,
                                        view: camera(c, &v),
                                        viewport,
                                    });
                                }
                            }
                        }
                    } else {
                        for (c, s0, s1) in visible_chunks(&self.bar_chunks[level], gf, gt) {
                            self.draws.push(Draw {
                                kind: DrawKind::Bars,
                                chunk: c.id,
                                instances: s0..s1,
                                view: camera(c, &view),
                                viewport,
                            });
                        }
                    }
                    if self.chart_type == ChartType::Baseline {
                        let y = ps.y_of(reference);
                        if (top..top + height).contains(&y) {
                            self.back.push(hline(y, 0.0, pw, t.border));
                        }
                    }

                    // Grid and axis labels.
                    let grid = ps.grid(48.0, |p, step| {
                        format::price(p, format::decimals_for_step(step))
                    });
                    if let Some(step) = grid
                        .windows(2)
                        .map(|w| (w[1].price - w[0].price).abs())
                        .next()
                    {
                        price_decimals = format::decimals_for_step(step).max(2);
                    }
                    for tick in grid {
                        let y = ps.y_of(tick.price);
                        if y < top + 6.0 || y > top + height - 6.0 {
                            continue;
                        }
                        self.back.push(hline(y, 0.0, pw, t.grid));
                        self.labels.push(Label {
                            x: (pw + 8.0) as f32,
                            y: y as f32,
                            text: tick.label,
                            align: Align::Left,
                            color: t.text,
                            background: None,
                            bold: false,
                        });
                    }

                    // Last price tag.
                    let last = drawn.bars.close[n - 1];
                    let last_up = n < 2 || last >= drawn.bars.close[n - 2];
                    let ly = ps.y_of(last);
                    if (top..=top + height).contains(&ly) {
                        let c = if last_up { t.up } else { t.down };
                        self.back.push(hline(ly, 0.0, pw, with_alpha(c, 0.35)));
                        self.labels.push(Label {
                            x: (pw + 4.0) as f32,
                            y: ly as f32,
                            text: axis_text(&ps, last, price_decimals),
                            align: Align::Left,
                            color: t.tag_text,
                            background: Some(if last_up { t.up_css } else { t.down_css }),
                            bold: true,
                        });
                    }
                    scales.push(Some(PaneScale::Price(ps)));
                }
                PaneKind::Volume => {
                    let vb = top + height - 1.0;
                    let vt = top + 22.0;
                    let mut v = view;
                    v.misc[0] = clip_y(vb) as f32;
                    if vol_max > 0.0 {
                        v.widths[3] = (2.0 * (vb - vt) / (vol_max * height)) as f32;
                        for (c, s0, s1) in visible_chunks(&self.bar_chunks[level], gf, gt) {
                            let mut cv = v;
                            cv.xform = [
                                x_scale as f32,
                                (x_offset + c.base * x_scale) as f32,
                                0.0,
                                0.0,
                            ];
                            self.draws.push(Draw {
                                kind: DrawKind::Volume,
                                chunk: c.id,
                                instances: s0..s1,
                                view: cv,
                                viewport,
                            });
                        }
                        // Two or three grid lines.
                        let step = scale::nice_step(vol_max * 40.0 / (vb - vt).max(1.0));
                        let mut q = step;
                        while q <= vol_max {
                            let y = vb - q / vol_max * (vb - vt);
                            self.back.push(hline(y, 0.0, pw, t.grid));
                            self.labels.push(Label {
                                x: (pw + 8.0) as f32,
                                y: y as f32,
                                text: format::volume(q),
                                align: Align::Left,
                                color: t.text,
                                background: None,
                                bold: false,
                            });
                            q += step;
                        }
                    }
                    scales.push(Some(PaneScale::Volume(vb, vt, vol_max)));
                }
            }
        }

        // Separators between visible panes.
        for (pi, &(top, h)) in rects.iter().enumerate().skip(1) {
            if h > 0.0 && rects[..pi].iter().any(|r| r.1 > 0.0) {
                self.front.push(hline(top, 0.0, pw + AXIS_W, t.border));
            }
        }

        // Time grid and axis labels, across all panes.
        let tticks = scale::time_ticks(
            &self.source.bars.time,
            &self.time,
            self.info.utc_offset_secs,
            90.0,
        );
        for tick in &tticks {
            let x = self.time.x_of(tick.index as f64);
            if !(0.0..=pw).contains(&x) {
                continue;
            }
            self.back.push(vline(
                x,
                0.0,
                ph,
                if tick.major { t.grid_major } else { t.grid },
            ));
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
        self.front.push(vline(pw, 0.0, ph + AXIS_H, t.border));
        self.front.push(hline(ph, 0.0, pw + AXIS_W, t.border));

        let canvas = base_view;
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
            return canvas;
        }

        // Crosshair.
        let inp = self.input;
        let (mx, my) = (inp.pointer_x as f64, inp.pointer_y as f64);
        let in_plot = inp.pointer_inside && mx < pw && my < ph;
        let hover = if in_plot {
            self.time.bar_at(mx, n)
        } else {
            None
        };
        let date_text = |i: usize| {
            let tm = self.source.bars.time[i];
            let d = Date::from_unix(tm, self.info.utc_offset_secs).long();
            if self.intraday {
                format!(
                    "{d} {}",
                    speedycharts_model::time::hhmm(tm, self.info.utc_offset_secs)
                )
            } else {
                d
            }
        };
        if in_plot {
            let snap_x = hover.map(|i| self.time.x_of(i as f64)).unwrap_or(mx);
            self.front.push(vline(snap_x, 0.0, ph, t.crosshair));
            self.front.push(hline(my, 0.0, pw, t.crosshair));
            let pane = rects
                .iter()
                .position(|&(top, h)| h > 0.0 && my >= top && my < top + h);
            let tag = match pane.and_then(|p| scales[p]) {
                Some(PaneScale::Price(ps)) => Some(axis_text(&ps, ps.price_at(my), price_decimals)),
                Some(PaneScale::Volume(vb, vt, vmax)) if vmax > 0.0 => {
                    Some(format::volume(((vb - my) / (vb - vt) * vmax).max(0.0)))
                }
                _ => None,
            };
            if let Some(text) = tag {
                self.labels.push(Label {
                    x: (pw + 4.0) as f32,
                    y: my as f32,
                    text,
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
                    text: date_text(i),
                    align: Align::Center,
                    color: t.tag_text,
                    background: Some(t.tag_bg),
                    bold: false,
                });
            }
        }

        // Legend.
        let i = hover.unwrap_or(n - 1);
        let b = &drawn.bars;
        let prev_close = if i > 0 { b.close[i - 1] } else { b.open[i] };
        let change = if prev_close != 0.0 {
            (b.close[i] / prev_close - 1.0) * 100.0
        } else {
            0.0
        };
        let up = b.close[i] >= prev_close;
        let kind = match self.chart_type {
            ChartType::HeikinAshi => "  ·  Heikin-Ashi",
            _ => "",
        };
        self.labels.push(Label {
            x: 10.0,
            y: 13.0,
            text: format!("{}  ·  {}{kind}", self.info.symbol, self.info.detail),
            align: Align::Left,
            color: t.text_strong,
            background: None,
            bold: true,
        });
        let f = |v: f64| format::price(v, price_decimals.min(4));
        let mut text = if is_line {
            format!(
                "{}   C {}  {}{:.2}%",
                date_text(i),
                f(b.close[i]),
                if change >= 0.0 { "+" } else { "" },
                change
            )
        } else {
            format!(
                "{}   O {}  H {}  L {}  C {}  {}{:.2}%",
                date_text(i),
                f(b.open[i]),
                f(b.high[i]),
                f(b.low[i]),
                f(b.close[i]),
                if change >= 0.0 { "+" } else { "" },
                change,
            )
        };
        if overlay_volume {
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
        // Volume pane title.
        for (pi, pane) in self.panes.iter().enumerate() {
            let (top, h) = rects[pi];
            if pane.kind == PaneKind::Volume && h > 0.0 {
                self.labels.push(Label {
                    x: 10.0,
                    y: (top + 11.0) as f32,
                    text: format!("Volume  {}", format::volume(b.volume[i])),
                    align: Align::Left,
                    color: t.text,
                    background: None,
                    bold: false,
                });
            }
        }
        canvas
    }
}
