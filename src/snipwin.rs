use std::ptr::null_mut;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GetDC,
    GetTextExtentPoint32W, InvalidateRect, ReleaseDC, ScreenToClient, SelectObject, SetBkMode,
    SetStretchBltMode, SetTextColor, StretchBlt, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HALFTONE,
    HBITMAP, HDC, HFONT, LOGFONTW, OUT_TT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, LoadCursorW,
    RegisterClassExW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu,
    CREATESTRUCTW, CS_DBLCLKS, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GWL_EXSTYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_SIZEALL, MF_CHECKED, MF_SEPARATOR, MF_STRING, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNA, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_TOPALIGN, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SIZE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::capture::CapturedBitmap;
use crate::save::{copy_to_clipboard, pick_save_path, save_to, snip_dir, timestamp_filename};
use crate::util::{alt_down, lparam_to_point, pcw, wide};

const ID_SAVE: usize = 101;
const ID_COPY: usize = 102;
const ID_FIT: usize = 104;
const ID_TOPMOST: usize = 105;
const ID_CLOSE: usize = 103;
const TOOLBAR_H: i32 = 32;
const TOOLBAR_RIGHT_PAD: i32 = 4;
const BTN_PAD_H: i32 = 10; // horizontal padding inside each button
const ICON_ZONE_W: i32 = 18; // width of icon column inside a button
const ICON_TEXT_GAP: i32 = 6;
const ICON_PT: i32 = 14;
const LABEL_PT: i32 = 12;

// Segoe Fluent Icons / MDL2 Assets glyphs
const GLYPH_SAVE: u16 = 0xE74E;
const GLYPH_COPY: u16 = 0xE8C8;
const GLYPH_CLOSE: u16 = 0xE10A;

const BUTTONS: [(u16, &str); 3] = [
    (GLYPH_SAVE, "Save As"),
    (GLYPH_COPY, "Copy"),
    (GLYPH_CLOSE, "Close"),
];
const MIN_W: i32 = 80;
const MIN_H: i32 = 60;
const ZOOM_STEP: f64 = 1.2;
const ZOOM_MAX: f64 = 16.0;

#[derive(Copy, Clone)]
enum Drag {
    None,
    Move {
        offset: POINT, // cursor (screen) - window origin
    },
    Resize {
        start_cursor: POINT, // screen
        start_w: i32,
        start_h: i32,
    },
    Pan {
        start_cursor: POINT, // screen
        start_offset_x: i32,
        start_offset_y: i32,
    },
}

struct SnipState {
    bitmap: CapturedBitmap,
    bg_dc: HDC,
    bg_bmp: HBITMAP,
    drag: Drag,
    toolbar_visible: bool,
    toolbar_hover: Option<usize>, // 0=Save, 1=Copy, 2=Close
    mouse_tracking: bool,

    // view: scale = displayed_px / source_px; offset = top-left of image in client coords
    scale: f64,
    offset_x: i32,
    offset_y: i32,
    auto_fit: bool, // when true, view is recomputed to fit on each paint

    // pre-measured label widths for layout
    label_widths: [i32; 3],

    topmost: bool,
}

fn toolbar_rect(client_w: i32, client_h: i32) -> RECT {
    RECT { left: 0, top: client_h - TOOLBAR_H, right: client_w, bottom: client_h }
}

fn button_rects(toolbar: RECT, label_widths: [i32; 3]) -> [RECT; 3] {
    let widths = [
        button_width(label_widths[0]),
        button_width(label_widths[1]),
        button_width(label_widths[2]),
    ];
    let total: i32 = widths.iter().sum();
    let mut x = toolbar.right - TOOLBAR_RIGHT_PAD - total;
    let mut out = [RECT::default(); 3];
    for i in 0..3 {
        out[i] = RECT {
            left: x,
            top: toolbar.top,
            right: x + widths[i],
            bottom: toolbar.bottom,
        };
        x += widths[i];
    }
    out
}

