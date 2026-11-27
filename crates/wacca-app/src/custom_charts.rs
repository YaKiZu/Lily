//! Community custom chart discovery, metadata parsing, and registry (`CustomCharts/`).
//!
//! Each subfolder under `CustomCharts/` represents one song containing:
//! - One or more `.mer` charts (`nrm`/`norm`/`normal`, `hrd`/`hard`, `exp`/`expert`,
//!   `inf`/`inferno`, case-insensitive). Missing difficulties are ignored.
//! - One audio file (`.ogg`, `.wav`, or `.mp3`, any filename; first match in sorted order).
//! - Optional metadata (`desc.txt` and/or `meta.toml`) with folder-name and `.mer` fallbacks.
//! - Optional jacket image (`cover.png`, `jacket.png`, `cover.jpg`, `jacket.jpg`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use wacca_chart::{Chart, Difficulty};
use wacca_game::catalog::{ChartEntry, Song};

use crate::{preview, record};

/// First song ID reserved for community custom charts (well above official catalog IDs).
pub const CUSTOM_ID_BASE: u32 = 100_000;
/// Genre index for the dedicated `"CUSTOM"` category in [`crate::category::GENRES`].
pub const CUSTOM_GENRE: i8 = 7;
/// Non-`NEW_VERSION` version tag (rating already skips `song.custom == true`).
const CUSTOM_VERSION: u8 = 0;

const DIFFICULTY_STEMS: [(&str, Difficulty); 9] = [
    ("nrm", Difficulty::Normal),
    ("norm", Difficulty::Normal),
    ("normal", Difficulty::Normal),
    ("hrd", Difficulty::Hard),
    ("hard", Difficulty::Hard),
    ("exp", Difficulty::Expert),
    ("expert", Difficulty::Expert),
    ("inf", Difficulty::Inferno),
    ("inferno", Difficulty::Inferno),
];

const JACKET_NAMES: [&str; 6] = [
    "cover.png",
    "jacket.png",
    "cover.jpg",
    "jacket.jpg",
    "cover.jpeg",
    "jacket.jpeg",
];

const AUDIO_EXTENSIONS: [&str; 3] = ["ogg", "wav", "mp3"];

/// Resolved file paths for loaded custom songs, keyed by song ID, `(song_id, difficulty)`, and
/// jacket texture key (`custom/<id>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomRegistry {
    charts: HashMap<(u32, Difficulty), PathBuf>,
    audio: HashMap<u32, PathBuf>,
    jackets: HashMap<String, PathBuf>,
}

impl CustomRegistry {
    pub fn chart_path(&self, song_id: u32, difficulty: Difficulty) -> Option<&Path> {
        self.charts
            .get(&(song_id, difficulty))
            .map(PathBuf::as_path)
    }

    pub fn audio_path(&self, song_id: u32) -> Option<&Path> {
        self.audio.get(&song_id).map(PathBuf::as_path)
    }

    pub fn jackets(&self) -> &HashMap<String, PathBuf> {
        &self.jackets
    }
}

/// Result of scanning a custom charts root directory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadedCustomCharts {
    pub songs: Vec<Song>,
    pub registry: CustomRegistry,
}

/// Metadata parsed from `desc.txt` and/or `meta.toml`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub reading: Option<String>,
    pub bpm: Option<String>,
    pub genre: Option<String>,
    pub preview_begin: Option<f64>,
    pub preview_seconds: Option<f64>,
    pub charter: Option<String>,
    pub diff_charters: HashMap<Difficulty, String>,
    pub levels: HashMap<Difficulty, f32>,
    pub norma: HashMap<Difficulty, f32>,
}

