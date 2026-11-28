//! Options screen: note speed, judgement offset, mirror, autoplay, background video, bar lines and
//! the touch guide, stored in the save's [`Settings`] (autoplay is per session and never saved).
//!
//! This module is the one place that knows the judge-offset unit: everything else converts with
//! [`offset_secs`] / [`offset_units`].

use std::sync::Arc;

use wacca_game::save::{
    BG_BRIGHTNESS_MAX, BG_BRIGHTNESS_MIN, BG_BRIGHTNESS_STEP, SaveData, Settings,
    bg_brightness_factor, clamp_bg_brightness,
};
use wacca_render::style::Rgba;
use wacca_render::text::Align;
use wacca_render::{Background, BgFrame, BgLibrary, BgState};

use crate::canvas::{FULL, MID, Painter, hex};
use crate::chrome::{self, Icon, PINK, WHITE};
use crate::select::SongList;
use crate::select_ui;
use crate::ui::{Action, View};

pub const SPEED_RANGE: std::ops::RangeInclusive<f32> = 1.0..=6.0;
// UNVERIFIED: step 0.5 (doc 05 §1.5).
pub const SPEED_STEP: f32 = 0.5;
/// Judgement adjustment −10.0..=+10.0 in steps of 0.1 (doc 05 §1.5).
pub const OFFSET_RANGE: std::ops::RangeInclusive<f32> = -10.0..=10.0;
pub const OFFSET_STEP: f32 = 0.1;
/// Practice mode: song speed 0.1×..=3.0× in steps of 0.1 (1.0 = off).
pub const PRACTICE_RANGE: std::ops::RangeInclusive<f32> = 0.1..=3.0;
pub const PRACTICE_STEP: f32 = 0.1;
/// Seconds of chart time per judgement-adjustment unit: half a 60 fps frame (8.33 ms), so the
/// setting spans ±83 ms. A positive setting runs the judgement clock ahead of the music: a tap
/// in time with the audio is judged late, so taps must come that much earlier.
// UNVERIFIED: unit and sign (doc 04 §8, PLAN §5 #9); 8.33 ms/unit is the doc's more plausible
// reading of Saturn's contradictory 83.3 vs 8.33 ms.
const OFFSET_UNIT_SECS: f64 = 1.0 / 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Speed,
    Offset,
    /// Opens the timing check ([`crate::calibrate`]); has no value of its own.
    Check,
    Mirror,
    Autoplay,
    /// Practice mode: the song's speed (not saved; such plays are not recorded).
    Practice,
    Video,
    /// Background brightness (0%..=100% in steps of 10%).
    VideoBrightness,
    BarLines,
    TouchGuide,
    /// macOS only: play with the trackpad as a touch ring ([`crate::trackpad`]).
    Trackpad,
    /// The performance overlay (F3 on a keyboard).
    PerfInfo,
}

const COMMON_ROWS: [Row; 11] = [
    Row::Speed,
    Row::Offset,
    Row::Check,
    Row::Mirror,
    Row::Autoplay,
    Row::Practice,
    Row::Video,
    Row::VideoBrightness,
    Row::BarLines,
    Row::TouchGuide,
    Row::PerfInfo,
];

/// The rows on this platform (TRACKPAD on macOS only).
pub const ROWS: &[Row] = if cfg!(target_os = "macos") {
    &[
        Row::Speed,
        Row::Offset,
        Row::Check,
        Row::Mirror,
        Row::Autoplay,
        Row::Practice,
        Row::Video,
        Row::VideoBrightness,
        Row::BarLines,
        Row::TouchGuide,
        Row::Trackpad,
        Row::PerfInfo,
    ]
} else {
    &COMMON_ROWS
};

/// Judge offset setting → user offset in seconds (added to chart time).
pub fn offset_secs(judge_offset: f32) -> f64 {
    f64::from(judge_offset) * OFFSET_UNIT_SECS
}

/// Offset in seconds → the nearest setting (one decimal, clamped to [`OFFSET_RANGE`]).
pub fn offset_units(secs: f64) -> f32 {
    let units = if secs.is_finite() {
        tenth((secs / OFFSET_UNIT_SECS) as f32)
    } else {
        0.0
    };
    units.clamp(*OFFSET_RANGE.start(), *OFFSET_RANGE.end())
}

/// Round to one decimal so repeated steps do not drift.
fn tenth(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OptionsMenu {
    pub row: usize,
}

impl OptionsMenu {
    pub fn move_by(&mut self, n: i32) {
        self.row = (self.row as i32 + n).rem_euclid(ROWS.len() as i32) as usize;
    }

    /// Change the value of the selected row by `dir` steps (±1).
    pub fn adjust(&self, s: &mut Settings, autoplay: &mut bool, dir: i32) {
        let d = dir.signum() as f32;
        match ROWS[self.row] {
            Row::Speed => {
                s.note_speed = tenth(s.note_speed + d * SPEED_STEP)
                    .clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end());
            }
            Row::Offset => {
                s.judge_offset = tenth(s.judge_offset + d * OFFSET_STEP)
                    .clamp(*OFFSET_RANGE.start(), *OFFSET_RANGE.end());
            }
            Row::Check => {}
            Row::Mirror => s.mirror = !s.mirror,
            Row::Autoplay => *autoplay = !*autoplay,
            Row::Practice => {
                s.practice_speed = tenth(s.practice_speed + d * PRACTICE_STEP)
                    .clamp(*PRACTICE_RANGE.start(), *PRACTICE_RANGE.end());
            }
            Row::Video => s.background_video = !s.background_video,
            Row::VideoBrightness => {
                let step = dir.signum() as i16 * i16::from(BG_BRIGHTNESS_STEP);
                let snapped = i16::from(clamp_bg_brightness(s.background_brightness));
                s.background_brightness = (snapped + step)
                    .clamp(i16::from(BG_BRIGHTNESS_MIN), i16::from(BG_BRIGHTNESS_MAX))
                    as u8;
            }
            Row::BarLines => s.bar_lines = !s.bar_lines,
            Row::TouchGuide => s.touch_guide = !s.touch_guide,
            Row::Trackpad => s.trackpad_touch = !s.trackpad_touch,
            Row::PerfInfo => s.perf_info = !s.perf_info,
        }
    }
}

