//! Title-screen display & graphics options (display mode, resolution, render scale, MSAA,
//! VSync, player name).
//!
//! Changes stay in a draft [`DisplayMenu`] until `APPLY` is pressed so browsing resolutions or
//! scaling does not flicker the window or reconfigure the swap chain on every tap.

use std::collections::BTreeSet;

use wacca_game::save::{
    DisplayMode, EffectsQuality, MSAA_SAMPLES, MSAA_SAMPLES_DEFAULT, RENDER_SCALE_DEFAULT,
    RENDER_SCALE_MAX, RENDER_SCALE_MIN, RENDER_SCALE_STEP, Settings, clamp_msaa_samples,
    clamp_render_scale, sanitize_player_name,
};
use wacca_render::text::Align;
use winit::monitor::{MonitorHandle, VideoModeHandle};

use crate::canvas::{Canvas, MID, Painter, hex};
use crate::chrome::{self, INK, Icon, PINK, WHITE};
use crate::ui::{Action, View};

const ROW_GAP: f32 = 56.0;
const ROW_SIZE: [f32; 2] = [740.0, 48.0];
const PICK_SIZE: [f32; 2] = [155.0, 46.0];
const PICK_LEFT_X: f32 = 132.5;
const PICK_RIGHT_X: f32 = 292.5;
const VALUE_X: f32 = 212.5;
const ICON_LEFT_X: f32 = 95.0;
const ICON_RIGHT_X: f32 = 330.0;
const LABEL_X: f32 = -335.0;
const DECIDE_BTN: u32 = 0xe50485;

/// Configurable rows in the display options screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayRow {
    DisplayMode,
    Resolution,
    RenderScale,
    Msaa,
    Effects,
    VSync,
    PlayerName,
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub const ROWS: &[DisplayRow] = &[
    DisplayRow::DisplayMode,
    DisplayRow::Resolution,
    DisplayRow::RenderScale,
    DisplayRow::Msaa,
    DisplayRow::Effects,
    DisplayRow::VSync,
    DisplayRow::PlayerName,
];

#[cfg(any(target_os = "ios", target_os = "android"))]
pub const ROWS: &[DisplayRow] = &[
    DisplayRow::RenderScale,
    DisplayRow::Msaa,
    DisplayRow::Effects,
    DisplayRow::VSync,
    DisplayRow::PlayerName,
];

const DISPLAY_MODES: [DisplayMode; 3] = [
    DisplayMode::Borderless,
    DisplayMode::Fullscreen,
    DisplayMode::Windowed,
];

/// Draft configuration edited in the title options screen until committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayMenu {
    pub display_mode: DisplayMode,
    pub resolution: Option<[u32; 2]>,
    pub render_scale: u8,
    pub msaa_samples: u8,
    pub effects_quality: EffectsQuality,
    pub vsync: bool,
    pub player_name: String,
    pub editing_name: bool,
    name_before_edit: String,
    pub resolutions: Vec<[u32; 2]>,
    pub row: usize,
    pub applied: bool,
}

impl Default for DisplayMenu {
    fn default() -> Self {
        Self {
            display_mode: DisplayMode::Borderless,
            resolution: None,
            render_scale: RENDER_SCALE_DEFAULT,
            msaa_samples: MSAA_SAMPLES_DEFAULT,
            effects_quality: EffectsQuality::High,
            vsync: true,
            player_name: wacca_game::save::DEFAULT_PLAYER_NAME.to_owned(),
            editing_name: false,
            name_before_edit: String::new(),
            resolutions: Vec::new(),
            row: 0,
            applied: false,
        }
    }
}

impl DisplayMenu {
    /// Seeds draft fields from active `settings` and the monitor's supported `resolutions`.
    pub fn open_from(&mut self, settings: &Settings, resolutions: Vec<[u32; 2]>) {
        self.display_mode = settings.display_mode;
        self.resolution = clean_resolution(settings.resolution);
        self.render_scale = clamp_render_scale(settings.render_scale);
        self.msaa_samples = clamp_msaa_samples(settings.msaa_samples);
        self.effects_quality = settings.effects_quality;
        self.vsync = settings.vsync;
        self.player_name = sanitize_player_name(&settings.player_name);
        self.editing_name = false;
        self.name_before_edit.clear();
        self.resolutions = normalize_resolutions(resolutions);
        self.row = 0;
        self.applied = false;
    }

