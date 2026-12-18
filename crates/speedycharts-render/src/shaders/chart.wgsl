// Chart pipelines: bars and volume (instanced from bar chunks), and flat rectangles
// in pixel space (grid, crosshair, separators).
//
// Bars are uploaded once. Panning and zooming change only the View uniforms. Each chunk
// stores positions relative to its first bar and prices relative to its own origin,
// and gets its own View, so f32 never sees large values (docs/ARCHITECTURE.md 5.3, 5.5).

struct View {
    // clip_x = index * xform.x + xform.y ; clip_y = rel_price * xform.z + xform.w
    xform: vec4<f32>,
    // body half-width, wick half-width, minimum body height (all clip units), volume y scale
    widths: vec4<f32>,
    // volume y base (clip), canvas width px, canvas height px, unused
    misc: vec4<f32>,
    up: vec4<f32>,
    down: vec4<f32>,
    vol_up: vec4<f32>,
    vol_down: vec4<f32>,
    // bar style (0 candles, 1 hollow, 2 OHLC), OHLC line half-width (clip x),
    // OHLC tick thickness (clip y), unused
    style: vec4<f32>,
};

@group(0) @binding(0) var<uniform> v: View;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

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
    let bw = max(v.widths.x, v.widths.y); // body half-width
    let ww = v.widths.y;                  // wick half-width (half a device pixel)
    let top = max(o, c);
    let bot = min(o, c);
    if (kind == 2u) {
        // OHLC: high-low line, open tick to the left, close tick to the right.
        let lw = v.style.y;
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
    let cx = idx * v.xform.x + v.xform.y;
    let y = ohlc * v.xform.z + v.xform.w;
    var r = bar_quad(vi / 6u, cx, y.x, y.y, y.z, y.w);
    // Never thinner than one device pixel, so doji and flat bars stay visible.
    if (r.y > r.x && r.w - r.z < v.widths.z) {
        let m = (r.z + r.w) * 0.5;
        r.z = m - v.widths.z * 0.5;
        r.w = m + v.widths.z * 0.5;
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
    let cx = idx * v.xform.x + v.xform.y;
    let hw = max(v.widths.x, v.widths.y);
    let y0 = v.misc.x;
    let y1 = max(vol * v.widths.w + v.misc.x, y0 + v.widths.z);
    let k = corner(vi % 6u);
    var out: VOut;
    out.pos = vec4<f32>(mix(cx - hw, cx + hw, k.x), mix(y0, y1, k.y), 0.0, 1.0);
    out.color = select(v.vol_down, v.vol_up, ohlc.w >= ohlc.x);
    return out;
}

// Rectangles in physical pixels of the whole canvas (y down).
@vertex
fn vs_rect(
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
) -> VOut {
    let k = corner(vi % 6u);
    let px = vec2<f32>(rect.x + rect.z * k.x, rect.y + rect.w * k.y);
    var out: VOut;
    out.pos = vec4<f32>(px.x / v.misc.y * 2.0 - 1.0, 1.0 - px.y / v.misc.z * 2.0, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    return in.color;
}
