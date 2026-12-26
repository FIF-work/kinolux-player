//! High-level, safe Rust wrapper around `libmpv` and its OpenGL render context.

pub mod ffi;

use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use eframe::egui;
use eframe::glow;
use parking_lot::Mutex;
use serde::Deserialize;

use crate::config::{
    rgba_to_mpv_hex, AiInterpConfig, AudioConfig, InterpMode, SubtitleConfig, VideoConfig,
};

use ffi::{
    mpv_event_end_file, mpv_event_log_message, mpv_event_property, mpv_handle, mpv_opengl_fbo,
    mpv_opengl_init_params, mpv_render_context, mpv_render_param, MpvLib, MPV_EVENT_AUDIO_RECONFIG,
    MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE,
    MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_SEEK, MPV_EVENT_SHUTDOWN,
    MPV_EVENT_START_FILE, MPV_EVENT_VIDEO_RECONFIG, MPV_FORMAT_DOUBLE, MPV_FORMAT_FLAG,
    MPV_FORMAT_INT64, MPV_FORMAT_NONE, MPV_FORMAT_STRING, MPV_RENDER_API_TYPE_OPENGL,
    MPV_RENDER_PARAM_ADVANCED_CONTROL, MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_PARAM_FLIP_Y,
    MPV_RENDER_PARAM_INVALID, MPV_RENDER_PARAM_OPENGL_FBO, MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
    MPV_RENDER_UPDATE_FRAME,
};

const MAX_EVENTS_PER_DRAIN: usize = 256;

const PROP_PAUSE: u64 = 1;
const PROP_TIME_POS: u64 = 2;
const PROP_DURATION: u64 = 3;
const PROP_VOLUME: u64 = 4;
const PROP_MUTE: u64 = 5;
const PROP_EOF_REACHED: u64 = 6;
const PROP_SEEKABLE: u64 = 7;
const PROP_TRACK_LIST: u64 = 8;
const PROP_CHAPTER_LIST: u64 = 9;
const PROP_SID: u64 = 10;
const PROP_SECONDARY_SID: u64 = 11;
const PROP_SUB_VISIBILITY: u64 = 12;
const PROP_SECONDARY_SUB_VISIBILITY: u64 = 13;
const PROP_AID: u64 = 14;
const PROP_VID: u64 = 15;

#[derive(Debug, Default)]
struct ObservedProps {
    paused: Option<bool>,
    time_pos: Option<f64>,
    duration: Option<f64>,
    volume: Option<f64>,
    muted: Option<bool>,
    eof_reached: Option<bool>,
    seekable: Option<bool>,
    sid: Option<i64>,
    secondary_sid: Option<i64>,
    sub_visibility: Option<bool>,
    secondary_sub_visibility: Option<bool>,
    aid: Option<i64>,
    vid: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TrackInfo {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String, // "video", "audio", "sub"
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub forced: bool,
    #[serde(default)]
    pub external: bool,
    #[serde(default, rename = "external-filename")]
    pub external_filename: String,
    #[serde(default, rename = "demux-channels")]
    pub demux_channels: String,
    #[serde(default, rename = "demux-channel-count")]
    pub demux_channel_count: i64,
    #[serde(default, rename = "demux-samplerate")]
    pub demux_samplerate: i64,
    #[serde(default, rename = "demux-w")]
    pub demux_w: i64,
    #[serde(default, rename = "demux-h")]
    pub demux_h: i64,
    #[serde(default, rename = "demux-fps")]
    pub demux_fps: f64,
    #[serde(default, rename = "main-selection")]
    pub main_selection: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ChapterInfo {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub time: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AudioDeviceInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct MediaStats {
    pub video_codec: String,
    pub video_format: String,
    pub hwdec_current: String,
    pub width: i64,
    pub height: i64,
    pub video_out_w: i64,
    pub video_out_h: i64,
    pub container_fps: f64,
    pub estimated_vf_fps: f64,
    pub display_fps: f64,
    pub video_bitrate: f64,
    pub audio_codec: String,
    pub audio_bitrate: f64,
    pub audio_samplerate: i64,
    pub audio_channels: String,
    pub dropped_frames: i64,
    pub decoder_dropped_frames: i64,
    pub av_sync: f64,
    pub colormatrix: String,
    pub primaries: String,
    pub vo_name: String,
}

#[derive(Debug, Clone)]
pub enum EndFileReason {
    Eof,
    Stop,
    Quit,
    Error(String),
    Redirect,
    Other(i32),
}

#[derive(Debug, Clone)]
pub enum MpvEvent {
    StartFile,
    FileLoaded,
    EndFile(EndFileReason),
    VideoReconfig,
    AudioReconfig,
    PlaybackRestart,
    Seek,
    Shutdown,
    PropertyChanged(String),
    Log { level: String, prefix: String, text: String },
}

struct RenderCallbackCtx {
    needs_render: Arc<AtomicBool>,
    egui_ctx: egui::Context,
}

struct WakeupCallbackCtx {
    egui_ctx: egui::Context,
}

/// Owned wrapper holding an `mpv_handle` and optional OpenGL `mpv_render_context`.
pub struct MpvPlayer {
    lib: Arc<MpvLib>,
    handle: *mut mpv_handle,
    render_ctx: Mutex<Option<*mut mpv_render_context>>,
    needs_render: Arc<AtomicBool>,
    _render_cb_ctx: Mutex<Option<Box<RenderCallbackCtx>>>,
    _wakeup_cb_ctx: Mutex<Option<Box<WakeupCallbackCtx>>>,
    d3d11_wid: bool,
    last_paused_refresh: Mutex<Option<std::time::Instant>>,
    last_af: Mutex<Option<String>>,
    last_audio_device: Mutex<Option<String>>,
    last_vf: Mutex<Option<String>>,
    last_hwdec: Mutex<Option<String>>,
    last_shaders: Mutex<Option<Vec<String>>>,
    d3d11vpp_supported: Mutex<Option<bool>>,
    hwdec_error: AtomicBool,
    prop_cache: Mutex<ObservedProps>,
    pub dll_path: String,
    pub api_version: (u64, u64),
    pub last_error: Mutex<Option<String>>,
    pub last_log: Mutex<VecDeque<String>>,
}

// SAFETY: `mpv_handle` is documented as thread-safe by libmpv. `render_ctx` is only
// accessed from the UI/GL thread via `Mutex`.
unsafe impl Send for MpvPlayer {}
unsafe impl Sync for MpvPlayer {}

unsafe extern "C" fn on_render_update(cb_ctx: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if cb_ctx.is_null() {
            return;
        }
        // SAFETY: `cb_ctx` points to a heap-allocated `RenderCallbackCtx` kept inside
        // `_render_cb_ctx` until `destroy_gl` clears the callback and frees the render context.
        let ctx = &*(cb_ctx as *const RenderCallbackCtx);
        ctx.needs_render.store(true, Ordering::Release);
        ctx.egui_ctx.request_repaint();
    }));
}

unsafe extern "C" fn on_wakeup(cb_ctx: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if cb_ctx.is_null() {
            return;
        }
        // SAFETY: `cb_ctx` points to a heap-allocated `WakeupCallbackCtx` kept inside
        // `_wakeup_cb_ctx` until `Drop` clears the wakeup callback before destroying handle.
        let ctx = &*(cb_ctx as *const WakeupCallbackCtx);
        ctx.egui_ctx.request_repaint();
    }));
}

impl MpvPlayer {
    /// Creates an OpenGL FBO (`vo=libmpv`) player instance (cross-platform / compatibility fallback).
    pub fn new(egui_ctx: egui::Context) -> Result<Self> {
        Self::new_inner(egui_ctx, None)
    }

    /// Creates a native zero-copy D3D11 (`vo=gpu-next`, `gpu-api=d3d11`, `hwdec=d3d11va`) player
    /// embedded into a Win32 child `HWND` via `wid`, enabling RTX Video Super Resolution & RTX HDR.
    pub fn new_wid(egui_ctx: egui::Context, wid: isize) -> Result<Self> {
        Self::new_inner(egui_ctx, Some(wid))
    }

    fn new_inner(egui_ctx: egui::Context, wid: Option<isize>) -> Result<Self> {
        let (lib, dll_path) = MpvLib::load_auto()?;
        let lib = Arc::new(lib);

        // SAFETY: `create` returns a fresh handle or null on OOM.
        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            anyhow::bail!("mpv_create() 返回空句柄");
        }

        // SAFETY: `client_api_version` has no preconditions.
        let ver_raw = unsafe { (lib.client_api_version)() };
        let api_version = (ver_raw >> 16, ver_raw & 0xFFFF);

