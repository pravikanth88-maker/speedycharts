// Chart pipelines: candles and volume (instanced from one bar buffer), and flat
// rectangles in pixel space (grid, crosshair, separators).
//
// Bars are uploaded once. Panning and zooming change only the View uniform.
// Prices arrive relative to a price origin, so f32 never sees large absolute values
// (docs/ARCHITECTURE.md 5.5).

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

// 12 vertices per bar: 0..5 body, 6..11 wick.
@vertex
fn vs_candle(
    @builtin(vertex_index) vi: u32,
    @location(0) idx: f32,
    @location(1) ohlc: vec4<f32>,
) -> VOut {
    let o = ohlc.x;
    let h = ohlc.y;
    let l = ohlc.z;
    let c = ohlc.w;
    let cx = idx * v.xform.x + v.xform.y;
    var x0: f32;
    var x1: f32;
    var y0: f32;
    var y1: f32;
    if (vi < 6u) {
        let hw = max(v.widths.x, v.widths.y);
        x0 = cx - hw;
        x1 = cx + hw;
        y0 = min(o, c) * v.xform.z + v.xform.w;
        y1 = max(o, c) * v.xform.z + v.xform.w;
    } else {
        x0 = cx - v.widths.y;
        x1 = cx + v.widths.y;
        y0 = l * v.xform.z + v.xform.w;
        y1 = h * v.xform.z + v.xform.w;
    }
    // Never thinner than one device pixel, so doji and flat bars stay visible.
    if (y1 - y0 < v.widths.z) {
        let m = (y0 + y1) * 0.5;
        y0 = m - v.widths.z * 0.5;
        y1 = m + v.widths.z * 0.5;
    }
    let k = corner(vi % 6u);
    var out: VOut;
    out.pos = vec4<f32>(mix(x0, x1, k.x), mix(y0, y1, k.y), 0.0, 1.0);
    out.color = select(v.down, v.up, c >= o);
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
