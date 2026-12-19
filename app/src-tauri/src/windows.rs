//! App windows. Settings and History are created when opened and destroyed when closed (keeps idle RAM low).
//! The overlay is created at startup (tauri.conf.json), hidden, so it can appear instantly.

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

pub const SETTINGS: &str = "settings";
pub const HISTORY: &str = "history";
pub const OVERLAY: &str = "overlay";

/// Gap between the overlay and the bottom of the screen, in logical pixels: just above a standard
/// 48 px taskbar, so the pill covers as little of the window being typed in as possible.
const OVERLAY_BOTTOM_GAP: f64 = 52.0;

/// Show (creating if needed) and focus a window.
pub fn show(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let (title, width, height) = match label {
        SETTINGS => ("FreeVoice Settings", 600.0, 700.0),
        HISTORY => ("FreeVoice History", 700.0, 600.0),
        other => {
            tracing::warn!("unknown window '{other}'");
            return;
        }
    };
    let built = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(width, height)
        .min_inner_size(420.0, 400.0)
        .center()
        .focused(true)
        .build();
    if let Err(e) = built {
        tracing::error!("cannot open {label} window: {e}");
    }
}

/// Put the overlay at the bottom centre of the primary screen.
pub fn place_overlay(app: &AppHandle) {
    let Some(overlay) = app.get_webview_window(OVERLAY) else {
        tracing::warn!("overlay window missing");
        return;
    };
    let monitor = match overlay.primary_monitor() {
        Ok(Some(m)) => m,
        _ => return,
    };
    let (Ok(size), scale) = (overlay.outer_size(), monitor.scale_factor()) else {
        return;
    };
    let (mpos, msize) = (monitor.position(), monitor.size());
    let x = mpos.x + (msize.width as i32 - size.width as i32) / 2;
    let y = mpos.y + msize.height as i32 - size.height as i32 - (OVERLAY_BOTTOM_GAP * scale) as i32;
    let _ = overlay.set_position(PhysicalPosition::new(x, y));
}
