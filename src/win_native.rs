//! Native Windows helpers: AppUserModelID, guaranteed taskbar/class icon binding,
//! instant HTCAPTION window drag, DWM rounded corners, and a zero-copy D3D11 child video HWND for `libmpv` `wid`.

#[cfg(windows)]
pub fn init_app_user_model_id() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let wide: Vec<u16> = "Kinolux.Player.Desktop.1\0".encode_utf16().collect();
    // SAFETY: NUL-terminated UTF-16 string valid for the duration of the call.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}

#[cfg(not(windows))]
pub fn init_app_user_model_id() {}

#[cfg(windows)]
struct SystemLibrary(windows_sys::Win32::Foundation::HMODULE);

#[cfg(windows)]
impl SystemLibrary {
    fn load_system32(name: &str) -> Option<Self> {
        use windows_sys::Win32::System::LibraryLoader::{
            LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        };
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: Loads system DLL strictly from System32 to prevent DLL hijacking.
        let hmod = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        (!hmod.is_null()).then_some(Self(hmod))
    }
}

#[cfg(windows)]
impl Drop for SystemLibrary {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::FreeLibrary;
        if !self.0.is_null() {
            // SAFETY: Matches `LoadLibraryExW`.
            unsafe {
                let _ = FreeLibrary(self.0);
            }
        }
    }
}

#[cfg(windows)]
unsafe impl Send for SystemLibrary {}
#[cfg(windows)]
unsafe impl Sync for SystemLibrary {}

#[cfg(windows)]
pub fn set_prevent_sleep(prevent: bool) {
    extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    let flags = if prevent {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: Standard Win32 power management API with no pointer arguments.
    unsafe {
        let _ = SetThreadExecutionState(flags);
    }
}

#[cfg(not(windows))]
pub fn set_prevent_sleep(_prevent: bool) {}

#[cfg(windows)]
pub fn try_allow_drag_drop_uipi(hwnd: isize) {
    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_COPYDATA, WM_DROPFILES};

    if hwnd == 0 {
        return;
    }
    const WM_COPYGLOBALDATA: u32 = 0x0049;
    const MSGFLT_ALLOW: u32 = 1;
    type ChangeFilterFn = unsafe extern "system" fn(HWND, u32, u32, *mut c_void) -> i32;

    // SAFETY: Dynamically resolves `ChangeWindowMessageFilterEx` from already-loaded `user32.dll`.
    unsafe {
        let user32_w: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let hmod = GetModuleHandleW(user32_w.as_ptr());
        if hmod.is_null() {
            return;
        }
        let Some(sym) = GetProcAddress(hmod, b"ChangeWindowMessageFilterEx\0".as_ptr()) else {
            return;
        };
        let func: ChangeFilterFn = std::mem::transmute(sym);
        for msg in [WM_DROPFILES, WM_COPYDATA, WM_COPYGLOBALDATA] {
            let _ = func(hwnd as _, msg, MSGFLT_ALLOW, std::ptr::null_mut());
        }
    }
}

#[cfg(not(windows))]
pub fn try_allow_drag_drop_uipi(_hwnd: isize) {}