    pub fn current_row(&self) -> Option<DisplayRow> {
        ROWS.get(self.row).copied()
    }

    pub fn start_name_edit(&mut self) {
        if let Some(i) = ROWS.iter().position(|&r| r == DisplayRow::PlayerName) {
            self.row = i;
        }
        self.name_before_edit = self.player_name.clone();
        self.editing_name = true;
    }

    pub fn push_name_char(&mut self, c: char) -> bool {
        if !self.editing_name || !crate::name_prompt::push_char(&mut self.player_name, c) {
            return false;
        }
        self.applied = false;
        true
    }

    pub fn pop_name_char(&mut self) -> bool {
        if !self.editing_name {
            return false;
        }
        self.applied = false;
        crate::name_prompt::pop_char(&mut self.player_name)
    }

    pub fn finish_name_edit(&mut self) -> String {
        self.editing_name = false;
        self.name_before_edit.clear();
        self.player_name = sanitize_player_name(&self.player_name);
        self.player_name.clone()
    }

    pub fn cancel_name_edit(&mut self) {
        if !self.editing_name {
            return;
        }
        self.editing_name = false;
        self.player_name = sanitize_player_name(&self.name_before_edit);
        self.name_before_edit.clear();
    }

    pub fn move_by(&mut self, delta: i32) {
        if ROWS.is_empty() {
            return;
        }
        if self.editing_name {
            self.finish_name_edit();
        }
        self.row = (self.row as i32 + delta).rem_euclid(ROWS.len() as i32) as usize;
    }

    pub fn adjust(&mut self, dir: i32) {
        let Some(&row) = ROWS.get(self.row) else {
            return;
        };
        let step = dir.signum();
        if step == 0 {
            return;
        }
        if row == DisplayRow::PlayerName {
            return;
        }
        self.applied = false;
        match row {
            DisplayRow::DisplayMode => {
                let cur = DISPLAY_MODES
                    .iter()
                    .position(|&m| m == self.display_mode)
                    .unwrap_or(0) as i32;
                let next = (cur + step).rem_euclid(DISPLAY_MODES.len() as i32) as usize;
                self.display_mode = DISPLAY_MODES[next];
            }
            DisplayRow::Resolution => {
                // Sequence: [None (AUTO), res[0], res[1], ...]
                let len = self.resolutions.len() + 1;
                let cur = self
                    .resolution
                    .and_then(|r| self.resolutions.iter().position(|&x| x == r))
                    .map_or(0, |i| i + 1) as i32;
                let next = (cur + step).rem_euclid(len as i32) as usize;
                self.resolution = if next == 0 {
                    None
                } else {
                    Some(self.resolutions[next - 1])
                };
            }
            DisplayRow::RenderScale => {
                let current = clamp_render_scale(self.render_scale);
                let next = (i16::from(current) + step as i16 * i16::from(RENDER_SCALE_STEP))
                    .clamp(i16::from(RENDER_SCALE_MIN), i16::from(RENDER_SCALE_MAX))
                    as u8;
                self.render_scale = next;
            }
            DisplayRow::Msaa => {
                let current = clamp_msaa_samples(self.msaa_samples);
                let cur = MSAA_SAMPLES
                    .iter()
                    .position(|&s| s == current)
                    .unwrap_or(MSAA_SAMPLES.len() - 1) as i32;
                let next = (cur + step).rem_euclid(MSAA_SAMPLES.len() as i32) as usize;
                self.msaa_samples = MSAA_SAMPLES[next];
            }
            DisplayRow::Effects => {
                self.effects_quality = match self.effects_quality {
                    EffectsQuality::High => EffectsQuality::Low,
                    EffectsQuality::Low => EffectsQuality::High,
                };
            }
            DisplayRow::VSync => self.vsync = !self.vsync,
            DisplayRow::PlayerName => {}
        }
    }

