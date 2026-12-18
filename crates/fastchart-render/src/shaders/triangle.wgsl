// M0 spike scene: one triangle that follows the pointer and can spin.
// It exists to measure frame pacing and input-to-photon latency, not to look good.

struct Scene {
    pointer: vec2<f32>, // pointer position in clip space (-1..1)
    aspect: f32,        // width / height
    angle: f32,         // rotation in radians
};

@group(0) @binding(0) var<uniform> scene: Scene;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 0.12),
        vec2<f32>(-0.104, -0.06),
        vec2<f32>(0.104, -0.06),
    );
    var colors = array<vec3<f32>, 3>(
        vec3<f32>(0.15, 0.75, 0.45),
        vec3<f32>(0.20, 0.55, 0.95),
        vec3<f32>(0.95, 0.35, 0.35),
    );
    let c = cos(scene.angle);
    let s = sin(scene.angle);
    let p = corners[i];
    let r = vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
    var out: VsOut;
    // Keep the triangle's shape square on non-square canvases.
    out.pos = vec4<f32>(scene.pointer + vec2<f32>(r.x / scene.aspect, r.y), 0.0, 1.0);
    out.color = colors[i];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
