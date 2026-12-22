//! Volume profiles and Market Profile on the price pane (docs/ARCHITECTURE.md section 18):
//! what is cached between frames, and the rectangles and labels of one frame.

use crate::{Align, Label};
use serde::Deserialize;
use speedycharts_model::profile::{
    Developing, Group, Profile, ProfilePyramid, Tpo, default_bin, developing, naked_pocs, nodes,
};
use speedycharts_model::{Bars, PriceScale, TimeScale, format, scale};
use speedycharts_render::Rect;
use std::collections::{HashMap, hash_map::Entry};

/// The profile at the right edge of the pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeProfile {
    #[default]
    Off,
    /// The bars on screen.
    Visible,
    /// The last `days` sessions, whatever is on screen.
    Composite,
}

/// One profile inside each session's time span.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionProfile {
    #[default]
    Off,
    Volume,
    /// Market Profile (TPO).
    Market,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grouping {
    /// The shortest of the others that is wide enough to read.
    #[default]
    Auto,
    Day,
    Week,
    Month,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileConfig {
    pub edge: EdgeProfile,
    /// Sessions in the composite profile.
    pub days: usize,
    pub sessions: SessionProfile,
    pub group: Grouping,
    /// Share of the total inside the value area.
    pub value_area: f64,
    /// Market Profile period, minutes.
    pub period_minutes: i64,
    /// Periods in the initial balance.
    pub initial_periods: u32,
    /// Extend POCs that no later session has traded.
    pub naked: bool,
    /// POC and value area as they stood at each bar.
    pub developing: bool,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            edge: EdgeProfile::Off,
            days: 20,
            sessions: SessionProfile::Off,
            group: Grouping::Auto,
            value_area: 0.7,
            period_minutes: 30,
            initial_periods: 2,
            naked: false,
            developing: false,
        }
    }
}

impl ProfileConfig {
    fn on(&self) -> bool {
        self.edge != EdgeProfile::Off
            || self.sessions != SessionProfile::Off
            || self.naked
            || self.developing
    }
}

const VALUE: [f32; 4] = [0.259, 0.58, 0.98, 0.42];
const OUTSIDE: [f32; 4] = [0.45, 0.52, 0.64, 0.24];
const POC: [f32; 4] = [0.96, 0.65, 0.14, 0.9];
const POC_CSS: &str = "#f5a623";
const INITIAL: [f32; 4] = [0.67, 0.28, 0.74, 0.9];
const SINGLE: [f32; 4] = [0.94, 0.33, 0.31, 0.7];

/// Narrowest session (CSS px) that shows its profile.
const MIN_WIDTH: f64 = 40.0;
/// Rows at least this high.
const ROW: f64 = 3.0;
/// Row and column size at which Market Profile shows letters.
const LETTER_ROW: f64 = 9.0;
const LETTER_COL: f64 = 7.0;

struct Cached {
    group: Group,
    groups: Vec<(usize, usize)>,
    volume: HashMap<usize, (Profile, (i64, i64, i64))>,
    tpo: HashMap<usize, Option<Tpo>>,
    developing: HashMap<usize, Vec<Developing>>,
    naked: Vec<(usize, i64)>,
}

#[derive(Default)]
pub(crate) struct Profiles {
    pub config: ProfileConfig,
    /// Finer bars than the chart's own, from the host.
    fine: Option<Bars>,
    pyramid: Option<ProfilePyramid>,
    cached: Option<Cached>,
    /// First bar of the chart's own series that changed since the last frame.
    changed: Option<usize>,
}

/// One frame's geometry, from the layout.
pub(crate) struct ProfileFrame<'a> {
    pub source: &'a Bars,
    pub time: TimeScale,
    /// Visible bars of the source.
    pub from: usize,
    pub to: usize,
    pub price: PriceScale,
    pub top: f64,
    pub height: f64,
    pub width: f64,
    pub dpr: f64,
    pub offset: i64,
    pub decimals: usize,
    pub text: &'static str,
}

