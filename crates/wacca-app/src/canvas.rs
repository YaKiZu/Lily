//! The original menus' coordinate space and a small drawing helper on top of [`View`].
//!
//! The game lays its menus out in 1080 × 1080 UMG panels centred on the round screen (x right,
//! y down, origin = circle centre; positions in `docs/research/06-visuals.md` widget dumps),
//! inside a 1080 × 1920 portrait frame with the circle at (540, 900). The menu circle is drawn
//! exactly on the play screen's ring ([`wacca_render::layout::ring`], one function for both), so
//! menus and play have the same scale. On a portrait window that is the original frame,
//! letterboxed; on a landscape window the circle spans the height and the parts of the frame
//! above and below it ([`OFF_CIRCLE`]) move into the free space left and right of it.
//! Everything outside the circle is masked black like on the cabinet.

use std::f32::consts::PI;

use wacca_render::layout::{PORTRAIT_FRAME, PORTRAIT_RING_CENTER, Rect, ring};
use wacca_render::style::Rgba;
use wacca_render::text::{Align, Face, UiMaterial};

use crate::circle;
use crate::ui::{Action, Item, View};

/// Side of the design canvas.
pub const DESIGN: f32 = 1080.0;
/// Radius of the visible circle (measured on real frames).
pub const CIRCLE_R: f32 = circle::RADIUS;
/// Exported textures (`wacca-convert --export-ui UI/Textures`), relative to `data/ui`.
pub const TEX: &str = "UI/Textures/";
/// Whole texture.
pub const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// Whole texture, mirrored horizontally (UMG `Scale (-1, 1)`).
pub const MIRROR: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// `0xRRGGBB` (sRGB) with alpha `a`.
pub const fn hex(rgb: u32, a: f32) -> Rgba {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        a,
    ]
}

/// UMG font size (points at 96 dpi) to design pixels.
pub fn font_px(size: f32) -> f32 {
    size * 4.0 / 3.0
}

/// Half of the 1080 × 1080 square around the circle: elements anchored inside it stay on the
/// circle.
const HALF: f32 = DESIGN / 2.0;
/// The portrait frame's top and bottom edge in design units.
const FRAME_TOP: f32 = -PORTRAIT_RING_CENTER[1];
const FRAME_BOTTOM: f32 = PORTRAIT_FRAME[1] - PORTRAIT_RING_CENTER[1];

/// Left or right of the circle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Landscape placement of the portrait frame outside the circle: the band above it (design
/// `y` range) goes to the left, the band below to the right, each keeping its inner layout.
/// (The screens built so far keep everything on the circle, like the original.)
pub const OFF_CIRCLE: [(f32, f32, Side); 2] = [
    (FRAME_TOP, -HALF, Side::Left),
    (HALF, FRAME_BOTTOM, Side::Right),
];

/// Gap between a moved band and the circle / the window edge, as a fraction of the height.
const SIDE_MARGIN: f32 = 0.02;

/// Design → window pixels for one element: `from` (design) lands on `to` (pixels), scaled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub scale: f32,
}

impl Place {
    pub fn pt(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.to[0] + (x - self.from[0]) * self.scale,
            self.to[1] + (y - self.from[1]) * self.scale,
        ]
    }
}

/// Maps design coordinates to window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub cx: f32,
    pub cy: f32,
    pub scale: f32,
    /// Where each [`OFF_CIRCLE`] band goes (landscape windows only).
    bands: Option<[Place; 2]>,
}

impl Canvas {
    /// The circle at `center` with `scale` pixels per design unit; nothing moved (the portrait
    /// frame).
    pub fn new(center: [f32; 2], scale: f32) -> Self {
        Self {
            cx: center[0],
            cy: center[1],
            scale,
            bands: None,
        }
    }

    /// The menus on a `w × h` window (see the module docs).
    pub fn fit(w: f32, h: f32) -> Self {
        let r = ring(w, h);
        let mut c = Self::new(r.center, r.radius / CIRCLE_R);
        if w >= h {
            let margin = SIDE_MARGIN * h;
            c.bands = Some(OFF_CIRCLE.map(|(top, bottom, side)| {
                let (x0, x1) = match side {
                    Side::Left => (0.0, r.center[0] - r.radius),
                    Side::Right => (r.center[0] + r.radius, w),
                };
                let room = [x1 - x0 - 2.0 * margin, h - 2.0 * margin];
                let fit = (room[0] / DESIGN).min(room[1] / (bottom - top));
                Place {
                    from: [0.0, (top + bottom) / 2.0],
                    to: [(x0 + x1) / 2.0, h / 2.0],
                    scale: c.scale.min(fit).max(0.0),
                }
            }));
        }
        c
    }

