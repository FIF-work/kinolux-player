//! Main `KinoluxApp` orchestrating `libmpv`, OpenGL FBO video surface, UI chrome, shortcuts, and background jobs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, CursorIcon, Pos2, Rect, ResizeDirection, Stroke, Vec2, ViewportCommand};
use eframe::glow::{self, HasContext};
use parking_lot::Mutex;
use walkdir::WalkDir;

use crate::ai_interp::{probe_capabilities, GpuInfo};
use crate::i18n::{self, is_en, tr};
use crate::config::{
    config_dir, default_shortcuts, flush_config_saves, format_key_name, load_config,
    save_config, save_config_async, shortcut_label_zh, shortcut_order, subtitle_cache_dir,
    take_last_load_warning, AppConfig, Bookmark, FullscreenBarMode, InspectorTab, InterpMode,
    RecentEntry, RepeatMode, ThemeMode,
};
use crate::media::{
    classify_path, display_name, find_companion_subtitles, is_playable_media_deep,
    is_subtitle_file, is_url, load_m3u, natural_cmp, normalize_media_input,
    prepare_external_subtitle_with_codepage, save_m3u, MediaKind, AUDIO_EXTENSIONS,
    PLAYLIST_EXTENSIONS, SUBTITLE_EXTENSIONS, VIDEO_EXTENSIONS,
};
use crate::mpv::{AudioDeviceInfo, ChapterInfo, EndFileReason, MediaStats, MpvEvent, MpvPlayer, TrackInfo};

use super::controls::{
    dock_rect_for, format_speed, render_bottom_dock, render_osd_toast, render_stats_hud,
    render_top_bar, set_hud_rtx_supported, set_seekbar_bookmarks, set_shortcut_hints,
    ControlAction, DockState, ShortcutHints, TopBarState, BOTTOM_BAR_HEIGHT, MAX_VOLUME,
    TOPBAR_CONTROLS_W, TOPBAR_HEIGHT,
};
use super::empty_state::{render_empty_state, EmptyAction};
use super::inspector::{render_inspector, InspectorAction, InspectorState};
use super::library::{
    render_library, scan_library_dirs_cancelable, LibraryAction, LibraryItem, LibraryViewState,
};
use super::theme::{apply_theme, install_fonts, pal, CANVAS_BLACK, DRAWER_WIDTH, RADIUS_LG, RADIUS_MD, RADIUS_SM};
use super::seek_preview::SeekPreviewCache;
use super::thumbs::ThumbCache;

/// Offscreen OpenGL framebuffer that receives `libmpv` frames before blitting to the UI viewport.
struct VideoSurface {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    width: i32,
    height: i32,
}

impl VideoSurface {
    fn ensure_size(
        slot: &mut Option<Self>,
        gl: &glow::Context,
        w: i32,
        h: i32,
    ) -> Option<(glow::Framebuffer, i32, i32)> {
        let w = w.max(1);
        let h = h.max(1);
        let needs_recreate = match slot {
            Some(s) => s.width != w || s.height != h,
            None => true,
        };
        if needs_recreate {
            if let Some(old) = slot.take() {
                // SAFETY: GL context is current; releasing previous texture and framebuffer.
                unsafe {
                    gl.delete_framebuffer(old.fbo);
                    gl.delete_texture(old.tex);
                }
            }
            // SAFETY: GL context is current; creating RGBA8 color attachment for libmpv.
            unsafe {
                let fbo = gl.create_framebuffer().ok()?;
                let tex = gl.create_texture().ok()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(tex),
                    0,
                );
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                *slot = Some(Self { fbo, tex, width: w, height: h });
            }
        }
        slot.as_ref().map(|s| (s.fbo, s.width, s.height))
    }

    fn destroy(slot: &mut Option<Self>, gl: &glow::Context) {
        if let Some(old) = slot.take() {
            // SAFETY: GL context is current during exit teardown.
            unsafe {
                gl.delete_framebuffer(old.fbo);
                gl.delete_texture(old.tex);
            }
        }
    }
}

enum DialogResult {
    OpenFiles(Vec<PathBuf>),
    OpenFolder(PathBuf),
    AddLibraryFolder(PathBuf),
    AddSubtitle(PathBuf),
    AddCustomShader(PathBuf),
    ImportPlaylist(PathBuf),
    ExportPlaylist(PathBuf),
    PickScreenshotDir(PathBuf),
}

enum StartupMsg {
    GpuReady(GpuInfo, crate::nvidia_drs::NvidiaEnhanceStatus, Option<String>),
    DrsActionDone {
        status: crate::nvidia_drs::NvidiaEnhanceStatus,
        toast: String,
    },
    LibraryReady {
        gen: u64,
        items: Vec<LibraryItem>,
        skipped: usize,
        toast: bool,
    },
}

pub struct KinoluxApp {
    cfg: AppConfig,
    mpv: Option<Arc<MpvPlayer>>,
    mpv_init_error: Option<String>,
    surface: Arc<Mutex<Option<VideoSurface>>>,

    // Live media state
    current_file: Option<String>,
    media_title: String,
    paused: bool,
    position: f64,
    duration: f64,
    tracks: Vec<TrackInfo>,
    chapters: Vec<ChapterInfo>,
    audio_devices: Vec<AudioDeviceInfo>,
    stats: MediaStats,
    current_sid: i64,
    current_sec_sid: i64,
    current_aid: i64,
    current_sec_aid: i64,
    current_vid: i64,

    // Playlist & loops
    playlist: Vec<String>,
    playlist_index: Option<usize>,
    playlist_filter: String,
    bookmark_draft: String,
    loop_a: Option<f64>,
    loop_b: Option<f64>,

    // UI chrome state
    hwnd: isize,
    video_win: Option<crate::win_native::VideoChildWindow>,
    d3d11vpp_supported: bool,
    session_force_swdec: bool,
    pending_single_click: Option<Instant>,
    last_prevent_sleep: bool,
    last_child_size: (i32, i32),
    fullscreen: bool,
    saved_win_state: Option<crate::win_native::SavedWindowState>,
    fullscreen_phys_size: Option<(i32, i32)>,
    maximized: bool,
    last_pointer_move: Instant,
    last_pointer_pos: Option<Pos2>,
    last_stats_poll: Instant,
    last_config_save: Instant,
    toast_text: String,
    toast_until: Option<Instant>,
    url_dialog_open: bool,
    url_input: String,
    library_open: bool,
    library_items: Vec<LibraryItem>,
    library_search: String,
    library_view: LibraryViewState,
    thumbs: ThumbCache,
    seek_preview: SeekPreviewCache,
    manual_bar_visible: bool,
    shortcuts_dialog_open: bool,
    rebinding_shortcut: Option<String>,
    last_theme_check: Instant,
    config_dirty: bool,
    force_repaint_frames: u8,
    initial_file: Option<String>,
    initial_loaded: bool,

    // NVIDIA AI interpolation & driver settings state
    gpu: GpuInfo,
    nv_status: crate::nvidia_drs::NvidiaEnhanceStatus,
    last_speed_repeat: Instant,
    last_vol_repeat: Instant,
    last_seek_repeat: Instant,
    last_frame_repeat: Instant,
    rng_state: u64,
    loaded_sub_sources: Vec<String>,

    // Non-blocking native file dialogs (prevents Win32 message-loop reentrancy crashes)
    dialog_tx: Sender<DialogResult>,
    dialog_rx: Receiver<DialogResult>,
    dialog_open: Arc<AtomicBool>,
    startup_tx: Sender<StartupMsg>,
    startup_rx: Receiver<StartupMsg>,
    library_scan_gen: u64,
    library_scan_cancel: Option<Arc<AtomicBool>>,
    cached_mpv_logs: Vec<String>,
    last_mpv_log_len: usize,
    url_focus_pending: bool,
}

impl KinoluxApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<String>) -> Self {
        install_fonts(&cc.egui_ctx);
        let mut cfg = load_config();
        i18n::set_language(cfg.ui.language);
        apply_theme(&cc.egui_ctx, cfg.ui.theme_mode);

