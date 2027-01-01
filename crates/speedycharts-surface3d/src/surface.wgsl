struct Camera {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    fog_color: vec4<f32>,
    // x = fog_near, y = fog_far, z = glow_strength, w = ambient
    params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> cam: Camera;

struct SurfIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) glow: f32,
};

struct SurfOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) glow: f32,
    @location(3) dist: f32,
};

@vertex
fn vs_surface(in: SurfIn) -> SurfOut {
    var out: SurfOut;
    let clip = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.clip = clip;
    out.normal = in.normal;
    out.color = in.color;
    out.glow = in.glow;
    out.dist = clip.w;
    return out;
}

@fragment
fn fs_surface(in: SurfOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let l = normalize(cam.light_dir.xyz);
    let hemi = 0.5 + 0.5 * n.y;
    let diff = max(dot(n, l), 0.0);
    let amb = cam.params.w;
    let lit = in.color * (amb * (0.65 + 0.35 * hemi) + diff * 0.85);
    let peak = smoothstep(0.18, 0.92, in.glow);
    let emissive = in.color * (0.20 + peak * cam.params.z);
    var rgb = lit + emissive;
    let fog_t = clamp((in.dist - cam.params.x) / max(cam.params.y - cam.params.x, 0.001), 0.0, 1.0);
    rgb = mix(rgb, cam.fog_color.rgb, fog_t);
    // Simple filmic tone curve + sRGB encode.
    rgb = rgb / (rgb + vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}

struct WireIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct WireOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) dist: f32,
};

@vertex
fn vs_wire(in: WireIn) -> WireOut {
    var out: WireOut;
    let clip = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.clip = clip;
    out.color = in.color;
    out.dist = clip.w;
    return out;
}

@fragment
fn fs_wire(in: WireOut) -> @location(0) vec4<f32> {
    let fog_t = clamp((in.dist - cam.params.x) / max(cam.params.y - cam.params.x, 0.001), 0.0, 1.0);
    let rgb = mix(in.color, cam.fog_color.rgb, fog_t);
    return vec4<f32>(rgb, 0.28);
}
