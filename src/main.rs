#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard_in;
mod explorer;
mod hook;
mod overlay;
mod save;
mod snipwin;
mod util;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager,
};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    TrayIconBuilder,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MessageBoxW, PostQuitMessage, TranslateMessage, MB_ICONWARNING,
    MB_OK, MSG,
};

static PASTE_ENABLED: AtomicBool = AtomicBool::new(true);

fn main() {
    // COM apartment for IShellWindows enumeration.
    explorer::init_com_apartment();

    // Tray menu
    let menu = Menu::new();
    let new_snip = MenuItem::new("New Snip\tCtrl+Shift+S", true, None);
    let paste_item = CheckMenuItem::new("Paste image on Ctrl+V", true, true, None);
    let separator = PredefinedMenuItem::separator();
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&new_snip).unwrap();
    menu.append(&paste_item).unwrap();
    menu.append(&separator).unwrap();
    menu.append(&quit).unwrap();

    // Try to register the global hotkey; if it's taken, warn but keep running with tray-only.
    let manager = GlobalHotKeyManager::new().expect("hotkey manager");
    let hk = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS);
    let hk_registered = manager.register(hk).is_ok();
    let hk_id = hk.id();
    if !hk_registered {
        let text = util::wide(
            "Unable to register hotkey (Ctrl+Shift+S).\nUse the tray menu to take a snip.",
        );
        let caption = util::wide("Snip");
        unsafe {
            MessageBoxW(
                HWND(std::ptr::null_mut()),
                PCWSTR(text.as_ptr()),
                PCWSTR(caption.as_ptr()),
                MB_OK | MB_ICONWARNING,
            );
        }
    }

    // Install low-level keyboard hook for Ctrl+V detection.
    let main_tid = unsafe { GetCurrentThreadId() };
    let hook_ok = hook::install(main_tid);
    if !hook_ok {
        // No popup — feature just stays inert. The user can still capture.
        eprintln!("keyboard hook install failed; Ctrl+V paste-to-folder disabled");
    }

    let tooltip = if hk_registered {
        "Snip"
    } else {
        "Snip (hotkey unavailable)"
    };
    let icon = load_tray_icon();
    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(icon)
        .build()
        .expect("tray icon");

    let new_snip_id = new_snip.id().clone();
    let paste_id = paste_item.id().clone();
    let quit_id = quit.id().clone();
    let running = Arc::new(AtomicBool::new(true));

    let menu_rx = MenuEvent::receiver();
    let hk_rx = GlobalHotKeyEvent::receiver();

    unsafe {
        let mut msg = MSG::default();
        while running.load(Ordering::SeqCst)
            && GetMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0).as_bool()
        {
            // Thread messages (hwnd null) for our paste signal — handle inline, don't dispatch.
            if msg.hwnd.0.is_null() && msg.message == hook::WM_APP_PASTE {
                if PASTE_ENABLED.load(Ordering::Relaxed) {
                    handle_paste();
                }
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Collapse any bursts into a single action per main-loop iteration.
            let mut hotkey_pressed = false;
            while let Ok(ev) = hk_rx.try_recv() {
                if hk_registered && ev.id == hk_id {
                    hotkey_pressed = true;
                }
            }
            let mut new_snip_clicked = false;
            let mut quit_clicked = false;
            while let Ok(ev) = menu_rx.try_recv() {
                if ev.id == new_snip_id {
                    new_snip_clicked = true;
                } else if ev.id == paste_id {
                    PASTE_ENABLED.store(paste_item.is_checked(), Ordering::Relaxed);
                } else if ev.id == quit_id {
                    quit_clicked = true;
                }
            }

            if hotkey_pressed {
                trigger_snip();
                while hk_rx.try_recv().is_ok() {}
            }
            if new_snip_clicked {
                std::thread::sleep(std::time::Duration::from_millis(180));
                trigger_snip();
                while hk_rx.try_recv().is_ok() {}
                while menu_rx.try_recv().is_ok() {}
            }
            if quit_clicked {
                running.store(false, Ordering::SeqCst);
                PostQuitMessage(0);
            }
        }
    }

    hook::uninstall();
}

fn trigger_snip() {
    let virt = capture::virtual_desktop_bounds();
    let Some(full) = capture::capture_region(virt.x, virt.y, virt.w, virt.h) else {
        return;
    };
    let Some(sel) = overlay::run_selector(full, virt.x, virt.y) else {
        return;
    };
    let _ = save::autosave(&sel.bitmap);
    snipwin::spawn(sel.bitmap, sel.screen_x, sel.screen_y);
}

fn handle_paste() {
    if clipboard_in::clipboard_has_files() {
        return; // let Explorer's normal file paste handle it
    }
    let Some(folder) = explorer::foreground_target_folder() else {
        return;
    };
    let Some(img) = clipboard_in::read_clipboard_image() else {
        return;
    };
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    let path = folder.join(format!("clip-{ts}.png"));
    let _ = save::save_to(&img, &path);
}

fn load_tray_icon() -> tray_icon::Icon {
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) * 4;
            let edge = x == 0 || y == 0 || x == 15 || y == 15;
            let (r, g, b) = if edge { (210, 210, 210) } else { (40, 120, 220) };
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    tray_icon::Icon::from_rgba(rgba, 16, 16).expect("icon")
}