/// `OFF` at normal speed, else `x0.5`.
pub fn practice_label(speed: f32) -> String {
    if (speed - 1.0).abs() < 1e-3 {
        "OFF".into()
    } else {
        format!("x{speed:.1}")
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}

pub fn value(row: Row, s: &Settings, autoplay: bool) -> String {
    match row {
        Row::Speed => format!("{:.1}", s.note_speed),
        Row::Offset => format!("{:+.1}", s.judge_offset),
        Row::Check => "START".into(),
        Row::Mirror => on_off(s.mirror).into(),
        Row::Autoplay => on_off(autoplay).into(),
        Row::Practice => practice_label(s.practice_speed),
        Row::Video => on_off(s.background_video).into(),
        Row::VideoBrightness => format!("{}%", clamp_bg_brightness(s.background_brightness)),
        Row::BarLines => on_off(s.bar_lines).into(),
        Row::TouchGuide => on_off(s.touch_guide).into(),
        Row::Trackpad => on_off(s.trackpad_touch).into(),
        Row::PerfInfo => on_off(s.perf_info).into(),
    }
}

fn label(row: Row) -> &'static str {
    match row {
        Row::Speed => "SPEED",
        Row::Offset => "TIMING",
        Row::Check => "TIMING CHECK",
        Row::Mirror => "MIRROR",
        Row::Autoplay => "AUTOPLAY",
        Row::Practice => "PRACTICE",
        Row::Video => "BG MOVIE",
        Row::VideoBrightness => "BG BRIGHT",
        Row::BarLines => "BAR LINES",
        Row::TouchGuide => "TOUCH GUIDE",
        Row::Trackpad => "TRACKPAD",
        Row::PerfInfo => "PERF INFO",
    }
}

/// Rows per page: the real final check shows four option rows beside the preview monitor.
pub const PAGE: usize = 4;
/// `Pick` index of the OPTIONS tab, which turns to the other page of rows.
pub const NEXT_PAGE: usize = 2 * ROWS.len();

/// Row `k` of a page (0..[`PAGE`]): centre of the `uT_STmenu_obj013` slab, balanced vertically
/// inside the right panel while keeping row 4 clear of `OPTIONS`.
fn row_at(k: usize) -> [f32; 2] {
    [298.0 + 20.0 * k as f32, -127.0 + 38.0 * k as f32]
}
const ROW_SIZE: [f32; 2] = [268.0, 34.0];
/// Label right edge, value centre and symmetric `-`/`+` arrow offset clear of the pink pill.
const LABEL_RIGHT: f32 = -48.0;
const VALUE_X: f32 = 62.0;
const ARROW_OFFSET: f32 = 82.0;
const ARROW_SIZE: f32 = 22.0;
const VALUE_HALF_HIT_W: f32 = 102.0;
const VALUE_INK: u32 = 0x1c0f3a;

/// One line with fixed `pitch` between character centres, centred on `at`.
fn spaced(p: &mut Painter, text: &str, at: [f32; 2], size: f32, pitch: f32, color: Rgba) {
    let n = text.chars().count() as f32;
    for (i, ch) in text.chars().enumerate() {
        let x = at[0] + (i as f32 - (n - 1.0) / 2.0) * pitch;
        p.text(ch.to_string(), [x, at[1]], size, color, Align::Center);
    }
}

/// Navigator Lily (`chara001`): body + 256×256 blinking face overlay aligned at texture pixel
/// `(384, 256)` on the 1024×2048 sheet.
const CHARA_AT: [f32; 2] = [-318.0, 385.0];
const CHARA_SIZE: [f32; 2] = [900.0, 1800.0];
const CHARA_FACE_AT: [f32; 2] = [
    CHARA_AT[0] - CHARA_SIZE[0] / 2.0 + CHARA_SIZE[0] * (384.0 / 1024.0),
    CHARA_AT[1] - CHARA_SIZE[1] / 2.0 + CHARA_SIZE[1] * (256.0 / 2048.0),
];
const CHARA_FACE_SIZE: [f32; 2] = [
    CHARA_SIZE[0] * (256.0 / 1024.0),
    CHARA_SIZE[1] * (256.0 / 2048.0),
];

