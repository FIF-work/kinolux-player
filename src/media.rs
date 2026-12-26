//! Media format classification, subtitle encoding detection, formatting, and M3U playlists.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mp4v", "m4v", "fmp4", "m4s", "mpg4", "mkv", "avi", "mov", "qt", "wmv", "flv", "webm",
    "mpg", "mpeg", "mpe", "ts", "m2ts", "m2t", "mts", "vob", "evo", "ogv", "3gp", "3g2", "rm",
    "rmvb", "asf", "f4v", "mxf", "dv", "y4m", "nut", "wtv", "dvr-ms", "hevc", "h264", "h265",
    "264", "265", "av1", "ivf", "bik", "roq", "smk", "divx", "xvid", "trp", "tp", "nsv", "ogm",
    "swf", "m2v",
];

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "aac", "ogg", "opus", "m4a", "wma", "ape", "alac", "ac3", "eac3",
    "dts", "mka", "wv", "tta", "dsf", "dff", "aiff", "aif", "mpc", "amr", "mp2", "oga", "spx",
    "caf", "thd", "mlp",
];

pub const SUBTITLE_EXTENSIONS: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "webvtt", "sup", "sub", "idx", "smi", "sami", "lrc", "ttml",
    "dfxp", "mpl2", "scc", "stl", "rt", "jss", "pjs", "ssf", "sbv", "usf",
];

pub const PLAYLIST_EXTENSIONS: &[&str] = &["m3u", "m3u8", "pls", "xspf"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Subtitle,
    Playlist,
    Unknown,
}

pub fn classify_path(path: &Path) -> MediaKind {
    let ext = match path.extension().and_then(|s| s.to_str()) {
        Some(e) => e.to_ascii_lowercase(),
        None => return MediaKind::Unknown,
    };
    if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        MediaKind::Video
    } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        MediaKind::Audio
    } else if SUBTITLE_EXTENSIONS.contains(&ext.as_str()) {
        MediaKind::Subtitle
    } else if PLAYLIST_EXTENSIONS.contains(&ext.as_str()) {
        MediaKind::Playlist
    } else {
        MediaKind::Unknown
    }
}

pub fn is_playable_media(path: &Path) -> bool {
    matches!(classify_path(path), MediaKind::Video | MediaKind::Audio)
}

/// Checks file extension first, then peeks at the leading bytes for known container signatures
/// (MP4/MOV `ftyp`/`moov`/`mdat`/`free`, MKV/WebM EBML, AVI RIFF, FLV, MPEG-TS/M2TS, OGG, FLAC, ASF/WMV, RMVB)
/// so misnamed/extensionless media is recognized while empty/code/text files are skipped.
pub fn is_playable_media_deep(path: &Path) -> bool {
    let ext_low = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());

    // Skip empty files and non-files early.
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }

    // `.ts` can be either TypeScript source or MPEG-TS video; verify sync bytes instead of trusting extension blindly.
    if ext_low.as_deref() == Some("ts") {
        return has_mpeg_ts_magic(path);
    }

    if is_playable_media(path) {
        return true;
    }
    if matches!(
        classify_path(path),
        MediaKind::Subtitle | MediaKind::Playlist
    ) {
        return false;
    }
    // Skip non-media source/text/image/archive/temp files by quick extension guard.
    if let Some(ref low) = ext_low {
        if matches!(
            low.as_str(),
            "txt"
                | "nfo"
                | "md"
                | "markdown"
                | "json"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "ini"
                | "cfg"
                | "conf"
                | "log"
                | "rs"
                | "py"
                | "js"
                | "jsx"
                | "mjs"
                | "cjs"
                | "tsx"
                | "go"
                | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "java"
                | "cs"
                | "html"
                | "htm"
                | "css"
                | "scss"
                | "svg"
                | "sql"
                | "sh"
                | "bat"
                | "ps1"
                | "cue"
                | "bak"
                | "tmp"
                | "temp"
                | "part"
                | "crdownload"
                | "download"
                | "url"
                | "lnk"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "bmp"
                | "gif"
                | "ico"
                | "tiff"
                | "exe"
                | "dll"
                | "so"
                | "dylib"
                | "pdb"
                | "lib"
                | "zip"
                | "rar"
                | "7z"
                | "tar"
                | "gz"
                | "bz2"
                | "xz"
                | "pdf"
                | "doc"
                | "docx"
                | "xls"
                | "xlsx"
                | "ppt"
                | "pptx"
                | "csv"
        ) {
            return false;
        }
    }

    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 400];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    if n < 4 {
        return false;
    }
    let file_len = meta.len();

    // MP4 / MOV / M4V / 3GP ISOBMFF boxes
    if n >= 8 {
        let box_type = &buf[4..8];
        if box_type == b"ftyp" || box_type == b"moov" || box_type == b"mdat" {
            return true;
        }
        if box_type == b"free" {
            let box_size = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64;
            if box_size >= 8 && box_size <= file_len {
                return true;
            }
        }
    }
    // MKV / WebM EBML header
    if n >= 4 && buf[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return true;
    }
    // AVI RIFF header
    if n >= 12 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"AVI " {
        return true;
    }
    // FLV header
    if n >= 4 && &buf[0..3] == b"FLV" && buf[3] == 0x01 {
        return true;
    }
    // OGG container
    if n >= 4 && &buf[0..4] == b"OggS" {
        return true;
    }
    // FLAC audio
    if n >= 4 && &buf[0..4] == b"fLaC" {
        return true;
    }
    // ASF / WMV / WMA GUID
    const ASF_GUID: [u8; 16] = [
        0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE,
        0x6C,
    ];
    if n >= 16 && buf[0..16] == ASF_GUID {
        return true;
    }
    // RM / RMVB header
    if n >= 4 && &buf[0..4] == b".RMF" {
        return true;
    }
    // MPEG-TS (188-byte packet sync 0x47) or M2TS (192-byte packet sync at offset 4)
    check_mpeg_ts_bytes(&buf[..n])
}

