//! Asynchronous video cover / thumbnail loader using sidecar posters or bundled `ffmpeg.exe`.
//!
//! Caches decoded 320x180 RGBA frames under `config/thumbs/<hash>.rgba` so zero extra image crates
//! are needed and subsequent opens of 影视厅 render covers instantaneously.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::config::{normalize_path_key, prune_cache_dir, thumbs_cache_dir, touch_cache_file};
use crate::media::{classify_path, find_ffmpeg, MediaKind};

pub const THUMB_W: usize = 320;
pub const THUMB_H: usize = 180;
const THUMB_BYTES: usize = THUMB_W * THUMB_H * 4;
const WORKER_COUNT: usize = 2;
const FFMPEG_THUMB_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_GPU_TEXTURES: usize = 320;
const FAIL_TTL: Duration = Duration::from_secs(300);
const PRUNE_EVERY_WRITES: usize = 32;
const THUMBS_MAX_CACHE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_STDERR_TAIL: usize = 512;

enum ThumbEntry {
    Pending,
    Ready { tex: TextureHandle, last_used: u64 },
    Failed(Instant),
}

struct JobResult {
    key: String,
    rgba: Option<Vec<u8>>,
}

struct QueueState {
    queue: VecDeque<String>,
    shutdown: bool,
}

struct SharedQueue {
    state: Mutex<QueueState>,
    cv: Condvar,
    shutdown_flag: AtomicBool,
    writes_since_prune: AtomicUsize,
}

pub struct ThumbCache {
    entries: HashMap<String, ThumbEntry>,
    queued_set: HashSet<String>,
    access_tick: u64,
    shared: Arc<SharedQueue>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    ffmpeg: Option<PathBuf>,
    cache_dir: PathBuf,
    workers_started: bool,
}

impl Default for ThumbCache {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            queued_set: HashSet::new(),
            access_tick: 0,
            shared: Arc::new(SharedQueue {
                state: Mutex::new(QueueState {
                    queue: VecDeque::new(),
                    shutdown: false,
                }),
                cv: Condvar::new(),
                shutdown_flag: AtomicBool::new(false),
                writes_since_prune: AtomicUsize::new(0),
            }),
            tx,
            rx,
            ffmpeg: find_ffmpeg(),
            cache_dir: thumbs_cache_dir(),
            workers_started: false,
        }
    }
}

impl Drop for ThumbCache {
    fn drop(&mut self) {
        self.shared.shutdown_flag.store(true, Ordering::Release);
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.shutdown = true;
        st.queue.clear();
        self.shared.cv.notify_all();
    }
}

impl ThumbCache {
    fn next_tick(&mut self) -> u64 {
        self.access_tick = self.access_tick.wrapping_add(1);
        self.access_tick
    }

