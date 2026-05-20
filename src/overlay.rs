use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FrameRect, GetDC, InvalidateRect,
    ReleaseDC, SelectObject, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, PAINTSTRUCT, PS_SOLID, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, LoadCursorW, PostMessageW, RegisterClassExW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, CREATESTRUCTW,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_CROSS, MSG, SW_SHOW, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_NULL, WM_PAINT,
    WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::capture::CapturedBitmap;
use crate::util::{lparam_to_point, pcw, wide};

struct OverlayState {
    captured: CapturedBitmap,
    bg_dc: HDC,
    bg_bmp: HBITMAP,
    selecting: bool,
    sel_start: POINT,
    sel_end: POINT,
    done: bool,
    /// Result in client coordinates (== window-local); translate to virtual-desktop on return.
    result_local: Option<RECT>,
}

fn norm_rect(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}

unsafe fn ensure_bg(state: &mut OverlayState) {
    if !state.bg_dc.is_invalid() {
        return;
    }
    let screen = GetDC(HWND(null_mut()));
    let mdc = CreateCompatibleDC(screen);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: state.captured.width,
            biHeight: -state.captured.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0)
        .unwrap_or(HBITMAP(null_mut()));
    if !bmp.is_invalid() && !bits.is_null() {
        std::ptr::copy_nonoverlapping(state.captured.bgra.as_ptr(), bits as *mut u8, state.captured.bgra.len());
        SelectObject(mdc, bmp);
    }
    ReleaseDC(HWND(null_mut()), screen);
    state.bg_dc = mdc;
    state.bg_bmp = bmp;
}

unsafe fn paint(hwnd: HWND, state: &mut OverlayState) {
    ensure_bg(state);
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;

    let back_dc = CreateCompatibleDC(hdc);
    // back buffer bitmap
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bb = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0)
        .unwrap_or(HBITMAP(null_mut()));
    let old_back = SelectObject(back_dc, bb);

    // captured background
    let _ = BitBlt(back_dc, 0, 0, w, h, state.bg_dc, 0, 0, SRCCOPY);

    // dim layer (1x1 black DIB)
    let dim_dc = CreateCompatibleDC(hdc);
    let dim_bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 1,
            biHeight: -1,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut dim_bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let dim_bmp = CreateDIBSection(hdc, &dim_bi, DIB_RGB_COLORS, &mut dim_bits, None, 0)
        .unwrap_or(HBITMAP(null_mut()));
    if !dim_bits.is_null() {
        *(dim_bits as *mut u32) = 0x00000000; // BGRA black
    }
    let old_dim = SelectObject(dim_dc, dim_bmp);

    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 140,
        AlphaFormat: 0,
    };

    let sel = norm_rect(state.sel_start, state.sel_end);
    let has_sel = state.selecting
        && (sel.right - sel.left) > 0
        && (sel.bottom - sel.top) > 0;

    if has_sel {
        // 4 outside regions
        let regions: [(i32, i32, i32, i32); 4] = [
            (0, 0, w, sel.top),
            (0, sel.top, sel.left, sel.bottom - sel.top),
            (sel.right, sel.top, w - sel.right, sel.bottom - sel.top),
            (0, sel.bottom, w, h - sel.bottom),
        ];
        for (x, y, rw, rh) in regions {
            if rw > 0 && rh > 0 {
                let _ = AlphaBlend(back_dc, x, y, rw, rh, dim_dc, 0, 0, 1, 1, blend);
            }
        }
        // border
        let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00FF_A050));
        let old_pen = SelectObject(back_dc, pen);
        let brush = CreateSolidBrush(COLORREF(0x00FF_A050));
        let br = RECT {
            left: sel.left - 1,
            top: sel.top - 1,
            right: sel.right + 1,
            bottom: sel.bottom + 1,
        };
        let _ = FrameRect(back_dc, &br, brush);
        SelectObject(back_dc, old_pen);
        let _ = DeleteObject(pen);
        let _ = DeleteObject(brush);
    } else {
        let _ = AlphaBlend(back_dc, 0, 0, w, h, dim_dc, 0, 0, 1, 1, blend);
    }

    let _ = BitBlt(hdc, 0, 0, w, h, back_dc, 0, 0, SRCCOPY);

    SelectObject(dim_dc, old_dim);
    let _ = DeleteObject(dim_bmp);
    let _ = DeleteDC(dim_dc);
    SelectObject(back_dc, old_back);
    let _ = DeleteObject(bb);
    let _ = DeleteDC(back_dc);

    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lp.0 as *const CREATESTRUCTW;
        let p = (*cs).lpCreateParams as isize;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, p);
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state = &mut *state_ptr;

    match msg {
        WM_PAINT => {
            paint(hwnd, state);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            let cur = LoadCursorW(HINSTANCE(null_mut()), IDC_CROSS).unwrap_or_default();
            SetCursor(cur);
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let p = lparam_to_point(lp);
            state.selecting = true;
            state.sel_start = p;
            state.sel_end = p;
            let _ = SetCapture(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE if state.selecting => {
            state.sel_end = lparam_to_point(lp);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP if state.selecting => {
            state.sel_end = lparam_to_point(lp);
            let _ = ReleaseCapture();
            let r = norm_rect(state.sel_start, state.sel_end);
            if (r.right - r.left) >= 2 && (r.bottom - r.top) >= 2 {
                state.result_local = Some(r);
            }
            state.selecting = false;
            state.done = true;
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            state.done = true;
            let _ = ReleaseCapture();
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            state.done = true;
            let _ = ReleaseCapture();
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !state.bg_dc.is_invalid() {
                let _ = DeleteDC(state.bg_dc);
            }
            if !state.bg_bmp.is_invalid() {
                let _ = DeleteObject(state.bg_bmp);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub struct SelectorResult {
    pub bitmap: CapturedBitmap,
    pub screen_x: i32,
    pub screen_y: i32,
}

pub fn run_selector(captured: CapturedBitmap, virt_x: i32, virt_y: i32) -> Option<SelectorResult> {
    unsafe {
        let hinst_h = GetModuleHandleW(None).ok()?;
        let hinst = HINSTANCE(hinst_h.0);
        let class_buf = wide("SnipOverlayClass");
        let title_buf = wide("Snip Overlay");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: pcw(&class_buf),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc); // ignore "already registered" error

        let virt_w = captured.width;
        let virt_h = captured.height;

        let mut state = Box::new(OverlayState {
            captured,
            bg_dc: HDC(null_mut()),
            bg_bmp: HBITMAP(null_mut()),
            selecting: false,
            sel_start: POINT { x: 0, y: 0 },
            sel_end: POINT { x: 0, y: 0 },
            done: false,
            result_local: None,
        });
        let state_ptr: *mut OverlayState = &mut *state;

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            pcw(&class_buf),
            pcw(&title_buf),
            WS_POPUP,
            virt_x,
            virt_y,
            virt_w,
            virt_h,
            HWND(null_mut()),
            None,
            hinst,
            Some(state_ptr as *const _),
        )
        .ok()?;

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);

        let mut msg = MSG::default();
        loop {
            if state.done {
                break;
            }
            let r = GetMessageW(&mut msg, HWND(null_mut()), 0, 0);
            if !r.as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let local = state.result_local;
        let _ = DestroyWindow(hwnd);

        local.and_then(|r| {
            let w = r.right - r.left;
            let h = r.bottom - r.top;
            let cropped = crate::capture::crop_at(&state.captured, r.left, r.top, w, h)?;
            Some(SelectorResult {
                bitmap: cropped,
                screen_x: r.left + virt_x,
                screen_y: r.top + virt_y,
            })
        })
    }
}