#[cfg(windows)]
pub fn apply_window_icon(hwnd: isize) {
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{HMODULE, HWND};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetSystemMetrics, LoadImageW, SendMessageW, SetClassLongPtrW, GCLP_HICON,
        GCLP_HICONSM, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, SM_CXICON, SM_CXSMICON,
        SM_CYICON, SM_CYSMICON, WM_SETICON,
    };

    if hwnd == 0 {
        return;
    }
    static CACHED_ICONS: Mutex<Option<(isize, isize, isize)>> = Mutex::new(None);

    type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
    type GetSystemMetricsForDpiFn = unsafe extern "system" fn(i32, u32) -> i32;

    // SAFETY: Loads embedded resource ID 1 (`assets/kinolux.ico`) sized for the window's DPI,
    // binds it to both window instance and class, and destroys any previously cached handles.
    unsafe {
        let user32_w: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let user32 = GetModuleHandleW(user32_w.as_ptr());
        let h = hwnd as HWND;
        let dpi = if !user32.is_null() {
            GetProcAddress(user32, b"GetDpiForWindow\0".as_ptr())
                .map(|p| {
                    let f: GetDpiForWindowFn = std::mem::transmute(p);
                    f(h)
                })
                .filter(|&d| d > 0)
                .unwrap_or(96)
        } else {
            96
        };
        let metric = |idx: i32| -> i32 {
            if !user32.is_null() {
                if let Some(p) = GetProcAddress(user32, b"GetSystemMetricsForDpi\0".as_ptr()) {
                    let f: GetSystemMetricsForDpiFn = std::mem::transmute(p);
                    let v = f(idx, dpi);
                    if v > 0 {
                        return v;
                    }
                }
            }
            GetSystemMetrics(idx).max(16)
        };

        let big_w = metric(SM_CXICON);
        let big_h = metric(SM_CYICON);
        let sm_w = metric(SM_CXSMICON);
        let sm_h = metric(SM_CYSMICON);

        let hinst: HMODULE = GetModuleHandleW(std::ptr::null());
        let res_id = 1usize as *const u16;
        let big = LoadImageW(hinst, res_id, IMAGE_ICON, big_w, big_h, 0);
        let big = if big.is_null() {
            LoadImageW(hinst, res_id, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE)
        } else {
            big
        };
        let small = LoadImageW(hinst, res_id, IMAGE_ICON, sm_w, sm_h, 0);
        if !big.is_null() {
            SendMessageW(h, WM_SETICON, ICON_BIG as usize, big as isize);
            SetClassLongPtrW(h, GCLP_HICON, big as isize);
        }
        if !small.is_null() {
            SendMessageW(h, WM_SETICON, ICON_SMALL as usize, small as isize);
            SetClassLongPtrW(h, GCLP_HICONSM, small as isize);
        }
        if let Ok(mut guard) = CACHED_ICONS.lock() {
            if let Some((_, old_big, old_small)) =
                guard.replace((hwnd, big as isize, small as isize))
            {
                if old_big != 0 && old_big != big as isize {
                    let _ = DestroyIcon(old_big as _);
                }
                if old_small != 0 && old_small != small as isize {
                    let _ = DestroyIcon(old_small as _);
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn apply_window_icon(_hwnd: isize) {}

#[cfg(windows)]
pub fn begin_window_drag(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, GetCursorPos, HTCAPTION, WM_NCLBUTTONDOWN,
    };
    extern "system" {
        fn ReleaseCapture() -> i32;
    }
    if hwnd == 0 {
        return false;
    }
    // SAFETY: Releases egui/winit mouse capture and invokes DefWindowProcW directly with the real
    // cursor position packed into lParam so native Windows drag & Aero Snap start reliably.
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) == 0 {
            return false;
        }
        let lparam = ((pt.x as u16 as usize) | ((pt.y as u16 as usize) << 16)) as isize;
        ReleaseCapture();
        DefWindowProcW(hwnd as _, WM_NCLBUTTONDOWN, HTCAPTION as usize, lparam);
    }
    true
}

#[cfg(not(windows))]
pub fn begin_window_drag(_hwnd: isize) -> bool {
    false
}

/// Applies native Windows 11 DWM rounded corners (DWMWCP_ROUND = 2, DWMWCP_DONOTROUND = 1).
#[cfg(windows)]
pub fn apply_rounded_corners(hwnd: isize, rounded: bool) {
    use std::sync::OnceLock;
    if hwnd == 0 {
        return;
    }
    type DwmSetWindowAttributeFn = unsafe extern "system" fn(
        hwnd: *mut core::ffi::c_void,
        dw_attribute: u32,
        pv_attribute: *const core::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
    struct CachedDwm {
        _lib: SystemLibrary,
        func: DwmSetWindowAttributeFn,
    }
    // SAFETY: Library handle stays alive inside OnceLock for the process lifetime.
    unsafe impl Send for CachedDwm {}
    unsafe impl Sync for CachedDwm {}
    static DWM: OnceLock<Option<CachedDwm>> = OnceLock::new();

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    let pref: u32 = if rounded { 2 } else { 1 };
    let cached = DWM.get_or_init(|| unsafe {
        let lib = SystemLibrary::load_system32("dwmapi.dll")?;
        let sym = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
            lib.0,
            b"DwmSetWindowAttribute\0".as_ptr(),
        )?;
        let func: DwmSetWindowAttributeFn = std::mem::transmute(sym);
        Some(CachedDwm { _lib: lib, func })
    });
    if let Some(dwm) = cached {
        // SAFETY: Valid cached system function pointer and HWND.
        unsafe {
            let _ = (dwm.func)(
                hwnd as *mut core::ffi::c_void,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&pref as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
pub fn apply_rounded_corners(_hwnd: isize, _rounded: bool) {}

/// Saved Win32 window geometry/style so exiting borderless fullscreen restores exact prior state.
#[derive(Debug, Clone)]
pub struct SavedWindowState {
    pub style: isize,
    pub rect: (i32, i32, i32, i32), // left, top, width, height
    pub was_maximized: bool,
}

/// Switches a Win32 window to true monitor-exact borderless fullscreen (covering taskbar and
/// bypassing `winit` borderless-window sizing bugs on Windows), or restores its saved bounds.
/// Returns `Some((phys_w, phys_h))` of the target monitor when entering fullscreen.
#[cfg(windows)]
pub fn set_borderless_fullscreen(
    hwnd: isize,
    fullscreen: bool,
    saved: &mut Option<SavedWindowState>,
) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
        UpdateWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, IsZoomed, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        GWL_STYLE, HWND_TOP, SWP_FRAMECHANGED, SWP_SHOWWINDOW, SW_MAXIMIZE, SW_RESTORE,
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    if hwnd == 0 {
        return None;
    }

    unsafe {
        let h = hwnd as _;
        if fullscreen {
            if saved.is_none() {
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(h, &mut r) != 0 {
                    *saved = Some(SavedWindowState {
                        style: GetWindowLongPtrW(h, GWL_STYLE),
                        rect: (
                            r.left,
                            r.top,
                            (r.right - r.left).max(1),
                            (r.bottom - r.top).max(1),
                        ),
                        was_maximized: IsZoomed(h) != 0,
                    });
                }
            }

            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) == 0 {
                return None;
            }
            let x = mi.rcMonitor.left;
            let y = mi.rcMonitor.top;
            let w = (mi.rcMonitor.right - mi.rcMonitor.left).max(1);
            let h_px = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(1);

            let cur_style = GetWindowLongPtrW(h, GWL_STYLE);
            let strip = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU)
                as isize;
            let new_style = (cur_style & !strip) | (WS_POPUP as isize);
            SetWindowLongPtrW(h, GWL_STYLE, new_style);
            apply_rounded_corners(hwnd, false);
            if IsZoomed(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            // Only extend the outer OpenGL WS_POPUP by +1px vertically when no monitor is stacked
            // directly underneath, so dual vertical displays never receive a 1px bleed strip.
            let below_pt = POINT {
                x: x + w / 2,
                y: y + h_px + 2,
            };
            let has_monitor_below = !MonitorFromPoint(below_pt, MONITOR_DEFAULTTONULL).is_null();
            let outer_h = if has_monitor_below { h_px } else { h_px + 1 };
            SetWindowPos(
                h,
                HWND_TOP,
                x,
                y,
                w,
                outer_h,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            InvalidateRect(h, std::ptr::null(), 0);
            UpdateWindow(h);
            Some((w, h_px))
        } else {
            if let Some(st) = saved.take() {
                SetWindowLongPtrW(h, GWL_STYLE, st.style);
                let (mut x, mut y, mut w, mut h_px) = st.rect;
                let saved_rc = RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h_px,
                };
                let mon = MonitorFromRect(&saved_rc, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(mon, &mut mi) != 0 {
                    let work = mi.rcWork;
                    let work_w = (work.right - work.left).max(1);
                    let work_h = (work.bottom - work.top).max(1);
                    w = w.min(work_w).max(1);
                    h_px = h_px.min(work_h).max(1);
                    x = x.clamp(work.left, work.right - w);
                    y = y.clamp(work.top, work.bottom - h_px);
                }
                SetWindowPos(
                    h,
                    HWND_TOP,
                    x,
                    y,
                    w,
                    h_px,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                if st.was_maximized {
                    ShowWindow(h, SW_MAXIMIZE);
                    apply_rounded_corners(hwnd, false);
                } else {
                    apply_rounded_corners(hwnd, true);
                }
                InvalidateRect(h, std::ptr::null(), 0);
                UpdateWindow(h);
            }
            None
        }
    }
}

#[cfg(not(windows))]
pub fn set_borderless_fullscreen(
    _hwnd: isize,
    _fullscreen: bool,
    _saved: &mut Option<SavedWindowState>,
) -> Option<(i32, i32)> {
    None
}

// =========================================================================
// Native Win32 Owned Popup Video Window (`HWND`) for zero-copy `libmpv` D3D11 `wid`
//
// IMPORTANT: Uses an owned `WS_POPUP` (`WS_EX_NOACTIVATE`) instead of `WS_CHILD` so the D3D11
// `mpv` swapchain is NOT nested inside the `eframe`/`glow` OpenGL window tree. Nesting a D3D11
// child inside a borderless fullscreen OpenGL parent causes NVIDIA/Windows 11 to promote the
// OpenGL parent (`CANVAS_BLACK`) over the child in pure fullscreen (appearing only when pressing
// `Win` forces DWM composition). With `WS_POPUP` owned by the main `HWND` + `SetWindowRgn` holes,
// video stays above the OpenGL canvas at all times while overlays and clicks pass straight through.
// =========================================================================

#[derive(Debug, Clone)]
pub enum VideoWinEvent {
    MouseMoved,
    SingleClick,
    DoubleClick,
    Wheel(i32),
    KeyDown {
        key: String,
        shift: bool,
        ctrl: bool,
    },
    DroppedFiles(Vec<String>),
}

#[cfg(windows)]
struct OwnerSyncState {
    video_hwnd: isize,
    local_x: i32,
    local_y: i32,
    local_w: i32,
    local_h: i32,
    parent_cw: i32,
    parent_ch: i32,
    last_sx: i32,
    last_sy: i32,
    visible: bool,
    fullscreen: bool,
    rgn_cleared: bool,
}

#[cfg(windows)]
pub struct VideoChildWindow {
    hwnd: isize,
    parent_hwnd: isize,
    rx: std::sync::mpsc::Receiver<VideoWinEvent>,
    _state_ptr: *mut ChildWinState,
    sync_ptr: *mut std::sync::Mutex<OwnerSyncState>,
    right_click: std::sync::Arc<std::sync::Mutex<Option<(f32, f32)>>>,
    hide_cursor: std::sync::Arc<std::sync::atomic::AtomicBool>,
    is_fullscreen: std::sync::Arc<std::sync::atomic::AtomicBool>,
    subclass_installed: bool,
    last_bounds: (i32, i32, i32, i32, bool),
    last_holes: Vec<(i32, i32, i32, i32, i32)>, // (x, y, w, h, radius) in child-local physical pixels
}

#[cfg(windows)]
struct ComctlSubclass {
    _lib: SystemLibrary,
    set_subclass: unsafe extern "system" fn(
        hwnd: windows_sys::Win32::Foundation::HWND,
        pfn: Option<
            unsafe extern "system" fn(
                windows_sys::Win32::Foundation::HWND,
                u32,
                usize,
                isize,
                usize,
                usize,
            ) -> isize,
        >,
        uid: usize,
        ref_data: usize,
    ) -> i32,
    remove_subclass: unsafe extern "system" fn(
        hwnd: windows_sys::Win32::Foundation::HWND,
        pfn: Option<
            unsafe extern "system" fn(
                windows_sys::Win32::Foundation::HWND,
                u32,
                usize,
                isize,
                usize,
                usize,
            ) -> isize,
        >,
        uid: usize,
    ) -> i32,
    def_subclass: unsafe extern "system" fn(
        hwnd: windows_sys::Win32::Foundation::HWND,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize,
}

#[cfg(windows)]
unsafe impl Send for ComctlSubclass {}
#[cfg(windows)]
unsafe impl Sync for ComctlSubclass {}

#[cfg(windows)]
fn comctl_subclass() -> Option<&'static ComctlSubclass> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    static API: OnceLock<Option<ComctlSubclass>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = SystemLibrary::load_system32("comctl32.dll")?;
        let set_subclass = std::mem::transmute(GetProcAddress(lib.0, b"SetWindowSubclass\0".as_ptr())?);
        let remove_subclass =
            std::mem::transmute(GetProcAddress(lib.0, b"RemoveWindowSubclass\0".as_ptr())?);
        let def_subclass = std::mem::transmute(GetProcAddress(lib.0, b"DefSubclassProc\0".as_ptr())?);
        Some(ComctlSubclass {
            _lib: lib,
            set_subclass,
            remove_subclass,
            def_subclass,
        })
    })
    .as_ref()
}

#[cfg(windows)]
const OWNER_SUBCLASS_ID: usize = 0x4C55_4D49; // "LUMI"

#[cfg(windows)]
unsafe extern "system" fn owner_wndproc_subclass(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _uid: usize,
    ref_data: usize,
) -> isize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetClientRect, IsIconic, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            WM_MOVE, WM_NCDESTROY, WM_SIZE, WM_WINDOWPOSCHANGED,
        };

        let Some(api) = comctl_subclass() else {
            return 0;
        };

        if msg == WM_NCDESTROY {
            let _ = (api.remove_subclass)(hwnd, Some(owner_wndproc_subclass), OWNER_SUBCLASS_ID);
            return (api.def_subclass)(hwnd, msg, wparam, lparam);
        }

        // Snapshot and update `ref_data` BEFORE calling `def_subclass` so re-entrant destroy
        // messages inside `def_subclass` can never cause a use-after-free on `ref_data`.
        let pending_pos: Option<(isize, i32, i32, Option<(i32, i32)>)> =
            if matches!(msg, WM_WINDOWPOSCHANGED | WM_MOVE | WM_SIZE) && ref_data != 0 {
                let st_mtx = &*(ref_data as *const std::sync::Mutex<OwnerSyncState>);
                st_mtx.try_lock().ok().and_then(|mut st| {
                    if !st.visible || st.video_hwnd == 0 || IsIconic(hwnd) != 0 {
                        return None;
                    }
                    let mut origin = POINT { x: 0, y: 0 };
                    ClientToScreen(hwnd, &mut origin);
                    let mut cr = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    GetClientRect(hwnd, &mut cr);
                    let new_cw = (cr.right - cr.left).max(1);
                    let new_ch = (cr.bottom - cr.top).max(1);
                    let sx = origin.x + st.local_x;
                    let sy = origin.y + st.local_y;

                    if !st.fullscreen && (new_cw != st.parent_cw || new_ch != st.parent_ch) {
                        let dw = new_cw - st.parent_cw;
                        let dh = new_ch - st.parent_ch;
                        let new_w = (st.local_w + dw).max(1);
                        let new_h = (st.local_h + dh).max(1);
                        st.local_w = new_w;
                        st.local_h = new_h;
                        st.parent_cw = new_cw;
                        st.parent_ch = new_ch;
                        st.last_sx = sx;
                        st.last_sy = sy;
                        // Mark cutouts dirty instead of wiping the region, keeping control bar cutouts intact.
                        st.rgn_cleared = true;
                        Some((st.video_hwnd, sx, sy, Some((new_w, new_h))))
                    } else if sx != st.last_sx || sy != st.last_sy {
                        st.last_sx = sx;
                        st.last_sy = sy;
                        Some((st.video_hwnd, sx, sy, None))
                    } else {
                        None
                    }
                })
            } else {
                None
            };

        let ret = (api.def_subclass)(hwnd, msg, wparam, lparam);

        if let Some((video_hwnd, sx, sy, new_size)) = pending_pos {
            match new_size {
                Some((new_w, new_h)) => {
                    SetWindowPos(
                        video_hwnd as _,
                        std::ptr::null_mut(),
                        sx,
                        sy,
                        new_w,
                        new_h,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                None => {
                    SetWindowPos(
                        video_hwnd as _,
                        std::ptr::null_mut(),
                        sx,
                        sy,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                    );
                }
            }
        }

        ret
    }))
    .unwrap_or(0)
}

