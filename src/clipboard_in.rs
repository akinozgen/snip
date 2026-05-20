use std::ptr::null_mut;

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, GetDC, GetDIBits, GetObjectW, ReleaseDC, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Ole::{CF_BITMAP, CF_HDROP};

use crate::capture::CapturedBitmap;

pub fn clipboard_has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() }
}

pub fn read_clipboard_image() -> Option<CapturedBitmap> {
    unsafe {
        if IsClipboardFormatAvailable(CF_BITMAP.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(HWND(null_mut())).is_err() {
            return None;
        }
        let result = (|| -> Option<CapturedBitmap> {
            let handle: HANDLE = GetClipboardData(CF_BITMAP.0 as u32).ok()?;
            if handle.0.is_null() {
                return None;
            }
            let hbmp = HBITMAP(handle.0);
            hbitmap_to_captured(hbmp)
        })();
        let _ = CloseClipboard();
        result
    }
}

unsafe fn hbitmap_to_captured(hbmp: HBITMAP) -> Option<CapturedBitmap> {
    let mut bm = BITMAP::default();
    if GetObjectW(
        hbmp,
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut _),
    ) == 0
    {
        return None;
    }
    let w = bm.bmWidth;
    let h = bm.bmHeight;
    if w <= 0 || h <= 0 {
        return None;
    }

    let screen = GetDC(HWND(null_mut()));
    let mdc = CreateCompatibleDC(screen);
    let old = SelectObject(mdc, hbmp);

    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // request top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
    let rows = GetDIBits(
        mdc,
        hbmp,
        0,
        h as u32,
        Some(bgra.as_mut_ptr() as *mut _),
        &mut bi,
        DIB_RGB_COLORS,
    );

    SelectObject(mdc, old);
    let _ = DeleteDC(mdc);
    ReleaseDC(HWND(null_mut()), screen);

    if rows == 0 {
        None
    } else {
        Some(CapturedBitmap { width: w, height: h, bgra })
    }
}
