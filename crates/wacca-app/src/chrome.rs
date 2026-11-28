//! Pieces shared by the menu screens: background, the user plate at the top (`BP_Circle_user`)
//! and the buttons around the rim (`BP_Circle_menu_btn`). Positions in design units
//! ([`crate::canvas`]); where the widget dumps leave them to Blueprint logic they are measured
//! on the real frames (`runs/e2/*/nav-*.png`, 0.625 px per unit, centre (337.5, 563)).

use wacca_render::style::Rgba;
use wacca_render::text::{Align, Face};

use crate::canvas::{FULL, MID, Painter, hex};
use crate::ui::Action;

/// `uT_STmenu_*` plates are tinted with this (UMG linear (0.016, 0, 0.040)).
pub const INK: Rgba = hex(0x220038, 1.0);
/// The game's accent pink (linear (0.965, 0.0006, 0.392)).
pub const PINK: Rgba = hex(0xfb02a8, 1.0);
pub const WHITE: Rgba = hex(0xffffff, 1.0);
/// `ColorTable` `MenuBtnColor` / `DecideBtnColor`.
pub const MENU_BTN: Rgba = hex(0x147bcf, 1.0);
/// Pink/magenta rim halo shared by `GO`, `BACK` and `DIFFICULTY`.
pub const DECIDE_BTN: Rgba = hex(0xe50485, 1.0);
/// Light-blue rim halo used by the confirmation screen's `OPTIONS` tab.
pub const OPTIONS_BTN: Rgba = hex(0x2eb8ff, 0.9);
/// Purple rim halo used by the title screen's `EXIT` tab.
pub const EXIT_BTN: Rgba = hex(0x7a1fd4, 0.9);

/// Cell of the 8 × 4 icon atlas `uT_CMbtn_icn_UV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Go,
    Back,
    Sort,
    Right,
    Left,
    Plus,
    Options,
}

impl Icon {
    fn cell(self) -> (f32, f32) {
        match self {
            Icon::Go => (0.0, 0.0),
            Icon::Back => (1.0, 0.0),
            Icon::Sort => (6.0, 1.0),
            Icon::Right => (0.0, 3.0),
            Icon::Left => (1.0, 3.0),
            Icon::Plus => (2.0, 3.0),
            Icon::Options => (1.0, 1.0),
        }
    }

    pub fn uv(self) -> [f32; 4] {
        let (c, r) = self.cell();
        [c / 8.0, r / 4.0, (c + 1.0) / 8.0, (r + 1.0) / 4.0]
    }
}

pub fn icon(p: &mut Painter, icon: Icon, at: [f32; 2], side: f32, degrees: f32) {
    p.tex_ex(
        "uT_CMbtn_icn_UV",
        at,
        [side, side],
        MID,
        icon.uv(),
        degrees,
        WHITE,
    );
}

/// Side of the `uM_WCbg000` backdrop in BP_Select01 (genre / song select, final check): its
/// image is 1404 units (`umg_layout.py`), so the dot tiles are 1.3 x the mode screen's.
pub const SELECT_BACKDROP: f32 = 1404.0;
/// Side of the backdrop in BP_Select_level (mode select) and BP_Welcome.
pub const MODE_BACKDROP: f32 = 1080.0;

/// Backdrop of the select menus: the animated `uM_WCbg000` material on a `side` square.
pub fn background(p: &mut Painter, side: f32) {
    p.backdrop(side);
}

/// What the user plate shows (from the save: settings, play count, RP and rating).
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub name: String,
    /// Title line; empty shows the bare "Title" label.
    pub title: String,
    /// [`wacca_game::points::player_level`].
    pub level: u32,
    /// Reverse Points earned so far.
    pub rp: u64,
    /// Player rating as shown (whole points).
    pub rate: u32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            name: "GUEST".into(),
            title: String::new(),
            level: 1,
            rp: 0,
            rate: 0,
        }
    }
}

/// Plate label grey (`Title`, `Lv.`, `RP`).
const PLATE_LABEL: Rgba = hex(0x8f8f8f, 1.0);
/// `t_v_lv` / `t_v_wp` (linear 0.070) and the name (`TextBlock_5`, linear (0.0065, 0.007, 0.026)).
const VALUE_INK: Rgba = hex(0x4b4b4b, 1.0);
const NAME_INK: Rgba = hex(0x15162c, 1.0);