        // Capture native Win32 HWND for guaranteed taskbar icon binding and instant HTCAPTION drag.
        let hwnd: isize = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().ok().map(|h| h.as_raw()) {
                Some(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            }
        };
        if hwnd != 0 {
            crate::win_native::apply_window_icon(hwnd);
            crate::win_native::apply_rounded_corners(hwnd, true);
            crate::win_native::try_allow_drag_drop_uipi(hwnd);
        }
        // Always start with the inspector drawer closed unless explicitly opened via CLI flags.
        cfg.ui.panel_open = false;
        // Honor optional startup UI flags (--panel, --tab <name>, --stats).
        {
            let mut args = std::env::args().skip(1);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--panel" => cfg.ui.panel_open = true,
                    "--stats" => cfg.ui.show_stats = true,
                    "--tab" => {
                        if let Some(name) = args.next() {
                            cfg.ui.panel_open = true;
                            cfg.ui.active_tab = match name.to_ascii_lowercase().as_str() {
                                "video" => InspectorTab::Video,
                                "audio" => InspectorTab::Audio,
                                "subtitle" | "sub" => InspectorTab::Subtitle,
                                "ai" | "interp" => InspectorTab::AiInterp,
                                "playlist" | "list" => InspectorTab::Playlist,
                                "settings" | "set" => InspectorTab::Settings,
                                _ => cfg.ui.active_tab,
                            };
                        }
                    }
                    _ => {}
                }
            }
        }
        let playlist = if cfg.playback.remember_playlist {
            cfg.last_playlist.clone()
        } else {
            Vec::new()
        };

        let mut mpv_init_error = None;
        let mut video_win: Option<crate::win_native::VideoChildWindow> = None;

        // Prefer native zero-copy D3D11 child HWND (`wid`) on Windows for RTX VSR & RTX Video HDR.
        // Falls back seamlessly to OpenGL FBO (`vo=libmpv`) if disabled or initialization fails.
        let mpv = if cfg.ai_interp.use_native_d3d11 && hwnd != 0 {
            if let Some(vw) = crate::win_native::VideoChildWindow::create(hwnd, cc.egui_ctx.clone())
            {
                match MpvPlayer::new_wid(cc.egui_ctx.clone(), vw.hwnd()) {
                    Ok(player) => {
                        video_win = Some(vw);
                        player.apply_video_config(&cfg.video);
                        player.apply_audio_config(&cfg.audio);
                        player.apply_subtitle_config(&cfg.subtitle);
                        player.set_f64("speed", cfg.playback.speed);
                        Some(Arc::new(player))
                    }
                    Err(err) => {
                        log::warn!("原生 D3D11 wid 初始化失败，回退至 OpenGL 模式: {err}");
                        drop(vw);
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let mpv = match mpv {
            Some(p) => Some(p),
            None => match MpvPlayer::new(cc.egui_ctx.clone()) {
                Ok(player) => {
                    if let Some(get_proc) = cc.get_proc_address.as_ref() {
                        if let Err(err) = player.init_gl(get_proc, cc.egui_ctx.clone()) {
                            log::error!("初始化 OpenGL 渲染上下文失败: {err}");
                            mpv_init_error = Some(if is_en() {
                        format!("OpenGL renderer init failed: {err}")
                    } else {
                        format!("OpenGL 渲染初始化失败: {err}")
                    });
                        }
                    }
                    player.apply_video_config(&cfg.video);
                    player.apply_audio_config(&cfg.audio);
                    player.apply_subtitle_config(&cfg.subtitle);
                    player.set_f64("speed", cfg.playback.speed);
                    Some(Arc::new(player))
                }
                Err(err) => {
                    log::error!("初始化 libmpv 失败: {err}");
                    mpv_init_error = Some(err.to_string());
                    None
                }
            },
        };

        let d3d11vpp_supported = mpv
            .as_ref()
            .map(|p| p.supports_d3d11vpp())
            .unwrap_or(false);

        let gpu = GpuInfo {
            display_hz: if hwnd != 0 {
                crate::ai_interp::query_monitor_refresh_rate(hwnd)
            } else {
                60
            },
            ..Default::default()
        };
        let nv_status = crate::nvidia_drs::NvidiaEnhanceStatus::default();

        if let Some(ref p) = mpv {
            p.apply_ai_interp(&cfg.ai_interp, &cfg.video);
        }

        if cfg.ui.always_on_top {
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        }

        let audio_devices = mpv
            .as_ref()
            .map(|p| p.audio_devices())
            .unwrap_or_default();

        // Offload expensive GPU/DRS probing, cache pruning & recursive library scanning off the
        // UI startup path so the player window opens instantaneously.
        let (startup_tx, startup_rx) = mpsc::channel();
        {
            let tx = startup_tx.clone();
            let ctx_cl = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let mut info = probe_capabilities();
                if hwnd != 0 {
                    info.display_hz = crate::ai_interp::query_monitor_refresh_rate(hwnd);
                }
                let status = crate::nvidia_drs::query_status();
                let _ = tx.send(StartupMsg::GpuReady(info, status, None));
                ctx_cl.request_repaint();
                crate::config::prune_cache_dir(
                    &crate::config::thumbs_cache_dir(),
                    64 * 1024 * 1024,
                );
                crate::config::prune_cache_dir(&subtitle_cache_dir(), 16 * 1024 * 1024);
            });
        }
        let (library_scan_gen, library_scan_cancel): (u64, Option<Arc<AtomicBool>>) =
            if !cfg.library_dirs.is_empty() {
                let dirs = cfg.library_dirs.clone();
                let tx = startup_tx.clone();
                let ctx_cl = cc.egui_ctx.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let cancel_cl = Arc::clone(&cancel);
                std::thread::spawn(move || {
                    let (items, skipped) = scan_library_dirs_cancelable(&dirs, &cancel_cl);
                    if !cancel_cl.load(Ordering::Relaxed) {
                        let _ = tx.send(StartupMsg::LibraryReady {
                            gen: 1,
                            items,
                            skipped,
                            toast: false,
                        });
                        ctx_cl.request_repaint();
                    }
                });
                (1, Some(cancel))
            } else {
                (0, None)
            };

        let init_warning = take_last_load_warning();
        let library_items = Vec::new();
        let (dialog_tx, dialog_rx) = mpsc::channel();

        Self {
            cfg,
            mpv,
            mpv_init_error,
            surface: Arc::new(Mutex::new(None)),
            current_file: None,
            media_title: String::new(),
            paused: true,
            position: 0.0,
            duration: 0.0,
            tracks: Vec::new(),
            chapters: Vec::new(),
            audio_devices,
            stats: MediaStats::default(),
            current_sid: 0,
            current_sec_sid: 0,
            current_aid: 0,
            current_sec_aid: 0,
            current_vid: 0,
            playlist,
            playlist_index: None,
            playlist_filter: String::new(),
            bookmark_draft: String::new(),
            loop_a: None,
            loop_b: None,
            hwnd,
            video_win,
            d3d11vpp_supported,
            session_force_swdec: false,
            pending_single_click: None,
            last_prevent_sleep: false,
            last_child_size: (0, 0),
            fullscreen: false,
            saved_win_state: None,
            fullscreen_phys_size: None,
            maximized: false,
            last_pointer_move: Instant::now(),
            last_pointer_pos: None,
            last_stats_poll: Instant::now(),
            last_config_save: Instant::now(),
            toast_text: init_warning.clone().unwrap_or_default(),
            toast_until: init_warning.map(|_| Instant::now() + Duration::from_secs(5)),
            url_dialog_open: false,
            url_input: String::new(),
            library_open: false,
            library_items,
            library_search: String::new(),
            library_view: LibraryViewState::default(),
            thumbs: ThumbCache::default(),
            seek_preview: SeekPreviewCache::default(),
            manual_bar_visible: true,
            shortcuts_dialog_open: false,
            rebinding_shortcut: None,
            last_theme_check: Instant::now(),
            config_dirty: false,
            force_repaint_frames: 0,
            initial_file,
            initial_loaded: false,
            gpu,
            nv_status,
            last_speed_repeat: Instant::now() - Duration::from_secs(1),
            last_vol_repeat: Instant::now() - Duration::from_secs(1),
            last_seek_repeat: Instant::now() - Duration::from_secs(1),
            last_frame_repeat: Instant::now() - Duration::from_secs(1),
            rng_state: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64 ^ 0x9E37_79B9_7F4A_7C15)
                .unwrap_or(0xCAFE_BABE_1234_5678),
            loaded_sub_sources: Vec::new(),
            dialog_tx,
            dialog_rx,
            dialog_open: Arc::new(AtomicBool::new(false)),
            startup_tx,
            startup_rx,
            library_scan_gen,
            library_scan_cancel,
            cached_mpv_logs: Vec::new(),
            last_mpv_log_len: 0,
            url_focus_pending: false,
        }
    }

    fn start_library_scan(&mut self, ctx: &egui::Context, toast_on_done: bool) {
        if let Some(prev_cancel) = self.library_scan_cancel.take() {
            prev_cancel.store(true, Ordering::Relaxed);
        }
        self.library_scan_gen = self.library_scan_gen.wrapping_add(1);
        let gen = self.library_scan_gen;
        let dirs = self.cfg.library_dirs.clone();
        if dirs.is_empty() {
            self.library_items.clear();
            self.library_view.invalidate_cache();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_cl = Arc::clone(&cancel);
        self.library_scan_cancel = Some(cancel);
        let tx = self.startup_tx.clone();
        let ctx_cl = ctx.clone();
        std::thread::spawn(move || {
            let (items, skipped) = scan_library_dirs_cancelable(&dirs, &cancel_cl);
            if !cancel_cl.load(Ordering::Relaxed) {
                let _ = tx.send(StartupMsg::LibraryReady {
                    gen,
                    items,
                    skipped,
                    toast: toast_on_done,
                });
                ctx_cl.request_repaint();
            }
        });
    }

    fn poll_startup_tasks(&mut self) {
        while let Ok(msg) = self.startup_rx.try_recv() {
            match msg {
                StartupMsg::GpuReady(info, status, toast) => {
                    self.gpu = info;
                    self.nv_status = status;
                    if let Some(t) = toast {
                        self.show_toast(t);
                    }
                }
                StartupMsg::DrsActionDone { status, toast } => {
                    self.nv_status = status;
                    self.show_toast(toast);
                }
                StartupMsg::LibraryReady {
                    gen,
                    items,
                    skipped,
                    toast,
                } => {
                    if gen == self.library_scan_gen {
                        let count = items.len();
                        self.library_items = items;
                        self.library_view.invalidate_cache();
                        if toast {
                            if skipped > 0 {
                                self.show_toast(if is_en() {
                                    format!("Scanned {count} media files ({skipped} inaccessible skipped)")
                                } else {
                                    format!("已扫描 {count} 部本地媒体（跳过 {skipped} 处无权限项）")
                                });
                            } else {
                                self.show_toast(if is_en() {
                                    format!("Scanned {count} media files")
                                } else {
                                    format!("已扫描 {count} 部本地媒体")
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    fn spawn_dialog<F>(&self, ctx: &egui::Context, f: F)
    where
        F: FnOnce() -> Option<DialogResult> + Send + 'static,
    {
        if self
            .dialog_open
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let tx = self.dialog_tx.clone();
        let flag = Arc::clone(&self.dialog_open);
        let ctx_cl = ctx.clone();
        std::thread::spawn(move || {
            let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
                Ok(v) => v,
                Err(_) => {
                    log::error!("Native file dialog thread panicked");
                    None
                }
            };
            flag.store(false, Ordering::Release);
            if let Some(val) = res {
                let _ = tx.send(val);
            }
            ctx_cl.request_repaint();
        });
    }

    fn poll_dialog_results(&mut self, ctx: &egui::Context) {
        let mut results = Vec::new();
        while let Ok(r) = self.dialog_rx.try_recv() {
            results.push(r);
        }
        for res in results {
            match res {
                DialogResult::OpenFiles(files) => {
                    if let Some(first) = files.first() {
                        for f in &files {
                            let s = normalize_media_input(&f.to_string_lossy());
                            if !s.is_empty() && !self.playlist.contains(&s) {
                                self.playlist.push(s);
                            }
                        }
                        self.open_path(first.to_string_lossy().into_owned(), true);
                    }
                }
                DialogResult::OpenFolder(folder) => {
                    let mut found = Vec::new();
                    for entry in WalkDir::new(folder).max_depth(6).into_iter().flatten() {
                        if entry.file_type().is_file() && is_playable_media_deep(entry.path()) {
                            found.push(normalize_media_input(&entry.path().to_string_lossy()));
                        }
                    }
                    found.sort_by(|a, b| natural_cmp(a, b));
                    if found.is_empty() {
                        self.show_toast(tr("该文件夹中未找到可播放媒体文件", "No playable media files found in folder"));
                    } else {
                        let first = found[0].clone();
                        for f in &found {
                            if !f.is_empty() && !self.playlist.contains(f) {
                                self.playlist.push(f.clone());
                            }
                        }
                        self.open_path(first, true);
                        self.show_toast(if is_en() {
                            format!("Added {} files", found.len())
                        } else {
                            format!("已添加 {} 个文件", found.len())
                        });
                    }
                }
                DialogResult::AddLibraryFolder(dir) => {
                    let s = dir.to_string_lossy().into_owned();
                    let is_new = !self.cfg.library_dirs.contains(&s);
                    if is_new {
                        self.cfg.library_dirs.push(s);
                        self.config_dirty = true;
                    }
                    self.thumbs.retry_failed();
                    self.start_library_scan(ctx, true);
                    self.show_toast(if is_new {
                        tr("正在后台扫描新目录…", "Scanning new folder in background…")
                    } else {
                        tr("目录已存在，正在重新扫描…", "Folder already exists; rescanning…")
                    });
                }
                DialogResult::AddSubtitle(p) => {
                    if is_subtitle_file(&p) || p.is_file() {
                        self.load_subtitle_file(&p);
                    }
                }
                DialogResult::AddCustomShader(p) => {
                    let s = p.to_string_lossy().into_owned();
                    let name = display_name(&s);
                    if !self.cfg.video.custom_shaders.contains(&s) {
                        self.cfg.video.custom_shaders.push(s.clone());
                    }
                    if !self.cfg.video.active_shaders.contains(&s) {
                        self.cfg.video.active_shaders.push(s);
                    }
                    if let Some(ref mpv) = self.mpv {
                        mpv.apply_video_config(&self.cfg.video);
                        mpv.force_render_now();
                    }
                    self.force_repaint_frames = 6;
                    self.show_toast(if is_en() {
                        format!("Added & enabled shader: {name}")
                    } else {
                        format!("已添加并启用滤镜: {name}")
                    });
                    self.config_dirty = true;
                }
                DialogResult::ImportPlaylist(p) => match load_m3u(&p) {
                    Ok(items) => {
                        let n = items.len();
                        self.playlist.extend(items);
                        self.show_toast(if is_en() {
                            format!("Imported {n} items")
                        } else {
                            format!("已导入 {n} 项")
                        });
                        self.config_dirty = true;
                    }
                    Err(e) => self.show_toast(if is_en() {
                        format!("Import failed: {e}")
                    } else {
                        format!("导入失败: {e}")
                    }),
                },
                DialogResult::ExportPlaylist(p) => match save_m3u(&p, &self.playlist) {
                    Ok(()) => self.show_toast(tr("播放列表已导出", "Playlist exported")),
                    Err(e) => self.show_toast(if is_en() {
                        format!("Export failed: {e}")
                    } else {
                        format!("导出失败: {e}")
                    }),
                },
                DialogResult::PickScreenshotDir(dir) => {
                    self.cfg.playback.screenshot_dir = dir.to_string_lossy().into_owned();
                    self.config_dirty = true;
                }
            }
        }
    }

    fn is_d3d11_wid(&self) -> bool {
        self.mpv
            .as_ref()
            .map(|p| p.is_d3d11_wid())
            .unwrap_or(false)
            && self.video_win.is_some()
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast_text = msg.into();
        self.toast_until = Some(Instant::now() + Duration::from_millis(1900));
    }

    fn poll_video_child_events(&mut self, ctx: &egui::Context) {
        let events = match self.video_win {
            Some(ref vw) => vw.drain_events(),
            None => return,
        };
        for ev in events {
            match ev {
                crate::win_native::VideoWinEvent::MouseMoved => {
                    self.last_pointer_move = Instant::now();
                }
                crate::win_native::VideoWinEvent::SingleClick => {
                    self.last_pointer_move = Instant::now();
                    // Dismiss open speed popup before treating video click as play/pause toggle.
                    let speed_open = ctx.data(|d| {
                        d.get_temp::<bool>(egui::Id::new("kinolux_speed_popup_open"))
                            .unwrap_or(false)
                    });
                    if speed_open {
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("kinolux_speed_popup_open"), false);
                            d.insert_temp::<Option<Rect>>(
                                egui::Id::new("kinolux_speed_popup_rect"),
                                None,
                            );
                        });
                    } else {
                        self.pending_single_click =
                            Some(Instant::now() + Duration::from_millis(190));
                    }
                }
                crate::win_native::VideoWinEvent::DoubleClick => {
                    self.pending_single_click = None;
                    self.last_pointer_move = Instant::now();
                    self.toggle_fullscreen(ctx);
                }
                crate::win_native::VideoWinEvent::Wheel(delta) => {
                    self.adjust_volume(if delta > 0 {
                        self.cfg.playback.wheel_volume_step
                    } else {
                        -self.cfg.playback.wheel_volume_step
                    });
                }
                crate::win_native::VideoWinEvent::KeyDown { key, shift, ctrl } => {
                    self.dispatch_shortcut_keys(&[key], shift, ctrl, ctx);
                }
                crate::win_native::VideoWinEvent::DroppedFiles(paths) => {
                    self.handle_incoming_paths(paths.into_iter().map(PathBuf::from).collect());
                }
            }
        }
        if let Some(deadline) = self.pending_single_click {
            if Instant::now() >= deadline {
                self.pending_single_click = None;
                self.toggle_play();
            } else {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
    }

    fn open_path(&mut self, raw_path_or_url: String, add_to_playlist: bool) {
        let path_or_url = normalize_media_input(&raw_path_or_url);
        if path_or_url.is_empty() {
            return;
        }
        if !is_url(&path_or_url) && !Path::new(&path_or_url).exists() {
            self.show_toast(if is_en() {
                format!("File not found: {}", display_name(&path_or_url))
            } else {
                format!("文件不存在或无法访问: {}", display_name(&path_or_url))
            });
            return;
        }
        if self.mpv.is_none() {
            self.show_toast(tr("libmpv 未就绪，无法播放", "libmpv is not ready"));
            return;
        }
        // Always leave the 影视厅 overlay when opening a media item so playback is immediately visible.
        self.library_open = false;

        // Save resume position of previous file first.
        self.record_current_progress();

        let resume = if self.cfg.playback.resume_enabled {
            self.cfg
                .resume_positions
                .get(&path_or_url)
                .copied()
                .filter(|&t| t > 3.0)
        } else {
            None
        };

        if let Some(ref mpv) = self.mpv {
            if let Err(err) = mpv.load_file(&path_or_url, resume) {
                self.show_toast(if is_en() {
                    format!("Open failed: {err}")
                } else {
                    format!("打开失败: {err}")
                });
                return;
            }
            // Reset per-file graph and subtitle selection only AFTER load_file succeeds
            // so a failed open never corrupts the currently playing media.
            mpv.set_string("lavfi-complex", "");
            mpv.set_string("sid", "auto");
            mpv.set_string("secondary-sid", "no");
            mpv.set_ab_loop(None, None);
            mpv.set_flag("sub-visibility", self.cfg.subtitle.visible);
            mpv.set_flag(
                "secondary-sub-visibility",
                self.cfg.subtitle.visible && self.cfg.subtitle.secondary_visible,
            );
            mpv.set_flag("pause", false);
        }

        self.current_file = Some(path_or_url.clone());
        self.media_title = display_name(&path_or_url);
        self.paused = false;
        self.position = resume.unwrap_or(0.0);
        self.duration = 0.0;
        self.stats = MediaStats::default();
        self.tracks.clear();
        self.chapters.clear();
        self.loop_a = None;
        self.loop_b = None;
        self.current_sec_aid = 0;
        self.current_sec_sid = 0;
        self.loaded_sub_sources.clear();
        self.cfg.audio.dual_mix_enabled = false;
        // Restore session hwdec preference on each newly opened file.
        if self.session_force_swdec {
            self.session_force_swdec = false;
            if let Some(ref mpv) = self.mpv {
                mpv.set_string("hwdec", &self.cfg.video.hwdec);
            }
        }

        if add_to_playlist {
            if let Some(pos) = self.playlist.iter().position(|x| x == &path_or_url) {
                self.playlist_index = Some(pos);
            } else {
                self.playlist.push(path_or_url.clone());
                self.playlist_index = Some(self.playlist.len() - 1);
            }
        }

        // Update recent history.
        self.cfg.recent_files.retain(|r| r.path != path_or_url);
        self.cfg.recent_files.insert(
            0,
            RecentEntry {
                path: path_or_url.clone(),
                title: self.media_title.clone(),
                position: resume.unwrap_or(0.0),
                duration: 0.0,
            },
        );
        self.cfg.recent_files.truncate(20);
        self.config_dirty = true;

        if let Some(t) = resume {
            self.show_toast(if is_en() {
                format!("Resumed from {}", crate::media::format_time(t))
            } else {
                format!("已从 {} 续播", crate::media::format_time(t))
            });
        } else {
            self.show_toast(if is_en() {
                format!("Playing: {}", self.media_title)
            } else {
                format!("正在播放: {}", self.media_title)
            });
        }
    }

    fn load_subtitle_file(&mut self, path: &Path) {
        let Some(ref mpv) = self.mpv else {
            return;
        };
        let (target_path, enc_info) = if self.cfg.subtitle.auto_transcode_encoding {
            prepare_external_subtitle_with_codepage(
                path,
                &subtitle_cache_dir(),
                &self.cfg.subtitle.codepage,
            )
        } else {
            (path.to_path_buf(), None)
        };
        match mpv.add_subtitle(&target_path, true) {
            Ok(()) => {
                self.loaded_sub_sources
                    .push(path.to_string_lossy().to_ascii_lowercase());
                self.cfg.subtitle.visible = true;
                mpv.set_flag("sub-visibility", true);
                mpv.set_flag(
                    "secondary-sub-visibility",
                    self.cfg.subtitle.secondary_visible,
                );
                mpv.force_render_now();
                self.force_repaint_frames = 8;
                let name = display_name(&path.to_string_lossy());
                if let Some(enc) = enc_info {
                    self.show_toast(if is_en() {
                        format!("Loaded subtitle: {name} ({enc})")
                    } else {
                        format!("已加载字幕: {name} ({enc})")
                    });
                } else {
                    self.show_toast(if is_en() {
                        format!("Loaded subtitle: {name}")
                    } else {
                        format!("已加载字幕: {name}")
                    });
                }
                self.refresh_tracks();
            }
            Err(err) => {
                self.show_toast(if is_en() {
                    format!("Subtitle load failed: {err}")
                } else {
                    format!("加载字幕失败: {err}")
                });
            }
        }
    }

    fn auto_load_companion_subtitles(&mut self) {
        if self.cfg.subtitle.auto_load == "no" {
            return;
        }
        let Some(ref file) = self.current_file.clone() else {
            return;
        };
        if is_url(file) {
            return;
        }
        let video_path = Path::new(file);
        let companions = find_companion_subtitles(video_path);
        let video_stem = video_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let exact_only = self.cfg.subtitle.auto_load == "exact";

        for sub in companions {
            if exact_only {
                let sub_stem = sub
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if sub_stem != video_stem {
                    continue;
                }
            }
            let low = sub.to_string_lossy().to_ascii_lowercase();
            if self.loaded_sub_sources.iter().any(|e| e == &low) {
                continue;
            }
            let (target, _) = if self.cfg.subtitle.auto_transcode_encoding {
                prepare_external_subtitle_with_codepage(
                    &sub,
                    &subtitle_cache_dir(),
                    &self.cfg.subtitle.codepage,
                )
            } else {
                (sub.clone(), None)
            };
            if let Some(ref mpv) = self.mpv {
                if mpv.add_subtitle(&target, false).is_ok() {
                    self.loaded_sub_sources.push(low);
                }
            }
        }
    }

    fn refresh_tracks(&mut self) {
        if let Some(ref mpv) = self.mpv {
            self.tracks = mpv.tracks();
            self.chapters = mpv.chapters();
            self.current_sid = mpv.get_i64("sid").unwrap_or(0);
            self.current_sec_sid = mpv.get_i64("secondary-sid").unwrap_or(0);
            if !self.cfg.audio.dual_mix_enabled {
                self.current_aid = mpv.get_i64("aid").unwrap_or(0);
            } else if let Some(aid) = mpv.get_i64("aid").filter(|&id| id > 0) {
                self.current_aid = aid;
            }
            self.current_vid = mpv.get_i64("vid").unwrap_or(0);
        }
    }

    fn record_current_progress(&mut self) {
        let Some(ref file) = self.current_file else {
            return;
        };
        if self.duration > 5.0 {
            if self.position >= self.duration - 4.0 {
                self.cfg.resume_positions.remove(file);
            } else if self.position > 2.0 {
                self.cfg.resume_positions.insert(file.clone(), self.position);
            }
            if let Some(r) = self.cfg.recent_files.iter_mut().find(|r| &r.path == file) {
                r.position = self.position;
                r.duration = self.duration;
            }
            self.config_dirty = true;
        }
    }

    fn next_shuffle_index(&mut self) -> usize {
        let len = self.playlist.len();
        if len <= 1 {
            return 0;
        }
        let mut x = self.rng_state;
        if x == 0 {
            x = 0x9E37_79B9_7F4A_7C15;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        let cur = self.playlist_index.unwrap_or(0);
        let mut idx = (x as usize) % len;
        if idx == cur {
            idx = (idx + 1) % len;
        }
        idx
    }

    fn advance_on_eof(&mut self) {
        if self.playlist.is_empty() {
            if self.cfg.playback.repeat_mode != RepeatMode::Off && self.current_file.is_some() {
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(0.0);
                    mpv.set_flag("pause", false);
                }
                self.position = 0.0;
                self.paused = false;
            } else {
                self.paused = true;
            }
            return;
        }
        match self.cfg.playback.repeat_mode {
            RepeatMode::One => {
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(0.0);
                    mpv.set_flag("pause", false);
                }
                self.position = 0.0;
                self.paused = false;
            }
            RepeatMode::All if self.playlist.len() == 1 => {
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(0.0);
                    mpv.set_flag("pause", false);
                }
                self.position = 0.0;
                self.paused = false;
            }
            RepeatMode::Shuffle => {
                let next = self.next_shuffle_index();
                let path = self.playlist[next].clone();
                self.playlist_index = Some(next);
                self.open_path(path, false);
            }
            RepeatMode::All => {
                let cur = self.playlist_index.unwrap_or(0);
                let next = (cur + 1) % self.playlist.len();
                let path = self.playlist[next].clone();
                self.playlist_index = Some(next);
                self.open_path(path, false);
            }
            RepeatMode::Off => {
                let cur = self.playlist_index.unwrap_or(0);
                if cur + 1 < self.playlist.len() {
                    let path = self.playlist[cur + 1].clone();
                    self.playlist_index = Some(cur + 1);
                    self.open_path(path, false);
                } else {
                    self.paused = true;
                }
            }
        }
    }

    fn play_next(&mut self) {
        if self.playlist.is_empty() {
            return;
        }
        if self.playlist.len() == 1 {
            if self.cfg.playback.repeat_mode == RepeatMode::Off {
                self.show_toast(tr("当前播放列表仅有 1 个文件", "Only 1 item in playlist"));
            } else {
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(0.0);
                    mpv.set_flag("pause", false);
                }
                self.position = 0.0;
                self.paused = false;
                self.show_toast(tr("已从头播放", "Restarted from beginning"));
            }
            return;
        }
        let next = match self.cfg.playback.repeat_mode {
            RepeatMode::Shuffle => self.next_shuffle_index(),
            RepeatMode::All | RepeatMode::One => {
                let cur = self.playlist_index.unwrap_or(0);
                (cur + 1) % self.playlist.len()
            }
            RepeatMode::Off => {
                let cur = self.playlist_index.unwrap_or(0);
                if cur + 1 < self.playlist.len() {
                    cur + 1
                } else {
                    self.show_toast(tr("已是最后一个文件", "Reached end of playlist"));
                    return;
                }
            }
        };
        let path = self.playlist[next].clone();
        self.playlist_index = Some(next);
        self.open_path(path, false);
    }

    fn play_prev(&mut self) {
        if self.playlist.is_empty() {
            return;
        }
        if self.playlist.len() == 1 {
            if self.cfg.playback.repeat_mode == RepeatMode::Off {
                self.show_toast(tr("当前播放列表仅有 1 个文件", "Only 1 item in playlist"));
            } else {
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(0.0);
                    mpv.set_flag("pause", false);
                }
                self.position = 0.0;
                self.paused = false;
                self.show_toast(tr("已从头播放", "Restarted from beginning"));
            }
            return;
        }
        let prev = match self.cfg.playback.repeat_mode {
            RepeatMode::Shuffle => self.next_shuffle_index(),
            RepeatMode::All | RepeatMode::One => match self.playlist_index {
                Some(0) | None => self.playlist.len() - 1,
                Some(i) => i - 1,
            },
            RepeatMode::Off => match self.playlist_index {
                Some(i) if i > 0 => i - 1,
                _ => {
                    self.show_toast(tr("已是第一个文件", "Already at first item"));
                    return;
                }
            },
        };
        let path = self.playlist[prev].clone();
        self.playlist_index = Some(prev);
        self.open_path(path, false);
    }

    fn handle_incoming_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let mut media_paths: Vec<String> = Vec::new();
        let mut subtitle_paths: Vec<PathBuf> = Vec::new();
        let mut playlist_paths: Vec<PathBuf> = Vec::new();
        let mut skipped_unknown = 0usize;

        for path in paths {
            if path.is_dir() {
                for entry in WalkDir::new(&path).max_depth(6).into_iter().flatten() {
                    if entry.file_type().is_file() && is_playable_media_deep(entry.path()) {
                        let norm = normalize_media_input(&entry.path().to_string_lossy());
                        if !norm.is_empty() {
                            media_paths.push(norm);
                        }
                    }
                }
            } else {
                match classify_path(&path) {
                    MediaKind::Subtitle => subtitle_paths.push(path),
                    MediaKind::Playlist => playlist_paths.push(path),
                    MediaKind::Video | MediaKind::Audio => {
                        let norm = normalize_media_input(&path.to_string_lossy());
                        if !norm.is_empty() {
                            media_paths.push(norm);
                        }
                    }
                    MediaKind::Unknown => {
                        if is_playable_media_deep(&path) {
                            let norm = normalize_media_input(&path.to_string_lossy());
                            if !norm.is_empty() {
                                media_paths.push(norm);
                            }
                        } else {
                            skipped_unknown += 1;
                        }
                    }
                }
            }
        }

        // Open playlists/media FIRST so companion subtitles dropped together are NOT wiped.
        let mut opened_new = false;
        if !media_paths.is_empty() {
            media_paths.sort_by(|a, b| natural_cmp(a, b));
            let first = media_paths[0].clone();
            for p in &media_paths {
                if !self.playlist.contains(p) {
                    self.playlist.push(p.clone());
                }
            }
            self.open_path(first, true);
            opened_new = true;
        }
        for pl in playlist_paths {
            match load_m3u(&pl) {
                Ok(items) => {
                    let first = items.first().cloned();
                    for item in items {
                        if !self.playlist.contains(&item) {
                            self.playlist.push(item);
                        }
                    }
                    self.config_dirty = true;
                    if !opened_new {
                        if let Some(f) = first {
                            self.open_path(f, true);
                            opened_new = true;
                        }
                    }
                }
                Err(e) => {
                    self.show_toast(if is_en() {
                        format!("Playlist import failed: {e}")
                    } else {
                        format!("导入播放列表失败: {e}")
                    });
                }
            }
        }
        for sub in subtitle_paths {
            self.load_subtitle_file(&sub);
        }
        if !opened_new && skipped_unknown > 0 {
            self.show_toast(tr("不支持的文件格式", "Unsupported file format"));
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = dropped.into_iter().filter_map(|f| f.path).collect();
        self.handle_incoming_paths(paths);
    }

    fn poll_mpv_events(&mut self) {
        let Some(ref mpv) = self.mpv.clone() else {
            return;
        };
        let events = mpv.drain_events();
        let mut need_refresh_tracks = false;
        let mut loaded_new_file = false;
        let mut hit_eof = false;

        for ev in events {
            match ev {
                MpvEvent::FileLoaded => {
                    loaded_new_file = true;
                    need_refresh_tracks = true;
                    self.duration = mpv.get_f64("duration").unwrap_or(0.0);
                    if let Some(t) = mpv.get_string("media-title") {
                        if !t.is_empty() {
                            self.media_title = t;
                        }
                    }
                }
                MpvEvent::VideoReconfig => {
                    need_refresh_tracks = true;
                    let w = mpv.get_i64("width").unwrap_or(0);
                    let h = mpv.get_i64("height").unwrap_or(0);
                    if w > 0 && h > 0 && (w != self.stats.width || h != self.stats.height) {
                        self.stats.width = w;
                        self.stats.height = h;
                        mpv.apply_ai_interp_with_dims(&self.cfg.ai_interp, &self.cfg.video, w, h);
                    }
                }
                MpvEvent::AudioReconfig => {
                    need_refresh_tracks = true;
                }
                MpvEvent::PropertyChanged(prop) => match prop.as_str() {
                    "pause" => {
                        self.paused = mpv
                            .cached_paused()
                            .or_else(|| mpv.get_flag("pause"))
                            .unwrap_or(self.paused);
                    }
                    "time-pos" => {
                        if let Some(t) = mpv.cached_time_pos().or_else(|| mpv.get_f64("time-pos")) {
                            self.position = t;
                        }
                    }
                    "duration" => {
                        if let Some(d) = mpv.cached_duration().or_else(|| mpv.get_f64("duration")) {
                            self.duration = d;
                        }
                    }
                    "hwdec-current" => {
                        if let Some(hw) = mpv.get_string("hwdec-current") {
                            self.stats.hwdec_current = hw;
                        }
                    }
                    "track-list" | "chapter-list" | "sid" | "secondary-sid" | "aid" | "vid" => {
                        need_refresh_tracks = true;
                        self.force_repaint_frames = 6;
                    }
                    "sub-visibility" | "secondary-sub-visibility" => {
                        self.force_repaint_frames = 6;
                    }
                    _ => {}
                },
                MpvEvent::Shutdown => {
                    log::warn!("libmpv reported shutdown event");
                    self.paused = true;
                    self.show_toast(tr("播放内核已停止", "Playback engine stopped"));
                }
                MpvEvent::EndFile(reason) => match reason {
                    EndFileReason::Eof => hit_eof = true,
                    EndFileReason::Error(msg) => {
                        let low = msg.to_ascii_lowercase();
                        let is_hw_err = mpv.take_hwdec_error()
                            || low.contains("hwdec")
                            || low.contains("d3d11")
                            || low.contains("nvdec");
                        if is_hw_err && !self.session_force_swdec && self.cfg.video.hwdec != "no" {
                            // Session-only fallback: NEVER overwrite user's persistent hwdec preference.
                            self.session_force_swdec = true;
                            mpv.set_string("hwdec", "no");
                            if let Some(cur) = self.current_file.clone() {
                                let resume = (self.position > 0.5).then_some(self.position);
                                if let Err(e) = mpv.load_file(&cur, resume) {
                                    self.show_toast(if is_en() {
                                        format!("Software decode retry failed: {e}")
                                    } else {
                                        format!("软解重试失败: {e}")
                                    });
                                } else {
                                    self.show_toast(tr(
                                        "硬解异常，本次已临时切换软解重试",
                                        "Hardware decode failed; retrying with software decode for this file",
                                    ));
                                }
                            }
                        } else {
                            self.show_toast(if is_en() {
                                format!("Playback error: {msg}")
                            } else {
                                format!("播放错误: {msg}")
                            });
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        if mpv.take_hwdec_error()
            && !self.session_force_swdec
            && self.cfg.video.hwdec != "no"
            && self.current_file.is_some()
        {
            self.session_force_swdec = true;
            mpv.set_string("hwdec", "no");
            self.show_toast(tr(
                "检测到硬解报错，本次已临时切为软解",
                "Hardware decode error detected; fell back to software for this file",
            ));
        }

        if loaded_new_file {
            self.auto_load_companion_subtitles();
            self.audio_devices = mpv.audio_devices();
            if let Some(hw) = mpv.get_string("hwdec-current") {
                self.stats.hwdec_current = hw;
            }
            // Re-evaluate RTX VSR auto-scaling only once real video dimensions are known
            // (avoids tearing down and rebuilding `d3d11vpp` twice during file open).
            let w = mpv.get_i64("width").unwrap_or(0);
            let h = mpv.get_i64("height").unwrap_or(0);
            if w > 0 && h > 0 {
                self.stats.width = w;
                self.stats.height = h;
                mpv.apply_ai_interp_with_dims(&self.cfg.ai_interp, &self.cfg.video, w, h);
            }
        }
        if need_refresh_tracks {
            self.refresh_tracks();
        }
        if hit_eof {
            self.record_current_progress();
            self.advance_on_eof();
        }

        // Periodic stats polling (4 Hz, only when the Stats HUD is visible).
        if self.cfg.ui.show_stats && self.last_stats_poll.elapsed() >= Duration::from_millis(250) {
            self.last_stats_poll = Instant::now();
            if self.current_file.is_some() {
                self.stats = mpv.stats();
            }
        }
    }

    fn apply_ai_interp_now(&mut self) {
        let Some(ref mpv) = self.mpv else {
            return;
        };
        let w = self.stats.width;
        let h = self.stats.height;
        mpv.apply_ai_interp_with_dims(&self.cfg.ai_interp, &self.cfg.video, w, h);
        let mut tags = Vec::new();
        if self.is_d3d11_wid() && self.cfg.ai_interp.rtx_vsr_enabled {
            tags.push("RTX VSR");
        }
        if self.is_d3d11_wid() && self.cfg.ai_interp.rtx_hdr_enabled {
            tags.push("RTX HDR");
        }
        match self.cfg.ai_interp.mode {
            InterpMode::SmoothMotion => tags.push(tr("GPU 平滑补帧", "GPU Smooth Motion")),
            InterpMode::Off if tags.is_empty() => tags.push(tr("已关闭增强", "Enhancements off")),
            _ => {}
        }
        self.show_toast(tags.join(" + "));
        self.config_dirty = true;
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Don't hijack typing inside text inputs or while modals are open.
        if ctx.wants_keyboard_input() || self.shortcuts_dialog_open || self.url_dialog_open {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.url_dialog_open {
                    self.url_dialog_open = false;
                } else if self.shortcuts_dialog_open && self.rebinding_shortcut.is_none() {
                    self.shortcuts_dialog_open = false;
                }
            }
            return;
        }

        let (pressed_events, shift, ctrl, alt, scroll_y) = ctx.input(|i| {
            let evs: Vec<(String, bool)> = i
                .events
                .iter()
                .filter_map(|ev| match ev {
                    egui::Event::Key {
                        key, pressed: true, repeat, ..
                    } => Some((format!("{key:?}"), *repeat)),
                    _ => None,
                })
                .collect();
            (
                evs,
                i.modifiers.shift,
                i.modifiers.ctrl || i.modifiers.command,
                i.modifiers.alt,
                i.raw_scroll_delta.y,
            )
        });
        let hover_on_video = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|pos| {
                let r = ctx.screen_rect();
                let drawer_w = if self.cfg.ui.panel_open {
                    DRAWER_WIDTH.min((r.width() * 0.45).max(260.0))
                } else {
                    0.0
                };
                pos.x < r.right() - drawer_w
            })
            .unwrap_or(false);
        if scroll_y.abs() > 1.0
            && self.current_file.is_some()
            && !self.library_open
            && hover_on_video
        {
            self.adjust_volume(if scroll_y > 0.0 {
                self.cfg.playback.wheel_volume_step
            } else {
                -self.cfg.playback.wheel_volume_step
            });
        }
        if !pressed_events.is_empty() {
            let non_repeat: Vec<String> = pressed_events
                .iter()
                .filter(|(_, rep)| !*rep)
                .map(|(k, _)| k.clone())
                .collect();
            let all_keys: Vec<String> = pressed_events.into_iter().map(|(k, _)| k).collect();
            self.dispatch_shortcut_keys_ex(&all_keys, &non_repeat, shift, ctrl, alt, ctx);
        }
    }

    fn dispatch_shortcut_keys(
        &mut self,
        pressed_names: &[String],
        shift: bool,
        ctrl: bool,
        ctx: &egui::Context,
    ) {
        self.dispatch_shortcut_keys_ex(pressed_names, pressed_names, shift, ctrl, false, ctx);
    }

    fn dispatch_shortcut_keys_ex(
        &mut self,
        all_keys: &[String],
        fresh_keys: &[String],
        shift: bool,
        ctrl: bool,
        alt: bool,
        ctx: &egui::Context,
    ) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let match_in = |id: &str, list: &[String]| -> bool {
            self.cfg
                .shortcuts
                .get(id)
                .map(|b| list.iter().any(|p| p == b))
                .unwrap_or(false)
        };
        let has_fresh = |name: &str| fresh_keys.iter().any(|p| p == name);

        if ctrl && !alt && has_fresh("O") {
            self.dialog_open_files(ctx);
            return;
        }
        if ctrl && !alt && has_fresh("U") {
            self.url_dialog_open = true;
            self.url_focus_pending = true;
            return;
        }
        if alt && !ctrl && has_fresh("Enter") {
            self.toggle_fullscreen(ctx);
            return;
        }
        if has_fresh("Escape") {
            // Prioritize dismissing speed popup before exiting fullscreen or closing drawer.
            let speed_open = ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("kinolux_speed_popup_open"))
                    .unwrap_or(false)
            });
            if speed_open {
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("kinolux_speed_popup_open"), false);
                    d.insert_temp::<Option<Rect>>(egui::Id::new("kinolux_speed_popup_rect"), None);
                });
            } else if self.url_dialog_open {
                self.url_dialog_open = false;
            } else if self.fullscreen {
                self.toggle_fullscreen(ctx);
            } else if self.library_open {
                self.library_open = false;
            } else if self.cfg.ui.panel_open {
                self.cfg.ui.panel_open = false;
            }
            return;
        }

        // Repeatable actions: fresh presses respond immediately; OS auto-repeat is throttled
        // so holding speed/volume/seek/frame keys feels smooth and controllable.
        let plain = !ctrl && !alt;
        let can_repeat = |id: &str, last: &mut Instant, min_gap: Duration| -> bool {
            if match_in(id, fresh_keys) {
                *last = Instant::now();
                true
            } else if match_in(id, all_keys) && last.elapsed() >= min_gap {
                *last = Instant::now();
                true
            } else {
                false
            }
        };
        if plain && can_repeat("seek_back", &mut self.last_seek_repeat, Duration::from_millis(120)) {
            let step = if shift {
                self.cfg.playback.seek_medium
            } else {
                self.cfg.playback.seek_short
            };
            if let Some(ref mpv) = self.mpv {
                mpv.seek_relative(-step);
            }
            self.show_toast(if is_en() {
                format!("Back {step:.0}s")
            } else {
                format!("后退 {step:.0}s")
            });
            return;
        }
        if plain && can_repeat("seek_fwd", &mut self.last_seek_repeat, Duration::from_millis(120)) {
            let step = if shift {
                self.cfg.playback.seek_medium
            } else {
                self.cfg.playback.seek_short
            };
            if let Some(ref mpv) = self.mpv {
                mpv.seek_relative(step);
            }
            self.show_toast(if is_en() {
                format!("Forward {step:.0}s")
            } else {
                format!("快进 {step:.0}s")
            });
            return;
        }
        if plain && can_repeat("vol_up", &mut self.last_vol_repeat, Duration::from_millis(75)) {
            self.adjust_volume(5.0);
            return;
        }
        if plain && can_repeat("vol_down", &mut self.last_vol_repeat, Duration::from_millis(75)) {
            self.adjust_volume(-5.0);
            return;
        }
        if plain && can_repeat("speed_down", &mut self.last_speed_repeat, Duration::from_millis(180)) {
            self.set_speed((self.cfg.playback.speed - 0.1).max(0.1));
            return;
        }
        if plain && can_repeat("speed_up", &mut self.last_speed_repeat, Duration::from_millis(180)) {
            self.set_speed((self.cfg.playback.speed + 0.1).min(8.0));
            return;
        }
        if plain && can_repeat("frame_back", &mut self.last_frame_repeat, Duration::from_millis(90)) {
            if let Some(ref mpv) = self.mpv {
                mpv.frame_back_step();
                self.paused = true;
            }
            self.show_toast(tr("上一帧", "Prev frame"));
            return;
        }
        if plain && can_repeat("frame_fwd", &mut self.last_frame_repeat, Duration::from_millis(90)) {
            if let Some(ref mpv) = self.mpv {
                mpv.frame_step();
                self.paused = true;
            }
            self.show_toast(tr("下一帧", "Next frame"));
            return;
        }

        // Single-shot toggle & navigation actions (require !ctrl && !alt && !repeat).
        if !plain || fresh_keys.is_empty() {
            return;
        }
        if has_fresh("PageUp") {
            self.play_prev();
            return;
        }
        if has_fresh("PageDown") {
            self.play_next();
            return;
        }
        if !shift && self.duration > 1.0 && self.current_file.is_some() {
            for (d, name) in [
                (0, "Num0"), (1, "Num1"), (2, "Num2"), (3, "Num3"), (4, "Num4"),
                (5, "Num5"), (6, "Num6"), (7, "Num7"), (8, "Num8"), (9, "Num9"),
            ] {
                if has_fresh(name)
                    && !self.cfg.shortcuts.values().any(|v| v == name)
                {
                    let target = self.duration * (d as f64 * 0.1);
                    self.position = target;
                    if let Some(ref mpv) = self.mpv {
                        mpv.seek_absolute(target);
                        mpv.force_render();
                    }
                    self.show_toast(if is_en() {
                        format!("Seek {}%", d * 10)
                    } else {
                        format!("跳转至 {}%", d * 10)
                    });
                    return;
                }
            }
        }

        let k_taken_by_custom = self.cfg.shortcuts.values().any(|v| v == "K");
        if match_in("play_pause", fresh_keys) || (!k_taken_by_custom && has_fresh("K")) {
            self.toggle_play();
        } else if match_in("mute", fresh_keys) {
            self.toggle_mute();
        } else if match_in("fullscreen", fresh_keys) {
            self.toggle_fullscreen(ctx);
        } else if match_in("toggle_bar", fresh_keys) {
            if self.fullscreen && self.cfg.ui.fullscreen_bar_mode == FullscreenBarMode::Manual {
                self.manual_bar_visible = !self.manual_bar_visible;
                self.show_toast(if self.manual_bar_visible {
                    tr("已显示控制栏", "Controls shown")
                } else {
                    tr("已隐藏控制栏 (按 H 恢复)", "Controls hidden (press H)")
                });
            } else {
                self.show_toast(tr(
                    "仅全屏「手动 (H)」模式下可用",
                    "Available only in fullscreen Manual (H) bar mode",
                ));
            }
        } else if match_in("toggle_library", fresh_keys) {
            self.library_open = !self.library_open;
        } else if match_in("toggle_panel", fresh_keys) {
            self.cfg.ui.panel_open = !self.cfg.ui.panel_open;
        } else if match_in("toggle_playlist", fresh_keys) {
            if self.cfg.ui.panel_open && self.cfg.ui.active_tab == InspectorTab::Playlist {
                self.cfg.ui.panel_open = false;
            } else {
                self.cfg.ui.panel_open = true;
                self.cfg.ui.active_tab = InspectorTab::Playlist;
            }
        } else if match_in("toggle_stats", fresh_keys) {
            self.cfg.ui.show_stats = !self.cfg.ui.show_stats;
            self.config_dirty = true;
        } else if match_in("toggle_sub", fresh_keys) {
            self.cfg.subtitle.visible = !self.cfg.subtitle.visible;
            if let Some(ref mpv) = self.mpv {
                mpv.set_flag("sub-visibility", self.cfg.subtitle.visible);
                mpv.set_flag(
                    "secondary-sub-visibility",
                    self.cfg.subtitle.visible && self.cfg.subtitle.secondary_visible,
                );
                mpv.force_render_now();
            }
            self.force_repaint_frames = 8;
            self.show_toast(if self.cfg.subtitle.visible {
                tr("字幕已显示", "Subtitles on")
            } else {
                tr("字幕已隐藏", "Subtitles off")
            });
            self.config_dirty = true;
        } else if match_in("screenshot", fresh_keys) {
            self.take_screenshot();
        } else if match_in("speed_reset", fresh_keys) {
            self.set_speed(1.0);
        } else if match_in("loop_a", fresh_keys) && self.current_file.is_some() {
            self.loop_a = Some(self.position);
            if let Some(ref mpv) = self.mpv {
                mpv.set_ab_loop(self.loop_a, self.loop_b);
            }
            self.show_toast(if is_en() {
                format!("Loop A: {}", crate::media::format_time(self.position))
            } else {
                format!("已设 A 点: {}", crate::media::format_time(self.position))
            });
        } else if match_in("loop_b", fresh_keys) && self.current_file.is_some() {
            self.loop_b = Some(self.position);
            if let Some(ref mpv) = self.mpv {
                mpv.set_ab_loop(self.loop_a, self.loop_b);
            }
            self.show_toast(if is_en() {
                format!("Loop B: {}", crate::media::format_time(self.position))
            } else {
                format!("已设 B 点: {}", crate::media::format_time(self.position))
            });
        } else if match_in("loop_clear", fresh_keys) {
            self.loop_a = None;
            self.loop_b = None;
            if let Some(ref mpv) = self.mpv {
                mpv.set_ab_loop(None, None);
            }
            self.show_toast(tr("已清除 A-B 循环", "A-B loop cleared"));
        }
    }

    fn toggle_play(&mut self) {
        if let Some(ref mpv) = self.mpv {
            if self.current_file.is_none() {
                if let Some(first) = self.playlist.first().cloned() {
                    self.playlist_index = Some(0);
                    self.open_path(first, false);
                }
                return;
            }
            self.paused = !self.paused;
            mpv.set_flag("pause", self.paused);
            self.show_toast(if self.paused {
                tr("暂停", "Paused")
            } else {
                tr("播放", "Playing")
            });
        }
    }

    fn toggle_mute(&mut self) {
        self.cfg.audio.muted = !self.cfg.audio.muted;
        if let Some(ref mpv) = self.mpv {
            mpv.set_flag("mute", self.cfg.audio.muted);
        }
        self.show_toast(if self.cfg.audio.muted {
            tr("已静音", "Muted")
        } else {
            tr("已取消静音", "Unmuted")
        });
        self.config_dirty = true;
    }

    fn adjust_volume(&mut self, delta: f64) {
        self.cfg.audio.volume = (self.cfg.audio.volume + delta).clamp(0.0, MAX_VOLUME);
        if self.cfg.audio.muted && delta > 0.0 {
            self.cfg.audio.muted = false;
        }
        if let Some(ref mpv) = self.mpv {
            mpv.set_f64("volume", self.cfg.audio.volume);
            mpv.set_flag("mute", self.cfg.audio.muted);
        }
        self.show_toast(if is_en() {
            format!("Volume {:.0}%", self.cfg.audio.volume)
        } else {
            format!("音量 {:.0}%", self.cfg.audio.volume)
        });
        self.config_dirty = true;
    }

    fn set_speed(&mut self, speed: f64) {
        let s = (speed * 100.0).round() / 100.0;
        self.cfg.playback.speed = s.clamp(0.1, 8.0);
        if let Some(ref mpv) = self.mpv {
            mpv.set_f64("speed", self.cfg.playback.speed);
        }
        self.show_toast(if is_en() {
            format!("Speed {}", format_speed(self.cfg.playback.speed))
        } else {
            format!("倍速 {}", format_speed(self.cfg.playback.speed))
        });
        self.config_dirty = true;
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        if self.hwnd != 0 {
            self.fullscreen_phys_size = crate::win_native::set_borderless_fullscreen(
                self.hwnd,
                self.fullscreen,
                &mut self.saved_win_state,
            );
            self.force_repaint_frames = 12;
            ctx.request_repaint();
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        }
    }

    fn take_screenshot(&mut self) {
        let Some(ref mpv) = self.mpv else {
            return;
        };
        match mpv.screenshot(
            self.cfg.playback.screenshot_subtitles,
            &self.cfg.playback.screenshot_format,
            &self.cfg.playback.screenshot_dir,
        ) {
            Ok(msg) => self.show_toast(msg),
            Err(e) => self.show_toast(if is_en() {
                format!("Screenshot failed: {e}")
            } else {
                format!("截图失败: {e}")
            }),
        }
    }

    fn dialog_open_files(&mut self, ctx: &egui::Context) {
        self.spawn_dialog(ctx, || {
            let mut all_exts = Vec::new();
            all_exts.extend_from_slice(VIDEO_EXTENSIONS);
            all_exts.extend_from_slice(AUDIO_EXTENSIONS);
            rfd::FileDialog::new()
                .set_title(tr("选择视频或音频文件", "Select Video or Audio Files"))
                .add_filter(
                    tr("常见视频", "Common Videos"),
                    &[
                        "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "ts", "m2ts",
                        "rmvb", "mpg", "mpeg",
                    ],
                )
                .add_filter(tr("音频文件", "Audio Files"), AUDIO_EXTENSIONS)
                .add_filter(tr("全部支持格式", "All Supported Media"), &all_exts)
                .add_filter(tr("所有文件", "All Files"), &["*"])
                .pick_files()
                .map(DialogResult::OpenFiles)
        });
    }

    fn dialog_open_folder(&mut self, ctx: &egui::Context) {
        self.spawn_dialog(ctx, || {
            rfd::FileDialog::new()
                .set_title(tr("选择媒体文件夹", "Select Media Folder"))
                .pick_folder()
                .map(DialogResult::OpenFolder)
        });
    }

    fn dialog_add_subtitle(&mut self, ctx: &egui::Context) {
        self.spawn_dialog(ctx, || {
            rfd::FileDialog::new()
                .set_title(tr("加载外挂字幕", "Load External Subtitle"))
                .add_filter(tr("字幕文件", "Subtitle Files"), SUBTITLE_EXTENSIONS)
                .add_filter(tr("所有文件", "All Files"), &["*"])
                .pick_file()
                .map(DialogResult::AddSubtitle)
        });
    }

    fn handle_resize_borders(&self, ctx: &egui::Context) {
        if self.fullscreen || self.maximized || self.shortcuts_dialog_open || self.url_dialog_open {
            return;
        }
        let rect = ctx.screen_rect();
        let edge = 4.0;
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let left = (pos.x - rect.left()).abs() < edge;
        let right = (rect.right() - pos.x).abs() < edge;
        let top = (pos.y - rect.top()).abs() < 3.0 && pos.x < rect.right() - TOPBAR_CONTROLS_W;
        let bottom = (rect.bottom() - pos.y).abs() < edge;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        };
        if let Some(d) = dir {
            let icon = match d {
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
            };
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    fn apply_control_action(&mut self, act: ControlAction, ctx: &egui::Context) {
        match act {
            ControlAction::TogglePlay => self.toggle_play(),
            ControlAction::Prev => self.play_prev(),
            ControlAction::Next => self.play_next(),
            ControlAction::Seek(t) => {
                self.position = t;
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(t);
                    mpv.force_render();
                }
                self.force_repaint_frames = 6;
            }
            ControlAction::SetVolume(v) => {
                self.cfg.audio.volume = v.clamp(0.0, MAX_VOLUME);
                if self.cfg.audio.volume > 0.5 && self.cfg.audio.muted {
                    self.cfg.audio.muted = false;
                }
                if let Some(ref mpv) = self.mpv {
                    mpv.set_f64("volume", self.cfg.audio.volume);
                    mpv.set_flag("mute", self.cfg.audio.muted);
                }
                self.config_dirty = true;
            }
            ControlAction::ToggleMute => self.toggle_mute(),
            ControlAction::SetSpeed(s) => self.set_speed(s),
            ControlAction::OpenFile => self.dialog_open_files(ctx),
            ControlAction::Screenshot => self.take_screenshot(),
            ControlAction::ToggleLibrary => {
                self.library_open = !self.library_open;
            }
            ControlAction::ToggleSubtitles => {
                self.cfg.subtitle.visible = !self.cfg.subtitle.visible;
                if let Some(ref mpv) = self.mpv {
                    mpv.set_flag("sub-visibility", self.cfg.subtitle.visible);
                    mpv.set_flag(
                        "secondary-sub-visibility",
                        self.cfg.subtitle.visible && self.cfg.subtitle.secondary_visible,
                    );
                    mpv.force_render_now();
                }
                self.force_repaint_frames = 8;
                self.show_toast(if self.cfg.subtitle.visible {
                    tr("字幕已显示", "Subtitles on")
                } else {
                    tr("字幕已隐藏", "Subtitles off")
                });
                self.config_dirty = true;
            }
            ControlAction::ToggleInspector => {
                self.cfg.ui.panel_open = !self.cfg.ui.panel_open;
            }
            ControlAction::ToggleStats => {
                self.cfg.ui.show_stats = !self.cfg.ui.show_stats;
                self.config_dirty = true;
            }
            ControlAction::TogglePin => {
                self.cfg.ui.always_on_top = !self.cfg.ui.always_on_top;
                let lvl = if self.cfg.ui.always_on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                };
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(lvl));
                self.show_toast(if self.cfg.ui.always_on_top {
                    tr("窗口已置顶", "Pinned on top")
                } else {
                    tr("取消置顶", "Unpinned")
                });
                self.config_dirty = true;
            }
            ControlAction::ToggleFullscreen => self.toggle_fullscreen(ctx),
            ControlAction::ToggleMaximize => {
                if self.fullscreen {
                    self.toggle_fullscreen(ctx);
                } else {
                    self.maximized = !self.maximized;
                    crate::win_native::apply_rounded_corners(
                        self.hwnd,
                        !self.maximized && !self.fullscreen,
                    );
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(self.maximized));
                }
            }
            ControlAction::MinimizeWindow => {
                if self.cfg.playback.pause_on_minimize && !self.paused {
                    if let Some(ref mpv) = self.mpv {
                        mpv.set_flag("pause", true);
                    }
                    self.paused = true;
                }
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            ControlAction::CloseWindow => {
                self.record_current_progress();
                if self.cfg.playback.remember_playlist {
                    self.cfg.last_playlist = self.playlist.clone();
                }
                save_config(&self.cfg);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ControlAction::StartWindowDrag => {
                if !crate::win_native::begin_window_drag(self.hwnd) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
        }
    }

    fn apply_inspector_action(&mut self, act: InspectorAction, ctx: &egui::Context) {
        match act {
            InspectorAction::Close => self.cfg.ui.panel_open = false,
            InspectorAction::VideoChanged => {
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_video_config(&self.cfg.video);
                    mpv.force_render();
                }
                self.force_repaint_frames = 6;
                self.config_dirty = true;
            }
            InspectorAction::VideoFiltersChanged => {
                self.apply_ai_interp_now();
            }
            InspectorAction::AudioChanged => {
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_audio_config(&self.cfg.audio);
                }
                self.config_dirty = true;
            }
            InspectorAction::SubtitleChanged => {
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_subtitle_config(&self.cfg.subtitle);
                    mpv.set_flag(
                        "secondary-sub-visibility",
                        self.cfg.subtitle.visible && self.cfg.subtitle.secondary_visible,
                    );
                    mpv.force_render();
                }
                self.force_repaint_frames = 8;
                self.config_dirty = true;
            }
            InspectorAction::AiInterpChanged => self.apply_ai_interp_now(),
            InspectorAction::ConfigChanged => self.config_dirty = true,
            InspectorAction::SetNvidiaSmoothMotion(enable) => {
                let exe = std::env::current_exe()
                    .unwrap_or_else(|_| PathBuf::from("kinolux-player.exe"));
                let tx = self.startup_tx.clone();
                let ctx_cl = ctx.clone();
                let en = is_en();
                self.show_toast(tr("正在写入 NVIDIA 驱动配置…", "Applying NVIDIA driver profile…"));
                std::thread::spawn(move || {
                    let toast = match crate::nvidia_drs::set_smooth_motion(enable, &exe) {
                        Ok(()) => {
                            if enable {
                                if en {
                                    "Smooth Motion enabled; restart and enter fullscreen to activate".to_string()
                                } else {
                                    "已开启 Smooth Motion 专属配置，重启播放器并全屏生效".to_string()
                                }
                            } else if en {
                                "Smooth Motion disabled; restart player to apply".to_string()
                            } else {
                                "已关闭 Smooth Motion 专属配置，重启播放器后生效".to_string()
                            }
                        }
                        Err(e) => {
                            if en {
                                format!("Failed writing driver profile: {e}")
                            } else {
                                format!("写入驱动配置失败: {e}")
                            }
                        }
                    };
                    let status = crate::nvidia_drs::query_status();
                    let _ = tx.send(StartupMsg::DrsActionDone { status, toast });
                    ctx_cl.request_repaint();
                });
            }
            InspectorAction::SetVsrQuality(level) => {
                let tx = self.startup_tx.clone();
                let ctx_cl = ctx.clone();
                let en = is_en();
                std::thread::spawn(move || {
                    let toast = match crate::nvidia_drs::set_vsr_quality(level) {
                        Ok(true) => match level {
                            Some(q) => {
                                if en {
                                    format!("RTX VSR quality set to {q}")
                                } else {
                                    format!("RTX 超分强度已设为 {q} 档")
                                }
                            }
                            None => {
                                if en {
                                    "RTX VSR quality set to Auto".to_string()
                                } else {
                                    "RTX 超分强度已设为自动".to_string()
                                }
                            }
                        },
                        Ok(false) => {
                            if en {
                                "Elevation cancelled or incomplete".to_string()
                            } else {
                                "未完成提权或已取消修改".to_string()
                            }
                        }
                        Err(e) => {
                            if en {
                                format!("Failed changing VSR quality: {e}")
                            } else {
                                format!("调整超分强度失败: {e}")
                            }
                        }
                    };
                    let status = crate::nvidia_drs::query_status();
                    let _ = tx.send(StartupMsg::DrsActionDone { status, toast });
                    ctx_cl.request_repaint();
                });
            }
            InspectorAction::ThemeChanged => {
                apply_theme(ctx, self.cfg.ui.theme_mode);
                self.config_dirty = true;
            }
            InspectorAction::OpenShortcutsDialog => {
                self.shortcuts_dialog_open = true;
                self.rebinding_shortcut = None;
            }
            InspectorAction::SelectVideoTrack(id) => {
                if let Some(ref mpv) = self.mpv {
                    mpv.set_i64("vid", id);
                    self.current_vid = id;
                }
            }
            InspectorAction::SelectAudioTrack(id) => {
                if let Some(ref mpv) = self.mpv {
                    self.current_aid = id;
                    if self.current_sec_aid == id {
                        self.current_sec_aid = 0;
                        self.cfg.audio.dual_mix_enabled = false;
                    }
                    if self.cfg.audio.dual_mix_enabled && self.current_sec_aid > 0 {
                        mpv.apply_dual_audio_mix(
                            self.current_aid,
                            self.current_sec_aid,
                            self.cfg.audio.primary_track_vol,
                            self.cfg.audio.secondary_track_vol,
                        );
                    } else {
                        mpv.apply_dual_audio_mix(id, 0, 1.0, 0.0);
                    }
                }
            }
            InspectorAction::SelectSecondaryAudioTrack(id) => {
                if let Some(ref mpv) = self.mpv {
                    if id == 0 || id == self.current_aid {
                        self.current_sec_aid = 0;
                        self.cfg.audio.dual_mix_enabled = false;
                        mpv.apply_dual_audio_mix(self.current_aid, 0, 1.0, 0.0);
                        self.show_toast(tr("已关闭双音轨混音", "Dual audio mix off"));
                    } else {
                        self.current_sec_aid = id;
                        self.cfg.audio.dual_mix_enabled = true;
                        let pri = if self.current_aid > 0 {
                            self.current_aid
                        } else {
                            self.tracks
                                .iter()
                                .find(|t| t.kind == "audio")
                                .map(|t| t.id)
                                .unwrap_or(1)
                        };
                        mpv.apply_dual_audio_mix(
                            pri,
                            id,
                            self.cfg.audio.primary_track_vol,
                            self.cfg.audio.secondary_track_vol,
                        );
                        self.show_toast(tr("已开启双音轨混音", "Dual audio mix on"));
                    }
                }
            }
            InspectorAction::DualAudioMixChanged => {
                if let Some(ref mpv) = self.mpv {
                    if self.cfg.audio.dual_mix_enabled && self.current_sec_aid > 0 {
                        let pri = if self.current_aid > 0 {
                            self.current_aid
                        } else {
                            self.tracks
                                .iter()
                                .find(|t| t.kind == "audio")
                                .map(|t| t.id)
                                .unwrap_or(1)
                        };
                        mpv.apply_dual_audio_mix(
                            pri,
                            self.current_sec_aid,
                            self.cfg.audio.primary_track_vol,
                            self.cfg.audio.secondary_track_vol,
                        );
                    }
                }
                self.config_dirty = true;
            }
            InspectorAction::SelectSubTrack(id) => {
                if let Some(ref mpv) = self.mpv {
                    if id == 0 {
                        mpv.set_string("sid", "no");
                        self.current_sid = 0;
                    } else {
                        // Never leave the same track duplicated on both primary and secondary.
                        if self.current_sec_sid == id {
                            mpv.set_string("secondary-sid", "no");
                            self.current_sec_sid = 0;
                        }
                        mpv.set_i64("sid", id);
                        self.cfg.subtitle.visible = true;
                        mpv.set_flag("sub-visibility", true);
                        mpv.set_flag(
                            "secondary-sub-visibility",
                            self.cfg.subtitle.secondary_visible,
                        );
                        self.current_sid = id;
                    }
                    mpv.force_render_now();
                    self.force_repaint_frames = 8;
                    self.config_dirty = true;
                }
            }
            InspectorAction::SelectSecondarySubTrack(id) => {
                if let Some(ref mpv) = self.mpv {
                    if id == 0 {
                        mpv.set_string("secondary-sid", "no");
                        self.cfg.subtitle.secondary_visible = false;
                        mpv.set_flag("secondary-sub-visibility", false);
                        self.current_sec_sid = 0;
                    } else {
                        // If primary was off, make sure master visibility is enabled so the
                        // user's bilingual toggle never silently snaps back off.
                        if !self.cfg.subtitle.visible {
                            self.cfg.subtitle.visible = true;
                            mpv.set_flag("sub-visibility", true);
                        }
                        if self.current_sid == id {
                            mpv.set_string("sid", "no");
                            self.current_sid = 0;
                        }
                        mpv.set_i64("secondary-sid", id);
                        self.cfg.subtitle.secondary_visible = true;
                        mpv.set_flag("secondary-sub-visibility", true);
                        self.current_sec_sid = id;
                    }
                    mpv.force_render_now();
                    self.force_repaint_frames = 8;
                    self.config_dirty = true;
                }
            }
            InspectorAction::AddSubtitleFile => self.dialog_add_subtitle(ctx),
            InspectorAction::AddCustomShader => {
                self.spawn_dialog(ctx, || {
                    rfd::FileDialog::new()
                        .set_title(tr("添加 GLSL 着色器", "Add GLSL Shader"))
                        .add_filter(tr("GLSL 着色器", "GLSL Shaders"), &["glsl", "hook", "shader"])
                        .pick_file()
                        .map(DialogResult::AddCustomShader)
                });
            }
            InspectorAction::RemoveCustomShader(s) => {
                self.cfg.video.custom_shaders.retain(|x| x != &s);
                self.cfg.video.active_shaders.retain(|x| x != &s);
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_video_config(&self.cfg.video);
                    mpv.force_render_now();
                }
                self.force_repaint_frames = 6;
                self.show_toast(tr("已移除自定义滤镜", "Custom shader removed"));
                self.config_dirty = true;
            }
            InspectorAction::ToggleShader(s) => {
                let name = display_name(&s);
                let enabled = if let Some(pos) =
                    self.cfg.video.active_shaders.iter().position(|x| x == &s)
                {
                    self.cfg.video.active_shaders.remove(pos);
                    false
                } else {
                    self.cfg.video.active_shaders.push(s);
                    true
                };
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_video_config(&self.cfg.video);
                    mpv.force_render_now();
                }
                self.force_repaint_frames = 6;
                self.show_toast(if enabled {
                    if is_en() {
                        format!("Shader enabled: {name}")
                    } else {
                        format!("已启用滤镜: {name}")
                    }
                } else if is_en() {
                    format!("Shader disabled: {name}")
                } else {
                    format!("已关闭滤镜: {name}")
                });
                self.config_dirty = true;
            }
            InspectorAction::RescanGpu => {
                let tx = self.startup_tx.clone();
                let ctx_cl = ctx.clone();
                let hwnd = self.hwnd;
                let en = is_en();
                self.show_toast(tr("正在重新探测显卡状态…", "Rescanning GPU capabilities…"));
                std::thread::spawn(move || {
                    let mut info = probe_capabilities();
                    if hwnd != 0 {
                        info.display_hz = crate::ai_interp::query_monitor_refresh_rate(hwnd);
                    }
                    let status = crate::nvidia_drs::query_status();
                    let _ = tx.send(StartupMsg::GpuReady(
                        info,
                        status,
                        Some(if en {
                            "GPU status refreshed".to_string()
                        } else {
                            "已重新探测显卡状态".to_string()
                        }),
                    ));
                    ctx_cl.request_repaint();
                });
            }
            InspectorAction::OpenNvidiaApp => {
                if let Some(ref p) = self.gpu.nvidia_app_path {
                    match std::process::Command::new(p).spawn() {
                        Ok(_) => self.show_toast(tr("已打开 NVIDIA App", "Opened NVIDIA App")),
                        Err(e) => self.show_toast(if is_en() {
                            format!("Failed launching NVIDIA App: {e}")
                        } else {
                            format!("启动 NVIDIA App 失败: {e}")
                        }),
                    }
                } else {
                    self.show_toast(tr("未找到 NVIDIA App", "NVIDIA App not found"));
                }
            }
            InspectorAction::AddPlaylistFiles => self.dialog_open_files(ctx),
            InspectorAction::AddPlaylistFolder => self.dialog_open_folder(ctx),
            InspectorAction::AddUrlPrompt => {
                self.url_dialog_open = true;
                self.url_focus_pending = true;
            }
            InspectorAction::ImportPlaylist => {
                self.spawn_dialog(ctx, || {
                    rfd::FileDialog::new()
                        .set_title(tr("导入播放列表", "Import Playlist"))
                        .add_filter(tr("播放列表", "Playlists"), PLAYLIST_EXTENSIONS)
                        .pick_file()
                        .map(DialogResult::ImportPlaylist)
                });
            }
            InspectorAction::ExportPlaylist => {
                self.spawn_dialog(ctx, || {
                    rfd::FileDialog::new()
                        .set_title(tr("导出播放列表", "Export Playlist"))
                        .set_file_name("kinolux_playlist.m3u8")
                        .add_filter("M3U8", &["m3u8"])
                        .save_file()
                        .map(DialogResult::ExportPlaylist)
                });
            }
            InspectorAction::ClearPlaylist => {
                self.playlist.clear();
                self.playlist_index = None;
                self.config_dirty = true;
            }
            InspectorAction::PlayPlaylistIndex(idx) => {
                if let Some(item) = self.playlist.get(idx).cloned() {
                    self.playlist_index = Some(idx);
                    self.open_path(item, false);
                }
            }
            InspectorAction::RemovePlaylistIndex(idx) => {
                if idx < self.playlist.len() {
                    self.playlist.remove(idx);
                    if self.playlist_index == Some(idx) {
                        self.playlist_index = None;
                    } else if let Some(cur) = self.playlist_index {
                        if idx < cur {
                            self.playlist_index = Some(cur - 1);
                        }
                    }
                    self.config_dirty = true;
                }
            }
            InspectorAction::MovePlaylistItem(idx, delta) => {
                let target = idx as isize + delta;
                if target >= 0 && (target as usize) < self.playlist.len() {
                    let t = target as usize;
                    self.playlist.swap(idx, t);
                    if self.playlist_index == Some(idx) {
                        self.playlist_index = Some(t);
                    } else if self.playlist_index == Some(t) {
                        self.playlist_index = Some(idx);
                    }
                    self.config_dirty = true;
                }
            }
            InspectorAction::CycleRepeatMode => {
                self.cfg.playback.repeat_mode = self.cfg.playback.repeat_mode.next();
                self.show_toast(self.cfg.playback.repeat_mode.label());
                self.config_dirty = true;
            }
            InspectorAction::AddBookmark(label) => {
                if let Some(ref file) = self.current_file {
                    self.cfg
                        .bookmarks
                        .entry(file.clone())
                        .or_default()
                        .push(Bookmark {
                            time: self.position,
                            label,
                        });
                    self.show_toast(tr("已添加书签", "Bookmark added"));
                    self.config_dirty = true;
                }
            }
            InspectorAction::JumpToTime(t) => {
                self.position = t;
                if let Some(ref mpv) = self.mpv {
                    mpv.seek_absolute(t);
                    mpv.force_render_now();
                }
                self.force_repaint_frames = 6;
            }
            InspectorAction::RemoveBookmark(idx) => {
                if let Some(ref file) = self.current_file {
                    if let Some(list) = self.cfg.bookmarks.get_mut(file) {
                        if idx < list.len() {
                            list.remove(idx);
                            self.config_dirty = true;
                        }
                    }
                }
            }
            InspectorAction::PickScreenshotDir => {
                self.spawn_dialog(ctx, || {
                    rfd::FileDialog::new()
                        .set_title(tr("选择截图保存目录", "Select Screenshot Folder"))
                        .pick_folder()
                        .map(DialogResult::PickScreenshotDir)
                });
            }
            InspectorAction::OpenConfigDir => {
                if let Err(e) = open::that(config_dir()) {
                    self.show_toast(if is_en() {
                        format!("Failed opening config folder: {e}")
                    } else {
                        format!("打开配置目录失败: {e}")
                    });
                }
            }
            InspectorAction::ResetAllConfig => {
                self.cfg = AppConfig::default();
                i18n::set_language(self.cfg.ui.language);
                apply_theme(ctx, self.cfg.ui.theme_mode);
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
                if let Some(ref mpv) = self.mpv {
                    mpv.apply_video_config(&self.cfg.video);
                    mpv.apply_audio_config(&self.cfg.audio);
                    mpv.apply_subtitle_config(&self.cfg.subtitle);
                    mpv.apply_ai_interp_with_dims(
                        &self.cfg.ai_interp,
                        &self.cfg.video,
                        self.stats.width,
                        self.stats.height,
                    );
                    mpv.set_f64("speed", 1.0);
                }
                self.show_toast(tr("已恢复默认设置", "Settings reset to defaults"));
                self.config_dirty = true;
            }
            InspectorAction::SetLoopA => {
                self.loop_a = Some(self.position);
                if let Some(ref mpv) = self.mpv {
                    mpv.set_ab_loop(self.loop_a, self.loop_b);
                }
                self.show_toast(tr("已设 A 点", "Loop A set"));
            }
            InspectorAction::SetLoopB => {
                self.loop_b = Some(self.position);
                if let Some(ref mpv) = self.mpv {
                    mpv.set_ab_loop(self.loop_a, self.loop_b);
                }
                self.show_toast(tr("已设 B 点", "Loop B set"));
            }
            InspectorAction::ClearLoop => {
                self.loop_a = None;
                self.loop_b = None;
                if let Some(ref mpv) = self.mpv {
                    mpv.set_ab_loop(None, None);
                }
                self.show_toast(tr("已清除 A-B 循环", "A-B loop cleared"));
            }
        }
    }
}