fn has_mpeg_ts_magic(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 400];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    check_mpeg_ts_bytes(&buf[..n])
}

fn check_mpeg_ts_bytes(buf: &[u8]) -> bool {
    if buf.len() >= 377 && buf[0] == 0x47 && buf[188] == 0x47 && buf[376] == 0x47 {
        return true;
    }
    if buf.len() >= 189 && buf.len() < 377 && buf[0] == 0x47 && buf[188] == 0x47 {
        return true;
    }
    if buf.len() >= 389 && buf[4] == 0x47 && buf[196] == 0x47 && buf[388] == 0x47 {
        return true;
    }
    false
}

/// Cleans user-pasted paths or URLs (strips surrounding quotes, whitespace, `file://` URLs,
/// and normalizes Windows `\\?\` / `\\?\UNC\` prefixes while keeping long paths intact).
pub fn normalize_media_input(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s = s[1..s.len() - 1].trim().to_string();
    }

    // Handle `file://` URLs (including `file:///`, `file://localhost/`, and `file://server/share/`).
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("file://") {
        let after_scheme = &s[7..];
        let decoded_path = if let Some(rest) = after_scheme
            .strip_prefix("localhost/")
            .or_else(|| after_scheme.strip_prefix("LOCALHOST/"))
        {
            let d = percent_decode_utf8(rest);
            if cfg!(windows) {
                d.replace('/', "\\")
            } else {
                format!("/{d}")
            }
        } else if let Some(rest) = after_scheme.strip_prefix('/') {
            let d = percent_decode_utf8(rest);
            if cfg!(windows) {
                d.replace('/', "\\")
            } else {
                format!("/{d}")
            }
        } else {
            // `file://server/share/path`
            let d = percent_decode_utf8(after_scheme);
            if cfg!(windows) {
                format!(r"\\{}", d.replace('/', "\\"))
            } else {
                format!("/{d}")
            }
        };
        return decoded_path;
    }

    // Handle Windows extended-length prefixes.
    let lower = s.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") || lower.starts_with(r"\\.\unc\") {
        let rest = &s[8..];
        let unc = format!(r"\\{rest}");
        if unc.chars().count() <= 240 {
            return unc;
        }
        return format!(r"\\?\UNC\{rest}");
    }
    if lower.starts_with(r"\\?\") {
        let rest = &s[4..];
        if rest.chars().count() <= 240 {
            return rest.to_string();
        }
    }
    s
}

/// Segment-tolerant UTF-8 percent decoder: invalid `%` escapes or broken UTF-8 sequences
/// stay intact instead of discarding valid `%XX` escapes elsewhere in the string.
fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut decoded = Vec::new();
            let mut j = i;
            while j + 2 < bytes.len() && bytes[j] == b'%' {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[j + 1]), hex_val(bytes[j + 2])) {
                    decoded.push((hi << 4) | lo);
                    j += 3;
                } else {
                    break;
                }
            }
            if !decoded.is_empty() {
                if let Ok(valid) = std::str::from_utf8(&decoded) {
                    out.push_str(valid);
                    i = j;
                    continue;
                }
                // Fall back by preserving invalid byte escapes verbatim while still decoding ASCII bytes if any.
                let mut k = 0;
                while k < decoded.len() {
                    let b = decoded[k];
                    if b.is_ascii() {
                        out.push(b as char);
                        k += 1;
                    } else {
                        out.push_str(&input[i + k * 3..i + k * 3 + 3]);
                        k += 1;
                    }
                }
                i = j;
                continue;
            }
            out.push('%');
            i += 1;
            continue;
        }
        // Copy next full UTF-8 character.
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Natural, case-insensitive ordering where embedded ASCII digit runs are compared numerically
/// (e.g. `ep2 < ep10`, `电影2 < 电影10`) without risking integer overflow.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut da = String::new();
                    let mut db = String::new();
                    while let Some(&c) = ia.peek() {
                        if c.is_ascii_digit() {
                            da.push(c);
                            ia.next();
                        } else {
                            break;
                        }
                    }
                    while let Some(&c) = ib.peek() {
                        if c.is_ascii_digit() {
                            db.push(c);
                            ib.next();
                        } else {
                            break;
                        }
                    }
                    let ta = da.trim_start_matches('0');
                    let tb = db.trim_start_matches('0');
                    let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    // Preserve total order for strings like "01" vs "1".
                    let len_ord = da.len().cmp(&db.len());
                    if len_ord != Ordering::Equal {
                        return len_ord;
                    }
                } else {
                    ia.next();
                    ib.next();
                    let la = ca.to_lowercase();
                    let lb = cb.to_lowercase();
                    let ord = la.cmp(lb);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
            }
        }
    }
}

