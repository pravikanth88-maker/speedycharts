// GPU compute shader: 2D scatter-density binning.
// Bins millions of (x, y) points into a `cols * rows` atomic u32 histogram grid
// in a single parallel dispatch. Used on WebGPU backends; WebGL2 / CPU fallback
// uses `speedycharts_plot::decimate::bin_density` with identical math.

struct GridParams {
    x_min: f32,
    y_min: f32,
    x_inv_span: f32,
    y_inv_span: f32,
    cols: u32,
    rows: u32,
    point_count: u32,
    _pad: u32,
};

@group(0) @binding(0) var<uniform> params: GridParams;
@group(0) @binding(1) var<storage, read> points: array<vec2<f32>>;
@group(0) @binding(2) var<storage, read_write> bins: array<atomic<u32>>;

@compute @workgroup_size(256)
fn cs_bin_density(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.point_count) {
        return;
    }
    let p = points[i];
    let nx = (p.x - params.x_min) * params.x_inv_span;
    let ny = (p.y - params.y_min) * params.y_inv_span;
    if (nx < 0.0 || nx > 1.0 || ny < 0.0 || ny > 1.0) {
        return;
    }
    let col = min(params.cols - 1u, u32(nx * f32(params.cols)));
    let row = min(params.rows - 1u, u32(ny * f32(params.rows)));
    let idx = row * params.cols + col;
    atomicAdd(&bins[idx], 1u);
}