/// `BP_Circle_user`: plate `uT_US_1` hanging from the top, title line, level and RP, user icon,
/// name and rating. Text positions measured on `runs/e3/*/nav-08-mode-select.png`.
pub fn user_plate(p: &mut Painter, who: &Player) {
    let full = crate::canvas::FULL;
    let plate = "UI/Textures/USERPLATE/uT_US_1";
    p.image(
        plate,
        [0.0, -540.0],
        [1000.0, 250.0],
        [0.5, 0.0],
        full,
        0.0,
        WHITE,
    );
    // The guest's user icon (the "C" in the gradient ring), measured on the E3 frames.
    p.image(
        "UI/Textures/USERICON/S01/uT_UICN_S01_00_001",
        [-249.0, -360.0],
        [130.0, 130.0],
        MID,
        full,
        0.0,
        WHITE,
    );
    p.kakugo(&who.name, [-159.0, -350.0], 20.0, 4.0, NAME_INK);
    let title = hex(0xc4c4cc, 1.0);
    p.text("Title", [-232.0, -459.0], 9.0, title, Align::Left);
    p.text_fit(
        who.title.clone(),
        [-193.0, -459.0],
        8.0,
        title,
        Align::Left,
        Some(330.0),
    );
    p.text("Lv.", [-190.0, -413.0], 9.0, PLATE_LABEL, Align::Left);
    let ink = VALUE_INK;
    p.text(
        who.level.to_string(),
        [-104.0, -412.0],
        15.0,
        ink,
        Align::Right,
    );
    p.text("RP", [-82.0, -413.0], 9.0, PLATE_LABEL, Align::Left);
    p.text(who.rp.to_string(), [5.0, -412.0], 15.0, ink, Align::Right);
    p.text("Rate:", [308.0, -342.0], 9.0, WHITE, Align::Center);
    p.numerals(
        who.rate.to_string(),
        [345.0, -318.0],
        28.0,
        ink,
        Align::Right,
    );
}

/// The arcade's menu countdown (`BP_Time02`): two pink `SHINBI` digits, UMG size 25 with a
/// 1-unit violet outline, above GO (`LimitationTimeTable`; E3 frames, centre (0, 450)). Only
/// drawn with the `menu_timers` setting.
pub fn countdown(p: &mut Painter, secs: u32) {
    let text = format!("{:02}", secs.min(99));
    let (at, size) = ([0.0, 449.0], 25.0);
    let style = (Align::Center, Face::Shinbi);
    // Outline (linear (0.227, 0, 0.352)) as offset copies.
    let rim = hex(0x8300a0, 1.0);
    for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
        p.text_face(text.clone(), [at[0] + dx, at[1] + dy], size, rim, style);
    }
    p.text_face(text, at, size, PINK, style);
}

/// Which rim buttons a screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RimButtons {
    pub back: bool,
    /// SORT button with the current order's name.
    pub sort: Option<&'static str>,
}

/// Reference radial centre and height of rim wedges (`uT_CMbtn005`): outer edge reaches
/// `480 + 110 / 2 = 535 >= CIRCLE_R (530)`, matching `GO`.
pub const WEDGE_RADIUS: f32 = 480.0;
pub const WEDGE_HEIGHT: f32 = 110.0;
/// Radial midline inside the clipped halo core where icons and labels sit (`GO` = `487`).
pub const WEDGE_CONTENT_RADIUS: f32 = 487.0;

/// Radial placement for a `uT_CMbtn005` halo wedge and its interior icon/label.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WedgeFrame {
    pub radius: f32,
    pub height: f32,
    pub content_radius: f32,
}

/// Default rim placement matching [`WEDGE_RADIUS`], [`WEDGE_HEIGHT`] and [`WEDGE_CONTENT_RADIUS`].
pub const DEFAULT_WEDGE: WedgeFrame = WedgeFrame {
    radius: WEDGE_RADIUS,
    height: WEDGE_HEIGHT,
    content_radius: WEDGE_CONTENT_RADIUS,
};

/// Polar-to-design point on a rim wedge at `degrees` from 6 o'clock (positive = left):
/// `radius` outward from centre, `tangent` clockwise along the rim.
pub fn rim_point(degrees: f32, radius: f32, tangent: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [-radius * sin + tangent * cos, radius * cos + tangent * sin]
}

/// Parameters for a tilted `uT_CMbtn005` halo tab along the rim.
pub struct RimTab<'a> {
    pub degrees: f32,
    pub width: f32,
    pub tint: Rgba,
    pub icon: Icon,
    pub icon_size: f32,
    pub icon_tangent: f32,
    pub label: &'a str,
    pub label_size: f32,
    pub label_tangent: f32,
    pub label_color: Rgba,
    pub hitbox: [f32; 2],
    pub action: Action,
}

