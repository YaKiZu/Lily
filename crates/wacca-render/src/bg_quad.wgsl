// In the play view's stage pass: the background capture (bg.wgsl) as the emissive far quad at
// Y = −621 (±811 cm: fills the square view; BgCaptureTextureRenderTarget2D_Mat, KING frame 11389
// eid 2783: emissive = capture colour, opaque).

struct QuadParams {
    brightness: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var capture: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> params: QuadParams;

const DEPTH: f32 = 10.0 / 811.0;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if params.brightness <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let linear_bg = max(textureSample(capture, samp, in.uv).rgb, vec3<f32>(0.0));
    if params.brightness >= 1.0 {
        return vec4<f32>(linear_bg, 1.0);
    }
    let scaled = pow(linear_bg, vec3<f32>(1.0 / 2.2)) * params.brightness;
    return vec4<f32>(pow(scaled, vec3<f32>(2.2)), 1.0);
}

// Preview zoom applied to `capture` so the bright central background fills the whole disc up
// to the pink ring without its outer `DarkRadial` vignette or guide-lane dark border shrinking it.
const PREVIEW_ZOOM: f32 = 1.32;

// The capture rendered cleanly for the options screen's circular monitor disc, matching the BGA
// video disc's edge-to-edge fill (`video.wgsl`), scaled by `params.brightness` (pure black at 0%).
@fragment
fn fs_display(in: VsOut) -> @location(0) vec4<f32> {
    let rho = length(in.uv * 2.0 - 1.0);
    let aa = max(fwidth(rho) * 1.5, 0.012);
    let alpha = 1.0 - smoothstep(0.994 - aa, 0.994, rho);
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    if params.brightness <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, alpha);
    }
    let sample_uv = (in.uv - 0.5) / PREVIEW_ZOOM + 0.5;
    let bg = textureSample(capture, samp, sample_uv).rgb;
    let display = pow(max(bg, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)) * params.brightness;
    return vec4<f32>(display, alpha);
}