pub const CHARA_BODY: &str = "UI/Textures/CHARACTER/chara001/uT_Chara001_00";
pub const CHARA_FACE_OPEN: &str = "UI/Textures/CHARACTER/chara001/uT_Chara001_00_06-00";
pub const CHARA_FACE_HALF: &str = "UI/Textures/CHARACTER/chara001/uT_Chara001_00_06-01";
pub const CHARA_FACE_CLOSED: &str = "UI/Textures/CHARACTER/chara001/uT_Chara001_00_06-02";

/// Blink-only frames required in GPU cache before transitioning off the static open face.
pub const CHARA_BLINK_FRAMES: [&str; 2] = [CHARA_FACE_HALF, CHARA_FACE_CLOSED];

/// Preloaded character textures for the confirmation screen (`chara001` body + smiling blink frames).
pub const CHARA_TEXTURES: [&str; 4] = [
    CHARA_BODY,
    CHARA_FACE_OPEN,
    CHARA_FACE_HALF,
    CHARA_FACE_CLOSED,
];

/// Eye state in Lily's periodic blink animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlinkPhase {
    Open,
    Half,
    Closed,
}

/// Natural eye-blink state at elapsed time `t` (s): ~3.6 s then ~3.9 s intervals with a single
/// ~160 ms blink and an occasional double blink.
pub fn blink_phase(t: f32) -> BlinkPhase {
    if !t.is_finite() {
        return BlinkPhase::Open;
    }
    const CYCLE: f32 = 8.4;
    let phase = t.max(0.0).rem_euclid(CYCLE);
    let sample = |start: f32, dur: f32| -> Option<BlinkPhase> {
        let local = phase - start;
        if !(0.0..dur).contains(&local) {
            return None;
        }
        let frac = local / dur;
        Some(if frac < 0.28 || frac >= 0.72 {
            BlinkPhase::Half
        } else {
            BlinkPhase::Closed
        })
    };
    sample(3.60, 0.16)
        .or_else(|| sample(7.50, 0.15))
        .or_else(|| sample(7.77, 0.15))
        .unwrap_or(BlinkPhase::Open)
}

/// Effective blink clock `t`: stays at `0.0` (static eyes-open fallback) unless all blink
/// frames are loaded so transparent eye cutouts never vanish on missing animation textures.
pub fn blink_time(t: f32, has_image: impl Fn(&str) -> bool) -> f32 {
    if CHARA_BLINK_FRAMES.iter().all(|k| has_image(k)) {
        t
    } else {
        0.0
    }
}

fn draw_character(p: &mut Painter, t: f32) {
    p.image(CHARA_BODY, CHARA_AT, CHARA_SIZE, MID, FULL, 0.0, WHITE);
    // Series `06` cutouts are transparent around closed eyelids, so draw only the active face frame
    // directly over `CHARA_BODY` without stacking `06-00` beneath `06-01`/`06-02`.
    let face = match blink_phase(t) {
        BlinkPhase::Open => CHARA_FACE_OPEN,
        BlinkPhase::Half => CHARA_FACE_HALF,
        BlinkPhase::Closed => CHARA_FACE_CLOSED,
    };
    p.image(
        face,
        CHARA_FACE_AT,
        CHARA_FACE_SIZE,
        [0.0, 0.0],
        FULL,
        0.0,
        WHITE,
    );
}

/// The final check (`BP_Select01`, `nav-20` in E3): Lily (`chara001`) blinking on the left,
/// the preview monitor in the middle with the option rows beside it, the selected song's plate
/// at the bottom and DIFFICULTY / BACK / OPTIONS / GO on the rim. Our eight options take two
/// pages of the four rows; the OPTIONS tab turns the page (the original opens its option wheel
/// there). The selected row (keyboard) is flanked by arrows; tapping left / right of a value's
/// centre steps it down / up.
#[cfg(test)]
pub fn view(
    c: crate::canvas::Canvas,
    menu: &OptionsMenu,
    (s, autoplay): (&Settings, bool),
    list: &SongList,
    save: &SaveData,
    who: &chrome::Player,
    (live_monitor, t): (bool, f32),
) -> View {
    view_with_rim(
        c,
        menu,
        (s, autoplay),
        list,
        save,
        who,
        (live_monitor, t),
        crate::canvas::RimAnim::idle(t),
    )
}

