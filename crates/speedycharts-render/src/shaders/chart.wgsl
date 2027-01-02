// Chart pipelines: bars and volume (instanced from bar chunks), and flat rectangles
// in pixel space (grid, crosshair, separators).
//
// Bars are uploaded once. Panning and zooming change only the View uniforms. Each chunk
// stores positions relative to its first bar and prices relative to its own origin,
// and gets its own View, so f32 never sees large values (docs/ARCHITECTURE.md 5.3, 5.5).

struct View {
    // clip_x = index * xform.x + xform.y ; clip_y = rel_price * xform.z + xform.w
    xform: vec4<f32>,
    // body half-width, column half-width (volume, histograms), minimum body height (all
    // clip units), volume y scale
    widths: vec4<f32>,
    // volume y base (clip), canvas width px, canvas height px, plot layers + 1
    misc: vec4<f32>,
    up: vec4<f32>,
    down: vec4<f32>,
    vol_up: vec4<f32>,
    vol_down: vec4<f32>,
    // bar style (0 candles, 1 hollow, 2 OHLC), OHLC line half-width (clip x),
    // OHLC tick thickness (clip y), fill mode (0 area gradient, 1 baseline)
    style: vec4<f32>,
    // line half-thickness (px), viewport width (px), viewport height (px), fill base (clip y)
    line: vec4<f32>,
    line_color: vec4<f32>,
    fill_top: vec4<f32>,
    fill_bottom: vec4<f32>,
    // 1 for a log axis, chunk value origin; for series draws, bar-index step between
    // points and bar index of the draw's first point (chunk coordinates)
    yaxis: vec4<f32>,
};

@group(0) @binding(0) var<uniform> v: View;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

// Value (relative to the chunk origin) to clip y. On a log axis xform.z/w map
// ln(price); the origin is added back first, in f32, which is plenty for log charts.
fn ymap(r: f32) -> f32 {
    if (v.yaxis.x > 0.5) {
        return log(max(r + v.yaxis.y, 1e-20)) * v.xform.z + v.xform.w;
    }
    return r * v.xform.z + v.xform.w;
}

// Bars stand on whole device pixels: edges between pixels would be smoothed into blurs.

// The middle of the pixel a clip x falls in.
fn mid_px(x: f32) -> f32 {
    return (floor((x + 1.0) * 0.5 * v.line.y) + 0.5) / v.line.y * 2.0 - 1.0;
}

// A half-width (clip x) that makes the bar an odd number of pixels wide, so that it
// has a middle pixel for the wick.
fn odd_half(hw: f32) -> f32 {
    return (2.0 * floor(max(hw * v.line.y - 0.4, 0.0) * 0.5) + 1.0) / v.line.y;
}

// Clip x to the nearest edge between pixels.
fn edge_x(x: f32) -> f32 {
    return round((x + 1.0) * 0.5 * v.line.y) / v.line.y * 2.0 - 1.0;
}

// Left and right (clip x) of a column around `cx`.
fn column(cx: f32) -> vec2<f32> {
    let l = edge_x(cx - v.widths.y);
    return vec2<f32>(l, max(edge_x(cx + v.widths.y), l + 2.0 / v.line.y));
}

// Clip y to the nearest edge between pixels.
fn edge_y(y: f32) -> f32 {
    return 1.0 - round((1.0 - y) * 0.5 * v.line.z) / v.line.z * 2.0;
}

// Two triangles: (0,0) (1,0) (0,1) / (0,1) (1,0) (1,1)
fn corner(k: u32) -> vec2<f32> {
    switch k {
        case 0u: { return vec2<f32>(0.0, 0.0); }
        case 1u: { return vec2<f32>(1.0, 0.0); }
        case 2u: { return vec2<f32>(0.0, 1.0); }
        case 3u: { return vec2<f32>(0.0, 1.0); }
        case 4u: { return vec2<f32>(1.0, 0.0); }
        default: { return vec2<f32>(1.0, 1.0); }
    }
}

