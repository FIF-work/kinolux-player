//! Persistent application configuration, presets, bookmarks, and portable storage.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
const MAX_RECENT_ON_LOAD: usize = 100;
const MAX_RESUME_ON_LOAD: usize = 500;

static LAST_LOAD_WARNING: Mutex<Option<String>> = Mutex::new(None);

fn set_last_load_warning(msg: String) {
    if let Ok(mut guard) = LAST_LOAD_WARNING.lock() {
        *guard = Some(msg);
    }
}

/// Returns and clears the most recent configuration load/recovery warning, if any.
pub fn take_last_load_warning() -> Option<String> {
    LAST_LOAD_WARNING
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
}

pub const EQ_FREQUENCIES: [&str; 10] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

pub const EQ_BAND_HZ: [f32; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(default)]
    pub schema_version: u32,
    pub video: VideoConfig,
    pub audio: AudioConfig,
    pub subtitle: SubtitleConfig,
    pub playback: PlaybackConfig,
    pub ai_interp: AiInterpConfig,
    pub ui: UiConfig,
    pub recent_files: Vec<RecentEntry>,
    pub resume_positions: HashMap<String, f64>,
    pub bookmarks: HashMap<String, Vec<Bookmark>>,
    pub last_playlist: Vec<String>,
    pub library_dirs: Vec<String>,
    pub shortcuts: HashMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            video: VideoConfig::default(),
            audio: AudioConfig::default(),
            subtitle: SubtitleConfig::default(),
            playback: PlaybackConfig::default(),
            ai_interp: AiInterpConfig::default(),
            ui: UiConfig::default(),
            recent_files: Vec::new(),
            resume_positions: HashMap::new(),
            bookmarks: HashMap::new(),
            last_playlist: Vec::new(),
            library_dirs: Vec::new(),
            shortcuts: default_shortcuts(),
        }
    }
}

fn finite_clamp_f32(v: f32, default: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

fn finite_clamp_f64(v: f64, default: f64, min: f64, max: f64) -> f64 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

/// Normalizes a media path into a stable lookup key across Windows prefix/slash/case variants.
pub fn normalize_path_key(path: &str) -> String {
    let mut s = path.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s = s[1..s.len() - 1].trim();
    }

    // Keep network/media URLs intact (except trimming).
    if let Some(pos) = s.find("://") {
        let scheme = &s[..pos];
        if !scheme.eq_ignore_ascii_case("file")
            && !scheme.is_empty()
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
        {
            return s.to_string();
        }
    }

    #[cfg(windows)]
    {
        let mut owned = s.replace('/', "\\");
        let lower = owned.to_ascii_lowercase();
        if lower.starts_with(r"\\?\unc\") || lower.starts_with(r"\\.\unc\") {
            let rest = &owned[8..];
            let unc = format!(r"\\{rest}");
            if unc.chars().count() <= 240 {
                owned = unc;
            } else {
                owned = format!(r"\\?\UNC\{rest}");
            }
        } else if lower.starts_with(r"\\?\") {
            let rest = &owned[4..];
            if rest.chars().count() <= 240 {
                owned = rest.to_string();
            }
        }
        owned.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        s.to_string()
    }
}

/// Migrates older config schemas forward and merges newly introduced default shortcuts.
pub fn migrate_config(cfg: &mut AppConfig) {
    if cfg.schema_version < CURRENT_SCHEMA_VERSION {
        cfg.schema_version = CURRENT_SCHEMA_VERSION;
    }
    for (k, v) in default_shortcuts() {
        cfg.shortcuts.entry(k).or_insert(v);
    }
}