#[cfg(windows)]
struct ChildWinState {
    tx: std::sync::mpsc::Sender<VideoWinEvent>,
    egui_ctx: eframe::egui::Context,
    parent_hwnd: isize,
    last_mouse_xy: std::cell::Cell<(i32, i32)>,
    right_click: std::sync::Arc<std::sync::Mutex<Option<(f32, f32)>>>,
    hide_cursor: std::sync::Arc<std::sync::atomic::AtomicBool>,
    is_fullscreen: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(windows)]
impl VideoChildWindow {
    pub fn create(parent_hwnd: isize, egui_ctx: eframe::egui::Context) -> Option<Self> {
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, Mutex, Once};
        use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH};
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::Shell::DragAcceptFiles;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, LoadCursorW, RegisterClassW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
            IDC_ARROW, WNDCLASSW, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_POPUP,
        };

        if parent_hwnd == 0 {
            return None;
        }

        static REGISTER: Once = Once::new();
        let class_name: Vec<u16> = "KinoluxVideoPopupClass\0".encode_utf16().collect();

        // SAFETY: Registers a standard Win32 window class once with our valid `video_child_wndproc`.
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            REGISTER.call_once(|| {
                let wc = WNDCLASSW {
                    style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(video_child_wndproc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: std::ptr::null_mut(),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: GetStockObject(BLACK_BRUSH) as _,
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class_name.as_ptr(),
                };
                let _ = RegisterClassW(&wc);
            });

            let (tx, rx) = std::sync::mpsc::channel();
            let right_click = Arc::new(Mutex::new(None));
            let hide_cursor = Arc::new(AtomicBool::new(false));
            let is_fullscreen = Arc::new(AtomicBool::new(false));
            let state = Box::new(ChildWinState {
                tx,
                egui_ctx,
                parent_hwnd,
                last_mouse_xy: std::cell::Cell::new((-1, -1)),
                right_click: Arc::clone(&right_click),
                hide_cursor: Arc::clone(&hide_cursor),
                is_fullscreen: Arc::clone(&is_fullscreen),
            });
            let state_ptr = Box::into_raw(state);

            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                std::ptr::null(),
                WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                16,
                16,
                parent_hwnd as _,
                std::ptr::null_mut(),
                hinst,
                state_ptr.cast(),
            );
            if hwnd.is_null() {
                drop(Box::from_raw(state_ptr));
                return None;
            }
            DragAcceptFiles(hwnd, 1);

            let sync_ptr = Box::into_raw(Box::new(std::sync::Mutex::new(OwnerSyncState {
                video_hwnd: hwnd as isize,
                local_x: 0,
                local_y: 0,
                local_w: 16,
                local_h: 16,
                parent_cw: 16,
                parent_ch: 16,
                last_sx: 0,
                last_sy: 0,
                visible: false,
                fullscreen: false,
                rgn_cleared: false,
            })));
            let subclass_installed = if let Some(api) = comctl_subclass() {
                (api.set_subclass)(
                    parent_hwnd as _,
                    Some(owner_wndproc_subclass),
                    OWNER_SUBCLASS_ID,
                    sync_ptr as usize,
                ) != 0
            } else {
                false
            };

            Some(Self {
                hwnd: hwnd as isize,
                parent_hwnd,
                rx,
                _state_ptr: state_ptr,
                sync_ptr,
                right_click,
                hide_cursor,
                is_fullscreen,
                subclass_installed,
                last_bounds: (0, 0, 16, 16, false),
                last_holes: Vec::new(),
            })
        }
    }

    pub fn set_fullscreen_mode(&mut self, fullscreen: bool) {
        self.is_fullscreen
            .store(fullscreen, std::sync::atomic::Ordering::Release);
        if !self.sync_ptr.is_null() {
            // SAFETY: Valid until `Drop`.
            if let Ok(mut st) = unsafe { (*self.sync_ptr).lock() } {
                st.fullscreen = fullscreen;
            }
        }
    }

    pub fn set_hide_cursor(&self, hide: bool) {
        self.hide_cursor
            .store(hide, std::sync::atomic::Ordering::Release);
    }

    pub fn take_right_click(&self) -> Option<(f32, f32)> {
        self.right_click.lock().ok().and_then(|mut g| g.take())
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    pub fn drain_events(&self) -> Vec<VideoWinEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Moves/resizes and shows/hides the owned popup video window using screen coordinates
    /// derived from the owner window's client origin (`ClientToScreen`).
    pub fn set_bounds(&mut self, x: i32, y: i32, w: i32, h: i32, visible: bool) {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA,
        };
        let w = w.max(1);
        let h = h.max(1);
        let (sx, sy, should_show, cw, ch) = unsafe {
            let iconic = IsIconic(self.parent_hwnd as _) != 0;
            let mut origin = POINT { x: 0, y: 0 };
            let mut cr = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if !iconic {
                ClientToScreen(self.parent_hwnd as _, &mut origin);
                windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(
                    self.parent_hwnd as _,
                    &mut cr,
                );
            }
            (
                origin.x + x,
                origin.y + y,
                visible && !iconic,
                (cr.right - cr.left).max(1),
                (cr.bottom - cr.top).max(1),
            )
        };
        if !self.sync_ptr.is_null() {
            // SAFETY: `sync_ptr` stays alive until after subclass removal in `Drop`.
            if let Ok(mut st) = unsafe { (*self.sync_ptr).lock() } {
                st.local_x = x;
                st.local_y = y;
                st.local_w = w;
                st.local_h = h;
                st.parent_cw = cw;
                st.parent_ch = ch;
                st.last_sx = sx;
                st.last_sy = sy;
                st.visible = should_show;
            }
        }
        let next = (sx, sy, w, h, should_show);
        if self.last_bounds == next {
            return;
        }
        let was_visible = self.last_bounds.4;
        let size_changed = self.last_bounds.2 != w || self.last_bounds.3 != h;
        self.last_bounds = next;
        if size_changed {
            // Invalidate cached SetWindowRgn holes so resize/maximize rebuilds `full_rgn` cleanly.
            self.last_holes.clear();
        }

        // SAFETY: `self.hwnd` is owned by this struct and valid until `Drop`.
        unsafe {
            if !should_show {
                if was_visible {
                    ShowWindow(self.hwnd as _, SW_HIDE);
                }
                return;
            }
            SetWindowPos(
                self.hwnd as _,
                std::ptr::null_mut(),
                sx,
                sy,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            if !was_visible {
                ShowWindow(self.hwnd as _, SW_SHOWNA);
            }
        }
    }

    /// Cuts out overlay rects (`(x, y, w, h, corner_radius)` in child-local physical pixels)
    /// using `SetWindowRgn` so original `egui` UI (toast pill, stats HUD, overlay inspector drawer,
    /// popups, fullscreen bars) renders seamlessly ON TOP of D3D11 video without ever resizing or
    /// squeezing the video swapchain!
    pub fn set_cutouts(&mut self, holes: &[(i32, i32, i32, i32, i32)]) {
        use windows_sys::Win32::Graphics::Gdi::{
            CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
        };
        if !self.last_bounds.4 {
            return;
        }
        if !self.sync_ptr.is_null() {
            // SAFETY: Valid until `Drop`.
            if let Ok(mut st) = unsafe { (*self.sync_ptr).lock() } {
                if st.rgn_cleared {
                    st.rgn_cleared = false;
                    self.last_holes.clear();
                }
            }
        }
        if self.last_holes == holes {
            return;
        }
        self.last_holes = holes.to_vec();

        // SAFETY: Valid GDI region handles created/destroyed properly. Windows owns the final
        // region passed to `SetWindowRgn` so we must NOT delete `full_rgn` after setting it.
        // Passing `bRedraw = 0` avoids forced synchronous GDI erase/repaint flashes over the
        // D3D11 Flip swapchain (which otherwise can trigger brief horizontal white bars).
        unsafe {
            if holes.is_empty() {
                SetWindowRgn(self.hwnd as _, std::ptr::null_mut(), 0);
                return;
            }
            let (_, _, vw, vh, _) = self.last_bounds;
            let full_rgn = CreateRectRgn(0, 0, vw.max(1), vh.max(1));
            if full_rgn.is_null() {
                return;
            }
            for &(x, y, w, h, radius) in holes {
                if w <= 0 || h <= 0 {
                    continue;
                }
                let hole_rgn = if radius > 0 {
                    let r = radius.min(w / 2).min(h / 2).max(0);
                    let d = r * 2;
                    CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, d, d)
                } else {
                    CreateRectRgn(x, y, x + w, y + h)
                };
                if !hole_rgn.is_null() {
                    let _ = CombineRgn(full_rgn, full_rgn, hole_rgn, RGN_DIFF);
                    let _ = DeleteObject(hole_rgn);
                }
            }
            let _ = SetWindowRgn(self.hwnd as _, full_rgn, 0);
        }
    }
}