/// Angle (degrees from 6 o'clock, negative = right) of the results screen's `RETRY` rim tab.
pub const RETRY_DEGREES: f32 = -24.0;
/// Duration (s) of the press-flash highlight on a clicked or triggered rim button.
pub const RIM_FLASH_SECS: f32 = 0.28;
/// Warm gold highlight inspired by UE4 `_HOLD` button material (`uM_BTN_2`).
const RIM_HOLD_FLASH: Rgba = [1.0, 0.84, 0.34, 1.0];

/// Normalized press-flash intensity in `0.0..=1.0` at `elapsed_secs` after activation.
pub fn rim_flash_intensity(elapsed_secs: f32) -> f32 {
    if !elapsed_secs.is_finite() || elapsed_secs < 0.0 || elapsed_secs >= RIM_FLASH_SECS {
        0.0
    } else {
        let rem = 1.0 - elapsed_secs / RIM_FLASH_SECS;
        rem * rem
    }
}

/// Subtle continuous breathing wave in `0.0..=1.0` for rim button halos (`0.0` at `t = 0`).
pub fn rim_pulse(t: f32) -> f32 {
    if !t.is_finite() {
        0.0
    } else {
        0.5 - 0.5 * (t.max(0.0) * 0.65 * std::f32::consts::TAU).cos()
    }
}

/// Modulates a rim halo `base` colour with the continuous pulse at `t` (s) and press `flash` (`0..=1`).
pub fn rim_halo_tint(base: Rgba, t: f32, flash: f32) -> Rgba {
    let pulse = rim_pulse(t);
    let f = flash.clamp(0.0, 1.0);
    let lift = (0.28 * pulse + 0.70 * f).min(1.0);
    [
        base[0] + (1.0 - base[0]) * lift,
        base[1] + (1.0 - base[1]) * lift,
        base[2] + (1.0 - base[2]) * lift,
        (base[3] + (1.0 - base[3]) * (0.45 * pulse + f)).clamp(0.0, 1.0),
    ]
}

/// Radial UV crop of `uT_CMbtn005` / `uT_CMbtn008` (`256×256`, opaque gradient starts at
/// `y = 130`): trims just enough empty headroom so the halo stays thin (`~52 px`) along the rim.
const WIDE_BTN_UV: [f32; 4] = [0.0, 0.04, 1.0, 1.0];
/// Radial UV crop of narrow `uT_CMbtn010` (`256×256`, opaque gradient starts at `y = 168`):
/// aligned so its visible radial depth matches [`WIDE_BTN_UV`] tightly against `CIRCLE_R`.
const NARROW_BTN_UV: [f32; 4] = [0.0, 0.34, 1.0, 1.0];

/// Draws a glowing rim wedge (`tex` under `UI/Textures`) at `at` with continuous pulse and an
/// optional active `_HOLD` flash highlight when `action` matches [`RimAnim::flash`].
#[allow(clippy::too_many_arguments)]
pub fn glow_wedge_tex(
    p: &mut Painter,
    tex: &str,
    uv: [f32; 4],
    at: [f32; 2],
    size: [f32; 2],
    degrees: f32,
    tint: Rgba,
    action: Option<Action>,
    layers: usize,
) {
    let flash = action
        .zip(p.rim.flash)
        .and_then(|(a, (fa, lvl))| (a == fa).then_some(lvl.clamp(0.0, 1.0)))
        .unwrap_or(0.0);
    let pulsed = rim_halo_tint(tint, p.rim.time, flash);
    for _ in 0..layers {
        p.tex_ex(tex, at, size, MID, uv, degrees, pulsed);
    }
    if flash > 0.0 {
        let boost = [
            RIM_HOLD_FLASH[0],
            RIM_HOLD_FLASH[1],
            RIM_HOLD_FLASH[2],
            0.82 * flash,
        ];
        p.tex_ex(
            tex,
            at,
            [size[0] + 18.0 * flash, size[1] + 14.0 * flash],
            MID,
            uv,
            degrees,
            boost,
        );
    }
}

/// Draws a glowing `uT_CMbtn005` wedge at `at` with continuous pulse and an optional active
/// `_HOLD` flash highlight when `action` matches [`RimAnim::flash`].
pub fn glow_wedge(
    p: &mut Painter,
    at: [f32; 2],
    size: [f32; 2],
    degrees: f32,
    tint: Rgba,
    action: Option<Action>,
    layers: usize,
) {
    glow_wedge_tex(
        p,
        "uT_CMbtn005",
        FULL,
        at,
        size,
        degrees,
        tint,
        action,
        layers,
    );
}