        let d3d11_wid = wid.is_some();
        let player = Self {
            lib,
            handle,
            render_ctx: Mutex::new(None),
            needs_render: Arc::new(AtomicBool::new(false)),
            _render_cb_ctx: Mutex::new(None),
            _wakeup_cb_ctx: Mutex::new(None),
            d3d11_wid,
            last_paused_refresh: Mutex::new(None),
            last_af: Mutex::new(None),
            last_audio_device: Mutex::new(None),
            last_vf: Mutex::new(None),
            last_hwdec: Mutex::new(None),
            last_shaders: Mutex::new(None),
            d3d11vpp_supported: Mutex::new(None),
            hwdec_error: AtomicBool::new(false),
            prop_cache: Mutex::new(ObservedProps::default()),
            dll_path,
            api_version,
            last_error: Mutex::new(None),
            last_log: Mutex::new(VecDeque::new()),
        };

        // Core options before `mpv_initialize`.
        if let Some(hwnd) = wid {
            player.set_option_string("wid", &hwnd.to_string())?;
            player.set_option_string("vo", "gpu-next")?;
            player.set_option_string("gpu-api", "d3d11")?;
            player.set_option_string("gpu-context", "d3d11")?;
            // Enable DXGI Flip-model so NVIDIA driver features (Smooth Motion / Alt+R FPS overlay)
            // and RTX VSR/HDR can hook the swapchain. Pure borderless fullscreen stays visible
            // because VideoChildWindow is an owned WS_POPUP (not nested WS_CHILD) and the outer
            // OpenGL HWND extends +1px vertically to keep DWM compositing active.
            player.set_option_string("d3d11-flip", "yes")?;
            player.set_option_string("d3d11-sync-interval", "1")?;
            player.set_option_string("d3d11-exclusive-fs", "no")?;
            player.set_option_string("hwdec", "d3d11va")?;
            player.set_option_string("target-colorspace-hint", "auto")?;
            // Persist compiled libplacebo shaders so subsequent opens start much faster.
            player.set_option_string("gpu-shader-cache", "yes")?;
            let sc_dir = crate::config::config_dir().join("shader_cache");
            let _ = std::fs::create_dir_all(&sc_dir);
            let _ = player.set_option_string("gpu-shader-cache-dir", &sc_dir.to_string_lossy());
            // Keep mpv's raw OSD off so Kinolux's own crisp egui toast & Stats HUD render identically!
            player.set_option_string("osd-level", "0")?;
        } else {
            player.set_option_string("vo", "libmpv")?;
            player.set_option_string("hwdec", "auto-copy-safe")?;
            player.set_option_string("gpu-api", "opengl")?;
            player.set_option_string("osd-level", "0")?;
        }
        player.set_option_string("keep-open", "yes")?;
        player.set_option_string("keepaspect", "yes")?;
        player.set_option_string("keepaspect-window", "no")?;
        player.set_option_string("idle", "yes")?;
        player.set_option_string("osc", "no")?;
        player.set_option_string("input-default-bindings", "no")?;
        player.set_option_string("input-vo-keyboard", "no")?;
        player.set_option_string("terminal", "no")?;
        player.set_option_string("msg-level", "all=warn")?;
        player.set_option_string("sub-auto", "no")?;
        player.set_option_string(
            "slang",
            "zh,zho,chi,chs,zh-CN,zh-Hans,cht,zh-TW,zh-Hant,en,eng",
        )?;
        player.set_option_string("sub-file-paths", "subs;Subs;subtitles;Subtitles")?;
        player.set_option_string("embeddedfonts", "yes")?;
        player.set_option_string("sub-font", "Microsoft YaHei UI")?;
        player.set_option_string("sub-scale-by-window", "yes")?;
        player.set_option_string("volume-max", "200")?;
        player.set_option_string("audio-pitch-correction", "yes")?;
        player.set_option_string("hwdec-codecs", "all")?;
        player.set_option_string("cache", "yes")?;
        player.set_option_string("demuxer-max-bytes", "64MiB")?;
        player.set_option_string("demuxer-readahead-secs", "30")?;
        player.set_option_string("network-timeout", "15")?;
        player.set_option_string("demuxer-lavf-probesize", "8000000")?;
        player.set_option_string("demuxer-lavf-analyzeduration", "4")?;
        if let Err(e) = player.set_option_string("sub-hdr-peak", "100") {
            log::warn!("optional option ignored: {e}");
        }
        player.set_option_string("blend-subtitles", "no")?;
        player.set_option_string("sub-ass-scale-with-window", "yes")?;
        player.set_option_string("sub-justify", "auto")?;
        player.set_option_string("sub-margin-x", "32")?;
        player.set_option_string("sub-margin-y", "26")?;
        player.set_option_string("screenshot-template", "Kinolux_%F_%P_%n")?;

        // Observe typed properties with stable `reply_userdata` IDs so `drain_events` can read
        // values directly from `ev.data` without extra synchronous queries or string allocations.
        for (id, prop, fmt) in [
            (PROP_PAUSE, "pause", MPV_FORMAT_FLAG),
            (PROP_TIME_POS, "time-pos", MPV_FORMAT_DOUBLE),
            (PROP_DURATION, "duration", MPV_FORMAT_DOUBLE),
            (PROP_VOLUME, "volume", MPV_FORMAT_DOUBLE),
            (PROP_MUTE, "mute", MPV_FORMAT_FLAG),
            (PROP_EOF_REACHED, "eof-reached", MPV_FORMAT_FLAG),
            (PROP_SEEKABLE, "seekable", MPV_FORMAT_FLAG),
            (PROP_TRACK_LIST, "track-list", MPV_FORMAT_NONE),
            (PROP_CHAPTER_LIST, "chapter-list", MPV_FORMAT_NONE),
            (PROP_SID, "sid", MPV_FORMAT_INT64),
            (PROP_SECONDARY_SID, "secondary-sid", MPV_FORMAT_INT64),
            (PROP_SUB_VISIBILITY, "sub-visibility", MPV_FORMAT_FLAG),
            (
                PROP_SECONDARY_SUB_VISIBILITY,
                "secondary-sub-visibility",
                MPV_FORMAT_FLAG,
            ),
            (PROP_AID, "aid", MPV_FORMAT_INT64),
            (PROP_VID, "vid", MPV_FORMAT_INT64),
        ] {
            player.observe_property_typed(id, prop, fmt);
        }

        // Request warnings/errors so diagnostics panel can display real libmpv messages.
        let lvl = CString::new("warn")?;
        // SAFETY: Handle is valid and `lvl` is NUL-terminated.
        unsafe {
            (player.lib.request_log_messages)(player.handle, lvl.as_ptr());
        }

        let wake_ptr = {
            let mut wake_guard = player._wakeup_cb_ctx.lock();
            *wake_guard = Some(Box::new(WakeupCallbackCtx { egui_ctx }));
            wake_guard
                .as_deref()
                .map(|b| b as *const WakeupCallbackCtx as *mut c_void)
                .unwrap_or(std::ptr::null_mut())
        };
        // SAFETY: The boxed `WakeupCallbackCtx` is already stored inside `_wakeup_cb_ctx` and stays
        // heap-pinned at the same address until `Drop` clears the wakeup callback before taking it.
        unsafe {
            (player.lib.set_wakeup_callback)(player.handle, Some(on_wakeup), wake_ptr);
        }

        // SAFETY: Handle is valid and configured.
        let rc = unsafe { (player.lib.initialize)(player.handle) };
        if rc < 0 {
            anyhow::bail!("mpv_initialize 失败: {}", player.error_string(rc));
        }

        let has_vpp = player.query_supports_d3d11vpp();
        *player.d3d11vpp_supported.lock() = Some(has_vpp);