/// Confirmation options screen with explicit rim halo animation state.
#[allow(clippy::too_many_arguments)]
pub fn view_with_rim(
    c: crate::canvas::Canvas,
    menu: &OptionsMenu,
    (s, autoplay): (&Settings, bool),
    list: &SongList,
    save: &SaveData,
    who: &chrome::Player,
    (live_monitor, t): (bool, f32),
    rim_anim: crate::canvas::RimAnim,
) -> View {
    let mut p = Painter::new(c).with_rim(rim_anim);
    chrome::background(&mut p, chrome::SELECT_BACKDROP);
    draw_character(&mut p, t);
    p.tex_ex(
        "uT_STmenu_obj006",
        [-40.0, -80.0],
        [780.0, 200.0],
        [0.0, 0.5],
        FULL,
        0.0,
        WHITE,
    );
    p.tex_ex(
        "uT_STmenu_obj000",
        MONITOR_FRAME_AT,
        MONITOR_FRAME_SIZE,
        [0.0, 0.0],
        FULL,
        0.0,
        WHITE,
    );
    monitor(&mut p, live_monitor, s.background_brightness);
    let page = menu.row / PAGE;
    for k in 0..PAGE {
        let i = page * PAGE + k;
        let Some(&r) = ROWS.get(i) else { break };
        let at = row_at(k);
        p.tex("uT_STmenu_obj013", at, ROW_SIZE, WHITE);
        let name = label(r);
        let size = if name.len() > 8 { 11.0 } else { 15.0 };
        p.text(name, [at[0] + LABEL_RIGHT, at[1]], size, PINK, Align::Right);
        let v = [at[0] + VALUE_X, at[1]];
        let ink = hex(VALUE_INK, 1.0);
        spaced(&mut p, &value(r, s, autoplay), v, 15.0, 20.0, ink);
        if i == menu.row {
            chrome::icon(
                &mut p,
                Icon::Left,
                [v[0] - ARROW_OFFSET, v[1]],
                ARROW_SIZE,
                0.0,
            );
            chrome::icon(
                &mut p,
                Icon::Right,
                [v[0] + ARROW_OFFSET, v[1]],
                ARROW_SIZE,
                0.0,
            );
        }
        // Pick(2i) = decrease row i, Pick(2i + 1) = increase (symmetric about `v[0]`).
        p.button(
            [v[0] - VALUE_HALF_HIT_W / 2.0, at[1]],
            [VALUE_HALF_HIT_W, 36.0],
            Action::Pick(2 * i),
        );
        p.button(
            [v[0] + VALUE_HALF_HIT_W / 2.0, at[1]],
            [VALUE_HALF_HIT_W, 36.0],
            Action::Pick(2 * i + 1),
        );
    }
    if let Some(song) = list.current() {
        p.fill([260.0, 186.0], [110.0, 110.0], MID, WHITE);
        p.jacket(&song.jacket, [260.0, 186.0], 106.0);
    }
    select_ui::info_plate(&mut p, list, save);
    chrome::user_plate(&mut p, who);
    rim(&mut p);
    p.circle_mask();
    p.finish()
}

/// UI image key of the live monitor (the renderer's background display, registered by the shell).
pub const MONITOR_KEY: &str = "live/background";

/// The live picture behind the final check's monitor: the selected chart's no-movie background
/// scene, in its Normal state as a play starts it.
#[derive(Debug)]
pub struct Monitor {
    bg: Background,
    pub frame: BgFrame,
    time: f32,
}

impl Monitor {
    pub fn new(lib: Arc<BgLibrary>) -> Self {
        let mut bg = Background::new(lib);
        bg.set_state(BgState::Normal);
        Self {
            bg,
            frame: BgFrame::default(),
            time: 0.0,
        }
    }

    /// Advances the scene by `dt` seconds. The materials' beat and bar run at the song's `bpm`
    /// from the monitor's start (UNVERIFIED in the menus).
    pub fn update(&mut self, dt: f32, bpm: f32) {
        self.bg.update(dt);
        self.time += dt;
        self.bg.build(&mut self.frame);
        let beats = self.time * bpm / 60.0;
        self.frame.time = self.time;
        self.frame.beat = beats.fract();
        self.frame.bar = (beats / 4.0).fract();
    }
}

/// The first number of a catalog BPM text (`"150"`, `"120-180"`), else 120.
pub fn bpm_of(text: &str) -> f32 {
    let digits: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.parse().ok().filter(|b| *b > 0.0).unwrap_or(120.0)
}

const MONITOR_FRAME_AT: [f32; 2] = [-185.0, -182.0];
const MONITOR_FRAME_SIZE: [f32; 2] = [717.0, 382.0];
/// Geometric centre of the circular aperture on the left end of `uT_STmenu_obj000`.
pub const MONITOR_CENTER: [f32; 2] = [
    MONITOR_FRAME_AT[0] + MONITOR_FRAME_SIZE[1] / 2.0,
    MONITOR_FRAME_AT[1] + MONITOR_FRAME_SIZE[1] / 2.0,
];
/// Diameter matching the inner edge of `uT_STmenu_obj000`'s dark purple border (~301–304 u after shader AA).
pub const MONITOR_DIAMETER: f32 = 305.5;

/// `uM_STmoniter00`: the round preview, a disc (`uT_CMen512_00`) of the live play-background
/// capture (`BgCaptureTextureRenderTarget2D` or live BGA video). `live`: the shell renders the
/// active play-background scene or BGA movie into [`MONITOR_KEY`] with `BG BRIGHT` applied.
fn monitor(p: &mut Painter, live: bool, brightness: u8) {
    if live {
        p.disc_image(MONITOR_KEY, MONITOR_CENTER, MONITOR_DIAMETER, WHITE);
        return;
    }
    let factor = bg_brightness_factor(brightness);
    let base = hex(0x120d3c, 1.0);
    let outer = [base[0] * factor, base[1] * factor, base[2] * factor, 1.0];
    p.tex(
        "uT_CMen512_00",
        MONITOR_CENTER,
        [MONITOR_DIAMETER, MONITOR_DIAMETER],
        outer,
    );
    if factor > 0.0 {
        for k in 1..=6 {
            let d = MONITOR_DIAMETER - 40.0 * k as f32;
            p.tex(
                "uT_CMen512_00",
                MONITOR_CENTER,
                [d, d],
                hex(0x4c45d8, 0.16 * factor),
            );
        }
    }
}