fn point_in_rect(p: POINT, r: RECT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

unsafe fn create_font(face_name: &str, px: i32) -> HFONT {
    let mut face = [0u16; 32];
    for (i, c) in face_name.encode_utf16().enumerate() {
        if i < 31 {
            face[i] = c;
        }
    }
    let lf = LOGFONTW {
        lfHeight: -px,
        lfWeight: 400,
        lfCharSet: DEFAULT_CHARSET,
        lfOutPrecision: OUT_TT_PRECIS,
        lfClipPrecision: CLIP_DEFAULT_PRECIS,
        lfQuality: CLEARTYPE_QUALITY,
        lfFaceName: face,
        ..Default::default()
    };
    CreateFontIndirectW(&lf)
}

unsafe fn create_icon_font(px: i32) -> HFONT {
    create_font("Segoe Fluent Icons", px)
}

unsafe fn create_label_font(px: i32) -> HFONT {
    create_font("Segoe UI", px)
}

unsafe fn measure_label_widths() -> [i32; 3] {
    let screen = GetDC(HWND(null_mut()));
    let font = create_label_font(LABEL_PT);
    let old = SelectObject(screen, font);
    let mut widths = [0i32; 3];
    for (i, &(_, label)) in BUTTONS.iter().enumerate() {
        let mut sz = SIZE::default();
        let s: Vec<u16> = label.encode_utf16().collect();
        let _ = GetTextExtentPoint32W(screen, &s, &mut sz);
        widths[i] = sz.cx;
    }
    SelectObject(screen, old);
    let _ = DeleteObject(font);
    ReleaseDC(HWND(null_mut()), screen);
    widths
}

fn button_width(label_w: i32) -> i32 {
    BTN_PAD_H * 2 + ICON_ZONE_W + ICON_TEXT_GAP + label_w
}

fn fit_scale(cw: i32, ch: i32, iw: i32, ih: i32) -> f64 {
    if iw <= 0 || ih <= 0 || cw <= 0 || ch <= 0 {
        return 1.0;
    }
    (cw as f64 / iw as f64).min(ch as f64 / ih as f64)
}

fn compute_fit(state: &mut SnipState, cw: i32, ch: i32) {
    let s = fit_scale(cw, ch, state.bitmap.width, state.bitmap.height);
    state.scale = s;
    let dw = (state.bitmap.width as f64 * s).round() as i32;
    let dh = (state.bitmap.height as f64 * s).round() as i32;
    state.offset_x = (cw - dw) / 2;
    state.offset_y = (ch - dh) / 2;
}

fn clamp_offset(state: &mut SnipState, cw: i32, ch: i32) {
    let dw = (state.bitmap.width as f64 * state.scale).round() as i32;
    let dh = (state.bitmap.height as f64 * state.scale).round() as i32;
    state.offset_x = if dw <= cw {
        (cw - dw) / 2
    } else {
        state.offset_x.min(0).max(cw - dw)
    };
    state.offset_y = if dh <= ch {
        (ch - dh) / 2
    } else {
        state.offset_y.min(0).max(ch - dh)
    };
}

fn zoom_at(state: &mut SnipState, cw: i32, ch: i32, cursor: POINT, factor: f64) {
    let min_scale = fit_scale(cw, ch, state.bitmap.width, state.bitmap.height);
    let img_x = (cursor.x - state.offset_x) as f64 / state.scale;
    let img_y = (cursor.y - state.offset_y) as f64 / state.scale;
    let new_scale = (state.scale * factor).clamp(min_scale, ZOOM_MAX);
    state.scale = new_scale;
    state.offset_x = cursor.x - (img_x * new_scale).round() as i32;
    state.offset_y = cursor.y - (img_y * new_scale).round() as i32;
    state.auto_fit = (new_scale - min_scale).abs() < 1e-6;
    clamp_offset(state, cw, ch);
}

fn is_pannable(state: &SnipState, cw: i32, ch: i32) -> bool {
    let dw = (state.bitmap.width as f64 * state.scale).round() as i32;
    let dh = (state.bitmap.height as f64 * state.scale).round() as i32;
    dw > cw || dh > ch
}

unsafe fn ensure_bg(state: &mut SnipState) {
    if !state.bg_dc.is_invalid() {
        return;
    }
    let screen = GetDC(HWND(null_mut()));
    let mdc = CreateCompatibleDC(screen);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: state.bitmap.width,
            biHeight: -state.bitmap.height,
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
        std::ptr::copy_nonoverlapping(
            state.bitmap.bgra.as_ptr(),
            bits as *mut u8,
            state.bitmap.bgra.len(),
        );
        SelectObject(mdc, bmp);
    }
    ReleaseDC(HWND(null_mut()), screen);
    state.bg_dc = mdc;
    state.bg_bmp = bmp;
}