// Up to six quads (36 vertices) per bar; quads a style does not use collapse to nothing.
// Returns x0, x1, y0, y1 in clip space.
fn bar_quad(q: u32, cx: f32, o: f32, h: f32, l: f32, c: f32) -> vec4<f32> {
    let none = vec4<f32>(cx, cx, 0.0, 0.0);
    let kind = u32(v.style.x + 0.5);
    let bw = odd_half(v.widths.x); // body half-width
    let ww = 1.0 / v.line.y;       // wick half-width (half a device pixel)
    let top = max(o, c);
    let bot = min(o, c);
    if (kind == 2u) {
        // OHLC: high-low line, open tick to the left, close tick to the right.
        let lw = odd_half(v.style.y);
        let th = v.style.z * 0.5;
        switch q {
            case 0u: { return vec4<f32>(cx - lw, cx + lw, l, h); }
            case 1u: { return vec4<f32>(cx - bw, cx, o - th, o + th); }
            case 2u: { return vec4<f32>(cx, cx + bw, c - th, c + th); }
            default: { return none; }
        }
    }
    if (kind == 1u && c >= o) {
        // Hollow rising bar: wicks above and below, and a one-pixel outline.
        let bx = 2.0 * ww;
        let by = v.widths.z;
        switch q {
            case 0u: { return vec4<f32>(cx - ww, cx + ww, top, h); }
            case 1u: { return vec4<f32>(cx - ww, cx + ww, l, bot); }
            case 2u: { return vec4<f32>(cx - bw, cx - bw + bx, bot, top); }
            case 3u: { return vec4<f32>(cx + bw - bx, cx + bw, bot, top); }
            case 4u: { return vec4<f32>(cx - bw, cx + bw, top - by, top); }
            default: { return vec4<f32>(cx - bw, cx + bw, bot, bot + by); }
        }
    }
    // Filled candle: body and wick.
    switch q {
        case 0u: { return vec4<f32>(cx - bw, cx + bw, bot, top); }
        case 1u: { return vec4<f32>(cx - ww, cx + ww, l, h); }
        default: { return none; }
    }
}

@vertex
fn vs_candle(
    @builtin(vertex_index) vi: u32,
    @location(0) idx: f32,
    @location(1) ohlc: vec4<f32>,
) -> VOut {
    let cx = mid_px(idx * v.xform.x + v.xform.y);
    let y = vec4<f32>(ymap(ohlc.x), ymap(ohlc.y), ymap(ohlc.z), ymap(ohlc.w));
    var r = bar_quad(vi / 6u, cx, y.x, y.y, y.z, y.w);
    // Never thinner than one device pixel, so doji and flat bars stay visible.
    if (r.y > r.x) {
        r.z = edge_y(r.z);
        r.w = max(edge_y(r.w), r.z + 2.0 / v.line.z);
    }
    let k = corner(vi % 6u);
    var out: VOut;
    out.pos = vec4<f32>(mix(r.x, r.y, k.x), mix(r.z, r.w, k.y), 0.0, 1.0);
    out.color = select(v.down, v.up, ohlc.w >= ohlc.x);
    return out;
}

@vertex
fn vs_volume(
    @builtin(vertex_index) vi: u32,
    @location(0) idx: f32,
    @location(1) ohlc: vec4<f32>,
    @location(2) vol: f32,
) -> VOut {
    let x = column(idx * v.xform.x + v.xform.y);
    let y0 = edge_y(v.misc.x);
    let y1 = max(edge_y(vol * v.widths.w + v.misc.x), y0 + 2.0 / v.line.z);
    let k = corner(vi % 6u);
    var out: VOut;
    out.pos = vec4<f32>(mix(x.x, x.y, k.x), mix(y0, y1, k.y), 0.0, 1.0);
    out.color = select(v.vol_down, v.vol_up, ohlc.w >= ohlc.x);
    return out;
}

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Signed perpendicular distance from line centre (px).
    @location(1) across: f32,
    // Half-width of the stroke (px).
    @location(2) @interpolate(flat) hw: f32,
};

// Line stroke: one quad per segment, a.xy -> b.xy, widened in pixel space with
// a 1 px feather margin for smooth analytical anti-aliasing on WebGPU and WebGL2.
@vertex
fn vs_line(
    @builtin(vertex_index) vi: u32,
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
) -> LineOut {
    var out: LineOut;
    out.color = v.line_color;
    out.hw = v.line.x;
    out.across = 0.0;
    if (a.z < 0.5 || b.z < 0.5) {
        out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0); // gap: off screen, zero area
        return out;
    }
    let half_vp = v.line.yz * 0.5;
    let s0 = vec2<f32>(a.x * v.xform.x + v.xform.y, ymap(a.y)) * half_vp;
    let s1 = vec2<f32>(b.x * v.xform.x + v.xform.y, ymap(b.y)) * half_vp;
    let d0 = s1 - s0;
    let len = length(d0);
    var d = vec2<f32>(1.0, 0.0);
    if (len > 1e-4) {
        d = d0 / len;
    }
    let n = vec2<f32>(-d.y, d.x);
    let hw = v.line.x;
    let r = hw + 1.0;
    let k = corner(vi % 6u);
    let side = k.y * 2.0 - 1.0;
    let p = mix(s0 - d * hw, s1 + d * hw, k.x) + n * r * side;
    out.pos = vec4<f32>(p / half_vp, 0.0, 1.0);
    out.across = r * side;
    return out;
}

