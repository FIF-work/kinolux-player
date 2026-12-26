//! Lightweight, non-blocking seekbar hover frame preview using bundled `ffmpeg.exe`.
//!
//! Uses a single background worker with a latest-request slot so sweeping across the timeline
//! never spawns overlapping processes and cached frames appear instantaneously.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::media::{classify_path, find_ffmpeg, is_url, MediaKind};

use super::thumbs::{build_cover_vf, run_ffmpeg_rgba_with_timeout};

pub const PREVIEW_W: usize = 192;
pub const PREVIEW_H: usize = 108;
const PREVIEW_BYTES: usize = PREVIEW_W * PREVIEW_H * 4;
const MAX_CACHED_FRAMES: usize = 72;
const FFMPEG_PREVIEW_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_FAIL_RETRIES: u32 = 3;
const FAIL_BACKOFF_SECS: [u64; 3] = [3, 10, 30];

struct PreviewJob {
    media_path: String,
    bucket_sec: u64,
}

struct PreviewResult {
    media_path: String,
    bucket_sec: u64,
    rgba: Option<Vec<u8>>,
}

struct SlotState {
    pending: Option<PreviewJob>,
    shutdown: bool,
}

struct SharedSlot {
    state: Mutex<SlotState>,
    cv: Condvar,
    shutdown_flag: AtomicBool,
}

struct FailInfo {
    count: u32,
    failed_at: Instant,
}

pub struct SeekPreviewCache {
    current_path: String,
    textures: HashMap<u64, TextureHandle>,
    lru: HashMap<u64, u64>,
    access_tick: u64,
    failed: HashMap<u64, FailInfo>,
    last_requested: Option<u64>,
    last_hover_bucket: Option<u64>,
    last_hover_at: Instant,
    slot: Arc<SharedSlot>,
    rx: Receiver<PreviewResult>,
    worker_started: bool,
    ffmpeg: Option<PathBuf>,
}

impl Default for SeekPreviewCache {
    fn default() -> Self {
        let (_tx, rx) = mpsc::channel();
        Self {
            current_path: String::new(),
            textures: HashMap::new(),
            lru: HashMap::new(),
            access_tick: 0,
            failed: HashMap::new(),
            last_requested: None,
            last_hover_bucket: None,
            last_hover_at: Instant::now(),
            slot: Arc::new(SharedSlot {
                state: Mutex::new(SlotState {
                    pending: None,
                    shutdown: false,
                }),
                cv: Condvar::new(),
                shutdown_flag: AtomicBool::new(false),
            }),
            rx,
            worker_started: false,
            ffmpeg: find_ffmpeg(),
        }
    }
}

impl Drop for SeekPreviewCache {
    fn drop(&mut self) {
        self.slot.shutdown_flag.store(true, Ordering::Release);
        let mut st = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
        st.shutdown = true;
        st.pending = None;
        self.slot.cv.notify_all();
    }
}

impl SeekPreviewCache {
    fn next_tick(&mut self) -> u64 {
        self.access_tick = self.access_tick.wrapping_add(1);
        self.access_tick
    }

    fn ensure_worker(&mut self, ctx: &egui::Context) {
        if self.worker_started {
            return;
        }
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            return;
        };
        let (tx, rx): (Sender<PreviewResult>, Receiver<PreviewResult>) = mpsc::channel();
        self.rx = rx;
        let slot = Arc::clone(&self.slot);
        let ctx_cl = ctx.clone();
        self.worker_started = true;