const OPTIONS_DEG: f32 = -76.5;
const OPTIONS_ICON_TANGENT: f32 = 29.0;
const OPTIONS_LABEL_TANGENT: f32 = -17.5;

/// DIFFICULTY (left, GO halo), BACK (GO halo), OPTIONS tab (right, light-blue halo) and GO.
fn rim(p: &mut Painter) {
    chrome::go(p);
    chrome::difficulty(p);
    chrome::back(p);
    chrome::rim_wedge_for(
        p,
        OPTIONS_DEG,
        175.0,
        chrome::OPTIONS_BTN,
        Some(Action::Pick(NEXT_PAGE)),
    );
    chrome::icon(
        p,
        Icon::Options,
        chrome::rim_point(
            OPTIONS_DEG,
            chrome::WEDGE_CONTENT_RADIUS,
            OPTIONS_ICON_TANGENT,
        ),
        30.0,
        0.0,
    );
    p.text_turned(
        "OPTIONS",
        chrome::rim_point(
            OPTIONS_DEG,
            chrome::WEDGE_CONTENT_RADIUS,
            OPTIONS_LABEL_TANGENT,
        ),
        9.0,
        WHITE,
        OPTIONS_DEG,
    );
    p.button([468.0, 112.0], [76.0, 132.0], Action::Pick(NEXT_PAGE));
}