@fragment
fn fs_line_aa(in: LineOut) -> @location(0) vec4<f32> {
    let alpha = clamp(in.hw + 0.5 - abs(in.across), 0.0, 1.0);
    if (alpha <= 0.0) {
        discard;
    }
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}

// Indicator series: one value per point (relative to the chunk origin; huge = gap).
// Point i of the draw sits at bar index i * yaxis.z + yaxis.w.
fn series_x(i: u32) -> f32 {
    return (f32(i) * v.yaxis.z + v.yaxis.w) * v.xform.x + v.xform.y;
}

fn is_gap(x: f32) -> bool {
    return abs(x) > 1.0e38;
}

@vertex
fn vs_series(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
    @location(0) a: f32,
    @location(1) b: f32,
) -> LineOut {
    var out: LineOut;
    out.color = v.line_color;
    out.hw = v.line.x;
    out.across = 0.0;
    if (is_gap(a) || is_gap(b)) {
        out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        return out;
    }
    let half_vp = v.line.yz * 0.5;
    let s0 = vec2<f32>(series_x(ii), ymap(a)) * half_vp;
    let s1 = vec2<f32>(series_x(ii + 1u), ymap(b)) * half_vp;
    let d0 = s1 - s0;
    let len = length(d0);
    var d = vec2<f32>(1.0, 0.0);
    if (len > 1e-4) {
        d = d0 / len;
    }
    let n = vec2<f32>(-d.y, d.x);
    let hw = v.line.x;
    let r = hw + 1.0;
    let k = corner(vi % 6u);
    let side = k.y * 2.0 - 1.0;
    let p = mix(s0 - d * hw, s1 + d * hw, k.x) + n * r * side;
    out.pos = vec4<f32>(p / half_vp, 0.0, 1.0);
    out.across = r * side;
    return out;
}

@vertex
fn vs_histogram(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
    @location(0) a: f32,
) -> VOut {
    var out: VOut;
    if (is_gap(a)) {
        out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.color = vec4<f32>(0.0);
        return out;
    }
    let x = column(series_x(ii));
    let y0 = edge_y(ymap(-v.yaxis.y)); // zero, relative to the origin
    var y1 = edge_y(ymap(a));
    let one = 2.0 / v.line.z;
    if (abs(y1 - y0) < one * 0.5) {
        y1 = y0 + select(-one, one, ymap(a) >= ymap(-v.yaxis.y));
    }
    let k = corner(vi % 6u);
    out.pos = vec4<f32>(mix(x.x, x.y, k.x), mix(y0, y1, k.y), 0.0, 1.0);
    out.color = select(v.fill_bottom, v.fill_top, a + v.yaxis.y >= 0.0);
    return out;
}

struct FillOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Clip-space height above the base (negative below), for baseline colouring.
    @location(1) side: f32,
};

// Area/baseline fill: a quad per segment between the line and the base.
@vertex
fn vs_fill(
    @builtin(vertex_index) vi: u32,
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
) -> FillOut {
    var out: FillOut;
    if (a.z < 0.5 || b.z < 0.5) {
        out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.color = vec4<f32>(0.0);
        out.side = 0.0;
        return out;
    }
    let k = corner(vi % 6u);
    let x = mix(a.x, b.x, k.x) * v.xform.x + v.xform.y;
    let top = mix(ymap(a.y), ymap(b.y), k.x);
    let base = v.line.w;
    let y = mix(base, top, k.y);
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.color = mix(v.fill_bottom, v.fill_top, k.y);
    out.side = y - base;
    return out;
}

@fragment
fn fs_fill(in: FillOut) -> @location(0) vec4<f32> {
    if (v.style.w > 0.5) {
        return select(v.fill_bottom, v.fill_top, in.side >= 0.0);
    }
    return in.color;
}