    /// The circle's own mapping (also for shapes clipped to the circle).
    pub fn ring(&self) -> Place {
        Place {
            from: [0.0, 0.0],
            to: [self.cx, self.cy],
            scale: self.scale,
        }
    }

    /// Mapping for an element anchored at `at`: its band's on a landscape window when `at` lies
    /// above or below the circle's square, else the circle's.
    pub fn place(&self, at: [f32; 2]) -> Place {
        let Some(bands) = self.bands else {
            return self.ring();
        };
        OFF_CIRCLE
            .iter()
            .zip(bands)
            .find(|((top, bottom, _), _)| at[1].abs() > HALF && (*top..=*bottom).contains(&at[1]))
            .map_or_else(|| self.ring(), |(_, p)| p)
    }

    /// A point on the circle's mapping.
    pub fn pt(&self, p: [f32; 2]) -> [f32; 2] {
        self.ring().pt(p)
    }

    /// Rectangle of `size` whose point `align` (0..1 per axis, UMG "Alignment") is at `at`.
    pub fn rect(&self, at: [f32; 2], size: [f32; 2], align: [f32; 2]) -> Rect {
        let m = self.place(at);
        let [x, y] = m.pt([at[0] - size[0] * align[0], at[1] - size[1] * align[1]]);
        Rect {
            x,
            y,
            w: size[0] * m.scale,
            h: size[1] * m.scale,
        }
    }
}

/// Continuous breathing clock and active button press-flash state for rim halos (`uT_CMbtn005`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RimAnim {
    /// Continuous UI clock in seconds (`0.0` leaves halos at their exact base tint).
    pub time: f32,
    /// Active rim action flash (`Action`, normalized intensity in `0.0..=1.0`).
    pub flash: Option<(Action, f32)>,
}

/// UE4 Slate `DrawAs::Box` 9-slice parameters: native texture size, fractional
/// `(left, top, right, bottom)` margins in `0..=1`, UI scale factor, and horizontal mirror.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxSlice {
    pub tex_size: [f32; 2],
    pub margin: [f32; 4],
    pub scale: f32,
    pub mirror_x: bool,
}

fn slice_axis(
    total: f32,
    tex: f32,
    scale: f32,
    margin: [f32; 2],
    flip: bool,
) -> [(f32, f32, f32, f32); 3] {
    let [m0, m1] = [margin[0].clamp(0.0, 1.0), margin[1].clamp(0.0, 1.0)];
    let (b_start, b_end, u0_a, u0_b, u1_a, u1_b) = if flip {
        (m1, m0, 1.0, 1.0 - m1, m0, 0.0)
    } else {
        (m0, m1, 0.0, m0, 1.0 - m1, 1.0)
    };
    let mut d0 = b_start * tex * scale;
    let mut d1 = b_end * tex * scale;
    let border_sum = d0 + d1;
    if border_sum > total && border_sum > 0.0 {
        let s = total / border_sum;
        d0 *= s;
        d1 *= s;
    }
    let mid_d = (total - d0 - d1).max(0.0);
    let (um0, um1) = if m0 + m1 >= 1.0 {
        let mid_u = 0.5 * (u0_b + u1_a);
        (mid_u, mid_u)
    } else {
        (u0_b, u1_a)
    };
    [
        (0.0, d0, u0_a, u0_b),
        (d0, mid_d, um0, um1),
        (d0 + mid_d, d1, u1_a, u1_b),
    ]
}

impl RimAnim {
    #[cfg(test)]
    pub const fn idle(time: f32) -> Self {
        Self { time, flash: None }
    }
}

/// Builds a [`View`] in design coordinates.
#[derive(Debug)]
pub struct Painter {
    pub c: Canvas,
    pub v: View,
    /// Elements moved beside the circle; drawn last (over the circle mask).
    side: View,
    /// Rim button halo pulse clock and active press flash.
    pub rim: RimAnim,
}

/// Top of a text line above its vertical centre, in pixel heights: the UI face
/// (`TT_RODINNTLG-EB`, ascent 0.88, cap height ~0.73) centres its capitals there.
const TEXT_MID: f32 = 0.52;

/// Centre alignment.
pub const MID: [f32; 2] = [0.5, 0.5];

impl Painter {
    pub fn new(c: Canvas) -> Self {
        Self {
            c,
            v: View::default(),
            side: View::default(),
            rim: RimAnim::default(),
        }
    }

    /// Sets the rim button halo clock and active press-flash state for subsequent `chrome` draws.
    pub fn with_rim(mut self, rim: RimAnim) -> Self {
        self.rim = rim;
        self
    }