    pub fn pick(&mut self, n: usize) {
        let idx = n / 2;
        let Some(&row) = ROWS.get(idx) else {
            return;
        };
        if row == DisplayRow::PlayerName {
            if self.editing_name {
                self.finish_name_edit();
            } else {
                self.start_name_edit();
            }
            return;
        }
        if self.editing_name {
            self.finish_name_edit();
        }
        self.row = idx;
        self.adjust(if n.is_multiple_of(2) { -1 } else { 1 });
    }

    pub fn apply_to(&mut self, settings: &mut Settings) {
        let was_editing = self.editing_name;
        if self.editing_name {
            self.finish_name_edit();
        } else {
            self.player_name = sanitize_player_name(&self.player_name);
        }
        let name_changed = self.player_name != sanitize_player_name(&settings.player_name);
        settings.display_mode = self.display_mode;
        settings.resolution = clean_resolution(self.resolution);
        settings.render_scale = clamp_render_scale(self.render_scale);
        settings.msaa_samples = clamp_msaa_samples(self.msaa_samples);
        settings.effects_quality = self.effects_quality;
        settings.vsync = self.vsync;
        settings.player_name = self.player_name.clone();
        if was_editing || name_changed {
            settings.player_name_configured = true;
        }
        self.applied = true;
    }

    pub fn is_dirty(&self, settings: &Settings) -> bool {
        self.display_mode != settings.display_mode
            || clean_resolution(self.resolution) != clean_resolution(settings.resolution)
            || clamp_render_scale(self.render_scale) != clamp_render_scale(settings.render_scale)
            || clamp_msaa_samples(self.msaa_samples) != clamp_msaa_samples(settings.msaa_samples)
            || self.effects_quality != settings.effects_quality
            || self.vsync != settings.vsync
            || sanitize_player_name(&self.player_name)
                != sanitize_player_name(&settings.player_name)
    }
}

/// Drops degenerate zero-dimension resolutions.
pub fn clean_resolution(res: Option<[u32; 2]>) -> Option<[u32; 2]> {
    res.filter(|&[w, h]| w > 0 && h > 0)
}

/// Deduplicates and sorts `[width, height]` modes ascending by width, then height.
pub fn normalize_resolutions(modes: impl IntoIterator<Item = [u32; 2]>) -> Vec<[u32; 2]> {
    let set: BTreeSet<[u32; 2]> = modes.into_iter().filter(|&[w, h]| w > 0 && h > 0).collect();
    set.into_iter().collect()
}

/// Reads supported physical `[width, height]` modes from `monitor` (including its native size).
pub fn monitor_resolutions(monitor: Option<&MonitorHandle>) -> Vec<[u32; 2]> {
    let Some(m) = monitor else {
        return Vec::new();
    };
    let native = m.size();
    normalize_resolutions(
        m.video_modes()
            .map(|vm| [vm.size().width, vm.size().height])
            .chain([[native.width, native.height]]),
    )
}

/// Picks the exclusive [`VideoModeHandle`] closest to `target` (or monitor native size), breaking
/// ties by highest refresh rate and bit depth.
pub fn pick_video_mode(
    monitor: &MonitorHandle,
    target: Option<[u32; 2]>,
) -> Option<VideoModeHandle> {
    let native = monitor.size();
    let [tw, th] = clean_resolution(target).unwrap_or([native.width, native.height]);
    monitor.video_modes().min_by(|a, b| {
        let sa = a.size();
        let sb = b.size();
        let da = sa.width.abs_diff(tw) as u64 + sa.height.abs_diff(th) as u64;
        let db = sb.width.abs_diff(tw) as u64 + sb.height.abs_diff(th) as u64;
        da.cmp(&db)
            .then_with(|| {
                b.refresh_rate_millihertz()
                    .cmp(&a.refresh_rate_millihertz())
            })
            .then_with(|| b.bit_depth().cmp(&a.bit_depth()))
    })
}

/// Effective startup/session display mode respecting `--windowed`.
pub fn effective_display_mode(saved: DisplayMode, cli_windowed: bool) -> DisplayMode {
    if cli_windowed {
        DisplayMode::Windowed
    } else {
        saved
    }
}

