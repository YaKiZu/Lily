// `uM_CM_active01` (`uM_CM_active01_2` on `Select_menu_OBJ08` `Image_0` / `Image_1`, `BLEND_Additive`):
// samples texture alpha, oscillates smoothly with `speed` between `color0` and `color1`,
// and shapes the soft perimeter feather (`pow(a, 0.65)`) for a vivid additive halo pulse.
// t0 = frame mask (`uT_STmenu_obj041`), p[0] = (time, speed, 0, 0), p[1] = color0 (linear), p[2] = color1 (linear).

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let a = clamp(textureSampleLevel(t0, clamped, in.uv, 0.0).a, 0.0, 1.0);
    let halo_a = select(0.0, pow(a, 0.65), a > 0.0);
    let wave = 0.5 - 0.5 * cos(d.p[0].x * d.p[0].y * TAU);
    let emissive = max(mix(d.p[1].rgb, d.p[2].rgb, wave), vec3<f32>(0.0));
    return finish(emissive, halo_a);
}
