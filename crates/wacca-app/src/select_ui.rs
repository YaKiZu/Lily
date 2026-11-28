//! Song select, `BP_Select_page02`: a horizontal wheel of song panels (`Select_menu_OBJ09`)
//! around the selected song (`Select_menu_OBJ08`), the jacket strip above (`Select_menu_OBJ11`),
//! genre tabs (`Select_menu_OBJ12`) and the difficulty plate with level, best score and song
//! info at the bottom (`Select_menu_OBJ07`). Difficulty is chosen here with the DIFFICULTY
//! button, as in the original (there is no separate difficulty screen).

use wacca_game::catalog::Song;
use wacca_game::grade::{Grade, Lamp};
use wacca_game::save::SaveData;
use wacca_render::style::Rgba;
use wacca_render::text::{Align, Face, UiMaterial};

use crate::canvas::{BoxSlice, Canvas, FULL, MID, MIRROR, Painter, hex};
use crate::category::{self, Genre};
use crate::chrome::{self, INK, PINK, RimButtons, WHITE};
use crate::hud::format_score;
use crate::labels;
use crate::select::{SongList, effective};
use crate::ui::{Action, View};

/// Tint of the selected song's frame (`Select_menu_OBJ08`, measured on the E3 frames).
const HIGHLIGHT: Rgba = hex(0xffe7ff, 1.0);
const VIOLET: Rgba = hex(0x8300a0, 1.0);
const PANEL_GREY: Rgba = hex(0x4d4d4d, 1.0);

/// `musicpanel` (0, 60) + `OBJ09_*`: offset from the cursor → position, brightness
/// (`BP_Select_page02` coordinates).
const PANELS: [(f32, [f32; 2], f32); 7] = [
    (-3.0, [-600.0, 150.0], 0.7),
    (-2.0, [-426.0, 92.0], 0.8),
    (-1.0, [-255.0, 60.0], 1.0),
    (0.0, [0.0, 60.0], 1.0),
    (1.0, [245.0, 60.0], 1.0),
    (2.0, [435.0, 85.0], 0.8),
    (3.0, [620.0, 150.0], 0.7),
];

/// `jaketPanel` (0, -155) + `Select_menu_OBJ11_*`: offset → position, scale.
const MINIS: [(f32, [f32; 2], f32); 15] = [
    (-7.0, [-520.0, -129.0], 0.65),
    (-6.0, [-450.0, -137.0], 0.65),
    (-5.0, [-380.0, -145.0], 0.65),
    (-4.0, [-310.0, -153.0], 0.65),
    (-3.0, [-240.0, -161.0], 0.65),
    (-2.0, [-170.0, -169.0], 0.65),
    (-1.0, [-100.0, -177.0], 0.65),
    (0.0, [0.0, -155.0], 1.0),
    (1.0, [100.0, -177.0], 0.65),
    (2.0, [170.0, -169.0], 0.65),
    (3.0, [240.0, -161.0], 0.65),
    (4.0, [310.0, -153.0], 0.65),
    (5.0, [380.0, -145.0], 0.65),
    (6.0, [450.0, -137.0], 0.65),
    (7.0, [580.0, -115.0], 0.65),
];

/// Interpolated `(position, scale-or-brightness)` at fractional offset `k` in `table`.
pub fn lerp_slot(table: &[(f32, [f32; 2], f32)], k: f32) -> Option<([f32; 2], f32)> {
    table.windows(2).find_map(|w| {
        let ((k0, p0, s0), (k1, p1, s1)) = (w[0], w[1]);
        (k0..=k1).contains(&k).then(|| {
            let t = k - k0;
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            ([lerp(p0[0], p1[0]), lerp(p0[1], p1[1])], lerp(s0, s1))
        })
    })
}

/// Shortest signed step from cursor `from` to `to` on a wheel of `len` entries.
pub fn wrap_delta(from: usize, to: usize, len: usize) -> i32 {
    if len == 0 {
        return 0;
    }
    let len = len as i64;
    let d = (to as i64 - from as i64).rem_euclid(len);
    (if d > len / 2 { d - len } else { d }) as i32
}

fn dim(c: Rgba, k: f32) -> Rgba {
    [c[0] * k, c[1] * k, c[2] * k, c[3]]
}

/// `Select_menu_OBJ09`: a song panel (grey plate, framed jacket, level, best, title strip).
fn song_panel(
    p: &mut Painter,
    song: &Song,
    list: &SongList,
    save: &SaveData,
    at: [f32; 2],
    k: f32,
) {
    let o = |dx: f32, dy: f32| [at[0] + dx, at[1] + dy];
    p.tex_box(
        "uT_STmenu_obj042",
        at,
        [240.0, 300.0],
        MID,
        BoxSlice {
            tex_size: [54.0, 54.0],
            margin: [0.5; 4],
            scale: 1.0,
            mirror_x: false,
        },
        dim(PANEL_GREY, k),
    );
    p.fill(o(0.0, 144.0), [226.0, 50.0], [0.5, 1.0], INK);
    p.fill(o(0.0, -30.0), [198.0, 198.0], MID, INK);
    p.fill(o(0.0, -30.0), [194.0, 194.0], MID, dim(WHITE, k));
    p.jacket(&song.jacket, o(0.0, -30.0), 190.0);
    if k < 1.0 {
        p.fill(o(0.0, -30.0), [190.0, 190.0], MID, hex(0, 1.0 - k));
    }
    let max = Some(193.0);
    p.text_fit(&song.title, o(0.0, 108.0), 11.0, WHITE, Align::Center, max);
    p.fill(o(0.0, 120.0), [198.0, 1.0], MID, WHITE);
    p.text_fit(&song.artist, o(0.0, 132.0), 8.0, PINK, Align::Center, max);
    if let Some(c) = effective(song, list.wanted()) {
        p.tex("uT_STmenu_obj008", o(-85.0, 79.0), [28.0, 28.0], INK);
        p.text(
            labels::level(c.level),
            o(-85.0, 84.0),
            8.0,
            WHITE,
            Align::Center,
        );
        let record = save
            .record(song.id, c.difficulty)
            .filter(|r| r.play_count > 0);
        let best = record.map_or(0, |r| r.best_score);
        if let Some(rec) = record {
            draw_badges(p, rec, o(-48.0, 82.0), o(-24.0, 82.0), 22.0, dim(WHITE, k));
        }
        p.text(format_score(best), o(31.0, 83.0), 8.0, WHITE, Align::Center);
    }
}