impl ProfileFrame<'_> {
    pub(crate) fn rect(&self, x0: f64, x1: f64, y0: f64, y1: f64, color: [f32; 4]) -> Option<Rect> {
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        let (y0, y1) = (y0.max(self.top), y1.min(self.top + self.height));
        let (x0, x1) = (x0.max(0.0), x1.min(self.width));
        let px = |v: f64| (v * self.dpr).round() as f32;
        (y1 > y0 && x1 > x0).then(|| Rect {
            x: px(x0),
            y: px(y0),
            w: (px(x1) - px(x0)).max(1.0),
            h: (px(y1) - px(y0)).max(1.0),
            color,
        })
    }

    pub(crate) fn y(&self, row: i64, bin: f64) -> f64 {
        self.price.y_of(row as f64 * bin)
    }

    /// Index of the first bar at or after `time`.
    pub(crate) fn index(&self, time: i64) -> usize {
        self.source.time.partition_point(|&t| t < time)
    }

    /// How many times to double the bin so rows are at least `min` px high.
    pub(crate) fn shift(&self, bin: f64, min: f64) -> u32 {
        let mid = self.price.price_at(self.top + self.height * 0.5);
        let h = (self.price.y_of(mid) - self.price.y_of(mid + bin)).abs();
        if h <= 0.0 || !h.is_finite() {
            return 0;
        }
        (min / h).log2().ceil().clamp(0.0, 40.0) as u32
    }

    /// Rows of a volume profile, drawn from `x0` towards `x0 + len` (negative: left).
    pub(crate) fn rows(
        &self,
        out: &mut Vec<Rect>,
        p: &Profile,
        bin: f64,
        area: (i64, i64, i64),
        x0: f64,
        len: f64,
    ) {
        let shift = self.shift(bin, ROW);
        let m = p.merged(shift);
        let max = m.qty.iter().copied().fold(0.0, f64::max);
        if max <= 0.0 {
            return;
        }
        let size = bin * (1u64 << shift) as f64;
        let gap = 0.5 / self.dpr;
        for (i, &q) in m.qty.iter().enumerate() {
            if q <= 0.0 {
                continue;
            }
            let row = m.first + i as i64;
            let inside = row >= area.1 >> shift && row <= area.2 >> shift;
            let color = if row == area.0 >> shift {
                [POC[0], POC[1], POC[2], 0.6]
            } else if inside {
                VALUE
            } else {
                OUTSIDE
            };
            let x1 = x0 + len * q / max;
            out.extend(self.rect(
                x0.min(x1),
                x0.max(x1),
                self.y(row + 1, size) + gap,
                self.y(row, size) - gap,
                color,
            ));
        }
    }

    pub(crate) fn line(&self, x0: f64, x1: f64, y: f64, color: [f32; 4]) -> Option<Rect> {
        let mut r = self.rect(x0, x1, y - 0.5, y + 0.5, color)?;
        r.h = 1.0;
        Some(r)
    }
}

