//! Song select, `BP_Select_page02`: a horizontal wheel of song panels (`Select_menu_OBJ09`)
//! around the selected song (`Select_menu_OBJ08`), the jacket strip above (`Select_menu_OBJ11`),
//! genre tabs (`Select_menu_OBJ12`) and the difficulty plate with level, best score and song
//! info at the bottom (`Select_menu_OBJ07`). Difficulty is chosen here with the DIFFICULTY
//! button, as in the original (there is no separate difficulty screen).

use wacca_game::catalog::Song;
use wacca_game::save::SaveData;
use wacca_render::style::Rgba;
use wacca_render::text::Align;

use crate::canvas::{Canvas, FULL, MID, MIRROR, Painter, hex};
use crate::category::{self, Genre};
use crate::chrome::{self, INK, Icon, PINK, RimButtons, WHITE};
use crate::hud::format_score;
use crate::labels;
use crate::select::{SongList, effective};
use crate::ui::{Action, View};

/// Tint of the selected song's frame (`Select_menu_OBJ08`, measured on the E3 frames).
const HIGHLIGHT: Rgba = hex(0xffe7ff, 1.0);
const VIOLET: Rgba = hex(0x8300a0, 1.0);
const PANEL_GREY: Rgba = hex(0x4d4d4d, 1.0);