/// `Select_menu_OBJ11`: small jacket framed in its genre colour.
fn mini(p: &mut Painter, song: &Song, at: [f32; 2], s: f32) {
    p.fill(
        at,
        [105.0 * s, 105.0 * s],
        MID,
        category::info(song.genre).color,
    );
    p.fill(at, [94.0 * s, 94.0 * s], MID, INK);
    p.jacket(&song.jacket, at, 90.0 * s);
}

/// Connector lines between the jacket strip and the panels (`lineALL`), matching `BP_Select_page02`.
fn connectors(p: &mut Painter) {
    for side in [-1.0, 1.0] {
        let x = |v: f32| v * side;
        for (dot, corner, end, end_dot) in [
            (
                [-170.0, -116.0],
                [-425.5, -72.0],
                [-425.5, -2.0],
                Some([-425.5, -14.0]),
            ),
            ([-100.0, -116.0], [-343.6, -59.8], [-343.6, -24.0], None),
        ] {
            let (d, c, e) = (
                [x(dot[0]), dot[1]],
                [x(corner[0]), corner[1]],
                [x(end[0]), end[1]],
            );
            p.line(d, c, 6.0, INK);
            p.line(c, e, 6.0, INK);
            p.line(d, [d[0], -166.0], 6.0, INK);
            p.tex("uT_CMen16_00", c, [6.0, 6.0], INK);
            p.tex("uT_CMen16_00", d, [16.0, 16.0], INK);
            if let Some(ed) = end_dot {
                p.tex("uT_CMen16_00", [x(ed[0]), ed[1]], [16.0, 16.0], INK);
            }
        }
    }
    p.line([0.0, -105.0], [0.0, -71.0], 6.0, INK);
    p.tex("uT_CMen16_00", [0.0, -88.0], [16.0, 16.0], INK);
}

/// `Select_menu_OBJ12`: previous / current / next genre tabs (`BP_Select_page02`, `y = -248`),
/// centred inside `plate01` between `uT_STmenu_obj018` (`-276`) and the upper sawtooth (`-215`).
fn genre_tabs(p: &mut Painter, list: &SongList) {
    const TAB_Y: f32 = -248.0;
    let genres = list.genres();
    let Some(g) = list.genre() else { return };
    let Some(i) = genres.iter().position(|&x| x == g) else {
        return;
    };
    let n = genres.len() as i64;
    let at = |k: i64| category::info(genres[(i as i64 + k).rem_euclid(n) as usize]);
    let tab = |p: &mut Painter, g: &Genre, x: f32, s: f32| {
        p.material(
            UiMaterial::SelectTab,
            ([x, TAB_Y], [140.0 * s, 40.0 * s]),
            &["uT_STmenu_obj049"],
            &[g.tab, g.color],
            WHITE,
        );
        p.text_outlined(g.name, [x, TAB_Y], 13.0 * s, WHITE, INK, 1.5 * s);
    };
    tab(p, &at(-1), -120.0, 0.6);
    tab(p, &at(1), 120.0, 0.6);
    tab(p, &at(0), 0.0, 1.0);
    p.tex("uT_STmenu_obj045", [-178.0, TAB_Y], [20.0, 20.0], PINK);
    p.tex_ex(
        "uT_STmenu_obj045",
        [178.0, TAB_Y],
        [20.0, 20.0],
        MID,
        MIRROR,
        0.0,
        PINK,
    );
    p.button([-150.0, TAB_Y], [90.0, 40.0], Action::Genre(-1));
    p.button([150.0, TAB_Y], [90.0, 40.0], Action::Genre(1));
}

/// Song number in the folder, top right (`VB_music` `Image_37` capsule + `musci_1..3` in
/// bold `Face::Ui`, the default `TT_RODINNTLG-EB` typeface of `DF-KaGei-W6_Font`).
fn counter(p: &mut Painter, list: &SongList) {
    p.tex_box(
        "uT_CMen128_00",
        [456.0, -255.0],
        [500.0, 64.0],
        MID,
        BoxSlice {
            tex_size: [128.0, 128.0],
            margin: [0.5; 4],
            scale: 0.5,
            mirror_x: false,
        },
        INK,
    );
    let cur = (list.cursor() + 1).to_string();
    p.text_face(cur, [294.0, -253.0], 40.0, VIOLET, (Align::Right, Face::Ui));
    p.text_face(
        format!("/{}", list.len()),
        [298.0, -247.0],
        28.0,
        VIOLET,
        (Align::Left, Face::Ui),
    );
}

/// Centre, radii and subdivisions of the first half-arc on `uT_STmenu_obj055` (`166×160` stretched
/// to `[70, 70]` aligned at `[-279, 350]` / `[279, 350]`, fitted within 0.15 px).
const PLATE_ARC_CX: f32 = 285.35;
const PLATE_ARC_RX: f32 = 34.14;
const PLATE_ARC_RY: f32 = 35.64;
const PLATE_TOP: f32 = 315.0;
const PLATE_BOTTOM: f32 = 385.0;
const PLATE_MID_Y: f32 = 350.0;
const PLATE_SEGMENTS: usize = 16;

