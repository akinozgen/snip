use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, HHOOK,
    KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_APP_PASTE: u32 = WM_APP + 1;

static CTRL_DOWN: AtomicBool = AtomicBool::new(false);
static V_DOWN: AtomicBool = AtomicBool::new(false);
static MAIN_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn ll_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode;
        let msg = wp.0 as u32;
        let is_ctrl = vk == VK_CONTROL.0 as u32
            || vk == VK_LCONTROL.0 as u32
            || vk == VK_RCONTROL.0 as u32;
        let is_v = vk == VK_V.0 as u32;

        match msg {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if is_ctrl {
                    CTRL_DOWN.store(true, Ordering::Relaxed);
                } else if is_v {
                    let was_down = V_DOWN.swap(true, Ordering::Relaxed);
                    if !was_down && CTRL_DOWN.load(Ordering::Relaxed) {
                        let tid = MAIN_THREAD_ID.load(Ordering::Relaxed);
                        if tid != 0 {
                            let _ = PostThreadMessageW(tid, WM_APP_PASTE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                if is_ctrl {
                    CTRL_DOWN.store(false, Ordering::Relaxed);
                } else if is_v {
                    V_DOWN.store(false, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }
    CallNextHookEx(HHOOK(std::ptr::null_mut()), code, wp, lp)
}

pub fn install(main_thread_id: u32) -> bool {
    MAIN_THREAD_ID.store(main_thread_id, Ordering::Relaxed);
    unsafe {
        let hmod = GetModuleHandleW(None).ok();
        let hinst = hmod.map(|h| HINSTANCE(h.0)).unwrap_or_default();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_proc), hinst, 0) {
            Ok(h) => {
                HOOK_HANDLE.store(h.0 as isize, Ordering::Relaxed);
                true
            }
            Err(_) => false,
        }
    }
}

pub fn uninstall() {
    let raw = HOOK_HANDLE.swap(0, Ordering::Relaxed);
    if raw != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw as *mut _));
        }
    }
}