/// Handle a tap on [`view`]'s `Pick(n)`: select row `n / 2` and step it down (even) or up (odd).
pub fn pick(menu: &mut OptionsMenu, n: usize, s: &mut Settings, autoplay: &mut bool) {
    if n == NEXT_PAGE {
        // The next page's first row; after the last (possibly partial) page, the first.
        let next = (menu.row / PAGE + 1) * PAGE;
        menu.row = if next < ROWS.len() { next } else { 0 };
    } else if n / 2 < ROWS.len() {
        menu.row = n / 2;
        menu.adjust(s, autoplay, if n.is_multiple_of(2) { -1 } else { 1 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjusts_and_clamps_values() {
        let mut s = Settings::default();
        let mut auto = false;
        let mut m = OptionsMenu::default();
        m.adjust(&mut s, &mut auto, 1);
        assert_eq!(s.note_speed, 4.5);
        for _ in 0..10 {
            m.adjust(&mut s, &mut auto, 1);
        }
        assert_eq!(s.note_speed, 6.0);
        m.move_by(1);
        for _ in 0..3 {
            m.adjust(&mut s, &mut auto, -1);
        }
        assert_eq!(s.judge_offset, -0.3);
        for _ in 0..200 {
            m.adjust(&mut s, &mut auto, -1);
        }
        assert_eq!(s.judge_offset, -10.0);
        m.move_by(1);
        assert_eq!(value(Row::Check, &s, auto), "START");
        let before = s.clone();
        m.adjust(&mut s, &mut auto, 1);
        assert_eq!(s, before);
        m.move_by(1);
        m.adjust(&mut s, &mut auto, 1);
        assert!(s.mirror);
        m.move_by(1);
        m.adjust(&mut s, &mut auto, -1);
        assert!(auto);
        // Practice: OFF at 1.0, steps of 0.1, clamped to 0.1..=3.0.
        m.move_by(1);
        assert_eq!(value(Row::Practice, &s, auto), "OFF");
        m.adjust(&mut s, &mut auto, -1);
        assert_eq!(value(Row::Practice, &s, auto), "x0.9");
        for _ in 0..20 {
            m.adjust(&mut s, &mut auto, -1);
        }
        assert_eq!(s.practice_speed, 0.1);
        for _ in 0..40 {
            m.adjust(&mut s, &mut auto, 1);
        }
        assert_eq!(s.practice_speed, 3.0);
        s.practice_speed = 1.0;
        m.move_by(1);
        m.adjust(&mut s, &mut auto, 1);
        assert!(!s.background_video);
        assert_eq!(value(Row::Video, &s, auto), "OFF");
        // BG BRIGHT starts at 100%, steps by 10%, and clamps cleanly to 0..=100.
        m.move_by(1);
        assert_eq!(ROWS[m.row], Row::VideoBrightness);
        assert_eq!(value(Row::VideoBrightness, &s, auto), "100%");
        m.adjust(&mut s, &mut auto, 1);
        assert_eq!(s.background_brightness, 100);
        m.adjust(&mut s, &mut auto, -1);
        assert_eq!(value(Row::VideoBrightness, &s, auto), "90%");
        for _ in 0..12 {
            m.adjust(&mut s, &mut auto, -1);
        }
        assert_eq!(s.background_brightness, 0);
        assert_eq!(value(Row::VideoBrightness, &s, auto), "0%");
        for _ in 0..12 {
            m.adjust(&mut s, &mut auto, 1);
        }
        assert_eq!(s.background_brightness, 100);
        // Bar lines start on (like real guest play), the touch guide off; both toggle.
        m.move_by(1);
        assert_eq!(value(Row::BarLines, &s, auto), "ON");
        m.adjust(&mut s, &mut auto, 1);
        assert!(!s.bar_lines);
        m.move_by(1);
        assert_eq!(value(Row::TouchGuide, &s, auto), "OFF");
        m.adjust(&mut s, &mut auto, -1);
        assert!(s.touch_guide);
        assert_eq!(value(Row::TouchGuide, &s, auto), "ON");
        if cfg!(target_os = "macos") {
            m.move_by(1);
            assert_eq!(value(Row::Trackpad, &s, auto), "OFF");
            m.adjust(&mut s, &mut auto, 1);
            assert!(s.trackpad_touch);
        }
        m.move_by(1);
        assert_eq!(value(Row::PerfInfo, &s, auto), "OFF");
        m.adjust(&mut s, &mut auto, 1);
        assert!(s.perf_info);
        m.move_by(1);
        assert_eq!(m.row, 0);
        m.move_by(-1);
        assert_eq!(ROWS[m.row], *ROWS.last().unwrap());
    }

    #[test]
    fn rows_and_their_arrows_stay_inside_the_circle() {
        const {
            // Left arrow stays clear of the row label; right arrow sits outside the obj013 pink pill.
            assert!(VALUE_X - ARROW_OFFSET - ARROW_SIZE / 2.0 > LABEL_RIGHT + 12.0);
            assert!(VALUE_X + ARROW_OFFSET - ARROW_SIZE / 2.0 >= ROW_SIZE[0] / 2.0 - 1.5);
        }
        for k in 0..PAGE {
            let [x, y] = row_at(k);
            let right = [
                x + VALUE_X + ARROW_OFFSET + ARROW_SIZE / 2.0,
                y + ROW_SIZE[1] / 2.0,
            ];
            let d = right[0].hypot(right[1]);
            assert!(d < crate::canvas::CIRCLE_R, "row {k}: {d}");
        }
    }

    #[test]
    fn offset_unit_and_labels() {
        assert!((offset_secs(1.5) - 0.0125).abs() < 1e-9);
        assert_eq!(offset_units(0.025), 3.0);
        assert_eq!(offset_units(offset_secs(-2.4)), -2.4);
        assert_eq!(offset_units(1.0), 10.0);
        assert_eq!(offset_units(f64::NAN), 0.0);
        let s = Settings::default();
        assert_eq!(value(Row::Speed, &s, false), "4.0");
        assert_eq!(value(Row::Offset, &s, false), "+0.0");
        assert_eq!(value(Row::Autoplay, &s, true), "ON");
    }

    #[test]
    fn live_monitor_shows_the_background_disc() {
        let (s, m) = (Settings::default(), OptionsMenu::default());
        let list = crate::select::tests::list();
        let (who, save) = (crate::chrome::Player::default(), SaveData::default());
        let c = crate::canvas::Canvas::fit(900.0, 1600.0);
        let has_live = |live| {
            view(c, &m, (&s, false), &list, &save, &who, (live, 0.0))
                .items
                .iter()
                .any(|i| matches!(i, crate::ui::Item::ImagePoly { key, .. } if key == MONITOR_KEY))
        };
        assert!(has_live(true) && !has_live(false));
        assert_eq!(bpm_of("150"), 150.0);
        assert_eq!(bpm_of(" 120-180"), 120.0);
        assert_eq!(bpm_of("???"), 120.0);
    }

    #[test]
    fn monitor_disc_is_centered_in_obj000_circle_and_dims_offline_at_zero() {
        let m = OptionsMenu::default();
        let list = crate::select::tests::list();
        let (who, save) = (crate::chrome::Player::default(), SaveData::default());
        let c = crate::canvas::Canvas::fit(1080.0, 1080.0);

        let expected = [
            MONITOR_FRAME_AT[0] + MONITOR_FRAME_SIZE[1] / 2.0,
            MONITOR_FRAME_AT[1] + MONITOR_FRAME_SIZE[1] / 2.0,
        ];
        assert_eq!(MONITOR_CENTER, expected);
        assert_eq!(MONITOR_CENTER, [6.0, 9.0]);

        let s = Settings::default();
        let v_live = view(c, &m, (&s, false), &list, &save, &who, (true, 0.0));
        let poly_pts = v_live
            .items
            .iter()
            .find_map(|i| match i {
                crate::ui::Item::ImagePoly { key, points, .. } if key == MONITOR_KEY => {
                    Some(points)
                }
                _ => None,
            })
            .unwrap();
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        );
        for p in poly_pts {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        let want_center = c.pt(MONITOR_CENTER);
        let want_diameter = MONITOR_DIAMETER * c.ring().scale;
        assert_eq!(MONITOR_DIAMETER, 305.5);
        const {
            assert!(MONITOR_DIAMETER - 40.0 * 6.0 > 0.0);
        }
        assert!(((min_x + max_x) / 2.0 - want_center[0]).abs() < 1e-2);
        assert!(((min_y + max_y) / 2.0 - want_center[1]).abs() < 1e-2);
        assert!(((max_x - min_x) - want_diameter).abs() < 0.2);

        let dark = Settings {
            background_brightness: 0,
            ..Default::default()
        };
        let v_dark = view(c, &m, (&dark, false), &list, &save, &who, (false, 0.0));
        let disc_tints: Vec<[f32; 4]> = v_dark
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ui::Item::Image { key, tint, .. } if key.ends_with("uT_CMen512_00") => {
                    Some(*tint)
                }
                _ => None,
            })
            .collect();
        assert_eq!(disc_tints, vec![[0.0, 0.0, 0.0, 1.0]]);
    }

    #[test]
    fn taps_step_rows_down_and_up() {
        let mut s = Settings::default();
        let (mut auto, mut m) = (false, OptionsMenu::default());
        pick(&mut m, 0, &mut s, &mut auto);
        assert_eq!((m.row, s.note_speed), (0, 3.5));
        pick(&mut m, 3, &mut s, &mut auto);
        assert_eq!((m.row, s.judge_offset), (1, 0.1));
        pick(&mut m, 99, &mut s, &mut auto);
        assert_eq!(m.row, 1);
        let list = crate::select::tests::list();
        let who = crate::chrome::Player::default();
        let save = SaveData::default();
        let c = crate::canvas::Canvas::fit(900.0, 1600.0);
        let v = view(c, &m, (&s, auto), &list, &save, &who, (false, 0.0));
        let t = v.texts().concat();
        assert!(t.contains("TIMING+0.1") && !t.contains("BG MOVIE"), "{t}");
        // The OPTIONS tab turns to the second page of rows and back.
        pick(&mut m, NEXT_PAGE, &mut s, &mut auto);
        assert_eq!(m.row, PAGE);
        let t = view(c, &m, (&s, auto), &list, &save, &who, (false, 0.0))
            .texts()
            .concat();
        assert!(t.contains("BG MOVIE") && !t.contains("SPEED"), "{t}");
        let bright_pos = t.find("BG BRIGHT").unwrap();
        let movie_pos = t.find("BG MOVIE").unwrap();
        assert!(bright_pos > movie_pos);
        assert_eq!(
            ROWS.iter()
                .position(|&r| r == Row::VideoBrightness)
                .unwrap(),
            ROWS.iter().position(|&r| r == Row::Video).unwrap() + 1
        );
        // A partial last page (macOS: TRACKPAD), then back to the first.
        if ROWS.len() > 2 * PAGE {
            pick(&mut m, NEXT_PAGE, &mut s, &mut auto);
            assert_eq!(m.row, 2 * PAGE);
        }
        pick(&mut m, NEXT_PAGE, &mut s, &mut auto);
        assert_eq!(m.row, 0);
        assert!(v.buttons.iter().any(|(_, a)| *a == Action::Confirm));
        assert!(v.buttons.iter().any(|(_, a)| *a == Action::Back));
        // Left of the value's centre steps down, right of it steps up.
        let (down, _) = v
            .buttons
            .iter()
            .find(|(_, a)| *a == Action::Pick(2))
            .unwrap();
        let (up, _) = v
            .buttons
            .iter()
            .find(|(_, a)| *a == Action::Pick(3))
            .unwrap();
        assert!(down.x < up.x && (down.x + down.w - up.x).abs() < 0.01);
        assert_eq!(
            v.hit([up.x + 1.0, up.y + up.h / 2.0]),
            Some(Action::Pick(3))
        );
    }

    #[test]
    fn options_tab_clears_fourth_row_and_matches_its_visual_bounds() {
        let mut s = Settings::default();
        let mut auto = false;
        let mut m = OptionsMenu::default();
        // Move to Page 1 so row 4 (index 7 = BG BRIGHT) is visible beside the right rim.
        pick(&mut m, NEXT_PAGE, &mut s, &mut auto);
        let c = crate::canvas::Canvas::fit(1920.0, 1200.0);
        let list = crate::select::tests::list();
        let save = SaveData::default();
        let who = crate::chrome::Player::default();
        let v = view(c, &m, (&s, auto), &list, &save, &who, (false, 0.0));

        let (opts_rect, _) = v
            .buttons
            .iter()
            .find(|(_, a)| *a == Action::Pick(NEXT_PAGE))
            .unwrap();
        let overlap = |a: &wacca_render::layout::Rect, b: &wacca_render::layout::Rect| {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        };
        for (rect, action) in &v.buttons {
            if let Action::Pick(n) = *action
                && n != NEXT_PAGE
            {
                assert!(
                    !overlap(rect, opts_rect),
                    "row button Pick({n}) overlaps OPTIONS tab: {rect:?} vs {opts_rect:?}"
                );
            }
            if *action == Action::Confirm {
                assert!(!overlap(rect, opts_rect), "GO button overlaps OPTIONS tab");
            }
        }

        // Tapping the BG BRIGHT `-` / `+` arrow positions triggers Pick(14) / Pick(15), never OPTIONS.
        let row4 = row_at(3);
        let minus_arrow = c.pt([row4[0] + VALUE_X - ARROW_OFFSET, row4[1]]);
        let plus_arrow = c.pt([row4[0] + VALUE_X + ARROW_OFFSET, row4[1]]);
        assert_eq!(v.hit(minus_arrow), Some(Action::Pick(2 * 7)));
        assert_eq!(v.hit(plus_arrow), Some(Action::Pick(2 * 7 + 1)));

        // Tapping both the OPTIONS icon (top) and label (below) triggers OPTIONS cleanly.
        let opts_icon_pt = chrome::rim_point(
            OPTIONS_DEG,
            chrome::WEDGE_CONTENT_RADIUS,
            OPTIONS_ICON_TANGENT,
        );
        let opts_label_pt = chrome::rim_point(
            OPTIONS_DEG,
            chrome::WEDGE_CONTENT_RADIUS,
            OPTIONS_LABEL_TANGENT,
        );
        assert!(opts_icon_pt[1] < opts_label_pt[1]);
        assert!(
            (opts_label_pt[0] - opts_icon_pt[0]).hypot(opts_label_pt[1] - opts_icon_pt[1]) < 50.0
        );
        assert_eq!(v.hit(c.pt(opts_icon_pt)), Some(Action::Pick(NEXT_PAGE)));
        assert_eq!(v.hit(c.pt(opts_label_pt)), Some(Action::Pick(NEXT_PAGE)));

        // DIFFICULTY + BACK + GO share DECIDE_BTN halos and OPTIONS carries a light-blue halo at WEDGE_RADIUS.
        let (center, scale) = (c.pt([0.0, 0.0]), c.ring().scale);
        let wedges: Vec<_> = v
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ui::Item::Image {
                    key, rect, tint, ..
                } if key.contains("uT_CMbtn0") && rect.w / scale < 250.0 => Some((*rect, *tint)),
                _ => None,
            })
            .collect();
        assert_eq!(
            wedges
                .iter()
                .filter(|(_, tint)| *tint == chrome::DECIDE_BTN)
                .count(),
            3
        );
        let opts_wedges: Vec<_> = wedges
            .iter()
            .filter(|(_, tint)| *tint == chrome::OPTIONS_BTN)
            .collect();
        assert_eq!(opts_wedges.len(), 1);
        for (w, _) in &wedges {
            let r = (w.x + w.w / 2.0 - center[0]).hypot(w.y + w.h / 2.0 - center[1]) / scale;
            assert!((r - chrome::WEDGE_RADIUS).abs() < 1e-2);
            assert!(r + chrome::WEDGE_HEIGHT / 2.0 >= crate::canvas::CIRCLE_R);
        }
    }

    #[test]
    fn lily_chara001_blinks_periodically_with_aligned_open_fallback() {
        assert_eq!(blink_phase(0.0), BlinkPhase::Open);
        assert_eq!(blink_phase(-2.0), BlinkPhase::Open);
        assert_eq!(blink_phase(f32::NAN), BlinkPhase::Open);
        assert_eq!(blink_phase(3.61), BlinkPhase::Half);
        assert_eq!(blink_phase(3.68), BlinkPhase::Closed);
        assert_eq!(blink_phase(3.74), BlinkPhase::Half);
        assert_eq!(blink_phase(3.77), BlinkPhase::Open);
        // Double blink near 7.50..7.92 and clean wrap across cycles.
        assert_eq!(blink_phase(7.57), BlinkPhase::Closed);
        assert_eq!(blink_phase(7.70), BlinkPhase::Open);
        assert_eq!(blink_phase(7.84), BlinkPhase::Closed);
        assert_eq!(blink_phase(8.4 + 3.68), BlinkPhase::Closed);

        let m = OptionsMenu::default();
        let list = crate::select::tests::list();
        let (who, save, s) = (
            crate::chrome::Player::default(),
            SaveData::default(),
            Settings::default(),
        );
        let c = crate::canvas::Canvas::fit(1080.0, 1080.0);
        let chara_imgs = |t: f32| -> Vec<(String, wacca_render::layout::Rect)> {
            view(c, &m, (&s, false), &list, &save, &who, (false, t))
                .items
                .iter()
                .filter_map(|i| match i {
                    crate::ui::Item::Image { key, rect, .. } if key.contains("chara001") => {
                        Some((key.clone(), *rect))
                    }
                    _ => None,
                })
                .collect()
        };

        assert!(CHARA_FACE_OPEN.ends_with("06-00"));
        assert!(CHARA_FACE_HALF.ends_with("06-01"));
        assert!(CHARA_FACE_CLOSED.ends_with("06-02"));

        let open = chara_imgs(0.0);
        let half = chara_imgs(3.61);
        let closed = chara_imgs(3.68);
        assert_eq!(
            open.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            [CHARA_BODY, CHARA_FACE_OPEN]
        );
        assert_eq!(
            half.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            [CHARA_BODY, CHARA_FACE_HALF]
        );
        assert_eq!(
            closed.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            [CHARA_BODY, CHARA_FACE_CLOSED]
        );
        // Active face cutouts stay identically aligned and fall back to 0.0 if any frame is absent.
        assert_eq!(open[1].1, half[1].1);
        assert_eq!(open[1].1, closed[1].1);
        assert!((closed[1].1.w - closed[1].1.h).abs() < 1e-3);
        assert_eq!(blink_time(3.68, |_| true), 3.68);
        assert_eq!(blink_time(3.68, |k| k == CHARA_FACE_HALF), 0.0);
        assert_eq!(blink_time(3.68, |_| false), 0.0);
        assert!(
            CHARA_TEXTURES.contains(&CHARA_BODY) && CHARA_TEXTURES.contains(&CHARA_FACE_CLOSED)
        );

        // Confirmation screen reuses the curved info_plate song plaque too.
        let v_opt = view(c, &m, (&s, false), &list, &save, &who, (false, 0.0));
        assert!(
            v_opt
                .items
                .iter()
                .any(|i| matches!(i, crate::ui::Item::Poly { points, .. } if points.len() == 34))
        );
    }
}
