// `uM_RTselect000`: two-tone category tab (`Select_menu_OBJ10`).
// t0 = uT_STmenu_obj049: r = centre diagonal parallelogram mask, g = outer rounded ends mask,
// a = pill opacity. p[0] = inner band colour (sRGB), p[1] = outer ends colour (sRGB).

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let m = textureSampleLevel(t0, clamped, in.uv, 0.0);
    let col = decode(d.p[0].rgb) * m.r + decode(d.p[1].rgb) * m.g;
    return finish(col, m.a);
}
