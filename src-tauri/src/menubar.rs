//! Disko in the menu bar: free space at a glance, how much is ready to clean, and (optionally)
//! staying there when the window is closed. Also the `disko` command-line link.

use crate::hub::Hub;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Closing the window keeps Disko running in the menu bar (watching the disk).
    #[serde(default)]
    pub stay_running: bool,
}

fn file() -> PathBuf {
    disko_core::paths::support_dir().join("menubar.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::write(file(), serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
}

const TRAY_ID: &str = "disko";

pub fn setup(app: &AppHandle, hub: Arc<Hub>) -> tauri::Result<()> {
    let free = MenuItem::with_id(app, "free", "Measuring…", false, None::<&str>)?;
    let ready = MenuItem::with_id(app, "ready", "", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Disko", true, None::<&str>)?;
    let stay = CheckMenuItem::with_id(app, "stay", "Keep Running in Menu Bar", true, Settings::load().stay_running, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Disko", true, Some("Cmd+Q"))?;
    let menu = Menu::with_items(app, &[&free, &ready, &PredefinedMenuItem::separator(app)?, &open, &stay, &PredefinedMenuItem::separator(app)?, &quit])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    let stay_item = stay.clone();
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Disko")
        .menu(&menu)
        // Left click: the popover (free space, what's ready, Clean). Right click: this menu.
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = ev {
                toggle_popover(tray.app_handle(), rect);
            }
        })
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "open" => show_window(app),
            "stay" => {
                let s = Settings { stay_running: stay_item.is_checked().unwrap_or(false) };
                let _ = s.save();
                apply(app, &s);
            }
            "quit" => {
                if let Some(hub) = app.try_state::<Arc<Hub>>() {
                    let _ = hub.engine.save_snapshot();
                }
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;

    if let Err(e) = build_popover(app) {
        eprintln!("disko: popover: {e}");
    }

    // Keep the title current: free space, and what's ready to clean in the menu.
    let tray = tray.clone();
    std::thread::Builder::new()
        .name("disko-menubar".into())
        .spawn(move || {
            let mut last = (u64::MAX, u64::MAX);
            loop {
                let v = hub.volume();
                let ready_bytes: u64 = hub.visible_findings().iter().filter(|f| f.busy.is_none()).map(|f| f.bytes).sum();
                // Only redraw when a shown number changes.
                let now = (v.free / 100_000_000, ready_bytes / 100_000_000);
                if now != last && v.total > 0 {
                    last = now;
                    let _ = tray.set_title(Some(format!(" {}", short_bytes(v.free))));
                    let _ = free.set_text(format!("{} free of {}", disko_memory::fmt_bytes(v.free), disko_memory::fmt_bytes(v.total)));
                    let _ = ready.set_text(if ready_bytes > 0 { format!("{} ready to clean", disko_memory::fmt_bytes(ready_bytes)) } else { "Nothing to clean".into() });
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .ok();
    Ok(())
}

/// "412 GB" with no decimals above 100, for the menu bar title.
fn short_bytes(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else if gb >= 100.0 {
        format!("{:.0} GB", gb)
    } else if gb >= 1.0 {
        format!("{:.1} GB", gb)
    } else {
        format!("{:.0} MB", b as f64 / 1e6)
    }
}

/// React to a settings change (from the menu or the Settings page).
pub fn apply(app: &AppHandle, s: &Settings) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray; // the checkmark itself is owned by the menu
    }
    if !s.stay_running {
        // A hidden window can't be reached any more without the setting: show it.
        if let Some(w) = app.get_webview_window("main") {
            if !w.is_visible().unwrap_or(true) {
                show_window(app);
            }
        }
    }
}

// ---------- popover ----------

const POPOVER: &str = "popover";
const POPOVER_W: f64 = 300.0;
const POPOVER_H: f64 = 264.0;

/// A small borderless window the UI renders as the menu bar popover (`src/popover`, at
/// `#popover`). Built hidden at launch so it opens instantly; hides when it loses focus.
fn build_popover(app: &AppHandle) -> tauri::Result<()> {
    let w = WebviewWindowBuilder::new(app, POPOVER, WebviewUrl::App("index.html#popover".into()))
        .title("Disko")
        .inner_size(POPOVER_W, POPOVER_H)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .build()?;
    let handle = w.clone();
    w.on_window_event(move |ev| {
        if let tauri::WindowEvent::Focused(false) = ev {
            let _ = handle.hide();
        }
    });
    Ok(())
}

fn toggle_popover(app: &AppHandle, rect: tauri::Rect) {
    let Some(w) = app.get_webview_window(POPOVER) else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    // Centred under the menu bar icon, kept on screen.
    let scale = w.scale_factor().unwrap_or(2.0);
    let pos = rect.position.to_logical::<f64>(scale);
    let size = rect.size.to_logical::<f64>(scale);
    let mut x = pos.x + size.width / 2.0 - POPOVER_W / 2.0;
    if let Ok(Some(m)) = w.current_monitor().or_else(|_| w.primary_monitor()) {
        let mw = m.size().to_logical::<f64>(m.scale_factor()).width + m.position().to_logical::<f64>(m.scale_factor()).x;
        x = x.min(mw - POPOVER_W - 8.0);
    }
    let _ = w.set_position(tauri::LogicalPosition::new(x.max(8.0), pos.y + size.height + 4.0));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = app.emit_to(POPOVER, "popover:shown", ());
}

pub fn hide_popover(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(POPOVER) {
        let _ = w.hide();
    }
}

pub fn hide_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

pub fn show_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

// ---------- the `disko` command ----------

/// Folders on PATH to link `disko` into, in order of preference.
fn cli_dirs() -> Vec<PathBuf> {
    let home = disko_core::paths::home();
    vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin"), home.join(".local/bin")]
}

/// Where `disko` is linked to this app, if it is.
pub fn cli_link() -> Option<String> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    cli_dirs().into_iter().map(|d| d.join("disko")).find(|l| std::fs::canonicalize(l).ok().as_ref() == Some(&exe)).map(|l| l.to_string_lossy().to_string())
}

pub fn install_cli() -> Result<String, String> {
    if let Some(l) = cli_link() {
        return Ok(l);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut last = String::from("No folder on your PATH is writable.");
    for (i, dir) in cli_dirs().into_iter().enumerate() {
        // Only ~/.local/bin is created; the others must exist already.
        if i == 2 {
            let _ = std::fs::create_dir_all(&dir);
        }
        if !dir.is_dir() {
            continue;
        }
        let link = dir.join("disko");
        if let Ok(m) = std::fs::symlink_metadata(&link) {
            // Replace only an old Disko link, never someone else's `disko`.
            let ours = m.file_type().is_symlink() && std::fs::read_link(&link).map(|t| t.to_string_lossy().contains("Disko")).unwrap_or(false);
            if !ours {
                last = format!("{} already exists.", link.display());
                continue;
            }
            let _ = std::fs::remove_file(&link);
        }
        match std::os::unix::fs::symlink(&exe, &link) {
            Ok(()) => return Ok(link.to_string_lossy().to_string()),
            Err(e) => last = format!("{}: {e}", dir.display()),
        }
    }
    Err(last)
}