unsafe fn paint(hwnd: HWND, state: &mut SnipState) {
    ensure_bg(state);
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let cw = cr.right - cr.left;
    let ch = cr.bottom - cr.top;
    if cw <= 0 || ch <= 0 {
        let _ = EndPaint(hwnd, &ps);
        return;
    }

    if state.auto_fit {
        compute_fit(state, cw, ch);
    } else {
        clamp_offset(state, cw, ch);
    }

    // back buffer
    let back_dc = CreateCompatibleDC(hdc);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw,
            biHeight: -ch,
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

    // letterbox background
    let bg_brush = CreateSolidBrush(COLORREF(0x00121212));
    let _ = FillRect(back_dc, &cr, bg_brush);
    let _ = DeleteObject(bg_brush);

    // image — blit visible portion only so StretchBlt doesn't waste work when zoomed-in
    let img_w = state.bitmap.width;
    let img_h = state.bitmap.height;
    let scale = state.scale;
    let ix0 = state.offset_x;
    let iy0 = state.offset_y;
    let ix1 = ix0 + (img_w as f64 * scale).round() as i32;
    let iy1 = iy0 + (img_h as f64 * scale).round() as i32;
    let vx0 = ix0.max(0);
    let vy0 = iy0.max(0);
    let vx1 = ix1.min(cw);
    let vy1 = iy1.min(ch);
    if vx1 > vx0 && vy1 > vy0 {
        let sx0 = ((vx0 - ix0) as f64 / scale).floor() as i32;
        let sy0 = ((vy0 - iy0) as f64 / scale).floor() as i32;
        let sx1 = ((vx1 - ix0) as f64 / scale).ceil() as i32;
        let sy1 = ((vy1 - iy0) as f64 / scale).ceil() as i32;
        let src_x = sx0.clamp(0, img_w);
        let src_y = sy0.clamp(0, img_h);
        let src_w = (sx1 - sx0).min(img_w - src_x);
        let src_h = (sy1 - sy0).min(img_h - src_y);
        let dst_x = vx0;
        let dst_y = vy0;
        let dst_w = vx1 - vx0;
        let dst_h = vy1 - vy0;
        SetStretchBltMode(back_dc, HALFTONE);
        let _ = StretchBlt(
            back_dc, dst_x, dst_y, dst_w, dst_h, state.bg_dc, src_x, src_y, src_w, src_h, SRCCOPY,
        );
    }

    // toolbar
    if state.toolbar_visible {
        let tb = toolbar_rect(cw, ch);
        let btns = button_rects(tb, state.label_widths);

        // solid 1x1 source for alpha blends
        let solid_dc = CreateCompatibleDC(hdc);
        let solid_bi = BITMAPINFO {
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
        let mut sbits: *mut std::ffi::c_void = std::ptr::null_mut();
        let solid = CreateDIBSection(hdc, &solid_bi, DIB_RGB_COLORS, &mut sbits, None, 0)
            .unwrap_or(HBITMAP(null_mut()));
        if !sbits.is_null() {
            *(sbits as *mut u32) = 0x00202020;
        }
        let old_solid = SelectObject(solid_dc, solid);
        let blend_bg = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 210,
            AlphaFormat: 0,
        };
        let _ = AlphaBlend(
            back_dc, tb.left, tb.top, tb.right - tb.left, tb.bottom - tb.top, solid_dc, 0, 0, 1, 1, blend_bg,
        );
        // 1px top separator
        let sep = RECT { left: tb.left, top: tb.top, right: tb.right, bottom: tb.top + 1 };
        let sep_brush = CreateSolidBrush(COLORREF(0x00404040));
        let _ = FillRect(back_dc, &sep, sep_brush);
        let _ = DeleteObject(sep_brush);
        // hover bg
        if let Some(idx) = state.toolbar_hover {
            if !sbits.is_null() {
                *(sbits as *mut u32) = 0x00505050;
            }
            let br = btns[idx];
            let blend_hov = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 180,
                AlphaFormat: 0,
            };
            let _ = AlphaBlend(
                back_dc, br.left, br.top, br.right - br.left, br.bottom - br.top, solid_dc, 0, 0, 1, 1, blend_hov,
            );
        }
        SelectObject(solid_dc, old_solid);
        let _ = DeleteObject(solid);
        let _ = DeleteDC(solid_dc);

        // draw icons + labels
        SetBkMode(back_dc, TRANSPARENT);
        SetTextColor(back_dc, COLORREF(0x00F0F0F0));
        let icon_font = create_icon_font(ICON_PT);
        let label_font = create_label_font(LABEL_PT);
        for (i, &(glyph, label)) in BUTTONS.iter().enumerate() {
            let br = btns[i];
            let mut icon_rect = RECT {
                left: br.left + BTN_PAD_H,
                top: br.top,
                right: br.left + BTN_PAD_H + ICON_ZONE_W,
                bottom: br.bottom,
            };
            let mut text_rect = RECT {
                left: icon_rect.right + ICON_TEXT_GAP,
                top: br.top,
                right: br.right - BTN_PAD_H,
                bottom: br.bottom,
            };
            let old_font = SelectObject(back_dc, icon_font);
            let mut g = [glyph];
            let _ = DrawTextW(
                back_dc,
                &mut g,
                &mut icon_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(back_dc, label_font);
            let mut t: Vec<u16> = label.encode_utf16().collect();
            let _ = DrawTextW(
                back_dc,
                &mut t,
                &mut text_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(back_dc, old_font);
        }
        let _ = DeleteObject(icon_font);
        let _ = DeleteObject(label_font);
    }

    // visible border — 1px outline so the frameless window is distinguishable
    let border_brush = CreateSolidBrush(COLORREF(0x00808890));
    let _ = FrameRect(back_dc, &cr, border_brush);
    let _ = DeleteObject(border_brush);

    let _ = BitBlt(hdc, 0, 0, cw, ch, back_dc, 0, 0, SRCCOPY);

    SelectObject(back_dc, old_back);
    let _ = DeleteObject(bb);
    let _ = DeleteDC(back_dc);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn track_mouse(hwnd: HWND, state: &mut SnipState) {
    if state.mouse_tracking {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = TrackMouseEvent(&mut tme);
    state.mouse_tracking = true;
}

unsafe fn hovered_button(state: &SnipState, hwnd: HWND, client_pt: POINT) -> Option<usize> {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    let tb = toolbar_rect(cr.right - cr.left, cr.bottom - cr.top);
    let btns = button_rects(tb, state.label_widths);
    for i in 0..3 {
        if point_in_rect(client_pt, btns[i]) {
            return Some(i);
        }
    }
    None
}

unsafe fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut cr = RECT::default();
    let _ = GetClientRect(hwnd, &mut cr);
    (cr.right - cr.left, cr.bottom - cr.top)
}

unsafe fn perform(hwnd: HWND, action: usize, state: &mut SnipState) {
    match action {
        ID_SAVE => {
            let default = timestamp_filename();
            let dir = snip_dir();
            if let Some(path) = pick_save_path(hwnd, &default, dir.as_deref()) {
                let _ = save_to(&state.bitmap, &path);
            }
        }
        ID_COPY => {
            copy_to_clipboard(&state.bitmap);
        }
        ID_FIT => {
            state.auto_fit = true;
            let (cw, ch) = client_size(hwnd);
            compute_fit(state, cw, ch);
            let _ = InvalidateRect(hwnd, None, false);
        }
        ID_TOPMOST => {
            state.topmost = !state.topmost;
            // While topmost, keep WS_EX_NOACTIVATE so the snip never steals focus.
            // When the user turns topmost off they want a normal floating window —
            // clicks should activate and raise it.
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let new_style = if state.topmost {
                style | WS_EX_NOACTIVATE.0
            } else {
                style & !WS_EX_NOACTIVATE.0
            };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style as isize);
            let target = if state.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(
                hwnd,
                target,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        ID_CLOSE => {
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe fn show_context_menu(hwnd: HWND, state: &mut SnipState) {
    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let s_save = wide("Save As…");
    let s_copy = wide("Copy");
    let s_fit = wide("Fit");
    let s_topmost = wide("Always on top");
    let s_close = wide("Close");
    let _ = AppendMenuW(menu, MF_STRING, ID_SAVE, pcw(&s_save));
    let _ = AppendMenuW(menu, MF_STRING, ID_COPY, pcw(&s_copy));
    let _ = AppendMenuW(menu, MF_STRING, ID_FIT, pcw(&s_fit));
    let topmost_flags = MF_STRING | if state.topmost { MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, topmost_flags, ID_TOPMOST, pcw(&s_topmost));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_CLOSE, pcw(&s_close));
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let cmd = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
        p.x,
        p.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    if cmd.0 != 0 {
        perform(hwnd, cmd.0 as usize, state);
    }
}

unsafe fn start_move(hwnd: HWND, state: &mut SnipState) {
    let mut wr = RECT::default();
    let _ = GetWindowRect(hwnd, &mut wr);
    let mut cur = POINT::default();
    let _ = GetCursorPos(&mut cur);
    let offset = POINT { x: cur.x - wr.left, y: cur.y - wr.top };
    state.drag = Drag::Move { offset };
    let _ = SetCapture(hwnd);
}

unsafe fn start_resize(hwnd: HWND, state: &mut SnipState) {
    let mut wr = RECT::default();
    let _ = GetWindowRect(hwnd, &mut wr);
    let mut cur = POINT::default();
    let _ = GetCursorPos(&mut cur);
    state.drag = Drag::Resize {
        start_cursor: cur,
        start_w: wr.right - wr.left,
        start_h: wr.bottom - wr.top,
    };
    let _ = SetCapture(hwnd);
}

unsafe fn start_pan(hwnd: HWND, state: &mut SnipState) {
    let mut cur = POINT::default();
    let _ = GetCursorPos(&mut cur);
    state.drag = Drag::Pan {
        start_cursor: cur,
        start_offset_x: state.offset_x,
        start_offset_y: state.offset_y,
    };
    let _ = SetCapture(hwnd);
}

unsafe fn update_drag(hwnd: HWND, state: &mut SnipState) {
    let mut cur = POINT::default();
    let _ = GetCursorPos(&mut cur);
    match state.drag {
        Drag::Move { offset } => {
            let _ = SetWindowPos(
                hwnd,
                HWND(null_mut()),
                cur.x - offset.x,
                cur.y - offset.y,
                0,
                0,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
            );
        }
        Drag::Resize { start_cursor, start_w, start_h } => {
            let new_w = (start_w + (cur.x - start_cursor.x)).max(MIN_W);
            let new_h = (start_h + (cur.y - start_cursor.y)).max(MIN_H);
            let _ = SetWindowPos(
                hwnd,
                HWND(null_mut()),
                0,
                0,
                new_w,
                new_h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
            );
            let _ = InvalidateRect(hwnd, None, false);
        }
        Drag::Pan { start_cursor, start_offset_x, start_offset_y } => {
            state.offset_x = start_offset_x + (cur.x - start_cursor.x);
            state.offset_y = start_offset_y + (cur.y - start_cursor.y);
            let (cw, ch) = client_size(hwnd);
            clamp_offset(state, cw, ch);
            let _ = InvalidateRect(hwnd, None, false);
        }
        Drag::None => {}
    }
}

unsafe fn end_drag(state: &mut SnipState) {
    if !matches!(state.drag, Drag::None) {
        let _ = ReleaseCapture();
        state.drag = Drag::None;
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lp.0 as *const CREATESTRUCTW;
        let p = (*cs).lpCreateParams as isize;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, p);
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SnipState;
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
        WM_SIZE => {
            // paint handles fit/clamp; just invalidate.
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let cp = lparam_to_point(lp);
            track_mouse(hwnd, state);
            if !matches!(state.drag, Drag::None) {
                update_drag(hwnd, state);
            } else {
                if !state.toolbar_visible {
                    state.toolbar_visible = true;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                let hov = hovered_button(state, hwnd, cp);
                if hov != state.toolbar_hover {
                    state.toolbar_hover = hov;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                let (cw, ch) = client_size(hwnd);
                let cur = if alt_down() || (hov.is_none() && is_pannable(state, cw, ch)) {
                    LoadCursorW(HINSTANCE(null_mut()), IDC_SIZEALL).unwrap_or_default()
                } else {
                    LoadCursorW(HINSTANCE(null_mut()), IDC_ARROW).unwrap_or_default()
                };
                SetCursor(cur);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.mouse_tracking = false;
            state.toolbar_visible = false;
            state.toolbar_hover = None;
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            // wparam high word = wheel delta; lparam = SCREEN coords for wheel msgs
            let delta = ((wp.0 >> 16) as i16) as i32;
            let factor = if delta > 0 { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
            let mut pt = lparam_to_point(lp);
            let _ = ScreenToClient(hwnd, &mut pt);
            let (cw, ch) = client_size(hwnd);
            zoom_at(state, cw, ch, pt, factor);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let cp = lparam_to_point(lp);
            if alt_down() {
                start_move(hwnd, state);
            } else if let Some(idx) = (state.toolbar_visible)
                .then(|| hovered_button(state, hwnd, cp))
                .flatten()
            {
                let action = [ID_SAVE, ID_COPY, ID_CLOSE][idx];
                perform(hwnd, action, state);
            } else {
                let (cw, ch) = client_size(hwnd);
                if is_pannable(state, cw, ch) {
                    start_pan(hwnd, state);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            // double-click anywhere (non-toolbar) toggles between fit and 1:1
            let cp = lparam_to_point(lp);
            if !state.toolbar_visible || hovered_button(state, hwnd, cp).is_none() {
                let (cw, ch) = client_size(hwnd);
                let min_scale = fit_scale(cw, ch, state.bitmap.width, state.bitmap.height);
                if state.auto_fit || (state.scale - min_scale).abs() < 1e-6 {
                    // currently fit → go 1:1 centered on cursor
                    state.auto_fit = false;
                    zoom_at(state, cw, ch, cp, 1.0 / state.scale);
                } else {
                    state.auto_fit = true;
                    compute_fit(state, cw, ch);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            end_drag(state);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            if alt_down() {
                start_resize(hwnd, state);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let was_resizing = matches!(state.drag, Drag::Resize { .. });
            end_drag(state);
            if !was_resizing {
                show_context_menu(hwnd, state);
            }
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        WM_NCDESTROY => {
            if !state.bg_dc.is_invalid() {
                let _ = DeleteDC(state.bg_dc);
            }
            if !state.bg_bmp.is_invalid() {
                let _ = DeleteObject(state.bg_bmp);
            }
            let _ = Box::from_raw(state_ptr);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn spawn(captured: CapturedBitmap, screen_x: i32, screen_y: i32) {
    unsafe {
        let hinst_h = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        let hinst = HINSTANCE(hinst_h.0);
        let class_buf = wide("SnipWindowClass");
        let title_buf = wide("Snip");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: pcw(&class_buf),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let pri_w = GetSystemMetrics(SM_CXSCREEN);
        let pri_h = GetSystemMetrics(SM_CYSCREEN);
        let max_w = (pri_w as f64 * 0.9) as i32;
        let max_h = (pri_h as f64 * 0.9) as i32;
        let (iw, ih) = (captured.width, captured.height);
        let (init_w, init_h) = if iw <= max_w && ih <= max_h {
            (iw.max(MIN_W), ih.max(MIN_H))
        } else {
            let s = (max_w as f64 / iw as f64).min(max_h as f64 / ih as f64);
            (
                ((iw as f64) * s).round() as i32,
                ((ih as f64) * s).round() as i32,
            )
        };
        let init_h = init_h + TOOLBAR_H + 20;

        let label_widths = measure_label_widths();
        let state = Box::new(SnipState {
            bitmap: captured,
            bg_dc: HDC(null_mut()),
            bg_bmp: HBITMAP(null_mut()),
            drag: Drag::None,
            toolbar_visible: false,
            toolbar_hover: None,
            mouse_tracking: false,
            scale: 1.0,
            offset_x: 0,
            offset_y: 0,
            auto_fit: true,
            label_widths,
            topmost: true,
        });
        let state_ptr: *mut SnipState = Box::into_raw(state);

        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            pcw(&class_buf),
            pcw(&title_buf),
            WS_POPUP,
            screen_x,
            screen_y,
            init_w,
            init_h,
            HWND(null_mut()),
            None,
            hinst,
            Some(state_ptr as *const _),
        ) {
            Ok(h) => h,
            Err(_) => {
                let _ = Box::from_raw(state_ptr);
                return;
            }
        };

        let _ = ShowWindow(hwnd, SW_SHOWNA);
    }
}