        Ok(player)
    }

    /// Initializes the OpenGL render context using `eframe`/`glow`'s `get_proc_address`.
    pub fn init_gl<F: Fn(&CStr) -> *const c_void>(
        &self,
        gl_loader: &F,
        egui_ctx: egui::Context,
    ) -> Result<()> {
        let mut rctx_guard = self.render_ctx.lock();
        if rctx_guard.is_some() {
            return Ok(());
        }

        struct LoaderCtx<'a, F: Fn(&CStr) -> *const c_void>(&'a F);
        unsafe extern "C" fn get_proc<F: Fn(&CStr) -> *const c_void>(
            ctx: *mut c_void,
            name: *const c_char,
        ) -> *mut c_void {
            if ctx.is_null() || name.is_null() {
                return std::ptr::null_mut();
            }
            // SAFETY: `ctx` is a valid pointer to `LoaderCtx` for the duration of `render_context_create`.
            let loader = &*(ctx as *const LoaderCtx<'_, F>);
            let cstr = CStr::from_ptr(name);
            (loader.0)(cstr) as *mut c_void
        }

        let mut loader_ctx = LoaderCtx(gl_loader);
        let mut init_params = mpv_opengl_init_params {
            get_proc_address: Some(get_proc::<F>),
            get_proc_address_ctx: &mut loader_ctx as *mut LoaderCtx<'_, F> as *mut c_void,
        };
        let mut adv_control: i32 = 1;
        let mut params = [
            mpv_render_param {
                type_: MPV_RENDER_PARAM_API_TYPE,
                data: MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: &mut init_params as *mut mpv_opengl_init_params as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_ADVANCED_CONTROL,
                data: &mut adv_control as *mut i32 as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];

        let mut rctx: *mut mpv_render_context = std::ptr::null_mut();
        // SAFETY: Called on the active OpenGL thread with valid `handle` and properly terminated params array.
        let rc = unsafe {
            (self.lib.render_context_create)(&mut rctx, self.handle, params.as_mut_ptr())
        };
        if rc < 0 || rctx.is_null() {
            anyhow::bail!("mpv_render_context_create 失败: {}", self.error_string(rc));
        }

        let cb_ptr = {
            let mut cb_guard = self._render_cb_ctx.lock();
            *cb_guard = Some(Box::new(RenderCallbackCtx {
                needs_render: Arc::clone(&self.needs_render),
                egui_ctx,
            }));
            cb_guard
                .as_deref()
                .map(|b| b as *const RenderCallbackCtx as *mut c_void)
                .unwrap_or(std::ptr::null_mut())
        };
        // SAFETY: The boxed `RenderCallbackCtx` is stored inside `_render_cb_ctx` first and stays
        // heap-pinned until `destroy_gl` clears the callback and frees the render context.
        unsafe {
            (self.lib.render_context_set_update_callback)(rctx, Some(on_render_update), cb_ptr);
        }

        *rctx_guard = Some(rctx);
        Ok(())
    }

    /// Destroys the OpenGL render context safely while the GL context is still alive.
    pub fn destroy_gl(&self) {
        let mut guard = self.render_ctx.lock();
        if let Some(rctx) = guard.take() {
            // SAFETY: Hold `render_ctx` lock across callback clearing and freeing so concurrent
            // render calls cannot observe a dangling context pointer.
            unsafe {
                (self.lib.render_context_set_update_callback)(rctx, None, std::ptr::null_mut());
                (self.lib.render_context_free)(rctx);
            }
        }
        drop(guard);
        let _ = self._render_cb_ctx.lock().take();
    }

    /// Returns true if libmpv has a new frame ready to draw.
    pub fn poll_needs_render(&self) -> bool {
        let guard = self.render_ctx.lock();
        let Some(rctx) = *guard else {
            return false;
        };
        let flagged = self.needs_render.swap(false, Ordering::AcqRel);
        if !flagged {
            return false;
        }
        // SAFETY: `rctx` remains valid for the full duration of the held `render_ctx` guard.
        let flags = unsafe { (self.lib.render_context_update)(rctx) };
        (flags & MPV_RENDER_UPDATE_FRAME) != 0
    }

    /// Renders the current video frame (with subtitles/libass/shaders) into an OpenGL FBO.
    pub fn render_to_fbo(&self, fbo_id: i32, width: i32, height: i32, flip_y: bool) {
        let guard = self.render_ctx.lock();
        let Some(rctx) = *guard else {
            return;
        };
        let mut fbo = mpv_opengl_fbo {
            fbo: fbo_id,
            w: width.max(1),
            h: height.max(1),
            internal_format: glow::RGBA8 as i32,
        };
        let mut flip: i32 = if flip_y { 1 } else { 0 };
        let mut params = [
            mpv_render_param {
                type_: MPV_RENDER_PARAM_OPENGL_FBO,
                data: &mut fbo as *mut mpv_opengl_fbo as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_FLIP_Y,
                data: &mut flip as *mut i32 as *mut c_void,
            },
            mpv_render_param {
                type_: MPV_RENDER_PARAM_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        // SAFETY: Caller guarantees the GL context is current, `fbo_id` is valid, and `render_ctx`
        // guard prevents concurrent destruction.
        unsafe {
            let _ = (self.lib.render_context_render)(rctx, params.as_mut_ptr());
        }
    }

    pub fn report_swap(&self) {
        let guard = self.render_ctx.lock();
        if let Some(rctx) = *guard {
            // SAFETY: Must be invoked on the GL thread after buffer swap/paint; guard prevents free.
            unsafe {
                (self.lib.render_context_report_swap)(rctx);
            }
        }
    }

    pub fn has_gl_context(&self) -> bool {
        self.render_ctx.lock().is_some()
    }

    pub fn is_d3d11_wid(&self) -> bool {
        self.d3d11_wid
    }

    /// Displays a crisp native OSD message directly over the D3D11 video surface.
    pub fn show_osd_text(&self, text: &str, duration_ms: u32) {
        if !self.d3d11_wid || text.is_empty() {
            return;
        }
        let ms = duration_ms.to_string();
        self.command_async(&["show-text", text, &ms]);
    }

    /// Updates a persistent ASS OSD overlay (e.g. live Stats HUD) over the D3D11 child HWND.
    pub fn set_osd_hud(&self, id: i32, text: &str) {
        if !self.d3d11_wid {
            return;
        }
        let id_s = id.to_string();
        let ass = format!(
            "{{\\an7\\fs16\\fnMicrosoft YaHei UI\\bord1.2\\shad0\\3c&H101216&\\1c&HE6EAF2&\\pos(18,16)}}{}",
            escape_ass_text(text)
        );
        self.command_async(&["osd-overlay", &id_s, "ass-events", &ass, "0", "0", "0", "no"]);
    }

    pub fn clear_osd_hud(&self, id: i32) {
        if !self.d3d11_wid {
            return;
        }
        let id_s = id.to_string();
        self.command_async(&["osd-overlay", &id_s, "none", ""]);
    }

    /// Configures mpv's native A-B loop points (`None` clears that endpoint).
    /// Endpoints are automatically ordered so `ab-loop-a <= ab-loop-b`.
    pub fn set_ab_loop(&self, a: Option<f64>, b: Option<f64>) {
        let (a, b) = match (a, b) {
            (Some(va), Some(vb)) if va > vb => (Some(vb), Some(va)),
            other => other,
        };
        let a_str = a
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "no".to_string());
        let b_str = b
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "no".to_string());
        self.set_string("ab-loop-a", &a_str);
        self.set_string("ab-loop-b", &b_str);
    }

    /// Returns true once if a fatal hardware decode error was observed since the last call.
    pub fn take_hwdec_error(&self) -> bool {
        self.hwdec_error.swap(false, Ordering::AcqRel)
    }

    pub fn cached_time_pos(&self) -> Option<f64> {
        self.prop_cache.lock().time_pos
    }

    pub fn cached_duration(&self) -> Option<f64> {
        self.prop_cache.lock().duration
    }

    pub fn cached_paused(&self) -> Option<bool> {
        self.prop_cache.lock().paused
    }

    pub fn cached_volume(&self) -> Option<f64> {
        self.prop_cache.lock().volume
    }

    pub fn cached_muted(&self) -> Option<bool> {
        self.prop_cache.lock().muted
    }

    pub fn cached_eof_reached(&self) -> Option<bool> {
        self.prop_cache.lock().eof_reached
    }

    pub fn cached_seekable(&self) -> Option<bool> {
        self.prop_cache.lock().seekable
    }

    /// Marks the render context dirty so paused frames immediately redraw after subtitle/video changes.
    /// In native D3D11 `wid` mode (`vo=gpu-next`), `needs_render` is unused, so issue a throttled
    /// zero-offset exact seek while paused (only for seekable media) to force an immediate composite.
    pub fn force_render(&self) {
        self.needs_render.store(true, Ordering::Release);
        if self.d3d11_wid
            && self.get_flag("pause").unwrap_or(false)
            && self.get_flag("seekable").unwrap_or(false)
        {
            let mut last = self.last_paused_refresh.lock();
            let now = std::time::Instant::now();
            if last
                .map(|t| now.duration_since(t) >= std::time::Duration::from_millis(80))
                .unwrap_or(true)
            {
                *last = Some(now);
                self.command_async(&["seek", "0", "relative", "exact"]);
            }
        }
    }

    /// Unthrottled paused-frame refresh for discrete subtitle/track toggles (seekable media only).
    pub fn force_render_now(&self) {
        self.needs_render.store(true, Ordering::Release);
        if self.d3d11_wid
            && self.get_flag("pause").unwrap_or(false)
            && self.get_flag("seekable").unwrap_or(false)
        {
            *self.last_paused_refresh.lock() = Some(std::time::Instant::now());
            self.command_async(&["seek", "0", "relative", "exact"]);
        }
    }

    fn error_string(&self, code: i32) -> String {
        // SAFETY: `mpv_error_string` returns a static NUL-terminated string.
        unsafe {
            let p = (self.lib.error_string)(code);
            if p.is_null() {
                format!("error {code}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }

    fn observe_property_typed(&self, reply_userdata: u64, name: &str, format: i32) {
        if let Ok(cname) = CString::new(name) {
            // SAFETY: Valid handle and NUL-terminated property name.
            unsafe {
                let rc = (self.lib.observe_property)(
                    self.handle,
                    reply_userdata,
                    cname.as_ptr(),
                    format,
                );
                if rc < 0 {
                    log::warn!("mpv observe_property {name} failed: {}", self.error_string(rc));
                }
            }
        }
    }

    pub fn set_option_string(&self, name: &str, value: &str) -> Result<()> {
        let cname = CString::new(name)?;
        let cval = CString::new(value)?;
        // SAFETY: Valid handle and NUL-terminated strings.
        let rc = unsafe { (self.lib.set_option_string)(self.handle, cname.as_ptr(), cval.as_ptr()) };
        if rc < 0 {
            anyhow::bail!("设置选项 {name}={value} 失败: {}", self.error_string(rc));
        }
        Ok(())
    }

    pub fn set_string(&self, name: &str, value: &str) {
        let Ok(cname) = CString::new(name) else {
            return;
        };
        let Ok(cval) = CString::new(value) else {
            return;
        };
        // SAFETY: Valid handle and NUL-terminated strings.
        let rc = unsafe { (self.lib.set_property_string)(self.handle, cname.as_ptr(), cval.as_ptr()) };
        if rc < 0 {
            log::warn!("mpv set {name}={value} failed: {}", self.error_string(rc));
        } else if name == "hwdec" {
            *self.last_hwdec.lock() = Some(value.to_string());
        }
    }

    pub fn set_flag(&self, name: &str, value: bool) {
        let Ok(cname) = CString::new(name) else {
            return;
        };
        let mut flag: i32 = if value { 1 } else { 0 };
        // SAFETY: `MPV_FORMAT_FLAG` expects a pointer to `c_int`.
        let rc = unsafe {
            (self.lib.set_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut flag as *mut i32 as *mut c_void,
            )
        };
        if rc < 0 {
            log::warn!("mpv set_flag {name}={value} failed: {}", self.error_string(rc));
        }
    }

    pub fn set_i64(&self, name: &str, value: i64) {
        let Ok(cname) = CString::new(name) else {
            return;
        };
        let mut v = value;
        // SAFETY: `MPV_FORMAT_INT64` expects a pointer to `i64`.
        let rc = unsafe {
            (self.lib.set_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_INT64,
                &mut v as *mut i64 as *mut c_void,
            )
        };
        if rc < 0 {
            log::warn!("mpv set_i64 {name}={value} failed: {}", self.error_string(rc));
        }
    }

    pub fn set_f64(&self, name: &str, value: f64) {
        let Ok(cname) = CString::new(name) else {
            return;
        };
        let mut v = value;
        // SAFETY: `MPV_FORMAT_DOUBLE` expects a pointer to `f64`.
        let rc = unsafe {
            (self.lib.set_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut v as *mut f64 as *mut c_void,
            )
        };
        if rc < 0 {
            log::warn!("mpv set_f64 {name}={value} failed: {}", self.error_string(rc));
        }
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let cname = CString::new(name).ok()?;
        // SAFETY: Returned pointer must be released with `mpv_free`.
        unsafe {
            let p = (self.lib.get_property_string)(self.handle, cname.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.lib.free)(p as *mut c_void);
            Some(s)
        }
    }

    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let cname = CString::new(name).ok()?;
        let mut v: i32 = 0;
        // SAFETY: `MPV_FORMAT_FLAG` writes a `c_int`.
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut v as *mut i32 as *mut c_void,
            )
        };
        if rc >= 0 { Some(v != 0) } else { None }
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let cname = CString::new(name).ok()?;
        let mut v: i64 = 0;
        // SAFETY: `MPV_FORMAT_INT64` writes an `i64`.
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_INT64,
                &mut v as *mut i64 as *mut c_void,
            )
        };
        if rc >= 0 { Some(v) } else { None }
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let cname = CString::new(name).ok()?;
        let mut v: f64 = 0.0;
        // SAFETY: `MPV_FORMAT_DOUBLE` writes an `f64`.
        let rc = unsafe {
            (self.lib.get_property)(
                self.handle,
                cname.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut v as *mut f64 as *mut c_void,
            )
        };
        if rc >= 0 { Some(v) } else { None }
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let cargs: Vec<CString> = args
            .iter()
            .map(|s| CString::new(*s))
            .collect::<std::result::Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = cargs.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: `cargs` outlives the call and `ptrs` is NULL-terminated.
        let rc = unsafe { (self.lib.command)(self.handle, ptrs.as_ptr()) };
        if rc < 0 {
            let msg = self.error_string(rc);
            *self.last_error.lock() = Some(format!("命令 {:?} 失败: {msg}", args));
            anyhow::bail!("命令失败: {msg}");
        }
        Ok(())
    }

    pub fn command_async(&self, args: &[&str]) {
        let Ok(cargs): std::result::Result<Vec<CString>, _> =
            args.iter().map(|s| CString::new(*s)).collect()
        else {
            return;
        };
        let mut ptrs: Vec<*const c_char> = cargs.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: libmpv copies command arguments before returning from `command_async`.
        unsafe {
            let _ = (self.lib.command_async)(self.handle, 0, ptrs.as_ptr());
        }
    }

    /// Non-blocking drain of pending mpv events (bounded per frame to avoid UI stalls).
    pub fn drain_events(&self) -> Vec<MpvEvent> {
        let mut events = Vec::new();
        for _ in 0..MAX_EVENTS_PER_DRAIN {
            // SAFETY: Timeout 0.0 is non-blocking; returned pointer is owned by mpv until next call.
            let ev_ptr = unsafe { (self.lib.wait_event)(self.handle, 0.0) };
            if ev_ptr.is_null() {
                break;
            }
            // SAFETY: `ev_ptr` is non-null and valid until next `wait_event`.
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_NONE {
                break;
            }
            match ev.event_id {
                MPV_EVENT_SHUTDOWN => events.push(MpvEvent::Shutdown),
                MPV_EVENT_START_FILE => events.push(MpvEvent::StartFile),
                MPV_EVENT_FILE_LOADED => events.push(MpvEvent::FileLoaded),
                MPV_EVENT_VIDEO_RECONFIG => events.push(MpvEvent::VideoReconfig),
                MPV_EVENT_AUDIO_RECONFIG => events.push(MpvEvent::AudioReconfig),
                MPV_EVENT_PLAYBACK_RESTART => events.push(MpvEvent::PlaybackRestart),
                MPV_EVENT_SEEK => events.push(MpvEvent::Seek),
                MPV_EVENT_END_FILE => {
                    let reason = if !ev.data.is_null() {
                        // SAFETY: For `MPV_EVENT_END_FILE`, `ev.data` points to `mpv_event_end_file`.
                        let ef = unsafe { &*(ev.data as *const mpv_event_end_file) };
                        let err_code = if ef.error != 0 { ef.error } else { ev.error };
                        mpv_end_file_reason_to_enum(ef.reason, err_code, self)
                    } else if ev.error != 0 {
                        EndFileReason::Error(self.error_string(ev.error))
                    } else {
                        EndFileReason::Other(-1)
                    };
                    events.push(MpvEvent::EndFile(reason));
                }
                MPV_EVENT_PROPERTY_CHANGE => {
                    if !ev.data.is_null() {
                        // SAFETY: For `MPV_EVENT_PROPERTY_CHANGE`, `ev.data` points to `mpv_event_property`.
                        let prop = unsafe { &*(ev.data as *const mpv_event_property) };
                        self.record_observed_property(ev.reply_userdata, prop);
                        let name = observed_prop_name(ev.reply_userdata)
                            .map(str::to_string)
                            .or_else(|| {
                                (!prop.name.is_null()).then(|| unsafe {
                                    CStr::from_ptr(prop.name).to_string_lossy().into_owned()
                                })
                            });
                        if let Some(name) = name {
                            events.push(MpvEvent::PropertyChanged(name));
                        }
                    }
                }
                MPV_EVENT_LOG_MESSAGE => {
                    if !ev.data.is_null() {
                        // SAFETY: For `MPV_EVENT_LOG_MESSAGE`, `ev.data` points to `mpv_event_log_message`.
                        let lm = unsafe { &*(ev.data as *const mpv_event_log_message) };
                        let prefix = if lm.prefix.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(lm.prefix) }
                                .to_string_lossy()
                                .into_owned()
                        };
                        let level = if lm.level.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(lm.level) }
                                .to_string_lossy()
                                .into_owned()
                        };
                        let text = if lm.text.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(lm.text) }
                                .to_string_lossy()
                                .trim()
                                .to_string()
                        };
                        if is_hwdec_fatal_log(&level, &prefix, &text) {
                            self.hwdec_error.store(true, Ordering::Release);
                        }
                        if !text.is_empty() {
                            let line = format!("[{level}] {prefix}: {text}");
                            let mut logs = self.last_log.lock();
                            if logs.back().map(|l| l.as_str()) != Some(line.as_str()) {
                                logs.push_back(line);
                                if logs.len() > 80 {
                                    logs.pop_front();
                                }
                            }
                        }
                        events.push(MpvEvent::Log {
                            level,
                            prefix,
                            text,
                        });
                    }
                }
                _ => {}
            }
        }
        events
    }

    fn record_observed_property(&self, id: u64, prop: &mpv_event_property) {
        let mut cache = self.prop_cache.lock();
        if prop.data.is_null() {
            match id {
                PROP_PAUSE => cache.paused = None,
                PROP_TIME_POS => cache.time_pos = None,
                PROP_DURATION => cache.duration = None,
                PROP_VOLUME => cache.volume = None,
                PROP_MUTE => cache.muted = None,
                PROP_EOF_REACHED => cache.eof_reached = None,
                PROP_SEEKABLE => cache.seekable = None,
                PROP_SID => cache.sid = None,
                PROP_SECONDARY_SID => cache.secondary_sid = None,
                PROP_SUB_VISIBILITY => cache.sub_visibility = None,
                PROP_SECONDARY_SUB_VISIBILITY => cache.secondary_sub_visibility = None,
                PROP_AID => cache.aid = None,
                PROP_VID => cache.vid = None,
                _ => {}
            }
            return;
        }
        // SAFETY: `prop.data` matches `prop.format` as guaranteed by libmpv.
        unsafe {
            match (id, prop.format) {
                (PROP_PAUSE, MPV_FORMAT_FLAG) => cache.paused = Some(*(prop.data as *const i32) != 0),
                (PROP_TIME_POS, MPV_FORMAT_DOUBLE) => cache.time_pos = Some(*(prop.data as *const f64)),
                (PROP_DURATION, MPV_FORMAT_DOUBLE) => cache.duration = Some(*(prop.data as *const f64)),
                (PROP_VOLUME, MPV_FORMAT_DOUBLE) => cache.volume = Some(*(prop.data as *const f64)),
                (PROP_MUTE, MPV_FORMAT_FLAG) => cache.muted = Some(*(prop.data as *const i32) != 0),
                (PROP_EOF_REACHED, MPV_FORMAT_FLAG) => {
                    cache.eof_reached = Some(*(prop.data as *const i32) != 0)
                }
                (PROP_SEEKABLE, MPV_FORMAT_FLAG) => {
                    cache.seekable = Some(*(prop.data as *const i32) != 0)
                }
                (PROP_SID, MPV_FORMAT_INT64) => cache.sid = Some(*(prop.data as *const i64)),
                (PROP_SECONDARY_SID, MPV_FORMAT_INT64) => {
                    cache.secondary_sid = Some(*(prop.data as *const i64))
                }
                (PROP_SUB_VISIBILITY, MPV_FORMAT_FLAG) => {
                    cache.sub_visibility = Some(*(prop.data as *const i32) != 0)
                }
                (PROP_SECONDARY_SUB_VISIBILITY, MPV_FORMAT_FLAG) => {
                    cache.secondary_sub_visibility = Some(*(prop.data as *const i32) != 0)
                }
                (PROP_AID, MPV_FORMAT_INT64) => cache.aid = Some(*(prop.data as *const i64)),
                (PROP_VID, MPV_FORMAT_INT64) => cache.vid = Some(*(prop.data as *const i64)),
                _ => {}
            }
        }
    }

    // --- High-level playback helpers ---

    pub fn load_file(&self, path_or_url: &str, start_time: Option<f64>) -> Result<()> {
        {
            let mut cache = self.prop_cache.lock();
            cache.time_pos = None;
            cache.duration = None;
            cache.eof_reached = None;
            cache.seekable = None;
        }
        if let Some(t) = start_time.filter(|&v| v > 2.0) {
            let opt = format!("start={t:.1}");
            self.command(&["loadfile", path_or_url, "replace", "0", &opt])
        } else {
            self.command(&["loadfile", path_or_url, "replace"])
        }
    }

    pub fn add_subtitle(&self, path: &Path, select: bool) -> Result<()> {
        let mode = if select { "select" } else { "auto" };
        let p = path.to_string_lossy();
        self.command(&["sub-add", &p, mode])
    }

    pub fn seek_absolute(&self, time: f64) {
        let t = format!("{:.3}", time.max(0.0));
        self.command_async(&["seek", &t, "absolute", "exact"]);
    }

    pub fn seek_relative(&self, delta: f64) {
        let d = format!("{delta:.2}");
        self.command_async(&["seek", &d, "relative"]);
    }

    pub fn frame_step(&self) {
        self.command_async(&["frame-step"]);
    }

    pub fn frame_back_step(&self) {
        self.command_async(&["frame-back-step"]);
    }

    pub fn screenshot(&self, include_subs: bool, format: &str, dir: &str) -> Result<String> {
        let mode = if include_subs { "subtitles" } else { "video" };
        let trimmed_dir = dir.trim();
        if !trimmed_dir.is_empty() {
            let dir_path = Path::new(trimmed_dir);
            std::fs::create_dir_all(dir_path)
                .map_err(|e| anyhow::anyhow!("无法创建截图目录 {trimmed_dir}: {e}"))?;
            let probe = dir_path.join(format!(".kinolux_write_test_{}", std::process::id()));
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&probe)
                .map_err(|e| anyhow::anyhow!("截图目录不可写 {trimmed_dir}: {e}"))?;
            let _ = std::fs::remove_file(&probe);
            self.set_string_result("screenshot-directory", trimmed_dir)
                .map_err(|e| anyhow::anyhow!("设置截图目录失败: {e}"))?;
        }
        self.set_string_result("screenshot-format", format)
            .map_err(|e| anyhow::anyhow!("设置截图格式失败: {e}"))?;
        self.command(&["screenshot", mode])?;
        Ok(if trimmed_dir.is_empty() {
            "截图已保存至当前目录".to_string()
        } else {
            format!("截图已保存至 {trimmed_dir}")
        })
    }

    pub fn tracks(&self) -> Vec<TrackInfo> {
        let Some(json) = self.get_string("track-list") else {
            return Vec::new();
        };
        serde_json::from_str(&json).unwrap_or_default()
    }

    pub fn chapters(&self) -> Vec<ChapterInfo> {
        let Some(json) = self.get_string("chapter-list") else {
            return Vec::new();
        };
        serde_json::from_str(&json).unwrap_or_default()
    }

    pub fn audio_devices(&self) -> Vec<AudioDeviceInfo> {
        let Some(json) = self.get_string("audio-device-list") else {
            return Vec::new();
        };
        serde_json::from_str(&json).unwrap_or_default()
    }

    pub fn stats(&self) -> MediaStats {
        MediaStats {
            video_codec: self.get_string("video-codec").unwrap_or_default(),
            video_format: self.get_string("video-params/pixelformat").unwrap_or_default(),
            hwdec_current: self.get_string("hwdec-current").unwrap_or_default(),
            width: self.get_i64("width").unwrap_or(0),
            height: self.get_i64("height").unwrap_or(0),
            video_out_w: self.get_i64("video-out-params/w").unwrap_or(0),
            video_out_h: self.get_i64("video-out-params/h").unwrap_or(0),
            container_fps: self.get_f64("container-fps").unwrap_or(0.0),
            estimated_vf_fps: self.get_f64("estimated-vf-fps").unwrap_or(0.0),
            display_fps: self.get_f64("display-fps").unwrap_or(0.0),
            video_bitrate: self.get_f64("video-bitrate").unwrap_or(0.0),
            audio_codec: self.get_string("audio-codec-name").unwrap_or_default(),
            audio_bitrate: self.get_f64("audio-bitrate").unwrap_or(0.0),
            audio_samplerate: self.get_i64("audio-params/samplerate").unwrap_or(0),
            audio_channels: self.get_string("audio-params/channel-count").unwrap_or_default(),
            dropped_frames: self.get_i64("frame-drop-count").unwrap_or(0),
            decoder_dropped_frames: self.get_i64("decoder-frame-drop-count").unwrap_or(0),
            av_sync: self.get_f64("avsync").unwrap_or(0.0),
            colormatrix: self.get_string("video-params/colormatrix").unwrap_or_default(),
            primaries: self.get_string("video-params/primaries").unwrap_or_default(),
            vo_name: self.get_string("current-vo").unwrap_or_default(),
        }
    }

    /// Applies all video adjustment settings to libmpv.
    pub fn apply_video_config(&self, v: &VideoConfig) {
        self.set_i64("brightness", v.brightness as i64);
        self.set_i64("contrast", v.contrast as i64);
        self.set_i64("saturation", v.saturation as i64);
        self.set_i64("gamma", v.gamma as i64);
        self.set_i64("hue", v.hue as i64);
        self.set_f64("sharpen", v.sharpen as f64);

        self.set_flag("deband", v.deband);
        self.set_i64("deband-iterations", v.deband_iterations as i64);
        self.set_f64("deband-threshold", v.deband_threshold as f64);
        self.set_f64("deband-range", v.deband_range as f64);
        self.set_f64("deband-grain", v.deband_grain as f64);

        self.set_string("deinterlace", &v.deinterlace);
        self.set_string("video-aspect-override", &v.aspect);
        self.set_i64("video-rotate", (v.rotate as i64).rem_euclid(360));
        self.set_f64("video-zoom", v.zoom as f64);
        self.set_f64("video-pan-x", v.pan_x as f64);
        self.set_f64("video-pan-y", v.pan_y as f64);

        let target_hwdec = if self.d3d11_wid && v.hwdec == "auto-copy-safe" {
            "d3d11va"
        } else {
            &v.hwdec
        };
        self.set_hwdec_dedup(target_hwdec);
        self.set_string("scale", &v.scale);
        self.set_string("tone-mapping", &v.tone_mapping);
        if v.target_peak > 0 {
            self.set_i64("target-peak", v.target_peak as i64);
        } else {
            self.set_string("target-peak", "auto");
        }

        // Apply shaders individually via `change-list` so Windows filenames containing `;` stay intact.
        self.apply_glsl_shaders(&v.active_shaders);
        self.set_string("glsl-shader-opts", &v.shader_opts.build_opts_string());
    }

    fn set_hwdec_dedup(&self, hwdec: &str) {
        let mut last = self.last_hwdec.lock();
        if last.as_deref() == Some(hwdec) {
            return;
        }
        match self.set_string_result("hwdec", hwdec) {
            Ok(()) => *last = Some(hwdec.to_string()),
            Err(e) => log::warn!("mpv set hwdec={hwdec} failed: {e}"),
        }
    }

    fn apply_glsl_shaders(&self, shaders: &[String]) {
        let existing: Vec<String> = shaders
            .iter()
            .filter(|p| {
                let ok = Path::new(p.as_str()).exists();
                if !ok {
                    log::warn!("skipping missing GLSL shader: {p}");
                }
                ok
            })
            .cloned()
            .collect();

        let mut last = self.last_shaders.lock();
        if last.as_ref() == Some(&existing) {
            return;
        }
        if let Err(e) = self.command(&["change-list", "glsl-shaders", "clr", ""]) {
            log::warn!("failed clearing glsl-shaders: {e}");
            return;
        }
        for path in &existing {
            if let Err(e) = self.command(&["change-list", "glsl-shaders", "append", path]) {
                log::warn!("failed appending glsl-shader {path}: {e}");
                *last = None;
                return;
            }
        }
        *last = Some(existing);
    }

    /// Rebuilds the combined video filter chain: RTX VSR/HDR (`d3d11vpp`), flip, denoise, optional VapourSynth AI script.
    pub fn apply_video_filters(&self, v: &VideoConfig, vs_script: Option<&Path>) {
        self.apply_video_filters_with_rtx(v, None, vs_script, 0, 0);
    }

    /// Full filter chain builder supporting native zero-copy `d3d11vpp` RTX Video Super Resolution & RTX HDR.
    pub fn apply_video_filters_with_rtx(
        &self,
        v: &VideoConfig,
        ai: Option<&AiInterpConfig>,
        vs_script: Option<&Path>,
        src_w: i64,
        src_h: i64,
    ) {
        let mut filters = Vec::new();

        // Zero-copy NVIDIA RTX Video Super Resolution & RTX Video HDR via D3D11 video processor.
        // Skip when VapourSynth RIFE is actively running (VS downloads frames to CPU/CUDA and runs first).
        // Respect explicit user / error-fallback hwdec choices (`no`, `d3d11va-copy`, `nvdec-copy`, etc.).
        let allows_d3d11va = v.hwdec == "auto-copy-safe" || v.hwdec == "d3d11va";
        if self.d3d11_wid && vs_script.is_none() && allows_d3d11va && self.is_d3d11vpp_supported() {
            if let Some(ai_cfg) = ai {
                if let Some(vpp) = build_d3d11vpp_filter(ai_cfg, src_w, src_h) {
                    self.set_hwdec_dedup("d3d11va");
                    filters.push(vpp);
                }
            }
        }

        if v.flip_h {
            filters.push("hflip".to_string());
        }
        if v.flip_v {
            filters.push("vflip".to_string());
        }
        if v.denoise > 0.05 {
            let l = v.denoise * 4.0;
            let c = v.denoise * 3.0;
            filters.push(format!("lavfi=[hqdn3d={l:.1}:{c:.1}:{l:.1}:{c:.1}]"));
        }
        if let Some(script) = vs_script {
            let normalized = script.to_string_lossy().replace('\\', "/");
            filters.push(format!(
                "vapoursynth=file={}",
                escape_mpv_length_prefix(&normalized)
            ));
        }
        let joined = filters.join(",");
        let mut last_vf = self.last_vf.lock();
        if last_vf.as_deref() != Some(joined.as_str()) {
            match self.set_string_result("vf", &joined) {
                Ok(()) => *last_vf = Some(joined),
                Err(e) => log::warn!("mpv set vf={joined} failed: {e}"),
            }
        }
    }

    /// Applies dual audio track mixing with independent volume sliders (uses `normalize=0` so
    /// adjusting one track never ducks the other). Pass `sec_aid <= 0` or `sec_aid == pri_aid` to disable.
    pub fn apply_dual_audio_mix(&self, pri_aid: i64, sec_aid: i64, pri_vol: f32, sec_vol: f32) {
        if pri_aid <= 0 || sec_aid <= 0 || pri_aid == sec_aid {
            self.set_string("lavfi-complex", "");
            if pri_aid > 0 {
                self.set_i64("aid", pri_aid);
            }
            return;
        }
        let pv = pri_vol.clamp(0.0, 2.0);
        let sv = sec_vol.clamp(0.0, 2.0);
        let graph = format!(
            "[aid{pri_aid}]volume={pv:.2}[lum_a1];[aid{sec_aid}]volume={sv:.2}[lum_a2];[lum_a1][lum_a2]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0[ao]"
        );
        self.set_string("lavfi-complex", &graph);
    }

    pub fn apply_audio_config(&self, a: &AudioConfig) {
        self.set_f64("volume", a.volume);
        self.set_flag("mute", a.muted);
        self.set_f64("audio-delay", a.delay);
        self.set_flag("audio-pitch-correction", a.pitch_correction);
        self.set_string("audio-channels", &a.channels);
        let dev = if a.device.trim().is_empty() {
            "auto"
        } else {
            a.device.trim()
        };
        {
            let mut last_dev = self.last_audio_device.lock();
            if last_dev.as_deref() != Some(dev) {
                match self.set_string_result("audio-device", dev) {
                    Ok(()) => *last_dev = Some(dev.to_string()),
                    Err(e) => log::warn!("mpv set audio-device={dev} failed: {e}"),
                }
            }
        }
        let af = a.build_af_string();
        let mut last_af = self.last_af.lock();
        if last_af.as_deref() != Some(af.as_str()) {
            match self.set_string_result("af", &af) {
                Ok(()) => *last_af = Some(af),
                Err(e) => log::warn!("mpv set af={af} failed: {e}"),
            }
        }
    }

    pub fn apply_subtitle_config(&self, s: &SubtitleConfig) {
        self.set_flag("sub-visibility", s.visible);
        self.set_flag("secondary-sub-visibility", s.visible && s.secondary_visible);
        self.set_f64("sub-delay", s.delay);
        self.set_f64("secondary-sub-delay", s.secondary_delay);
        self.set_f64("sub-scale", s.scale);
        self.set_i64("sub-pos", s.pos as i64);
        self.set_i64("secondary-sub-pos", s.secondary_pos as i64);
        self.set_i64("sub-margin-x", s.margin_x as i64);
        self.set_i64("sub-margin-y", s.margin_y as i64);
        self.set_flag("sub-ass-scale-with-window", s.scale_by_window);
        if !s.font.trim().is_empty() {
            self.set_string("sub-font", s.font.trim());
        }
        self.set_i64("sub-font-size", s.font_size as i64);
        self.set_flag("sub-bold", s.bold);
        self.set_flag("sub-italic", s.italic);
        self.set_string("sub-color", &rgba_to_mpv_hex(s.color));
        self.set_string("sub-border-color", &rgba_to_mpv_hex(s.border_color));
        self.set_f64("sub-border-size", s.border_size as f64);
        self.set_string("sub-shadow-color", &rgba_to_mpv_hex(s.shadow_color));
        self.set_f64("sub-shadow-offset", s.shadow_offset as f64);
        self.set_string("sub-back-color", &rgba_to_mpv_hex(s.back_color));
        self.set_string("sub-ass-override", &s.ass_override);
        // Companion subtitle auto-loading is handled by `KinoluxApp::auto_load_companion_subtitles`
        // so non-UTF-8 files (GB18030/Big5/Shift-JIS) are always transcoded cleanly without duplicates.
        self.set_string("sub-auto", "no");
        self.set_string("sub-codepage", &s.codepage);
        self.set_f64("sub-blur", s.blur as f64);
        self.set_f64("sub-speed", s.speed);
        self.set_flag("sub-fix-timing", s.fix_timing);
        self.set_flag("sub-scale-by-window", s.scale_by_window);
        self.set_flag("sub-use-margins", s.use_margins);
    }

    pub fn apply_ai_interp(&self, ai: &AiInterpConfig, video: &VideoConfig) {
        self.apply_ai_interp_with_dims(ai, video, 0, 0);
    }

    pub fn apply_ai_interp_with_dims(
        &self,
        ai: &AiInterpConfig,
        video: &VideoConfig,
        src_w: i64,
        src_h: i64,
    ) {
        match ai.mode {
            InterpMode::Off => {
                self.set_flag("interpolation", false);
                self.set_string("video-sync", "audio");
                self.apply_video_filters_with_rtx(video, Some(ai), None, src_w, src_h);
            }
            InterpMode::SmoothMotion => {
                self.set_string("video-sync", "display-resample");
                self.set_flag("interpolation", true);
                self.set_string("tscale", &ai.tscale);
                self.set_f64("interpolation-threshold", ai.interpolation_threshold);
                self.apply_video_filters_with_rtx(video, Some(ai), None, src_w, src_h);
            }
        }
    }

    /// Returns cached status of whether libmpv supports `d3d11vpp` (for NVIDIA RTX VSR & RTX Video HDR).
    pub fn is_d3d11vpp_supported(&self) -> bool {
        let mut cached = self.d3d11vpp_supported.lock();
        if let Some(v) = *cached {
            return v;
        }
        let v = self.query_supports_d3d11vpp();
        *cached = Some(v);
        v
    }

    /// Queries libmpv whether `d3d11vpp` (for NVIDIA RTX VSR & RTX Video HDR) is compiled in.
    pub fn supports_d3d11vpp(&self) -> bool {
        self.is_d3d11vpp_supported()
    }

    fn query_supports_d3d11vpp(&self) -> bool {
        self.get_string("option-info/vf/choices")
            .or_else(|| self.get_string("vf-help"))
            .map(|h| h.to_ascii_lowercase().contains("d3d11vpp"))
            .unwrap_or(false)
    }

    #[allow(dead_code)]
    pub fn reset_last_error(&self) {
        *self.last_error.lock() = None;
    }

    pub fn set_string_result(&self, name: &str, value: &str) -> Result<()> {
        let cname = CString::new(name)?;
        let cval = CString::new(value)?;
        // SAFETY: Valid handle and NUL-terminated strings.
        let rc = unsafe { (self.lib.set_property_string)(self.handle, cname.as_ptr(), cval.as_ptr()) };
        if rc < 0 {
            anyhow::bail!("{}", self.error_string(rc));
        }
        Ok(())
    }

    pub fn is_valid(&self) -> bool {
        !self.handle.is_null()
    }
}

