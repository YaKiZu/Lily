//! Save file: personal bests per chart and settings. Spec: `docs/research/05-save-and-song-select.md` §2.
//!
//! Versioned JSON, unknown fields kept, atomic write (tmp → sync → `.bak` → rename).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wacca_chart::Difficulty;

use crate::grade::{Grade, Lamp, PlayResult};
use crate::score::Counts;

pub const SAVE_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("serialize save: {0}")]
    Serialize(#[from] serde_json::Error),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> SaveError + '_ {
    move |source| SaveError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SaveData {
    pub version: u32,
    pub settings: Settings,
    /// Keyed by [`chart_key`].
    pub records: BTreeMap<String, ChartRecord>,
    /// Reverse Points earned so far (sum of every saved play's RP, [`crate::points`]).
    pub reverse_points: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for SaveData {
    fn default() -> Self {
        Self {
            version: SAVE_VERSION,
            settings: Settings::default(),
            records: BTreeMap::new(),
            reverse_points: 0,
            extra: Map::new(),
        }
    }
}

pub const BG_BRIGHTNESS_MIN: u8 = 0;
pub const BG_BRIGHTNESS_MAX: u8 = 100;
pub const BG_BRIGHTNESS_STEP: u8 = 10;
pub const BG_BRIGHTNESS_DEFAULT: u8 = 100;
/// Supported internal render scale bounds and step (percent of swapchain dimensions, `50..=100` in 5% steps).
pub const RENDER_SCALE_MIN: u8 = 50;
pub const RENDER_SCALE_MAX: u8 = 100;
pub const RENDER_SCALE_STEP: u8 = 5;
pub const RENDER_SCALE_DEFAULT: u8 = 100;
/// Supported playfield MSAA sample counts (`1` = OFF, `2` = 2X, `4` = 4X).
pub const MSAA_SAMPLES: [u8; 3] = [1, 2, 4];
pub const MSAA_SAMPLES_DEFAULT: u8 = 4;
pub const DEFAULT_PLAYER_NAME: &str = "PLAYER";
pub const MAX_PLAYER_NAME_LEN: usize = 16;

/// Trims outer whitespace, strips control characters, caps length to [`MAX_PLAYER_NAME_LEN`],
/// and falls back to [`DEFAULT_PLAYER_NAME`] when empty.
pub fn sanitize_player_name(raw: &str) -> String {
    let trimmed: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PLAYER_NAME_LEN)
        .collect();
    if trimmed.is_empty() {
        DEFAULT_PLAYER_NAME.to_owned()
    } else {
        trimmed
    }
}

/// Window / fullscreen presentation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DisplayMode {
    #[default]
    Borderless,
    Fullscreen,
    Windowed,
}

/// 3D hit-effect particle density preset (`high` = full arcade bursts, `low` = iGPU-friendly).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffectsQuality {
    #[default]
    High,
    Low,
}

fn default_true() -> bool {
    true
}

fn normal_speed() -> f32 {
    1.0
}

fn default_bg_brightness() -> u8 {
    BG_BRIGHTNESS_DEFAULT
}

fn default_render_scale() -> u8 {
    RENDER_SCALE_DEFAULT
}

fn default_msaa_samples() -> u8 {
    MSAA_SAMPLES_DEFAULT
}

/// Clamps and rounds `percent` to the nearest 10% step in `0..=100`.
pub fn clamp_bg_brightness(percent: u8) -> u8 {
    let rounded = (u16::from(percent) + 5) / 10 * 10;
    rounded.clamp(u16::from(BG_BRIGHTNESS_MIN), u16::from(BG_BRIGHTNESS_MAX)) as u8
}

/// Video and playfield background brightness multiplier `0.0..=1.0` for `percent`.
pub fn bg_brightness_factor(percent: u8) -> f32 {
    f32::from(clamp_bg_brightness(percent)) / 100.0
}

/// Clamps and rounds `percent` to the nearest 5% step in `50..=100`.
pub fn clamp_render_scale(percent: u8) -> u8 {
    let step = u16::from(RENDER_SCALE_STEP);
    let rounded = (u16::from(percent) + step / 2) / step * step;
    rounded.clamp(u16::from(RENDER_SCALE_MIN), u16::from(RENDER_SCALE_MAX)) as u8
}

