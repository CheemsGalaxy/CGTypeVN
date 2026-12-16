use core::ptr;
use std::fs;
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

pub fn ensure_autostart_silent(as_admin: bool, target_exe: Option<&Path>) {
    if !is_auto_start_enabled() {
        return;
    }
    let expected_exe = match target_exe {
        Some(path) => path.to_path_buf(),
        None => match std::env::current_exe() {
            Ok(exe) => exe,
            Err(_) => return,
        },
    };
    let exe_str = expected_exe.display().to_string();

    let needs_update = if as_admin {
        let legacy_reg = is_registry_autostart_enabled();
        let xml = read_scheduled_task_xml().unwrap_or_default();
        legacy_reg
            || !xml.contains("<Arguments>--silent</Arguments>")
            || !xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>")
            || xml.contains("<StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>")
            || !xml.contains(&exe_str)
    } else {
        let expected_cmd = format!("\"{exe_str}\" --silent");
        is_scheduled_task_enabled()
            || read_registry_autostart_value().as_deref() != Some(&expected_cmd)
    };

    if needs_update {
        let _ = set_auto_start(true, as_admin, Some(&expected_exe));
    }
}

pub fn is_registry_autostart_enabled() -> bool {
    read_registry_autostart_value().is_some()
}

fn read_registry_autostart_value() -> Option<String> {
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
        return None;
    }

    let mut byte_len = 0u32;
    let query_len = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut byte_len,
        )
    };
    if query_len != 0 || byte_len == 0 || byte_len > 4096 {
        unsafe { RegCloseKey(hkey) };
        return (query_len == 0).then(String::new);
    }

    let unit_count = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; unit_count];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if status != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn read_scheduled_task_xml() -> Option<String> {
    let out = Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = &out.stdout;
    // schtasks có thể xuất utf-16le hoặc acp tùy thiết lập console
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let (pairs, _) = raw[2..].as_chunks::<2>();
        let units: Vec<u16> = pairs
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    Some(String::from_utf8_lossy(raw).into_owned())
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

    let quoted = format!("\"{}\" --silent", exe.display());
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

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn build_scheduled_task_xml(exe: &Path) -> String {
    let cmd = xml_escape(&exe.display().to_string());
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n",
            "<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n",
            "  <Principals>\r\n",
            "    <Principal id=\"Author\">\r\n",
            "      <LogonType>InteractiveToken</LogonType>\r\n",
            "      <RunLevel>HighestAvailable</RunLevel>\r\n",
            "    </Principal>\r\n",
            "  </Principals>\r\n",
            "  <Settings>\r\n",
            "    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n",
            "    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n",
            "    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n",
            "    <AllowHardTerminate>false</AllowHardTerminate>\r\n",
            "    <StartWhenAvailable>true</StartWhenAvailable>\r\n",
            "    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n",
            "    <Enabled>true</Enabled>\r\n",
            "  </Settings>\r\n",
            "  <Triggers>\r\n",
            "    <LogonTrigger>\r\n",
            "      <Enabled>true</Enabled>\r\n",
            "    </LogonTrigger>\r\n",
            "  </Triggers>\r\n",
            "  <Actions Context=\"Author\">\r\n",
            "    <Exec>\r\n",
            "      <Command>\"{}\"</Command>\r\n",
            "      <Arguments>--silent</Arguments>\r\n",
            "    </Exec>\r\n",
            "  </Actions>\r\n",
            "</Task>\r\n"
        ),
        cmd
    )
}

fn create_scheduled_task(exe: &Path) -> Result<(), String> {
    let xml = build_scheduled_task_xml(exe);
    let mut utf16 = Vec::with_capacity(xml.len() + 2);
    utf16.push(0xFEFFu16);
    utf16.extend(xml.encode_utf16());
    let bytes: Vec<u8> = utf16.iter().flat_map(|u| u.to_le_bytes()).collect();

    let xml_path = std::env::temp_dir().join(format!("cgtypevn-task-{}.xml", std::process::id()));
    fs::write(&xml_path, &bytes)
        .map_err(|err| format!("không ghi được file xml task scheduler: {err}"))?;

    let xml_arg = xml_path.display().to_string();
    let out = Command::new("schtasks")
        .args(["/Create", "/TN", TASK_NAME, "/XML", &xml_arg, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&xml_path);

    let out = out.map_err(|err| format!("không gọi được schtasks: {err}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!("không tạo được scheduled task: {}", stderr.trim()))
    }
}

fn delete_scheduled_task() -> Result<(), String> {
    let _ = Command::new("schtasks")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn scheduled_task_xml_uses_silent_flag_and_no_timeout() {
        let path = PathBuf::from("C:\\Apps\\CG & Type\\cgtypevn.exe");
        let xml = build_scheduled_task_xml(&path);
        assert!(xml.contains("<Arguments>--silent</Arguments>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("C:\\Apps\\CG &amp; Type\\cgtypevn.exe"));
    }
}
