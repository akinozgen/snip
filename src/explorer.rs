use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoInitializeEx,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellWindows, IWebBrowser2, SHGetKnownFolderPath, ShellWindows,
    KF_FLAG_DEFAULT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

pub fn init_com_apartment() {
    unsafe {
        // OK if it returns "already initialized" — that's fine.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

pub fn desktop_path() -> Option<PathBuf> {
    unsafe {
        let pwstr = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let p = pwstr.0;
        let mut len = 0;
        while *p.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(p, len);
        let s = OsString::from_wide(slice);
        let pb = PathBuf::from(s);
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(pb)
    }
}

fn classname(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// Returns the path of the foreground Explorer window, or the Desktop path
/// if the foreground is the Desktop. None otherwise.
pub fn foreground_target_folder() -> Option<PathBuf> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let cls = classname(hwnd);
        match cls.as_str() {
            "Progman" | "WorkerW" => return desktop_path(),
            "CabinetWClass" | "ExploreWClass" => {}
            _ => return None,
        }

        let psw: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
        let count = psw.Count().ok()?;
        let target_hwnd_addr = hwnd.0 as isize;

        for i in 0..count {
            let dispatch = match psw.Item(&VARIANT::from(i)) {
                Ok(d) => d,
                Err(_) => continue,
            };
            let wb: IWebBrowser2 = match dispatch.cast() {
                Ok(w) => w,
                Err(_) => continue,
            };
            let handle = match wb.HWND() {
                Ok(h) => h,
                Err(_) => continue,
            };
            if handle.0 != target_hwnd_addr {
                continue;
            }
            let url_bstr = wb.LocationURL().ok()?;
            let url = url_bstr.to_string();
            return url_to_path(&url);
        }
        None
    }
}

fn url_to_path(url: &str) -> Option<PathBuf> {
    let stripped = url.strip_prefix("file:///")?;
    let bytes = stripped.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                decoded.push(b);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8(decoded).ok()?;
    Some(PathBuf::from(s.replace('/', "\\")))
}