/// Internal render dimensions `[w, h]` for `physical` swapchain size and `scale_percent`.
pub fn scaled_render_size(physical: [u32; 2], scale_percent: u8) -> [u32; 2] {
    let w = physical[0].max(1);
    let h = physical[1].max(1);
    let scale = clamp_render_scale(scale_percent);
    if scale >= 100 {
        return [w, h];
    }
    let s = u64::from(scale);
    let rw = ((u64::from(w) * s + 50) / 100).max(1) as u32;
    let rh = ((u64::from(h) * s + 50) / 100).max(1) as u32;
    // Align scaled dimensions to 8 px so offscreen colour/depth targets avoid Intel DX12 odd-size bugs.
    let align8 = |v: u32, max: u32| -> u32 {
        if max < 8 {
            return v.max(1).min(max);
        }
        (((v + 4) / 8) * 8).clamp(8, max)
    };
    [align8(rw, w), align8(rh, h)]
}

/// Clamps `samples` to a supported [`MSAA_SAMPLES`] preset (`1` = OFF, `2` = 2X, `4` = 4X).
pub fn clamp_msaa_samples(samples: u8) -> u8 {
    match samples {
        0 | 1 => 1,
        2 | 3 => 2,
        _ => 4,
    }
}

/// Play options. Minimal for now; unknown keys survive in `extra`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Hi-speed, 1.0–6.0.
    pub note_speed: f32,
    /// In-game judgement adjustment, −10.0..+10.0 (the app's options module owns the unit).
    pub judge_offset: f32,
    pub mirror: bool,
    pub bonus_effect: bool,
    /// Background movie on/off (`BackMovieSettingTable`, 06-visuals §1).
    pub background_video: bool,
    /// Background movie brightness percentage (`10..=100` in steps of `10`, default `100`).
    #[serde(default = "default_bg_brightness")]
    pub background_brightness: u8,
    /// Measure lines on the playfield (`BarLineTable`; on by default, as in real guest play per E2 frames).
    pub bar_lines: bool,
    /// Depth-ring guides and pressed-sensor highlight for touchscreens (not in the real game).
    pub touch_guide: bool,
    /// macOS: the trackpad's fingers are touches on the ring during play (not in the real game).
    pub trackpad_touch: bool,
    /// The performance overlay (frame times, missed frames, audio drift; F3 toggles it too).
    /// Always starts `OFF` on launch and is never persisted across runs.
    #[serde(skip)]
    pub perf_info: bool,
    /// Practice mode: song speed (1.0 = normal; pitch kept). For this session only, like
    /// autoplay: never saved, and plays at another speed are not recorded.
    #[serde(skip, default = "normal_speed")]
    pub practice_speed: f32,
    /// Name on the results screen's player plate (the game shows the card's user name).
    pub player_name: String,
    /// Whether the player has completed the initial name prompt (always `true` when an older save
    /// already customized `player_name`).
    #[serde(default)]
    pub player_name_configured: bool,
    /// Title line above the plate (the game's earned titles; empty = none).
    pub player_title: String,
    /// Show the arcade's menu countdowns and advance when they run out (off in this home build).
    pub menu_timers: bool,
    /// Desktop presentation mode (`borderless`, `fullscreen`, or `windowed`).
    #[serde(default)]
    pub display_mode: DisplayMode,
    /// Physical desktop resolution `[width, height]` (`None` = `AUTO` / native).
    #[serde(default)]
    pub resolution: Option<[u32; 2]>,
    /// Vertical sync (`ON` / `OFF`, default `ON`).
    #[serde(default = "default_true")]
    pub vsync: bool,
    /// Internal rendering scale in percent (`50`, `67`, `75`, or `100`, default `100`).
    #[serde(default = "default_render_scale")]
    pub render_scale: u8,
    /// Playfield MSAA sample count (`1` = OFF, `2` = 2X, `4` = 4X, default `4`).
    #[serde(default = "default_msaa_samples")]
    pub msaa_samples: u8,
    /// Playfield 3D hit-effect density (`high` = full bursts, `low` = reduced overdraw).
    #[serde(default)]
    pub effects_quality: EffectsQuality,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            note_speed: 4.0,
            judge_offset: 0.0,
            mirror: false,
            bonus_effect: true,
            background_video: true,
            background_brightness: BG_BRIGHTNESS_DEFAULT,
            bar_lines: true,
            // On by default on tablets (iPad, Android), where nothing else shows the touch area.
            touch_guide: cfg!(any(target_os = "ios", target_os = "android")),
            trackpad_touch: false,
            perf_info: false,
            practice_speed: 1.0,
            player_name: DEFAULT_PLAYER_NAME.to_string(),
            player_name_configured: false,
            player_title: String::new(),
            menu_timers: false,
            display_mode: DisplayMode::Borderless,
            resolution: None,
            vsync: true,
            render_scale: RENDER_SCALE_DEFAULT,
            msaa_samples: MSAA_SAMPLES_DEFAULT,
            effects_quality: EffectsQuality::High,
            extra: Map::new(),
        }
    }
}