/// Produces a cleaner, human-readable display title by trimming website tags & redundant suffixes.
pub fn clean_media_title(raw: &str) -> String {
    let mut s = display_name(raw);
    // Strip trailing file extension safely (UTF-8 aware, zero raw byte subtraction).
    if let Some((stem, ext)) = s.rsplit_once('.') {
        if !stem.is_empty()
            && VIDEO_EXTENSIONS
                .iter()
                .chain(AUDIO_EXTENSIONS.iter())
                .any(|e| ext.eq_ignore_ascii_case(e))
        {
            s = stem.to_string();
        }
    }
    // Strip trailing bracketed website tags like `[最新电影www.xxx.com]`
    loop {
        let trimmed = s.trim_end();
        if let Some(idx) = trimmed.rfind('[') {
            if let Some(inner) = trimmed.get(idx + 1..).and_then(|rest| rest.strip_suffix(']')) {
                if idx > 0 {
                    let tag = inner.to_ascii_lowercase();
                    if tag.contains("www.")
                        || tag.contains(".com")
                        || tag.contains(".net")
                        || tag.contains(".me")
                        || tag.contains(".co")
                        || tag.contains("电影")
                        || tag.contains("影视")
                    {
                        s = trimmed[..idx].to_string();
                        continue;
                    }
                }
            }
        }
        break;
    }
    let out = s.trim().trim_end_matches('.').to_string();
    if out.is_empty() {
        display_name(raw)
    } else {
        out
    }
}

static FFMPEG_CACHE: RwLock<Option<Option<PathBuf>>> = RwLock::new(None);

/// Clears the cached `ffmpeg` location so a newly installed binary can be rediscovered at runtime.
pub fn reset_ffmpeg_cache() {
    if let Ok(mut guard) = FFMPEG_CACHE.write() {
        *guard = None;
    }
}

/// Locates bundled or PATH `ffmpeg` and caches the result.
/// On Windows, uses Win32 `SearchPathW` (UTF-16 native) to avoid `where.exe` CP936 mojibake.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(guard) = FFMPEG_CACHE.read() {
        if let Some(ref cached) = *guard {
            return cached.clone();
        }
    }

    let found = locate_ffmpeg_uncached();
    if let Ok(mut guard) = FFMPEG_CACHE.write() {
        *guard = Some(found.clone());
    }
    found
}