/// A coloured wedge on the rim at `degrees` from the bottom (positive = towards the left).
fn wedge(
    p: &mut Painter,
    degrees: f32,
    radius: f32,
    size: [f32; 2],
    tint: Rgba,
    action: Option<Action>,
) {
    wedge_tex(p, "uT_CMbtn005", FULL, degrees, radius, size, tint, action);
}

#[allow(clippy::too_many_arguments)]
fn wedge_tex(
    p: &mut Painter,
    tex: &str,
    uv: [f32; 4],
    degrees: f32,
    radius: f32,
    size: [f32; 2],
    tint: Rgba,
    action: Option<Action>,
) {
    glow_wedge_tex(
        p,
        tex,
        uv,
        rim_point(degrees, radius, 0.0),
        size,
        degrees,
        tint,
        action,
        1,
    );
}

/// Draws a `uT_CMbtn005` halo wedge at `degrees` from 6 o'clock (positive = left) using the
/// shared rim wedge radius and height, animated for `action`.
pub fn rim_wedge_for(
    p: &mut Painter,
    degrees: f32,
    width: f32,
    tint: Rgba,
    action: Option<Action>,
) {
    wedge(
        p,
        degrees,
        WEDGE_RADIUS,
        [width, WEDGE_HEIGHT],
        tint,
        action,
    );
}

/// Draws a rim halo tab at an explicit [`WedgeFrame`], texture and UV crop, with icon, aligned
/// label and hitbox all centred inside the halo.
fn rim_tab_tex_in(p: &mut Painter, tex: &str, uv: [f32; 4], frame: WedgeFrame, tab: RimTab<'_>) {
    wedge_tex(
        p,
        tex,
        uv,
        tab.degrees,
        frame.radius,
        [tab.width, frame.height],
        tab.tint,
        Some(tab.action),
    );
    icon(
        p,
        tab.icon,
        rim_point(tab.degrees, frame.content_radius, tab.icon_tangent),
        tab.icon_size,
        0.0,
    );
    p.text_turned(
        tab.label,
        rim_point(tab.degrees, frame.content_radius, tab.label_tangent),
        tab.label_size,
        tab.label_color,
        tab.degrees,
    );
    p.button(
        rim_point(tab.degrees, frame.radius, 0.0),
        tab.hitbox,
        tab.action,
    );
}

/// Draws a rim halo tab (`uT_CMbtn005`) at an explicit [`WedgeFrame`], with icon, aligned label
/// and hitbox all centred inside the halo.
pub fn rim_tab_in(p: &mut Painter, frame: WedgeFrame, tab: RimTab<'_>) {
    rim_tab_tex_in(p, "uT_CMbtn005", FULL, frame, tab);
}

/// Draws a rim halo tab (`uT_CMbtn005`) whose outer halo reaches `CIRCLE_R`, with icon,
/// aligned label and hitbox all centred inside the halo.
pub fn rim_tab(p: &mut Painter, tab: RimTab<'_>) {
    rim_tab_in(p, DEFAULT_WEDGE, tab);
}

/// Draws the pink GO wedge at the bottom of the rim using an explicit [`WedgeFrame`].
#[allow(clippy::too_many_arguments)]
pub fn go_in(
    p: &mut Painter,
    frame: WedgeFrame,
    width: f32,
    hitbox: [f32; 2],
    icon_size: f32,
    icon_tangent: f32,
    label_size: f32,
    label_tangent: f32,
) {
    wedge_tex(
        p,
        "uT_CMbtn005",
        WIDE_BTN_UV,
        0.0,
        frame.radius,
        [width, frame.height],
        DECIDE_BTN,
        Some(Action::Confirm),
    );
    icon(
        p,
        Icon::Go,
        rim_point(0.0, frame.content_radius, icon_tangent),
        icon_size,
        0.0,
    );
    p.text(
        "GO",
        rim_point(0.0, frame.content_radius, label_tangent),
        label_size,
        WHITE,
        Align::Center,
    );
    p.button(rim_point(0.0, frame.radius, 0.0), hitbox, Action::Confirm);
}

/// The pink GO wedge at the bottom of the rim (timer icon, "GO").
pub fn go(p: &mut Painter) {
    go_in(
        p,
        DEFAULT_WEDGE,
        236.0,
        [200.0, 90.0],
        40.0,
        -20.0,
        27.0,
        22.0,
    );
}

