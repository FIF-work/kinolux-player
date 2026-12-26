//! Runtime-loaded C ABI bindings for `libmpv-2.dll` (client API v2 & OpenGL render API).
//!
//! Loading `libmpv-2.dll` dynamically avoids link-time `.lib`/`.dll.a` mismatch across toolchains
//! and lets the UI present a clear diagnostic if the DLL is missing.

#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_double, c_int, c_void};
use std::path::Path;

use libloading::Library;

// --- libmpv format constants ---
pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

// --- libmpv event IDs ---
pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_AUDIO_RECONFIG: c_int = 18;
pub const MPV_EVENT_SEEK: c_int = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

// --- libmpv end file reasons ---
pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

// --- libmpv render API constants ---
pub const MPV_RENDER_API_TYPE_OPENGL: &[u8] = b"opengl\0";
pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
// Reserved libmpv render API parameters (retained for ABI completeness).
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_PARAM_SKIP_RENDERING: c_int = 13;
pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_render_context {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct mpv_event_log_message {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
pub struct mpv_render_param {
    pub type_: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_init_params {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type mpv_wakeup_cb = Option<unsafe extern "C" fn(ctx: *mut c_void)>;
pub type mpv_render_update_cb = Option<unsafe extern "C" fn(cb_ctx: *mut c_void)>;

/// Loaded function pointers for `libmpv-2.dll`.
/// Kept alive for the full lifetime of any `mpv_handle` created from it.
pub struct MpvLib {
    _lib: Library,
    pub client_api_version: unsafe extern "C" fn() -> u64,
    pub error_string: unsafe extern "C" fn(error: c_int) -> *const c_char,
    pub free: unsafe extern "C" fn(data: *mut c_void),
    pub create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub initialize: unsafe extern "C" fn(ctx: *mut mpv_handle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(ctx: *mut mpv_handle),
    pub set_option_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int,
    pub command: unsafe extern "C" fn(ctx: *mut mpv_handle, args: *const *const c_char) -> c_int,
    pub command_async:
        unsafe extern "C" fn(ctx: *mut mpv_handle, reply_userdata: u64, args: *const *const c_char) -> c_int,
    pub set_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub set_property_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int,
    pub get_property: unsafe extern "C" fn(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int,
    pub get_property_string:
        unsafe extern "C" fn(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char,
    pub observe_property: unsafe extern "C" fn(
        mpv: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    pub wait_event: unsafe extern "C" fn(ctx: *mut mpv_handle, timeout: c_double) -> *mut mpv_event,
    pub set_wakeup_callback:
        unsafe extern "C" fn(ctx: *mut mpv_handle, cb: mpv_wakeup_cb, d: *mut c_void),
    pub request_log_messages:
        unsafe extern "C" fn(ctx: *mut mpv_handle, min_level: *const c_char) -> c_int,
    pub render_context_create: unsafe extern "C" fn(
        res: *mut *mut mpv_render_context,
        mpv: *mut mpv_handle,
        params: *mut mpv_render_param,
    ) -> c_int,
    pub render_context_set_update_callback: unsafe extern "C" fn(
        ctx: *mut mpv_render_context,
        callback: mpv_render_update_cb,
        callback_ctx: *mut c_void,
    ),
    pub render_context_update: unsafe extern "C" fn(ctx: *mut mpv_render_context) -> u64,
    pub render_context_render:
        unsafe extern "C" fn(ctx: *mut mpv_render_context, params: *mut mpv_render_param) -> c_int,
    pub render_context_report_swap: unsafe extern "C" fn(ctx: *mut mpv_render_context),
    pub render_context_free: unsafe extern "C" fn(ctx: *mut mpv_render_context),
}

// SAFETY: libmpv guarantees its C functions are thread-safe to invoke across threads
// (with OpenGL render context calls restricted to the thread holding the current GL context).
unsafe impl Send for MpvLib {}
unsafe impl Sync for MpvLib {}

impl MpvLib {
    /// Loads `libmpv-2.dll` (or `mpv-2.dll`) from the given path.
    pub fn load_from(path: &Path) -> anyhow::Result<Self> {
        // SAFETY: The path points to a standard libmpv dynamic library exporting the v2 C ABI.
        // All symbols are checked upon load and retained inside `MpvLib` while `_lib` lives.
        unsafe {
            let lib = Library::new(path)?;
            let client_api_version: unsafe extern "C" fn() -> u64 =
                *lib.get(b"mpv_client_api_version\0")?;
            let ver = client_api_version();
            let major = ver >> 16;
            let minor = ver & 0xFFFF;
            if major != 2 {
                anyhow::bail!(
                    "不支持的 libmpv API 版本: {major}.{minor}（需要 v2.x）"
                );
            }
            Ok(Self {
                client_api_version,
                error_string: *lib.get(b"mpv_error_string\0")?,
                free: *lib.get(b"mpv_free\0")?,
                create: *lib.get(b"mpv_create\0")?,
                initialize: *lib.get(b"mpv_initialize\0")?,
                terminate_destroy: *lib.get(b"mpv_terminate_destroy\0")?,
                set_option_string: *lib.get(b"mpv_set_option_string\0")?,
                command: *lib.get(b"mpv_command\0")?,
                command_async: *lib.get(b"mpv_command_async\0")?,
                set_property: *lib.get(b"mpv_set_property\0")?,
                set_property_string: *lib.get(b"mpv_set_property_string\0")?,
                get_property: *lib.get(b"mpv_get_property\0")?,
                get_property_string: *lib.get(b"mpv_get_property_string\0")?,
                observe_property: *lib.get(b"mpv_observe_property\0")?,
                wait_event: *lib.get(b"mpv_wait_event\0")?,
                set_wakeup_callback: *lib.get(b"mpv_set_wakeup_callback\0")?,
                request_log_messages: *lib.get(b"mpv_request_log_messages\0")?,
                render_context_create: *lib.get(b"mpv_render_context_create\0")?,
                render_context_set_update_callback: *lib
                    .get(b"mpv_render_context_set_update_callback\0")?,
                render_context_update: *lib.get(b"mpv_render_context_update\0")?,
                render_context_render: *lib.get(b"mpv_render_context_render\0")?,
                render_context_report_swap: *lib.get(b"mpv_render_context_report_swap\0")?,
                render_context_free: *lib.get(b"mpv_render_context_free\0")?,
                _lib: lib,
            })
        }
    }

    /// Searches common local/bundled/PATH locations for `libmpv-2.dll`.
    pub fn load_auto() -> anyhow::Result<(Self, String)> {
        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("libmpv-2.dll"));
                candidates.push(dir.join("mpv-2.dll"));
                candidates.push(dir.join("runtime").join("libmpv-2.dll"));
                candidates.push(dir.join("runtime").join("mpv-2.dll"));
                // Also support running straight from target/debug or target/release during dev.
                if let Some(p1) = dir.parent() {
                    if let Some(p2) = p1.parent() {
                        candidates.push(p2.join("runtime").join("libmpv-2.dll"));
                        candidates.push(p2.join("runtime").join("mpv-2.dll"));
                    }
                }
            }
        }
        candidates.push(Path::new("runtime/libmpv-2.dll").to_path_buf());
        candidates.push(Path::new("runtime/mpv-2.dll").to_path_buf());

        let mut errors = Vec::new();
        for c in candidates {
            if c.exists() {
                match Self::load_from(&c) {
                    Ok(lib) => return Ok((lib, c.display().to_string())),
                    Err(e) => errors.push(format!("{}: {e}", c.display())),
                }
            }
        }
        anyhow::bail!(
            "未找到 libmpv-2.dll。请将其放置于程序目录或 runtime/ 目录下。\n尝试详情: {}",
            errors.join("; ")
        )
    }
}
