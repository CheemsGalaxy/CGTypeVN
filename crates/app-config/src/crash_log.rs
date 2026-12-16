use core::mem::zeroed;
use std::backtrace::Backtrace;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub fn crash_log_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join("crash.log"))
}

// chỉ cấp phát khi thực sự xảy ra panic để không tốn ram nền trong lúc chạy bình thường
pub fn install_crash_hook(app_name: &'static str) {
    std::panic::set_hook(Box::new(move |info| {
        let Some(path) = crash_log_path() else {
            return;
        };
        let mut st: SYSTEMTIME = unsafe { zeroed() };
        unsafe { GetLocalTime(&mut st) };

        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            *s
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.as_str()
        } else {
            "unknown panic payload"
        };

        let location = match info.location() {
            Some(loc) => format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
            None => "unknown location".to_string(),
        };

        let backtrace = Backtrace::force_capture();
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(
                file,
                "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}] [{app_name}] PANIC at {location}: {payload}\n{backtrace}\n---",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
            );
        }
    }));
}
