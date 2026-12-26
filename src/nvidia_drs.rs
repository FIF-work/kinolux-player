//! Native NVIDIA Driver Settings (`nvapi64.dll` DRS) integration for per-application
//! **NVIDIA Smooth Motion** (`0xB0D384C0`) and global **RTX Video Super Resolution** quality level (`1..=4` / Auto).

#[derive(Debug, Clone, Default)]
pub struct NvidiaEnhanceStatus {
    pub nvapi_available: bool,
    pub profile_exists: bool,
    pub smooth_motion_drs_supported: bool,
    pub smooth_motion_enabled: bool,
    pub fast_sync_enabled: bool,
    pub vsr_quality: Option<u32>, // 1..=4 when present
    pub vsr_auto: bool,
    pub vsr_reg_subkey: Option<String>,
}

#[cfg(windows)]
mod imp {
    use super::NvidiaEnhanceStatus;
    use anyhow::{bail, Result};
    use std::alloc::{alloc_zeroed, handle_alloc_error, Layout};
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    extern "system" {
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn GetExitCodeProcess(h_process: *mut c_void, lp_exit_code: *mut u32) -> i32;
    }

    const WAIT_OBJECT_0: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ELEVATED_REG_TIMEOUT_MS: u32 = 30_000;

    const NVAPI_OK: i32 = 0;
    const NVAPI_INVALID_USER_PRIVILEGE: i32 = -137;
    const NVAPI_SETTING_NOT_FOUND: i32 = -160;
    const NVAPI_EXECUTABLE_ALREADY_IN_USE: i32 = -167;

    const NVAPI_UNICODE_STRING_MAX: usize = 2048;
    const NVAPI_BINARY_DATA_MAX: usize = 4096;

    const FID_INITIALIZE: u32 = 0x0150_E828;
    const FID_UNLOAD: u32 = 0xD22B_DD7E;
    const FID_DRS_CREATE_SESSION: u32 = 0x0694_D52E;
    const FID_DRS_DESTROY_SESSION: u32 = 0xDAD9_CFF8;
    const FID_DRS_LOAD_SETTINGS: u32 = 0x375D_BD6B;
    const FID_DRS_SAVE_SETTINGS: u32 = 0xFCBC_7E14;
    const FID_DRS_FIND_PROFILE_BY_NAME: u32 = 0x7E4A_9A0B;
    const FID_DRS_CREATE_PROFILE: u32 = 0xCC17_6068;
    const FID_DRS_CREATE_APPLICATION: u32 = 0x4347_A9DE;
    const FID_DRS_GET_SETTING: u32 = 0x73BF_8338;
    const FID_DRS_SET_SETTING: u32 = 0x577D_D202;
    const FID_DRS_DELETE_PROFILE_SETTING: u32 = 0xE4A2_6362;
    const FID_DRS_GET_SETTING_NAME: u32 = 0xD61C_BE6E;

    const SETTING_SMOOTH_MOTION: u32 = 0xB0D3_84C0;
    const SETTING_SMOOTH_MOTION_APIS: u32 = 0xB0CC_0875;
    const SMOOTH_MOTION_ALL_APIS: u32 = 0x7; // DX12 (1) | DX11 (2) | Vulkan (4)
    const SETTING_VSYNC_MODE: u32 = 0x00A8_79CF;
    const VSYNC_FAST_SYNC: u32 = 0x1888_8888;
    const VSYNC_MODE_PASSIVE: u32 = 0x6092_5292;
    const NVDRS_DWORD_TYPE: u32 = 0;

    const PROFILE_NAME: &str = "Kinolux Player";
    const DISPLAY_CLASS_KEY: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    const VAL_VSR_QUALITY: &str = "_User_Global_VAL_SuperResolution";
    const VAL_VSR_AUTO: &str = "_User_Global_VAL_SuperResolution_Auto";

    #[derive(Clone, Copy)]
    struct SavedDrsState {
        smooth_motion_apis: Option<u32>,
        vsync_mode: Option<u32>,
    }

    static PREV_DRS_STATE: OnceLock<Mutex<Option<SavedDrsState>>> = OnceLock::new();