    /// The draw list for an element anchored at `at` (see [`Canvas::place`]).
    fn layer(&mut self, at: [f32; 2]) -> &mut View {
        if self.c.place(at) == self.c.ring() {
            &mut self.v
        } else {
            &mut self.side
        }
    }

    /// The select menus' animated backdrop (`uM_WCbg000`) on a `side` square around the circle.
    pub fn backdrop(&mut self, side: f32) {
        self.v.backdrop = Some(self.c.rect([0.0, 0.0], [side, side], MID));
    }

    /// Texture `name` (under [`TEX`]) centred at `at`.
    pub fn tex(&mut self, name: &str, at: [f32; 2], size: [f32; 2], tint: Rgba) {
        self.tex_ex(name, at, size, MID, FULL, 0.0, tint);
    }

    /// Texture with UMG alignment, uv region and angle (degrees, clockwise).
    #[allow(clippy::too_many_arguments)]
    pub fn tex_ex(
        &mut self,
        name: &str,
        at: [f32; 2],
        size: [f32; 2],
        align: [f32; 2],
        uv: [f32; 4],
        degrees: f32,
        tint: Rgba,
    ) {
        self.image(&format!("{TEX}{name}"), at, size, align, uv, degrees, tint);
    }

    /// Any exported texture by its full key under `data/ui` (see [`Item::Image`]).
    #[allow(clippy::too_many_arguments)]
    pub fn image(
        &mut self,
        key: &str,
        at: [f32; 2],
        size: [f32; 2],
        align: [f32; 2],
        uv: [f32; 4],
        degrees: f32,
        tint: Rgba,
    ) {
        let rect = self.c.rect(at, size, align);
        self.layer(at).items.push(Item::Image {
            key: key.to_string(),
            rect,
            uv,
            angle: degrees * PI / 180.0,
            tint,
        });
    }

