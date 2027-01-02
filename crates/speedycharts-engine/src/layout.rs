//! Per-frame layout: pane rectangles, one camera per pane and chunk, draw list, grid,
//! axis labels, crosshair and legend.

use crate::data::{Chunk, Series};
use crate::health;
use crate::studies::{Study, StudyScale, split_forming, value_text};
use crate::{AXIS_H, Align, ChartType, Engine, LOD_MIN_PX, Label, PaneKind, VolumeMode};
use speedycharts_model::{PriceScale, ScaleMode, format, scale, time::Date};
use speedycharts_render::{Draw, DrawKind, Rect, ViewUniform};
use speedycharts_ta::Plot;
use std::borrow::Cow;

/// Height of the symbol and OHLC lines at the top of the price pane.
const LEGEND_H: f64 = 44.0;
/// Height of each overlay indicator's legend line.
const LEGEND_ROW: f64 = 19.0;
/// Most of a pane's height the legend may keep clear of prices; past it they run under the text.
const LEGEND_MAX: f64 = 1.0 / 3.0;

/// Height kept clear of prices for the legend of a pane `height` high.
fn legend_room(overlays: usize, height: f64) -> f64 {
    (LEGEND_H + LEGEND_ROW * overlays as f64).min(height * LEGEND_MAX)
}

/// Share of the price pane used by overlaid volume.
const VOLUME_OVERLAY: f64 = 0.17;
/// Opacity factor for values on the forming (provisional) bar.
const PROVISIONAL_ALPHA: f32 = 0.4;

/// How a pane maps values to y, for the crosshair tag.
#[derive(Clone, Copy)]
enum PaneScale {
    Price(PriceScale),
    /// Bottom y, top y and value at the top.
    Volume(f64, f64, f64),
    Study(PriceScale),
}

fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// How many device pixels wide candle bodies are, for bars `bar` pixels apart. Always odd,
/// so that the wick is in the middle; 3 as soon as there is room, to tell the two apart.
fn body_px(bar: f64) -> f64 {
    if bar < 2.5 {
        return 1.0;
    }
    (((bar * 0.72 - 0.4) / 2.0).floor() * 2.0 + 1.0).max(3.0)
}

fn label(x: f64, y: f64, text: String, align: Align, color: impl Into<Cow<'static, str>>) -> Label {
    Label {
        x: x as f32,
        y: y as f32,
        text,
        align,
        color: color.into(),
        background: None,
        bold: false,
        font: 0,
    }
}

/// Text for a price on a pane's axis: % change in percent mode, the price otherwise.
fn axis_text(ps: &PriceScale, price: f64, decimals: usize) -> String {
    match ps.mode {
        ScaleMode::Percent => percent_text(price, ps.reference),
        ScaleMode::Indexed => format!("{:.2}", price / ps.reference * 100.0),
        _ => format::price(price, decimals),
    }
}