impl AppConfig {
    /// Clamps numeric fields to safe ranges and replaces any `NaN`/`Inf` values with defaults.
    pub fn sanitize(&mut self) {
        // Video
        self.video.brightness = self.video.brightness.clamp(-100, 100);
        self.video.contrast = self.video.contrast.clamp(-100, 100);
        self.video.saturation = self.video.saturation.clamp(-100, 100);
        self.video.gamma = self.video.gamma.clamp(-100, 100);
        self.video.hue = self.video.hue.clamp(-100, 100);
        self.video.sharpen = finite_clamp_f32(self.video.sharpen, 0.0, -1.0, 5.0);
        self.video.deband_iterations = self.video.deband_iterations.clamp(1, 16);
        self.video.deband_threshold = finite_clamp_f32(self.video.deband_threshold, 48.0, 0.0, 4096.0);
        self.video.deband_range = finite_clamp_f32(self.video.deband_range, 16.0, 1.0, 64.0);
        self.video.deband_grain = finite_clamp_f32(self.video.deband_grain, 24.0, 0.0, 4096.0);
        self.video.denoise = finite_clamp_f32(self.video.denoise, 0.0, 0.0, 5.0);
        self.video.rotate = self.video.rotate.rem_euclid(360);
        self.video.zoom = finite_clamp_f32(self.video.zoom, 0.0, -3.0, 3.0);
        self.video.pan_x = finite_clamp_f32(self.video.pan_x, 0.0, -1.0, 1.0);
        self.video.pan_y = finite_clamp_f32(self.video.pan_y, 0.0, -1.0, 1.0);
        if self.video.target_peak != 0 {
            self.video.target_peak = self.video.target_peak.clamp(100, 10000);
        }
        let so = &mut self.video.shader_opts;
        so.adaptive_sharpen = finite_clamp_f32(so.adaptive_sharpen, 1.0, 0.0, 4.0);
        so.anime4k_push = finite_clamp_f32(so.anime4k_push, 0.55, 0.0, 4.0);
        so.anime4k_thin = finite_clamp_f32(so.anime4k_thin, 0.35, 0.0, 4.0);
        so.cas = finite_clamp_f32(so.cas, 1.0, 0.0, 4.0);
        so.clarity = finite_clamp_f32(so.clarity, 1.0, 0.0, 4.0);
        so.vibrance = finite_clamp_f32(so.vibrance, 1.0, 0.0, 4.0);
        so.anime_edge = finite_clamp_f32(so.anime_edge, 1.0, 0.0, 4.0);
        so.cinema_tone = finite_clamp_f32(so.cinema_tone, 1.0, 0.0, 4.0);
        so.night_clarity = finite_clamp_f32(so.night_clarity, 1.0, 0.0, 4.0);

        // Audio
        self.audio.volume = finite_clamp_f64(self.audio.volume, 100.0, 0.0, 200.0);
        self.audio.delay = finite_clamp_f64(self.audio.delay, 0.0, -60.0, 60.0);
        for band in &mut self.audio.eq_bands {
            *band = finite_clamp_f32(*band, 0.0, -24.0, 24.0);
        }
        self.audio.primary_track_vol =
            finite_clamp_f32(self.audio.primary_track_vol, 1.0, 0.0, 2.0);
        self.audio.secondary_track_vol =
            finite_clamp_f32(self.audio.secondary_track_vol, 0.8, 0.0, 2.0);

        // Subtitle
        self.subtitle.delay = finite_clamp_f64(self.subtitle.delay, 0.0, -3600.0, 3600.0);
        self.subtitle.secondary_delay =
            finite_clamp_f64(self.subtitle.secondary_delay, 0.0, -3600.0, 3600.0);
        self.subtitle.scale = finite_clamp_f64(self.subtitle.scale, 1.0, 0.2, 5.0);
        self.subtitle.speed = finite_clamp_f64(self.subtitle.speed, 1.0, 0.1, 10.0);
        self.subtitle.pos = self.subtitle.pos.clamp(0, 150);
        self.subtitle.secondary_pos = self.subtitle.secondary_pos.clamp(0, 150);
        self.subtitle.margin_x = self.subtitle.margin_x.clamp(0, 500);
        self.subtitle.margin_y = self.subtitle.margin_y.clamp(0, 500);
        self.subtitle.font_size = self.subtitle.font_size.clamp(8, 200);
        self.subtitle.border_size = finite_clamp_f32(self.subtitle.border_size, 1.8, 0.0, 20.0);
        self.subtitle.shadow_offset = finite_clamp_f32(self.subtitle.shadow_offset, 1.0, 0.0, 20.0);
        self.subtitle.blur = finite_clamp_f32(self.subtitle.blur, 0.0, 0.0, 20.0);

        // Playback
        self.playback.speed = finite_clamp_f64(self.playback.speed, 1.0, 0.1, 8.0);
        self.playback.seek_short = finite_clamp_f64(self.playback.seek_short, 5.0, 0.5, 300.0);
        self.playback.seek_medium = finite_clamp_f64(self.playback.seek_medium, 30.0, 1.0, 600.0);
        self.playback.seek_long = finite_clamp_f64(self.playback.seek_long, 60.0, 5.0, 1800.0);
        self.playback.wheel_volume_step =
            finite_clamp_f64(self.playback.wheel_volume_step, 5.0, 0.5, 25.0);
        self.playback.auto_hide_secs =
            finite_clamp_f32(self.playback.auto_hide_secs, 2.5, 0.5, 30.0);

        // AI interpolation
        self.ai_interp.rtx_vsr_scale =
            finite_clamp_f32(self.ai_interp.rtx_vsr_scale, 2.0, 1.0, 4.0);
        self.ai_interp.interpolation_threshold =
            finite_clamp_f64(self.ai_interp.interpolation_threshold, 0.01, 0.0, 0.2);

        // History sanity
        for r in &mut self.recent_files {
            r.position = finite_clamp_f64(r.position, 0.0, 0.0, f64::MAX);
            r.duration = finite_clamp_f64(r.duration, 0.0, 0.0, f64::MAX);
        }
        self.resume_positions.retain(|_, v| v.is_finite() && *v >= 0.0);
        for list in self.bookmarks.values_mut() {
            list.retain(|b| b.time.is_finite() && b.time >= 0.0);
        }
    }

    /// Limits recent file and resume position history sizes, keeping entries present in `recent_files`.
    pub fn prune_history(&mut self, max_recent: usize, max_resume: usize) {
        if self.recent_files.len() > max_recent {
            self.recent_files.truncate(max_recent);
        }
        if self.resume_positions.len() > max_resume {
            let keep_keys: HashSet<String> = self
                .recent_files
                .iter()
                .map(|r| normalize_path_key(&r.path))
                .collect();
            let mut keep = HashMap::with_capacity(max_resume);
            let mut overflow = Vec::new();
            for (k, v) in self.resume_positions.drain() {
                if keep_keys.contains(&normalize_path_key(&k)) && keep.len() < max_resume {
                    keep.insert(k, v);
                } else {
                    overflow.push((k, v));
                }
            }
            for (k, v) in overflow {
                if keep.len() >= max_resume {
                    break;
                }
                keep.insert(k, v);
            }
            self.resume_positions = keep;
        }
    }
}