    /// Image `key` (full key, see [`Item::ImagePoly`]) on a disc of `diameter` centred at `at`.
    pub fn disc_image(&mut self, key: &str, at: [f32; 2], diameter: f32, tint: Rgba) {
        let rect = self.c.rect(at, [diameter, diameter], MID);
        let (cx, cy, r) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0, rect.w / 2.0);
        let (points, uvs) = (0..64)
            .map(|k| {
                let (s, c) = (k as f32 * std::f32::consts::TAU / 64.0).sin_cos();
                ([cx + r * c, cy + r * s], [0.5 + 0.5 * c, 0.5 + 0.5 * s])
            })
            .unzip();
        self.layer(at).items.push(Item::ImagePoly {
            key: key.to_string(),
            points,
            uvs,
            tint,
        });
    }

    /// A ported UI material placed with explicit `align`, `uv` and `angle` (degrees);
    /// `textures` are names under [`TEX`], or `Vfx/Textures/...` keys.
    #[allow(clippy::too_many_arguments)]
    pub fn material_ex(
        &mut self,
        material: UiMaterial,
        at: [f32; 2],
        size: [f32; 2],
        align: [f32; 2],
        uv: [f32; 4],
        degrees: f32,
        textures: &[&str],
        params: &[[f32; 4]],
        tint: Rgba,
    ) {
        let rect = self.c.rect(at, size, align);
        self.layer(at).items.push(Item::Material {
            material,
            rect,
            uv,
            angle: degrees * PI / 180.0,
            textures: textures
                .iter()
                .map(|t| {
                    if t.starts_with("Vfx/") {
                        t.to_string()
                    } else {
                        format!("{TEX}{t}")
                    }
                })
                .collect(),
            params: params.to_vec(),
            tint,
        });
    }

    /// A ported UI material centred at `at` (see [`Item::Material`]); `textures` are names
    /// under [`TEX`], or `Vfx/Textures/...` keys.
    pub fn material(
        &mut self,
        material: UiMaterial,
        (at, size): ([f32; 2], [f32; 2]),
        textures: &[&str],
        params: &[[f32; 4]],
        tint: Rgba,
    ) {
        self.material_ex(material, at, size, MID, FULL, 0.0, textures, params, tint);
    }

    /// Mirrored pair of UI material quads meeting at `at` (matching [`Painter::mirrored`]).
    #[allow(clippy::too_many_arguments)]
    pub fn mirrored_material(
        &mut self,
        material: UiMaterial,
        name: &str,
        at: [f32; 2],
        size: [f32; 2],
        ay: f32,
        params: &[[f32; 4]],
        tint: Rgba,
    ) {
        self.material_ex(
            material,
            at,
            size,
            [1.0, ay],
            FULL,
            0.0,
            &[name],
            params,
            tint,
        );
        self.material_ex(
            material,
            at,
            size,
            [0.0, ay],
            MIRROR,
            0.0,
            &[name],
            params,
            tint,
        );
    }

    /// A pair of textures meeting at `at`: the left one as is, the right one mirrored (the UMG
    /// idiom for symmetric plates: alignment (1, a) + alignment (0, a) with scale (-1, 1)).
    pub fn mirrored(&mut self, name: &str, at: [f32; 2], size: [f32; 2], ay: f32, tint: Rgba) {
        self.tex_ex(name, at, size, [1.0, ay], FULL, 0.0, tint);
        self.tex_ex(name, at, size, [0.0, ay], MIRROR, 0.0, tint);
    }

    /// Texture rendered with UE4 Slate 9-slice (`ESlateBrushDrawType::Box`): outer margins keep
    /// their scaled texel size while the middle spans stretch across `size`.
    pub fn tex_box(
        &mut self,
        name: &str,
        at: [f32; 2],
        size: [f32; 2],
        align: [f32; 2],
        slice: BoxSlice,
        tint: Rgba,
    ) {
        let m = self.c.place(at);
        let x0 = at[0] - size[0] * align[0];
        let y0 = at[1] - size[1] * align[1];
        let cols = slice_axis(
            size[0],
            slice.tex_size[0],
            slice.scale,
            [slice.margin[0], slice.margin[2]],
            slice.mirror_x,
        );
        let rows = slice_axis(
            size[1],
            slice.tex_size[1],
            slice.scale,
            [slice.margin[1], slice.margin[3]],
            false,
        );
        let key = format!("{TEX}{name}");
        for (ry, (dy, dh, v0, v1)) in rows.into_iter().enumerate() {
            if dh <= 1e-3 || (ry != 1 && (v1 - v0).abs() <= 1e-6) {
                continue;
            }
            for (rx, (dx, dw, u0, u1)) in cols.into_iter().enumerate() {
                if dw <= 1e-3 || (rx != 1 && (u1 - u0).abs() <= 1e-6) {
                    continue;
                }
                let [px, py] = m.pt([x0 + dx, y0 + dy]);
                let rect = Rect {
                    x: px,
                    y: py,
                    w: dw * m.scale,
                    h: dh * m.scale,
                };
                self.layer(at).items.push(Item::Image {
                    key: key.clone(),
                    rect,
                    uv: [u0, v0, u1, v1],
                    angle: 0.0,
                    tint,
                });
            }
        }
    }

    /// A straight line of visual thickness `width` from `a` to `b`, with 1 px lateral edge
    /// feathering so diagonal segments render smoothly without losing centre opacity.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgba) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len <= 1e-4 || width <= 0.0 {
            return;
        }
        let (ux, uy) = (-dy / len, dx / len);
        let half = width * 0.5;
        let core = (half - 0.5).max(0.0);
        let outer = half + 0.5;
        let edge = [color[0], color[1], color[2], 0.0];
        let anchor_y = (a[1] + b[1]) * 0.5;
        let m = self.c.place([0.0, anchor_y]);
        let pt = |base: [f32; 2], off: f32| m.pt([base[0] + ux * off, base[1] + uy * off]);
        let mut strip = |d0: f32, d1: f32, c0: Rgba, c1: Rgba| {
            let pts = vec![pt(a, d0), pt(b, d0), pt(b, d1), pt(a, d1)];
            self.layer([0.0, anchor_y]).poly(pts, vec![c0, c0, c1, c1]);
        };

        strip(-outer, -core, edge, color);
        if core > 0.0 {
            strip(-core, core, color, color);
        }
        strip(core, outer, color, edge);
    }

    pub fn fill(&mut self, at: [f32; 2], size: [f32; 2], align: [f32; 2], color: Rgba) {
        let rect = self.c.rect(at, size, align);
        self.layer(at).fill(rect, color);
    }

    /// Convex polygon in design coordinates, mapped onto the screen ring (or side band).
    pub fn poly(&mut self, points: &[[f32; 2]], color: Rgba) {
        if points.len() < 3 {
            return;
        }
        let anchor_y = points.iter().map(|p| p[1]).sum::<f32>() / points.len() as f32;
        let m = self.c.place([0.0, anchor_y]);
        let mapped = points.iter().map(|&pt| m.pt(pt)).collect();
        self.layer([0.0, anchor_y]).poly(mapped, vec![color]);
    }

    pub fn jacket(&mut self, key: &str, at: [f32; 2], side: f32) {
        let rect = self.c.rect(at, [side, side], MID);
        self.layer(at).items.push(Item::Jacket {
            rect,
            key: key.to_string(),
        });
    }

    /// One line of text vertically centred on `at[1]` at UMG font `size`.
    pub fn text(
        &mut self,
        s: impl Into<String>,
        at: [f32; 2],
        size: f32,
        color: Rgba,
        align: Align,
    ) {
        self.text_fit(s, at, size, color, align, None);
    }

    /// Like [`Painter::text`], cut with an ellipsis to `max_w` design units.
    pub fn text_fit(
        &mut self,
        s: impl Into<String>,
        at: [f32; 2],
        size: f32,
        color: Rgba,
        align: Align,
        max_w: Option<f32>,
    ) {
        self.text_face_fit(s, at, size, color, (align, Face::Ui), max_w);
    }

    /// One line in the game's numeral face, vertically centred on `at[1]`, `px` design units.
    pub fn numerals(
        &mut self,
        s: impl Into<String>,
        at: [f32; 2],
        px: f32,
        color: Rgba,
        align: Align,
    ) {
        let m = self.c.place(at);
        let p = m.pt([at[0], at[1] - px * 0.58]);
        self.layer(at).numerals(s, p, px * m.scale, color, align);
    }

    /// One line in `face` at UMG font `size`, vertically centred on `at[1]`.
    pub fn text_face(
        &mut self,
        s: impl Into<String>,
        at: [f32; 2],
        size: f32,
        color: Rgba,
        (align, face): (Align, Face),
    ) {
        self.text_face_fit(s, at, size, color, (align, face), None);
    }

    /// Like [`Painter::text_face`], cut with an ellipsis to `max_w` design units.
    pub fn text_face_fit(
        &mut self,
        s: impl Into<String>,
        at: [f32; 2],
        size: f32,
        color: Rgba,
        (align, face): (Align, Face),
        max_w: Option<f32>,
    ) {
        let px = font_px(size);
        let m = self.c.place(at);
        let p = m.pt([at[0], at[1] - px * TEXT_MID]);
        let k = m.scale;
        self.layer(at)
            .text_face_in(s, p, px * k, color, align, max_w.map(|w| w * k), face);
    }

    /// One line in the `Kakugo_kana` face at UMG font `size`, vertically centred on `at[1]`,
    /// left-aligned, with `spacing` design units added after each character (UMG letter
    /// spacing). Advances are estimated at 0.5 em (the condensed C60 Latin is about that).
    pub fn kakugo(&mut self, s: &str, at: [f32; 2], size: f32, spacing: f32, color: Rgba) {
        let px = font_px(size);
        let m = self.c.place(at);
        let mut x = at[0];
        for ch in s.chars() {
            let p = m.pt([x, at[1] - px * TEXT_MID]);
            self.layer(at).text_face(
                ch.to_string(),
                p,
                px * m.scale,
                color,
                Align::Left,
                Face::Kakugo,
            );
            x += px * if ch.is_ascii() { 0.5 } else { 1.0 } + spacing;
        }
    }

    /// One line centred on `at`, turned by `degrees` (clockwise).
    pub fn text_turned(&mut self, s: &str, at: [f32; 2], size: f32, color: Rgba, degrees: f32) {
        let px = font_px(size);
        let a = degrees.to_radians();
        // Rotate the line's top-centre about `at`; the renderer turns the line about it.
        let up = TEXT_MID * px;
        let m = self.c.place(at);
        let top = m.pt([at[0] + up * a.sin(), at[1] - up * a.cos()]);
        self.layer(at).items.push(Item::TurnedText {
            text: s.to_string(),
            at: top,
            px: px * m.scale,
            color,
            align: Align::Center,
            angle: a,
        });
    }

    /// Text with a UMG outline of `width` design units.
    pub fn text_outlined(
        &mut self,
        s: &str,
        at: [f32; 2],
        size: f32,
        color: Rgba,
        outline: Rgba,
        width: f32,
    ) {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)]
            .into_iter()
            .chain([(-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)])
        {
            self.text(
                s,
                [at[0] + dx * width, at[1] + dy * width],
                size,
                outline,
                Align::Center,
            );
        }
        self.text(s, at, size, color, Align::Center);
    }

    pub fn button(&mut self, at: [f32; 2], size: [f32; 2], action: Action) {
        let rect = self.c.rect(at, size, MID);
        self.layer(at).button(rect, action);
    }

    /// Black outside the visible circle (the cabinet's round screen; `uT_Mask00` is white
    /// outside a circle, transparent inside).
    pub fn circle_mask(&mut self) {
        let side = 2.0 * CIRCLE_R;
        self.tex_ex(
            "uT_Mask00",
            [0.0, 0.0],
            [side, side],
            MID,
            FULL,
            0.0,
            hex(0, 1.0),
        );
        // The mask texture stops at its square; the window is larger.
        let (r, far) = (CIRCLE_R, 4.0 * DESIGN);
        for (at, size, align) in [
            ([-r, 0.0], [far, far], [1.0, 0.5]),
            ([r, 0.0], [far, far], [0.0, 0.5]),
            ([0.0, -r], [far, far], [0.5, 1.0]),
            ([0.0, r], [far, far], [0.5, 0.0]),
        ] {
            self.fill(at, size, align, hex(0, 1.0));
        }
    }

    pub fn finish(mut self) -> View {
        self.v.items.append(&mut self.side.items);
        self.v.buttons.append(&mut self.side.buttons);
        self.v
    }
}