#[cfg(windows)]
impl Drop for VideoChildWindow {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyWindow, IsWindow, SetWindowLongPtrW, GWLP_USERDATA,
        };
        // SAFETY: Remove owner subclass FIRST so it can never dereference `sync_ptr` or `hwnd`,
        // verify window handles are still alive via `IsWindow`, then destroy and free state.
        unsafe {
            if self.subclass_installed {
                if IsWindow(self.parent_hwnd as _) != 0 {
                    if let Some(api) = comctl_subclass() {
                        let _ = (api.remove_subclass)(
                            self.parent_hwnd as _,
                            Some(owner_wndproc_subclass),
                            OWNER_SUBCLASS_ID,
                        );
                    }
                }
                self.subclass_installed = false;
            }
            if self.hwnd != 0 {
                if IsWindow(self.hwnd as _) != 0 {
                    SetWindowLongPtrW(self.hwnd as _, GWLP_USERDATA, 0);
                    DestroyWindow(self.hwnd as _);
                }
                self.hwnd = 0;
            }
            if !self.sync_ptr.is_null() {
                drop(Box::from_raw(self.sync_ptr));
                self.sync_ptr = std::ptr::null_mut();
            }
            if !self._state_ptr.is_null() {
                drop(Box::from_raw(self._state_ptr));
                self._state_ptr = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn video_child_wndproc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DefWindowProcW, GetWindowLongPtrW, SetCursor, SetWindowLongPtrW, CREATESTRUCTW,
            GWLP_USERDATA, HTCLIENT, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK,
            WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST,
            WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN,
        };

        if msg == WM_NCCREATE {
            if lparam == 0 {
                return 0;
            }
            let cs = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return 1;
        }

        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ChildWinState;
        if !ptr.is_null() {
            // Shared reference only: mutable state lives behind `Cell`/`AtomicBool`/`Mutex`.
            let st = &*ptr;
            match msg {
                WM_ERASEBKGND => return 1,
                WM_SETCURSOR => {
                    if st.hide_cursor.load(Ordering::Acquire) && (lparam & 0xFFFF) == HTCLIENT as isize
                    {
                        SetCursor(std::ptr::null_mut());
                        return 1;
                    }
                }
                WM_NCHITTEST => {
                    // `VideoChildWindow` is an owned WS_POPUP; returning HTLEFT/HTRIGHT here would
                    // resize only the video popup without resizing the owner window.
                }
                WM_MOUSEMOVE => {
                    let x = (lparam & 0xFFFF) as i16 as i32;
                    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                    let prev = st.last_mouse_xy.get();
                    if (x - prev.0).abs() > 2 || (y - prev.1).abs() > 2 {
                        st.last_mouse_xy.set((x, y));
                        let _ = st.tx.send(VideoWinEvent::MouseMoved);
                        st.egui_ctx.request_repaint();
                    }
                    return 0;
                }
                WM_LBUTTONDOWN => {
                    let _ = st.tx.send(VideoWinEvent::SingleClick);
                    st.egui_ctx.request_repaint();
                    return 0;
                }
                WM_LBUTTONDBLCLK => {
                    let _ = st.tx.send(VideoWinEvent::DoubleClick);
                    st.egui_ctx.request_repaint();
                    return 0;
                }
                WM_RBUTTONUP => {
                    let x = (lparam & 0xFFFF) as i16 as f32;
                    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                    if let Ok(mut g) = st.right_click.lock() {
                        *g = Some((x, y));
                    }
                    st.egui_ctx.request_repaint();
                    return 0;
                }
                WM_MOUSEWHEEL => {
                    let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
                    if delta != 0 {
                        let _ = st.tx.send(VideoWinEvent::Wheel(delta));
                        st.egui_ctx.request_repaint();
                    }
                    return 0;
                }
                WM_SYSKEYDOWN => {
                    let vk = wparam as u32;
                    let alt_down = (lparam & (1 << 29)) != 0;
                    if alt_down || matches!(vk, 0x73 | 0x09 | 0x0D) {
                        return DefWindowProcW(hwnd, msg, wparam, lparam);
                    }
                    let is_repeat = (lparam & (1 << 30)) != 0;
                    if !is_repeat {
                        if let Some(name) = vk_to_egui_key_name(vk) {
                            extern "system" {
                                fn GetKeyState(n_virt_key: i32) -> i16;
                            }
                            let shift = (GetKeyState(0x10) as u16 & 0x8000) != 0;
                            let ctrl = (GetKeyState(0x11) as u16 & 0x8000) != 0;
                            let _ = st.tx.send(VideoWinEvent::KeyDown {
                                key: name.to_string(),
                                shift,
                                ctrl,
                            });
                            st.egui_ctx.request_repaint();
                        }
                    }
                    return 0;
                }
                WM_KEYDOWN => {
                    // Ignore OS key auto-repeat so holding Space/F/M/V/H/I doesn't flicker toggles.
                    let is_repeat = (lparam & (1 << 30)) != 0;
                    if !is_repeat {
                        if let Some(name) = vk_to_egui_key_name(wparam as u32) {
                            extern "system" {
                                fn GetKeyState(n_virt_key: i32) -> i16;
                            }
                            let shift = (GetKeyState(0x10) as u16 & 0x8000) != 0;
                            let ctrl = (GetKeyState(0x11) as u16 & 0x8000) != 0;
                            let _ = st.tx.send(VideoWinEvent::KeyDown {
                                key: name.to_string(),
                                shift,
                                ctrl,
                            });
                            st.egui_ctx.request_repaint();
                        }
                    }
                    return 0;
                }
                WM_DROPFILES => {
                    let hdrop = wparam as HDROP;
                    let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
                    let mut paths = Vec::new();
                    if count != u32::MAX {
                        for i in 0..count {
                            let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0);
                            if len > 0 {
                                let mut buf = vec![0u16; (len + 1) as usize];
                                let copied = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
                                if copied > 0 {
                                    let end = (copied as usize).min(buf.len());
                                    if let Some(nul) = buf[..end].iter().position(|&c| c == 0) {
                                        paths.push(String::from_utf16_lossy(&buf[..nul]));
                                    } else {
                                        paths.push(String::from_utf16_lossy(&buf[..end]));
                                    }
                                }
                            }
                        }
                    }
                    DragFinish(hdrop);
                    if !paths.is_empty() {
                        let _ = st.tx.send(VideoWinEvent::DroppedFiles(paths));
                        st.egui_ctx.request_repaint();
                    }
                    return 0;
                }
                _ => {}
            }
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }))
    .unwrap_or(0)
}