impl CustomMeta {
    /// Overlays any populated fields from `other` onto `self`.
    fn merge(&mut self, other: Self) {
        if other.title.is_some() {
            self.title = other.title;
        }
        if other.artist.is_some() {
            self.artist = other.artist;
        }
        if other.reading.is_some() {
            self.reading = other.reading;
        }
        if other.bpm.is_some() {
            self.bpm = other.bpm;
        }
        if other.genre.is_some() {
            self.genre = other.genre;
        }
        if other.preview_begin.is_some() {
            self.preview_begin = other.preview_begin;
        }
        if other.preview_seconds.is_some() {
            self.preview_seconds = other.preview_seconds;
        }
        if other.charter.is_some() {
            self.charter = other.charter;
        }
        self.diff_charters.extend(other.diff_charters);
        self.levels.extend(other.levels);
        self.norma.extend(other.norma);
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StrOrNum {
    Float(f64),
    Int(i64),
    Str(String),
}

impl StrOrNum {
    fn as_string(&self) -> String {
        match self {
            Self::Float(v) => format_compact(*v),
            Self::Int(v) => v.to_string(),
            Self::Str(s) => s.trim().to_owned(),
        }
    }

    fn as_seconds(&self) -> Option<f64> {
        match self {
            Self::Float(v) if v.is_finite() && *v >= 0.0 => Some(*v),
            Self::Int(v) if *v >= 0 => Some(*v as f64),
            Self::Str(s) => parse_seconds(s),
            _ => None,
        }
    }

    fn as_level(&self) -> Option<f32> {
        match self {
            Self::Float(v) if v.is_finite() && *v > 0.0 => Some(*v as f32),
            Self::Int(v) if *v > 0 => Some(*v as f32),
            Self::Str(s) => parse_level(s),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct TomlDiffs<T> {
    #[serde(alias = "nrm", alias = "norm")]
    normal: Option<T>,
    #[serde(alias = "hrd")]
    hard: Option<T>,
    #[serde(alias = "exp")]
    expert: Option<T>,
    #[serde(alias = "inf")]
    inferno: Option<T>,
}

impl<T> Default for TomlDiffs<T> {
    fn default() -> Self {
        Self {
            normal: None,
            hard: None,
            expert: None,
            inferno: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TomlMeta {
    title: Option<String>,
    artist: Option<String>,
    #[serde(alias = "rubi")]
    reading: Option<String>,
    bpm: Option<StrOrNum>,
    genre: Option<String>,
    #[serde(alias = "preview_start")]
    preview_begin: Option<StrOrNum>,
    #[serde(alias = "preview_length")]
    preview_seconds: Option<StrOrNum>,
    #[serde(alias = "notes_designer", alias = "designer")]
    charter: Option<String>,
    #[serde(alias = "nrm", alias = "norm")]
    normal: Option<StrOrNum>,
    #[serde(alias = "hrd")]
    hard: Option<StrOrNum>,
    #[serde(alias = "exp")]
    expert: Option<StrOrNum>,
    #[serde(alias = "inf")]
    inferno: Option<StrOrNum>,
    levels: Option<TomlDiffs<StrOrNum>>,
    norma: Option<TomlDiffs<f32>>,
    charters: Option<TomlDiffs<String>>,
    song: Option<Box<TomlMeta>>,
}

/// Allocates a deterministic song ID `>= CUSTOM_ID_BASE` from `folder_name` using FNV-1a and
/// linear probing against `used_ids`.
pub fn stable_id(folder_name: &str, used_ids: &mut HashSet<u32>) -> u32 {
    let hash = folder_name.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let span = u32::MAX - CUSTOM_ID_BASE;
    let mut id = CUSTOM_ID_BASE + (hash % span);
    while !used_ids.insert(id) {
        id = if id == u32::MAX {
            CUSTOM_ID_BASE
        } else {
            id + 1
        };
    }
    id
}

/// Splits `"Artist - Title"` on the first `" - "`, returning `(title, artist)`.
pub fn split_folder_name(folder: &str) -> (String, String) {
    if let Some((artist, title)) = folder.split_once(" - ") {
        let artist = artist.trim();
        let title = title.trim();
        if !title.is_empty() {
            return (title.to_owned(), artist.to_owned());
        }
    }
    (folder.trim().to_owned(), String::new())
}

/// Maps `.mer` filename stems (`nrm`, `norm`, `normal`, `hrd`, `hard`, `exp`, `expert`, `inf`,
/// `inferno`, case-insensitive) to a [`Difficulty`].
pub fn difficulty_from_stem(stem: &str) -> Option<Difficulty> {
    let lower = stem.trim().to_ascii_lowercase();
    DIFFICULTY_STEMS
        .iter()
        .find_map(|(name, diff)| (*name == lower).then_some(*diff))
}

/// Parses a `desc.txt` file with tolerant `Key: Value` / `Key = Value` lines.
pub fn parse_desc_txt(text: &str) -> CustomMeta {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut meta = CustomMeta::default();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once(':').or_else(|| line.split_once('=')) else {
            continue;
        };
        let key = normalize_key(raw_key);
        let val = raw_val.trim();
        if val.is_empty() {
            continue;
        }

        match key.as_str() {
            "title" | "music" | "music message" | "song" | "song title" | "name" => {
                meta.title = Some(val.to_owned());
            }
            "artist" | "artist message" | "composer" => {
                meta.artist = Some(val.to_owned());
            }
            "reading" | "rubi" | "ruby" | "sort" => {
                meta.reading = Some(val.to_owned());
            }
            "bpm" => meta.bpm = Some(val.to_owned()),
            "genre" | "category" => meta.genre = Some(val.to_owned()),
            "notes designer" | "note designer" | "designer" | "charter" | "author" | "mapper" => {
                meta.charter = Some(val.to_owned());
            }
            "preview start" | "preview begin" | "preview time" | "preview" => {
                if let Some(secs) = parse_seconds(val) {
                    meta.preview_begin = Some(secs);
                }
            }
            "preview length" | "preview seconds" | "preview duration" | "preview len" => {
                if let Some(secs) = parse_seconds(val) {
                    meta.preview_seconds = Some(secs);
                }
            }
            _ => parse_desc_diff_field(&key, val, &mut meta),
        }
    }
    meta
}

fn parse_desc_diff_field(key: &str, val: &str, meta: &mut CustomMeta) {
    if let Some(diff) = difficulty_from_stem(key).or_else(|| {
        key.strip_prefix("level ")
            .or_else(|| key.strip_suffix(" level"))
            .and_then(difficulty_from_stem)
    }) {
        if let Some(lvl) = parse_level(val) {
            meta.levels.insert(diff, lvl);
        }
        return;
    }

    for suffix in [" notes designer", " note designer", " designer", " charter"] {
        if let Some(prefix) = key.strip_suffix(suffix)
            && let Some(diff) = difficulty_from_stem(prefix)
        {
            meta.diff_charters.insert(diff, val.to_owned());
            return;
        }
    }

    if let Some(prefix) = key.strip_suffix(" norma")
        && let Some(diff) = difficulty_from_stem(prefix)
        && let Ok(n) = val.parse::<f32>()
        && n.is_finite()
        && (0.0..=1.0).contains(&n)
    {
        meta.norma.insert(diff, n);
    }
}

/// Parses an optional `meta.toml` file (supports top-level keys or a `[song]` table).
pub fn parse_meta_toml(text: &str) -> Result<CustomMeta, toml::de::Error> {
    let parsed: TomlMeta = toml::from_str(text)?;
    let mut meta = CustomMeta::default();
    apply_toml_meta(&mut meta, parsed);
    Ok(meta)
}

fn apply_toml_meta(meta: &mut CustomMeta, raw: TomlMeta) {
    if let Some(nested) = raw.song {
        apply_toml_meta(meta, *nested);
    }
    if let Some(t) = non_empty(raw.title) {
        meta.title = Some(t);
    }
    if let Some(a) = non_empty(raw.artist) {
        meta.artist = Some(a);
    }
    if let Some(r) = non_empty(raw.reading) {
        meta.reading = Some(r);
    }
    if let Some(b) = raw.bpm.map(|v| v.as_string()).filter(|s| !s.is_empty()) {
        meta.bpm = Some(b);
    }
    if let Some(g) = non_empty(raw.genre) {
        meta.genre = Some(g);
    }
    if let Some(s) = raw.preview_begin.and_then(|v| v.as_seconds()) {
        meta.preview_begin = Some(s);
    }
    if let Some(s) = raw.preview_seconds.and_then(|v| v.as_seconds()) {
        meta.preview_seconds = Some(s);
    }
    if let Some(c) = non_empty(raw.charter) {
        meta.charter = Some(c);
    }
    for (diff, val) in [
        (Difficulty::Normal, raw.normal),
        (Difficulty::Hard, raw.hard),
        (Difficulty::Expert, raw.expert),
        (Difficulty::Inferno, raw.inferno),
    ] {
        if let Some(lvl) = val.and_then(|v| v.as_level()) {
            meta.levels.insert(diff, lvl);
        }
    }
    if let Some(levels) = raw.levels {
        for (diff, val) in [
            (Difficulty::Normal, levels.normal),
            (Difficulty::Hard, levels.hard),
            (Difficulty::Expert, levels.expert),
            (Difficulty::Inferno, levels.inferno),
        ] {
            if let Some(lvl) = val.and_then(|v| v.as_level()) {
                meta.levels.insert(diff, lvl);
            }
        }
    }
    if let Some(norma) = raw.norma {
        for (diff, val) in [
            (Difficulty::Normal, norma.normal),
            (Difficulty::Hard, norma.hard),
            (Difficulty::Expert, norma.expert),
            (Difficulty::Inferno, norma.inferno),
        ] {
            if let Some(n) = val
                && n.is_finite()
                && (0.0..=1.0).contains(&n)
            {
                meta.norma.insert(diff, n);
            }
        }
    }
    if let Some(charters) = raw.charters {
        for (diff, val) in [
            (Difficulty::Normal, charters.normal),
            (Difficulty::Hard, charters.hard),
            (Difficulty::Expert, charters.expert),
            (Difficulty::Inferno, charters.inferno),
        ] {
            if let Some(c) = non_empty(val) {
                meta.diff_charters.insert(diff, c);
            }
        }
    }
}

/// Scans `root` (`CustomCharts/`) for community chart subfolders and appends no duplicates against
/// `existing_ids`.
pub fn load(root: &Path, existing_ids: impl IntoIterator<Item = u32>) -> LoadedCustomCharts {
    let mut out = LoadedCustomCharts::default();
    if !root.is_dir() {
        return out;
    }

    let entries = match std::fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) => {
            log::warn!("custom charts {}: {e}", root.display());
            return out;
        }
    };

    let mut folders: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                log::warn!("custom charts entry in {}: {e}", root.display());
                continue;
            }
        };
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            folders.push((name, path));
        }
    }
    folders.sort_by(|a, b| a.0.cmp(&b.0));

    let mut used_ids: HashSet<u32> = existing_ids.into_iter().collect();
    for (folder_name, dir) in folders {
        match load_song(&dir, &folder_name, &mut used_ids, &mut out.registry) {
            Some(song) => out.songs.push(song),
            None => log::debug!("custom chart folder skipped: {}", dir.display()),
        }
    }
    if !out.songs.is_empty() {
        log::info!(
            "loaded {} custom chart(s) from {}",
            out.songs.len(),
            root.display()
        );
    }
    out
}

fn load_song(
    dir: &Path,
    folder_name: &str,
    used_ids: &mut HashSet<u32>,
    registry: &mut CustomRegistry,
) -> Option<Song> {
    let files = sorted_files(dir)?;
    let audio_path = find_audio(&files).or_else(|| {
        log::warn!(
            "{}: no audio file (.ogg/.wav/.mp3) found, skipped",
            dir.display()
        );
        None
    })?;

    let mut diff_charts: HashMap<Difficulty, (PathBuf, Chart)> = HashMap::new();
    for path in &files {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("mer") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(diff) = difficulty_from_stem(stem) else {
            continue;
        };
        if diff_charts.contains_key(&diff) {
            continue;
        }
        match read_and_parse_chart(path) {
            Ok(chart) => {
                diff_charts.insert(diff, (path.clone(), chart));
            }
            Err(msg) => log::warn!("{}: {msg}, difficulty skipped", path.display()),
        }
    }

    if diff_charts.is_empty() {
        log::warn!("{}: no valid .mer chart found, skipped", dir.display());
        return None;
    }

    let meta = load_meta(dir);
    let (fallback_title, fallback_artist) = split_folder_name(folder_name);
    let title = meta
        .title
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_title);
    let artist = meta
        .artist
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_artist);
    let reading = meta
        .reading
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| title.clone());
    let bpm = meta
        .bpm
        .filter(|s| !s.is_empty())
        .or_else(|| bpm_from_charts(&diff_charts))
        .unwrap_or_else(|| "?".to_owned());

    let id = stable_id(folder_name, used_ids);
    let jacket_key = format!("custom/{id}");
    if let Some(jacket_path) = find_jacket(&files) {
        registry.jackets.insert(jacket_key.clone(), jacket_path);
    }
    registry.audio.insert(id, audio_path);

    let mut charts = Vec::with_capacity(diff_charts.len());
    for diff in Difficulty::ALL {
        let Some((chart_path, _)) = diff_charts.get(&diff) else {
            continue;
        };
        registry.charts.insert((id, diff), chart_path.clone());
        let level = meta
            .levels
            .get(&diff)
            .copied()
            .unwrap_or_else(|| default_level(diff));
        let norma = meta
            .norma
            .get(&diff)
            .copied()
            .unwrap_or_else(|| record::default_norma(diff));
        charts.push(ChartEntry {
            difficulty: diff,
            level,
            norma,
            movie: None,
            chart_path: chart_path.to_string_lossy().into_owned(),
        });
    }

    let preview_begin = meta
        .preview_begin
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let preview_seconds = meta
        .preview_seconds
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(preview::DEFAULT_SECS);

    Some(Song {
        id,
        folder: folder_name.to_owned(),
        title,
        artist,
        reading,
        bpm,
        genre: CUSTOM_GENRE,
        version: CUSTOM_VERSION,
        jacket: jacket_key,
        preview_begin,
        preview_seconds,
        charts,
        custom: true,
    })
}