/// Exponential approach of a visual offset to 0 (wheel scrolling): `offset` after `dt` seconds
/// with time constant `tau`.
pub fn ease(offset: f32, dt: f32, tau: f32) -> f32 {
    let o = offset * (-dt / tau).exp();
    if o.abs() < 1e-3 { 0.0 } else { o }
}

#[cfg(test)]
mod tests {
    use super::*;

    use wacca_render::layout::{playfield_viewport, ring};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// 16:10 (the laptop), 16:9, 4:3, 21:9, square, 9:16, a 3:4 window and the 9:16 frame.
    const WINDOWS: [[f32; 2]; 8] = [
        [1920.0, 1200.0],
        [1920.0, 1080.0],
        [1600.0, 1200.0],
        [2560.0, 1080.0],
        [1000.0, 1000.0],
        [900.0, 1600.0],
        [900.0, 1200.0],
        [1080.0, 1920.0],
    ];

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    fn inside(r: Rect, [w, h]: [f32; 2]) -> bool {
        r.x >= -1e-3 && r.y >= -1e-3 && r.x + r.w <= w + 1e-3 && r.y + r.h <= h + 1e-3
    }

    #[test]
    fn menu_circle_is_the_play_ring() {
        for [w, h] in WINDOWS {
            let (c, r) = (Canvas::fit(w, h), ring(w, h));
            assert_eq!(c.pt([0.0, 0.0]), r.center, "{w}x{h}");
            assert!(close(CIRCLE_R * c.scale, r.radius), "{w}x{h}");
            // The circle's square is inside the play viewport (touch maps through it too).
            let square = c.rect([0.0, 0.0], [2.0 * CIRCLE_R; 2], MID);
            let vp = playfield_viewport(w, h);
            assert!(inside(square, [w, h]) && square.x >= vp.x && square.y >= vp.y);
        }
        // The laptop: the circle spans the screen height like the play ring.
        let c = Canvas::fit(1920.0, 1200.0);
        assert!(CIRCLE_R * c.scale > 0.48 * 1200.0);
    }