impl Settings {
    /// Returns `true` when the player has completed the initial player-name prompt, or when an
    /// existing save already stored a customized name other than [`DEFAULT_PLAYER_NAME`].
    pub fn has_configured_player_name(&self) -> bool {
        self.player_name_configured
            || sanitize_player_name(&self.player_name) != DEFAULT_PLAYER_NAME
    }
}

/// Personal bests of one chart. Each best is merged independently.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChartRecord {
    pub best_score: u32,
    /// Judgements of the best-score play.
    pub best_score_judgements: Counts,
    pub best_lamp: Lamp,
    pub best_grade: Option<Grade>,
    pub best_combo: u32,
    pub lowest_miss: Option<u32>,
    pub play_count: u32,
    pub clear_count: u32,
    pub missless_count: u32,
    pub full_combo_count: u32,
    pub all_marvelous_count: u32,
    pub grade_counts: BTreeMap<Grade, u32>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ChartRecord {
    /// Merge one finished play (incl. give-ups). Returns `true` on a new best score.
    /// A play counts toward every lamp counter at or below its lamp (an FC is also missless).
    pub fn merge(&mut self, r: &PlayResult) -> bool {
        let new_best = self.play_count == 0 || r.score > self.best_score;
        if new_best {
            self.best_score = r.score;
            self.best_score_judgements = r.counts;
        }
        self.best_lamp = self.best_lamp.max(r.lamp);
        self.best_grade = self.best_grade.max(Some(r.grade));
        self.best_combo = self.best_combo.max(r.max_combo);
        self.lowest_miss = Some(
            self.lowest_miss
                .map_or(r.counts.miss, |m| m.min(r.counts.miss)),
        );
        self.play_count += 1;
        for (lamp, n) in [
            (Lamp::Clear, &mut self.clear_count),
            (Lamp::Missless, &mut self.missless_count),
            (Lamp::FullCombo, &mut self.full_combo_count),
            (Lamp::AllMarvelous, &mut self.all_marvelous_count),
        ] {
            if r.lamp >= lamp {
                *n += 1;
            }
        }
        *self.grade_counts.entry(r.grade).or_default() += 1;
        new_best
    }
}

/// Record key: `"<songId>:<difficulty>"`, e.g. `3023:expert`.
pub fn chart_key(song_id: u32, d: Difficulty) -> String {
    let d = match d {
        Difficulty::Normal => "normal",
        Difficulty::Hard => "hard",
        Difficulty::Expert => "expert",
        Difficulty::Inferno => "inferno",
    };
    format!("{song_id}:{d}")
}

impl SaveData {
    pub fn record(&self, song_id: u32, d: Difficulty) -> Option<&ChartRecord> {
        self.records.get(&chart_key(song_id, d))
    }

    /// Plays over all charts (incl. give-ups).
    pub fn total_plays(&self) -> u32 {
        self.records.values().map(|r| r.play_count).sum()
    }

    /// Merge a play into its chart's record. Returns `true` on a new best score.
    pub fn merge(&mut self, song_id: u32, d: Difficulty, r: &PlayResult) -> bool {
        self.records
            .entry(chart_key(song_id, d))
            .or_default()
            .merge(r)
    }
}

