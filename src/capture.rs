use std::ptr::null_mut;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

pub struct CapturedBitmap {
    pub width: i32,
    pub height: i32,
    /// Top-down 32-bit BGRA pixels, tightly packed.
    pub bgra: Vec<u8>,
}

#[derive(Copy, Clone)]
pub struct VirtRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub fn virtual_desktop_bounds() -> VirtRect {
    unsafe {
        VirtRect {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

pub fn capture_region(x: i32, y: i32, w: i32, h: i32) -> Option<CapturedBitmap> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = HWND(null_mut());
        let sdc = GetDC(screen);
        if sdc.is_invalid() {
            return None;
        }
        let mdc = CreateCompatibleDC(sdc);
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp);

        let ok = BitBlt(mdc, 0, 0, w, h, sdc, x, y, SRCCOPY).is_ok();

        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        let rows = if ok {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            GetDIBits(
                mdc,
                bmp,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        SelectObject(mdc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mdc);
        ReleaseDC(screen, sdc);

        if rows == 0 {
            None
        } else {
            Some(CapturedBitmap {
                width: w,
                height: h,
                bgra,
            })
        }
    }
}

/// Crop `src` to a sub-rectangle in `src`'s own pixel coordinates.
pub fn crop_at(src: &CapturedBitmap, x: i32, y: i32, w: i32, h: i32) -> Option<CapturedBitmap> {
    if w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > src.width || y + h > src.height {
        return None;
    }
    let stride_src = (src.width as usize) * 4;
    let stride_out = (w as usize) * 4;
    let mut out = vec![0u8; stride_out * (h as usize)];
    for row in 0..h as usize {
        let row_src = (y as usize + row) * stride_src + (x as usize) * 4;
        out[row * stride_out..(row + 1) * stride_out]
            .copy_from_slice(&src.bgra[row_src..row_src + stride_out]);
    }
    Some(CapturedBitmap { width: w, height: h, bgra: out })
}