        thread::spawn(move || loop {
            let job = {
                let mut st = slot.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if st.shutdown {
                        return;
                    }
                    if let Some(j) = st.pending.take() {
                        break j;
                    }
                    st = slot.cv.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            };
            let rgba = extract_preview_frame(
                &ffmpeg,
                &job.media_path,
                job.bucket_sec,
                &slot.shutdown_flag,
            );
            let _ = tx.send(PreviewResult {
                media_path: job.media_path,
                bucket_sec: job.bucket_sec,
                rgba,
            });
            ctx_cl.request_repaint();
        });
    }

    pub fn set_media(&mut self, path: &str) {
        if self.current_path == path {
            return;
        }
        self.current_path = path.to_string();
        self.textures.clear();
        self.lru.clear();
        self.failed.clear();
        self.last_requested = None;
        self.last_hover_bucket = None;
        let mut st = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
        if st
            .pending
            .as_ref()
            .map(|j| j.media_path != path)
            .unwrap_or(false)
        {
            st.pending = None;
        }
    }

    fn is_in_fail_backoff(&self, bucket: u64) -> bool {
        let Some(info) = self.failed.get(&bucket) else {
            return false;
        };
        if info.count >= MAX_FAIL_RETRIES {
            return true;
        }
        let idx = info.count.saturating_sub(1) as usize;
        let backoff = FAIL_BACKOFF_SECS[idx.min(FAIL_BACKOFF_SECS.len() - 1)];
        info.failed_at.elapsed() < Duration::from_secs(backoff)
    }

    /// Requests (debounced) and returns the best available preview texture for `hover_time`.
    pub fn get_or_request(
        &mut self,
        ctx: &egui::Context,
        media_path: &str,
        hover_time: f64,
        duration: f64,
    ) -> Option<&TextureHandle> {
        if media_path.is_empty()
            || is_url(media_path)
            || duration <= 0.5
            || classify_path(Path::new(media_path)) == MediaKind::Audio
        {
            return None;
        }
        self.ffmpeg.as_ref()?;
        self.set_media(media_path);
        self.ensure_worker(ctx);
        self.drain_results(ctx);

        let step = bucket_step_secs(duration);
        let margin = if duration > 4.0 { 2.0 } else { 1.0 };
        let max_bucket = (duration - margin).max(0.0).floor() as u64;
        let bucket = (((hover_time.max(0.0) / step as f64).round() as u64) * step).min(max_bucket);

        if self.last_hover_bucket != Some(bucket) {
            self.last_hover_bucket = Some(bucket);
            self.last_hover_at = Instant::now();
        }

        let in_backoff = self.is_in_fail_backoff(bucket);
        if !self.textures.contains_key(&bucket)
            && !in_backoff
            && self.last_requested != Some(bucket)
        {
            let elapsed = self.last_hover_at.elapsed();
            if elapsed >= Duration::from_millis(70) {
                self.last_requested = Some(bucket);
                let mut st = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
                if !st.shutdown {
                    st.pending = Some(PreviewJob {
                        media_path: media_path.to_string(),
                        bucket_sec: bucket,
                    });
                    self.slot.cv.notify_one();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(75) - elapsed);
            }
        }

        if self.textures.contains_key(&bucket) {
            let tick = self.next_tick();
            self.lru.insert(bucket, tick);
            return self.textures.get(&bucket);
        }
        // While decoding the exact bucket, show the closest cached frame within a small window.
        let nearest = self
            .textures
            .keys()
            .filter(|&&k| k.abs_diff(bucket) <= step * 3)
            .min_by_key(|&&k| k.abs_diff(bucket))
            .copied();
        if let Some(k) = nearest {
            let tick = self.next_tick();
            self.lru.insert(k, tick);
            self.textures.get(&k)
        } else {
            None
        }
    }

    fn drain_results(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.rx.try_recv() {
            if res.media_path != self.current_path {
                continue;
            }
            if self.last_requested == Some(res.bucket_sec) {
                self.last_requested = None;
            }
            if let Some(bytes) = res.rgba {
                if bytes.len() == PREVIEW_BYTES {
                    if self.textures.len() >= MAX_CACHED_FRAMES {
                        if let Some(drop_key) = self
                            .textures
                            .keys()
                            .min_by_key(|k| self.lru.get(k).copied().unwrap_or(0))
                            .copied()
                        {
                            self.textures.remove(&drop_key);
                            self.lru.remove(&drop_key);
                        }
                    }
                    let img = ColorImage::from_rgba_unmultiplied([PREVIEW_W, PREVIEW_H], &bytes);
                    let tex = ctx.load_texture(
                        format!("seek_prev:{}:{}", res.media_path, res.bucket_sec),
                        img,
                        TextureOptions::LINEAR,
                    );
                    let tick = self.next_tick();
                    self.textures.insert(res.bucket_sec, tex);
                    self.lru.insert(res.bucket_sec, tick);
                    self.failed.remove(&res.bucket_sec);
                    continue;
                }
            }
            let entry = self.failed.entry(res.bucket_sec).or_insert(FailInfo {
                count: 0,
                failed_at: Instant::now(),
            });
            entry.count = entry.count.saturating_add(1);
            entry.failed_at = Instant::now();
        }
    }
}

fn bucket_step_secs(duration: f64) -> u64 {
    if duration < 900.0 {
        2
    } else if duration < 3600.0 {
        5
    } else {
        10
    }
}

fn extract_preview_frame(
    ffmpeg: &Path,
    media_path: &str,
    secs: u64,
    shutdown: &AtomicBool,
) -> Option<Vec<u8>> {
    let p = Path::new(media_path);
    if !p.exists() || classify_path(p) == MediaKind::Audio {
        return None;
    }
    let vf = build_cover_vf(PREVIEW_W, PREVIEW_H);
    let ss = secs.to_string();
    run_ffmpeg_rgba_with_timeout(
        ffmpeg,
        p,
        Some(&ss),
        &vf,
        &["-an", "-sn"],
        PREVIEW_BYTES,
        FFMPEG_PREVIEW_TIMEOUT,
        shutdown,
    )
}