    #[test]
    fn portrait_windows_keep_the_original_frame() {
        for [w, h] in [[900.0, 1600.0], [1080.0, 1920.0], [900.0, 1200.0]] {
            let c = Canvas::fit(w, h);
            // Nothing moves: one mapping for the whole frame, which fits the window.
            for at in [[0.0, FRAME_TOP], [0.0, FRAME_BOTTOM], [-HALF, 700.0]] {
                assert_eq!(c.place(at), c.ring(), "{w}x{h} {at:?}");
            }
            let frame = c.rect(
                [0.0, FRAME_TOP],
                [DESIGN, FRAME_BOTTOM - FRAME_TOP],
                [0.5, 0.0],
            );
            assert!(inside(frame, [w, h]), "{w}x{h} {frame:?}");
        }
    }

    #[test]
    fn bands_beside_the_circle_are_on_screen_and_apart() {
        for size @ [w, h] in [
            [1920.0, 1200.0],
            [1920.0, 1080.0],
            [1600.0, 1200.0],
            [2560.0, 1080.0],
        ] {
            let c = Canvas::fit(w, h);
            let circle = c.rect([0.0, 0.0], [2.0 * CIRCLE_R; 2], MID);
            let bands: Vec<Rect> = OFF_CIRCLE
                .iter()
                .map(|&(top, bottom, side)| {
                    let mid = (top + bottom) / 2.0;
                    let at = [0.0, mid];
                    let r = c.rect(at, [DESIGN, bottom - top], MID);
                    // Moved, to its side, never scaled up beyond the circle's scale.
                    let m = c.place(at);
                    assert!(m != c.ring() && m.scale <= c.scale && m.scale > 0.0);
                    match side {
                        Side::Left => assert!(r.x + r.w <= circle.x),
                        Side::Right => assert!(r.x >= circle.x + circle.w),
                    }
                    r
                })
                .collect();
            for b in &bands {
                assert!(inside(*b, size), "{w}x{h} {b:?}");
                assert!(!overlap(*b, circle), "{w}x{h} {b:?}");
            }
            assert!(!overlap(bands[0], bands[1]));
            // Elements keep their order inside a band.
            let [a, b] = [[-200.0, -800.0], [200.0, -600.0]].map(|p| c.rect(p, [1.0; 2], MID));
            assert!(a.x < b.x && a.y < b.y);
        }
    }