fn vk_to_egui_key_name(vk: u32) -> Option<&'static str> {
    match vk {
        0x20 => Some("Space"),
        0x1B => Some("Escape"),
        0x09 => Some("Tab"),
        0x08 => Some("Backspace"),
        0x0D => Some("Enter"),
        0x21 => Some("PageUp"),
        0x22 => Some("PageDown"),
        0x23 => Some("End"),
        0x24 => Some("Home"),
        0x25 => Some("ArrowLeft"),
        0x27 => Some("ArrowRight"),
        0x26 => Some("ArrowUp"),
        0x28 => Some("ArrowDown"),
        0x2D => Some("Insert"),
        0x2E => Some("Delete"),
        0x30 => Some("Num0"),
        0x31 => Some("Num1"),
        0x32 => Some("Num2"),
        0x33 => Some("Num3"),
        0x34 => Some("Num4"),
        0x35 => Some("Num5"),
        0x36 => Some("Num6"),
        0x37 => Some("Num7"),
        0x38 => Some("Num8"),
        0x39 => Some("Num9"),
        0x41 => Some("A"),
        0x42 => Some("B"),
        0x43 => Some("C"),
        0x44 => Some("D"),
        0x45 => Some("E"),
        0x46 => Some("F"),
        0x47 => Some("G"),
        0x48 => Some("H"),
        0x49 => Some("I"),
        0x4A => Some("J"),
        0x4B => Some("K"),
        0x4C => Some("L"),
        0x4D => Some("M"),
        0x4E => Some("N"),
        0x4F => Some("O"),
        0x50 => Some("P"),
        0x51 => Some("Q"),
        0x52 => Some("R"),
        0x53 => Some("S"),
        0x54 => Some("T"),
        0x55 => Some("U"),
        0x56 => Some("V"),
        0x57 => Some("W"),
        0x58 => Some("X"),
        0x59 => Some("Y"),
        0x5A => Some("Z"),
        0x60 => Some("Num0"),
        0x61 => Some("Num1"),
        0x62 => Some("Num2"),
        0x63 => Some("Num3"),
        0x64 => Some("Num4"),
        0x65 => Some("Num5"),
        0x66 => Some("Num6"),
        0x67 => Some("Num7"),
        0x68 => Some("Num8"),
        0x69 => Some("Num9"),
        0x6A => Some("Asterisk"),
        0x6B => Some("Plus"),
        0x6D => Some("Minus"),
        0x6E => Some("Period"),
        0x6F => Some("Slash"),
        0x70 => Some("F1"),
        0x71 => Some("F2"),
        0x72 => Some("F3"),
        0x73 => Some("F4"),
        0x74 => Some("F5"),
        0x75 => Some("F6"),
        0x76 => Some("F7"),
        0x77 => Some("F8"),
        0x78 => Some("F9"),
        0x79 => Some("F10"),
        0x7A => Some("F11"),
        0x7B => Some("F12"),
        0xAD => Some("VolumeMute"),
        0xAE => Some("VolumeDown"),
        0xAF => Some("VolumeUp"),
        0xB0 => Some("MediaNextTrack"),
        0xB1 => Some("MediaPrevTrack"),
        0xB2 => Some("MediaStop"),
        0xB3 => Some("MediaPlayPause"),
        0xDB => Some("OpenBracket"),
        0xDD => Some("CloseBracket"),
        0xBC => Some("Comma"),
        0xBE => Some("Period"),
        0xDC => Some("Backslash"),
        0xBA => Some("Semicolon"),
        0xDE => Some("Quote"),
        0xBF => Some("Slash"),
        0xBD => Some("Minus"),
        0xBB => Some("Equals"),
        _ => None,
    }
}

