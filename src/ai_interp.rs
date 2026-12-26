//! NVIDIA GPU, display refresh rate, and local NVIDIA App / Optical Flow capability probing.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const NVIDIA_SMI_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct GpuInfo {
    pub nvidia_present: bool,
    pub name: String,
    pub driver_version: String,
    pub vram_mb: u32,
    pub display_hz: u32,
    pub nvidia_app_path: Option<PathBuf>,
    pub has_nvof: bool,
}

fn hidden_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.stdin(Stdio::null());
    cmd.stderr(Stdio::null());
    cmd
}

fn run_cmd_with_timeout(mut cmd: Command, timeout: Duration) -> Option<String> {
    cmd.stdout(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut buf = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut buf);
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn is_na_field(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || t.eq_ignore_ascii_case("[N/A]")
        || t.eq_ignore_ascii_case("[Not Supported]")
        || t.eq_ignore_ascii_case("N/A")
}

/// Parses `nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv,noheader,nounits`.
/// Prefers the first row identifying an NVIDIA GPU and tolerates `[N/A]` fields.
pub(crate) fn parse_nvidia_smi_csv(stdout: &str) -> Option<(String, String, u32)> {
    let mut fallback: Option<(String, String, u32)> = None;
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if parts.len() < 3 || is_na_field(parts[0]) {
            continue;
        }
        let name = parts[0].to_string();
        let driver = if is_na_field(parts[1]) {
            String::new()
        } else {
            parts[1].to_string()
        };
        let vram_mb = if is_na_field(parts[2]) {
            0
        } else {
            parts[2].parse::<u32>().unwrap_or(0)
        };
        if name.to_ascii_uppercase().contains("NVIDIA") {
            return Some((name, driver, vram_mb));
        }
        if fallback.is_none() {
            fallback = Some((name, driver, vram_mb));
        }
    }
    fallback
}

/// Probes the local Windows machine for NVIDIA GPU, refresh rate, NVIDIA App, and Optical Flow DLL.
pub fn probe_capabilities() -> GpuInfo {
    let mut info = GpuInfo {
        display_hz: query_primary_refresh_rate(),
        ..Default::default()
    };

    let prog_files = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let sys_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let smi_candidates = [
        sys_root.join("System32").join("nvidia-smi.exe"),
        prog_files
            .join("NVIDIA Corporation")
            .join("NVSMI")
            .join("nvidia-smi.exe"),
        PathBuf::from("nvidia-smi"),
    ];
    for smi in smi_candidates {
        let mut cmd = hidden_cmd(&smi);
        cmd.args([
            "--query-gpu=name,driver_version,memory.total",
            "--format=csv,noheader,nounits",
        ]);
        if let Some(stdout) = run_cmd_with_timeout(cmd, NVIDIA_SMI_TIMEOUT) {
            if let Some((name, driver_version, vram_mb)) = parse_nvidia_smi_csv(&stdout) {
                info.nvidia_present = true;
                info.name = name;
                info.driver_version = driver_version;
                info.vram_mb = vram_mb;
                break;
            }
        }
    }

    let nvapp = prog_files
        .join("NVIDIA Corporation")
        .join("NVIDIA App")
        .join("CEF")
        .join("NVIDIA App.exe");
    if nvapp.exists() {
        info.nvidia_app_path = Some(nvapp);
    }
    info.has_nvof = sys_root.join("System32").join("nvofapi64.dll").exists();

    info
}

#[cfg(windows)]
pub fn query_monitor_refresh_rate(hwnd: isize) -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplaySettingsExW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
        ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    };
    if hwnd == 0 {
        return query_primary_refresh_rate();
    }
    // SAFETY: `cbSize` and `dmSize` are initialized; `szDevice` is NUL-terminated by `GetMonitorInfoW`.
    unsafe {
        let mon = MonitorFromWindow(hwnd as _, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return query_primary_refresh_rate();
        }
        let mut mi: MONITORINFOEXW = std::mem::zeroed();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(mon, (&mut mi as *mut MONITORINFOEXW).cast()) == 0 {
            return query_primary_refresh_rate();
        }
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let ok = EnumDisplaySettingsExW(mi.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm, 0);
        if ok != 0 && dm.dmDisplayFrequency >= 24 {
            dm.dmDisplayFrequency
        } else {
            query_primary_refresh_rate()
        }
    }
}

#[cfg(not(windows))]
pub fn query_monitor_refresh_rate(_hwnd: isize) -> u32 {
    60
}

#[cfg(windows)]
fn query_primary_refresh_rate() -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
    };
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    // SAFETY: Passing null queries the primary display device; `dmSize` is initialized.
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm) };
    if ok != 0 && dm.dmDisplayFrequency >= 24 {
        dm.dmDisplayFrequency
    } else {
        60
    }
}

#[cfg(not(windows))]
fn query_primary_refresh_rate() -> u32 {
    60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_nvidia_smi_prefers_nvidia_and_handles_na() {
        let multi = "Intel(R) UHD Graphics 770, 31.0.101, [N/A]\nNVIDIA GeForce RTX 4080, 566.36, 16376\n";
        assert_eq!(
            parse_nvidia_smi_csv(multi),
            Some(("NVIDIA GeForce RTX 4080".to_string(), "566.36".to_string(), 16376))
        );

        let na = "\nNVIDIA GeForce RTX 3060, [N/A], [Not Supported]\n";
        assert_eq!(
            parse_nvidia_smi_csv(na),
            Some(("NVIDIA GeForce RTX 3060".to_string(), String::new(), 0))
        );

        assert_eq!(parse_nvidia_smi_csv(""), None);
        assert_eq!(parse_nvidia_smi_csv("bad line only"), None);
    }
}
