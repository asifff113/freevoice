//! The small floating pill with the live voice wave. It must never take keyboard focus, otherwise the
//! paste would land in the overlay instead of the user's app. So it is shown with raw Win32 calls
//! (SW_SHOWNOACTIVATE) and marked WS_EX_NOACTIVATE, and mouse clicks pass through it.

use tauri::{AppHandle, Manager, WebviewWindow};

use crate::windows::OVERLAY;

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(OVERLAY)
}

#[cfg(windows)]
fn hwnd(w: &WebviewWindow) -> Option<windows::Win32::Foundation::HWND> {
    w.hwnd()
        .ok()
        .map(|h| windows::Win32::Foundation::HWND(h.0 as _))
}

/// Call once at startup.
pub fn init(app: &AppHandle) {
    let Some(w) = window(app) else {
        tracing::warn!("overlay window missing");
        return;
    };
    let _ = w.set_ignore_cursor_events(true);
    #[cfg(windows)]
    if let Some(h) = hwnd(&w) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST,
        };
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let add = (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | add);
        }
    }
}

pub fn show(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    #[cfg(windows)]
    if let Some(h) = hwnd(&w) {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, ShowWindowAsync, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SW_SHOWNOACTIVATE,
        };
        unsafe {
            let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                h,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        return;
    }
    let _ = w.show();
}

pub fn hide(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    #[cfg(windows)]
    if let Some(h) = hwnd(&w) {
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE};
        unsafe {
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
        return;
    }
    let _ = w.hide();
}