pub fn default_shortcuts() -> HashMap<String, String> {
    [
        ("play_pause", "Space"),
        ("seek_back", "ArrowLeft"),
        ("seek_fwd", "ArrowRight"),
        ("vol_up", "ArrowUp"),
        ("vol_down", "ArrowDown"),
        ("mute", "M"),
        ("fullscreen", "F"),
        ("toggle_bar", "H"),
        ("toggle_library", "G"),
        ("toggle_panel", "I"),
        ("toggle_playlist", "L"),
        ("toggle_stats", "Tab"),
        ("toggle_sub", "V"),
        ("screenshot", "S"),
        ("speed_down", "OpenBracket"),
        ("speed_up", "CloseBracket"),
        ("speed_reset", "Backspace"),
        ("frame_back", "Comma"),
        ("frame_fwd", "Period"),
        ("loop_a", "A"),
        ("loop_b", "B"),
        ("loop_clear", "Backslash"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

pub fn shortcut_label_zh(id: &str) -> &'static str {
    use crate::i18n::tr;
    match id {
        "play_pause" => tr("播放 / 暂停", "Play / Pause"),
        "seek_back" => tr("后退跳转", "Seek Back"),
        "seek_fwd" => tr("快进跳转", "Seek Forward"),
        "vol_up" => tr("增大音量", "Volume Up"),
        "vol_down" => tr("减小音量", "Volume Down"),
        "mute" => tr("静音切换", "Toggle Mute"),
        "fullscreen" => tr("切换全屏", "Toggle Fullscreen"),
        "toggle_bar" => tr("显隐控制栏", "Toggle Bars"),
        "toggle_library" => tr("打开影视厅", "Toggle Library"),
        "toggle_panel" => tr("展开/收起面板", "Toggle Inspector"),
        "toggle_playlist" => tr("切换播放列表", "Toggle Playlist"),
        "toggle_stats" => tr("参数面板 HUD", "Stats HUD"),
        "toggle_sub" => tr("显示/隐藏字幕", "Toggle Subtitles"),
        "screenshot" => tr("截图", "Screenshot"),
        "speed_down" => tr("减速 0.1×", "Speed -0.1×"),
        "speed_up" => tr("加速 0.1×", "Speed +0.1×"),
        "speed_reset" => tr("恢复 1.0×", "Reset Speed 1×"),
        "frame_back" => tr("上一帧", "Prev Frame"),
        "frame_fwd" => tr("下一帧", "Next Frame"),
        "loop_a" => tr("设 A 点", "Set Loop A"),
        "loop_b" => tr("设 B 点", "Set Loop B"),
        "loop_clear" => tr("清除 A-B 循环", "Clear A-B Loop"),
        _ => "",
    }
}

pub fn shortcut_order() -> &'static [&'static str] {
    &[
        "play_pause",
        "seek_back",
        "seek_fwd",
        "vol_up",
        "vol_down",
        "mute",
        "fullscreen",
        "toggle_bar",
        "toggle_library",
        "toggle_panel",
        "toggle_playlist",
        "toggle_stats",
        "toggle_sub",
        "screenshot",
        "speed_down",
        "speed_up",
        "speed_reset",
        "frame_back",
        "frame_fwd",
        "loop_a",
        "loop_b",
        "loop_clear",
    ]
}

pub fn format_key_name(key: &str) -> &str {
    match key {
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "OpenBracket" => "[",
        "CloseBracket" => "]",
        "Backspace" => "Bksp",
        "Comma" => ",",
        "Period" => ".",
        "Backslash" => "\\",
        other => other,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShaderOpts {
    pub adaptive_sharpen: f32,
    pub anime4k_push: f32,
    pub anime4k_thin: f32,
    pub cas: f32,
    pub clarity: f32,
    pub vibrance: f32,
    pub anime_edge: f32,
    pub cinema_tone: f32,
    pub night_clarity: f32,
}

impl Default for ShaderOpts {
    fn default() -> Self {
        Self {
            adaptive_sharpen: 1.0,
            anime4k_push: 0.55,
            anime4k_thin: 0.35,
            cas: 1.0,
            clarity: 1.0,
            vibrance: 1.0,
            anime_edge: 1.0,
            cinema_tone: 1.0,
            night_clarity: 1.0,
        }
    }
}

impl ShaderOpts {
    pub fn build_opts_string(&self) -> String {
        format!(
            "lum_adap_str={:.2},lum_a4k_push={:.2},lum_a4k_thin={:.2},lum_cas_str={:.2},lum_clarity_str={:.2},lum_vibrance_str={:.2},lum_anime_str={:.2},lum_cinema_str={:.2},lum_night_str={:.2}",
            self.adaptive_sharpen,
            self.anime4k_push,
            self.anime4k_thin,
            self.cas,
            self.clarity,
            self.vibrance,
            self.anime_edge,
            self.cinema_tone,
            self.night_clarity,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoConfig {
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
    pub hue: i32,
    pub sharpen: f32,
    pub deband: bool,
    pub deband_iterations: u32,
    pub deband_threshold: f32,
    pub deband_range: f32,
    pub deband_grain: f32,
    pub denoise: f32,
    pub deinterlace: String, // "no", "auto", "yes"
    pub aspect: String,      // "-1" (auto), "16:9", "4:3", "21:9", "16:10", "1:1", "2.35:1"
    pub rotate: i32,         // 0, 90, 180, 270
    pub flip_h: bool,
    pub flip_v: bool,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub hwdec: String,        // "auto-copy-safe", "nvdec-copy", "d3d11va-copy", "cuda-copy", "no"
    pub scale: String,        // "ewa_lanczossharp", "spline36", "bicubic", "bilinear", "mitchell"
    pub tone_mapping: String, // "auto", "bt.2390", "spline", "hable", "reinhard", "mobius", "clip"
    pub target_peak: u32,     // 0 = auto, or nits (100..1000)
    pub active_shaders: Vec<String>,
    pub custom_shaders: Vec<String>,
    pub shader_opts: ShaderOpts,
    pub preset_name: String,
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 0,
            saturation: 0,
            gamma: 0,
            hue: 0,
            sharpen: 0.0,
            deband: false,
            deband_iterations: 2,
            deband_threshold: 48.0,
            deband_range: 16.0,
            deband_grain: 24.0,
            denoise: 0.0,
            deinterlace: "no".to_string(),
            aspect: "-1".to_string(),
            rotate: 0,
            flip_h: false,
            flip_v: false,
            zoom: 0.0,
            pan_x: 0.0,
            pan_y: 0.0,
            hwdec: "auto-copy-safe".to_string(),
            scale: "spline36".to_string(),
            tone_mapping: "auto".to_string(),
            target_peak: 0,
            active_shaders: Vec::new(),
            custom_shaders: Vec::new(),
            shader_opts: ShaderOpts::default(),
            preset_name: "默认".to_string(),
        }
    }
}

impl VideoConfig {
    pub fn reset_color(&mut self) {
        self.brightness = 0;
        self.contrast = 0;
        self.saturation = 0;
        self.gamma = 0;
        self.hue = 0;
        self.sharpen = 0.0;
        self.preset_name = "默认".to_string();
    }

    pub fn reset_transform(&mut self) {
        self.aspect = "-1".to_string();
        self.rotate = 0;
        self.flip_h = false;
        self.flip_v = false;
        self.zoom = 0.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn apply_preset(&mut self, name: &str) {
        self.preset_name = name.to_string();
        match name {
            "电影" => {
                self.brightness = -2;
                self.contrast = 8;
                self.saturation = 4;
                self.gamma = 2;
                self.hue = 0;
                self.sharpen = 0.1;
                self.deband = true;
            }
            "动漫" => {
                self.brightness = 0;
                self.contrast = 5;
                self.saturation = 12;
                self.gamma = 0;
                self.hue = 0;
                self.sharpen = 0.35;
                self.deband = true;
            }
            "鲜艳" => {
                self.brightness = 2;
                self.contrast = 10;
                self.saturation = 22;
                self.gamma = 3;
                self.hue = 0;
                self.sharpen = 0.2;
                self.deband = false;
            }
            "夜间" => {
                self.brightness = -8;
                self.contrast = -5;
                self.saturation = -8;
                self.gamma = 8;
                self.hue = 0;
                self.sharpen = 0.0;
                self.deband = true;
            }
            _ => {
                self.reset_color();
                self.deband = false;
                self.denoise = 0.0;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub volume: f64,
    pub muted: bool,
    pub delay: f64,
    pub eq_enabled: bool,
    pub eq_bands: [f32; 10],
    pub eq_preset: String,
    pub pitch_correction: bool,
    pub normalize: bool,
    pub channels: String, // "auto-safe", "stereo", "mono", "5.1", "7.1"
    pub device: String,   // "auto" or device name
    pub dual_mix_enabled: bool,
    pub primary_track_vol: f32,   // 0.0..=1.5
    pub secondary_track_vol: f32, // 0.0..=1.5
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            volume: 100.0,
            muted: false,
            delay: 0.0,
            eq_enabled: false,
            eq_bands: [0.0; 10],
            eq_preset: "平坦".to_string(),
            pitch_correction: true,
            normalize: false,
            channels: "auto-safe".to_string(),
            device: "auto".to_string(),
            dual_mix_enabled: false,
            primary_track_vol: 1.0,
            secondary_track_vol: 0.8,
        }
    }
}

impl AudioConfig {
    pub fn apply_eq_preset(&mut self, name: &str) {
        self.eq_preset = name.to_string();
        self.eq_bands = match name {
            "重低音" => [6.0, 5.0, 3.5, 1.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5],
            "人声" => [-2.0, -1.5, -1.0, 1.0, 3.5, 4.5, 3.5, 1.5, 0.0, -1.0],
            "影院" => [4.5, 3.5, 1.5, 0.0, -0.5, 0.5, 2.0, 3.0, 3.5, 2.5],
            "清亮" => [-1.0, -1.0, 0.0, 0.5, 1.0, 2.0, 3.5, 4.5, 5.0, 5.5],
            "深夜" => [-3.5, -2.0, 0.0, 1.5, 2.5, 2.5, 1.5, -1.0, -2.5, -3.5],
            "电子" => [5.0, 4.0, 2.0, 0.0, -1.5, 1.0, 0.5, 2.5, 4.0, 5.0],
            "原声" => [2.5, 2.0, 1.0, 0.0, 1.0, 1.5, 2.5, 2.5, 2.0, 1.0],
            _ => [0.0; 10],
        };
    }

    /// Builds a valid FFmpeg lavfi filter expression for the 10-band graphic equalizer.
    pub fn build_af_string(&self) -> String {
        let mut filters = Vec::new();
        if self.eq_enabled {
            let mut eq_parts = Vec::new();
            for (idx, &gain) in self.eq_bands.iter().enumerate() {
                if gain.is_finite() && gain.abs() >= 0.1 {
                    eq_parts.push(format!(
                        "equalizer=f={}:width_type=o:width=1.0:g={:.1}",
                        EQ_BAND_HZ[idx], gain
                    ));
                }
            }
            if !eq_parts.is_empty() {
                filters.push(format!("lavfi=[{}]", eq_parts.join(",")));
            }
        }
        if self.normalize {
            filters.push("lavfi=[dynaudnorm=f=150:g=15:m=10]".to_string());
        }
        filters.join(",")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleConfig {
    pub visible: bool,
    pub secondary_visible: bool,
    pub delay: f64,
    pub secondary_delay: f64,
    pub scale: f64,
    pub pos: i32,
    pub secondary_pos: i32,
    pub margin_x: i32,
    pub margin_y: i32,
    pub font: String,
    pub font_size: u32,
    pub bold: bool,
    pub italic: bool,
    pub color: [u8; 4],        // RGBA
    pub border_color: [u8; 4], // RGBA
    pub border_size: f32,
    pub shadow_color: [u8; 4], // RGBA
    pub shadow_offset: f32,
    pub back_color: [u8; 4],   // RGBA
    pub style_preset: String,
    pub ass_override: String,  // "no", "yes", "force", "scale", "strip"
    pub auto_load: String,     // "fuzzy", "exact", "all", "no"
    pub codepage: String,      // "auto", "utf-8", "gb18030", "big5", "shift_jis", "euc-kr", "cp1252"
    pub blur: f32,
    pub speed: f64,
    pub fix_timing: bool,
    pub scale_by_window: bool,
    pub use_margins: bool,
    pub auto_transcode_encoding: bool,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self {
            visible: true,
            secondary_visible: true,
            delay: 0.0,
            secondary_delay: 0.0,
            scale: 1.0,
            pos: 94,
            secondary_pos: 10,
            margin_x: 32,
            margin_y: 26,
            font: "Microsoft YaHei UI".to_string(),
            font_size: 38,
            bold: false,
            italic: false,
            color: [248, 248, 244, 255],
            border_color: [0, 0, 0, 230],
            border_size: 1.8,
            shadow_color: [0, 0, 0, 140],
            shadow_offset: 1.0,
            back_color: [0, 0, 0, 0],
            style_preset: "标准".to_string(),
            ass_override: "no".to_string(),
            auto_load: "fuzzy".to_string(),
            codepage: "auto".to_string(),
            blur: 0.0,
            speed: 1.0,
            fix_timing: false,
            scale_by_window: true,
            use_margins: true,
            auto_transcode_encoding: true,
        }
    }
}

impl SubtitleConfig {
    pub fn apply_style_preset(&mut self, name: &str) {
        self.style_preset = name.to_string();
        match name {
            "清晰描边" => {
                self.color = [255, 255, 255, 255];
                self.border_color = [0, 0, 0, 255];
                self.border_size = 3.2;
                self.shadow_color = [0, 0, 0, 200];
                self.shadow_offset = 1.5;
                self.back_color = [0, 0, 0, 0];
                self.bold = true;
            }
            "影院底框" => {
                self.color = [246, 244, 238, 255];
                self.border_color = [0, 0, 0, 0];
                self.border_size = 0.0;
                self.shadow_color = [0, 0, 0, 0];
                self.shadow_offset = 0.0;
                self.back_color = [8, 10, 14, 215];
                self.bold = false;
            }
            "胶片明黄" => {
                self.color = [248, 210, 76, 255];
                self.border_color = [0, 0, 0, 255];
                self.border_size = 2.4;
                self.shadow_color = [0, 0, 0, 185];
                self.shadow_offset = 1.2;
                self.back_color = [0, 0, 0, 0];
                self.bold = true;
            }
            "柔和极简" => {
                self.color = [234, 238, 242, 235];
                self.border_color = [0, 0, 0, 0];
                self.border_size = 0.0;
                self.shadow_color = [0, 0, 0, 195];
                self.shadow_offset = 2.0;
                self.back_color = [0, 0, 0, 0];
                self.bold = false;
            }
            _ => {
                // 标准
                self.color = [248, 248, 244, 255];
                self.border_color = [0, 0, 0, 230];
                self.border_size = 1.8;
                self.shadow_color = [0, 0, 0, 140];
                self.shadow_offset = 1.0;
                self.back_color = [0, 0, 0, 0];
                self.bold = false;
            }
        }
    }
}

pub fn rgba_to_mpv_hex(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c[3], c[0], c[1], c[2])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    Off,
    One,
    All,
    Shuffle,
}

impl Default for RepeatMode {
    fn default() -> Self {
        Self::Off
    }
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Shuffle,
            Self::Shuffle => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Self::Off => tr("顺序播完停止", "Stop at End"),
            Self::One => tr("单曲循环", "Repeat One"),
            Self::All => tr("列表循环", "Repeat All"),
            Self::Shuffle => tr("随机播放", "Shuffle"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    pub speed: f64,
    pub repeat_mode: RepeatMode,
    pub seek_short: f64,
    pub seek_medium: f64,
    pub seek_long: f64,
    pub wheel_volume_step: f64,
    pub pause_on_minimize: bool,
    pub auto_hide_secs: f32,
    pub resume_enabled: bool,
    pub screenshot_dir: String,
    pub screenshot_format: String, // "png", "jpg", "webp"
    pub screenshot_subtitles: bool,
    pub remember_playlist: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            repeat_mode: RepeatMode::Off,
            seek_short: 5.0,
            seek_medium: 30.0,
            seek_long: 60.0,
            wheel_volume_step: 5.0,
            pause_on_minimize: false,
            auto_hide_secs: 2.5,
            resume_enabled: true,
            screenshot_dir: String::new(),
            screenshot_format: "png".to_string(),
            screenshot_subtitles: true,
            remember_playlist: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InterpMode {
    Off,
    SmoothMotion,
}

impl<'de> Deserialize<'de> for InterpMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer).unwrap_or_default();
        Ok(match s.as_str() {
            "SmoothMotion" => Self::SmoothMotion,
            // Legacy "VapourSynthRife" or unknown values fall back cleanly to Off.
            _ => Self::Off,
        })
    }
}

impl Default for InterpMode {
    fn default() -> Self {
        Self::Off
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiInterpConfig {
    pub use_native_d3d11: bool,
    pub rtx_vsr_enabled: bool,
    pub rtx_vsr_auto: bool,
    pub rtx_vsr_scale: f32,
    pub rtx_hdr_enabled: bool,
    pub mode: InterpMode,
    pub tscale: String, // "oversample", "mitchell", "catmull_rom", "robidoux", "linear", "sphinx"
    pub interpolation_threshold: f64,
}

impl Default for AiInterpConfig {
    fn default() -> Self {
        Self {
            use_native_d3d11: true,
            rtx_vsr_enabled: true,
            rtx_vsr_auto: true,
            rtx_vsr_scale: 2.0,
            rtx_hdr_enabled: false,
            mode: InterpMode::Off,
            tscale: "oversample".to_string(),
            interpolation_threshold: 0.01,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InspectorTab {
    Video,
    Audio,
    Subtitle,
    AiInterp,
    Playlist,
    Settings,
}

impl Default for InspectorTab {
    fn default() -> Self {
        Self::Video
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Dark,
    Light,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Dark
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FullscreenBarMode {
    AutoHide,
    Docked,
    Manual,
}

impl Default for FullscreenBarMode {
    fn default() -> Self {
        Self::AutoHide
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub panel_open: bool,
    pub active_tab: InspectorTab,
    pub show_stats: bool,
    pub always_on_top: bool,
    pub show_advanced_video: bool,
    pub show_advanced_audio: bool,
    pub show_advanced_sub: bool,
    pub show_advanced_ai: bool,
    pub theme_mode: ThemeMode,
    pub fullscreen_bar_mode: FullscreenBarMode,
    #[serde(default)]
    pub language: crate::i18n::UiLanguage,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            panel_open: false,
            active_tab: InspectorTab::Video,
            show_stats: false,
            always_on_top: false,
            show_advanced_video: false,
            show_advanced_audio: false,
            show_advanced_sub: false,
            show_advanced_ai: false,
            theme_mode: ThemeMode::Dark,
            fullscreen_bar_mode: FullscreenBarMode::AutoHide,
            language: crate::i18n::UiLanguage::System,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: String,
    pub title: String,
    pub position: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub time: f64,
    pub label: String,
}

pub fn app_base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(
        ".kinolux_write_probe_{}_{}",
        std::process::id(),
        now_nanos()
    ));
    let created = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);
    match created {
        Ok(mut f) => {
            let ok = f.write_all(b"ok").is_ok();
            drop(f);
            let _ = fs::remove_file(&probe);
            ok
        }
        Err(_) => false,
    }
}

pub fn config_dir() -> PathBuf {
    static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();
    CONFIG_DIR
        .get_or_init(|| {
            // Prefer portable config folder next to the executable only if actually writable.
            let portable = app_base_dir().join("config");
            if is_dir_writable(&portable) {
                return portable;
            }
            if let Some(dirs) = directories::ProjectDirs::from("dev", "kinolux", "KinoluxPlayer") {
                let p = dirs.config_dir().to_path_buf();
                let _ = fs::create_dir_all(&p);
                return p;
            }
            let fallback = PathBuf::from("config");
            let _ = fs::create_dir_all(&fallback);
            fallback
        })
        .clone()
}

pub fn config_file_path() -> PathBuf {
    config_dir().join("kinolux.json")
}

pub fn subtitle_cache_dir() -> PathBuf {
    let dir = config_dir().join("sub_cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn thumbs_cache_dir() -> PathBuf {
    let dir = config_dir().join("thumbs");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Updates a cache file's modification timestamp to approximate LRU retention in `prune_cache_dir`.
pub fn touch_cache_file(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Removes oldest cached files when a cache directory exceeds `max_bytes`.
pub fn prune_cache_dir(dir: &Path, max_bytes: u64) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in read_dir.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((p, len, mtime));
            }
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|f| f.2);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

pub fn runtime_dir() -> PathBuf {
    let exe_dir = app_base_dir();
    let base_candidates = [exe_dir.join("runtime"), exe_dir.clone()];
    for c in base_candidates {
        if c.join("libmpv-2.dll").exists() || c.join("shaders").is_dir() {
            return c;
        }
    }
    #[cfg(debug_assertions)]
    {
        let cwd_runtime = PathBuf::from("runtime");
        if cwd_runtime.join("libmpv-2.dll").exists() || cwd_runtime.join("shaders").is_dir() {
            return cwd_runtime;
        }
    }
    exe_dir.join("runtime")
}

pub fn shaders_dir() -> PathBuf {
    let exe_dir = app_base_dir();
    let base_candidates = [exe_dir.join("shaders"), exe_dir.join("runtime").join("shaders")];
    for c in base_candidates {
        if c.is_dir() {
            return c;
        }
    }
    #[cfg(debug_assertions)]
    {
        let cwd_shaders = PathBuf::from("runtime/shaders");
        if cwd_shaders.is_dir() {
            return cwd_shaders;
        }
    }
    exe_dir.join("runtime").join("shaders")
}

pub fn discover_builtin_shaders() -> Vec<(String, PathBuf)> {
    let dir = shaders_dir();
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read_dir.flatten() {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "glsl" | "hook") {
            let label = match p.file_stem().and_then(|s| s.to_str()).unwrap_or("") {
                "kinolux_adaptive_sharpen" => "Adaptive Sharpen 自适应锐化（电影/剧集推荐）".to_string(),
                "kinolux_anime4k" => "Anime4K 线稿超清（双遍动画修复增强）".to_string(),
                "kinolux_cas" => "CAS 对比度自适应锐化".to_string(),
                "kinolux_clarity" => "细节通透增强".to_string(),
                "kinolux_vibrance" => "鲜活自然色彩".to_string(),
                "kinolux_anime_edge" => "动漫轮廓清晰增强".to_string(),
                "kinolux_cinema_tone" => "胶片暖调电影感曲线".to_string(),
                "kinolux_night_clarity" => "暗部提亮夜间观影".to_string(),
                other => other.to_string(),
            };
            out.push((label, p));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn backup_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("kinolux.json");
    path.with_file_name(format!("{name}.bak"))
}

fn corrupt_backup_path_for(path: &Path, unix_ts: u64) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("kinolux.json");
    path.with_file_name(format!("{name}.corrupt.{unix_ts}"))
}

fn try_load_backup(bak_path: &Path) -> Option<AppConfig> {
    let text = fs::read_to_string(bak_path).ok()?;
    serde_json::from_str::<AppConfig>(&text).ok()
}

pub fn load_config() -> AppConfig {
    let path = config_file_path();
    load_config_from(&path)
}

pub fn load_config_from(path: &Path) -> AppConfig {
    let mut cfg = match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<AppConfig>(&text) {
            Ok(parsed) => parsed,
            Err(err) => {
                let ts = now_unix_secs();
                let corrupt_path = corrupt_backup_path_for(path, ts);
                let _ = fs::copy(path, &corrupt_path);
                log::error!(
                    "配置文件解析失败 ({}): {err}，已另存损坏副本至 {}",
                    path.display(),
                    corrupt_path.display()
                );
                let bak = backup_path_for(path);
                if let Some(recovered) = try_load_backup(&bak) {
                    let msg = format!(
                        "配置文件损坏，已从备份 {} 恢复（损坏文件已保存为 {}）",
                        bak.file_name().and_then(|s| s.to_str()).unwrap_or("kinolux.json.bak"),
                        corrupt_path.file_name().and_then(|s| s.to_str()).unwrap_or("corrupt")
                    );
                    log::warn!("{msg}");
                    set_last_load_warning(msg);
                    recovered
                } else {
                    let msg = format!(
                        "配置文件损坏且无可用备份，已恢复默认设置（损坏文件已保存为 {}）",
                        corrupt_path.file_name().and_then(|s| s.to_str()).unwrap_or("corrupt")
                    );
                    log::warn!("{msg}");
                    set_last_load_warning(msg);
                    AppConfig::default()
                }
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => AppConfig::default(),
        Err(err) => {
            log::error!("读取配置文件失败 ({}): {err}", path.display());
            let bak = backup_path_for(path);
            if let Some(recovered) = try_load_backup(&bak) {
                let msg = format!("读取配置文件失败 ({err})，已从备份恢复");
                log::warn!("{msg}");
                set_last_load_warning(msg);
                recovered
            } else {
                let msg = format!("读取配置文件失败 ({err})，已使用默认设置");
                set_last_load_warning(msg);
                AppConfig::default()
            }
        }
    };
    migrate_config(&mut cfg);
    cfg.sanitize();
    cfg.prune_history(MAX_RECENT_ON_LOAD, MAX_RESUME_ON_LOAD);
    cfg
}

pub fn save_config(cfg: &AppConfig) {
    let path = config_file_path();
    if let Err(err) = save_config_to(cfg, &path) {
        log::warn!("保存配置失败: {err}");
    }
}

struct AsyncSaveState {
    pending: Option<(u64, AppConfig)>,
    next_gen: u64,
    done_gen: u64,
}

struct AsyncSaveWorker {
    state: Mutex<AsyncSaveState>,
    cv_work: Condvar,
    cv_done: Condvar,
}

fn save_worker() -> &'static AsyncSaveWorker {
    static WORKER: OnceLock<AsyncSaveWorker> = OnceLock::new();
    static START_THREAD: std::sync::Once = std::sync::Once::new();
    let worker_ref = WORKER.get_or_init(|| AsyncSaveWorker {
        state: Mutex::new(AsyncSaveState {
            pending: None,
            next_gen: 0,
            done_gen: 0,
        }),
        cv_work: Condvar::new(),
        cv_done: Condvar::new(),
    });
    START_THREAD.call_once(|| {
        std::thread::Builder::new()
            .name("kinolux-cfg-save".to_string())
            .spawn(move || loop {
                let (gen, cfg) = {
                    let mut st = worker_ref.state.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(item) = st.pending.take() {
                            break item;
                        }
                        st = worker_ref.cv_work.wait(st).unwrap_or_else(|e| e.into_inner());
                    }
                };
                save_config(&cfg);
                let mut st = worker_ref.state.lock().unwrap_or_else(|e| e.into_inner());
                if gen > st.done_gen {
                    st.done_gen = gen;
                }
                worker_ref.cv_done.notify_all();
            })
            .ok();
    });
    worker_ref
}

/// Clones `cfg` and persists it asynchronously on a dedicated serialized background thread.
pub fn save_config_async(cfg: &AppConfig) {
    let w = save_worker();
    let mut st = w.state.lock().unwrap_or_else(|e| e.into_inner());
    st.next_gen = st.next_gen.wrapping_add(1);
    let gen = st.next_gen;
    st.pending = Some((gen, cfg.clone()));
    w.cv_work.notify_one();
}

/// Blocks until all previously queued `save_config_async` writes finish (with a short safety timeout).
pub fn flush_config_saves() {
    let w = save_worker();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut st = w.state.lock().unwrap_or_else(|e| e.into_inner());
    let target = st.next_gen;
    while st.done_gen < target {
        let now = Instant::now();
        if now >= deadline {
            log::warn!("等待异步配置保存超时 (done={}, target={target})", st.done_gen);
            break;
        }
        let (guard, _) = w
            .cv_done
            .wait_timeout(st, deadline - now)
            .unwrap_or_else(|e| e.into_inner());
        st = guard;
    }
}

pub fn save_config_to(cfg: &AppConfig, path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut clean = cfg.clone();
    migrate_config(&mut clean);
    clean.sanitize();

    let json = serde_json::to_string_pretty(&clean)?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("kinolux.json");
    let tmp = path.with_file_name(format!("{name}.tmp.{}.{}", std::process::id(), now_nanos()));

    {
        let mut f = File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
    }

    // Preserve previous valid file as `.bak` before replacing.
    if path.exists() {
        let bak = backup_path_for(path);
        let bak_tmp = path.with_file_name(format!(
            "{name}.bak.tmp.{}.{}",
            std::process::id(),
            now_nanos()
        ));
        if fs::copy(path, &bak_tmp).is_ok() {
            if let Err(err) = fs::rename(&bak_tmp, &bak) {
                let _ = fs::remove_file(&bak_tmp);
                log::debug!("更新配置备份失败: {err}");
            }
        } else {
            let _ = fs::remove_file(&bak_tmp);
        }
    }

    let mut last_err = None;
    for attempt in 0..3 {
        match fs::rename(&tmp, path) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(err) => {
                last_err = Some(err);
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(25 * (1 << attempt)));
                }
            }
        }
    }
    if let Some(err) = last_err {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_filter_builds_valid_lavfi() {
        let mut a = AudioConfig::default();
        assert!(a.build_af_string().is_empty());
        a.eq_enabled = true;
        a.apply_eq_preset("重低音");
        let af = a.build_af_string();
        assert!(af.starts_with("lavfi=[equalizer="));
        assert!(af.contains("f=31.25"));
    }

    #[test]
    fn rgba_hex_matches_mpv_argb_order() {
        assert_eq!(rgba_to_mpv_hex([0x11, 0x22, 0x33, 0xAA]), "#AA112233");
    }

    #[test]
    fn config_roundtrip_atomic() {
        let dir = std::env::temp_dir().join("kinolux_cfg_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let p = dir.join("cfg.json");
        let mut cfg = AppConfig::default();
        cfg.video.apply_preset("电影");
        cfg.audio.volume = 135.0;
        save_config_to(&cfg, &p).expect("save config");
        let loaded = load_config_from(&p);
        assert_eq!(loaded.video.contrast, 8);
        assert_eq!(loaded.audio.volume, 135.0);
        assert_eq!(loaded.video.preset_name, "电影");
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_config_backs_up_and_recovers_from_bak() {
        let dir = std::env::temp_dir().join(format!("kinolux_cfg_corrupt_{}", now_nanos()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let p = dir.join("kinolux.json");

        let mut cfg = AppConfig::default();
        cfg.audio.volume = 77.0;
        save_config_to(&cfg, &p).expect("initial save");
        cfg.audio.volume = 88.0;
        save_config_to(&cfg, &p).expect("second save creates .bak");

        fs::write(&p, "{ broken json !!!").expect("write corrupt json");
        let recovered = load_config_from(&p);
        assert_eq!(recovered.audio.volume, 77.0);
        assert!(take_last_load_warning().is_some());

        let has_corrupt = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("kinolux.json.corrupt.")
            });
        assert!(has_corrupt);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_guards_nan_and_bounds() {
        let mut cfg = AppConfig::default();
        cfg.audio.volume = f64::NAN;
        cfg.audio.eq_bands[0] = f32::INFINITY;
        cfg.audio.eq_bands[1] = -99.0;
        cfg.audio.eq_enabled = true;
        cfg.playback.speed = 99.0;
        cfg.playback.seek_short = -5.0;
        cfg.subtitle.font_size = 2;
        cfg.video.rotate = -90;
        cfg.ai_interp.interpolation_threshold = 5.0;

        cfg.sanitize();
        assert_eq!(cfg.audio.volume, 100.0);
        assert_eq!(cfg.audio.eq_bands[0], 0.0);
        assert_eq!(cfg.audio.eq_bands[1], -24.0);
        assert_eq!(cfg.playback.speed, 8.0);
        assert_eq!(cfg.playback.seek_short, 0.5);
        assert_eq!(cfg.subtitle.font_size, 8);
        assert_eq!(cfg.video.rotate, 270);
        assert_eq!(cfg.ai_interp.interpolation_threshold, 0.2);

        // build_af_string also ignores NaN directly
        let mut a = AudioConfig::default();
        a.eq_enabled = true;
        a.eq_bands[0] = f32::NAN;
        assert!(a.build_af_string().is_empty());
    }

    #[test]
    fn migrate_merges_missing_shortcuts() {
        let mut cfg = AppConfig::default();
        cfg.schema_version = 0;
        cfg.shortcuts.remove("toggle_library");
        cfg.shortcuts.insert("play_pause".to_string(), "P".to_string());
        migrate_config(&mut cfg);
        assert_eq!(cfg.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            cfg.shortcuts.get("toggle_library").map(String::as_str),
            Some("G")
        );
        assert_eq!(
            cfg.shortcuts.get("play_pause").map(String::as_str),
            Some("P")
        );
    }

    #[test]
    fn normalize_path_key_handles_unc_and_prefix() {
        #[cfg(windows)]
        {
            assert_eq!(
                normalize_path_key(r"\\?\UNC\Server\Share\Movies\Demo.mkv"),
                r"\\server\share\movies\demo.mkv"
            );
            assert_eq!(
                normalize_path_key(r"\\?\E:/Videos/Test.mp4"),
                r"e:\videos\test.mp4"
            );
        }
        assert_eq!(
            normalize_path_key("https://example.com/Path.m3u8"),
            "https://example.com/Path.m3u8"
        );
    }
}