/// Horizontal distance from centre (`±x`) to the midline of the first crescent arc at `y`.
fn info_plate_arc_x(y: f32) -> f32 {
    let t = ((y - PLATE_MID_Y) / PLATE_ARC_RY).clamp(-1.0, 1.0);
    PLATE_ARC_CX + PLATE_ARC_RX * (1.0 - t * t).sqrt()
}

/// Convex song title/artist plaque polygon (`info_music`) extending out on both sides to trace the
/// exact curvature of the first crescent half-arc of `uT_STmenu_obj055`.
fn info_music_plate_points() -> Vec<[f32; 2]> {
    let mut pts = Vec::with_capacity(2 * (PLATE_SEGMENTS + 1));
    for i in 0..=PLATE_SEGMENTS {
        let y = PLATE_TOP + (PLATE_BOTTOM - PLATE_TOP) * (i as f32 / PLATE_SEGMENTS as f32);
        pts.push([info_plate_arc_x(y), y]);
    }
    for i in (0..=PLATE_SEGMENTS).rev() {
        let y = PLATE_TOP + (PLATE_BOTTOM - PLATE_TOP) * (i as f32 / PLATE_SEGMENTS as f32);
        pts.push([-info_plate_arc_x(y), y]);
    }
    pts
}

/// Maps ASCII letters and digits to fullwidth characters matching `Select_menu_OBJ07`
/// (`ＳＣＯＲＥ`, `ＥＸＰＥＲＴ`, `ＢＰＭ`, `０..９`), so `TT_RODINNTLG-EB` renders wide 1 em glyphs
/// rather than condensed halfwidth ones.
fn fullwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0'..='9' | 'A'..='Z' | 'a'..='z' => char::from_u32(u32::from(c) + 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// `Select_menu_OBJ07` at (0, 190): difficulty plate, level, best score, song info.
pub fn info_plate(p: &mut Painter, list: &SongList, save: &SaveData) {
    let Some((song, chart)) = list.chart() else {
        return;
    };
    let d = chart.difficulty;
    let [flag, font] = labels::difficulty_flags(d);
    // `plate_L` and `plate_R`: 9-slice (`DrawAs::Box`, `Margin = 0.5`) keeps the 54-unit inner
    // triangular rise 1:1 behind `LV_deco` while stretching only `u = 0.5` as a flat plateau.
    let plate_slice = |mirror_x| BoxSlice {
        tex_size: [108.0, 400.0],
        margin: [0.5; 4],
        scale: 1.0,
        mirror_x,
    };
    p.tex_box(
        "uT_STmenu_obj038",
        [0.0, 190.0],
        [600.0, 400.0],
        [1.0, 0.0],
        plate_slice(false),
        flag,
    );
    p.tex_box(
        "uT_STmenu_obj038",
        [0.0, 190.0],
        [600.0, 400.0],
        [0.0, 0.0],
        plate_slice(true),
        flag,
    );
    // `clip_shadow`: the plate darkens below the info bar.
    p.fill([0.0, 315.0], [1080.0, 280.0], [0.5, 0.0], hex(0, 0.25));

    // `LV`: triangle with the level, "Lv." and the difficulty name (`t_difficulty`).
    p.tex("uT_STmenu_obj008", [0.0, 260.0], [90.0, 90.0], INK);
    let lv = labels::level(chart.level);
    let x = if lv.ends_with('+') { 8.0 } else { 0.0 };
    p.text_outlined(&lv, [x, 280.0], 32.0, font, INK, 2.0);
    p.text("Lv.", [-48.0, 291.0], 25.0, INK, Align::Right);
    p.text(
        labels::difficulty(d),
        [-46.0, 270.0],
        10.0,
        WHITE,
        Align::Right,
    );

    // `info_score` (`t_score00`, `t_score01`) & clear/rank badges (`CH_icon00`, `CH_icon01`).
    let record = save.record(song.id, d).filter(|r| r.play_count > 0);
    let best = record.map_or(0, |r| r.best_score);
    p.text(
        fullwidth("SCORE"),
        [250.0, 278.0],
        10.0,
        WHITE,
        Align::Center,
    );
    p.text(
        fullwidth(&format_score(best)),
        [250.0, 300.0],
        15.0,
        WHITE,
        Align::Center,
    );
    if let Some(rec) = record {
        draw_badges(p, rec, [100.0, 282.0], [152.0, 282.0], 50.0, WHITE);
    }

    // `info_music` at (0, 350): curved song plaque seamlessly meeting the first half-arc of
    // `uT_STmenu_obj055` on both sides, white `Image_12` divider rule and `uT_WC11` BPM pill.
    p.fill([0.0, 350.0], [1080.0, 70.0], MID, hex(0x0b0b1d, 0.3));
    let plate = info_music_plate_points();
    p.poly(&plate, INK);
    p.tex_ex(
        "uT_STmenu_obj055",
        [-279.0, 350.0],
        [70.0, 70.0],
        [1.0, 0.5],
        FULL,
        0.0,
        INK,
    );
    p.tex_ex(
        "uT_STmenu_obj055",
        [279.0, 350.0],
        [70.0, 70.0],
        [0.0, 0.5],
        MIRROR,
        0.0,
        INK,
    );
    p.fill([0.0, 350.0], [510.0, 1.0], MID, WHITE);
    let max = Some(410.0);
    p.text_face_fit(
        &song.title,
        [-47.0, 336.0],
        16.0,
        WHITE,
        (Align::Center, Face::Kakugo),
        max,
    );
    p.text_face_fit(
        &song.artist,
        [-47.0, 367.0],
        14.0,
        PINK,
        (Align::Center, Face::Kakugo),
        max,
    );
    p.tex_box(
        "uT_WC11",
        [234.4, 350.0],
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
    p.text("BPM", [195.4, 351.0], 8.0, PINK, Align::Center);
    p.text_fit(
        &song.bpm,
        [251.4, 351.0],
        10.0,
        WHITE,
        Align::Center,
        Some(80.0),
    );
}

fn draw_badges(
    p: &mut Painter,
    rec: &wacca_game::save::ChartRecord,
    lamp_at: [f32; 2],
    rank_at: [f32; 2],
    size: f32,
    tint: Rgba,
) {
    p.tex(lamp_badge(rec.best_lamp), lamp_at, [size, size], tint);
    let grade = rec
        .best_grade
        .unwrap_or_else(|| Grade::of(rec.best_score, 0));
    p.tex(rank_badge(grade), rank_at, [size, size], tint);
}

fn lamp_badge(lamp: Lamp) -> &'static str {
    match lamp {
        Lamp::Failed => "CHANGE/uT_CH_STicn_achieve00",
        Lamp::Clear => "CHANGE/uT_CH_STicn_achieve05",
        Lamp::Missless => "CHANGE/uT_CH_STicn_achieve07",
        Lamp::FullCombo => "CHANGE/uT_CH_STicn_achieve02",
        Lamp::AllMarvelous => "CHANGE/uT_CH_STicn_achieve03",
    }
}