fn percent_text(value: f64, base: f64) -> String {
    let q = (value / base - 1.0) * 100.0;
    format!("{}{:.2}%", if q >= 0.0 { "+" } else { "" }, q)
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

/// Maps a pane's values to clip space: clip_y = value * ys + yo.
#[derive(Clone, Copy)]
struct Camera {
    xs: f64,
    xo: f64,
    ys: f64,
    yo: f64,
    log: bool,
}

impl Camera {
    fn view(&self, c: &Chunk, base: &ViewUniform) -> ViewUniform {
        let mut v = *base;
        v.xform = [
            self.xs as f32,
            (self.xo + c.base * self.xs) as f32,
            self.ys as f32,
            if self.log {
                self.yo as f32
            } else {
                (self.yo + c.origin * self.ys) as f32
            },
        ];
        v.yaxis = [if self.log { 1.0 } else { 0.0 }, c.origin as f32, 0.0, 0.0];
        v
    }
}

/// What the study draws of one frame need to know.
struct StudyFrame {
    level: usize,
    k: usize,
    gf: usize,
    gt: usize,
    /// Groups in the level.
    groups: usize,
    forming: bool,
    viewport: [u32; 4],
    down: [f32; 4],
}

/// Draws for every output of a study: histograms behind, lines on top, with the
/// forming bar's part split off and faded.
fn study_draws(draws: &mut Vec<Draw>, s: &Study, f: &StudyFrame, cam: &Camera, base: &ViewUniform) {
    let order = s
        .def
        .outputs
        .iter()
        .enumerate()
        .filter(|(_, o)| o.plot == Plot::Histogram)
        .chain(
            s.def
                .outputs
                .iter()
                .enumerate()
                .filter(|(_, o)| o.plot == Plot::Line),
        );
    for (o, out) in order {
        let color = s.gpu_colors[o];
        let (kind, from, last) = match out.plot {
            // Segment i joins points i and i + 1; start one early so the line enters
            // from the left edge.
            Plot::Line => (
                DrawKind::Series,
                f.gf.saturating_sub(1),
                f.groups.saturating_sub(2),
            ),
            Plot::Histogram => (DrawKind::Histogram, f.gf, f.groups.saturating_sub(1)),
        };
        for (c, s0, s1) in visible_chunks(&s.chunks[o][f.level], from, f.gt) {
            let last_local = last.wrapping_sub(c.first) as u32;
            let (main, provisional) = if f.forming {
                split_forming(s0..s1, last_local)
            } else {
                (s0..s1, None)
            };
            for (range, alpha) in [(Some(main), 1.0), (provisional, PROVISIONAL_ALPHA)] {
                let Some(range) = range.filter(|r| !r.is_empty()) else {
                    continue;
                };
                let mut v = cam.view(c, base);
                let half = (f.k as f32 - 1.0) * 0.5;
                v.yaxis[2] = f.k as f32;
                v.yaxis[3] = range.start as f32 * f.k as f32 + half;
                v.line_color = with_alpha(color, color[3] * alpha);
                v.fill_top = with_alpha(color, 0.75 * alpha);
                v.fill_bottom = with_alpha(f.down, 0.75 * alpha);
                draws.push(Draw {
                    kind,
                    chunk: c.id,
                    instances: range,
                    view: v,
                    viewport: f.viewport,
                });
            }
        }
    }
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
        let overlays: Vec<&Study> = self.studies.iter().filter(|s| s.overlay).collect();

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
        // Footprints stand to the right of a narrow candle.
        let beside = self.flow.candle(self.time.spacing).filter(|_| k == 1);
        let bar_px = self.time.spacing * k as f64 * dpr;
        let body_css = beside.map_or(body_px(bar_px) / dpr, |b| snap(b.0));
        // Volume and histogram columns keep a pixel between them where there is room.
        let column_css = (bar_px * 0.72).min(bar_px - 1.0).max(1.0) / dpr;
        let line_css = snap(body_css * 0.14);
        let base_view = ViewUniform {
            xform: [0.0; 4],
            widths: [(body_css / pw) as f32, (column_css / pw) as f32, 0.0, 0.0],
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
        let study_line_hw = (1.3 * dpr * 0.5) as f32;

        let reference = if n > 0 {
            self.source.bars.close[from.min(n - 1)]
        } else {
            0.0
        };
        let (_, vol_max) = drawn.range(level, gf, gt, false);
        // A compared symbol's first value in view, and what brings it to the price's.
        let relative = self.scale_mode.relative();
        let base_of = |s: &Study| -> Option<f64> {
            let col = s.columns().first()?;
            let v = col.get(from..to)?.iter().copied().find(|v| v.is_finite())?;
            (v > 0.0 && reference > 0.0).then_some(v)
        };
        let factor = |s: &Study| match base_of(s) {
            Some(b) if relative && s.scale == StudyScale::Compare => reference / b,
            _ => 1.0,
        };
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
            view.line[1] = viewport[2] as f32;
            view.line[2] = viewport[3] as f32;
            let camera_for = |ps: &PriceScale| {
                let span = (ps.max - ps.min).max(1e-12);
                let ys = 2.0 * (ps.bottom - ps.top) / (span * height);
                Camera {
                    xs: x_scale,
                    xo: x_offset,
                    ys,
                    yo: clip_y(ps.bottom) - ps.min * ys,
                    log: ps.mode == ScaleMode::Log,
                }
            };
            let study_frame = StudyFrame {
                level,
                k,
                gf,
                gt,
                groups: n.div_ceil(k),
                forming: self.forming,
                viewport,
                down: t.down,
            };
            let mut study_view = view;
            study_view.line[0] = study_line_hw;

            match pane.kind {
                PaneKind::Price => {
                    let area_top = top
                        + if pi == 0 {
                            legend_room(overlays.len(), height)
                        } else {
                            10.0
                        };
                    let area_bottom = (top + height
                        - if overlay_volume {
                            height * (VOLUME_OVERLAY + 0.03)
                        } else {
                            12.0
                        })
                    .max(area_top + 10.0);
                    let (mut range, _) = drawn.range(level, gf, gt, is_line);
                    for s in overlays.iter().filter(|s| s.scale != StudyScale::Own) {
                        let f = factor(s);
                        if let Some((lo, hi)) = s.full_range(k, gf, gt).map(|r| (r.0 * f, r.1 * f))
                        {
                            range = Some(range.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
                        }
                    }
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
                    let cam = camera_for(&ps);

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
                                view: cam.view(c, &v),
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
                                        view: cam.view(c, &v),
                                        viewport,
                                    });
                                }
                            }
                        }
                    } else {
                        let cam = Camera {
                            xo: cam.xo + beside.map_or(0.0, |b| 2.0 * b.1 / pw),
                            ..cam
                        };
                        for (c, s0, s1) in visible_chunks(&self.bar_chunks[level], gf, gt) {
                            self.draws.push(Draw {
                                kind: DrawKind::Bars,
                                chunk: c.id,
                                instances: s0..s1,
                                view: cam.view(c, &view),
                                viewport,
                            });
                        }
                    }
                    let own_scale = |s: &Study| {
                        let (lo, hi) = s.full_range(k, gf, gt).unwrap_or((0.0, 1.0));
                        PriceScale::fit(lo, hi, area_top, area_bottom, 0.04)
                    };
                    for s in &overlays {
                        let cam = if s.scale == StudyScale::Own {
                            camera_for(&own_scale(s))
                        } else {
                            Camera {
                                ys: cam.ys * factor(s),
                                ..cam
                            }
                        };
                        study_draws(&mut self.draws, s, &study_frame, &cam, &study_view);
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
                        self.labels
                            .push(label(pw + 8.0, y, tick.label, Align::Left, t.text));
                    }

                    // Last price tag; grey when the data is not current (stale or
                    // disconnected), so an old price never looks live.
                    let last = drawn.bars.close[n - 1];
                    let last_up = n < 2 || last >= drawn.bars.close[n - 2];
                    let current = self.badge(self.now_ms).is_none_or(|b| b.current);
                    let ly = ps.y_of(last);
                    if (top..=top + height).contains(&ly) {
                        let (c, css) = match (current, last_up) {
                            (false, _) => ([0.541, 0.569, 0.627, 1.0], "#8a91a0"),
                            (true, true) => (t.up, t.up_css),
                            (true, false) => (t.down, t.down_css),
                        };
                        self.back.push(hline(ly, 0.0, pw, with_alpha(c, 0.35)));
                        self.labels.push(Label {
                            background: Some(css.into()),
                            bold: true,
                            font: 0,
                            ..label(
                                pw + 4.0,
                                ly,
                                axis_text(&ps, last, price_decimals),
                                Align::Left,
                                t.tag_text,
                            )
                        });
                    }
                    // The newest value of each compared symbol, clear of the price's tag.
                    let mut taken = vec![ly];
                    for s in &overlays {
                        let last = s.columns().first().and_then(|c| c.last()).copied();
                        let Some(v) = last.filter(|v| v.is_finite()) else {
                            continue;
                        };
                        let (y, text) = match s.scale {
                            StudyScale::Price => continue,
                            StudyScale::Compare => {
                                let v = v * factor(s);
                                (ps.y_of(v), axis_text(&ps, v, price_decimals))
                            }
                            StudyScale::Own => {
                                (own_scale(s).y_of(v), value_text(v, price_decimals.min(4)))
                            }
                        };
                        if !(top..=top + height).contains(&y) {
                            continue;
                        }
                        let step = if y >= ly { 18.0 } else { -18.0 };
                        let mut at = y;
                        while let Some(&t) = taken.iter().find(|&&t| (t - at).abs() < 17.9) {
                            at = t + step;
                        }
                        taken.push(at);
                        self.labels.push(Label {
                            background: Some(s.colors[0].clone().into()),
                            ..label(pw + 4.0, at, text, Align::Left, "#ffffff")
                        });
                    }
                    self.drawings.scale = Some(ps);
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
                            self.labels.push(label(
                                pw + 8.0,
                                y,
                                format::volume(q),
                                Align::Left,
                                t.text,
                            ));
                            q += step;
                        }
                    }
                    scales.push(Some(PaneScale::Volume(vb, vt, vol_max)));
                }
                PaneKind::Study(id) => {
                    let Some(s) = self.studies.iter().find(|s| s.id == id) else {
                        scales.push(None);
                        continue;
                    };
                    let guests = || self.studies.iter().filter(|g| g.host == Some(id));
                    let (lo, hi, pad) = match s.scale_def().range {
                        Some((lo, hi)) => (lo, hi, 0.04),
                        None => {
                            let (lo, hi) = std::iter::once(s)
                                .chain(guests())
                                .filter_map(|s| s.full_range(k, gf, gt))
                                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                                .unwrap_or((0.0, 1.0));
                            (lo, hi, 0.08)
                        }
                    };
                    let mut ps = PriceScale::fit_mode(
                        lo,
                        hi,
                        top + 24.0,
                        top + height - 8.0,
                        pad,
                        ScaleMode::Linear,
                        0.0,
                    );
                    ps.stretch(pane.zoom);
                    let cam = camera_for(&ps);
                    for &lv in s.scale_def().levels {
                        let y = ps.y_of(lv);
                        if (top..top + height).contains(&y) {
                            self.back.push(hline(y, 0.0, pw, t.border));
                        }
                    }
                    for s in std::iter::once(s).chain(guests()) {
                        study_draws(&mut self.draws, s, &study_frame, &cam, &study_view);
                    }
                    if s.def.id == crate::flow::CVD_CANDLES.id {
                        // Candles of the running delta.
                        let cols = s.columns();
                        let w = (self.time.spacing * k as f64 * 0.7).max(1.0);
                        for g in gf..gt.min(n.div_ceil(k)) {
                            let (a, b) = (g * k, ((g + 1) * k).min(n) - 1);
                            let fold = |c: usize, f: fn(f64, f64) -> f64| {
                                cols[c][a..=b].iter().copied().fold(f64::NAN, f)
                            };
                            let (o, c) = (cols[0][a], cols[3][b]);
                            if !o.is_finite() || !c.is_finite() {
                                continue;
                            }
                            let x = self.time.x_of((a + b) as f64 * 0.5);
                            let color = if c >= o { t.up } else { t.down };
                            let mut bar = |x0: f64, x1: f64, v0: f64, v1: f64| {
                                let (y0, y1) = (ps.y_of(v0.max(v1)), ps.y_of(v0.min(v1)));
                                let (y0, y1) = (y0.max(top), y1.min(top + height));
                                let (x0, x1) = (x0.max(0.0), x1.min(pw));
                                if y1 >= y0 && x1 > x0 {
                                    self.front.push(Rect {
                                        x: px(x0),
                                        y: px(y0),
                                        w: (px(x1) - px(x0)).max(1.0),
                                        h: (px(y1) - px(y0)).max(1.0),
                                        color,
                                    });
                                }
                            };
                            bar(x - 0.5, x + 0.5, fold(2, f64::min), fold(1, f64::max));
                            bar(x - w * 0.5, x + w * 0.5, o, c);
                        }
                    }
                    let grid = ps.grid(36.0, |p, step| {
                        if step >= 1e4 {
                            format::volume(p)
                        } else {
                            format::price(p, format::decimals_for_step(step))
                        }
                    });
                    for tick in grid {
                        let y = ps.y_of(tick.price);
                        if y < top + 8.0 || y > top + height - 6.0 {
                            continue;
                        }
                        self.back.push(hline(y, 0.0, pw, t.grid));
                        self.labels
                            .push(label(pw + 8.0, y, tick.label, Align::Left, t.text));
                    }
                    scales.push(Some(PaneScale::Study(ps)));
                }
            }
        }

        if let (Some(mp), Some(ps)) = (
            self.panes.iter().position(|p| p.kind == PaneKind::Price),
            self.drawings.scale,
        ) && n > 0
        {
            if let Some(plan) = &self.plan {
                crate::plan::draw(
                    plan,
                    &crate::plan::PlanFrame {
                        bars: &self.source.bars.time,
                        axis: &self.drawings.axis,
                        time: self.time,
                        price: ps,
                        top: rects[mp].0,
                        height: rects[mp].1,
                        width: pw,
                        dpr,
                        decimals: price_decimals,
                        up: t.up,
                        down: t.down,
                        text: t.text,
                    },
                    &mut self.back,
                    &mut self.labels,
                );
            }
            let frame = crate::profiles::ProfileFrame {
                source: &self.source.bars,
                time: self.time,
                from,
                to,
                price: ps,
                top: rects[mp].0,
                height: rects[mp].1,
                width: pw,
                dpr,
                offset: self.info.utc_offset_secs,
                decimals: price_decimals,
                text: t.text,
            };
            self.profiles.draw(&frame, &mut self.back, &mut self.labels);
            self.flow.draw(
                &frame,
                self.now_ms,
                &mut self.back,
                &mut self.front,
                &mut self.labels,
            );
        }

        // Separators between visible panes.
        for (pi, &(top, h)) in rects.iter().enumerate().skip(1) {
            if h > 0.0 && rects[..pi].iter().any(|r| r.1 > 0.0) {
                self.front.push(hline(top, 0.0, pw + self.axis_w, t.border));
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
                bold: tick.major,
                font: 0,
                ..label(
                    x,
                    ph + AXIS_H * 0.5,
                    tick.label.clone(),
                    Align::Center,
                    if tick.major { t.text_strong } else { t.text },
                )
            });
        }
        self.front.push(vline(pw, 0.0, ph + AXIS_H, t.border));
        self.front.push(hline(ph, 0.0, pw + self.axis_w, t.border));

        let canvas = base_view;
        if n == 0 {
            self.labels.push(label(
                pw * 0.5,
                ph * 0.5,
                "No data".into(),
                Align::Center,
                t.text,
            ));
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
        self.hover_time = hover.map(|i| self.source.bars.time[i] as f64);
        // A linked chart's crosshair: the bar containing that time.
        let linked = match (in_plot, self.linked_time) {
            (false, Some(t)) => {
                let times = &self.source.bars.time;
                let i = times.partition_point(|&x| (x as f64) <= t);
                (i > 0 && (i < n || t < times[n - 1] as f64 + self.drawings.axis.typical()))
                    .then(|| i - 1)
            }
            _ => None,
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
        self.drawings.decimals = price_decimals;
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
                Some(PaneScale::Study(ps)) => Some(value_text(ps.price_at(my), 2)),
                _ => None,
            };
            if let Some(text) = tag {
                self.labels.push(Label {
                    background: Some(t.tag_bg.into()),
                    ..label(pw + 4.0, my, text, Align::Left, t.tag_text)
                });
            }
            if let Some(i) = hover {
                self.labels.push(Label {
                    background: Some(t.tag_bg.into()),
                    ..label(
                        snap_x,
                        ph + AXIS_H * 0.5,
                        date_text(i),
                        Align::Center,
                        t.tag_text,
                    )
                });
            }
        }

        if let Some(i) = linked {
            let x = self.time.x_of(i as f64);
            if x >= 0.0 && x <= pw {
                self.front.push(vline(x, 0.0, ph, t.crosshair));
                self.labels.push(Label {
                    background: Some(t.tag_bg.into()),
                    ..label(
                        x,
                        ph + AXIS_H * 0.5,
                        date_text(i),
                        Align::Center,
                        t.tag_text,
                    )
                });
            }
        }

        // Data health: gaps as bands, suspect bars as marks along the bottom of the
        // main pane.
        if self.health.on {
            self.health.update(&self.source.bars, &self.drawings.axis);
            if let Some(mp) = self.panes.iter().position(|p| p.kind == PaneKind::Price)
                && rects[mp].1 > 0.0
            {
                let (top, h) = rects[mp];
                let (from, to) = self.time.visible(n);
                let sp = self.time.spacing;
                for issue in self.health.range(from, to) {
                    let x = self.time.x_of(issue.index as f64);
                    match issue.kind {
                        health::IssueKind::Gap { .. } => {
                            let x0 = self.time.x_of(issue.index as f64 - 1.0) + sp * 0.5;
                            let x1 = (x - sp * 0.5).max(x0 + 2.0);
                            let (x0, x1) = (x0.max(0.0), x1.min(pw));
                            self.back.push(Rect {
                                x: px(x0),
                                y: px(top),
                                w: (px(x1) - px(x0)).max(2.0),
                                h: px(top + h) - px(top),
                                color: [1.0, 0.6, 0.0, 0.10],
                            });
                        }
                        kind => {
                            let color = match kind {
                                health::IssueKind::Broken => [0.94, 0.33, 0.31, 0.95],
                                health::IssueKind::Split { .. } => [0.67, 0.28, 0.74, 0.95],
                                _ => [1.0, 0.6, 0.0, 0.95],
                            };
                            let s = 6.0f64.min(sp.max(3.0));
                            self.front.push(Rect {
                                x: px(x - s * 0.5),
                                y: px(top + h - s - 3.0),
                                w: px(s).max(2.0),
                                h: px(s).max(2.0),
                                color,
                            });
                        }
                    }
                }
            }
        }

        if let Some(mp) = self.panes.iter().position(|p| p.kind == PaneKind::Price)
            && let Some(price) = self.drawings.scale
            && rects[mp].1 > 0.0
        {
            let frame = crate::patterns::PatternFrame {
                bars: &self.source.bars,
                time: self.time,
                from,
                to,
                price,
                top: rects[mp].0,
                height: rects[mp].1,
                width: pw,
                dpr,
                hover: hover.or(linked),
                up: (t.up, t.up_css),
                down: (t.down, t.down_css),
                text: t.text,
            };
            self.patterns
                .draw(&frame, &mut self.back, &mut self.front, &mut self.labels);
        }

        // Horizontal reference/target price lines on the price pane.
        if !self.price_lines.is_empty()
            && let Some(mp) = self.panes.iter().position(|p| p.kind == PaneKind::Price)
            && let Some(Some(PaneScale::Price(ps))) = scales.get(mp)
            && rects[mp].1 > 0.0
        {
            let (top, h) = rects[mp];
            for pl in &self.price_lines {
                let y = ps.y_of(pl.price);
                if !(top..=top + h).contains(&y) {
                    continue;
                }
                let c = crate::theme::rgb(&pl.color).unwrap_or(t.crosshair);
                if pl.dashed {
                    let mut x = 0.0;
                    while x < pw {
                        let w = (pw - x).min(6.0);
                        self.back.push(Rect {
                            x: px(x),
                            y: px(y - 0.5),
                            w: px(w),
                            h: px(1.0),
                            color: [c[0], c[1], c[2], 0.85],
                        });
                        x += 10.0;
                    }
                } else {
                    self.back.push(hline(y, 0.0, pw, [c[0], c[1], c[2], 0.85]));
                }
                let tag = if pl.title.is_empty() {
                    axis_text(ps, pl.price, price_decimals)
                } else {
                    format!("{} {}", pl.title, axis_text(ps, pl.price, price_decimals))
                };
                self.labels.push(Label {
                    background: Some(pl.color.clone().into()),
                    ..label(pw + 4.0, y, tag, Align::Left, "#ffffff")
                });
            }
        }

        // Events: flags (vertical line + foot square), signal arrows, or shock dots.
        if !self.marks.is_empty()
            && let Some(mp) = self.panes.iter().position(|p| p.kind == PaneKind::Price)
            && rects[mp].1 > 0.0
        {
            let (top, h) = rects[mp];
            let ps_opt = match scales.get(mp) {
                Some(Some(PaneScale::Price(ps))) => Some(*ps),
                _ => None,
            };
            let times = &self.source.bars.time;
            let (from, to) = self.time.visible(n);
            let end = times.get(to).copied().unwrap_or(i64::MAX);
            let a = self
                .marks
                .partition_point(|m| m.time < times[from.min(n - 1)]);
            let shown: Vec<(usize, f64, &crate::Mark)> = self.marks[a..]
                .iter()
                .take_while(|m| m.time < end)
                .filter_map(|m| {
                    let i = times.partition_point(|&t| t <= m.time).checked_sub(1)?;
                    Some((i, self.time.x_of(i as f64), m))
                })
                .filter(|(_, x, _)| *x >= 0.0 && *x <= pw)
                .collect();
            // Text where it has room; always for the bar under the crosshair.
            let mut free = f64::NEG_INFINITY;
            for (i, x, m) in shown {
                let c = crate::theme::rgb(&m.color).unwrap_or(t.crosshair);
                let hovered = hover.is_some_and(|hi| (self.time.x_of(hi as f64) - x).abs() < 0.5);
                match m.kind {
                    crate::MarkKind::Flag => {
                        self.back.push(vline(x, top, h, [c[0], c[1], c[2], 0.35]));
                        self.front.push(Rect {
                            x: px(x - 3.0),
                            y: px(top + h - 9.0),
                            w: px(6.0),
                            h: px(6.0),
                            color: c,
                        });
                        if hovered || x > free {
                            self.labels.push(Label {
                                background: hovered.then(|| t.tag_bg.into()),
                                ..label(
                                    x + 6.0,
                                    top + h - 16.0,
                                    m.text.clone(),
                                    Align::Left,
                                    t.text_strong,
                                )
                            });
                            free = x + 14.0 + m.text.chars().count() as f64 * 7.0;
                        }
                    }
                    crate::MarkKind::ArrowUp
                    | crate::MarkKind::ArrowDown
                    | crate::MarkKind::Dot => {
                        let Some(ps) = ps_opt else { continue };
                        let anchor = m.price.unwrap_or_else(|| match m.kind {
                            crate::MarkKind::ArrowUp => self.source.bars.low[i],
                            _ => self.source.bars.high[i],
                        });
                        let y0 = ps.y_of(anchor);
                        let (cy, glyph, dy_lab) = match m.kind {
                            crate::MarkKind::ArrowUp => (y0 + 10.0, "▲", 14.0),
                            crate::MarkKind::ArrowDown => (y0 - 10.0, "▼", -14.0),
                            _ => (y0 - 8.0, "●", -12.0),
                        };
                        if !(top..=top + h).contains(&cy) {
                            continue;
                        }
                        self.labels.push(Label {
                            bold: true,
                            ..label(x, cy, glyph.into(), Align::Center, m.color.clone())
                        });
                        if !m.text.is_empty() && (hovered || x > free) {
                            self.labels.push(Label {
                                background: hovered.then(|| t.tag_bg.into()),
                                ..label(
                                    x,
                                    (cy + dy_lab).clamp(top + 8.0, top + h - 8.0),
                                    m.text.clone(),
                                    Align::Center,
                                    t.text_strong,
                                )
                            });
                            free = x + 12.0 + m.text.chars().count() as f64 * 6.5;
                        }
                    }
                }
            }
        }

        // Legend.
        let i = hover.or(linked).unwrap_or(n - 1);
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
            bold: true,
            font: 0,
            ..label(
                10.0,
                13.0,
                format!("{}  ·  {}{kind}", self.info.symbol, self.info.detail),
                Align::Left,
                t.text_strong,
            )
        });
        if let Some(b) = self.badge(self.now_ms) {
            self.labels.push(Label {
                bold: true,
                font: 0,
                ..label(14.0, 13.0, b.text, Align::After, b.color)
            });
        }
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
        self.labels.push(label(
            10.0,
            32.0,
            text,
            Align::Left,
            if up { t.up_css } else { t.down_css },
        ));
        if self.health.on {
            let notes: Vec<String> = self.health.at(i).map(|x| x.text()).collect();
            let (gaps, suspect) = self.health.counts();
            let text = if !notes.is_empty() && (hover.is_some() || linked.is_some()) {
                format!("⚠ {}", notes.join(" · "))
            } else if gaps + suspect > 0 {
                format!(
                    "Data: {gaps} gap{}, {suspect} suspect bar{}",
                    if gaps == 1 { "" } else { "s" },
                    if suspect == 1 { "" } else { "s" }
                )
            } else {
                "Data: no gaps or suspect bars found".into()
            };
            // Bottom left of the price pane, above the marks.
            let y = self
                .panes
                .iter()
                .position(|p| p.kind == PaneKind::Price)
                .map_or(ph - 20.0, |p| rects[p].0 + rects[p].1 - 20.0);
            self.labels.push(label(
                10.0,
                y,
                text,
                Align::Left,
                if notes.is_empty() { t.text } else { "#ff9800" },
            ));
        }

        // One legend line per indicator: title, then each output's value in its colour.
        let study_legend = |labels: &mut Vec<Label>, s: &Study, y: f64, decimals: usize| {
            labels.push(label(10.0, y, s.title(), Align::Left, t.text));
            // Outputs without a value here (e.g. Supertrend's inactive side) are left
            // out, unless none has one yet (warm-up).
            let any = s.columns().iter().any(|c| c[i].is_finite());
            for (o, col) in s.columns().iter().enumerate() {
                if any && !col[i].is_finite() {
                    continue;
                }
                let mut text = value_text(col[i], decimals);
                if s.scale == StudyScale::Compare
                    && let Some(b) = base_of(s)
                {
                    text = format!("{text}  {}", percent_text(col[i], b));
                }
                labels.push(label(8.0, y, text, Align::After, s.colors[o].clone()));
            }
        };
        for (row, s) in overlays.iter().enumerate() {
            let y = LEGEND_H + 7.0 + LEGEND_ROW * row as f64;
            study_legend(&mut self.labels, s, y, price_decimals.min(4));
        }
        for (pi, pane) in self.panes.iter().enumerate() {
            let (top, h) = rects[pi];
            if h <= 0.0 {
                continue;
            }
            match pane.kind {
                PaneKind::Volume => self.labels.push(label(
                    10.0,
                    top + 11.0,
                    format!("Volume  {}", format::volume(b.volume[i])),
                    Align::Left,
                    t.text,
                )),
                PaneKind::Study(id) => {
                    let own = self.studies.iter().filter(|s| s.id == id);
                    let guests = self.studies.iter().filter(|s| s.host == Some(id));
                    for (row, s) in own.chain(guests).enumerate() {
                        let y = top + 12.0 + LEGEND_ROW * row as f64;
                        study_legend(&mut self.labels, s, y, 2);
                    }
                }
                PaneKind::Price => {}
            }
        }
        canvas
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_legend_leaves_a_short_pane_to_the_prices() {
        assert_eq!(super::legend_room(2, 600.0), 82.0);
        assert_eq!(super::legend_room(5, 99.0), 33.0);
    }

    #[test]
    fn bodies_have_a_middle_pixel_and_fit_between_their_neighbours() {
        for i in 5..2000 {
            let bar = i as f64 * 0.1;
            let w = super::body_px(bar);
            assert_eq!(w % 2.0, 1.0, "{bar}");
            assert!(w <= bar.round().max(1.0), "{w} at {bar}");
            assert!(bar < 2.5 || w >= 3.0);
        }
    }
}