/// Chooses a safe [`wgpu::PresentMode`] checked against `supported`.
pub fn select_present_mode(
    vsync: bool,
    supported: &[wgpu::PresentMode],
    env_present: Option<&str>,
) -> wgpu::PresentMode {
    let want_immediate = !vsync || env_present == Some("immediate");
    let order: &[wgpu::PresentMode] = if want_immediate {
        &[
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::AutoNoVsync,
            wgpu::PresentMode::Fifo,
        ]
    } else {
        &[wgpu::PresentMode::Fifo, wgpu::PresentMode::AutoVsync]
    };
    order
        .iter()
        .copied()
        .find(|m| supported.contains(m))
        .unwrap_or(wgpu::PresentMode::Fifo)
}

pub fn is_vsync_mode(mode: wgpu::PresentMode) -> bool {
    matches!(
        mode,
        wgpu::PresentMode::Fifo | wgpu::PresentMode::FifoRelaxed | wgpu::PresentMode::AutoVsync
    )
}

fn mode_label(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Borderless => "BORDERLESS",
        DisplayMode::Fullscreen => "FULLSCREEN",
        DisplayMode::Windowed => "WINDOWED",
    }
}

pub fn row_label(row: DisplayRow) -> &'static str {
    match row {
        DisplayRow::DisplayMode => "DISPLAY MODE",
        DisplayRow::Resolution => "RESOLUTION",
        DisplayRow::RenderScale => "RENDER SCALE",
        DisplayRow::Msaa => "MSAA",
        DisplayRow::Effects => "EFFECTS",
        DisplayRow::VSync => "VSYNC",
        DisplayRow::PlayerName => "PLAYER NAME",
    }
}

pub fn row_value(row: DisplayRow, menu: &DisplayMenu) -> String {
    match row {
        DisplayRow::DisplayMode => mode_label(menu.display_mode).to_owned(),
        DisplayRow::Resolution => match clean_resolution(menu.resolution) {
            Some([w, h]) => format!("{w}x{h}"),
            None => "AUTO".to_owned(),
        },
        DisplayRow::RenderScale => format!("{}%", clamp_render_scale(menu.render_scale)),
        DisplayRow::Msaa => match clamp_msaa_samples(menu.msaa_samples) {
            1 => "OFF",
            2 => "2X",
            _ => "4X",
        }
        .to_owned(),
        DisplayRow::Effects => match menu.effects_quality {
            EffectsQuality::High => "HIGH",
            EffectsQuality::Low => "LOW",
        }
        .to_owned(),
        DisplayRow::VSync => if menu.vsync { "ON" } else { "OFF" }.to_owned(),
        DisplayRow::PlayerName => {
            if menu.editing_name {
                format!("{}|", menu.player_name)
            } else {
                menu.player_name.clone()
            }
        }
    }
}

fn row_y(i: usize, total: usize) -> f32 {
    let span = total.saturating_sub(1) as f32 * ROW_GAP;
    let center_y = if total > 4 { 14.0 } else { 0.0 };
    center_y + i as f32 * ROW_GAP - span / 2.0
}

#[cfg(test)]
pub fn view(c: Canvas, menu: &DisplayMenu, active: &Settings, cli_windowed: bool) -> View {
    view_with_rim(
        c,
        menu,
        active,
        cli_windowed,
        crate::canvas::RimAnim::default(),
    )
}