fn rank_badge(grade: Grade) -> &'static str {
    match grade {
        Grade::D => "CLEARRANK/uT_CR_002",
        Grade::C => "CLEARRANK/uT_CR_003",
        Grade::B => "CLEARRANK/uT_CR_004",
        Grade::A => "CLEARRANK/uT_CR_005",
        Grade::AA => "CLEARRANK/uT_CR_006",
        Grade::AAA => "CLEARRANK/uT_CR_007",
        Grade::S => "CLEARRANK/uT_CR_008",
        Grade::SPlus => "CLEARRANK/uT_CR_012",
        Grade::SS => "CLEARRANK/uT_CR_009",
        Grade::SsPlus => "CLEARRANK/uT_CR_013",
        Grade::SSS => "CLEARRANK/uT_CR_010",
        Grade::SssPlus => "CLEARRANK/uT_CR_014",
        Grade::Master => "CLEARRANK/uT_CR_011",
    }
}

/// Left/right navigation arrows attached next to the central selected song frame.
fn nav_arrows(p: &mut Painter) {
    p.tex("uT_STmenu_obj045", [-158.0, 53.0], [25.0, 32.0], INK);
    p.button([-158.0, 53.0], [48.0, 64.0], Action::Left);
    p.tex_ex(
        "uT_STmenu_obj045",
        [160.0, 53.0],
        [26.0, 32.0],
        MID,
        MIRROR,
        0.0,
        INK,
    );
    p.button([160.0, 53.0], [48.0, 64.0], Action::Right);
}

/// The song select screen. `shift` is the wheel's visual offset in songs (eases to 0); `t` is the
/// elapsed screen time (s) driving the central frame flash/halo.
#[cfg(test)]
pub fn view(
    c: Canvas,
    list: &SongList,
    shift: f32,
    t: f32,
    save: &SaveData,
    who: &chrome::Player,
) -> View {
    view_with_rim(
        c,
        list,
        shift,
        t,
        save,
        who,
        crate::canvas::RimAnim::idle(t),
    )
}