fn read_and_parse_chart(path: &Path) -> Result<Chart, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read error: {e}"))?;
    wacca_chart::parse(&bytes).map_err(|e| format!("parse error: {e}"))
}

fn load_meta(dir: &Path) -> CustomMeta {
    let mut meta = CustomMeta::default();
    if let Some(desc_path) = find_case_insensitive_file(dir, "desc.txt") {
        match std::fs::read_to_string(&desc_path) {
            Ok(text) => meta.merge(parse_desc_txt(&text)),
            Err(e) => log::warn!("{}: {e}", desc_path.display()),
        }
    }
    if let Some(toml_path) = find_case_insensitive_file(dir, "meta.toml") {
        match std::fs::read_to_string(&toml_path) {
            Ok(text) => match parse_meta_toml(&text) {
                Ok(parsed) => meta.merge(parsed),
                Err(e) => log::warn!("{}: {e}", toml_path.display()),
            },
            Err(e) => log::warn!("{}: {e}", toml_path.display()),
        }
    }
    meta
}

fn find_case_insensitive_file(dir: &Path, target: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(target))
        {
            return Some(p);
        }
    }
    None
}

fn sorted_files(dir: &Path) -> Option<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            log::warn!("{}: {e}", dir.display());
            return None;
        }
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(_, p)| p.is_file())
        .collect();
    files.sort_by_key(|a| a.0.to_ascii_lowercase());
    Some(files.into_iter().map(|(_, p)| p).collect())
}