/// `musicpanel` (0, 60) + `OBJ09_*`: offset from the cursor → position, brightness.
/// Neighbours ±1/±2/±3 sit slightly lower so their jackets (`at.y - 30`) line up close to the
/// central card axis (`y = 53..60`) while keeping the title/artist footer clear of `info_plate`.
const PANELS: [(f32, [f32; 2], f32); 7] = [
    (-3.0, [-600.0, 148.0], 0.7),
    (-2.0, [-426.0, 104.0], 0.8),
    (-1.0, [-255.0, 82.0], 1.0),
    (0.0, [0.0, 60.0], 1.0),
    (1.0, [245.0, 82.0], 1.0),
    (2.0, [435.0, 104.0], 0.8),
    (3.0, [620.0, 148.0], 0.7),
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
    p.tex("uT_STmenu_obj042", at, [240.0, 300.0], dim(PANEL_GREY, k));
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
        let best = save
            .record(song.id, c.difficulty)
            .filter(|r| r.play_count > 0)
            .map_or(0, |r| r.best_score);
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

/// Connector lines between the jacket strip and the panels (`lineALL`), measured on frames.
fn connectors(p: &mut Painter) {
    for side in [-1.0, 1.0] {
        let x = |v: f32| v * side;
        for (dot, corner, end) in [
            ([-170.0, -117.0], [-424.0, -73.0], [-424.0, -45.0]),
            ([-101.0, -117.0], [-368.0, -78.0], [-368.0, -60.0]),
        ] {
            let (d, c, e) = (
                [x(dot[0]), dot[1]],
                [x(corner[0]), corner[1]],
                [x(end[0]), end[1]],
            );
            p.line(d, c, 5.0, INK);
            p.line(c, e, 5.0, INK);
            p.line(d, [d[0], -140.0], 5.0, INK);
            p.tex("uT_CMen16_00", d, [16.0, 16.0], INK);
        }
    }
    p.line([0.0, -105.0], [0.0, -71.0], 5.0, INK);
    p.tex("uT_CMen16_00", [0.0, -88.0], [16.0, 16.0], INK);
}

/// `Select_menu_OBJ12`: previous / current / next genre tabs, vertically centred on the dark
/// `-267..-213` header band (`y = -240`) with clearance above `MINIS`.
fn genre_tabs(p: &mut Painter, list: &SongList) {
    const TAB_Y: f32 = -240.0;
    let genres = list.genres();
    let Some(g) = list.genre() else { return };
    let Some(i) = genres.iter().position(|&x| x == g) else {
        return;
    };
    let n = genres.len() as i64;
    let at = |k: i64| category::info(genres[(i as i64 + k).rem_euclid(n) as usize]);
    let tab = |p: &mut Painter, g: &Genre, x: f32, s: f32| {
        p.fill([x, TAB_Y], [136.0 * s, 32.0 * s], MID, g.tab);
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

/// Song number in the folder, top right (`VB_music` counter), vertically centred on `y = -240`
/// to align with [`genre_tabs`] inside the dark `-267..-213` header strip.
fn counter(p: &mut Painter, list: &SongList) {
    const COUNTER_Y: f32 = -240.0;
    p.fill([356.0, COUNTER_Y], [268.0, 54.0], MID, INK);
    let cur = (list.cursor() + 1).to_string();
    p.text(cur, [328.0, COUNTER_Y], 46.0, VIOLET, Align::Right);
    p.text(
        format!("/{}", list.len()),
        [332.0, -231.0],
        28.0,
        VIOLET,
        Align::Left,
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

/// `Select_menu_OBJ07` at (0, 190): difficulty plate, level, best score, song info.
pub fn info_plate(p: &mut Painter, list: &SongList, save: &SaveData) {
    let Some((song, chart)) = list.chart() else {
        return;
    };
    let d = chart.difficulty;
    let [flag, font] = labels::difficulty_flags(d);
    p.mirrored("uT_STmenu_obj038", [0.0, 190.0], [600.0, 400.0], 0.0, flag);
    // `clip_shadow`: the plate darkens below the info bar.
    p.fill([0.0, 315.0], [1080.0, 280.0], [0.5, 0.0], hex(0, 0.25));

    // `LV`: triangle with the level, "Lv." and the difficulty name.
    p.tex("uT_STmenu_obj008", [0.0, 260.0], [90.0, 90.0], INK);
    let lv = labels::level(chart.level);
    let x = if lv.ends_with('+') { 8.0 } else { 0.0 };
    p.text_outlined(&lv, [x, 280.0], 32.0, font, INK, 2.0);
    p.text("Lv.", [-75.0, 291.0], 25.0, INK, Align::Center);
    p.text(
        labels::difficulty(d),
        [-70.0, 267.0],
        7.0,
        INK,
        Align::Center,
    );

    // `info_score`.
    let best = save
        .record(song.id, d)
        .filter(|r| r.play_count > 0)
        .map_or(0, |r| r.best_score);
    p.text("S C O R E", [248.0, 275.0], 10.0, WHITE, Align::Center);
    p.text(
        format_score(best),
        [248.0, 299.0],
        15.0,
        WHITE,
        Align::Center,
    );

    // `info_music` at (0, 350): curved song plaque seamlessly meeting the first half-arc of
    // `uT_STmenu_obj055` on both sides, divider rule and BPM pill.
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
    let max = Some(336.0);
    p.text_fit(&song.title, [0.0, 336.0], 13.0, WHITE, Align::Center, max);
    p.fill([0.0, 352.0], [336.0, 1.0], MID, hex(0x521c78, 0.55));
    p.text_fit(&song.artist, [0.0, 366.0], 10.0, PINK, Align::Center, max);
    p.tex(
        "uT_CMen64_00",
        [195.0, 350.0],
        [26.0, 26.0],
        hex(0x696969, 1.0),
    );
    p.tex(
        "uT_CMen64_00",
        [272.0, 350.0],
        [26.0, 26.0],
        hex(0x696969, 1.0),
    );
    p.fill([234.0, 350.0], [77.0, 26.0], MID, hex(0x696969, 1.0));
    p.fill([234.0, 350.0], [121.0, 22.0], MID, INK);
    p.text("BPM", [196.0, 351.0], 6.0, PINK, Align::Center);
    p.text(&song.bpm, [251.0, 351.0], 9.0, WHITE, Align::Center);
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
pub fn view(
    c: Canvas,
    list: &SongList,
    shift: f32,
    t: f32,
    save: &SaveData,
    who: &chrome::Player,
) -> View {
    let mut p = Painter::new(c);
    chrome::background(&mut p, chrome::SELECT_BACKDROP);
    // `plate01` (dark) and `plate00` (grey zigzag behind the jacket strip).
    p.mirrored("uT_STmenu_obj015", [0.0, -295.0], [656.0, 316.0], 0.5, INK);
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

        // Foreground central halo + white frame (`Select_menu_OBJ08`).
        let frame_tint = chrome::frame_halo(&mut p, t, 1.0, HIGHLIGHT, |p, pad, tint| {
            p.mirrored(
                "uT_STmenu_obj041",
                [0.0, 22.0],
                [196.0 + pad, 604.0 + 2.0 * pad],
                0.5,
                tint,
            );
        });
        p.mirrored(
            "uT_STmenu_obj041",
            [0.0, 22.0],
            [196.0, 604.0],
            0.5,
            frame_tint,
        );
    }

    // Purple band (-305..-269) and dark genre tab strip (-268..-213) cover only the upper rim
    // above the panel carousel (y >= -90), framing the top of `obj041` like E3 frames.
    p.fill([0.0, -287.0], [1080.0, 37.0], MID, hex(0x7a0cff, 1.0));
    p.fill([0.0, -240.0], [1080.0, 54.0], MID, INK);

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
    chrome::icon(&mut p, Icon::Left, [-476.0, -117.0], 30.0, 0.0);
    p.button([-476.0, -117.0], [60.0, 60.0], Action::Genre(-1));
    chrome::icon(&mut p, Icon::Right, [474.0, -118.0], 30.0, 0.0);
    p.button([474.0, -118.0], [60.0, 60.0], Action::Genre(1));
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
        assert_eq!(lerp_slot(&PANELS, 0.5), Some(([122.5, 71.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, -1.0), Some(([-255.0, 82.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, 1.0), Some(([245.0, 82.0], 1.0)));
        assert_eq!(lerp_slot(&PANELS, -2.0), Some(([-426.0, 104.0], 0.8)));
        assert_eq!(lerp_slot(&PANELS, 2.0), Some(([435.0, 104.0], 0.8)));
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
        assert!(texts.contains(&"C") && texts.contains(&"ANIME / POP"));
        assert!(texts.contains(&"1") && texts.contains(&"/2"));
        assert_eq!(v.hit(c.pt([0.0, 60.0])), Some(Action::Confirm));
        assert_eq!(v.hit(c.pt([-158.0, 53.0])), Some(Action::Left));
        assert_eq!(v.hit(c.pt([160.0, 53.0])), Some(Action::Right));
        assert_eq!(v.hit(c.pt([245.0, 52.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([245.0, 82.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([245.0, 200.0])), Some(Action::Scroll(1)));
        assert_eq!(v.hit(c.pt([-492.0, 0.0])), Some(Action::Difficulty));
        assert_eq!(v.hit(c.pt([-150.0, -240.0])), Some(Action::Genre(-1)));
        assert_eq!(v.hit(c.pt([150.0, -240.0])), Some(Action::Genre(1)));
        let decide_halos = v
            .items
            .iter()
            .filter(|i| matches!(i, crate::ui::Item::Image { key, tint, .. } if key.ends_with("uT_CMbtn005") && *tint == chrome::DECIDE_BTN))
            .count();
        assert_eq!(decide_halos, 3);

        // Top genre bar and song counter share vertical centring at y = -240 inside -267..-213.
        let header_y = c.pt([0.0, -240.0])[1];
        let counter_bar = v
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ui::Item::Fill { rect, .. } => Some(rect),
                _ => None,
            })
            .find(|r| {
                let want = c.pt([356.0, -240.0]);
                (r.x + r.w / 2.0 - want[0]).abs() < 1.0 && (r.y + r.h / 2.0 - want[1]).abs() < 1.0
            });
        assert!(counter_bar.is_some());
        let counter_text = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text {
                    text, at, align, ..
                } if text == "1" && *align == Align::Right && at[1] < header_y => Some(*at),
                _ => None,
            })
            .unwrap();
        assert!(
            (counter_text[1] - (header_y - crate::canvas::font_px(46.0) * 0.52 * c.ring().scale))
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
        let title_pos = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, at, .. }
                    if text == "A" && at[1] > bar_mid[1] - 35.0 && at[1] < bar_mid[1] =>
                {
                    Some(*at)
                }
                _ => None,
            })
            .unwrap();
        let artist_pos = v
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::Text { text, at, .. }
                    if text == "artist 2" && at[1] > bar_mid[1] && at[1] < bar_mid[1] + 35.0 =>
                {
                    Some(*at)
                }
                _ => None,
            })
            .unwrap();
        assert!((title_pos[0] - bar_mid[0]).abs() < 1.0);
        assert!((artist_pos[0] - bar_mid[0]).abs() < 1.0);
        assert!(title_pos[1] < bar_mid[1] && artist_pos[1] > bar_mid[1]);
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
            0.5 / 1.8,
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
        let f0 = frames(&v0);
        let fp = frames(&vp);
        // 3 halo layers + 1 main frame, each mirrored (2 quads) = 8 items.
        assert_eq!(f0.len(), 8);
        assert!(fp[0].1.w > f0[0].1.w && fp[0].2[3] > f0[0].2[3]);
        assert!(fp[6].2[1] > f0[6].2[1]);

        let last_neighbour_panel = vp
            .items
            .iter()
            .rposition(|item| match item {
                crate::ui::Item::Image { key, rect, .. }
                    if key.ends_with("uT_STmenu_obj042") && rect.w >= 200.0 =>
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
        let first_halo = fp[0].0;
        let last_halo = fp[5].0;
        let main_frame_first = fp[6].0;
        let main_frame_last = fp[7].0;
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
        assert!(last_neighbour_panel < first_halo);
        assert!(last_halo < main_frame_first);
        assert!(main_frame_last < centre_jacket);
        assert!(centre_jacket < nav_arrows[0] && centre_jacket < nav_arrows[1]);

        // Hitboxes inside the overlapping k = -1 / +1 boundaries favour foreground arrows & confirm,
        // and aligned neighbour jackets sit at k = -1 (y = 52) and k = +2 (y = 74).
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
        assert!((jacket_y(-255.0) - c.pt([0.0, 52.0])[1]).abs() < 1.0);
        assert!((jacket_y(435.0) - c.pt([0.0, 74.0])[1]).abs() < 1.0);
        assert_eq!(vp.hit(c.pt([-158.0, 53.0])), Some(Action::Left));
        assert_eq!(vp.hit(c.pt([160.0, 53.0])), Some(Action::Right));
        assert_eq!(vp.hit(c.pt([0.0, 60.0])), Some(Action::Confirm));
        assert_eq!(vp.hit(c.pt([-255.0, 82.0])), Some(Action::Scroll(-1)));
        assert_eq!(vp.hit(c.pt([245.0, 82.0])), Some(Action::Scroll(1)));
        assert_eq!(vp.hit(c.pt([-255.0, 52.0])), Some(Action::Scroll(-1)));
        assert_eq!(vp.hit(c.pt([245.0, 52.0])), Some(Action::Scroll(1)));
    }
}