/// Song selection wheel with explicit rim halo animation state.
pub fn view_with_rim(
    c: Canvas,
    list: &SongList,
    shift: f32,
    t: f32,
    save: &SaveData,
    who: &chrome::Player,
    rim: crate::canvas::RimAnim,
) -> View {
    let mut p = Painter::new(c).with_rim(rim);
    chrome::background(&mut p, chrome::SELECT_BACKDROP);
    // `plate00`: grey zigzag strip behind the mini-jacket row (`BP_Select_page02`).
    p.mirrored(
        "uT_STmenu_obj015",
        [0.0, -216.0],
        [547.0, 351.0],
        0.5,
        WHITE,
    );
    connectors(&mut p);

    if list.len() > 0 {
        // Background layer: draw neighbour panels first so the foreground central halo, white
        // frame, selected jacket and navigation arrows sit in front of their inner edges.
        for k in [-3, 3, -2, 2, -1, 1] {
            if let (Some((at, bright)), Some(song)) =
                (lerp_slot(&PANELS, k as f32 + shift), list.around(k))
            {
                song_panel(&mut p, song, list, save, at, bright);
                p.button(at, [230.0, 290.0], Action::Scroll(k));
            }
        }
        if shift.abs() >= 0.5
            && let (Some((at, bright)), Some(song)) = (lerp_slot(&PANELS, shift), list.around(0))
        {
            song_panel(&mut p, song, list, save, at, bright);
        }

        // Foreground white frame (`Select_menu_OBJ08` `Image_4`/`Image_5`) + active additive halo
        // pulse (`Image_0`/`Image_1` `uM_CM_active01_2`: speed 2.2, color0 black -> color1 violet).
        p.mirrored(
            "uT_STmenu_obj041",
            [0.0, 22.0],
            [196.0, 604.0],
            0.5,
            HIGHLIGHT,
        );
        p.mirrored_material(
            UiMaterial::ActiveGlow,
            "uT_STmenu_obj041",
            [0.0, 22.0],
            [196.0, 604.0],
            0.5,
            &[
                [t, 2.2, 0.0, 0.0],
                [0.10, 0.0, 0.06, 1.0],
                [0.95, 0.04, 0.55, 1.0],
            ],
            WHITE,
        );
    }

    // `plate01` (dark zigzag cutting across `plate00` to carve the upper sawtooth border)
    // and `VB_music`'s curved violet arch (`uT_STmenu_obj018`), framing the top of `obj041`.
    p.mirrored("uT_STmenu_obj015", [0.0, -295.0], [656.0, 316.0], 0.5, INK);
    p.mirrored(
        "uT_STmenu_obj018",
        [0.0, -306.0],
        [564.0, 200.0],
        0.5,
        WHITE,
    );

    if list.len() > 0 {
        for k in -7..=7 {
            if let (Some((at, s)), Some(song)) =
                (lerp_slot(&MINIS, k as f32 + shift), list.around(k))
            {
                mini(&mut p, song, at, s);
                if k != 0 {
                    p.button(at, [68.0, 68.0], Action::Scroll(k));
                }
            }
        }
        // Foreground selected jacket/card, bottom info plate, then left/right arrows on top.
        if let Some(song) = list.current() {
            let a = (1.0 - 2.0 * shift.abs()).clamp(0.0, 1.0);
            p.fill([0.0, 60.0], [264.0, 264.0], MID, INK);
            p.fill(
                [0.0, 60.0],
                [254.0, 254.0],
                MID,
                category::info(song.genre).color,
            );
            p.jacket(&song.jacket, [0.0, 60.0], 244.0);
            if a < 1.0 {
                p.fill(
                    [0.0, 60.0],
                    [244.0, 244.0],
                    MID,
                    [HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2], 1.0 - a],
                );
            }
            p.button([0.0, 60.0], [264.0, 264.0], Action::Confirm);
        }
        info_plate(&mut p, list, save);
        nav_arrows(&mut p);
    }
    genre_tabs(&mut p, list);
    counter(&mut p, list);
    chrome::genre_jump(&mut p);
    chrome::user_plate(&mut p, who);
    chrome::rim(
        &mut p,
        RimButtons {
            back: true,
            sort: Some(list.sort().label()),
        },
    );
    p.circle_mask();
    p.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::tests::list;

    #[test]
    fn wheel_steps_take_the_short_way_round() {
        assert_eq!(wrap_delta(0, 1, 10), 1);
        assert_eq!(wrap_delta(0, 9, 10), -1);
        assert_eq!(wrap_delta(8, 1, 10), 3);
        assert_eq!(wrap_delta(3, 3, 10), 0);
        assert_eq!(wrap_delta(0, 0, 0), 0);
    }

    #[test]
    fn slot_tables_interpolate() {
        assert_eq!(lerp_slot(&PANELS, 0.0), Some(([0.0, 60.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, 0.5), Some(([122.5, 60.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, -1.0), Some(([-255.0, 60.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, 1.0), Some(([245.0, 60.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, -2.0), Some(([-426.0, 92.0], 0.8)));
        assert_eq!(lerp_slot(&PANELS, 2.0), Some(([435.0, 85.0], 0.8)));
        assert_eq!(lerp_slot(&PANELS, 3.5), None);
        assert_eq!(lerp_slot(&MINIS, 0.0), Some(([0.0, -155.0], 1.0)));
    }

    #[test]
    fn view_shows_the_selected_chart_and_neighbours() {
        let mut l = list(); // all songs; cursor on song 2 (Hard/Expert 13.7/Inferno)
        l.set_genre(Some(0));
        l.set_difficulty(wacca_chart::Difficulty::Expert);
        let c = Canvas::fit(1080.0, 1080.0);
        let v = view(
            c,
            &l,
            0.0,
            0.0,
            &SaveData::default(),
            &chrome::Player::default(),
        );
        let texts = v.texts();
        assert!(texts.contains(&"A") && texts.contains(&"13+") && texts.contains(&"EXPERT"));
        assert!(texts.contains(&"ＳＣＯＲＥ") && texts.contains(&"０") && texts.contains(&"BPM"));
        assert!(texts.contains(&"C") && texts.contains(&"ANIME / POP"));
        assert!(texts.contains(&"1") && texts.contains(&"/2"));
        assert!(texts.contains(&"GENRE") && texts.contains(&"JUMP"));
        assert_eq!(v.hit(c.pt([0.0, 60.0])), Some(Action::Confirm));
        assert_eq!(v.hit(c.pt([-158.0, 53.0])), Some(Action::Left));
        assert_eq!(v.hit(c.pt([160.0, 53.0])), Some(Action::Right));
        assert_eq!(v.hit(c.pt([245.0, 30.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([245.0, 60.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([245.0, 200.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([-492.0, 0.0])), Some(Action::Difficulty));
        assert_eq!(v.hit(c.pt([-150.0, -248.0])), Some(Action::Genre(-1)));
        assert_eq!(v.hit(c.pt([150.0, -248.0])), Some(Action::Genre(1)));
        assert_eq!(
            v.hit(c.pt(chrome::rim_point(102.0, chrome::WEDGE_RADIUS, 0.0))),
            Some(Action::Genre(-1))
        );
        assert_eq!(
            v.hit(c.pt(chrome::rim_point(-102.0, chrome::WEDGE_RADIUS, 0.0))),
            Some(Action::Genre(1))
        );
        let decide_halos = v
            .items
            .iter()
            .filter(|i| matches!(i, crate::ui::Item::Image { key, tint, .. } if key.contains("uT_CMbtn0") && *tint == chrome::DECIDE_BTN))
            .count();
        assert_eq!(decide_halos, 3);
        let narrow_halos = v
            .items
            .iter()
            .filter(
                |i| matches!(i, crate::ui::Item::Image { key, .. } if key.ends_with("uT_CMbtn010")),
            )
            .count();
        assert_eq!(narrow_halos, 4); // BACK, SORT, GenrePrev, GenreNext

        // Lateral cards (`uT_STmenu_obj042`) use 9-slice `Box` (9 pieces each) wrapping full card height.
        let obj42_panels = v
            .items
            .iter()
            .filter(|i| matches!(i, crate::ui::Item::Image { key, .. } if key.ends_with("uT_STmenu_obj042")))
            .count();
        assert!(obj42_panels >= 18);

        // Header draws `plate00` (`WHITE`) -> carousel -> `plate01` (`INK`) -> `VB_music` curved arch (`uT_STmenu_obj018`),
        // without flat fill header rectangles.
        let flat_header = v.items.iter().any(|i| {
            matches!(
                i,
                crate::ui::Item::Fill { rect, .. }
                    if (rect.w - 1080.0 * c.ring().scale).abs() < 1.0
                        && (rect.h - 37.0 * c.ring().scale).abs() < 1.0
            )
        });
        assert!(!flat_header);
        let plate00_idx = v
            .items
            .iter()
            .position(|i| matches!(i, crate::ui::Item::Image { key, tint, .. } if key.ends_with("uT_STmenu_obj015") && *tint == WHITE))
            .unwrap();
        let plate01_idx = v
            .items
            .iter()
            .position(|i| matches!(i, crate::ui::Item::Image { key, tint, .. } if key.ends_with("uT_STmenu_obj015") && *tint == INK))
            .unwrap();
        let obj18_idx = v
            .items
            .iter()
            .position(|i| matches!(i, crate::ui::Item::Image { key, .. } if key.ends_with("uT_STmenu_obj018")))
            .unwrap();
        assert!(plate00_idx < plate01_idx && plate01_idx < obj18_idx);

        // Top genre bar at y = -248; right counter uses `uT_CMen128_00` capsule + bold `Face::Ui`.
        let has_capsule = v.items.iter().any(
            |i| matches!(i, crate::ui::Item::Image { key, .. } if key.ends_with("uT_CMen128_00")),
        );
        assert!(has_capsule);
        let (counter_text, counter_face) = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text {
                    text,
                    at,
                    align,
                    face,
                    ..
                } if text == "1" && *align == Align::Right => Some((*at, *face)),
                _ => None,
            })
            .unwrap();
        assert_eq!(counter_face, Face::Ui);
        let want_cur = c.pt([294.0, -253.0]);
        assert!((counter_text[0] - want_cur[0]).abs() < 1.0);
        assert!(
            (counter_text[1]
                - (want_cur[1] - crate::canvas::font_px(40.0) * 0.52 * c.ring().scale))
                .abs()
                < 1.0
        );

        // Info plate title/artist plaque uses a curved convex polygon extending out to the first
        // half-arc of `uT_STmenu_obj055` (~±319.5 at y = 350, ±291.8 at y = 315/385), with
        // title & artist centred around y = 350.
        let flat_bar = v.items.iter().any(|i| {
            matches!(
                i,
                crate::ui::Item::Fill { rect, .. }
                    if (rect.w - 560.0 * c.ring().scale).abs() < 1.0
                        && (rect.h - 70.0 * c.ring().scale).abs() < 1.0
            )
        });
        assert!(!flat_bar);
        let curved_plate = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Poly { points, .. }
                    if points.len() == 2 * (PLATE_SEGMENTS + 1) =>
                {
                    Some(points)
                }
                _ => None,
            })
            .unwrap();
        let plate_min_x = curved_plate
            .iter()
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min);
        let plate_max_x = curved_plate
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((plate_min_x - c.pt([-info_plate_arc_x(350.0), 350.0])[0]).abs() < 0.2);
        assert!((plate_max_x - c.pt([info_plate_arc_x(350.0), 350.0])[0]).abs() < 0.2);
        assert!(plate_max_x > c.pt([318.0, 350.0])[0]);
        assert!((curved_plate[0][0] - c.pt([info_plate_arc_x(315.0), 315.0])[0]).abs() < 0.2);

        let bar_mid = c.pt([0.0, 350.0]);
        let text_mid = c.pt([-47.0, 350.0]);
        let (title_pos, title_face) = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, at, face, .. }
                    if text == "A" && at[1] > bar_mid[1] - 35.0 && at[1] < bar_mid[1] =>
                {
                    Some((*at, *face))
                }
                _ => None,
            })
            .unwrap();
        let (artist_pos, artist_face) = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, at, face, .. }
                    if text == "artist 2" && at[1] > bar_mid[1] && at[1] < bar_mid[1] + 35.0 =>
                {
                    Some((*at, *face))
                }
                _ => None,
            })
            .unwrap();
        assert!((title_pos[0] - text_mid[0]).abs() < 1.0);
        assert!((artist_pos[0] - text_mid[0]).abs() < 1.0);
        assert_eq!((title_face, artist_face), (Face::Kakugo, Face::Kakugo));
        assert!(title_pos[1] < bar_mid[1] && artist_pos[1] > bar_mid[1]);

        // Banner uses 9-slice (`obj038`) with narrow 54-unit inner peak behind `LV_deco`.
        let obj38: Vec<_> = v
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ui::Item::Image { key, rect, .. } if key.ends_with("uT_STmenu_obj038") => {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(obj38.len(), 12);
        assert!(
            obj38
                .iter()
                .any(|r| (r.w - 492.0 * c.ring().scale).abs() < 1.0)
        );
        assert!(
            obj38
                .iter()
                .any(|r| (r.w - 54.0 * c.ring().scale).abs() < 1.0)
        );

        // Difficulty label is white while "Lv." retains `INK`.
        let diff_color = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, color, .. } if text == "EXPERT" => Some(*color),
                _ => None,
            })
            .unwrap();
        let lv_color = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, color, .. } if text == "Lv." => Some(*color),
                _ => None,
            })
            .unwrap();
        assert_eq!((diff_color, lv_color), (WHITE, INK));

        // White divider (`Image_12`) spans 510 units horizontally into the `uT_WC11` BPM capsule.
        assert!(v.items.iter().any(|i| matches!(
            i,
            crate::ui::Item::Fill { rect, color }
                if *color == WHITE
                    && (rect.w - 510.0 * c.ring().scale).abs() < 1.0
                    && (rect.h - 1.0 * c.ring().scale).abs() < 0.2
        )));
        let wc11_count = v
            .items
            .iter()
            .filter(|i| matches!(i, crate::ui::Item::Image { key, .. } if key.ends_with("uT_WC11")))
            .count();
        assert_eq!(wc11_count, 6);

        // Genre tabs use `UiMaterial::SelectTab` with the diagonal band mask `uT_STmenu_obj049`.
        let tab_count = v
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    crate::ui::Item::Material {
                        material: UiMaterial::SelectTab,
                        textures,
                        params,
                        ..
                    } if textures.as_slice() == ["UI/Textures/uT_STmenu_obj049"] && params.len() == 2
                )
            })
            .count();
        assert_eq!(tab_count, 3);

        // Connector segments are opaque 6px-wide quads (`13` segments) plus `11` `INK` join dots.
        let connector_quads = v
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    crate::ui::Item::Poly { points, colors }
                        if points.len() == 4 && colors.iter().all(|&col| col == INK)
                )
            })
            .count();
        let connector_dots = v
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    crate::ui::Item::Image { key, tint, .. }
                        if key == "UI/Textures/uT_CMen16_00" && *tint == INK
                )
            })
            .count();
        assert_eq!((connector_quads, connector_dots), (13, 11));
        assert!(!v.items.iter().any(|i| matches!(
            i,
            crate::ui::Item::Image { key, .. }
                if key.contains("uT_CH_STicn_achieve") || key.contains("uT_CR_")
        )));
    }

    #[test]
    fn clear_and_rank_badges_only_appear_after_a_play() {
        let mut l = list();
        l.set_difficulty(wacca_chart::Difficulty::Expert);
        let c = Canvas::fit(1080.0, 1080.0);
        let player = chrome::Player::default();

        // `play_count == 0` suppresses both badges even if fields are populated.
        let mut save = SaveData::default();
        save.records.insert(
            wacca_game::save::chart_key(2, wacca_chart::Difficulty::Expert),
            wacca_game::save::ChartRecord {
                best_score: 985_000,
                best_lamp: Lamp::FullCombo,
                best_grade: Some(Grade::SSS),
                play_count: 0,
                ..Default::default()
            },
        );
        let v_unplayed = view(c, &l, 0.0, 0.0, &save, &player);
        assert!(!v_unplayed.items.iter().any(|i| matches!(
            i,
            crate::ui::Item::Image { key, .. }
                if key.contains("uT_CH_STicn_achieve") || key.contains("uT_CR_")
        )));

        // Recorded play shows both `CH_icon00` and `CH_icon01` at `[100, 282]` and `[152, 282]`,
        // plus reduced `[22, 22]` badges on played side cards (`k = -1` at `[-255, 60]`).
        let key = wacca_game::save::chart_key(2, wacca_chart::Difficulty::Expert);
        save.records.get_mut(&key).unwrap().play_count = 1;
        save.records.insert(
            wacca_game::save::chart_key(1, wacca_chart::Difficulty::Expert),
            wacca_game::save::ChartRecord {
                best_score: 910_000,
                best_lamp: Lamp::Clear,
                best_grade: Some(Grade::S),
                play_count: 1,
                ..Default::default()
            },
        );
        let v_played = view(c, &l, 0.0, 0.0, &save, &player);
        let has_at_size = |target: &str, pt: [f32; 2], sz: f32| {
            let want = c.pt(pt);
            let want_sz = sz * c.ring().scale;
            v_played.items.iter().any(|i| {
                matches!(
                    i,
                    crate::ui::Item::Image { key, rect, .. }
                        if key == target
                            && (rect.x + rect.w / 2.0 - want[0]).abs() < 1.0
                            && (rect.y + rect.h / 2.0 - want[1]).abs() < 1.0
                            && (rect.w - want_sz).abs() < 1.0
                            && (rect.h - want_sz).abs() < 1.0
                )
            })
        };
        assert!(has_at_size(
            "UI/Textures/CHANGE/uT_CH_STicn_achieve02",
            [100.0, 282.0],
            50.0,
        ));
        assert!(has_at_size(
            "UI/Textures/CLEARRANK/uT_CR_010",
            [152.0, 282.0],
            50.0,
        ));
        assert!(has_at_size(
            "UI/Textures/CHANGE/uT_CH_STicn_achieve05",
            [-255.0 - 48.0, 60.0 + 82.0],
            22.0,
        ));
        assert!(has_at_size(
            "UI/Textures/CLEARRANK/uT_CR_008",
            [-255.0 - 24.0, 60.0 + 82.0],
            22.0,
        ));

        // Missing `best_grade` in older saves falls back to `Grade::of(best_score, 0)`.
        let rec = save.records.get_mut(&key).unwrap();
        rec.best_grade = None;
        rec.best_score = 992_000;
        rec.best_lamp = Lamp::AllMarvelous;
        let v_fallback = view(c, &l, 0.0, 0.0, &save, &player);
        assert!(v_fallback.items.iter().any(|i| matches!(
            i,
            crate::ui::Item::Image { key, .. }
                if key == "UI/Textures/CHANGE/uT_CH_STicn_achieve03"
        )));
        assert!(v_fallback.items.iter().any(|i| matches!(
            i,
            crate::ui::Item::Image { key, .. } if key == "UI/Textures/CLEARRANK/uT_CR_014"
        )));
    }

    #[test]
    fn z_order_keeps_centre_halo_frame_and_arrows_in_front_of_neighbours() {
        let mut l = list(); // 3 songs across genres -> distinct -1, 0, +1 panels
        l.set_difficulty(wacca_chart::Difficulty::Expert);
        l.move_by(1); // song 3 ("J3") selected; neighbours "J2" and "J1"
        let c = Canvas::fit(1080.0, 1080.0);
        let center_y = c.pt([0.0, 0.0])[1];
        let v0 = view(
            c,
            &l,
            0.0,
            0.0,
            &SaveData::default(),
            &chrome::Player::default(),
        );
        let vp = view(
            c,
            &l,
            0.0,
            0.5 / 2.2,
            &SaveData::default(),
            &chrome::Player::default(),
        );

        let frames = |v: &View| -> Vec<(usize, wacca_render::layout::Rect, Rgba)> {
            v.items
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| match item {
                    crate::ui::Item::Image {
                        key, rect, tint, ..
                    } if key.ends_with("uT_STmenu_obj041") => Some((idx, *rect, *tint)),
                    _ => None,
                })
                .collect()
        };
        let glow_layers =
            |v: &View| -> Vec<(usize, wacca_render::layout::Rect, [f32; 4], [f32; 4])> {
                v.items
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, item)| match item {
                        crate::ui::Item::Material {
                            material: UiMaterial::ActiveGlow,
                            rect,
                            uv,
                            textures,
                            params,
                            ..
                        } if textures.iter().any(|k| k.ends_with("uT_STmenu_obj041")) => {
                            Some((idx, *rect, *uv, params[0]))
                        }
                        _ => None,
                    })
                    .collect()
            };
        let f0 = frames(&v0);
        let fp = frames(&vp);
        let g0 = glow_layers(&v0);
        let gp = glow_layers(&vp);
        // 2 mirrored base frames (`Image_4`/`Image_5`) + 2 mirrored `ActiveGlow` overlays (`Image_0`/`Image_1`).
        assert_eq!(f0.len(), 2);
        assert_eq!(fp.len(), 2);
        assert_eq!(g0.len(), 2);
        assert_eq!(gp.len(), 2);
        assert_eq!(g0[0].2, FULL);
        assert_eq!(g0[1].2, MIRROR);
        assert!((g0[0].3[0] - 0.0).abs() < 1e-6 && (g0[0].3[1] - 2.2).abs() < 1e-6);
        assert!((gp[0].3[0] - 0.5 / 2.2).abs() < 1e-6);

        let last_neighbour_panel = vp
            .items
            .iter()
            .rposition(|item| match item {
                crate::ui::Item::Image { key, rect, .. }
                    if key.ends_with("uT_STmenu_obj042") && rect.w >= 180.0 =>
                {
                    true
                }
                crate::ui::Item::Jacket { key, rect }
                    if (key == "J1" || key == "J2") && rect.w >= 150.0 =>
                {
                    true
                }
                _ => false,
            })
            .unwrap();
        let main_frame_first = fp[0].0;
        let main_frame_last = fp[1].0;
        let glow_first = gp[0].0;
        let glow_last = gp[1].0;
        let centre_jacket = vp
            .items
            .iter()
            .position(|item| matches!(item, crate::ui::Item::Jacket { key, rect } if key == "J3" && rect.w >= 200.0))
            .unwrap();
        let nav_arrows: Vec<usize> = vp
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| match item {
                crate::ui::Item::Image { key, rect, .. }
                    if key.ends_with("uT_STmenu_obj045") && rect.y > center_y =>
                {
                    Some(idx)
                }
                _ => None,
            })
            .collect();
        assert_eq!(nav_arrows.len(), 2);
        assert!(last_neighbour_panel < main_frame_first);
        assert!(main_frame_last < glow_first && glow_last < centre_jacket);
        assert!(centre_jacket < nav_arrows[0] && centre_jacket < nav_arrows[1]);

        // Hitboxes inside the overlapping k = -1 / +1 boundaries favour foreground arrows & confirm,
        // and aligned neighbour jackets sit at k = -1 (y = 30) and k = +2 (y = 55).
        let jacket_y = |cx_design: f32| {
            let want_x = c.pt([cx_design, 0.0])[0];
            vp.items
                .iter()
                .find_map(|item| match item {
                    crate::ui::Item::Jacket { key, rect }
                        if key == "J2"
                            && rect.w >= 150.0
                            && (rect.x + rect.w / 2.0 - want_x).abs() < 1.0 =>
                    {
                        Some(rect.y + rect.h / 2.0)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!((jacket_y(-255.0) - c.pt([0.0, 30.0])[1]).abs() < 1.0);
        assert!((jacket_y(435.0) - c.pt([0.0, 55.0])[1]).abs() < 1.0);
        assert_eq!(vp.hit(c.pt([-158.0, 53.0])), Some(Action::Left));
        assert_eq!(vp.hit(c.pt([160.0, 53.0])), Some(Action::Right));
        assert_eq!(vp.hit(c.pt([0.0, 60.0])), Some(Action::Confirm));
        assert_eq!(vp.hit(c.pt([-255.0, 60.0])), Some(Action::Scroll(-1)));
        assert_eq!(vp.hit(c.pt([245.0, 60.0])), Some(Action::Scroll(1)));
        assert_eq!(vp.hit(c.pt([-255.0, 30.0])), Some(Action::Scroll(-1)));
        assert_eq!(vp.hit(c.pt([245.0, 30.0])), Some(Action::Scroll(1)));
    }
}