impl eframe::App for KinoluxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.initial_loaded {
            self.initial_loaded = true;
            if let Some(path) = self.initial_file.take() {
                if is_url(&path) || Path::new(&path).exists() {
                    self.open_path(path, true);
                }
            }
        }

        self.handle_dropped_files(ctx);
        self.poll_video_child_events(ctx);
        self.poll_startup_tasks();
        self.poll_dialog_results(ctx);
        self.poll_mpv_events();
        self.handle_shortcuts(ctx);
        self.handle_resize_borders(ctx);

        // Avoid re-entrancy when `toggle_fullscreen` already updated the native HWND; also
        // suppress spurious `maximized` changes while transitioning in/out of borderless fullscreen.
        if !self.fullscreen {
            if let Some(os_max) = ctx.input(|i| i.viewport().maximized) {
                if os_max != self.maximized && self.saved_win_state.is_none() {
                    self.maximized = os_max;
                    crate::win_native::apply_rounded_corners(self.hwnd, !self.maximized);
                }
            }
        }

        // Keep theme synced when following Windows System appearance (skip rebuild if unchanged).
        if self.cfg.ui.theme_mode == ThemeMode::System
            && self.last_theme_check.elapsed() >= Duration::from_secs(2)
        {
            self.last_theme_check = Instant::now();
            let want_dark = super::theme::resolve_is_dark(ThemeMode::System);
            if want_dark != super::theme::pal().is_dark {
                apply_theme(ctx, ThemeMode::System);
            }
        }

        let p = pal();

        // Prevent display/system sleep only while actively playing media.
        let want_prevent_sleep = self.current_file.is_some() && !self.paused && !self.library_open;
        if want_prevent_sleep != self.last_prevent_sleep {
            self.last_prevent_sleep = want_prevent_sleep;
            crate::win_native::set_prevent_sleep(want_prevent_sleep);
        }

        // Sync dynamic hints, RTX capability & seekbar bookmarks into controls via egui temp data.
        set_hud_rtx_supported(ctx, self.d3d11vpp_supported && self.is_d3d11_wid());
        if let Some(ref cur) = self.current_file {
            if let Some(list) = self.cfg.bookmarks.get(cur) {
                let times: Vec<f64> = list.iter().map(|b| b.time).collect();
                set_seekbar_bookmarks(ctx, &times);
            } else {
                set_seekbar_bookmarks(ctx, &[]);
            }
        } else {
            set_seekbar_bookmarks(ctx, &[]);
        }
        {
            let fmt = |id: &str, fallback: &str| {
                self.cfg
                    .shortcuts
                    .get(id)
                    .map(|k| format_key_name(k).to_string())
                    .unwrap_or_else(|| fallback.to_string())
            };
            set_shortcut_hints(
                ctx,
                ShortcutHints {
                    inspector: if is_en() {
                        format!("Inspector ({})", fmt("toggle_panel", "I"))
                    } else {
                        format!("调节面板 ({})", fmt("toggle_panel", "I"))
                    },
                    stats: if is_en() {
                        format!("Stats HUD ({})", fmt("toggle_stats", "Tab"))
                    } else {
                        format!("播放参数 HUD ({})", fmt("toggle_stats", "Tab"))
                    },
                    screenshot: if is_en() {
                        format!("Screenshot ({})", fmt("screenshot", "S"))
                    } else {
                        format!("截图 ({})", fmt("screenshot", "S"))
                    },
                    library: if is_en() {
                        format!("Library ({})", fmt("toggle_library", "G"))
                    } else {
                        format!("影视厅 ({})", fmt("toggle_library", "G"))
                    },
                    open_file: tr("打开文件 (Ctrl+O)", "Open File (Ctrl+O)").to_string(),
                    fullscreen: if is_en() {
                        format!("Fullscreen ({})", fmt("fullscreen", "F"))
                    } else {
                        format!("全屏 ({})", fmt("fullscreen", "F"))
                    },
                    subtitles: if is_en() {
                        format!("Subtitles ({})", fmt("toggle_sub", "V"))
                    } else {
                        format!("显示/隐藏字幕 ({})", fmt("toggle_sub", "V"))
                    },
                    mute: if is_en() {
                        format!("Mute ({})", fmt("mute", "M"))
                    } else {
                        format!("静音 ({})", fmt("mute", "M"))
                    },
                    prev: tr("上一个 (PageUp)", "Previous (PageUp)").to_string(),
                    next: tr("下一个 (PageDown)", "Next (PageDown)").to_string(),
                },
            );
        }

        // Track pointer movement for smooth auto-hiding chrome.
        let cur_ptr = ctx.input(|i| i.pointer.hover_pos());
        if cur_ptr != self.last_pointer_pos && cur_ptr.is_some() {
            self.last_pointer_pos = cur_ptr;
            self.last_pointer_move = Instant::now();
        }
        let idle_secs = self.last_pointer_move.elapsed().as_secs_f32();
        let has_media = self.current_file.is_some();
        let fs_mode = self.cfg.ui.fullscreen_bar_mode;
        let floating_bars = self.fullscreen && fs_mode != FullscreenBarMode::Docked;

        let speed_popup_open = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("kinolux_speed_popup_open"))
                .unwrap_or(false)
        });
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let full_rect_pre = ctx.screen_rect();
        let hovering_chrome = cur_ptr
            .map(|pos| {
                pos.y <= full_rect_pre.top() + TOPBAR_HEIGHT + 4.0
                    || pos.y >= full_rect_pre.bottom() - BOTTOM_BAR_HEIGHT - 14.0
            })
            .unwrap_or(false);

        let should_show_chrome = if !self.fullscreen || self.library_open {
            true
        } else {
            match fs_mode {
                FullscreenBarMode::Docked => true,
                FullscreenBarMode::Manual => self.manual_bar_visible,
                FullscreenBarMode::AutoHide => {
                    !has_media
                        || self.paused
                        || self.cfg.ui.panel_open
                        || self.url_dialog_open
                        || self.shortcuts_dialog_open
                        || speed_popup_open
                        || hovering_chrome
                        || pointer_down
                        || idle_secs < self.cfg.playback.auto_hide_secs
                }
            }
        };

        let chrome_alpha = if floating_bars {
            ctx.animate_bool_with_time(
                egui::Id::new("kinolux_chrome_alpha"),
                should_show_chrome,
                0.22,
            )
        } else if self.fullscreen && fs_mode == FullscreenBarMode::Manual && !self.manual_bar_visible {
            0.0
        } else {
            1.0
        };
        let hide_fs_cursor = self.fullscreen
            && has_media
            && !self.paused
            && !self.library_open
            && !self.cfg.ui.panel_open
            && !self.url_dialog_open
            && !self.shortcuts_dialog_open
            && !speed_popup_open
            && chrome_alpha <= 0.02;
        if hide_fs_cursor {
            ctx.set_cursor_icon(CursorIcon::None);
        }

        let full_rect = ctx.screen_rect();
        // Continuous full-width top bar keeps window controls (─ □ ×) ALWAYS pinned to the real top-right corner!
        let top_bar_rect = Rect::from_min_max(
            full_rect.left_top(),
            Pos2::new(full_rect.right(), full_rect.top() + TOPBAR_HEIGHT),
        );

        let drawer_w = if self.cfg.ui.panel_open {
            DRAWER_WIDTH.min((full_rect.width() * 0.45).max(260.0))
        } else {
            0.0
        };
        // Restore exact original behavior: in maximized or fullscreen mode, the right inspector
        // OVERLAYS on top of the video instead of squeezing the playback canvas!
        // In native D3D11 wid mode, SetWindowRgn cuts out overlay rects cleanly so the swapchain
        // never resizes or jitters when opening the drawer, toast pill, stats HUD, or popups.
        let wid_active = self.is_d3d11_wid();
        // Always overlay the right inspector drawer over the video canvas (windowed, maximized,
        // and fullscreen) so opening it never compresses or alters the video's aspect ratio or
        // forces a D3D11 swapchain resize. The bottom transport bar and overlays stay docked to
        // `controls_area` to the left of the drawer so every button remains reachable.
        let drawer_overlay = has_media && !self.library_open;
        let content_top = if floating_bars && (!wid_active || chrome_alpha <= 0.02) {
            full_rect.top()
        } else {
            top_bar_rect.bottom()
        };
        let controls_right = (full_rect.right() - drawer_w).max(full_rect.left() + 120.0);
        let content_right = if drawer_overlay {
            full_rect.right()
        } else {
            controls_right
        };
        let content_area = Rect::from_min_max(
            Pos2::new(full_rect.left(), content_top),
            Pos2::new(content_right, full_rect.bottom()),
        );
        let controls_area = Rect::from_min_max(
            Pos2::new(full_rect.left(), content_top),
            Pos2::new(controls_right, full_rect.bottom()),
        );

        let bottom_bar_rect = if floating_bars {
            dock_rect_for(controls_area)
        } else {
            Rect::from_min_max(
                Pos2::new(
                    controls_area.left(),
                    (controls_area.bottom() - BOTTOM_BAR_HEIGHT).max(controls_area.top()),
                ),
                controls_area.max,
            )
        };
        let video_rect = if (floating_bars && !wid_active) || !has_media || self.library_open {
            content_area
        } else {
            Rect::from_min_max(
                content_area.left_top(),
                Pos2::new(
                    content_area.right(),
                    if floating_bars && chrome_alpha <= 0.02 {
                        full_rect.bottom()
                    } else {
                        bottom_bar_rect.top().max(content_area.top() + 40.0)
                    },
                ),
            )
        };
        let overlay_area = Rect::from_min_max(
            video_rect.min,
            Pos2::new(controls_right.min(video_rect.right()), video_rect.max.y),
        );

        // Native D3D11 child HWND spans the un-squeezed video canvas (full screen in fullscreen,
        // or between docked bars when windowed). Overlays are punched out cleanly via SetWindowRgn!
        let show_child_video = wid_active
            && has_media
            && !self.library_open
            && !self.shortcuts_dialog_open
            && !self.url_dialog_open;
        let child_target_r = if self.fullscreen && show_child_video {
            full_rect
        } else {
            video_rect
        };
        if let Some(ref mut vw) = self.video_win {
            vw.set_fullscreen_mode(self.fullscreen);
            vw.set_hide_cursor(hide_fs_cursor);
            let ppp = ctx.pixels_per_point();
            let next_sz = if self.fullscreen && show_child_video {
                let (fw, fh) = self.fullscreen_phys_size.unwrap_or((
                    (child_target_r.width() * ppp).round() as i32,
                    (child_target_r.height() * ppp).round() as i32,
                ));
                vw.set_bounds(0, 0, fw, fh, true);
                (fw, fh)
            } else {
                let pw = (child_target_r.width() * ppp).round() as i32;
                let ph = (child_target_r.height() * ppp).round() as i32;
                vw.set_bounds(
                    (child_target_r.min.x * ppp).round() as i32,
                    (child_target_r.min.y * ppp).round() as i32,
                    pw,
                    ph,
                    show_child_video,
                );
                (pw, ph)
            };
            if show_child_video && next_sz != self.last_child_size {
                self.last_child_size = next_sz;
                if let Some(ref mpv) = self.mpv {
                    mpv.force_render();
                }
            }
        }

        // --- Central Canvas: Library (影视厅), Video, or Empty State ---
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(if self.library_open || !has_media {
                p.studio_bg
            } else {
                CANVAS_BLACK
            }))
            .show(ctx, |ui| {
                if self.library_open {
                    if let Some(la) = render_library(
                        ui,
                        content_area,
                        &self.library_items,
                        &self.cfg.library_dirs,
                        &self.cfg.recent_files,
                        &self.cfg.resume_positions,
                        &mut self.thumbs,
                        &mut self.library_view,
                        &mut self.library_search,
                        has_media,
                    ) {
                        match la {
                            LibraryAction::Play(path) => {
                                self.library_open = false;
                                self.open_path(path, true);
                            }
                            LibraryAction::PlayEpisode { path, queue, index } => {
                                self.playlist = queue;
                                self.playlist_index = Some(index);
                                self.library_open = false;
                                self.open_path(path, false);
                            }
                            LibraryAction::AddFolder => {
                                self.spawn_dialog(ctx, || {
                                    rfd::FileDialog::new()
                                        .set_title(tr("选择影视厅文件夹", "Add Library Folder"))
                                        .pick_folder()
                                        .map(DialogResult::AddLibraryFolder)
                                });
                            }
                            LibraryAction::RemoveFolder(dir) => {
                                self.cfg.library_dirs.retain(|d| d != &dir);
                                self.start_library_scan(ctx, false);
                                self.config_dirty = true;
                            }
                            LibraryAction::Rescan => {
                                self.thumbs.retry_failed();
                                self.start_library_scan(ctx, true);
                                self.show_toast(tr("正在后台重新扫描影视厅…", "Rescanning library in background…"));
                            }
                            LibraryAction::Close => self.library_open = false,
                        }
                    }
                    return;
                }

                let painter = ui.painter();
                painter.rect_filled(video_rect, 0.0, CANVAS_BLACK);

                if has_media {
                    if !wid_active {
                        let canvas_resp = ui.allocate_rect(video_rect, egui::Sense::click());
                        if canvas_resp.double_clicked() {
                            self.pending_single_click = None;
                            self.toggle_fullscreen(ctx);
                        } else if canvas_resp.clicked() {
                            self.pending_single_click =
                                Some(Instant::now() + Duration::from_millis(190));
                        }
                    }

                    if let Some(ref mpv) = self.mpv {
                        if !wid_active && mpv.has_gl_context() {
                            let mpv_cl = Arc::clone(mpv);
                            let surf_cl = Arc::clone(&self.surface);
                            let cb = egui::PaintCallback {
                                rect: video_rect,
                                callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                                    move |info, painter| {
                                        let gl = painter.gl();
                                        let vp = info.viewport_in_pixels();
                                        let w = vp.width_px.max(1);
                                        let h = vp.height_px.max(1);

                                        let mut guard = surf_cl.lock();
                                        let Some((fbo, fw, fh)) =
                                            VideoSurface::ensure_size(&mut guard, gl, w, h)
                                        else {
                                            return;
                                        };

                                        // SAFETY: Standard GL state queries/binds on active context.
                                        unsafe {
                                            let prev_fbo = gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING);
                                            let mut prev_vp = [0i32; 4];
                                            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut prev_vp);

                                            if mpv_cl.poll_needs_render() {
                                                mpv_cl.render_to_fbo(fbo.0.get() as i32, fw, fh, false);
                                                mpv_cl.report_swap();
                                            }

                                            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
                                            let restore_fbo = if prev_fbo == 0 {
                                                None
                                            } else {
                                                std::num::NonZeroU32::new(prev_fbo as u32)
                                                    .map(glow::NativeFramebuffer)
                                            };
                                            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, restore_fbo);
                                            gl.blit_framebuffer(
                                                0,
                                                fh,
                                                fw,
                                                0,
                                                vp.left_px,
                                                vp.from_bottom_px,
                                                vp.left_px + vp.width_px,
                                                vp.from_bottom_px + vp.height_px,
                                                glow::COLOR_BUFFER_BIT,
                                                glow::LINEAR,
                                            );
                                            gl.bind_framebuffer(glow::FRAMEBUFFER, restore_fbo);
                                            gl.viewport(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
                                        }
                                    },
                                )),
                            };
                            ui.painter().add(cb);
                        }
                    }
                } else {
                    if let Some(ea) = render_empty_state(
                        ui,
                        video_rect,
                        &self.cfg.recent_files,
                        self.mpv_init_error.as_deref(),
                    ) {
                        match ea {
                            EmptyAction::OpenFile => self.dialog_open_files(ctx),
                            EmptyAction::OpenFolder => self.dialog_open_folder(ctx),
                            EmptyAction::OpenUrl => {
                                self.url_dialog_open = true;
                                self.url_focus_pending = true;
                            }
                            EmptyAction::OpenLibrary => self.library_open = true,
                            EmptyAction::PlayRecent(p) => self.open_path(p, true),
                            EmptyAction::RemoveRecent(p) => {
                                self.cfg.recent_files.retain(|r| r.path != p);
                                self.config_dirty = true;
                            }
                        }
                    }
                }
            });

        // --- Continuous Full-Width Top Bar (window controls ALWAYS pinned to real top-right corner!) ---
        let mut ctrl_actions = Vec::new();
        if chrome_alpha > 0.02 {
            egui::Area::new(egui::Id::new("kinolux_topbar"))
                .order(egui::Order::Foreground)
                .fixed_pos(top_bar_rect.min)
                .show(ctx, |ui| {
                    ui.set_min_size(top_bar_rect.size());
                    ui.set_max_size(top_bar_rect.size());
                    ctrl_actions.extend(render_top_bar(
                        ui,
                        top_bar_rect,
                        TopBarState {
                            title: &self.media_title,
                            has_media,
                            stats: &self.stats,
                            ai_cfg: &self.cfg.ai_interp,
                            always_on_top: self.cfg.ui.always_on_top,
                            maximized: self.maximized,
                            fullscreen: self.fullscreen,
                            library_open: self.library_open,
                            panel_open: self.cfg.ui.panel_open,
                            show_stats: self.cfg.ui.show_stats,
                            d3d11_wid_active: wid_active,
                            alpha: chrome_alpha,
                        },
                    ));
                });
        }

        // --- Bottom Transport Bar ---
        if has_media && !self.library_open && chrome_alpha > 0.02 {
            egui::Area::new(egui::Id::new("kinolux_dock"))
                .order(egui::Order::Foreground)
                .fixed_pos(bottom_bar_rect.min)
                .show(ctx, |ui| {
                    ui.set_min_size(bottom_bar_rect.size());
                    ui.set_max_size(bottom_bar_rect.size());
                    ctrl_actions.extend(render_bottom_dock(
                        ui,
                        bottom_bar_rect,
                        DockState {
                            paused: self.paused,
                            position: self.position,
                            duration: self.duration,
                            volume: self.cfg.audio.volume,
                            muted: self.cfg.audio.muted,
                            speed: self.cfg.playback.speed,
                            sub_visible: self.cfg.subtitle.visible,
                            loop_a: self.loop_a,
                            loop_b: self.loop_b,
                            chapters: &self.chapters,
                            floating: floating_bars,
                            fullscreen: self.fullscreen,
                            has_media,
                            d3d11_wid_active: wid_active,
                            alpha: chrome_alpha,
                        },
                    ));
                });
        } else {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("kinolux_speed_popup_open"), false);
                d.insert_temp::<Option<Rect>>(egui::Id::new("kinolux_speed_popup_rect"), None);
                d.insert_temp::<Option<Rect>>(egui::Id::new("kinolux_vol_tip_rect"), None);
                d.insert_temp::<Option<(f64, f32, f32, Option<String>)>>(
                    egui::Id::new("kinolux_seek_hover"),
                    None,
                );
            });
        }

        // --- Seekbar Hover Frame Preview Card ---
        let mut preview_hole_rect: Option<Rect> = None;
        if has_media && !self.library_open && chrome_alpha > 0.02 {
            if let Some((ht, hx, bar_top, chapter)) = ctx.data(|d| {
                d.get_temp::<Option<(f64, f32, f32, Option<String>)>>(egui::Id::new(
                    "kinolux_seek_hover",
                ))
                .flatten()
            }) {
                let tex = self
                    .current_file
                    .as_deref()
                    .and_then(|p| self.seek_preview.get_or_request(ctx, p, ht, self.duration));
                let r = super::controls::render_seek_preview_card(
                    ctx,
                    overlay_area,
                    ht,
                    hx,
                    bar_top,
                    chapter.as_deref(),
                    tex,
                    wid_active,
                );
                if wid_active && r.is_positive() {
                    preview_hole_rect = Some(r);
                }
            }
        }

        for a in ctrl_actions {
            self.apply_control_action(a, ctx);
        }

        // --- Right Collapsible Inspector Drawer (overlay in maximized/fullscreen; side-by-side when normal) ---
        if self.cfg.ui.panel_open {
            let drawer_top = if floating_bars && chrome_alpha <= 0.02 {
                full_rect.top()
            } else {
                top_bar_rect.bottom()
            };
            let drawer_rect = Rect::from_min_max(
                Pos2::new(full_rect.right() - drawer_w, drawer_top),
                full_rect.max,
            );
            let mut insp_actions = Vec::new();
            let mpv_dll = self
                .mpv
                .as_ref()
                .map(|p| p.dll_path.as_str())
                .unwrap_or_else(|| tr("未加载", "Not loaded"));
            let mpv_ver = self
                .mpv
                .as_ref()
                .map(|p| p.api_version)
                .unwrap_or((0, 0));
            if self.cfg.ui.active_tab == InspectorTab::Settings {
                if let Some(ref p) = self.mpv {
                    let logs = p.last_log.lock();
                    if logs.len() != self.last_mpv_log_len
                        || (logs.len() > 0 && self.cached_mpv_logs.last() != logs.back())
                    {
                        self.cached_mpv_logs = logs.iter().cloned().collect();
                        self.last_mpv_log_len = logs.len();
                    }
                }
            }
            let mpv_logs: Vec<String> = if self.cfg.ui.active_tab == InspectorTab::Settings {
                self.cached_mpv_logs.clone()
            } else {
                Vec::new()
            };

            egui::Area::new(egui::Id::new("kinolux_inspector"))
                .order(egui::Order::Foreground)
                .fixed_pos(drawer_rect.min)
                .show(ctx, |ui| {
                    insp_actions = render_inspector(
                        ui,
                        drawer_rect,
                        InspectorState {
                            cfg: &mut self.cfg,
                            tracks: &self.tracks,
                            audio_devices: &self.audio_devices,
                            current_sid: self.current_sid,
                            current_sec_sid: self.current_sec_sid,
                            current_aid: self.current_aid,
                            current_sec_aid: self.current_sec_aid,
                            current_vid: self.current_vid,
                            current_file: self.current_file.as_deref(),
                            current_time: self.position,
                            loop_a: self.loop_a,
                            loop_b: self.loop_b,
                            playlist: &self.playlist,
                            playlist_index: self.playlist_index,
                            playlist_filter: &mut self.playlist_filter,
                            bookmark_draft: &mut self.bookmark_draft,
                            gpu: &self.gpu,
                            nv_status: &self.nv_status,
                            mpv_dll_path: mpv_dll,
                            mpv_api_version: mpv_ver,
                            mpv_logs: &mpv_logs,
                            overlay_mode: drawer_overlay && !wid_active,
                            d3d11_wid_active: wid_active,
                            d3d11vpp_supported: self.d3d11vpp_supported,
                        },
                    );
                });
            for ia in insp_actions {
                self.apply_inspector_action(ia, ctx);
            }
        }

        // --- Stats HUD (exact original Kinolux egui card in BOTH OpenGL and D3D11 modes!) ---
        let mut stats_hole_rect: Option<Rect> = None;
        if self.cfg.ui.show_stats && has_media && !self.library_open {
            let hud_area = if floating_bars && chrome_alpha > 0.02 {
                Rect::from_min_max(
                    Pos2::new(overlay_area.left(), top_bar_rect.bottom()),
                    overlay_area.max,
                )
            } else {
                overlay_area
            };
            let (closed, rect) = render_stats_hud(
                ctx,
                hud_area,
                &self.stats,
                &self.cfg.ai_interp,
                self.gpu.display_hz,
                wid_active,
            );
            if rect.is_positive() {
                stats_hole_rect = Some(rect);
            }
            if closed {
                self.cfg.ui.show_stats = false;
                self.config_dirty = true;
            }
        }

        // --- OSD Toast Notification (exact original Kinolux egui rounded pill in BOTH modes!) ---
        let mut toast_hole_rect: Option<Rect> = None;
        if let Some(until) = self.toast_until {
            let rem = until.saturating_duration_since(Instant::now()).as_secs_f32();
            if rem > 0.0 && !self.toast_text.is_empty() {
                let alpha = if wid_active {
                    1.0
                } else {
                    (rem / 0.35).clamp(0.0, 1.0)
                };
                let toast_area = if floating_bars && chrome_alpha > 0.02 {
                    Rect::from_min_max(
                        Pos2::new(overlay_area.left(), top_bar_rect.bottom()),
                        overlay_area.max,
                    )
                } else {
                    overlay_area
                };
                if wid_active && has_media && !self.library_open {
                    toast_hole_rect = Some(super::controls::osd_toast_rect(
                        ctx,
                        toast_area,
                        &self.toast_text,
                    ));
                }
                let mut ui = egui::Ui::new(
                    ctx.clone(),
                    egui::Id::new("kinolux_osd_ui"),
                    egui::UiBuilder::new().max_rect(toast_area),
                );
                render_osd_toast(&mut ui, toast_area, &self.toast_text, alpha);
                if wid_active {
                    ctx.request_repaint_after(Duration::from_secs_f32(rem + 0.02));
                } else {
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
            } else {
                self.toast_until = None;
            }
        }

        // Update Win32 SetWindowRgn cutouts so original egui overlays render crisply over D3D11 video!
        if show_child_video {
            if let Some(ref mut vw) = self.video_win {
                let ppp = ctx.pixels_per_point();
                let mut holes: Vec<(i32, i32, i32, i32, i32)> = Vec::new();
                let push_rect = |holes: &mut Vec<(i32, i32, i32, i32, i32)>, r: Rect, rad: f32| {
                    let inter = r.intersect(child_target_r);
                    if inter.width() > 0.5 && inter.height() > 0.5 {
                        // Use floor/ceil so fractional DPI scaling (125%/150%/175%) leaves zero 1px seams.
                        let lx = ((inter.min.x - child_target_r.min.x) * ppp).floor() as i32;
                        let ly = ((inter.min.y - child_target_r.min.y) * ppp).floor() as i32;
                        let rx = ((inter.max.x - child_target_r.min.x) * ppp).ceil() as i32;
                        let by = ((inter.max.y - child_target_r.min.y) * ppp).ceil() as i32;
                        holes.push((lx, ly, (rx - lx).max(1), (by - ly).max(1), (rad * ppp).round() as i32));
                    }
                };

                // Fullscreen bars (when shown)
                if self.fullscreen && chrome_alpha > 0.02 {
                    push_rect(&mut holes, top_bar_rect, 0.0);
                    push_rect(&mut holes, bottom_bar_rect, 0.0);
                }
                // Overlaid right inspector drawer (maximized / fullscreen!)
                if self.cfg.ui.panel_open && drawer_overlay {
                    let drawer_top = if floating_bars && chrome_alpha <= 0.02 {
                        full_rect.top()
                    } else {
                        top_bar_rect.bottom()
                    };
                    let drawer_rect = Rect::from_min_max(
                        Pos2::new(full_rect.right() - drawer_w, drawer_top),
                        full_rect.max,
                    );
                    push_rect(&mut holes, drawer_rect, 0.0);
                }
                // Stats HUD card
                if let Some(r) = stats_hole_rect {
                    push_rect(&mut holes, r, 10.0);
                }
                // OSD toast pill
                if let Some(r) = toast_hole_rect {
                    push_rect(&mut holes, r, 10.0);
                }
                // Seekbar hover thumbnail preview card (2px quantized to avoid rebuilding GDI region every pixel)
                if let Some(r) = preview_hole_rect {
                    let q = (
                        ((r.min.x / 2.0).floor() * 2.0) as i32,
                        ((r.min.y / 2.0).floor() * 2.0) as i32,
                        ((r.max.x / 2.0).ceil() * 2.0) as i32,
                        ((r.max.y / 2.0).ceil() * 2.0) as i32,
                    );
                    let qr = Rect::from_min_max(
                        Pos2::new(q.0 as f32, q.1 as f32),
                        Pos2::new(q.2 as f32, q.3 as f32),
                    );
                    push_rect(&mut holes, qr, 8.0);
                }
                // Speed popup menu & volume readout bubble (when open above bottom bar)
                if chrome_alpha > 0.02 && !self.library_open {
                    if let Some(r) = ctx.data(|d| {
                        d.get_temp::<Option<Rect>>(egui::Id::new("kinolux_speed_popup_rect"))
                            .flatten()
                    }) {
                        push_rect(&mut holes, r, RADIUS_MD);
                    }
                    if let Some(r) = ctx.data(|d| {
                        d.get_temp::<Option<Rect>>(egui::Id::new("kinolux_vol_tip_rect"))
                            .flatten()
                    }) {
                        push_rect(&mut holes, r, RADIUS_SM);
                    }
                }

                vw.set_cutouts(&holes);
            }
        }

        // Windows 11 native DWM handles rounded corners & subtle outer shadow cleanly when windowed.
        if !self.fullscreen && !self.maximized {
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("kinolux_border"),
            ))
            .rect_stroke(
                full_rect,
                8.0,
                Stroke::new(1.0_f32, p.hairline),
                egui::StrokeKind::Inside,
            );
        }

        // --- Interactive Keybindings Modal ---
        if self.shortcuts_dialog_open {
            // Capture next key pressed when rebinding.
            if let Some(target_id) = self.rebinding_shortcut.clone() {
                let captured: Option<String> = ctx.input(|i| {
                    i.events.iter().find_map(|ev| match ev {
                        egui::Event::Key {
                            key, pressed: true, repeat: false, ..
                        } => Some(format!("{key:?}")),
                        _ => None,
                    })
                });
                if let Some(key_name) = captured {
                    if key_name == "Escape" {
                        self.rebinding_shortcut = None;
                    } else {
                        self.cfg.shortcuts.insert(target_id, key_name.clone());
                        self.rebinding_shortcut = None;
                        self.config_dirty = true;
                        self.show_toast(if is_en() {
                            format!("Bound to {}", format_key_name(&key_name))
                        } else {
                            format!("已绑定为 {}", format_key_name(&key_name))
                        });
                    }
                }
            }

            egui::Window::new(tr("快捷键设置", "Keyboard Shortcuts"))
                .id(egui::Id::new("kinolux_shortcuts_window"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .frame(
                    egui::Frame::new()
                        .fill(p.modal_bg)
                        .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                        .corner_radius(egui::CornerRadius::same(RADIUS_LG as u8))
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ctx, |ui| {
                    ui.set_min_width(480.0);
                    ui.label(
                        egui::RichText::new(tr(
                            "点击任意按键徽章，然后按下新键即可绑定（Esc 取消）。",
                            "Click a key badge and press a new key to bind (Esc to cancel).",
                        ))
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                    ui.add_space(10.0);
                    egui::ScrollArea::vertical()
                        .id_salt("shortcuts_modal_scroll")
                        .max_height(360.0)
                        .show(ui, |ui| {
                            egui::Grid::new("shortcuts_table")
                                .num_columns(4)
                                .spacing([18.0, 8.0])
                                .show(ui, |ui| {
                                    for (i, id) in shortcut_order().iter().enumerate() {
                                        let label = shortcut_label_zh(id);
                                        let cur = self
                                            .cfg
                                            .shortcuts
                                            .get(*id)
                                            .map(|s| s.as_str())
                                            .unwrap_or("-");
                                        let has_conflict = cur != "-"
                                            && self
                                                .cfg
                                                .shortcuts
                                                .iter()
                                                .any(|(oid, val)| oid != *id && val == cur);
                                        let is_waiting =
                                            self.rebinding_shortcut.as_deref() == Some(*id);
                                        ui.label(
                                            egui::RichText::new(label)
                                                .size(12.0)
                                                .color(p.text_primary),
                                        );
                                        let txt = if is_waiting {
                                            tr("请按键…", "Press key…").to_string()
                                        } else {
                                            format_key_name(cur).to_string()
                                        };
                                        let btn = egui::Button::new(
                                            egui::RichText::new(txt)
                                                .size(11.0)
                                                .monospace()
                                                .color(if is_waiting {
                                                    p.accent_fg
                                                } else if has_conflict {
                                                    p.status_amber
                                                } else {
                                                    p.text_primary
                                                }),
                                        )
                                        .fill(if is_waiting { p.accent } else { p.surface })
                                        .stroke(if has_conflict && !is_waiting {
                                            Stroke::new(1.0_f32, p.status_amber)
                                        } else {
                                            Stroke::NONE
                                        })
                                        .corner_radius(egui::CornerRadius::same(RADIUS_SM as u8))
                                        .min_size(Vec2::new(76.0, 24.0));
                                        let resp = ui.add(btn);
                                        if has_conflict {
                                            resp.clone().on_hover_text(tr(
                                                "该按键与其他功能冲突",
                                                "Conflicts with another binding",
                                            ));
                                        }
                                        if resp.clicked() {
                                            self.rebinding_shortcut = Some((*id).to_string());
                                        }
                                        if i % 2 == 1 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("恢复默认快捷键", "Reset Defaults")).clicked() {
                            self.cfg.shortcuts = default_shortcuts();
                            self.rebinding_shortcut = None;
                            self.config_dirty = true;
                            self.show_toast(tr("已恢复默认快捷键", "Shortcuts reset to defaults"));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr("完成", "Done")).clicked() {
                                self.shortcuts_dialog_open = false;
                                self.rebinding_shortcut = None;
                            }
                        });
                    });
                });
        }

        // --- Open Network Stream Modal ---
        if self.url_dialog_open {
            egui::Window::new(tr("打开网络流", "Open Network Stream"))
                .id(egui::Id::new("kinolux_url_window"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .frame(
                    egui::Frame::new()
                        .fill(p.modal_bg)
                        .stroke(Stroke::new(1.0_f32, p.hairline_strong))
                        .corner_radius(egui::CornerRadius::same(RADIUS_LG as u8))
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label(tr(
                        "输入网络流地址（HTTP/HTTPS/HLS/RTSP/RTMP）或本地文件路径：",
                        "Enter a stream URL (HTTP/HTTPS/HLS/RTSP/RTMP) or local file path:",
                    ));
                    ui.add_space(6.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.url_input)
                            .hint_text(tr(
                                "https://example.com/video.m3u8 或 E:\\video\\demo.mp4",
                                "https://example.com/video.m3u8 or C:\\media\\demo.mp4",
                            ))
                            .desired_width(360.0),
                    );
                    if self.url_focus_pending {
                        resp.request_focus();
                        self.url_focus_pending = false;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let u = normalize_media_input(&self.url_input);
                        if !u.is_empty() {
                            self.url_dialog_open = false;
                            self.open_path(u, true);
                        }
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("播放", "Play")).clicked() {
                            let u = normalize_media_input(&self.url_input);
                            if !u.is_empty() {
                                self.url_dialog_open = false;
                                self.open_path(u, true);
                            }
                        }
                        if ui.button(tr("取消", "Cancel")).clicked() {
                            self.url_dialog_open = false;
                        }
                    });
                });
        }

        // Periodic background config flush & live repaint scheduling during playback/export.
        if self.config_dirty && self.last_config_save.elapsed() >= Duration::from_secs(2) {
            self.last_config_save = Instant::now();
            self.config_dirty = false;
            if self.cfg.playback.remember_playlist {
                self.cfg.last_playlist = self.playlist.clone();
            }
            save_config_async(&self.cfg);
        }
        let chrome_animating = floating_bars && chrome_alpha > 0.01 && chrome_alpha < 0.99;
        let auto_hide_counting = has_media
            && floating_bars
            && fs_mode == FullscreenBarMode::AutoHide
            && !self.paused
            && !self.cfg.ui.panel_open
            && !self.url_dialog_open
            && !self.shortcuts_dialog_open
            && !speed_popup_open
            && !hovering_chrome
            && !pointer_down
            && idle_secs < self.cfg.playback.auto_hide_secs;

        if self.force_repaint_frames > 0 || chrome_animating {
            if self.force_repaint_frames > 0 {
                self.force_repaint_frames -= 1;
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if has_media && !self.paused {
            if wid_active {
                // Native D3D11 popup renders video directly; egui only needs light chrome updates.
                let interval = if chrome_alpha > 0.02 || self.cfg.ui.show_stats {
                    120
                } else {
                    250
                };
                ctx.request_repaint_after(Duration::from_millis(interval));
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        } else if auto_hide_counting {
            let rem = (self.cfg.playback.auto_hide_secs - idle_secs).max(0.05);
            ctx.request_repaint_after(Duration::from_secs_f32(rem + 0.05));
        }
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        if let Some(cancel) = self.library_scan_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if self.last_prevent_sleep {
            crate::win_native::set_prevent_sleep(false);
            self.last_prevent_sleep = false;
        }
        self.record_current_progress();
        if self.cfg.playback.remember_playlist {
            self.cfg.last_playlist = self.playlist.clone();
        }
        // Flush any queued async saves FIRST so an older snapshot can never overwrite the final save.
        flush_config_saves();
        save_config(&self.cfg);
        if let Some(gl_ctx) = gl {
            VideoSurface::destroy(&mut self.surface.lock(), gl_ctx);
        }
        if let Some(ref mpv) = self.mpv {
            mpv.destroy_gl();
        }
        // Destroy mpv BEFORE destroying its child HWND so D3D11 swapchain releases cleanly.
        self.mpv = None;
        self.video_win = None;
    }
}