fn find_audio(files: &[PathBuf]) -> Option<PathBuf> {
    files
        .iter()
        .find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| AUDIO_EXTENSIONS.iter().any(|a| ext.eq_ignore_ascii_case(a)))
        })
        .cloned()
}

fn find_jacket(files: &[PathBuf]) -> Option<PathBuf> {
    for candidate in JACKET_NAMES {
        if let Some(found) = files.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(candidate))
        }) {
            return Some(found.clone());
        }
    }
    None
}

fn bpm_from_charts(charts: &HashMap<Difficulty, (PathBuf, Chart)>) -> Option<String> {
    let chart = Difficulty::ALL
        .iter()
        .find_map(|d| charts.get(d).map(|(_, c)| c))?;
    let mut min_bpm = f64::INFINITY;
    let mut max_bpm = f64::NEG_INFINITY;
    for t in &chart.tempo {
        if t.bpm.is_finite() && t.bpm > 0.0 {
            min_bpm = min_bpm.min(t.bpm);
            max_bpm = max_bpm.max(t.bpm);
        }
    }
    if !min_bpm.is_finite() {
        return None;
    }
    let min_s = format_compact(min_bpm);
    let max_s = format_compact(max_bpm);
    if min_s == max_s {
        Some(min_s)
    } else {
        Some(format!("{min_s}-{max_s}"))
    }
}