/// Draws the results screen's pale-blue RETRY tab using an explicit [`WedgeFrame`] and angle.
#[allow(clippy::too_many_arguments)]
pub fn retry_tab_in(
    p: &mut Painter,
    frame: WedgeFrame,
    degrees: f32,
    width: f32,
    hitbox: [f32; 2],
    icon_size: f32,
    icon_tangent: f32,
    label_size: f32,
    label_tangent: f32,
) {
    rim_tab_in(
        p,
        frame,
        RimTab {
            degrees,
            width,
            tint: hex(0x3d9be6, 0.8),
            icon: Icon::Back,
            icon_size,
            icon_tangent,
            label: "RETRY",
            label_size,
            label_tangent,
            label_color: hex(0xe8f0ff, 1.0),
            hitbox,
            action: Action::Retry,
        },
    );
}

/// The results screen's RETRY tab, styled and placed like the game's FAVORITE tab (a pale-blue
/// rim wedge right of GO, a disc icon and a small turned label; E3 result frames).
/// The original toggles a favourite there; this build keeps RETRY in its place.
pub fn retry_tab(p: &mut Painter) {
    retry_tab_in(
        p,
        DEFAULT_WEDGE,
        RETRY_DEGREES,
        170.0,
        [140.0, 96.0],
        32.0,
        -25.0,
        11.0,
        19.0,
    );
}

/// The DIFFICULTY button on the left rim (medium `uT_CMbtn008` halo along [`WEDGE_RADIUS`]).
pub fn difficulty(p: &mut Painter) {
    wedge_tex(
        p,
        "uT_CMbtn008",
        WIDE_BTN_UV,
        84.0,
        WEDGE_RADIUS,
        [230.0, WEDGE_HEIGHT],
        DECIDE_BTN,
        Some(Action::Difficulty),
    );
    icon(p, Icon::Plus, [-492.0, -2.0], 30.0, 0.0);
    p.text_turned("DIFFICULTY", [-488.0, 63.0], 13.0, WHITE, 90.0);
    p.button([-480.0, 50.0], [70.0, 140.0], Action::Difficulty);
}

/// The BACK wedge, lower left (`uT_CMbtn010` / `uM_BTN_11` narrow pink halo).
pub fn back(p: &mut Painter) {
    rim_tab_tex_in(
        p,
        "uT_CMbtn010",
        NARROW_BTN_UV,
        DEFAULT_WEDGE,
        RimTab {
            degrees: 51.0,
            width: 244.0,
            tint: DECIDE_BTN,
            icon: Icon::Back,
            icon_size: 30.0,
            icon_tangent: -22.0,
            label: "BACK",
            label_size: 12.0,
            label_tangent: 16.0,
            label_color: WHITE,
            hitbox: [116.0, 96.0],
            action: Action::Back,
        },
    );
}

/// Draws a rim navigation arrow (`uT_CMbtn005` blue halo + turned arrow icon) shared by the
/// selection and mode screens; pass `None` when side navigation is locked.
pub fn nav_arrow(p: &mut Painter, degrees: f32, dir: Icon, action: Option<Action>) {
    wedge_tex(
        p,
        "uT_CMbtn005",
        WIDE_BTN_UV,
        degrees,
        WEDGE_RADIUS,
        [190.0, WEDGE_HEIGHT],
        hex(0x1a4fb8, 0.9),
        action,
    );
    icon(
        p,
        dir,
        rim_point(degrees, WEDGE_CONTENT_RADIUS, 0.0),
        36.0,
        degrees,
    );
    if let Some(a) = action {
        p.button(rim_point(degrees, WEDGE_RADIUS, 0.0), [120.0, 96.0], a);
    }
}