    fn ensure_workers(&mut self, ctx: &egui::Context) {
        if self.workers_started {
            return;
        }
        self.workers_started = true;
        for _ in 0..WORKER_COUNT {
            let shared = Arc::clone(&self.shared);
            let tx = self.tx.clone();
            let ffmpeg = self.ffmpeg.clone();
            let cache_dir = self.cache_dir.clone();
            let ctx_cl = ctx.clone();
            std::thread::spawn(move || loop {
                let key = {
                    let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if st.shutdown {
                            return;
                        }
                        if let Some(k) = st.queue.pop_front() {
                            break k;
                        }
                        st = shared.cv.wait(st).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let (rgba, wrote_disk) = extract_thumb(
                    &key,
                    ffmpeg.as_deref(),
                    &cache_dir,
                    &shared.shutdown_flag,
                );
                if wrote_disk {
                    let count = shared.writes_since_prune.fetch_add(1, Ordering::Relaxed) + 1;
                    if count >= PRUNE_EVERY_WRITES {
                        shared.writes_since_prune.store(0, Ordering::Relaxed);
                        prune_cache_dir(&cache_dir, THUMBS_MAX_CACHE_BYTES);
                    }
                }
                let _ = tx.send(JobResult { key, rgba });
                ctx_cl.request_repaint();
            });
        }
    }

    /// Returns the ready cover texture for `media_path`, queueing async disk-cache lookup or
    /// ffmpeg frame extraction without blocking the UI thread.
    pub fn get_or_request(
        &mut self,
        ctx: &egui::Context,
        media_path: &str,
    ) -> Option<&TextureHandle> {
        self.ensure_workers(ctx);
        self.drain_finished(ctx);

        let should_queue = match self.entries.get(media_path) {
            None => true,
            Some(ThumbEntry::Failed(at)) => at.elapsed() >= FAIL_TTL,
            Some(ThumbEntry::Pending) | Some(ThumbEntry::Ready { .. }) => false,
        };

        if should_queue {
            self.entries
                .insert(media_path.to_string(), ThumbEntry::Pending);
            if self.queued_set.insert(media_path.to_string()) {
                let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                if !st.shutdown {
                    st.queue.push_back(media_path.to_string());
                    self.shared.cv.notify_one();
                }
            }
        }

        let tick = self.next_tick();
        match self.entries.get_mut(media_path) {
            Some(ThumbEntry::Ready { tex, last_used }) => {
                *last_used = tick;
                Some(tex)
            }
            _ => None,
        }
    }

    /// Clears cached texture failure states so a manual rescan retries covers.
    pub fn retry_failed(&mut self) {
        self.entries.retain(|_, v| !matches!(v, ThumbEntry::Failed(_)));
    }

    fn evict_lru_gpu_if_needed(&mut self) {
        let ready_count = self
            .entries
            .values()
            .filter(|v| matches!(v, ThumbEntry::Ready { .. }))
            .count();
        if ready_count < MAX_GPU_TEXTURES {
            return;
        }
        let drop_key = self
            .entries
            .iter()
            .filter_map(|(k, v)| match v {
                ThumbEntry::Ready { last_used, .. } => Some((k, *last_used)),
                _ => None,
            })
            .min_by_key(|(_, ts)| *ts)
            .map(|(k, _)| k.clone());
        if let Some(k) = drop_key {
            self.entries.remove(&k);
            self.queued_set.remove(&k);
        }
    }

    fn drain_finished(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.rx.try_recv() {
            self.queued_set.remove(&res.key);
            if let Some(bytes) = res.rgba {
                if bytes.len() == THUMB_BYTES {
                    self.evict_lru_gpu_if_needed();
                    let tex = upload_texture(ctx, &res.key, &bytes);
                    let tick = self.next_tick();
                    self.entries
                        .insert(res.key, ThumbEntry::Ready { tex, last_used: tick });
                    continue;
                }
            }
            self.entries
                .insert(res.key, ThumbEntry::Failed(Instant::now()));
        }
    }
}

fn upload_texture(ctx: &egui::Context, key: &str, rgba: &[u8]) -> TextureHandle {
    let image = ColorImage::from_rgba_unmultiplied([THUMB_W, THUMB_H], rgba);
    ctx.load_texture(format!("thumb:{key}"), image, TextureOptions::LINEAR)
}

fn cache_path_for(cache_dir: &Path, key_path: &str) -> PathBuf {
    let norm = normalize_path_key(key_path);
    let mut hasher_input = norm.into_bytes();
    if let Ok(meta) = fs::metadata(key_path) {
        hasher_input.extend_from_slice(&meta.len().to_le_bytes());
        if let Ok(mtime) = meta.modified() {
            if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                hasher_input.extend_from_slice(&dur.as_secs().to_le_bytes());
                hasher_input.extend_from_slice(&dur.subsec_nanos().to_le_bytes());
            }
        }
    }
    let hash = fnv1a_64(&hasher_input);
    cache_dir.join(format!("{hash:016x}.rgba"))
}

