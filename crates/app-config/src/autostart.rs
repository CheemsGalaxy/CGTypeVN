use core::ptr;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

use crate::to_wide_null;

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_VALUE_NAME: &str = "CGTypeVN";
const TASK_NAME: &str = "CGTypeVN_AutoStart";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn acquire(mutex_name: &str) -> Option<Self> {
        let wide_name = to_wide_null(mutex_name);
        let handle = unsafe { CreateMutexW(ptr::null(), 0, wide_name.as_ptr()) };
        if handle.is_null() {
            return None;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }

    // chờ tiến trình cũ nhả mutex trong thời gian ngắn khi khởi động lại sau nâng/hạ quyền
    pub fn acquire_with_retry(mutex_name: &str, max_attempts: u32, delay_ms: u64) -> Option<Self> {
        for attempt in 0..max_attempts {
            if let Some(guard) = Self::acquire(mutex_name) {
                return Some(guard);
            }
            if attempt + 1 < max_attempts {
                thread::sleep(Duration::from_millis(delay_ms));
            }
        }
        None
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
            self.handle = ptr::null_mut();
        }
    }
}

pub fn is_auto_start_enabled() -> bool {
    is_registry_autostart_enabled() || is_scheduled_task_enabled()
}

pub fn is_registry_autostart_enabled() -> bool {
    let subkey = to_wide_null(RUN_KEY_PATH);
    let value_name = to_wide_null(APP_VALUE_NAME);
    let mut hkey: HKEY = ptr::null_mut();

    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if status != 0 {
        return false;
    }

    let exists = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    } == 0;
    unsafe { RegCloseKey(hkey) };
    exists
}

fn is_scheduled_task_enabled() -> bool {
    Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

// registry hkcu run chặn ứng dụng yêu cầu quyền admin khi boot nên chuyển sang task scheduler rl highest
pub fn set_auto_start(
    enabled: bool,
    as_admin: bool,
    target_exe: Option<&Path>,
) -> Result<(), String> {
    if !enabled {
        let _ = delete_registry_autostart();
        let _ = delete_scheduled_task();
        return Ok(());
    }

    let owned_exe = match target_exe {
        Some(path) => path.to_path_buf(),
        None => std::env::current_exe()
            .map_err(|err| format!("không lấy được đường dẫn file thực thi: {err}"))?,
    };

    if as_admin {
        let _ = delete_registry_autostart();
        create_scheduled_task(&owned_exe)
    } else {
        let _ = delete_scheduled_task();
        set_registry_autostart(&owned_exe)
    }
}

fn set_registry_autostart(exe: &Path) -> Result<(), String> {
    let subkey = to_wide_null(RUN_KEY_PATH);
    let value_name = to_wide_null(APP_VALUE_NAME);
    let mut hkey: HKEY = ptr::null_mut();

    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if status != 0 {
        return Err(format!("không mở được registry run key: {status}"));
    }

    let quoted = format!("\"{}\"", exe.display());
    let wide_val = to_wide_null(&quoted);
    let status = unsafe {
        RegSetValueExW(
            hkey,
            value_name.as_ptr(),
            0,
            REG_SZ,
            wide_val.as_ptr() as *const u8,
            (wide_val.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if status == 0 {
        Ok(())
    } else {
        Err(format!(
            "không ghi được giá trị khởi động cùng windows: {status}"
        ))
    }
}

fn delete_registry_autostart() -> Result<(), String> {
    let subkey = to_wide_null(RUN_KEY_PATH);
    let value_name = to_wide_null(APP_VALUE_NAME);
    let mut hkey: HKEY = ptr::null_mut();

    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if status != 0 {
        return Ok(());
    }
    unsafe {
        RegDeleteValueW(hkey, value_name.as_ptr());
        RegCloseKey(hkey);
    }
    Ok(())
}

fn create_scheduled_task(exe: &Path) -> Result<(), String> {
    let tr = format!("\"{}\"", exe.display());
    let out = Command::new("schtasks")
        .args([
            "/Create", "/TN", TASK_NAME, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("không gọi được schtasks: {err}"))?;

    if out.status.success() {
        Ok(())
    } else {
        Err("không tạo được scheduled task quyền cao nhất".to_string())
    }
}

fn delete_scheduled_task() -> Result<(), String> {
    let _ = Command::new("schtasks")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok(())
}