#[cfg(not(windows))]
pub struct VideoChildWindow;

#[cfg(not(windows))]
impl VideoChildWindow {
    pub fn create(_parent_hwnd: isize, _egui_ctx: eframe::egui::Context) -> Option<Self> {
        None
    }
    pub fn hwnd(&self) -> isize {
        0
    }
    pub fn drain_events(&self) -> Vec<VideoWinEvent> {
        Vec::new()
    }
    pub fn set_bounds(&mut self, _x: i32, _y: i32, _w: i32, _h: i32, _visible: bool) {}
    pub fn set_cutouts(&mut self, _holes: &[(i32, i32, i32, i32, i32)]) {}
    pub fn set_fullscreen_mode(&mut self, _fullscreen: bool) {}
    pub fn set_hide_cursor(&self, _hide: bool) {}
    pub fn take_right_click(&self) -> Option<(f32, f32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::vk_to_egui_key_name;

    #[test]
    fn vk_mapping_covers_navigation_numpad_and_media() {
        assert_eq!(vk_to_egui_key_name(0x20), Some("Space"));
        assert_eq!(vk_to_egui_key_name(0x2E), Some("Delete"));
        assert_eq!(vk_to_egui_key_name(0x2D), Some("Insert"));
        assert_eq!(vk_to_egui_key_name(0x24), Some("Home"));
        assert_eq!(vk_to_egui_key_name(0x23), Some("End"));
        assert_eq!(vk_to_egui_key_name(0x21), Some("PageUp"));
        assert_eq!(vk_to_egui_key_name(0x22), Some("PageDown"));
        assert_eq!(vk_to_egui_key_name(0x60), Some("Num0"));
        assert_eq!(vk_to_egui_key_name(0x69), Some("Num9"));
        assert_eq!(vk_to_egui_key_name(0x6B), Some("Plus"));
        assert_eq!(vk_to_egui_key_name(0x6D), Some("Minus"));
        assert_eq!(vk_to_egui_key_name(0xB3), Some("MediaPlayPause"));
        assert_eq!(vk_to_egui_key_name(0xB0), Some("MediaNextTrack"));
        assert_eq!(vk_to_egui_key_name(0xAD), Some("VolumeMute"));
        assert_eq!(vk_to_egui_key_name(0xFF), None);
    }
}
