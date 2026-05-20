use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};

use crate::capture::CapturedBitmap;
use crate::util::rgba_from_bgra;

pub fn snip_dir() -> Option<PathBuf> {
    let mut dir = dirs::picture_dir()?;
    dir.push("snip");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("create snip dir failed: {e}");
        return None;
    }
    Some(dir)
}

pub fn timestamp_filename() -> String {
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    format!("snip-{ts}.png")
}

/// Encodes once; returns the encoded RGBA buffer alongside an `image::RgbaImage` view.
fn to_rgba_image(bmp: &CapturedBitmap) -> Option<image::RgbaImage> {
    let rgba = rgba_from_bgra(&bmp.bgra);
    image::RgbaImage::from_raw(bmp.width as u32, bmp.height as u32, rgba)
}

pub fn save_to(bmp: &CapturedBitmap, path: &Path) -> bool {
    let Some(img) = to_rgba_image(bmp) else {
        return false;
    };
    match img.save(path) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("save png failed: {e}");
            false
        }
    }
}

/// Autosave to %Pictures%\snip\snip-<ts>.png. Returns the path on success.
pub fn autosave(bmp: &CapturedBitmap) -> Option<PathBuf> {
    let dir = snip_dir()?;
    let path = dir.join(timestamp_filename());
    if save_to(bmp, &path) {
        Some(path)
    } else {
        None
    }
}

/// Show a native Save As dialog. Returns the chosen path, or None if cancelled.
pub fn pick_save_path(owner: HWND, default_filename: &str, default_dir: Option<&Path>) -> Option<PathBuf> {
    let mut buf = [0u16; 520];
    let name_w: Vec<u16> = default_filename.encode_utf16().collect();
    let n = name_w.len().min(buf.len() - 1);
    buf[..n].copy_from_slice(&name_w[..n]);

    let filter: Vec<u16> = "PNG Image (*.png)\0*.png\0"
        .encode_utf16()
        .chain(std::iter::once(0u16))
        .collect();
    let ext: Vec<u16> = "png\0".encode_utf16().collect();
    let title: Vec<u16> = "Save snip as\0".encode_utf16().collect();

    let init_dir_w: Option<Vec<u16>> = default_dir.map(|p| {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0u16))
            .collect()
    });
    let init_dir_pcw = init_dir_w
        .as_ref()
        .map(|v| PCWSTR(v.as_ptr()))
        .unwrap_or_else(PCWSTR::null);

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: PCWSTR(ext.as_ptr()),
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrInitialDir: init_dir_pcw,
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = OsString::from_wide(&buf[..len]);
    Some(PathBuf::from(path))
}

pub fn copy_to_clipboard(bmp: &CapturedBitmap) -> bool {
    let rgba = rgba_from_bgra(&bmp.bgra);
    match arboard::Clipboard::new() {
        Ok(mut cb) => {
            let img = arboard::ImageData {
                width: bmp.width as usize,
                height: bmp.height as usize,
                bytes: rgba.into(),
            };
            match cb.set_image(img) {
                Ok(()) => true,
                Err(e) => {
                    eprintln!("clipboard set_image failed: {e}");
                    false
                }
            }
        }
        Err(e) => {
            eprintln!("clipboard open failed: {e}");
            false
        }
    }
}