fn observed_prop_name(id: u64) -> Option<&'static str> {
    match id {
        PROP_PAUSE => Some("pause"),
        PROP_TIME_POS => Some("time-pos"),
        PROP_DURATION => Some("duration"),
        PROP_VOLUME => Some("volume"),
        PROP_MUTE => Some("mute"),
        PROP_EOF_REACHED => Some("eof-reached"),
        PROP_SEEKABLE => Some("seekable"),
        PROP_TRACK_LIST => Some("track-list"),
        PROP_CHAPTER_LIST => Some("chapter-list"),
        PROP_SID => Some("sid"),
        PROP_SECONDARY_SID => Some("secondary-sid"),
        PROP_SUB_VISIBILITY => Some("sub-visibility"),
        PROP_SECONDARY_SUB_VISIBILITY => Some("secondary-sub-visibility"),
        PROP_AID => Some("aid"),
        PROP_VID => Some("vid"),
        _ => None,
    }
}

fn is_hwdec_fatal_log(level: &str, prefix: &str, text: &str) -> bool {
    let lvl = level.to_ascii_lowercase();
    if lvl != "error" && lvl != "fatal" && lvl != "warn" {
        return false;
    }
    let p = prefix.to_ascii_lowercase();
    let t = text.to_ascii_lowercase();
    let hw_ctx = p.contains("hwdec")
        || p.contains("d3d11")
        || p.contains("nvdec")
        || p.contains("cuda")
        || p.contains("dxva2")
        || t.contains("hwdec")
        || t.contains("d3d11va")
        || t.contains("nvdec")
        || t.contains("dxva2")
        || t.contains("hardware decod");
    if !hw_ctx {
        return false;
    }
    if lvl == "error" || lvl == "fatal" {
        return true;
    }
    t.contains("falling back")
        || t.contains("device lost")
        || t.contains("device removed")
        || t.contains("failed to")
        || t.contains("cannot create")
        || t.contains("not supported")
}