    fn prev_drs_state() -> &'static Mutex<Option<SavedDrsState>> {
        PREV_DRS_STATE.get_or_init(|| Mutex::new(None))
    }

    const fn make_nvapi_version(size: usize, ver: u32) -> u32 {
        (size as u32) | (ver << 16)
    }

    #[repr(C)]
    struct NvDrsProfileV1 {
        version: u32,
        profile_name: [u16; NVAPI_UNICODE_STRING_MAX],
        gpu_support: u32,
        is_predefined: u32,
        num_of_apps: u32,
        num_of_settings: u32,
    }

    #[repr(C)]
    struct NvDrsApplicationV1 {
        version: u32,
        is_predefined: u32,
        app_name: [u16; NVAPI_UNICODE_STRING_MAX],
        user_friendly_name: [u16; NVAPI_UNICODE_STRING_MAX],
        launcher: [u16; NVAPI_UNICODE_STRING_MAX],
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct NvDrsBinarySetting {
        value_length: u32,
        value_data: [u8; NVAPI_BINARY_DATA_MAX],
    }

    #[repr(C)]
    union NvDrsValueUnion {
        u32_value: u32,
        binary_value: NvDrsBinarySetting,
        wsz_value: [u16; NVAPI_UNICODE_STRING_MAX],
    }

    #[repr(C)]
    struct NvDrsSettingV1 {
        version: u32,
        setting_name: [u16; NVAPI_UNICODE_STRING_MAX],
        setting_id: u32,
        setting_type: u32,
        setting_location: u32,
        is_current_predefined: u32,
        is_predefined_valid: u32,
        predefined: NvDrsValueUnion,
        current: NvDrsValueUnion,
    }

    const _: () = assert!(std::mem::size_of::<NvDrsProfileV1>() == 4116);
    const _: () = assert!(std::mem::size_of::<NvDrsApplicationV1>() == 12296);
    const _: () = assert!(std::mem::size_of::<NvDrsBinarySetting>() == 4100);
    const _: () = assert!(std::mem::size_of::<NvDrsSettingV1>() == 12320);

    fn write_utf16_buf(dst: &mut [u16; NVAPI_UNICODE_STRING_MAX], s: &str) {
        dst.fill(0);
        for (i, ch) in s.encode_utf16().take(NVAPI_UNICODE_STRING_MAX - 1).enumerate() {
            dst[i] = ch;
        }
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct SystemLibrary(HMODULE);

    impl Drop for SystemLibrary {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was returned by `LoadLibraryExW` and is freed once.
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
    }

    struct InitGuard {
        unload: unsafe extern "C" fn() -> i32,
        active: bool,
    }

    impl Drop for InitGuard {
        fn drop(&mut self) {
            if self.active {
                // SAFETY: Balances a successful `NvAPI_Initialize` call on early return.
                unsafe {
                    let _ = (self.unload)();
                }
            }
        }
    }

    struct NvApiDrs {
        _lib: SystemLibrary,
        unload: unsafe extern "C" fn() -> i32,
        create_session: unsafe extern "C" fn(*mut *mut c_void) -> i32,
        destroy_session: unsafe extern "C" fn(*mut c_void) -> i32,
        load_settings: unsafe extern "C" fn(*mut c_void) -> i32,
        save_settings: unsafe extern "C" fn(*mut c_void) -> i32,
        find_profile: unsafe extern "C" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32,
        create_profile:
            unsafe extern "C" fn(*mut c_void, *mut NvDrsProfileV1, *mut *mut c_void) -> i32,
        create_application:
            unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsApplicationV1) -> i32,
        get_setting:
            unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut NvDrsSettingV1) -> i32,
        set_setting: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut NvDrsSettingV1) -> i32,
        delete_profile_setting: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, u32) -> i32>,
        get_setting_name: unsafe extern "C" fn(u32, *mut u16) -> i32,
    }

    impl NvApiDrs {
        fn open() -> Result<Self> {
            // SAFETY: Loads `nvapi64.dll` strictly from System32 to avoid DLL hijacking and
            // resolves documented NVAPI DRS interface IDs via `nvapi_QueryInterface`.
            unsafe {
                let dll_w = to_wide_nul("nvapi64.dll");
                let hmod = LoadLibraryExW(
                    dll_w.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
                if hmod.is_null() {
                    bail!("未能从 System32 加载 nvapi64.dll");
                }
                let lib = SystemLibrary(hmod);

                let qi_sym = GetProcAddress(lib.0, b"nvapi_QueryInterface\0".as_ptr())
                    .ok_or_else(|| anyhow::anyhow!("nvapi64.dll 缺少 nvapi_QueryInterface"))?;
                let qi: unsafe extern "C" fn(u32) -> *mut c_void = std::mem::transmute(qi_sym);
                let req = |id: u32, name: &str| -> Result<*mut c_void> {
                    let p = qi(id);
                    if p.is_null() {
                        bail!("NVAPI 缺少接口 {name}");
                    }
                    Ok(p)
                };

                let init: unsafe extern "C" fn() -> i32 =
                    std::mem::transmute(req(FID_INITIALIZE, "NvAPI_Initialize")?);
                let unload: unsafe extern "C" fn() -> i32 =
                    std::mem::transmute(req(FID_UNLOAD, "NvAPI_Unload")?);

                let rc = init();
                if rc != NVAPI_OK {
                    bail!("NvAPI_Initialize 失败 ({rc})");
                }
                let mut guard = InitGuard {
                    unload,
                    active: true,
                };

                let create_session =
                    std::mem::transmute(req(FID_DRS_CREATE_SESSION, "DRS_CreateSession")?);
                let destroy_session =
                    std::mem::transmute(req(FID_DRS_DESTROY_SESSION, "DRS_DestroySession")?);
                let load_settings =
                    std::mem::transmute(req(FID_DRS_LOAD_SETTINGS, "DRS_LoadSettings")?);
                let save_settings =
                    std::mem::transmute(req(FID_DRS_SAVE_SETTINGS, "DRS_SaveSettings")?);
                let find_profile = std::mem::transmute(req(
                    FID_DRS_FIND_PROFILE_BY_NAME,
                    "DRS_FindProfileByName",
                )?);
                let create_profile =
                    std::mem::transmute(req(FID_DRS_CREATE_PROFILE, "DRS_CreateProfile")?);
                let create_application = std::mem::transmute(req(
                    FID_DRS_CREATE_APPLICATION,
                    "DRS_CreateApplication",
                )?);
                let get_setting =
                    std::mem::transmute(req(FID_DRS_GET_SETTING, "DRS_GetSetting")?);
                let set_setting =
                    std::mem::transmute(req(FID_DRS_SET_SETTING, "DRS_SetSetting")?);
                let delete_profile_setting = {
                    let p = qi(FID_DRS_DELETE_PROFILE_SETTING);
                    if p.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute(p))
                    }
                };
                let get_setting_name = std::mem::transmute(req(
                    FID_DRS_GET_SETTING_NAME,
                    "DRS_GetSettingNameFromId",
                )?);

                guard.active = false;
                Ok(Self {
                    _lib: lib,
                    unload,
                    create_session,
                    destroy_session,
                    load_settings,
                    save_settings,
                    find_profile,
                    create_profile,
                    create_application,
                    get_setting,
                    set_setting,
                    delete_profile_setting,
                    get_setting_name,
                })
            }
        }
    }

    impl Drop for NvApiDrs {
        fn drop(&mut self) {
            // SAFETY: Matches successful `NvAPI_Initialize` in `open`.
            unsafe {
                let _ = (self.unload)();
            }
        }
    }

    fn alloc_zeroed_box<T>() -> Box<T> {
        let layout = Layout::new::<T>();
        // SAFETY: Allocates zero-initialized heap memory matching `T`'s layout without placing
        // large NVAPI structs (~12KB) on the stack; all fields in these `#[repr(C)]` structs allow zero.
        unsafe {
            let ptr = alloc_zeroed(layout);
            if ptr.is_null() {
                handle_alloc_error(layout);
            }
            Box::from_raw(ptr.cast::<T>())
        }
    }

    fn alloc_setting() -> Box<NvDrsSettingV1> {
        let mut s: Box<NvDrsSettingV1> = alloc_zeroed_box();
        s.version = make_nvapi_version(std::mem::size_of::<NvDrsSettingV1>(), 1);
        s
    }

    fn alloc_profile() -> Box<NvDrsProfileV1> {
        let mut p: Box<NvDrsProfileV1> = alloc_zeroed_box();
        p.version = make_nvapi_version(std::mem::size_of::<NvDrsProfileV1>(), 1);
        p
    }

    fn alloc_application() -> Box<NvDrsApplicationV1> {
        let mut a: Box<NvDrsApplicationV1> = alloc_zeroed_box();
        a.version = make_nvapi_version(std::mem::size_of::<NvDrsApplicationV1>(), 1);
        a
    }

    fn reg_read_string_handle(h: HKEY, value_name: &str) -> Option<String> {
        unsafe {
            let val_w = to_wide_nul(value_name);
            let mut val_type: u32 = 0;
            let mut buf = [0u16; 256];
            let mut data_sz: u32 = (buf.len() * std::mem::size_of::<u16>()) as u32;
            let rc = RegQueryValueExW(
                h,
                val_w.as_ptr(),
                std::ptr::null(),
                &mut val_type,
                buf.as_mut_ptr().cast(),
                &mut data_sz,
            );
            if rc != 0 || val_type != REG_SZ {
                return None;
            }
            let len_u16 = (data_sz as usize / 2).min(buf.len());
            let end = buf[..len_u16]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(len_u16);
            Some(String::from_utf16_lossy(&buf[..end]))
        }
    }

    fn is_nvidia_adapter_key(h: HKEY) -> bool {
        let provider = reg_read_string_handle(h, "ProviderName").unwrap_or_default();
        let desc = reg_read_string_handle(h, "DriverDesc").unwrap_or_default();
        provider.to_ascii_uppercase().contains("NVIDIA")
            || desc.to_ascii_uppercase().contains("NVIDIA")
    }

    fn find_vsr_registry_subkey() -> Option<String> {
        unsafe {
            let root_w = to_wide_nul(DISPLAY_CLASS_KEY);
            let mut root_h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, root_w.as_ptr(), 0, KEY_READ, &mut root_h) != 0 {
                return None;
            }
            let val_w = to_wide_nul(VAL_VSR_QUALITY);
            let auto_w = to_wide_nul(VAL_VSR_AUTO);
            let mut found = None;
            for idx in 0..32u32 {
                let mut name_buf = [0u16; 64];
                let mut name_len = name_buf.len() as u32;
                let rc = RegEnumKeyExW(
                    root_h,
                    idx,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                if rc != 0 {
                    break;
                }
                let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if sub_name.len() != 4 || !sub_name.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let full_sub = format!(r"{DISPLAY_CLASS_KEY}\{sub_name}");
                let full_w = to_wide_nul(&full_sub);
                let mut sub_h: HKEY = std::ptr::null_mut();
                if RegOpenKeyExW(HKEY_LOCAL_MACHINE, full_w.as_ptr(), 0, KEY_READ, &mut sub_h) == 0
                {
                    let is_nv = is_nvidia_adapter_key(sub_h);
                    let mut val_type: u32 = 0;
                    let mut data: u32 = 0;
                    let mut data_sz: u32 = std::mem::size_of::<u32>() as u32;
                    let has_q = RegQueryValueExW(
                        sub_h,
                        val_w.as_ptr(),
                        std::ptr::null(),
                        &mut val_type,
                        (&mut data as *mut u32).cast(),
                        &mut data_sz,
                    ) == 0
                        && val_type == REG_DWORD;
                    let mut auto_type: u32 = 0;
                    let mut auto_data: u32 = 0;
                    let mut auto_sz: u32 = std::mem::size_of::<u32>() as u32;
                    let has_auto = RegQueryValueExW(
                        sub_h,
                        auto_w.as_ptr(),
                        std::ptr::null(),
                        &mut auto_type,
                        (&mut auto_data as *mut u32).cast(),
                        &mut auto_sz,
                    ) == 0
                        && auto_type == REG_DWORD;
                    RegCloseKey(sub_h);
                    if is_nv && (has_q || has_auto) {
                        found = Some(full_sub);
                        break;
                    }
                }
            }
            RegCloseKey(root_h);
            found
        }
    }

    fn reg_read_dword(subkey: &str, value_name: &str) -> Option<u32> {
        unsafe {
            let sub_w = to_wide_nul(subkey);
            let val_w = to_wide_nul(value_name);
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_w.as_ptr(), 0, KEY_READ, &mut h) != 0 {
                return None;
            }
            let mut val_type: u32 = 0;
            let mut data: u32 = 0;
            let mut data_sz: u32 = std::mem::size_of::<u32>() as u32;
            let rc = RegQueryValueExW(
                h,
                val_w.as_ptr(),
                std::ptr::null(),
                &mut val_type,
                (&mut data as *mut u32).cast(),
                &mut data_sz,
            );
            RegCloseKey(h);
            if rc == 0 && val_type == REG_DWORD {
                Some(data)
            } else {
                None
            }
        }
    }

    pub fn query_status() -> NvidiaEnhanceStatus {
        let mut st = NvidiaEnhanceStatus::default();

        // 1. Query RTX VSR quality level directly from Windows Registry (read-only, no elevation).
        if let Some(subkey) = find_vsr_registry_subkey() {
            st.vsr_quality = reg_read_dword(&subkey, VAL_VSR_QUALITY).filter(|&v| (1..=4).contains(&v));
            st.vsr_auto = reg_read_dword(&subkey, VAL_VSR_AUTO).unwrap_or(0) != 0;
            st.vsr_reg_subkey = Some(subkey);
        }

        // 2. Query per-application Smooth Motion DRS profile via nvapi64.dll.
        let Ok(api) = NvApiDrs::open() else {
            return st;
        };
        st.nvapi_available = true;
        unsafe {
            let mut name_buf = vec![0u16; NVAPI_UNICODE_STRING_MAX];
            st.smooth_motion_drs_supported =
                (api.get_setting_name)(SETTING_SMOOTH_MOTION, name_buf.as_mut_ptr()) == 0;

            let mut sess: *mut c_void = std::ptr::null_mut();
            if (api.create_session)(&mut sess) != 0 || sess.is_null() {
                return st;
            }
            if (api.load_settings)(sess) == 0 {
                let pname_w = to_wide_nul(PROFILE_NAME);
                let mut prof: *mut c_void = std::ptr::null_mut();
                if (api.find_profile)(sess, pname_w.as_ptr(), &mut prof) == 0 && !prof.is_null() {
                    st.profile_exists = true;
                    let mut setting = alloc_setting();
                    if (api.get_setting)(sess, prof, SETTING_SMOOTH_MOTION, &mut *setting) == 0
                        && setting.setting_type == NVDRS_DWORD_TYPE
                    {
                        st.smooth_motion_enabled = setting.current.u32_value == 1;
                    }
                    let mut vs = alloc_setting();
                    if (api.get_setting)(sess, prof, SETTING_VSYNC_MODE, &mut *vs) == 0
                        && vs.setting_type == NVDRS_DWORD_TYPE
                    {
                        st.fast_sync_enabled = vs.current.u32_value == VSYNC_FAST_SYNC;
                    }
                }
            }
            let _ = (api.destroy_session)(sess);
        }
        st
    }

    pub fn set_smooth_motion(enabled: bool, exe_path: &Path) -> Result<()> {
        let api = NvApiDrs::open()?;
        let exe_name = exe_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("kinolux-player.exe")
            .to_ascii_lowercase();

        unsafe {
            let mut sess: *mut c_void = std::ptr::null_mut();
            let rc = (api.create_session)(&mut sess);
            if rc != 0 || sess.is_null() {
                bail!("DRS_CreateSession 失败 ({rc})");
            }
            let res = (|| -> Result<()> {
                let rc = (api.load_settings)(sess);
                if rc != 0 {
                    bail!("DRS_LoadSettings 失败 ({rc})");
                }

                let pname_w = to_wide_nul(PROFILE_NAME);
                let mut prof: *mut c_void = std::ptr::null_mut();
                if (api.find_profile)(sess, pname_w.as_ptr(), &mut prof) != 0 || prof.is_null() {
                    let mut pinfo = alloc_profile();
                    write_utf16_buf(&mut pinfo.profile_name, PROFILE_NAME);
                    let rc = (api.create_profile)(sess, &mut *pinfo, &mut prof);
                    if rc != 0 || prof.is_null() {
                        bail!("DRS_CreateProfile 失败 ({rc})");
                    }
                }

                // Register executable name inside the dedicated profile.
                let mut app = alloc_application();
                write_utf16_buf(&mut app.app_name, &exe_name);
                write_utf16_buf(&mut app.user_friendly_name, PROFILE_NAME);
                let app_rc = (api.create_application)(sess, prof, &mut *app);
                if app_rc != NVAPI_OK && app_rc != NVAPI_EXECUTABLE_ALREADY_IN_USE {
                    bail!("DRS_CreateApplication 失败 ({app_rc})");
                }

                let get_dword_setting = |id: u32| -> Option<u32> {
                    let mut cur = alloc_setting();
                    if (api.get_setting)(sess, prof, id, &mut *cur) == NVAPI_OK
                        && cur.setting_type == NVDRS_DWORD_TYPE
                    {
                        Some(cur.current.u32_value)
                    } else {
                        None
                    }
                };
                let set_dword_setting = |id: u32, val: u32, label: &str| -> Result<()> {
                    let mut s = alloc_setting();
                    s.setting_id = id;
                    s.setting_type = NVDRS_DWORD_TYPE;
                    s.current.u32_value = val;
                    let rc = (api.set_setting)(sess, prof, &mut *s);
                    if rc != NVAPI_OK {
                        if rc == NVAPI_INVALID_USER_PRIVILEGE {
                            bail!("需要管理员权限才能写入 NVIDIA 驱动配置");
                        } else if rc == NVAPI_SETTING_NOT_FOUND {
                            bail!("当前驱动未暴露 {label} DRS ID (0x{id:08X})");
                        } else {
                            bail!("设置 {label} 失败 ({rc})");
                        }
                    }
                    Ok(())
                };
                let restore_or_delete = |id: u32, prev: Option<u32>, fallback: u32, label: &str| -> Result<()> {
                    if let Some(v) = prev {
                        set_dword_setting(id, v, label)
                    } else if let Some(del) = api.delete_profile_setting {
                        let rc = del(sess, prof, id);
                        if rc != NVAPI_OK && rc != NVAPI_SETTING_NOT_FOUND {
                            bail!("清除 {label} 失败 ({rc})");
                        }
                        Ok(())
                    } else {
                        set_dword_setting(id, fallback, label)
                    }
                };

                if enabled {
                    // Snapshot prior values once before overwriting so disable restores symmetrically.
                    if let Ok(mut saved) = prev_drs_state().lock() {
                        if saved.is_none() {
                            *saved = Some(SavedDrsState {
                                smooth_motion_apis: get_dword_setting(SETTING_SMOOTH_MOTION_APIS),
                                vsync_mode: get_dword_setting(SETTING_VSYNC_MODE),
                            });
                        }
                    }
                    set_dword_setting(SETTING_SMOOTH_MOTION, 1, "Smooth Motion")?;
                    set_dword_setting(
                        SETTING_SMOOTH_MOTION_APIS,
                        SMOOTH_MOTION_ALL_APIS,
                        "Smooth Motion APIs",
                    )?;
                    set_dword_setting(SETTING_VSYNC_MODE, VSYNC_FAST_SYNC, "VSync Mode")?;
                } else {
                    let saved = prev_drs_state().lock().ok().and_then(|mut g| g.take());
                    set_dword_setting(SETTING_SMOOTH_MOTION, 0, "Smooth Motion")?;
                    restore_or_delete(
                        SETTING_SMOOTH_MOTION_APIS,
                        saved.and_then(|s| s.smooth_motion_apis),
                        0,
                        "Smooth Motion APIs",
                    )?;
                    restore_or_delete(
                        SETTING_VSYNC_MODE,
                        saved.and_then(|s| s.vsync_mode),
                        VSYNC_MODE_PASSIVE,
                        "VSync Mode",
                    )?;
                }

                let rc = (api.save_settings)(sess);
                if rc != NVAPI_OK {
                    bail!("DRS_SaveSettings 失败 ({rc})");
                }
                Ok(())
            })();
            let _ = (api.destroy_session)(sess);
            res
        }
    }

    fn run_elevated_reg(args: &str) -> Result<()> {
        let verb = to_wide_nul("runas");
        let file = to_wide_nul("reg.exe");
        let params = to_wide_nul(args);
        // SAFETY: Invokes `reg.exe` directly via UAC (without `cmd.exe`), waits for exit, and
        // always closes `hProcess` when non-null.
        unsafe {
            let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
            sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            sei.fMask = SEE_MASK_NOCLOSEPROCESS;
            sei.lpVerb = verb.as_ptr();
            sei.lpFile = file.as_ptr();
            sei.lpParameters = params.as_ptr();
            sei.nShow = SW_HIDE;
            if ShellExecuteExW(&mut sei) == 0 {
                bail!("已取消管理员授权或无法启动 reg.exe");
            }
            if sei.hProcess.is_null() {
                bail!("未能获取 reg.exe 进程句柄");
            }
            let wait_rc = WaitForSingleObject(sei.hProcess, ELEVATED_REG_TIMEOUT_MS);
            let mut exit_code: u32 = u32::MAX;
            let got_code = GetExitCodeProcess(sei.hProcess, &mut exit_code);
            let _ = CloseHandle(sei.hProcess);
            if wait_rc != WAIT_OBJECT_0 {
                bail!("等待提权 reg.exe 超时或失败 ({wait_rc})");
            }
            if got_code == 0 || exit_code != 0 {
                bail!("reg.exe 写入失败 (exit={exit_code})");
            }
            Ok(())
        }
    }

    /// Sets global NVIDIA RTX Video Super Resolution quality (`Some(1..=4)` for manual tier,
    /// or `None` for Auto). Attempts direct HKLM write first; if access is denied, requests
    /// a standard Windows UAC elevation prompt for `reg.exe` directly and waits for its exit code.
    /// Returns `Ok(true)` once written and verified.
    pub fn set_vsr_quality(level: Option<u32>) -> Result<bool> {
        let subkey = find_vsr_registry_subkey()
            .ok_or_else(|| anyhow::anyhow!("未找到 NVIDIA RTX 视频超分驱动注册表项"))?;
        let auto_val: u32 = if level.is_none() { 1 } else { 0 };
        let qual_val: Option<u32> = level.map(|v| v.clamp(1, 4));
        let cur_auto = reg_read_dword(&subkey, VAL_VSR_AUTO);
        let cur_qual = reg_read_dword(&subkey, VAL_VSR_QUALITY);

        // Attempt direct write when already running elevated.
        unsafe {
            let sub_w = to_wide_nul(&subkey);
            let mut h: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_w.as_ptr(), 0, KEY_SET_VALUE, &mut h) == 0 {
                let auto_w = to_wide_nul(VAL_VSR_AUTO);
                let mut ok = RegSetValueExW(
                    h,
                    auto_w.as_ptr(),
                    0,
                    REG_DWORD,
                    (&auto_val as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                ) == 0;
                if ok {
                    let q_w = to_wide_nul(VAL_VSR_QUALITY);
                    match qual_val {
                        Some(q) => {
                            ok = RegSetValueExW(
                                h,
                                q_w.as_ptr(),
                                0,
                                REG_DWORD,
                                (&q as *const u32).cast(),
                                std::mem::size_of::<u32>() as u32,
                            ) == 0;
                        }
                        None => {
                            let del_rc = RegDeleteValueW(h, q_w.as_ptr());
                            ok = del_rc == 0 || del_rc == ERROR_FILE_NOT_FOUND;
                        }
                    }
                }
                RegCloseKey(h);
                if ok {
                    return Ok(true);
                }
            }
        }

        // Standard Windows UAC prompt invoking `reg.exe` directly (no `cmd.exe` shell).
        let full_key = format!(r"HKLM\{subkey}");
        if cur_auto != Some(auto_val) {
            run_elevated_reg(&format!(
                "add \"{full_key}\" /v {VAL_VSR_AUTO} /t REG_DWORD /d {auto_val} /f"
            ))?;
        }
        match qual_val {
            Some(q) => {
                if cur_qual != Some(q) {
                    run_elevated_reg(&format!(
                        "add \"{full_key}\" /v {VAL_VSR_QUALITY} /t REG_DWORD /d {q} /f"
                    ))?;
                }
            }
            None => {
                if cur_qual.is_some() {
                    run_elevated_reg(&format!(
                        "delete \"{full_key}\" /v {VAL_VSR_QUALITY} /f"
                    ))?;
                }
            }
        }
        Ok(true)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::NvidiaEnhanceStatus;
    use anyhow::{bail, Result};
    use std::path::Path;

    pub fn query_status() -> NvidiaEnhanceStatus {
        NvidiaEnhanceStatus::default()
    }
    pub fn set_smooth_motion(_enabled: bool, _exe_path: &Path) -> Result<()> {
        bail!("仅支持 Windows NVIDIA 显卡")
    }
    pub fn set_vsr_quality(_level: Option<u32>) -> Result<bool> {
        bail!("仅支持 Windows NVIDIA 显卡")
    }
}

pub use imp::{query_status, set_smooth_motion, set_vsr_quality};