fn format_compact(v: f64) -> String {
    if (v - v.round()).abs() < 1e-3 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

fn default_level(d: Difficulty) -> f32 {
    match d {
        Difficulty::Normal => 3.0,
        Difficulty::Hard => 7.0,
        Difficulty::Expert => 11.0,
        Difficulty::Inferno => 14.0,
    }
}

fn normalize_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.trim().chars() {
        let mapped = if ch == '_' || ch == '-' || ch.is_whitespace() {
            ' '
        } else {
            ch.to_ascii_lowercase()
        };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn parse_level(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(base) = s.strip_suffix('+') {
        let n = base.trim().parse::<f32>().ok()?;
        return (n.is_finite() && n > 0.0).then(|| n.floor() + 0.7);
    }
    let n = s.parse::<f32>().ok()?;
    (n.is_finite() && n > 0.0).then_some(n)
}

fn parse_seconds(raw: &str) -> Option<f64> {
    let mut s = raw.trim();
    for suffix in ["secs", "sec", "s", "S"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim();
            break;
        }
    }
    let v = s.parse::<f64>().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|x| x.trim().to_owned()).filter(|x| !x.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_mer(bpm: u32) -> String {
        format!(
            "#MUSIC_SCORE_ID 1\n\
             #MUSIC_SCORE_VERSION 0\n\
             #GAME_VERSION 3.00\n\
             #MUSIC_FILE_PATH dummy\n\
             #OFFSET 0.0\n\
             #MOVIEOFFSET 0\n\
             #BODY\n\
             0000 0000 0002 {bpm}.0\n\
             0000 0000 0003 4 4\n\
             0001 0000 0001 1 0 10 8 0\n\
             0004 0000 0001 0014 0001 0000 0060 0001\n"
        )
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("wacca-app-custom-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_real_desc_txt_example() {
        let desc = "\u{feff}\
Title: Drive Thrust
Artist: 打打だいず Vs. Tanchiky
BPM: 190
Genre: Variety
Notes Designer: ソーラー・ヘキサ

Expert: 14.0
Hard: 11.0
Normal: 8.0

Preview Start: 52.105s
Preview Length: 20.1s
";
        let m = parse_desc_txt(desc);
        assert_eq!(m.title.as_deref(), Some("Drive Thrust"));
        assert_eq!(m.artist.as_deref(), Some("打打だいず Vs. Tanchiky"));
        assert_eq!(m.bpm.as_deref(), Some("190"));
        assert_eq!(m.genre.as_deref(), Some("Variety"));
        assert_eq!(m.charter.as_deref(), Some("ソーラー・ヘキサ"));
        assert_eq!(m.levels.get(&Difficulty::Normal), Some(&8.0));
        assert_eq!(m.levels.get(&Difficulty::Hard), Some(&11.0));
        assert_eq!(m.levels.get(&Difficulty::Expert), Some(&14.0));
        assert_eq!(m.levels.get(&Difficulty::Inferno), None);
        assert_eq!(m.preview_begin, Some(52.105));
        assert_eq!(m.preview_seconds, Some(20.1));
    }

    #[test]
    fn parses_plus_levels_and_meta_toml() {
        assert_eq!(parse_level("13+"), Some(13.7));
        let toml = r#"
title = "Test Song"
artist = "Composer"
bpm = 175
preview_start = "12.5s"
preview_length = 18.0
charter = "Charter"

[levels]
normal = 4.0
expert = "13+"
inferno = 14.8

[norma]
inferno = 0.85
"#;
        let m = parse_meta_toml(toml).unwrap();
        assert_eq!(m.title.as_deref(), Some("Test Song"));
        assert_eq!(m.bpm.as_deref(), Some("175"));
        assert_eq!(m.preview_begin, Some(12.5));
        assert_eq!(m.preview_seconds, Some(18.0));
        assert_eq!(m.levels.get(&Difficulty::Normal), Some(&4.0));
        assert_eq!(m.levels.get(&Difficulty::Expert), Some(&13.7));
        assert_eq!(m.levels.get(&Difficulty::Inferno), Some(&14.8));
        assert_eq!(m.norma.get(&Difficulty::Inferno), Some(&0.85));
    }

    #[test]
    fn maps_short_and_long_difficulty_stems_case_insensitively() {
        for (stem, expected) in [
            ("nrm", Difficulty::Normal),
            ("NORM", Difficulty::Normal),
            ("Normal", Difficulty::Normal),
            ("hrd", Difficulty::Hard),
            ("Hard", Difficulty::Hard),
            ("exp", Difficulty::Expert),
            ("EXPERT", Difficulty::Expert),
            ("inf", Difficulty::Inferno),
            ("Inferno", Difficulty::Inferno),
        ] {
            assert_eq!(difficulty_from_stem(stem), Some(expected));
        }
        assert_eq!(difficulty_from_stem("easy"), None);
    }

    #[test]
    fn stable_id_is_above_base_and_probes_collisions() {
        let mut used = HashSet::from([3030, 99001]);
        let a = stable_id("Artist - Song A", &mut used);
        let b = stable_id("Artist - Song A", &mut used);
        assert!(a >= CUSTOM_ID_BASE);
        assert!(b >= CUSTOM_ID_BASE);
        assert_ne!(a, b);
    }

    #[test]
    fn loads_custom_songs_with_fallbacks_and_skips_incomplete_folders() {
        let root = temp_dir("scan");

        // Complete song with desc.txt, mixed case .mer/.png, missing Inferno difficulty.
        let s1 = root.join("打打だいず Vs. Tanchiky - Drive Thrust");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::write(
            s1.join("desc.txt"),
            "Title: Drive Thrust\nArtist: 打打だいず Vs. Tanchiky\nBPM: 190\nExpert: 14.0\n",
        )
        .unwrap();
        std::fs::write(s1.join("NRM.mer"), minimal_mer(190)).unwrap();
        std::fs::write(s1.join("Expert.MER"), minimal_mer(190)).unwrap();
        std::fs::write(s1.join("drivthruNRM.ogg"), b"fake-ogg").unwrap();
        std::fs::write(s1.join("Cover.PNG"), b"fake-png").unwrap();

        // Fallback song without desc.txt or cover image, using .wav + norm.mer + inf.mer.
        let s2 = root.join("Camellia - Purple Skies");
        std::fs::create_dir_all(&s2).unwrap();
        std::fs::write(s2.join("norm.mer"), minimal_mer(210)).unwrap();
        std::fs::write(s2.join("inf.mer"), minimal_mer(210)).unwrap();
        std::fs::write(s2.join("purpleskies.wav"), b"fake-wav").unwrap();

        // Incomplete folder (no audio) must be skipped cleanly without failing the scan.
        let s3 = root.join("Broken - No Audio");
        std::fs::create_dir_all(&s3).unwrap();
        std::fs::write(s3.join("hard.mer"), minimal_mer(150)).unwrap();

        let loaded = load(&root, [1003, 3030]);
        assert_eq!(loaded.songs.len(), 2);

        let drive = loaded
            .songs
            .iter()
            .find(|s| s.title == "Drive Thrust")
            .unwrap();
        assert!(drive.custom);
        assert_eq!(drive.genre, CUSTOM_GENRE);
        assert!(drive.id >= CUSTOM_ID_BASE);
        assert_eq!(drive.bpm, "190");
        assert_eq!(drive.charts.len(), 2);
        assert_eq!(drive.charts[0].difficulty, Difficulty::Normal);
        assert_eq!(drive.charts[1].difficulty, Difficulty::Expert);
        assert_eq!(drive.charts[1].level, 14.0);
        assert!(loaded.registry.audio_path(drive.id).is_some());
        assert!(
            loaded
                .registry
                .chart_path(drive.id, Difficulty::Expert)
                .is_some()
        );
        assert!(loaded.registry.jackets().contains_key(&drive.jacket));

        let purple = loaded
            .songs
            .iter()
            .find(|s| s.title == "Purple Skies")
            .unwrap();
        assert_eq!(purple.artist, "Camellia");
        assert_eq!(purple.bpm, "210");
        assert_eq!(purple.charts.len(), 2);
        assert_eq!(purple.charts[0].difficulty, Difficulty::Normal);
        assert_eq!(purple.charts[1].difficulty, Difficulty::Inferno);
        assert!(!loaded.registry.jackets().contains_key(&purple.jacket));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