fn locate_ffmpeg_uncached() -> Option<PathBuf> {
    let exe_dir = crate::config::app_base_dir();
    let bin = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let primary = [exe_dir.join(bin), exe_dir.join("runtime").join(bin)];
    for c in primary {
        if c.is_file() {
            return Some(c);
        }
    }

    #[cfg(debug_assertions)]
    {
        let dev_candidates = [
            PathBuf::from("dist").join(bin),
            PathBuf::from("runtime").join(bin),
            PathBuf::from(bin),
        ];
        for c in dev_candidates {
            if c.is_file() {
                return Some(c);
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(p) = search_path_win32(bin) {
            return Some(p);
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                let candidate = dir.join(bin);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn search_path_win32(filename: &str) -> Option<PathBuf> {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    extern "system" {
        fn SearchPathW(
            lp_path: *const u16,
            lp_file_name: *const u16,
            lp_extension: *const u16,
            n_buffer_length: u32,
            lp_buffer: *mut u16,
            lp_file_part: *mut *mut u16,
        ) -> u32;
    }

    let wide_name: Vec<u16> = OsStr::new(filename)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut buf = vec![0u16; 1024];
    let mut len = unsafe {
        SearchPathW(
            std::ptr::null(),
            wide_name.as_ptr(),
            std::ptr::null(),
            buf.len() as u32,
            buf.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if len as usize >= buf.len() {
        buf.resize(len as usize + 1, 0);
        len = unsafe {
            SearchPathW(
                std::ptr::null(),
                wide_name.as_ptr(),
                std::ptr::null(),
                buf.len() as u32,
                buf.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
    }
    if len == 0 || len as usize > buf.len() {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
    path.is_file().then_some(path)
}

/// Formats a file size cleanly for library cards.
pub fn format_file_size(size_mb: f32) -> String {
    if size_mb >= 1024.0 {
        format!("{:.1} GB", size_mb / 1024.0)
    } else if size_mb >= 1.0 {
        format!("{:.0} MB", size_mb)
    } else {
        format!("{:.0} KB", (size_mb * 1024.0).max(1.0))
    }
}

pub fn is_subtitle_file(path: &Path) -> bool {
    matches!(classify_path(path), MediaKind::Subtitle)
}

pub fn is_url(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("rtsp://")
        || lower.starts_with("rtmp://")
        || lower.starts_with("rtmps://")
        || lower.starts_with("mms://")
        || lower.starts_with("udp://")
        || lower.starts_with("tcp://")
        || lower.starts_with("ftp://")
        || lower.starts_with("dav://")
        || lower.starts_with("davs://")
        || lower.starts_with("smb://")
        || lower.starts_with("dvd://")
        || lower.starts_with("bd://")
        || lower.starts_with("bluray://")
}

pub fn display_name(path_or_url: &str) -> String {
    if is_url(path_or_url) {
        let trimmed = path_or_url.split('?').next().unwrap_or(path_or_url);
        trimmed
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or(path_or_url)
            .to_string()
    } else {
        Path::new(path_or_url)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(path_or_url)
            .to_string()
    }
}

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_string();
    }
    let total = seconds.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_time_ms(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00.00".to_string();
    }
    let total_cs = (seconds * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let h = total_s / 3600;
    let m = (total_s % 3600) / 60;
    let s = total_s % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}.{cs:02}")
    } else {
        format!("{m:02}:{s:02}.{cs:02}")
    }
}

pub fn format_bitrate(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "-".to_string();
    }
    if bps >= 1_000_000.0 {
        format!("{:.2} Mbps", bps / 1_000_000.0)
    } else if bps >= 1_000.0 {
        format!("{:.0} kbps", bps / 1_000.0)
    } else {
        format!("{:.0} bps", bps)
    }
}

pub fn subtitle_codec_label(codec: &str) -> &'static str {
    match codec.to_ascii_lowercase().as_str() {
        "subrip" | "srt" => "SRT",
        "ass" => "ASS",
        "ssa" => "SSA",
        "hdmv_pgs_subtitle" | "pgssub" => "PGS 图形",
        "dvd_subtitle" | "dvdsub" => "VobSub 图形",
        "dvb_subtitle" | "dvbsub" => "DVB 图形",
        "dvb_teletext" => "Teletext",
        "mov_text" | "tx3g" => "MOV Text",
        "webvtt" | "vtt" => "WebVTT",
        "ttml" | "dfxp" => "TTML",
        "eia_608" | "cea_608" | "eia_708" | "cea_708" => "CC 隐藏字幕",
        "microdvd" => "MicroDVD",
        "sami" | "smi" => "SAMI",
        "realtext" => "RealText",
        "jacosub" => "JACOsub",
        "mpl2" => "MPL2",
        "subviewer" | "subviewer1" => "SubViewer",
        "xsub" => "XSUB 图形",
        "arib_caption" => "ARIB",
        _ => "未知",
    }
}

pub fn lang_label(lang: &str) -> String {
    match lang.to_ascii_lowercase().as_str() {
        "" | "und" => "未标记".to_string(),
        "zh" | "zho" | "chi" => "中文".to_string(),
        "chs" | "zh-cn" | "zh-hans" => "简体中文".to_string(),
        "cht" | "zh-tw" | "zh-hk" | "zh-hant" => "繁体中文".to_string(),
        "en" | "eng" => "英语".to_string(),
        "ja" | "jpn" => "日语".to_string(),
        "ko" | "kor" => "韩语".to_string(),
        "fr" | "fre" | "fra" => "法语".to_string(),
        "de" | "ger" | "deu" => "德语".to_string(),
        "es" | "spa" => "西班牙语".to_string(),
        "ru" | "rus" => "俄语".to_string(),
        "it" | "ita" => "意大利语".to_string(),
        "pt" | "por" => "葡萄牙语".to_string(),
        "ar" | "ara" => "阿拉伯语".to_string(),
        "yue" => "粤语".to_string(),
        other => other.to_uppercase(),
    }
}

fn system_tld_hint() -> Option<&'static [u8]> {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetACP() -> u32;
        }
        let acp = unsafe { GetACP() };
        match acp {
            936 | 54936 => Some(b"cn"),
            950 => Some(b"tw"),
            932 => Some(b"jp"),
            949 => Some(b"kr"),
            _ => Some(b"cn"),
        }
    }
    #[cfg(not(windows))]
    {
        Some(b"cn")
    }
}

fn resolve_explicit_encoding(codepage: &str) -> Option<&'static encoding_rs::Encoding> {
    let key = codepage.trim().to_ascii_lowercase();
    if key.is_empty() || key == "auto" {
        return None;
    }
    match key.as_str() {
        "utf-8" | "utf8" => Some(encoding_rs::UTF_8),
        "utf-16le" | "utf16le" => Some(encoding_rs::UTF_16LE),
        "utf-16be" | "utf16be" => Some(encoding_rs::UTF_16BE),
        "gb18030" | "gbk" | "gb2312" | "cp936" => Some(encoding_rs::GB18030),
        "big5" | "cp950" => Some(encoding_rs::BIG5),
        "shift_jis" | "shift-jis" | "sjis" | "cp932" => Some(encoding_rs::SHIFT_JIS),
        "euc-kr" | "euckr" | "cp949" | "korean" => Some(encoding_rs::EUC_KR),
        "cp1252" | "windows-1252" | "latin1" => Some(encoding_rs::WINDOWS_1252),
        _ => encoding_rs::Encoding::for_label(key.as_bytes()),
    }
}

/// Heuristically detects BOM-less UTF-16LE / UTF-16BE by checking even/odd NUL byte distribution.
fn detect_bomless_utf16(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let sample_len = bytes.len().min(4096);
    if sample_len < 16 {
        return None;
    }
    let sample = &bytes[..sample_len];
    let mut even_nul = 0usize;
    let mut odd_nul = 0usize;
    let pairs = sample.len() / 2;
    for i in 0..pairs {
        if sample[i * 2] == 0 {
            even_nul += 1;
        }
        if sample[i * 2 + 1] == 0 {
            odd_nul += 1;
        }
    }
    let even_ratio = even_nul as f64 / pairs as f64;
    let odd_ratio = odd_nul as f64 / pairs as f64;
    if odd_ratio >= 0.20 && even_ratio < 0.03 {
        Some(encoding_rs::UTF_16LE)
    } else if even_ratio >= 0.20 && odd_ratio < 0.03 {
        Some(encoding_rs::UTF_16BE)
    } else {
        None
    }
}

fn decode_text_bytes(
    bytes: &[u8],
    explicit_cp: Option<&'static encoding_rs::Encoding>,
) -> (Option<String>, String) {
    // Explicit encoding overrides auto detection.
    if let Some(enc) = explicit_cp {
        if enc == encoding_rs::UTF_8 {
            if let Some(stripped) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
                if std::str::from_utf8(stripped).is_ok() {
                    return (None, "UTF-8".to_string());
                }
            } else if std::str::from_utf8(bytes).is_ok() {
                return (None, "UTF-8".to_string());
            }
        }
        let body = if enc == encoding_rs::UTF_16LE {
            bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes)
        } else if enc == encoding_rs::UTF_16BE {
            bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes)
        } else {
            bytes
        };
        let (cow, actual, _) = enc.decode(body);
        return (Some(cow.into_owned()), actual.name().to_string());
    }

    // Auto mode: verify UTF-8 strictly even after skipping a UTF-8 BOM.
    if let Some(stripped) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if std::str::from_utf8(stripped).is_ok() {
            return (None, "UTF-8".to_string());
        }
    } else if std::str::from_utf8(bytes).is_ok() {
        return (None, "UTF-8".to_string());
    }

    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(rest);
        return (Some(cow.into_owned()), "UTF-16LE".to_string());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(rest);
        return (Some(cow.into_owned()), "UTF-16BE".to_string());
    }
    if let Some(utf16_enc) = detect_bomless_utf16(bytes) {
        let (cow, actual, _) = utf16_enc.decode(bytes);
        return (Some(cow.into_owned()), actual.name().to_string());
    }

    let payload = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(payload, true);
    let encoding = detector.guess(system_tld_hint(), true);
    let (cow, actual, _) = encoding.decode(payload);
    (Some(cow.into_owned()), actual.name().to_string())
}