/// SongSelect `GENRE JUMP` rim buttons at `±102°` (`NaviPanelTable` `GenrePrev` / `GenreNext`,
/// `uT_CMbtn010` / `uM_BTN_6` narrow blue halo, arrow icon + two-line `"GENRE"` / `"JUMP"` label).
pub fn genre_jump(p: &mut Painter) {
    for (deg, dir, sign, action) in [
        (102.0, Icon::Left, 1.0, Action::Genre(-1)),
        (-102.0, Icon::Right, -1.0, Action::Genre(1)),
    ] {
        wedge_tex(
            p,
            "uT_CMbtn010",
            NARROW_BTN_UV,
            deg,
            WEDGE_RADIUS,
            [244.0, WEDGE_HEIGHT],
            MENU_BTN,
            Some(action),
        );
        icon(
            p,
            dir,
            rim_point(deg, WEDGE_CONTENT_RADIUS + 3.0, -24.0 * sign),
            24.0,
            0.0,
        );
        p.text(
            "GENRE",
            rim_point(deg, WEDGE_CONTENT_RADIUS + 3.0, 6.0 * sign),
            9.0,
            WHITE,
            Align::Center,
        );
        p.text(
            "JUMP",
            rim_point(deg, WEDGE_CONTENT_RADIUS + 3.0, 20.0 * sign),
            9.0,
            WHITE,
            Align::Center,
        );
        p.button(rim_point(deg, WEDGE_RADIUS, 0.0), [96.0, 116.0], action);
    }
}

/// Normalized `(breath, flash)` waves in `0.0..=1.0` for menu card halos at UI clock `t` (s).
pub fn halo_wave(t: f32) -> (f32, f32) {
    // 1.8 Hz smooth cycle (C-continuous at any frame rate, calm trough at t = 0).
    let breath = 0.5 - 0.5 * (t * 1.8 * std::f32::consts::TAU).cos();
    let flash = breath * breath;
    (breath, flash)
}

/// Draws an animated pink/white halo behind a selected frame and returns the modulated
/// foreground tint (`base` pulsing gently toward white on each flash crest).
/// Calls `emit(p, pad, tint)` outer-to-inner so callers can use [`Painter::tex`] or
/// [`Painter::mirrored`] uniformly.
pub fn frame_halo(
    p: &mut Painter,
    t: f32,
    alpha: f32,
    base: Rgba,
    mut emit: impl FnMut(&mut Painter, f32, Rgba),
) -> Rgba {
    let (breath, flash) = halo_wave(t);
    let layers = [
        (
            16.0 + 10.0 * breath,
            hex(0xfb02a8, (0.11 + 0.15 * breath) * alpha),
        ),
        (
            9.0 + 6.0 * breath,
            hex(0xff52c8, (0.20 + 0.24 * breath) * alpha),
        ),
        (
            3.5 + 3.0 * breath,
            hex(0xffc2ee, (0.34 + 0.42 * flash) * alpha),
        ),
    ];
    for (pad, tint) in layers {
        emit(p, pad, tint);
    }
    let glow = 0.65 * flash;
    [
        base[0] + (1.0 - base[0]) * glow,
        base[1] + (1.0 - base[1]) * glow,
        base[2] + (1.0 - base[2]) * glow,
        base[3] * alpha,
    ]
}