/// Escapes a value using mpv's length-prefixed `%len%value` syntax.
pub(crate) fn escape_mpv_length_prefix(value: &str) -> String {
    format!("%{}%{value}", value.len())
}

/// Neutralizes ASS override braces and converts newlines to `\N` for `osd-overlay ass-events`.
pub(crate) fn escape_ass_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "")
        .replace('{', "｛")
        .replace('}', "｝")
        .replace('\n', "\\N")
}

/// Builds the upstream-compatible `d3d11vpp` filter string for NVIDIA RTX VSR and RTX Video HDR.
/// Returns `None` if neither enhancement should engage for the current video dimensions.
pub fn build_d3d11vpp_filter(ai: &AiInterpConfig, src_w: i64, src_h: i64) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let long_side = src_w.max(src_h);
    let short_side = src_w.min(src_h);
    let should_vsr = ai.rtx_vsr_enabled
        && (!ai.rtx_vsr_auto
            || src_w <= 0
            || src_h <= 0
            || (long_side < 3600 && short_side < 2000));

    if should_vsr {
        let scale = ai.rtx_vsr_scale.clamp(1.2, 2.5);
        parts.push(format!("scale={scale:.2}"));
        parts.push("scaling-mode=nvidia".to_string());
    }
    if ai.rtx_hdr_enabled {
        parts.push("nvidia-true-hdr".to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("d3d11vpp={}", parts.join(":")))
    }
}