/// Folder name under the data directory (`%APPDATA%\lily`).
pub const APP_DIR: &str = "lily";
/// Folder used before the rename to Lily; its save is migrated once (see [`migrate_legacy`]).
pub const LEGACY_APP_DIR: &str = "wacca-slim";

/// `<appdata>\lily\save.json`.
pub fn save_path_in(appdata: &Path) -> PathBuf {
    appdata.join(APP_DIR).join("save.json")
}

/// `<appdata>\wacca-slim\save.json` (the location before the rename).
pub fn legacy_save_path_in(appdata: &Path) -> PathBuf {
    appdata.join(LEGACY_APP_DIR).join("save.json")
}

/// Per-user data directory: `%APPDATA%` on Windows; elsewhere `$XDG_DATA_HOME`, else
/// `~/.local/share`.
pub fn data_base() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    var("APPDATA")
        .map(PathBuf::from)
        .or_else(|| var("XDG_DATA_HOME").map(PathBuf::from))
        .or_else(|| var("HOME").map(|h| Path::new(&h).join(".local").join("share")))
}

/// Default save path: [`save_path_in`] of [`data_base`].
pub fn default_path() -> Option<PathBuf> {
    data_base().map(|b| save_path_in(&b))
}

/// One-time migration after the rename: when `<appdata>\lily\save.json` does not exist but
/// `<appdata>\wacca-slim\save.json` does, copy it (and its `.bak`, if any) to the new folder.
/// The old files are left untouched. Returns the old save's path when something was copied.
pub fn migrate_legacy(appdata: &Path) -> io::Result<Option<PathBuf>> {
    let new = save_path_in(appdata);
    let old = legacy_save_path_in(appdata);
    if new.exists() || !old.is_file() {
        return Ok(None);
    }
    if let Some(dir) = new.parent() {
        fs::create_dir_all(dir)?;
    }
    let (old_bak, new_bak) = (bak_path(&old), bak_path(&new));
    if old_bak.is_file() && !new_bak.exists() {
        fs::copy(&old_bak, &new_bak)?;
    }
    // Copy under a temporary name first so an interrupted copy never looks like a real save.
    let tmp = sibling(&new, ".migrating");
    fs::copy(&old, &tmp)?;
    fs::rename(&tmp, &new)?;
    Ok(Some(old))
}

/// `path` with `suffix` appended to the file name (`save.json` → `save.json.bak`).
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

pub fn bak_path(path: &Path) -> PathBuf {
    sibling(path, ".bak")
}

/// Read and parse one file. `Ok(None)` if missing; an unparseable file is renamed to
/// `<name>.corrupt-<unix ms>` (never overwritten) and also yields `Ok(None)`.
fn read_file(path: &Path) -> Result<Option<SaveData>, SaveError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(path)(e)),
    };
    match serde_json::from_slice::<SaveData>(&bytes) {
        Ok(mut save) => {
            save.settings.player_name_configured = save.settings.has_configured_player_name();
            if save.version > SAVE_VERSION {
                log::warn!(
                    "{}: save version {} is newer than {SAVE_VERSION}",
                    path.display(),
                    save.version
                );
            }
            Ok(Some(save))
        }
        Err(e) => {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let aside = sibling(path, &format!(".corrupt-{ms}"));
            log::warn!(
                "{}: unreadable save ({e}); moved to {}",
                path.display(),
                aside.display()
            );
            fs::rename(path, &aside).map_err(io_err(path))?;
            Ok(None)
        }
    }
}

/// Load `path`, falling back to its `.bak`, then to a fresh save.
pub fn load(path: &Path) -> Result<SaveData, SaveError> {
    if let Some(s) = read_file(path)? {
        return Ok(s);
    }
    let bak = bak_path(path);
    if let Some(s) = read_file(&bak)? {
        log::warn!("{}: loaded backup {}", path.display(), bak.display());
        return Ok(s);
    }
    Ok(SaveData::default())
}