    #[test]
    fn off_circle_elements_are_drawn_over_the_mask_and_stay_tappable() {
        let c = Canvas::fit(1920.0, 1200.0);
        let mut p = Painter::new(c);
        p.text(
            "TOP",
            [0.0, -700.0],
            20.0,
            hex(0xffffff, 1.0),
            Align::Center,
        );
        p.button([0.0, -700.0], [300.0, 100.0], Action::Back);
        p.circle_mask();
        let v = p.finish();
        assert!(matches!(v.items.last(), Some(Item::Text { text, .. }) if text == "TOP"));
        let at = c.place([0.0, -700.0]).pt([0.0, -700.0]);
        assert!(at[0] < 1920.0 / 2.0 - ring(1920.0, 1200.0).radius);
        assert_eq!(v.hit(at), Some(Action::Back));
    }

    #[test]
    fn every_menu_button_is_on_screen() {
        use crate::select::tests::list;
        use wacca_game::save::{SaveData, Settings};
        let l = list();
        let save = SaveData::default();
        let who = crate::chrome::Player::default();
        for size @ [w, h] in [
            [1920.0, 1200.0],
            [1920.0, 1080.0],
            [1600.0, 1200.0],
            [900.0, 1600.0],
        ] {
            let c = Canvas::fit(w, h);
            let menus = crate::options::OptionsMenu::default();
            let views = [
                crate::title::view(c, 1.0),
                crate::mode::view(c, 1.0, &who),
                crate::category::view(c, &l, 0, 0.0, 0.0, &save, &who),
                crate::select_ui::view(c, &l, 0.0, 0.0, &save, &who),
                crate::options::view(
                    c,
                    &menus,
                    (&Settings::default(), false),
                    &l,
                    &save,
                    &who,
                    (false, 0.0),
                ),
                crate::display_options::view(
                    c,
                    &crate::display_options::DisplayMenu::default(),
                    &Settings::default(),
                    false,
                ),
            ];
            // The circle is on screen and every tap area is centred on screen, except the
            // wheel's outer slots, which sit past the circle under the mask as on the cabinet.
            assert!(inside(c.rect([0.0, 0.0], [2.0 * CIRCLE_R; 2], MID), size));
            for v in views {
                assert!(!v.buttons.is_empty());
                let shown = |a: &Action| !matches!(a, Action::Scroll(n) if n.abs() >= 3);
                for (b, a) in v.buttons.iter().filter(|(_, a)| shown(a)) {
                    let mid = [b.x + b.w / 2.0, b.y + b.h / 2.0];
                    let on = (0.0..w).contains(&mid[0]) && (0.0..h).contains(&mid[1]);
                    assert!(on, "{w}x{h} {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn colours_and_fonts() {
        assert_eq!(hex(0xff8000, 0.5), [1.0, 128.0 / 255.0, 0.0, 0.5]);
        assert!((font_px(30.0) - 40.0).abs() < 1e-4);
    }

    #[test]
    fn mirrored_pair_meets_at_the_anchor() {
        let c = Canvas::new([540.0, 540.0], 1.0);
        let mut p = Painter::new(c);
        p.mirrored("x", [0.0, 0.0], [100.0, 50.0], 0.5, hex(0xffffff, 1.0));
        let v = p.finish();
        let rects: Vec<_> = v
            .items
            .iter()
            .map(|i| match i {
                Item::Image { rect, uv, .. } => (rect.x, *uv),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(rects, [(440.0, FULL), (540.0, MIRROR)]);
    }

    #[test]
    fn tex_box_keeps_borders_and_stretches_middle() {
        let c = Canvas::new([540.0, 540.0], 1.0);
        let mut p = Painter::new(c);
        p.tex_box(
            "uT_WC11",
            [0.0, 0.0],
            [125.0, 25.6],
            MID,
            BoxSlice {
                tex_size: [256.0, 128.0],
                margin: [0.5; 4],
                scale: 0.2,
                mirror_x: false,
            },
            hex(0x696969, 1.0),
        );
        let v = p.finish();
        // Vertical borders fill the full 25.6 height (top + bottom rows only), each split into
        // left cap (25.6), middle seam stretch (73.8 at u=0.5), and right cap (25.6).
        let quads: Vec<_> = v
            .items
            .iter()
            .map(|i| match i {
                Item::Image { rect, uv, .. } => (rect.w, rect.h, *uv),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(quads.len(), 6);
        assert!((quads[0].0 - 25.6).abs() < 1e-3 && quads[0].2 == [0.0, 0.0, 0.5, 0.5]);
        assert!((quads[1].0 - 73.8).abs() < 1e-3 && quads[1].2 == [0.5, 0.0, 0.5, 0.5]);
        assert!((quads[2].0 - 25.6).abs() < 1e-3 && quads[2].2 == [0.5, 0.0, 1.0, 0.5]);
        assert!((quads[4].1 - 12.8).abs() < 1e-3 && quads[4].2 == [0.5, 0.5, 0.5, 1.0]);

        // Mirrored box swaps left/right borders and mirrors U coordinates cleanly.
        let mut pm = Painter::new(c);
        pm.tex_box(
            "uT_STmenu_obj038",
            [0.0, 0.0],
            [600.0, 400.0],
            [0.0, 0.0],
            BoxSlice {
                tex_size: [108.0, 400.0],
                margin: [0.5; 4],
                scale: 1.0,
                mirror_x: true,
            },
            hex(0xffffff, 1.0),
        );
        let vm = pm.finish();
        let mquads: Vec<_> = vm
            .items
            .iter()
            .map(|i| match i {
                Item::Image { rect, uv, .. } => (rect.x, rect.w, *uv),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(mquads.len(), 6);
        assert!((mquads[0].0 - 540.0).abs() < 1e-3 && (mquads[0].1 - 54.0).abs() < 1e-3);
        assert_eq!(mquads[0].2, [1.0, 0.0, 0.5, 0.5]);
        assert!((mquads[1].1 - 492.0).abs() < 1e-3 && mquads[1].2 == [0.5, 0.0, 0.5, 0.5]);
        assert!((mquads[2].1 - 54.0).abs() < 1e-3 && mquads[2].2 == [0.5, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn ease_decays_to_zero() {
        let o = ease(1.0, 0.05, 0.05);
        assert!((o - (-1.0f32).exp()).abs() < 1e-5);
        assert_eq!(ease(0.0005, 0.0, 1.0), 0.0);
        assert!(ease(-2.0, 0.01, 0.1) < 0.0);
    }

    #[test]
    fn line_draws_opaque_quad() {
        let c = Canvas::new([540.0, 540.0], 1.0);
        let mut p = Painter::new(c);
        let ink = hex(0x101010, 1.0);
        let edge = [ink[0], ink[1], ink[2], 0.0];
        p.line([0.0, 0.0], [100.0, 0.0], 6.0, ink);
        p.line([0.0, 0.0], [0.0, 0.0], 6.0, ink);
        let v = p.finish();
        assert_eq!(v.items.len(), 3);
        let polys: Vec<(&[[f32; 2]], &[Rgba])> = v
            .items
            .iter()
            .map(|item| match item {
                Item::Poly { points, colors } => (points.as_slice(), colors.as_slice()),
                other => panic!("expected Poly, got {other:?}"),
            })
            .collect();
        // Opaque core covers ±2.5 px (`537.5..542.5`), flanked by 1 px AA fringes to ±3.5 px.
        assert_eq!(polys[0].1, &[edge, edge, ink, ink]);
        assert_eq!(polys[1].1, &[ink, ink, ink, ink]);
        assert_eq!(polys[2].1, &[ink, ink, edge, edge]);
        let all_pts: Vec<[f32; 2]> = polys
            .iter()
            .flat_map(|(pts, _)| pts.iter().copied())
            .collect();
        let min_x = all_pts.iter().map(|pt| pt[0]).fold(f32::INFINITY, f32::min);
        let max_x = all_pts
            .iter()
            .map(|pt| pt[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = all_pts.iter().map(|pt| pt[1]).fold(f32::INFINITY, f32::min);
        let max_y = all_pts
            .iter()
            .map(|pt| pt[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((min_x - 540.0).abs() < 1e-3 && (max_x - 640.0).abs() < 1e-3);
        assert!((min_y - 536.5).abs() < 1e-3 && (max_y - 543.5).abs() < 1e-3);
    }
}