fn mpv_end_file_reason_to_enum(reason: i32, error: i32, player: &MpvPlayer) -> EndFileReason {
    match reason {
        ffi::MPV_END_FILE_REASON_EOF => EndFileReason::Eof,
        ffi::MPV_END_FILE_REASON_STOP => EndFileReason::Stop,
        ffi::MPV_END_FILE_REASON_QUIT => EndFileReason::Quit,
        ffi::MPV_END_FILE_REASON_ERROR => EndFileReason::Error(player.error_string(error)),
        ffi::MPV_END_FILE_REASON_REDIRECT => EndFileReason::Redirect,
        other => EndFileReason::Other(other),
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.destroy_gl();
        if !self.handle.is_null() {
            // SAFETY: Clear wakeup callback before destroying handle so no callback fires during/after free.
            unsafe {
                (self.lib.set_wakeup_callback)(self.handle, None, std::ptr::null_mut());
                (self.lib.terminate_destroy)(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
        let _ = self._wakeup_cb_ctx.lock().take();
    }
}

// Re-export helper for tests/diagnostics.
#[allow(dead_code)]
pub fn mpv_format_constants_ok() -> bool {
    MPV_FORMAT_STRING == 1 && MPV_FORMAT_FLAG == 3 && MPV_FORMAT_INT64 == 4 && MPV_FORMAT_DOUBLE == 5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{subtitle_cache_dir, AiInterpConfig, AudioConfig, InterpMode, SubtitleConfig, VideoConfig};
    use crate::media::prepare_external_subtitle;

    #[test]
    fn real_libmpv_multiformat_and_subtitle_integration() {
        let dll = Path::new("runtime/libmpv-2.dll");
        let mkv = Path::new("test_media/kinolux_demo_multitrack.mkv");
        let mp4 = Path::new("test_media/kinolux_demo_movtext.mp4");
        let webm = Path::new("test_media/kinolux_demo_vtt.webm");
        let gbk_srt = Path::new("test_media/test_gb18030.srt");
        if !dll.exists() || !mkv.exists() {
            println!("Skipping libmpv integration test (runtime/test_media missing)");
            return;
        }

        let ctx = egui::Context::default();
        let player = MpvPlayer::new(ctx).expect("MpvPlayer should load runtime/libmpv-2.dll");
        assert!(player.api_version.0 >= 2);
        println!("Loaded {} API {}.{}", player.dll_path, player.api_version.0, player.api_version.1);

        // Apply rich video/audio/subtitle/AI configs.
        let mut vc = VideoConfig::default();
        vc.apply_preset("电影");
        vc.deband = true;
        vc.flip_h = true;
        player.apply_video_config(&vc);

        let mut ac = AudioConfig::default();
        ac.eq_enabled = true;
        ac.apply_eq_preset("重低音");
        ac.normalize = true;
        player.apply_audio_config(&ac);

        let sc = SubtitleConfig::default();
        player.apply_subtitle_config(&sc);

        let mut ai = AiInterpConfig::default();
        ai.mode = InterpMode::SmoothMotion;
        ai.tscale = "oversample".to_string();
        player.apply_ai_interp(&ai, &vc);

        // Helper to wait for FileLoaded event.
        let wait_loaded = |p: &MpvPlayer| -> bool {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            while std::time::Instant::now() < deadline {
                for ev in p.drain_events() {
                    if matches!(ev, MpvEvent::FileLoaded) {
                        return true;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            false
        };

        // 1. Multi-track MKV (2 audio + 2 embedded subs: ASS + SRT + 3 chapters)
        player.load_file(&mkv.canonicalize().unwrap().to_string_lossy(), None).unwrap();
        assert!(wait_loaded(&player), "MKV failed to load");
        let tracks = player.tracks();
        let chapters = player.chapters();
        let audio_cnt = tracks.iter().filter(|t| t.kind == "audio").count();
        let sub_cnt = tracks.iter().filter(|t| t.kind == "sub").count();
        println!("MKV tracks: audio={audio_cnt} sub={sub_cnt} chapters={}", chapters.len());
        assert_eq!(audio_cnt, 2, "Expected 2 audio tracks in MKV");
        assert!(sub_cnt >= 2, "Expected >= 2 embedded subtitle tracks in MKV");
        assert!(tracks.iter().any(|t| t.codec == "ass"), "Missing ASS subtitle");
        assert!(tracks.iter().any(|t| t.codec == "subrip"), "Missing SRT subtitle");
        assert_eq!(chapters.len(), 3, "Expected 3 chapters in MKV");

        // Enable dual subtitles (ASS primary + SRT secondary).
        player.set_i64("sid", 1);
        player.set_i64("secondary-sid", 2);
        assert_eq!(player.get_i64("sid"), Some(1));
        assert_eq!(player.get_i64("secondary-sid"), Some(2));

        // Add external GB18030 Chinese SRT via auto-transcode pipeline.
        if gbk_srt.exists() {
            let (utf8_path, enc) = prepare_external_subtitle(gbk_srt, &subtitle_cache_dir());
            println!("GB18030 transcode: {} -> {}", enc.unwrap_or_default(), utf8_path.display());
            player.add_subtitle(&utf8_path, true).expect("add external GB18030 sub");
            std::thread::sleep(std::time::Duration::from_millis(120));
            let after_sub_cnt = player.tracks().iter().filter(|t| t.kind == "sub").count();
            assert!(after_sub_cnt >= sub_cnt + 1, "External sub track did not attach");
        }

        // 2. MP4 with embedded MOV_TEXT subtitle
        if mp4.exists() {
            player.load_file(&mp4.canonicalize().unwrap().to_string_lossy(), None).unwrap();
            assert!(wait_loaded(&player), "MP4 failed to load");
            let mp4_tracks = player.tracks();
            assert!(
                mp4_tracks.iter().any(|t| t.kind == "sub" && t.codec.contains("mov_text")),
                "Missing mov_text subtitle in MP4: {:?}",
                mp4_tracks.iter().map(|t| (&t.kind, &t.codec)).collect::<Vec<_>>()
            );
            println!("MP4 mov_text verified OK");
        }

        // 3. WebM VP9/Opus with embedded WebVTT subtitle
        if webm.exists() {
            player.load_file(&webm.canonicalize().unwrap().to_string_lossy(), None).unwrap();
            assert!(wait_loaded(&player), "WebM failed to load");
            let webm_tracks = player.tracks();
            assert!(
                webm_tracks.iter().any(|t| t.kind == "sub" && t.codec.contains("webvtt")),
                "Missing webvtt subtitle in WebM: {:?}",
                webm_tracks.iter().map(|t| (&t.kind, &t.codec)).collect::<Vec<_>>()
            );
            println!("WebM webvtt verified OK");
        }

        let devs = player.audio_devices();
        assert!(!devs.is_empty(), "Expected at least auto audio device");
        println!("Audio devices: {}", devs.len());
        assert!(player.supports_d3d11vpp(), "Expected d3d11vpp in libmpv");
    }

    #[test]
    fn builds_d3d11vpp_rtx_filter_correctly() {
        let mut ai = AiInterpConfig::default();
        ai.rtx_vsr_enabled = true;
        ai.rtx_vsr_auto = true;
        ai.rtx_vsr_scale = 2.0;
        ai.rtx_hdr_enabled = false;
        // 1080p triggers auto VSR
        assert_eq!(
            build_d3d11vpp_filter(&ai, 1920, 1080),
            Some("d3d11vpp=scale=2.00:scaling-mode=nvidia".to_string())
        );
        // Native 4K skips auto VSR
        assert_eq!(build_d3d11vpp_filter(&ai, 3840, 2160), None);
        // Combined VSR + RTX Video HDR
        ai.rtx_hdr_enabled = true;
        assert_eq!(
            build_d3d11vpp_filter(&ai, 1280, 720),
            Some("d3d11vpp=scale=2.00:scaling-mode=nvidia:nvidia-true-hdr".to_string())
        );
        // Native 4K with RTX HDR only
        assert_eq!(
            build_d3d11vpp_filter(&ai, 3840, 2160),
            Some("d3d11vpp=nvidia-true-hdr".to_string())
        );
        // Portrait 1080p triggers auto VSR; portrait 4K skips auto VSR
        ai.rtx_hdr_enabled = false;
        assert_eq!(
            build_d3d11vpp_filter(&ai, 1080, 1920),
            Some("d3d11vpp=scale=2.00:scaling-mode=nvidia".to_string())
        );
        assert_eq!(build_d3d11vpp_filter(&ai, 2160, 3840), None);
    }

    #[test]
    fn escape_ass_text_neutralizes_braces_and_newlines() {
        let raw = "FPS: 60\r\n{\\c&H0000FF&}Injected}\nEnd";
        assert_eq!(
            escape_ass_text(raw),
            "FPS: 60\\N｛\\c&H0000FF&｝Injected｝\\NEnd"
        );
    }

    #[test]
    fn escape_mpv_length_prefix_uses_byte_length() {
        let p = "C:/Videos/a'b,c=d/script.vpy";
        assert_eq!(
            escape_mpv_length_prefix(p),
            format!("%{}%{p}", p.len())
        );
        let utf8 = "C:/视频/插帧.vpy";
        assert_eq!(
            escape_mpv_length_prefix(utf8),
            format!("%{}%{utf8}", utf8.len())
        );
    }
}