/// Atomic write: `<path>.tmp` + sync, current file → `<path>.bak`, tmp → `path`.
pub fn save(path: &Path, data: &SaveData) -> Result<(), SaveError> {
    let json = serde_json::to_vec_pretty(data)?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(io_err(dir))?;
    }
    let tmp = sibling(path, ".tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(io_err(&tmp))?;
        f.write_all(&json).map_err(io_err(&tmp))?;
        f.sync_all().map_err(io_err(&tmp))?;
    }
    if path.exists() {
        fs::rename(path, bak_path(path)).map_err(io_err(path))?;
    }
    fs::rename(&tmp, path).map_err(io_err(path))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Fresh empty directory under the system temp dir.
    fn temp_dir(name: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("wacca-save-{name}-{}-{ns}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn result(score: u32, lamp: Lamp, miss: u32, max_combo: u32) -> PlayResult {
        let counts = Counts {
            marvelous: 90,
            great: 10 - miss.min(10),
            miss,
            ..Counts::default()
        };
        PlayResult {
            score,
            grade: Grade::of(score, counts.hits()),
            lamp,
            counts,
            r_counts: Counts::default(),
            max_combo,
            total_notes: 100,
            gauge: 0.9,
        }
    }

    #[test]
    fn merge_keeps_bests_independently() {
        let mut s = SaveData::default();
        assert!(s.merge(
            3023,
            Difficulty::Expert,
            &result(950_000, Lamp::Clear, 7, 40)
        ));
        assert!(!s.merge(
            3023,
            Difficulty::Expert,
            &result(900_000, Lamp::FullCombo, 0, 100)
        ));
        assert!(!s.merge(3023, Difficulty::Expert, &result(0, Lamp::Failed, 100, 0)));
        let r = s.record(3023, Difficulty::Expert).unwrap();
        assert_eq!(r.best_score, 950_000);
        assert_eq!(r.best_score_judgements.miss, 7);
        assert_eq!(r.best_lamp, Lamp::FullCombo);
        assert_eq!(r.best_grade, Some(Grade::SS));
        assert_eq!(r.best_combo, 100);
        assert_eq!(r.lowest_miss, Some(0));
        assert_eq!(
            (
                r.play_count,
                r.clear_count,
                r.missless_count,
                r.full_combo_count,
                r.all_marvelous_count
            ),
            (3, 2, 1, 1, 0)
        );
        assert_eq!(r.grade_counts.get(&Grade::S), Some(&1));
        assert!(s.record(3023, Difficulty::Hard).is_none());
    }

    #[test]
    fn first_play_sets_best_even_at_zero() {
        let mut r = ChartRecord::default();
        assert!(r.merge(&result(0, Lamp::Failed, 100, 0)));
        assert_eq!(r.lowest_miss, Some(100));
        assert_eq!((r.best_score, r.best_score_judgements.miss), (0, 100));
    }

    #[test]
    fn keys_and_paths() {
        assert_eq!(chart_key(3023, Difficulty::Expert), "3023:expert");
        assert_eq!(chart_key(1, Difficulty::Inferno), "1:inferno");
        let p = save_path_in(Path::new("C:/AppData"));
        assert_eq!(p, Path::new("C:/AppData").join("lily").join("save.json"));
        assert_eq!(
            legacy_save_path_in(Path::new("C:/AppData")),
            Path::new("C:/AppData").join("wacca-slim").join("save.json")
        );
        assert_eq!(bak_path(&p).file_name().unwrap(), "save.json.bak");
    }

    #[test]
    fn migrates_the_legacy_save_once() {
        let base = temp_dir("migrate");
        // Nothing to migrate.
        assert!(migrate_legacy(&base).unwrap().is_none());
        assert!(!base.join(APP_DIR).exists());
        let old = legacy_save_path_in(&base);
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"{\"v\":1}").unwrap();
        fs::write(bak_path(&old), b"{\"v\":0}").unwrap();
        assert_eq!(migrate_legacy(&base).unwrap(), Some(old.clone()));
        let new = save_path_in(&base);
        assert_eq!(fs::read(&new).unwrap(), b"{\"v\":1}");
        assert_eq!(fs::read(bak_path(&new)).unwrap(), b"{\"v\":0}");
        assert!(!sibling(&new, ".migrating").exists());
        // The old files stay.
        assert_eq!(fs::read(&old).unwrap(), b"{\"v\":1}");
        assert_eq!(fs::read(bak_path(&old)).unwrap(), b"{\"v\":0}");
        // Only once: an existing new save is never overwritten.
        fs::write(&new, b"{\"v\":2}").unwrap();
        assert!(migrate_legacy(&base).unwrap().is_none());
        assert_eq!(fs::read(&new).unwrap(), b"{\"v\":2}");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn migrates_without_a_bak() {
        let base = temp_dir("migrate-nobak");
        let old = legacy_save_path_in(&base);
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"{}").unwrap();
        assert!(migrate_legacy(&base).unwrap().is_some());
        let new = save_path_in(&base);
        assert!(new.is_file());
        assert!(!bak_path(&new).exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn round_trip_with_unknown_fields() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("sub").join("save.json");
        let mut s = SaveData::default();
        s.merge(
            3023,
            Difficulty::Expert,
            &result(987_654, Lamp::Missless, 1, 640),
        );
        s.settings.note_speed = 5.5;
        s.settings
            .extra
            .insert("keyBeam".into(), Value::Bool(false));
        s.extra.insert("history".into(), Value::Array(vec![]));
        save(&path, &s).unwrap();
        assert_eq!(load(&path).unwrap(), s);
        assert!(!sibling(&path, ".tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn background_video_setting_persists_and_defaults_on() {
        let old: Settings = serde_json::from_str(r#"{"noteSpeed": 3.0}"#).unwrap();
        assert!(old.background_video);
        assert_eq!(old.background_brightness, 100);
        assert_eq!(old.player_name, "PLAYER");
        let off = Settings {
            background_video: false,
            background_brightness: 40,
            ..Settings::default()
        };
        let json = serde_json::to_string(&off).unwrap();
        assert!(json.contains(r#""backgroundVideo":false"#));
        assert!(json.contains(r#""backgroundBrightness":40"#));
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), off);
    }

    #[test]
    fn bg_brightness_clamps_and_snaps_to_tens() {
        assert_eq!(clamp_bg_brightness(0), 0);
        assert_eq!(clamp_bg_brightness(4), 0);
        assert_eq!(clamp_bg_brightness(5), 10);
        assert_eq!(clamp_bg_brightness(10), 10);
        assert_eq!(clamp_bg_brightness(54), 50);
        assert_eq!(clamp_bg_brightness(55), 60);
        assert_eq!(clamp_bg_brightness(100), 100);
        assert_eq!(clamp_bg_brightness(255), 100);
        assert_eq!(bg_brightness_factor(0), 0.0);
        assert!((bg_brightness_factor(30) - 0.3).abs() < 1e-6);
        assert!((bg_brightness_factor(100) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn display_settings_default_and_round_trip() {
        let old: Settings = serde_json::from_str(r#"{"noteSpeed": 3.0}"#).unwrap();
        assert_eq!(old.display_mode, DisplayMode::Borderless);
        assert_eq!(old.resolution, None);
        assert!(old.vsync);

        let custom = Settings {
            display_mode: DisplayMode::Fullscreen,
            resolution: Some([1920, 1080]),
            vsync: false,
            ..Settings::default()
        };
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains(r#""displayMode":"fullscreen""#));
        assert!(json.contains(r#""resolution":[1920,1080]"#));
        assert!(json.contains(r#""vsync":false"#));
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), custom);
    }

    #[test]
    fn practice_speed_is_never_saved() {
        let slow = Settings {
            practice_speed: 0.5,
            ..Settings::default()
        };
        let json = serde_json::to_string(&slow).unwrap();
        assert!(!json.contains("practice"), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.practice_speed, 1.0);
    }

    #[test]
    fn perf_info_starts_off_and_is_never_saved() {
        let on = Settings {
            perf_info: true,
            ..Settings::default()
        };
        assert!(!Settings::default().perf_info);
        let json = serde_json::to_string(&on).unwrap();
        assert!(!json.contains("perfInfo"), "{json}");
        let back: Settings =
            serde_json::from_str(r#"{"perfInfo": true, "noteSpeed": 3.0}"#).unwrap();
        assert!(!back.perf_info);
    }

    #[test]
    fn bar_lines_default_on_touch_guide_default_off_and_persist() {
        let old: Settings = serde_json::from_str(r#"{"noteSpeed": 3.0}"#).unwrap();
        let tablet = cfg!(any(target_os = "ios", target_os = "android"));
        assert!(old.bar_lines && old.touch_guide == tablet);
        let on = Settings {
            bar_lines: false,
            touch_guide: true,
            ..Settings::default()
        };
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains(r#""barLines":false"#) && json.contains(r#""touchGuide":true"#));
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), on);
    }

    #[test]
    fn plate_fields_default_and_count_plays() {
        let old: SaveData = serde_json::from_str(r#"{"settings": {"noteSpeed": 3.0}}"#).unwrap();
        assert_eq!(old.reverse_points, 0);
        assert!(old.settings.player_title.is_empty() && !old.settings.menu_timers);
        let mut s = SaveData::default();
        s.merge(1, Difficulty::Hard, &result(900_000, Lamp::Clear, 0, 10));
        s.merge(1, Difficulty::Hard, &result(910_000, Lamp::Clear, 0, 10));
        s.merge(2, Difficulty::Expert, &result(0, Lamp::Failed, 50, 0));
        assert_eq!(s.total_plays(), 3);
        s.reverse_points = 870;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""reversePoints":870"#) && json.contains("menuTimers"));
    }

    #[test]
    fn missing_file_gives_fresh_save() {
        let dir = temp_dir("missing");
        assert_eq!(load(&dir.join("save.json")).unwrap(), SaveData::default());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn second_save_keeps_backup() {
        let dir = temp_dir("bak");
        let path = dir.join("save.json");
        let mut s = SaveData::default();
        save(&path, &s).unwrap();
        assert!(!bak_path(&path).exists());
        s.settings.mirror = true;
        save(&path, &s).unwrap();
        let bak: SaveData = serde_json::from_slice(&fs::read(bak_path(&path)).unwrap()).unwrap();
        assert!(!bak.settings.mirror);
        assert!(load(&path).unwrap().settings.mirror);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_backup_used() {
        let dir = temp_dir("corrupt");
        let path = dir.join("save.json");
        let mut s = SaveData::default();
        s.settings.judge_offset = 1.5;
        save(&path, &s).unwrap();
        save(&path, &s).unwrap(); // now .bak holds a good copy
        fs::write(&path, b"{ not json").unwrap();

        assert_eq!(load(&path).unwrap(), s);
        assert!(!path.exists());
        let aside: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("save.json.corrupt-"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read(dir.join(&aside[0])).unwrap(), b"{ not json");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_without_backup_gives_fresh_save() {
        let dir = temp_dir("corrupt-nobak");
        let path = dir.join("save.json");
        fs::write(&path, b"garbage").unwrap();
        assert_eq!(load(&path).unwrap(), SaveData::default());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn player_name_sanitizes_trims_clamps_and_defaults_when_empty() {
        assert_eq!(sanitize_player_name("  "), "PLAYER");
        assert_eq!(sanitize_player_name("\n\t"), "PLAYER");
        assert_eq!(sanitize_player_name("  Yakichi  "), "Yakichi");
        assert_eq!(
            sanitize_player_name("12345678901234567890"),
            "1234567890123456"
        );
        assert_eq!(sanitize_player_name("A\x07B"), "AB");
    }

    #[test]
    fn player_name_configured_backwards_compatibility_and_defaults() {
        let dir = temp_dir("player-name-compat");

        // Legacy save without playerName or playerNameConfigured -> prompt required on startup.
        let minimal_path = dir.join("minimal.json");
        fs::write(&minimal_path, br#"{"settings":{"noteSpeed":3.5}}"#).unwrap();
        let minimal = load(&minimal_path).unwrap();
        assert_eq!(minimal.settings.player_name, "PLAYER");
        assert!(!minimal.settings.player_name_configured);
        assert!(!minimal.settings.has_configured_player_name());

        // Legacy save with default "PLAYER" and no flag -> still prompts on startup.
        let default_name_path = dir.join("default_name.json");
        fs::write(
            &default_name_path,
            br#"{"settings":{"playerName":"PLAYER"}}"#,
        )
        .unwrap();
        let default_name = load(&default_name_path).unwrap();
        assert!(!default_name.settings.player_name_configured);
        assert!(!default_name.settings.has_configured_player_name());

        // Existing save with custom name and no flag -> treated as already configured.
        let custom_path = dir.join("custom.json");
        fs::write(&custom_path, br#"{"settings":{"playerName":"YaKiZu"}}"#).unwrap();
        let custom = load(&custom_path).unwrap();
        assert_eq!(custom.settings.player_name, "YaKiZu");
        assert!(custom.settings.player_name_configured);
        assert!(custom.settings.has_configured_player_name());

        // Explicit flag after accepting default "PLAYER" -> skips prompt on next launches.
        let skipped_path = dir.join("confirmed_default.json");
        let mut skipped = SaveData::default();
        skipped.settings.player_name_configured = true;
        save(&skipped_path, &skipped).unwrap();
        let reloaded = load(&skipped_path).unwrap();
        assert_eq!(reloaded.settings.player_name, "PLAYER");
        assert!(reloaded.settings.player_name_configured);
        assert!(reloaded.settings.has_configured_player_name());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn render_scale_and_msaa_defaults_backwards_compat_and_scaling() {
        let dir = temp_dir("render-scale-msaa");

        // Legacy save without renderScale / msaaSamples gets exact lossless defaults.
        let legacy_path = dir.join("legacy.json");
        fs::write(&legacy_path, br#"{"settings":{"vsync":false}}"#).unwrap();
        let legacy = load(&legacy_path).unwrap();
        assert_eq!(legacy.settings.render_scale, 100);
        assert_eq!(legacy.settings.msaa_samples, 4);
        assert!(!legacy.settings.vsync);

        // Persisted custom settings round-trip cleanly.
        let mut custom = SaveData::default();
        custom.settings.render_scale = 65;
        custom.settings.msaa_samples = 2;
        custom.settings.effects_quality = EffectsQuality::Low;
        let custom_path = dir.join("custom.json");
        save(&custom_path, &custom).unwrap();
        let reloaded = load(&custom_path).unwrap();
        assert_eq!(reloaded.settings.render_scale, 65);
        assert_eq!(reloaded.settings.msaa_samples, 2);
        assert_eq!(reloaded.settings.effects_quality, EffectsQuality::Low);
        assert_eq!(legacy.settings.effects_quality, EffectsQuality::High);

        // Helpers round to the nearest 5% step in 50..=100 and scale Surface Pro 7 (2736x1824) cleanly.
        assert_eq!(clamp_render_scale(10), 50);
        assert_eq!(clamp_render_scale(50), 50);
        assert_eq!(clamp_render_scale(52), 50);
        assert_eq!(clamp_render_scale(53), 55);
        assert_eq!(clamp_render_scale(67), 65);
        assert_eq!(clamp_render_scale(68), 70);
        assert_eq!(clamp_render_scale(71), 70);
        assert_eq!(clamp_render_scale(73), 75);
        assert_eq!(clamp_render_scale(95), 95);
        assert_eq!(clamp_render_scale(100), 100);
        assert_eq!(clamp_render_scale(120), 100);
        assert_eq!(scaled_render_size([2736, 1824], 100), [2736, 1824]);
        assert_eq!(scaled_render_size([2736, 1824], 95), [2600, 1736]);
        assert_eq!(scaled_render_size([2736, 1824], 80), [2192, 1456]);
        assert_eq!(scaled_render_size([2736, 1824], 75), [2056, 1368]);
        assert_eq!(scaled_render_size([2736, 1824], 67), [1776, 1184]);
        assert_eq!(scaled_render_size([2736, 1824], 65), [1776, 1184]);
        assert_eq!(scaled_render_size([2736, 1824], 50), [1368, 912]);
        assert_eq!(scaled_render_size([0, 0], 50), [1, 1]);

        assert_eq!(clamp_msaa_samples(0), 1);
        assert_eq!(clamp_msaa_samples(1), 1);
        assert_eq!(clamp_msaa_samples(2), 2);
        assert_eq!(clamp_msaa_samples(4), 4);
        assert_eq!(clamp_msaa_samples(8), 4);

        fs::remove_dir_all(dir).unwrap();
    }
}