/// The buttons around the rim: DIFFICULTY (left), BACK, SORT, the two arrows and GO.
pub fn rim(p: &mut Painter, b: RimButtons) {
    go(p);
    for (d, ic, action) in [
        (27.0, Icon::Left, Action::Left),
        (-27.0, Icon::Right, Action::Right),
    ] {
        nav_arrow(p, d, ic, Some(action));
    }
    difficulty(p);

    if b.back {
        back(p);
    }
    if let Some(order) = b.sort {
        let deg = -51.0;
        wedge_tex(
            p,
            "uT_CMbtn010",
            NARROW_BTN_UV,
            deg,
            WEDGE_RADIUS,
            [244.0, WEDGE_HEIGHT],
            MENU_BTN,
            Some(Action::NextSort),
        );
        icon(
            p,
            Icon::Sort,
            rim_point(deg, WEDGE_CONTENT_RADIUS, -22.0),
            30.0,
            0.0,
        );
        p.text_turned(
            "SORT",
            rim_point(deg, WEDGE_CONTENT_RADIUS - 6.0, 16.0),
            12.0,
            WHITE,
            deg,
        );
        p.text_turned(
            order,
            rim_point(deg, WEDGE_CONTENT_RADIUS + 9.0, 16.0),
            7.0,
            WHITE,
            deg,
        );
        p.button(
            rim_point(deg, WEDGE_RADIUS, 0.0),
            [116.0, 96.0],
            Action::NextSort,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Canvas, RimAnim};

    #[test]
    fn icon_cells_tile_the_atlas() {
        assert_eq!(Icon::Go.uv(), [0.0, 0.0, 0.125, 0.25]);
        assert_eq!(Icon::Plus.uv(), [0.25, 0.75, 0.375, 1.0]);
    }

    #[test]
    fn rim_buttons_map_to_actions() {
        let c = Canvas::fit(1080.0, 1080.0);
        let mut p = Painter::new(c);
        rim(
            &mut p,
            RimButtons {
                back: true,
                sort: None,
            },
        );
        let v = p.finish();
        let at = |x: f32, y: f32| v.hit(c.pt([x, y]));
        assert_eq!(at(-492.0, 0.0), Some(Action::Difficulty));
        assert_eq!(at(0.0, 487.0), Some(Action::Confirm));
        assert_eq!(at(-380.0, 310.0), Some(Action::Back));
        assert_eq!(at(348.0, 341.0), None);
        assert_eq!(at(222.0, 437.0), Some(Action::Right));
    }

    #[test]
    fn rim_halos_align_with_go_reference_and_mirror_symmetrically() {
        use crate::canvas::CIRCLE_R;
        use crate::ui::Item;

        let c = Canvas::fit(1080.0, 1080.0);
        let mut p = Painter::new(c);
        rim(
            &mut p,
            RimButtons {
                back: true,
                sort: Some("DEFAULT"),
            },
        );
        retry_tab(&mut p);
        let v = p.finish();

        let center = c.pt([0.0, 0.0]);
        let wedges: Vec<([f32; 2], Rgba, &str)> = v
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Image {
                    key, rect, tint, ..
                } if key.contains("uT_CMbtn0") => Some((
                    [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0],
                    *tint,
                    key.as_str(),
                )),
                _ => None,
            })
            .collect();
        // GO + Left + Right + DIFFICULTY + BACK + SORT + RETRY = 7 halo wedges, all at WEDGE_RADIUS.
        // GO, DIFFICULTY and BACK share the DECIDE_BTN halo tint; BACK/SORT use narrow uT_CMbtn010
        // and DIFFICULTY uses medium uT_CMbtn008 while GO/Nav/RETRY keep wide uT_CMbtn005.
        assert_eq!(wedges.len(), 7);
        assert_eq!(
            wedges
                .iter()
                .filter(|(_, tint, _)| *tint == DECIDE_BTN)
                .count(),
            3
        );
        assert_eq!(
            wedges
                .iter()
                .filter(|(_, _, k)| k.ends_with("uT_CMbtn005"))
                .count(),
            4
        );
        assert_eq!(
            wedges
                .iter()
                .filter(|(_, _, k)| k.ends_with("uT_CMbtn008"))
                .count(),
            1
        );
        assert_eq!(
            wedges
                .iter()
                .filter(|(_, _, k)| k.ends_with("uT_CMbtn010"))
                .count(),
            2
        );
        let scale = c.ring().scale;
        for (w, _, _) in &wedges {
            let r = (w[0] - center[0]).hypot(w[1] - center[1]) / scale;
            assert!(
                (r - WEDGE_RADIUS).abs() < 1e-2,
                "wedge radius {r} != {WEDGE_RADIUS}"
            );
            assert!(
                r + WEDGE_HEIGHT / 2.0 >= CIRCLE_R,
                "halo outer reach {} < CIRCLE_R",
                r + WEDGE_HEIGHT / 2.0
            );
        }

        // BACK (+51°), SORT (-51°) and Left (+27°), Right (-27°) hitboxes mirror around centre.
        let hitbox = |action| v.buttons.iter().find(|(_, a)| *a == action).unwrap().0;
        let assert_mirror = |a, b| {
            let (ra, rb) = (hitbox(a), hitbox(b));
            let (ca, cb) = (
                [ra.x + ra.w / 2.0, ra.y + ra.h / 2.0],
                [rb.x + rb.w / 2.0, rb.y + rb.h / 2.0],
            );
            assert!(((ca[0] - center[0]) + (cb[0] - center[0])).abs() < 1e-2);
            assert!((ca[1] - cb[1]).abs() < 1e-2);
            assert!((ra.w - rb.w).abs() < 1e-2 && (ra.h - rb.h).abs() < 1e-2);
        };
        assert_mirror(Action::Back, Action::NextSort);
        assert_mirror(Action::Left, Action::Right);

        // Both the icon and label of every halo tab trigger the button cleanly.
        assert_eq!(
            v.hit(c.pt(rim_point(51.0, WEDGE_CONTENT_RADIUS, -24.0))),
            Some(Action::Back)
        );
        assert_eq!(
            v.hit(c.pt(rim_point(51.0, WEDGE_CONTENT_RADIUS, 18.0))),
            Some(Action::Back)
        );
        assert_eq!(
            v.hit(c.pt(rim_point(-51.0, WEDGE_CONTENT_RADIUS, -26.0))),
            Some(Action::NextSort)
        );
        assert_eq!(
            v.hit(c.pt(rim_point(-51.0, WEDGE_CONTENT_RADIUS, 20.0))),
            Some(Action::NextSort)
        );
        assert_eq!(
            v.hit(c.pt(rim_point(-24.0, WEDGE_CONTENT_RADIUS, -25.0))),
            Some(Action::Retry)
        );
        assert_eq!(
            v.hit(c.pt(rim_point(-24.0, WEDGE_CONTENT_RADIUS, 19.0))),
            Some(Action::Retry)
        );
    }

    #[test]
    fn frame_halo_pulses_smoothly_and_scales_with_alpha() {
        let (b0, f0) = halo_wave(0.0);
        let peak_t = 0.5 / 1.8;
        let (bp, fp) = halo_wave(peak_t);
        assert!(b0.abs() < 1e-6 && f0.abs() < 1e-6);
        assert!((bp - 1.0).abs() < 1e-5 && (fp - 1.0).abs() < 1e-5);

        let c = Canvas::fit(1080.0, 1080.0);
        let run = |t: f32, alpha: f32| {
            let mut p = Painter::new(c);
            let mut layers = Vec::new();
            let tint = frame_halo(&mut p, t, alpha, hex(0xffe7ff, 1.0), |_, pad, col| {
                layers.push((pad, col));
            });
            (layers, tint)
        };
        let (l0, t0) = run(0.0, 1.0);
        let (lp, tp) = run(peak_t, 1.0);
        let (l_half, t_half) = run(peak_t, 0.5);
        assert_eq!(l0.len(), 3);
        for (a, b) in l0.iter().zip(&lp) {
            assert!(b.0 > a.0, "expected halo pad expansion at peak");
            assert!(b.1[3] > a.1[3], "expected brighter halo alpha at peak");
        }
        assert!(tp[0] >= t0[0] && tp[1] > t0[1] && tp[2] >= t0[2]);
        assert!((l_half[0].1[3] - 0.5 * lp[0].1[3]).abs() < 1e-6);
        assert!((t_half[3] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn rim_halo_breathes_and_flashes_only_matching_action() {
        assert_eq!(rim_pulse(0.0), 0.0);
        assert_eq!(rim_halo_tint(DECIDE_BTN, 0.0, 0.0), DECIDE_BTN);
        assert_eq!(rim_flash_intensity(0.0), 1.0);
        assert!(rim_flash_intensity(RIM_FLASH_SECS * 0.5) > 0.0);
        assert_eq!(rim_flash_intensity(RIM_FLASH_SECS), 0.0);
        assert_eq!(rim_flash_intensity(-0.1), 0.0);

        let peak_t = 0.5 / 0.65;
        let pulsed = rim_halo_tint(MENU_BTN, peak_t, 0.0);
        assert!(pulsed[0] > MENU_BTN[0] && pulsed[1] > MENU_BTN[1] && pulsed[2] > MENU_BTN[2]);

        let c = Canvas::fit(1080.0, 1080.0);
        let rim_cfg = RimButtons {
            back: true,
            sort: Some("DEFAULT"),
        };
        let mut p_idle = Painter::new(c);
        rim(&mut p_idle, rim_cfg);
        genre_jump(&mut p_idle);
        let idle_wedges = p_idle
            .finish()
            .items
            .into_iter()
            .filter(
                |i| matches!(i, crate::ui::Item::Image { key, .. } if key.contains("uT_CMbtn0")),
            )
            .count();

        let mut p_flash = Painter::new(c).with_rim(RimAnim {
            time: peak_t,
            flash: Some((Action::Back, 1.0)),
        });
        rim(&mut p_flash, rim_cfg);
        genre_jump(&mut p_flash);
        let flash_items = p_flash.finish();
        let flash_wedges = flash_items
            .items
            .iter()
            .filter(
                |i| matches!(i, crate::ui::Item::Image { key, .. } if key.contains("uT_CMbtn0")),
            )
            .count();
        // Only the triggered BACK button receives the extra press-flash overlay.
        assert_eq!(flash_wedges, idle_wedges + 1);
        assert_eq!(
            flash_items.hit(c.pt(rim_point(102.0, WEDGE_RADIUS, 0.0))),
            Some(Action::Genre(-1))
        );
        assert_eq!(
            flash_items.hit(c.pt(rim_point(-102.0, WEDGE_RADIUS, 0.0))),
            Some(Action::Genre(1))
        );
    }
}