fn label(x: f64, y: f64, text: String, align: Align, color: &'static str) -> Label {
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

/// How exact a volume profile from these bars is, in words.
fn accuracy(bars: &Bars) -> String {
    let secs = scale::median_interval(&bars.time) as i64;
    match secs {
        ..60 => format!("{secs}s bars, close"),
        60..3600 => format!("{}m bars, approximate", secs / 60),
        3600..86_400 => format!("{}h bars, rough", secs / 3600),
        _ => "daily bars, rough".into(),
    }
}

impl Profiles {
    pub fn set_config(&mut self, mut c: ProfileConfig) {
        c.value_area = if c.value_area.is_finite() {
            c.value_area.clamp(0.05, 1.0)
        } else {
            0.7
        };
        c.period_minutes = c.period_minutes.clamp(1, 1440);
        c.days = c.days.clamp(1, 5000);
        if c != self.config {
            self.config = c;
            self.cached = None;
        }
    }

    /// Another series is on the chart.
    pub fn reset(&mut self) {
        let config = std::mem::take(&mut self.config);
        *self = Profiles {
            config,
            ..Default::default()
        };
    }

    pub fn set_fine(&mut self, bars: Option<Bars>) {
        self.fine = bars.filter(|b| !b.is_empty());
        self.pyramid = None;
        self.cached = None;
    }

    /// The chart's own bars changed from this one on.
    pub fn changed(&mut self, from: usize) {
        self.changed = Some(self.changed.map_or(from, |c| c.min(from)));
    }

    /// Bring the caches up to date with the bars.
    fn sync(&mut self, source: &Bars, offset: i64) {
        let changed = self.changed.take();
        if let (Some(fine), Some(_)) = (self.fine.as_mut(), changed) {
            // The chart's newer bars continue the finer ones, from the chart bar in
            // which the finer ones end.
            let end = fine.time[fine.len() - 1];
            let i = source.time.partition_point(|&t| t <= end).saturating_sub(1);
            if i + 1 < source.len() {
                let mut tail = Bars::default();
                for k in i..source.len() {
                    tail.push(
                        source.time[k],
                        source.open[k],
                        source.high[k],
                        source.low[k],
                        source.close[k],
                        source.volume[k],
                    );
                }
                let from = fine.splice_tail(&tail);
                self.update(from);
            }
        } else if let Some(from) = changed {
            self.pyramid = self.pyramid.take().map(|mut p| {
                let first = p.update_from(source, from);
                if let Some(c) = &mut self.cached {
                    c.forget(&p, first, &self.config);
                }
                p
            });
        }
        if self.pyramid.is_none() {
            let bars = self.fine.as_ref().unwrap_or(source);
            self.pyramid = Some(ProfilePyramid::new(bars, default_bin(bars), offset));
            self.cached = None;
        }
    }

    fn update(&mut self, from: usize) {
        let (Some(p), Some(fine)) = (&mut self.pyramid, &self.fine) else {
            return;
        };
        let first = p.update_from(fine, from);
        if let Some(c) = &mut self.cached {
            c.forget(p, first, &self.config);
        }
    }

    /// Add this frame's profiles. `back` is drawn behind the candles.
    pub fn draw(&mut self, f: &ProfileFrame, back: &mut Vec<Rect>, labels: &mut Vec<Label>) {
        if !self.config.on() || f.source.is_empty() || f.height <= 0.0 {
            // Off: the caches are rebuilt when it is next shown.
            if self.changed.take().is_some() {
                self.pyramid = None;
                self.cached = None;
            }
            return;
        }
        self.sync(f.source, f.offset);
        let config = &self.config;
        let bars = self.fine.as_ref().unwrap_or(f.source);
        let p = self.pyramid.as_ref().expect("built by sync");
        let bin = p.bin;

        // Session spans on screen, at the grouping that is wide enough.
        let day_px = {
            let days = p.sessions.len().max(1) as f64;
            f.source.len() as f64 / days * f.time.spacing
        };
        let group = match config.group {
            Grouping::Day => Group::Day,
            Grouping::Week => Group::Week,
            Grouping::Month => Group::Month,
            Grouping::Auto if day_px >= MIN_WIDTH => Group::Day,
            Grouping::Auto if day_px * 5.0 >= MIN_WIDTH => Group::Week,
            Grouping::Auto => Group::Month,
        };
        if self.cached.as_ref().is_none_or(|c| c.group != group) {
            self.cached = Some(Cached::new(p, group, config));
        }
        let cache = self.cached.as_mut().expect("just made");
        let t0 = f.source.time[f.from.min(f.source.len() - 1)];
        let t1 = f.source.time.get(f.to).copied().unwrap_or(i64::MAX);
        let span = |g: &(usize, usize)| {
            let start = bars.time[p.sessions[g.0].from];
            let a = f.index(start);
            // A chart bar can start before the finer bar it holds.
            let a = if f.source.time.get(a) == Some(&start) {
                a
            } else {
                a.saturating_sub(1)
            };
            let b = match p.sessions.get(g.1) {
                Some(s) => f.index(bars.time[s.from]),
                None => f.source.len(),
            }
            .max(a + 1);
            let x = |i: usize| f.time.x_of(i as f64 - 0.5);
            (a, b, x(a), x(b))
        };
        let shown: Vec<usize> = {
            let first = cache
                .groups
                .partition_point(|g| bars.time[p.sessions[g.1 - 1].to - 1] < t0);
            (first..cache.groups.len())
                .take_while(|&g| bars.time[p.sessions[cache.groups[g].0].from] < t1)
                .collect()
        };

        let mut notes: Vec<String> = Vec::new();
        let has_volume = p.sessions_profile(0, p.sessions.len().min(256)).total() > 0.0
            || bars.volume.iter().any(|&v| v > 0.0);
        let wide = shown.first().is_some_and(|&g| {
            let (_, _, a, b) = span(&cache.groups[g.min(cache.groups.len() - 1)]);
            b - a >= MIN_WIDTH * 0.5
        }) || shown.len() > 1 && {
            let (_, _, a, b) = span(&cache.groups[shown[1]]);
            b - a >= MIN_WIDTH * 0.5
        };

        // Profiles inside their sessions.
        if wide && config.sessions == SessionProfile::Volume {
            for &g in &shown {
                let (a, b) = cache.groups[g];
                let (_, _, x0, x1) = span(&cache.groups[g]);
                let Some((profile, area)) = cache.volume(p, g, (a, b), config) else {
                    continue;
                };
                let len = (x1 - x0) * 0.86;
                f.rows(back, profile, bin, *area, x0 + 1.0, len);
                let y = f.price.y_of((area.0 as f64 + 0.5) * bin);
                back.extend(f.line(x0, x1, y, POC));
                for edge in [area.1 as f64, area.2 as f64 + 1.0] {
                    back.extend(f.line(x0, x1, f.price.y_of(edge * bin), VALUE));
                }
            }
        }
        if wide && config.sessions == SessionProfile::Market {
            let daily = scale::median_interval(&bars.time) >= 43_200.0;
            if daily {
                notes.push("Market Profile needs intraday bars".into());
            } else {
                for &g in &shown {
                    let (_, _, x0, x1) = span(&cache.groups[g]);
                    let tpo = cache.tpo(bars, p, g, config);
                    if let Some(t) = tpo {
                        draw_tpo(f, t, bin, config, (x0, x1), back, labels);
                    }
                }
                notes.push(format!(
                    "Market Profile · {}-minute periods · {}",
                    config.period_minutes,
                    if scale::median_interval(&bars.time) <= 60.0 {
                        "exact ranges"
                    } else {
                        "ranges from longer bars, approximate"
                    }
                ));
            }
        }
        if wide && config.developing && has_volume {
            for &g in &shown {
                let (a, b, ..) = span(&cache.groups[g]);
                let steps = cache.developing(bars, p, g, f.source, (a, b), config);
                for (i, d) in steps.iter().enumerate() {
                    let x0 = f.time.x_of((a + i) as f64 - 0.5);
                    let x1 = x0 + f.time.spacing;
                    let y = |v: f64| f.price.y_of(v * bin);
                    back.extend(f.line(x0, x1, y(d.poc as f64 + 0.5), POC));
                    back.extend(f.line(x0, x1, y(d.low as f64), VALUE));
                    back.extend(f.line(x0, x1, y(d.high as f64 + 1.0), VALUE));
                }
            }
        }
        if config.naked && has_volume {
            for &(g, poc) in &cache.naked {
                let (_, _, _, x) = span(&cache.groups[g]);
                let y = f.price.y_of((poc as f64 + 0.5) * bin);
                if y > f.top && y < f.top + f.height {
                    back.extend(f.line(x, f.width, y, [POC[0], POC[1], POC[2], 0.55]));
                }
            }
        }

        // The profile at the right edge.
        let edge = match config.edge {
            EdgeProfile::Off => None,
            EdgeProfile::Visible => {
                let a = bars.time.partition_point(|&t| t < t0);
                let b = bars.time.partition_point(|&t| t < t1);
                Some((p.range(bars, a, b), "Visible range".to_string()))
            }
            EdgeProfile::Composite => {
                let n = p.sessions.len();
                let days = config.days.min(n);
                Some((
                    p.sessions_profile(n - days, n),
                    format!("Last {days} session{}", if days == 1 { "" } else { "s" }),
                ))
            }
        };
        if let Some((profile, name)) = edge
            && let Some(area) = profile.value_area(config.value_area)
        {
            f.rows(back, &profile, bin, area, f.width, -f.width * 0.24);
            let marks = [
                ("POC", (area.0 as f64 + 0.5) * bin, POC, POC_CSS),
                ("VAH", (area.2 + 1) as f64 * bin, VALUE, f.text),
                ("VAL", area.1 as f64 * bin, VALUE, f.text),
            ];
            let mut last = f64::NEG_INFINITY;
            for (what, price, color, css) in marks {
                let y = f.price.y_of(price);
                if y < f.top + 6.0 || y > f.top + f.height - 6.0 {
                    continue;
                }
                back.extend(f.line(f.width * 0.76, f.width, y, color));
                if (y - last).abs() > 13.0 {
                    labels.push(label(
                        f.width * 0.76 - 6.0,
                        y,
                        format!("{what} {}", format::price(price, f.decimals)),
                        Align::Right,
                        css,
                    ));
                    last = y;
                }
            }
            // High- and low-volume nodes: short ticks at the pane's edge.
            let shift = f.shift(bin, 6.0);
            let size = bin * (1u64 << shift) as f64;
            let (high, low) = nodes(&profile.merged(shift));
            for (rows, color) in [(high, POC), (low, INITIAL)] {
                for r in rows {
                    let y = (f.y(r, size) + f.y(r + 1, size)) * 0.5;
                    back.extend(f.rect(f.width - 5.0, f.width, y - 1.0, y + 1.0, color));
                }
            }
            notes.push(name);
        }
        if !has_volume {
            notes.push("no volume in this series".into());
        } else if config.edge != EdgeProfile::Off
            || config.sessions == SessionProfile::Volume
            || config.developing
            || config.naked
        {
            notes.push(format!(
                "volume from {} · value area {:.0}%",
                accuracy(bars),
                config.value_area * 100.0
            ));
        }
        labels.push(label(
            f.width - 8.0,
            f.top + 13.0,
            notes.join(" · "),
            Align::Right,
            f.text,
        ));
    }
}

impl Cached {
    fn new(p: &ProfilePyramid, group: Group, config: &ProfileConfig) -> Self {
        let groups = p.groups(group);
        let naked = if config.naked {
            naked_pocs(p, &groups)
        } else {
            Vec::new()
        };
        Cached {
            group,
            groups,
            volume: HashMap::new(),
            tpo: HashMap::new(),
            developing: HashMap::new(),
            naked,
        }
    }

    /// Sessions from `first` on changed.
    fn forget(&mut self, p: &ProfilePyramid, first: usize, config: &ProfileConfig) {
        self.groups = p.groups(self.group);
        let g = self.groups.partition_point(|&(_, b)| b <= first);
        self.volume.retain(|&k, _| k < g);
        self.tpo.retain(|&k, _| k < g);
        self.developing.retain(|&k, _| k < g);
        if config.naked {
            self.naked = naked_pocs(p, &self.groups);
        }
    }

    fn volume(
        &mut self,
        p: &ProfilePyramid,
        g: usize,
        (a, b): (usize, usize),
        config: &ProfileConfig,
    ) -> Option<&(Profile, (i64, i64, i64))> {
        if let Entry::Vacant(e) = self.volume.entry(g) {
            let profile = p.sessions_profile(a, b);
            let area = profile.value_area(config.value_area)?;
            e.insert((profile, area));
        }
        self.volume.get(&g)
    }

    fn tpo(
        &mut self,
        bars: &Bars,
        p: &ProfilePyramid,
        g: usize,
        config: &ProfileConfig,
    ) -> Option<&Tpo> {
        let (a, b) = self.groups[g];
        self.tpo
            .entry(g)
            .or_insert_with(|| {
                Tpo::of_bars(
                    bars,
                    p.sessions[a].from,
                    p.sessions[b - 1].to,
                    p.bin,
                    config.period_minutes * 60,
                    config.initial_periods,
                )
            })
            .as_ref()
    }

    fn developing(
        &mut self,
        bars: &Bars,
        p: &ProfilePyramid,
        g: usize,
        source: &Bars,
        (a, b): (usize, usize),
        config: &ProfileConfig,
    ) -> &[Developing] {
        let from = p.sessions[self.groups[g].0].from;
        self.developing.entry(g).or_insert_with(|| {
            let end = p.sessions[self.groups[g].1 - 1].to;
            let steps = (a..b).map(|i| match source.time.get(i + 1) {
                Some(&t) if i + 1 < b => bars.time.partition_point(|&x| x < t),
                _ => end,
            });
            developing(bars, from, steps, p.bin, config.value_area)
        })
    }
}

fn draw_tpo(
    f: &ProfileFrame,
    t: &Tpo,
    bin: f64,
    config: &ProfileConfig,
    (x0, x1): (f64, f64),
    back: &mut Vec<Rect>,
    labels: &mut Vec<Label>,
) {
    let area = t.profile().value_area(config.value_area);
    let Some(area) = area else { return };
    let room = (x1 - x0) * 0.92;
    let columns = |shift: u32| {
        t.merged(shift)
            .1
            .iter()
            .map(|p| p.count_ones())
            .max()
            .unwrap_or(1) as f64
    };
    // Letters if there is room for them, blocks otherwise.
    let mut shift = f.shift(bin, LETTER_ROW);
    let letters = room / columns(shift) >= LETTER_COL;
    if !letters {
        shift = f.shift(bin, ROW);
    }
    let (first, rows) = t.merged(shift);
    let col = (room / columns(shift)).min(if letters { 9.0 } else { 7.0 });
    let size = bin * (1u64 << shift) as f64;
    for (i, &periods) in rows.iter().enumerate() {
        let row = first + i as i64;
        let (y0, y1) = (f.y(row + 1, size), f.y(row, size));
        let n = periods.count_ones();
        if n == 0 || y1 < f.top || y0 > f.top + f.height {
            continue;
        }
        let inside = row >= area.1 >> shift && row <= area.2 >> shift;
        let color = if row == area.0 >> shift {
            [POC[0], POC[1], POC[2], 0.45]
        } else if inside {
            [VALUE[0], VALUE[1], VALUE[2], 0.32]
        } else {
            OUTSIDE
        };
        back.extend(f.rect(
            x0 + 2.0,
            x0 + 2.0 + col * n as f64,
            y0 + 0.5,
            y1 - 0.5,
            color,
        ));
        if letters {
            let mid = (y0 + y1) * 0.5;
            if mid > f.top + 4.0 && mid < f.top + f.height - 4.0 {
                let mut k = 0;
                let mut rest = periods;
                while rest != 0 {
                    let p = rest.trailing_zeros();
                    rest &= rest - 1;
                    labels.push(Label {
                        font: 9 * 4,
                        ..label(
                            x0 + 2.0 + col * (k as f64 + 0.5),
                            mid,
                            Tpo::letter(p).to_string(),
                            Align::Center,
                            f.text,
                        )
                    });
                    k += 1;
                }
            }
        }
    }
    // Initial balance along the left edge; open and close; single prints; poor ends.
    if t.initial.0 <= t.initial.1 {
        back.extend(f.rect(
            x0,
            x0 + 1.5,
            f.y(t.initial.1 + 1, bin),
            f.y(t.initial.0, bin),
            INITIAL,
        ));
    }
    let mid = |b: i64| f.price.y_of((b as f64 + 0.5) * bin);
    back.extend(f.rect(x0, x0 + 6.0, mid(t.open) - 1.0, mid(t.open) + 1.0, POC));
    let close = mid(t.close);
    back.extend(f.rect(x1 - 7.0, x1 - 1.0, close - 1.0, close + 1.0, POC));
    for (lo, hi) in t.single_prints() {
        let x = x0 + 3.0 + col;
        back.extend(f.rect(x, x + 2.0, f.y(hi + 1, bin), f.y(lo, bin), SINGLE));
    }
    let (high, low) = t.poor();
    let end = t.first + t.periods.len() as i64;
    for (poor, y) in [(high, f.y(end, bin)), (low, f.y(t.first, bin))] {
        if poor {
            back.extend(f.line(x0, x0 + (x1 - x0) * 0.5, y, SINGLE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::{ScaleMode, synthetic};
    use std::time::Instant;

    fn frame(source: &Bars, from: usize, to: usize) -> ProfileFrame<'_> {
        let (lo, hi) = source.price_range(from, to).unwrap();
        let width = 1200.0;
        let spacing = width / (to - from) as f64;
        ProfileFrame {
            source,
            time: TimeScale {
                spacing,
                right: to as f64 - 0.5,
                width,
            },
            from,
            to,
            price: PriceScale::fit_mode(lo, hi, 0.0, 700.0, 0.05, ScaleMode::Linear, 0.0),
            top: 0.0,
            height: 700.0,
            width,
            dpr: 1.0,
            offset: 19_800,
            decimals: 2,
            text: "#888888",
        }
    }

    fn state(json: &str) -> Profiles {
        let mut p = Profiles::default();
        p.set_config(serde_json::from_str(json).unwrap());
        p
    }

    #[test]
    fn every_kind_draws_inside_the_pane() {
        let bars = synthetic::intraday_minutes(375 * 30, 1000.0, 2);
        for cfg in [
            r#"{"edge":"visible"}"#,
            r#"{"edge":"composite","days":5}"#,
            r#"{"sessions":"volume","naked":true,"developing":true}"#,
            r#"{"sessions":"market"}"#,
            r#"{"sessions":"market","group":"week"}"#,
        ] {
            for (a, b) in [
                (0, 375 * 30),
                (375 * 20, 375 * 23),
                (375 * 29 + 5, 375 * 30),
            ] {
                let (mut rects, mut labels) = (Vec::new(), Vec::new());
                state(cfg).draw(&frame(&bars, a, b), &mut rects, &mut labels);
                assert!(!rects.is_empty(), "{cfg} {a}..{b}");
                assert!(rects.iter().all(|r| r.x >= 0.0
                    && r.y >= 0.0
                    && r.x + r.w <= 1201.0
                    && r.y + r.h <= 701.0));
                assert!(!labels.last().unwrap().text.is_empty());
            }
        }
        let (mut rects, mut labels) = (Vec::new(), Vec::new());
        Profiles::default().draw(&frame(&bars, 0, 400), &mut rects, &mut labels);
        assert!(rects.is_empty() && labels.is_empty());
    }

    #[test]
    fn letters_show_when_there_is_room() {
        let bars = synthetic::intraday_minutes(375 * 4, 1000.0, 2);
        let (mut rects, mut labels) = (Vec::new(), Vec::new());
        state(r#"{"sessions":"market"}"#).draw(
            &frame(&bars, 375, 375 * 3),
            &mut rects,
            &mut labels,
        );
        assert!(labels.iter().any(|l| l.text == "A"));
        assert!(labels.iter().any(|l| l.text == "M")); // 09:15 + 12 × 30 min
        assert!(labels.last().unwrap().text.contains("exact"));
    }

    #[test]
    fn finer_bars_are_used_and_live_bars_continue_them() {
        let minutes = synthetic::intraday_minutes(375 * 5, 1000.0, 2);
        let session = speedycharts_feed::Session::nse();
        let five = speedycharts_feed::resample(
            &minutes,
            speedycharts_feed::Interval::Minutes(5),
            &session,
        );
        let cut = |b: &Bars, n: usize| {
            let mut out = Bars::default();
            for i in 0..n {
                out.push(
                    b.time[i],
                    b.open[i],
                    b.high[i],
                    b.low[i],
                    b.close[i],
                    b.volume[i],
                );
            }
            out
        };
        let mut p = state(r#"{"edge":"visible"}"#);
        p.set_fine(Some(cut(&minutes, 375 * 4 + 7)));
        let draw = |p: &mut Profiles, b: &Bars| {
            let (mut rects, mut labels) = (Vec::new(), Vec::new());
            p.draw(&frame(b, 0, b.len()), &mut rects, &mut labels);
            labels.last().unwrap().text.clone()
        };
        assert!(draw(&mut p, &cut(&five, 75 * 4 + 2)).contains("1m bars"));
        // Three more five-minute bars arrive; no volume is lost or counted twice.
        p.changed(75 * 4 + 1);
        draw(&mut p, &cut(&five, 75 * 4 + 5));
        let want: f64 = five.volume[..75 * 4 + 5].iter().sum();
        let got = p.pyramid.as_ref().unwrap().sessions_profile(0, 99).total();
        assert!((got - want).abs() < 1e-6 * want, "{got} {want}");
    }

    /// Ten years of minutes: panning a visible-range profile must fit in a frame. The
    /// limit is loose because tests run unoptimised, next to others.
    #[test]
    fn ten_years_of_minutes_pan_quickly() {
        let bars = synthetic::intraday_minutes(930_000, 1000.0, 2);
        let mut p = state(r#"{"edge":"visible"}"#);
        let (mut rects, mut labels) = (Vec::new(), Vec::new());
        p.draw(&frame(&bars, 0, 900_000), &mut rects, &mut labels);
        let mut times: Vec<f64> = (0..60)
            .map(|i| {
                rects.clear();
                labels.clear();
                let f = frame(&bars, i * 97, 900_000 + i * 131);
                let t = Instant::now();
                p.draw(&f, &mut rects, &mut labels);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("pan: median {:.2} ms, worst {:.2} ms", times[30], times[59]);
        assert!(times[30] < 20.0, "{times:?}");
    }
}