// Rectangles in physical pixels of the whole canvas (y down), moved to whole pixels.
@vertex
fn vs_rect(
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
) -> VOut {
    let k = corner(vi % 6u);
    let p0 = round(rect.xy);
    let p1 = max(round(rect.xy + rect.zw), p0 + sign(max(rect.zw, vec2<f32>(0.0))));
    let px = mix(p0, p1, k);
    var out: VOut;
    out.pos = vec4<f32>(px.x / v.misc.y * 2.0 - 1.0, 1.0 - px.y / v.misc.z * 2.0, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    return in.color;
}

// ---- Drawings: anti-aliased segments and filled triangles, in physical pixels ----

fn px_to_clip(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x / v.misc.y * 2.0 - 1.0, 1.0 - p.y / v.misc.z * 2.0, 0.0, 1.0);
}

struct SegOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Position along and across the segment, px from its start.
    @location(1) local: vec2<f32>,
    // Half-width, dash length, segment length, unused.
    @location(2) @interpolate(flat) params: vec4<f32>,
    // Directions across which the stroke goes on before the start (xy) and after the
    // end (zw), in the same axes as `local`; zero where it does not.
    @location(3) @interpolate(flat) cuts: vec4<f32>,
};

// The direction stored as an angle plus 10 (0: none).
fn cut(angle: f32) -> vec2<f32> {
    if (angle < 1.0) {
        return vec2<f32>(0.0);
    }
    return vec2<f32>(cos(angle - 10.0), sin(angle - 10.0));
}

// One instance per segment: a quad around the capsule from a to b, one pixel wider
// than the stroke for the anti-aliased edge.
@vertex
fn vs_seg(
    @builtin(vertex_index) vi: u32,
    @location(0) ab: vec4<f32>,
    @location(1) style: vec4<f32>,
    @location(2) color: vec4<f32>,
) -> SegOut {
    let a = ab.xy;
    let d = ab.zw - a;
    let len = length(d);
    var u = vec2<f32>(1.0, 0.0);
    if (len > 1e-4) {
        u = d / len;
    }
    let n = vec2<f32>(-u.y, u.x);
    let hw = style.x * 0.5;
    let r = hw + 1.0;
    let k = corner(vi % 6u);
    let along = -r + (len + 2.0 * r) * k.x;
    let across = -r + 2.0 * r * k.y;
    var out: SegOut;
    out.pos = px_to_clip(a + u * along + n * across);
    out.color = color;
    out.local = vec2<f32>(along, across);
    out.params = vec4<f32>(hw, style.y, len, 0.0);
    out.cuts = vec4<f32>(cut(style.z), cut(style.w));
    return out;
}

@fragment
fn fs_seg(in: SegOut) -> @location(0) vec4<f32> {
    let hw = in.params.x;
    let len = in.params.z;
    let t = clamp(in.local.x, 0.0, len);
    let dist = length(vec2<f32>(in.local.x - t, in.local.y));
    var alpha = clamp(hw + 0.5 - dist, 0.0, 1.0);
    // Where two segments of a stroke meet, each paints its side of the line halfway
    // between them, so that no pixel is painted twice. (The 0.01 breaks ties.)
    let before = dot(in.local, in.cuts.xy);
    let after = dot(in.local - vec2<f32>(len, 0.0), in.cuts.zw);
    if ((any(in.cuts.xy != vec2<f32>(0.0)) && before < 0.01) || (any(in.cuts.zw != vec2<f32>(0.0)) && after >= 0.01)) {
        alpha = 0.0;
    }
    let dash = in.params.y;
    if (dash > 0.0) {
        // On for one dash length, off for the next, with soft ends.
        let ph = in.local.x - floor(in.local.x / (2.0 * dash)) * 2.0 * dash;
        alpha = alpha * clamp(dash + 0.5 - ph, 0.0, 1.0) * clamp(ph + 0.5, 0.0, 1.0);
    }
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}

@vertex
fn vs_tri(@location(0) p: vec4<f32>, @location(1) color: vec4<f32>) -> VOut {
    var out: VOut;
    out.pos = px_to_clip(p.xy);
    out.color = color;
    return out;
}

// ---- Plot scenes: triangles in painting order, later layers nearer ----

@vertex
fn vs_plot(
    @location(0) p: vec2<f32>,
    @location(1) layer: f32,
    @location(2) color: vec4<f32>,
) -> VOut {
    var out: VOut;
    out.pos = vec4<f32>(px_to_clip(p).xy, 1.0 - layer / v.misc.w, 1.0);
    out.color = color;
    return out;
}