/// Display options menu with explicit rim halo animation state.
pub fn view_with_rim(
    c: Canvas,
    menu: &DisplayMenu,
    active: &Settings,
    cli_windowed: bool,
    rim: crate::canvas::RimAnim,
) -> View {
    let mut p = Painter::new(c).with_rim(rim);
    chrome::background(&mut p, chrome::SELECT_BACKDROP);

    // Header plate.
    p.fill([0.0, -250.0], [520.0, 62.0], MID, INK);
    p.fill([0.0, -219.0], [520.0, 3.0], MID, PINK);
    p.text("DISPLAY OPTIONS", [0.0, -250.0], 22.0, WHITE, Align::Center);

    for (i, &r) in ROWS.iter().enumerate() {
        let y = row_y(i, ROWS.len());
        let selected = i == menu.row;
        let editing = r == DisplayRow::PlayerName && menu.editing_name;
        let frame_color = if editing {
            hex(0x30f0ff, 1.0)
        } else if selected {
            PINK
        } else {
            hex(0x52307c, 0.9)
        };
        p.fill(
            [0.0, y],
            [ROW_SIZE[0] + 6.0, ROW_SIZE[1] + 6.0],
            MID,
            frame_color,
        );
        p.fill([0.0, y], ROW_SIZE, MID, INK);

        p.text(row_label(r), [LABEL_X, y], 15.0, PINK, Align::Left);
        if r == DisplayRow::PlayerName {
            let box_border = if editing {
                hex(0x30f0ff, 0.95)
            } else {
                hex(0x6d5099, 0.75)
            };
            p.fill([VALUE_X, y], [316.0, 40.0], MID, box_border);
            p.fill([VALUE_X, y], [312.0, 36.0], MID, hex(0x120624, 1.0));
            p.text_fit(
                row_value(r, menu),
                [VALUE_X, y],
                15.0,
                WHITE,
                Align::Center,
                Some(296.0),
            );
            p.button([0.0, y], ROW_SIZE, Action::Pick(2 * i));
        } else {
            chrome::icon(&mut p, Icon::Left, [ICON_LEFT_X, y], 28.0, 0.0);
            chrome::icon(&mut p, Icon::Right, [ICON_RIGHT_X, y], 28.0, 0.0);
            p.text_fit(
                row_value(r, menu),
                [VALUE_X, y],
                15.0,
                WHITE,
                Align::Center,
                Some(190.0),
            );

            p.button([PICK_LEFT_X, y], PICK_SIZE, Action::Pick(2 * i));
            p.button([PICK_RIGHT_X, y], PICK_SIZE, Action::Pick(2 * i + 1));
        }
    }

    let status = if menu.editing_name {
        "TYPE NAME - ENTER TO SAVE - ESC TO CANCEL"
    } else if cli_windowed {
        "CLI --WINDOWED ACTIVE FOR THIS SESSION"
    } else if menu.is_dirty(active) {
        "PENDING CHANGES - PRESS APPLY"
    } else if menu.applied {
        "APPLIED AND SAVED"
    } else {
        "ADJUST SETTINGS THEN PRESS APPLY"
    };
    let status_y = if ROWS.len() > 4 { 236.0 } else { 210.0 };
    p.text(
        status,
        [0.0, status_y],
        11.0,
        hex(0xd8d8f0, 0.85),
        Align::Center,
    );

    chrome::rim_tab(
        &mut p,
        chrome::RimTab {
            degrees: 42.0,
            width: 185.0,
            tint: chrome::DECIDE_BTN,
            icon: Icon::Back,
            icon_size: 30.0,
            icon_tangent: -26.0,
            label: "BACK",
            label_size: 12.0,
            label_tangent: 19.0,
            label_color: WHITE,
            hitbox: [150.0, 96.0],
            action: Action::Back,
        },
    );
    let apply_tint = if menu.is_dirty(active) {
        hex(DECIDE_BTN, 0.95)
    } else {
        hex(0x9a2068, 0.85)
    };
    chrome::rim_tab(
        &mut p,
        chrome::RimTab {
            degrees: -42.0,
            width: 185.0,
            tint: apply_tint,
            icon: Icon::Go,
            icon_size: 30.0,
            icon_tangent: -26.0,
            label: "APPLY",
            label_size: 12.0,
            label_tangent: 19.0,
            label_color: WHITE,
            hitbox: [150.0, 96.0],
            action: Action::ApplyDisplay,
        },
    );

    p.circle_mask();
    p.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wacca_game::save::MAX_PLAYER_NAME_LEN;

    #[test]
    fn normalizes_and_sorts_resolutions() {
        let out = normalize_resolutions([
            [1920, 1080],
            [1280, 720],
            [1920, 1080],
            [0, 1080],
            [1368, 912],
            [1280, 0],
            [1368, 912],
            [2560, 1440],
        ]);
        assert_eq!(
            out,
            vec![[1280, 720], [1368, 912], [1920, 1080], [2560, 1440]]
        );
    }

    #[test]
    fn selects_safe_present_mode_with_fallbacks() {
        use wgpu::PresentMode::*;
        // VSync ON prefers Fifo/AutoVsync.
        assert_eq!(select_present_mode(true, &[Fifo, Immediate], None), Fifo);
        assert_eq!(select_present_mode(true, &[AutoVsync], None), AutoVsync);
        // VSync OFF tries Immediate -> Mailbox -> AutoNoVsync -> Fifo.
        assert_eq!(
            select_present_mode(false, &[Fifo, Mailbox, Immediate], None),
            Immediate
        );
        assert_eq!(select_present_mode(false, &[Fifo, Mailbox], None), Mailbox);
        assert_eq!(
            select_present_mode(false, &[Fifo, AutoNoVsync], None),
            AutoNoVsync
        );
        assert_eq!(select_present_mode(false, &[Fifo], None), Fifo);
        assert_eq!(select_present_mode(false, &[], None), Fifo);
        // Env var can still force immediate when supported.
        assert_eq!(
            select_present_mode(true, &[Fifo, Immediate], Some("immediate")),
            Immediate
        );
    }

    #[test]
    fn menu_steps_wrap_and_apply_explicitly() {
        let saved = Settings::default();
        let mut m = DisplayMenu::default();
        m.open_from(&saved, vec![[1280, 720], [1920, 1080]]);
        assert_eq!(row_value(DisplayRow::DisplayMode, &m), "BORDERLESS");
        assert_eq!(row_value(DisplayRow::Resolution, &m), "AUTO");
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "100%");
        assert_eq!(row_value(DisplayRow::Msaa, &m), "4X");
        assert_eq!(row_value(DisplayRow::Effects, &m), "HIGH");
        assert_eq!(row_value(DisplayRow::VSync, &m), "ON");
        assert!(!m.is_dirty(&saved));

        // Cycle DisplayMode forward twice -> Fullscreen -> Windowed -> wraps to Borderless.
        m.adjust(1);
        assert_eq!(m.display_mode, DisplayMode::Fullscreen);
        assert!(m.is_dirty(&saved));
        m.adjust(1);
        assert_eq!(m.display_mode, DisplayMode::Windowed);
        m.adjust(1);
        assert_eq!(m.display_mode, DisplayMode::Borderless);
        m.adjust(1);
        assert_eq!(m.display_mode, DisplayMode::Fullscreen);

        // Cycle Resolution on row 1 (if desktop) cleanly between AUTO and list.
        if let Some(res_idx) = ROWS.iter().position(|&r| r == DisplayRow::Resolution) {
            m.row = res_idx;
            m.adjust(1);
            assert_eq!(row_value(DisplayRow::Resolution, &m), "1280x720");
            m.adjust(1);
            assert_eq!(row_value(DisplayRow::Resolution, &m), "1920x1080");
            m.adjust(1);
            assert_eq!(row_value(DisplayRow::Resolution, &m), "AUTO");
            m.adjust(-1);
            assert_eq!(row_value(DisplayRow::Resolution, &m), "1920x1080");
        }

        // Step RenderScale down by 5% increments (100% -> 95% -> 90% -> 85%) and back up.
        let scale_idx = ROWS
            .iter()
            .position(|&r| r == DisplayRow::RenderScale)
            .unwrap();
        m.row = scale_idx;
        m.adjust(1);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "100%");
        m.adjust(-1);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "95%");
        m.adjust(-1);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "90%");
        m.adjust(-1);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "85%");
        m.adjust(1);
        assert_eq!(m.render_scale, 90);

        // Cycle MSAA across 4X -> OFF -> 2X -> 4X.
        let msaa_idx = ROWS.iter().position(|&r| r == DisplayRow::Msaa).unwrap();
        m.row = msaa_idx;
        m.adjust(1);
        assert_eq!(row_value(DisplayRow::Msaa, &m), "OFF");
        m.adjust(1);
        assert_eq!(row_value(DisplayRow::Msaa, &m), "2X");

        // Toggle Effects quality High -> Low.
        let fx_idx = ROWS.iter().position(|&r| r == DisplayRow::Effects).unwrap();
        m.row = fx_idx;
        m.adjust(1);
        assert_eq!(row_value(DisplayRow::Effects, &m), "LOW");

        // Toggle VSync on its row.
        let vsync_idx = ROWS.iter().position(|&r| r == DisplayRow::VSync).unwrap();
        m.row = vsync_idx;
        m.adjust(1);
        assert!(!m.vsync);

        let mut committed = saved.clone();
        assert_eq!(committed.display_mode, DisplayMode::Borderless);
        m.apply_to(&mut committed);
        assert_eq!(committed.display_mode, DisplayMode::Fullscreen);
        assert_eq!(committed.render_scale, 90);
        assert_eq!(committed.msaa_samples, 2);
        assert_eq!(committed.effects_quality, EffectsQuality::Low);
        assert!(!committed.vsync);
        assert!(!m.is_dirty(&committed));
        assert!(m.applied);
    }

    #[test]
    fn render_scale_steps_by_5_percent_and_clamps_without_wrapping() {
        let legacy = Settings {
            render_scale: 67,
            ..Settings::default()
        };
        let mut m = DisplayMenu::default();
        m.open_from(&legacy, vec![]);
        assert_eq!(m.render_scale, 65);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "65%");

        let scale_idx = ROWS
            .iter()
            .position(|&r| r == DisplayRow::RenderScale)
            .unwrap();
        m.row = scale_idx;
        m.adjust(1);
        assert_eq!(row_value(DisplayRow::RenderScale, &m), "70%");

        for expected in [65, 60, 55, 50, 50, 50] {
            m.adjust(-1);
            assert_eq!(m.render_scale, expected);
            assert_eq!(
                row_value(DisplayRow::RenderScale, &m),
                format!("{expected}%")
            );
        }
        for expected in [55, 60, 65, 70, 75, 80, 85, 90, 95, 100, 100] {
            m.adjust(1);
            assert_eq!(m.render_scale, expected);
            assert_eq!(
                row_value(DisplayRow::RenderScale, &m),
                format!("{expected}%")
            );
        }
    }

    #[test]
    fn cli_windowed_overrides_startup_mode() {
        assert_eq!(
            effective_display_mode(DisplayMode::Fullscreen, true),
            DisplayMode::Windowed
        );
        assert_eq!(
            effective_display_mode(DisplayMode::Borderless, true),
            DisplayMode::Windowed
        );
        assert_eq!(
            effective_display_mode(DisplayMode::Fullscreen, false),
            DisplayMode::Fullscreen
        );
    }

    #[test]
    fn view_buttons_are_non_overlapping_and_tappable() {
        let mut s = Settings::default();
        let mut m = DisplayMenu::default();
        m.open_from(&s, vec![[1280, 720], [1920, 1080]]);
        let c = Canvas::fit(1920.0, 1080.0);
        let v = view(c, &m, &s, false);

        let overlap = |a: &wacca_render::layout::Rect, b: &wacca_render::layout::Rect| {
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        };
        for i in 0..v.buttons.len() {
            for j in (i + 1)..v.buttons.len() {
                assert!(
                    !overlap(&v.buttons[i].0, &v.buttons[j].0),
                    "buttons overlap: {:?} vs {:?}",
                    v.buttons[i],
                    v.buttons[j]
                );
            }
        }

        // Stepping DisplayMode via Pick(1) updates draft without touching active Settings yet.
        let hit_action = v.hit(c.pt([PICK_RIGHT_X, row_y(0, ROWS.len())])).unwrap();
        if let Action::Pick(n) = hit_action {
            m.pick(n);
        } else {
            panic!("expected Pick, got {hit_action:?}");
        }
        assert_ne!(m.display_mode, s.display_mode);
        let back_rect = v
            .buttons
            .iter()
            .find(|(_, a)| *a == Action::Back)
            .unwrap()
            .0;
        let apply_rect = v
            .buttons
            .iter()
            .find(|(_, a)| *a == Action::ApplyDisplay)
            .unwrap()
            .0;
        let back_center = [
            back_rect.x + back_rect.w / 2.0,
            back_rect.y + back_rect.h / 2.0,
        ];
        let apply_center = [
            apply_rect.x + apply_rect.w / 2.0,
            apply_rect.y + apply_rect.h / 2.0,
        ];
        assert_eq!(v.hit(back_center), Some(Action::Back));
        assert_eq!(v.hit(apply_center), Some(Action::ApplyDisplay));
        let cx = c.pt([0.0, 0.0])[0];
        let cy = c.pt([0.0, 0.0])[1];
        assert!(((back_center[0] - cx) + (apply_center[0] - cx)).abs() < 1e-2);
        assert!((back_center[1] - apply_center[1]).abs() < 1e-2);
        assert!((back_rect.w - apply_rect.w).abs() < 1e-2);
        assert!((back_rect.h - apply_rect.h).abs() < 1e-2);
        let scale = c.ring().scale;
        let mut wedges = Vec::new();
        for (w, tint) in v.items.iter().filter_map(|i| match i {
            crate::ui::Item::Image {
                key, rect, tint, ..
            } if key.ends_with("uT_CMbtn005") => Some((rect, *tint)),
            _ => None,
        }) {
            let r = (w.x + w.w / 2.0 - cx).hypot(w.y + w.h / 2.0 - cy) / scale;
            assert!((r - chrome::WEDGE_RADIUS).abs() < 1e-2);
            assert!(r + chrome::WEDGE_HEIGHT / 2.0 >= crate::canvas::CIRCLE_R);
            wedges.push((w.x + w.w / 2.0, tint));
        }
        assert!(
            wedges
                .iter()
                .any(|(wx, tint)| *wx < cx && *tint == chrome::DECIDE_BTN)
        );
        assert_eq!(
            v.hit(c.pt(chrome::rim_point(42.0, chrome::WEDGE_CONTENT_RADIUS, -26.0))),
            Some(Action::Back)
        );
        assert_eq!(
            v.hit(c.pt(chrome::rim_point(-42.0, chrome::WEDGE_CONTENT_RADIUS, 19.0))),
            Some(Action::ApplyDisplay)
        );
        m.apply_to(&mut s);
        assert_eq!(m.display_mode, s.display_mode);
    }

    #[test]
    fn player_name_row_edits_cancels_sanitizes_and_applies() {
        let mut saved = Settings {
            player_name: "LILY".into(),
            ..Settings::default()
        };
        let mut m = DisplayMenu::default();
        m.open_from(&saved, vec![]);
        let name_idx = ROWS
            .iter()
            .position(|&r| r == DisplayRow::PlayerName)
            .unwrap();

        let c = Canvas::fit(1920.0, 1080.0);
        let v = view(c, &m, &saved, false);
        assert_eq!(
            v.hit(c.pt([0.0, row_y(name_idx, ROWS.len())])),
            Some(Action::Pick(2 * name_idx))
        );

        m.pick(2 * name_idx);
        assert!(m.editing_name);
        assert_eq!(m.current_row(), Some(DisplayRow::PlayerName));
        assert_eq!(row_value(DisplayRow::PlayerName, &m), "LILY|");

        assert!(!m.push_name_char('\n'));
        while m.pop_name_char() {}
        for ch in "  PLAYER_TWO_1234567890".chars() {
            let _ = m.push_name_char(ch);
        }
        assert_eq!(m.player_name.chars().count(), MAX_PLAYER_NAME_LEN);

        m.cancel_name_edit();
        assert!(!m.editing_name);
        assert_eq!(m.player_name, "LILY");
        assert!(!m.is_dirty(&saved));

        // Blank name falls back to the default player name on commit.
        m.start_name_edit();
        while m.pop_name_char() {}
        assert!(m.push_name_char(' '));
        assert_eq!(m.finish_name_edit(), wacca_game::save::DEFAULT_PLAYER_NAME);
        assert!(m.is_dirty(&saved));

        // Tapping the row toggles edit on then commits on second tap.
        m.pick(2 * name_idx);
        assert!(m.editing_name);
        while m.pop_name_char() {}
        for ch in [' ', 'A', 'K', 'I', ' '] {
            assert!(m.push_name_char(ch));
        }
        m.pick(2 * name_idx);
        assert!(!m.editing_name);
        assert_eq!(m.player_name, "AKI");

        m.apply_to(&mut saved);
        assert_eq!(saved.player_name, "AKI");
        assert!(saved.player_name_configured);
        assert!(!m.is_dirty(&saved));
    }
}