fn write_cache_atomic(cache_file: &Path, bytes: &[u8]) -> bool {
    if let Some(parent) = cache_file.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let name = cache_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("thumb.rgba");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = cache_file.with_file_name(format!("{name}.tmp.{}.{}", std::process::id(), nanos));
    let res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, cache_file)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn read_valid_cache(cache_file: &Path) -> Option<Vec<u8>> {
    match fs::read(cache_file) {
        Ok(bytes) if bytes.len() == THUMB_BYTES => {
            touch_cache_file(cache_file);
            Some(bytes)
        }
        Ok(bytes) => {
            log::debug!(
                "删除损坏缩略图缓存 {} (实际 {} 字节，期望 {THUMB_BYTES} 字节)",
                cache_file.display(),
                bytes.len()
            );
            let _ = fs::remove_file(cache_file);
            None
        }
        Err(_) => None,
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

fn find_sidecar_cover(video_path: &Path) -> Option<PathBuf> {
    let dir = video_path.parent()?;
    let stem = video_path.file_stem()?.to_str()?;
    let exts = ["jpg", "jpeg", "png", "webp"];

    for ext in exts {
        let same_stem = dir.join(format!("{stem}.{ext}"));
        if same_stem.is_file() {
            return Some(same_stem);
        }
    }
    for base in ["poster", "cover", "folder", "thumb", "backdrop"] {
        for ext in exts {
            let p = dir.join(format!("{base}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Builds a SAR-corrected scale+crop filter that avoids anamorphic stretching and clamps dimensions safely.
pub(crate) fn build_cover_vf(w: usize, h: usize) -> String {
    format!(
        "scale=w='max(2,trunc(iw*if(gt(sar,0),sar,1)/2)*2)':h='max(2,trunc(ih/2)*2)',setsar=1,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"
    )
}

/// Returns `(rgba_bytes, wrote_new_disk_cache)`.
fn extract_thumb(
    media_path: &str,
    ffmpeg: Option<&Path>,
    cache_dir: &Path,
    shutdown: &AtomicBool,
) -> (Option<Vec<u8>>, bool) {
    if shutdown.load(Ordering::Acquire) {
        return (None, false);
    }
    let p = Path::new(media_path);
    if !p.exists() {
        return (None, false);
    }

    let sidecar = find_sidecar_cover(p);
    // Deduplicate sidecar covers across sibling episodes by keying on the sidecar path+mtime.
    // Keep a separate video-frame cache key so a broken sidecar never pollutes the shared key.
    if let Some(ref cover) = sidecar {
        let sidecar_cache = cache_path_for(cache_dir, &cover.to_string_lossy());
        if let Some(bytes) = read_valid_cache(&sidecar_cache) {
            return (Some(bytes), false);
        }
        if let Some(ffmpeg) = ffmpeg {
            let vf = build_cover_vf(THUMB_W, THUMB_H);
            if let Some(bytes) = run_ffmpeg_rgba_with_timeout(
                ffmpeg,
                cover,
                None,
                &vf,
                &["-an", "-sn"],
                THUMB_BYTES,
                FFMPEG_THUMB_TIMEOUT,
                shutdown,
            ) {
                let wrote = write_cache_atomic(&sidecar_cache, &bytes);
                return (Some(bytes), wrote);
            }
        }
    }

    let cache_file = cache_path_for(cache_dir, media_path);

    // 1. Check disk cache first (works even if ffmpeg is unavailable).
    if let Some(bytes) = read_valid_cache(&cache_file) {
        return (Some(bytes), false);
    }

    let Some(ffmpeg) = ffmpeg else {
        return (None, false);
    };

    let vf = build_cover_vf(THUMB_W, THUMB_H);

    // 2. Pure audio files: try embedded cover art only (do not run video seeks).
    if classify_path(p) == MediaKind::Audio {
        if let Some(bytes) = run_ffmpeg_rgba_with_timeout(
            ffmpeg,
            p,
            None,
            &vf,
            &["-an", "-sn", "-map", "0:v:0"],
            THUMB_BYTES,
            FFMPEG_THUMB_TIMEOUT,
            shutdown,
        ) {
            let wrote = write_cache_atomic(&cache_file, &bytes);
            return (Some(bytes), wrote);
        }
        return (None, false);
    }

    // 3. Extract frame from video: try 15s (skips black intro), then 3s, then 0s.
    for seek in ["15", "3", "0"] {
        if shutdown.load(Ordering::Acquire) {
            return (None, false);
        }
        if let Some(bytes) = run_ffmpeg_rgba_with_timeout(
            ffmpeg,
            p,
            Some(seek),
            &vf,
            &["-an", "-sn"],
            THUMB_BYTES,
            FFMPEG_THUMB_TIMEOUT,
            shutdown,
        ) {
            // Skip nearly-pure-black frames on the first attempt so we pick an informative cover.
            if seek != "0" && is_mostly_black(&bytes) {
                continue;
            }
            let wrote = write_cache_atomic(&cache_file, &bytes);
            return (Some(bytes), wrote);
        }
    }
    (None, false)
}

/// Runs `ffmpeg` to decode a single RGBA frame with timeout, shutdown cancellation, forced kill,
/// pipe draining threads (preventing deadlocks), and bounded stderr logging.
pub(crate) fn run_ffmpeg_rgba_with_timeout(
    ffmpeg: &Path,
    input: &Path,
    seek_secs: Option<&str>,
    vf: &str,
    extra_args: &[&str],
    expected_bytes: usize,
    timeout: Duration,
    shutdown: &AtomicBool,
) -> Option<Vec<u8>> {
    if shutdown.load(Ordering::Acquire) {
        return None;
    }

    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error"]);
    if let Some(ss) = seek_secs {
        cmd.args(["-ss", ss]);
    }
    cmd.arg("-i")
        .arg(input)
        .args(extra_args)
        .args([
            "-vframes",
            "1",
            "-vf",
            vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            log::warn!("启动 ffmpeg 失败 ({}): {err}", ffmpeg.display());
            return None;
        }
    };

    let stdout_pipe = child.stdout.take()?;
    let stderr_pipe = child.stderr.take()?;

    let stdout_reader = std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(expected_bytes.min(1024 * 1024));
        let mut r = stdout_pipe.take((expected_bytes as u64).saturating_add(16));
        let _ = r.read_to_end(&mut buf);
        buf
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.take(8192).read_to_end(&mut buf);
        if buf.len() > MAX_STDERR_TAIL {
            buf.drain(0..buf.len() - MAX_STDERR_TAIL);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if shutdown.load(Ordering::Acquire) {
                    let _ = child.kill();
                    let _ = child.wait();
                    log::debug!("取消 ffmpeg 抽帧任务: {}", input.display());
                    break None;
                }
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    log::warn!(
                        "ffmpeg 抽帧超时 ({:.1}s): {}",
                        timeout.as_secs_f32(),
                        input.display()
                    );
                    break None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                log::warn!("等待 ffmpeg 失败 ({}): {err}", input.display());
                break None;
            }
        }
    };

    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    let status = status?;

    if status.success() && stdout.len() == expected_bytes {
        Some(stdout)
    } else {
        let tail = String::from_utf8_lossy(&stderr).trim().to_string();
        if !tail.is_empty() {
            log::debug!(
                "ffmpeg 抽帧失败 (status={status}, bytes={}/{expected_bytes}) [{}]: {tail}",
                stdout.len(),
                input.display()
            );
        }
        None
    }
}

fn is_mostly_black(rgba: &[u8]) -> bool {
    if rgba.len() < 400 {
        return false;
    }
    let step = (rgba.len() / 4 / 200).max(1) * 4;
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    let mut i = 0;
    while i + 2 < rgba.len() {
        sum += rgba[i] as u64 + rgba[i + 1] as u64 + rgba[i + 2] as u64;
        count += 3;
        i += step;
    }
    if count == 0 {
        return false;
    }
    (sum / count) < 12
}
