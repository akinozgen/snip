# Snip

Lightweight Windows region screenshot tool with floating, topmost snip windows.
Also handles `Ctrl+V` in Explorer / on the Desktop to paste clipboard images as
files — the kind of thing Linux desktops have done for years.

Single-binary, no installer, no telemetry, no background nonsense.

## Features

- **Region capture** with a dimmed full-screen overlay; drag to select
- **Floating snip windows**: frameless, topmost, frameless, contain-mode display
  - `Alt + Left drag` — move
  - `Alt + Right drag` — resize from any point (no handles)
  - `Mouse wheel` — zoom (cursor-centered)
  - `Left drag` (when zoomed) — pan
  - `Double-click` — toggle fit / 1:1
  - Right-click — context menu (Save As, Copy, Fit, Always on top, Close)
  - Hover the bottom for the toolbar
- **Autosave** to `%UserProfile%\Pictures\snip\snip-YYYYMMDD-HHMMSS.png`
- **Save As…** opens the native Windows file dialog
- **Copy** puts the image on the clipboard
- **Ctrl+V in Explorer / Desktop** writes the clipboard image as
  `clip-YYYYMMDD-HHMMSS.png` into the active folder (toggleable from the tray menu).
  Does nothing if the clipboard already contains files — Explorer's own paste wins.

## Usage

Run `snip.exe` once — it parks in the system tray.

| Trigger | Action |
| --- | --- |
| `Ctrl + Shift + S` | Start a region capture |
| Tray → **New Snip** | Same as the hotkey |
| Tray → **Paste image on Ctrl+V** | Toggle the Explorer paste behavior |
| Tray → **Quit** | Exit |

If the hotkey is already taken by another app, Snip warns once at startup and
keeps running in tray-only mode.

## Build

```sh
cargo build --release
```

Requires the MSVC toolchain plus the Windows 10/11 SDK (for `rc.exe`, used by
`winresource` to embed `VERSIONINFO` and the manifest).

The output is `target\release\snip.exe` — copy it anywhere, double-click, done.

## License

MIT — see Cargo.toml for the author block.
