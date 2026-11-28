// Background movie: three R8 planes (yuv420p) on the game's movie quad, ported from the
// `mv_<song>_Texture_Mat` (CriWare ManaYUVToRGB) base-pass PS (doc 11 §2.6, frame 12365 eid 2754).
// The quad is ±810 cm at Y = −620, 810 cm from the camera: it fills the square view exactly.
// Output: linear scene colour into the stage target (BT.601 RGB, max 0, ^2.2 as emissive).

struct VideoParams {
    brightness: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var y_tex: texture_2d<f32>;
@group(0) @binding(1) var u_tex: texture_2d<f32>;
@group(0) @binding(2) var v_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var<uniform> params: VideoParams;

// Reversed-Z depth of the quad: near / w = 10 / 810.
const DEPTH: f32 = 10.0 / 810.0;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    var out: VsOut;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, DEPTH, 1.0);
    out.uv = uv;
    return out;
}

fn sample_scaled_rgb(uv: vec2<f32>) -> vec3<f32> {
    let y = textureSample(y_tex, samp, uv).r - 0.0625;
    let u = textureSample(u_tex, samp, uv).r - 0.5;
    let v = textureSample(v_tex, samp, uv).r - 0.5;
    let rgb = 1.164 * y + vec3<f32>(1.596 * v, -0.813 * v - 0.392 * u, 2.017 * u);
    return max(rgb, vec3<f32>(0.0)) * params.brightness;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if params.brightness <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return vec4<f32>(pow(sample_scaled_rgb(in.uv), vec3<f32>(2.2)), 1.0);
}

fn disc_alpha(uv: vec2<f32>) -> f32 {
    let dist = length(uv * 2.0 - 1.0);
    let aa = max(fwidth(dist) * 1.5, 0.012);
    return 1.0 - smoothstep(0.994 - aa, 0.994, dist);
}

// Display-encoded RGB (BT.601 * brightness) for RGBA8 UI preview targets with smooth circular AA.
@fragment
fn fs_display(in: VsOut) -> @location(0) vec4<f32> {
    let alpha = disc_alpha(in.uv);
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    if params.brightness <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, alpha);
    }
    let rgb = clamp(sample_scaled_rgb(in.uv), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, alpha);
}