/// Detects the encoding of a text subtitle file (default `"auto"`) and writes a cached UTF-8 copy
/// when transcoding is needed so libass renders it reliably.
pub fn prepare_external_subtitle(path: &Path, cache_dir: &Path) -> (PathBuf, Option<String>) {
    prepare_external_subtitle_with_codepage(path, cache_dir, "auto")
}

/// Same as `prepare_external_subtitle`, allowing an explicit `codepage` (e.g. `"gb18030"`, `"big5"`,
/// `"shift_jis"`, `"euc-kr"`, `"utf-8"`, `"utf-16le"`, `"utf-16be"`, or `"auto"`).
pub fn prepare_external_subtitle_with_codepage(
    path: &Path,
    cache_dir: &Path,
    codepage: &str,
) -> (PathBuf, Option<String>) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Binary/bitmap subtitle formats must be passed untouched.
    if matches!(ext.as_str(), "sup" | "sub" | "idx") {
        return (path.to_path_buf(), None);
    }

    let Ok(meta) = fs::metadata(path) else {
        return (path.to_path_buf(), None);
    };
    // Skip transcoding very large files (> 16 MB).
    if meta.len() > 16 * 1024 * 1024 {
        return (path.to_path_buf(), None);
    }

    let explicit_enc = resolve_explicit_encoding(codepage);
    let cp_key = codepage.trim().to_ascii_lowercase();
    let cp_label = if cp_key.is_empty() { "auto" } else { cp_key.as_str() };

    let mtime_dur = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    let norm_key = crate::config::normalize_path_key(&path.to_string_lossy());
    let mut hash_input = Vec::with_capacity(norm_key.len() + cp_label.len() + 24);
    hash_input.extend_from_slice(norm_key.as_bytes());
    hash_input.push(0);
    hash_input.extend_from_slice(&meta.len().to_le_bytes());
    hash_input.extend_from_slice(&mtime_dur.as_secs().to_le_bytes());
    hash_input.extend_from_slice(&mtime_dur.subsec_nanos().to_le_bytes());
    hash_input.extend_from_slice(cp_label.as_bytes());
    let hash = fnv1a_64(&hash_input);

    let raw_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let safe_stem: String = raw_stem
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(32)
        .collect();
    let safe_stem = if safe_stem.is_empty() {
        "subtitle".to_string()
    } else {
        safe_stem
    };
    let out_ext = if ext.is_empty() { "srt" } else { &ext };
    let out_path = cache_dir.join(format!("{safe_stem}_{hash:016x}.utf8.{out_ext}"));

    // Reuse valid cached UTF-8 output directly without re-reading or re-transcoding the source file.
    if let Ok(cmeta) = fs::metadata(&out_path) {
        if cmeta.is_file() && cmeta.len() > 0 {
            crate::config::touch_cache_file(&out_path);
            let label = if let Some(enc) = explicit_enc {
                format!("{} → UTF-8", enc.name())
            } else {
                "UTF-8 (缓存)".to_string()
            };
            return (out_path, Some(label));
        }
    }

    let Ok(bytes) = fs::read(path) else {
        return (path.to_path_buf(), None);
    };

    let (maybe_decoded, enc_name) = decode_text_bytes(&bytes, explicit_enc);
    let Some(decoded) = maybe_decoded else {
        return (path.to_path_buf(), Some(enc_name));
    };

    if fs::create_dir_all(cache_dir).is_err() {
        return (path.to_path_buf(), Some(enc_name));
    }

    let tmp_path = cache_dir.join(format!(
        "{safe_stem}_{hash:016x}.tmp.{}.{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(decoded.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp_path, &out_path)
    })();

    if write_res.is_ok() {
        (out_path, Some(format!("{enc_name} → UTF-8")))
    } else {
        let _ = fs::remove_file(&tmp_path);
        (path.to_path_buf(), Some(enc_name))
    }
}

fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Parses an M3U/M3U8 playlist file (supporting UTF-8/UTF-16 BOM, `#EXTINF`, path normalization,
/// and deduplication) into resolved file paths or URLs.
pub fn load_m3u(path: &Path) -> anyhow::Result<Vec<String>> {
    let bytes = fs::read(path)?;
    let content = match decode_text_bytes(&bytes, None).0 {
        Some(decoded) => decoded,
        None => {
            let s = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
            String::from_utf8_lossy(s).into_owned()
        }
    };

    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for line in content.lines() {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let normalized = normalize_media_input(trimmed);
        if normalized.is_empty() {
            continue;
        }
        let resolved_str = if is_url(&normalized) {
            normalized
        } else {
            let candidate = PathBuf::from(&normalized);
            let resolved = if candidate.is_absolute() {
                candidate
            } else {
                base_dir.join(candidate)
            };
            normalize_media_input(&resolved.to_string_lossy())
        };
        let key = crate::config::normalize_path_key(&resolved_str);
        if seen.insert(key) {
            entries.push(resolved_str);
        }
    }
    Ok(entries)
}

/// Atomically writes an M3U8 playlist file with `#EXTINF` display titles.
pub fn save_m3u(path: &Path, entries: &[String]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = String::with_capacity(entries.len() * 96 + 16);
    out.push_str("#EXTM3U\n");
    for entry in entries {
        let title = clean_media_title(entry).replace(['\r', '\n'], " ");
        out.push_str(&format!("#EXTINF:-1,{title}\n"));
        out.push_str(entry);
        out.push('\n');
    }

    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("playlist.m3u8");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_file_name(format!("{name}.tmp.{}.{}", std::process::id(), nanos));
    let res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(out.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if let Err(err) = res {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

fn matches_stem_boundary(fname_lower: &str, stem_lower: &str) -> bool {
    let Some(rest) = fname_lower.strip_prefix(stem_lower) else {
        return false;
    };
    match rest.chars().next() {
        None => true,
        Some('.' | '_' | '-' | ' ' | '[' | '(' | '（' | '【') => true,
        Some(_) => false,
    }
}

fn subtitle_lang_priority(path: &Path) -> u8 {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let tokens: Vec<&str> = name
        .split(|c: char| matches!(c, '.' | '_' | '-' | ' ' | '[' | ']' | '(' | ')' | '（' | '）' | '【' | '】' | '&' | '+'))
        .filter(|s| !s.is_empty())
        .collect();
    let has_tok = |list: &[&str]| list.iter().any(|t| tokens.contains(t));
    let has_sub = |list: &[&str]| list.iter().any(|s| name.contains(s));

    let has_chs = has_tok(&["chs", "sc", "gb", "zh-cn", "zh-hans", "hans"])
        || has_sub(&["zh-cn", "zh-hans", "简体", "简中"]);
    let has_cht = has_tok(&["cht", "tc", "big5", "zh-tw", "zh-hk", "zh-hant", "hant"])
        || has_sub(&["zh-tw", "zh-hk", "zh-hant", "繁体", "繁體", "繁中"]);
    let has_en = has_tok(&["en", "eng", "english"]) || has_sub(&["英文", "英语"]);
    let has_jp = has_tok(&["ja", "jp", "jpn"]) || has_sub(&["日文", "日语", "日本語"]);
    let is_bilingual = has_sub(&["bilingual", "双语", "雙語", "中英", "简英", "繁英", "中日", "简日", "繁日"])
        || ((has_chs || has_cht) && (has_en || has_jp));

    if is_bilingual {
        2
    } else if has_chs {
        0
    } else if has_cht {
        1
    } else if has_tok(&["zh", "zho", "chi", "cn"]) || has_sub(&["中文"]) {
        3
    } else if has_en {
        4
    } else {
        5
    }
}

fn collect_idx_stems_lower(dir: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return set;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let is_idx = p
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| e.eq_ignore_ascii_case("idx"))
            .unwrap_or(false);
        if is_idx {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                set.insert(stem.to_lowercase());
            }
        }
    }
    set
}

/// Returns candidate subtitle files matching a video path in the same directory (and deduplicated
/// `subs/` / `subtitles/` + `Subs/<stem>/` subdirectories), sorted by language priority
/// (简中 > 繁中 > 双语 > 英文 > 其他).
pub fn find_companion_subtitles(video_path: &Path) -> Vec<PathBuf> {
    let Some(dir) = video_path.parent() else {
        return Vec::new();
    };
    let stem_lower = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if stem_lower.is_empty() {
        return Vec::new();
    }

    let raw_dirs = [
        dir.to_path_buf(),
        dir.join("subs"),
        dir.join("Subs"),
        dir.join("subtitles"),
        dir.join("Subtitles"),
    ];

    let mut seen_dirs = HashSet::new();
    let mut search_dirs = Vec::new();
    for d in raw_dirs {
        let key = crate::config::normalize_path_key(&d.to_string_lossy());
        if seen_dirs.insert(key) {
            search_dirs.push(d);
        }
    }

    let single_video_in_dir = fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let p = e.path();
                    p.is_file() && matches!(classify_path(&p), MediaKind::Video)
                })
                .take(2)
                .count()
                == 1
        })
        .unwrap_or(false);
    let looks_like_other_episode = |fname: &str| -> bool {
        let stem = fname.rsplit_once('.').map(|(s, _)| s).unwrap_or(fname);
        if let Some(rest) = stem.strip_prefix("ep") {
            let trimmed = rest.trim_start_matches(['.', '_', '-', ' ']);
            if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return true;
            }
        }
        false
    };

    let mut found = Vec::new();
    let mut seen_files = HashSet::new();

    for (idx, sdir) in search_dirs.iter().enumerate() {
        let is_root = idx == 0;
        let Ok(read_dir) = fs::read_dir(sdir) else {
            continue;
        };
        let idx_stems = collect_idx_stems_lower(sdir);
        let mut nested_stem_dirs = Vec::new();

        for entry in read_dir.flatten() {
            let p = entry.path();
            if p.is_dir() && !is_root {
                let dname = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if dname == stem_lower {
                    nested_stem_dirs.push(p);
                }
                continue;
            }
            if !p.is_file() || !is_subtitle_file(&p) {
                continue;
            }
            let fname_lower = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            // For `.sub`, prefer loading via matching `.idx` if present (case-insensitive).
            if fname_lower.ends_with(".sub") {
                if let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if idx_stems.contains(&sub_stem.to_lowercase()) {
                        continue;
                    }
                }
            }
            if matches_stem_boundary(&fname_lower, &stem_lower)
                || (!is_root && single_video_in_dir && !looks_like_other_episode(&fname_lower))
            {
                let fkey = crate::config::normalize_path_key(&p.to_string_lossy());
                if seen_files.insert(fkey) {
                    found.push(p);
                }
            }
        }

        // Also scan one nested `Subs/<stem>/` directory (common release layout).
        for ndir in nested_stem_dirs {
            let nested_idx = collect_idx_stems_lower(&ndir);
            let Ok(rd) = fs::read_dir(&ndir) else {
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_file() || !is_subtitle_file(&p) {
                    continue;
                }
                let fname_lower = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if fname_lower.ends_with(".sub") {
                    if let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) {
                        if nested_idx.contains(&sub_stem.to_lowercase()) {
                            continue;
                        }
                    }
                }
                let fkey = crate::config::normalize_path_key(&p.to_string_lossy());
                if seen_files.insert(fkey) {
                    found.push(p);
                }
            }
        }
    }

    found.sort_by(|a, b| {
        let pa = subtitle_lang_priority(a);
        let pb = subtitle_lang_priority(b);
        pa.cmp(&pb).then_with(|| {
            let sa = a.to_string_lossy();
            let sb = b.to_string_lossy();
            natural_cmp(&sa, &sb)
        })
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_extensions() {
        assert_eq!(classify_path(Path::new("movie.mkv")), MediaKind::Video);
        assert_eq!(classify_path(Path::new("clip.WEBM")), MediaKind::Video);
        assert_eq!(classify_path(Path::new("song.flac")), MediaKind::Audio);
        assert_eq!(classify_path(Path::new("zh.ass")), MediaKind::Subtitle);
        assert_eq!(classify_path(Path::new("bd.sup")), MediaKind::Subtitle);
        assert_eq!(classify_path(Path::new("dvd.idx")), MediaKind::Subtitle);
        assert_eq!(classify_path(Path::new("list.m3u8")), MediaKind::Playlist);
        assert_eq!(classify_path(Path::new("readme.md")), MediaKind::Unknown);
    }

    #[test]
    fn format_time_values() {
        assert_eq!(format_time(-1.0), "00:00");
        assert_eq!(format_time(f64::NAN), "00:00");
        assert_eq!(format_time(65.0), "01:05");
        assert_eq!(format_time(3723.0), "01:02:03");
        assert_eq!(format_time_ms(12.345), "00:12.35");
    }

    #[test]
    fn detect_url_schemes() {
        assert!(is_url("https://example.com/stream.m3u8"));
        assert!(is_url("rtsp://127.0.0.1:8554/live"));
        assert!(!is_url("E:\\Videos\\movie.mkv"));
    }

    #[test]
    fn transcode_gbk_subtitle_to_utf8() {
        let dir = std::env::temp_dir().join("kinolux_sub_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let src = dir.join("gbk_test.srt");
        let cache = dir.join("cache");
        let text = "1\n00:00:01,000 --> 00:00:03,000\n你好，世界！测试中文字幕显示\n";
        let (encoded, _, _) = encoding_rs::GB18030.encode(text);
        fs::write(&src, encoded.as_ref()).expect("write gbk srt");

        let (out, info) = prepare_external_subtitle(&src, &cache);
        let result = fs::read_to_string(&out).expect("read utf8 output");
        assert!(result.contains("你好，世界！测试中文字幕显示"));
        assert!(info.unwrap_or_default().contains("UTF-8"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m3u_roundtrip() {
        let dir = std::env::temp_dir().join("kinolux_m3u_test");
        fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("test.m3u8");
        let items = vec![
            "https://example.com/a.mp4".to_string(),
            dir.join("local.mkv").to_string_lossy().into_owned(),
        ];
        save_m3u(&path, &items).expect("save m3u");
        let loaded = load_m3u(&path).expect("load m3u");
        assert_eq!(loaded, items);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_title_and_normalize_input() {
        assert_eq!(
            clean_media_title("招魂4：终章.1080p.BD中英双字[最新电影www.5266ys.com].mp4"),
            "招魂4：终章.1080p.BD中英双字"
        );
        // UTF-8 multi-byte folder/title with no extension must never panic!
        assert_eq!(clean_media_title("荒野独居"), "荒野独居");
        assert_eq!(clean_media_title("缎带骑士"), "缎带骑士");
        assert_eq!(clean_media_title("奥德赛.1080p.BD修正中英双字最新电影www.dyg7.com]"), "奥德赛.1080p.BD修正中英双字最新电影www.dyg7.com]");
        assert_eq!(
            normalize_media_input("  \"E:\\video\\demo.mp4\"  "),
            "E:\\video\\demo.mp4"
        );
        assert_eq!(
            normalize_media_input("file:///E:/video/my%20movie.mp4"),
            "E:\\video\\my movie.mp4"
        );
    }

    #[test]
    fn magic_byte_mp4_detection() {
        let p = std::env::temp_dir().join("kinolux_magic_test.bin");
        fs::write(&p, b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00").expect("write magic");
        assert!(is_playable_media_deep(&p));
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn natural_order_and_unc_normalize() {
        assert_eq!(natural_cmp("ep2.mkv", "ep10.mkv"), Ordering::Less);
        assert_eq!(natural_cmp("电影2", "电影10"), Ordering::Less);
        assert_eq!(natural_cmp("EP02", "ep10"), Ordering::Less);
        assert_eq!(
            normalize_media_input(r"\\?\UNC\nas\media\movie.mkv"),
            r"\\nas\media\movie.mkv"
        );
        assert_eq!(
            normalize_media_input("file://localhost/E:/video/100%20percent%ZZ.mp4"),
            if cfg!(windows) {
                r"E:\video\100 percent%ZZ.mp4"
            } else {
                "/E:/video/100 percent%ZZ.mp4"
            }
        );
        if cfg!(windows) {
            assert_eq!(
                normalize_media_input("file://server/share/film.mkv"),
                r"\\server\share\film.mkv"
            );
        }
    }

    #[test]
    fn companion_subtitles_boundary_nested_and_priority() {
        let dir = std::env::temp_dir().join(format!(
            "kinolux_comp_sub_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("Subs").join("ep1")).expect("create nested subs");
        let ep1 = dir.join("ep1.mkv");
        fs::write(&ep1, b"x").expect("write ep1");
        fs::write(dir.join("ep10.srt"), b"wrong").expect("write ep10 sub");
        fs::write(dir.join("ep1.eng.srt"), b"eng").expect("write eng");
        fs::write(dir.join("ep1.cht.srt"), b"cht").expect("write cht");
        fs::write(dir.join("ep1.chs.srt"), b"chs").expect("write chs");
        fs::write(dir.join("ep1.bilingual.ass"), b"bi").expect("write bi");
        fs::write(dir.join("Subs").join("ep1").join("Chinese.srt"), b"nested").expect("write nested");
        fs::write(dir.join("Subs").join("ep10.srt"), b"wrong_in_subs").expect("write ep10 in subs");

        let found = find_companion_subtitles(&ep1);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(!names.contains(&"ep10.srt".to_string()));
        assert!(names.contains(&"Chinese.srt".to_string()));
        assert_eq!(names[0], "ep1.chs.srt");
        assert_eq!(names[1], "ep1.cht.srt");
        assert_eq!(names[2], "ep1.bilingual.ass");
        assert_eq!(names[3], "ep1.eng.srt");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bomless_utf16_and_explicit_codepage_and_m3u_extinf() {
        let dir = std::env::temp_dir().join(format!(
            "kinolux_sub_utf16_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cache = dir.join("cache");
        fs::create_dir_all(&dir).expect("create dir");

        let text = "1\n00:00:01,000 --> 00:00:03,000\n你好，世界\n";
        let utf16le_bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let src = dir.join("bomless_utf16.srt");
        fs::write(&src, &utf16le_bytes).expect("write bomless utf16");
        let (out, info) = prepare_external_subtitle(&src, &cache);
        let decoded = fs::read_to_string(&out).expect("read decoded utf16");
        assert!(decoded.contains("你好，世界"));
        assert!(info.unwrap_or_default().contains("UTF-16LE"));

        // Explicit codepage transcode
        let gb_src = dir.join("short_gb.srt");
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode("你好世界");
        fs::write(&gb_src, gb_bytes.as_ref()).expect("write short gb");
        let (gb_out, _) = prepare_external_subtitle_with_codepage(&gb_src, &cache, "gb18030");
        assert_eq!(fs::read_to_string(&gb_out).expect("read gb"), "你好世界");

        // M3U with #EXTINF + duplicate removal
        let m3u = dir.join("list.m3u8");
        fs::write(
            &m3u,
            "#EXTM3U\n#EXTINF:123,Example One\nhttps://example.com/a.mp4\n#EXTINF:456,Dup\nhttps://example.com/a.mp4\n",
        )
        .expect("write m3u");
        let loaded = load_m3u(&m3u).expect("load m3u");
        assert_eq!(loaded, vec!["https://example.com/a.mp4".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
