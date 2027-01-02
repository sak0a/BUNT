//! Query the actual presentation window without activating or resizing it.
use super::{SHOWN_IN, shown_dpi};
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, IsIconic, IsWindowVisible,
};

pub(crate) fn window_foreground() -> Option<bool> {
    let hwnd = HWND(SHOWN_IN.load(Ordering::Acquire) as *mut _);
    // SAFETY: read-only queries. A dialog in this process is not the game window.
    unsafe {
        let front = GetForegroundWindow();
        if hwnd.0.is_null() || front.0.is_null() {
            return None;
        }
        Some(front == hwnd && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool())
    }
}

fn covers(origin: POINT, client: RECT, monitor: RECT) -> bool {
    origin.x == monitor.left
        && origin.y == monitor.top
        && client.right - client.left == monitor.right - monitor.left
        && client.bottom - client.top == monitor.bottom - monitor.top
}

/// The client area of the window the picture is shown in, where that lies, and its monitor: all in the monitor's own
/// pixels, whatever the desktop's scale.
fn placed() -> Option<(POINT, RECT, RECT)> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    }
    let hwnd = HWND(SHOWN_IN.load(Ordering::Acquire) as *mut _);
    if hwnd.0.is_null() {
        return None;
    }
    let mut origin = POINT::default();
    let mut client = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: compare both rectangles in physical pixels and restore the worker's context.
    unsafe {
        // (The older kind where the system has no second: Wine 9. Both are in the monitor's pixels.)
        let previous = match SetThreadDpiAwarenessContext(-4) {
            0 => SetThreadDpiAwarenessContext(-3),
            previous => previous,
        };
        if previous == 0 {
            return None;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let ok = GetMonitorInfoW(monitor, &mut info).as_bool()
            && GetClientRect(hwnd, &mut client).is_ok()
            && ClientToScreen(hwnd, &mut origin).as_bool();
        SetThreadDpiAwarenessContext(previous);
        if !ok {
            return None;
        }
    }
    Some((origin, client, info.rcMonitor))
}

/// The sizes of that client area and of its monitor, the first as 0 by 0 if it does not begin where the monitor does.
/// `None` while there is no window or it is minimized.
pub(super) fn client_and_screen() -> Option<[[u32; 2]; 2]> {
    #[cfg(test)]
    if let Some(played) = *super::shown_tests::SCREEN.lock().unwrap_or_else(|e| e.into_inner()) {
        return (played[0] != [0; 2]).then_some(played);
    }
    let (origin, client, m) = placed()?;
    if client.right <= 0 || client.bottom <= 0 {
        return None;
    }
    let size = |r: RECT| [(r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32];
    let begins = origin.x == m.left && origin.y == m.top;
    Some([if begins { size(client) } else { [0; 2] }, size(m)])
}

/// Sample on the hardware worker. A full client area alone cannot prove Independent Flip.
pub(crate) fn window_sample() -> Option<String> {
    let (origin, client, m) = placed()?;
    Some(format!(
        "client={}x{} at {},{} monitor={}x{} at {},{} dpi={:?} covers_monitor={} window_foreground={:?}",
        client.right,
        client.bottom,
        origin.x,
        origin.y,
        m.right - m.left,
        m.bottom - m.top,
        m.left,
        m.top,
        shown_dpi().map(|d| d.0),
        covers(origin, client, m),
        window_foreground()
    ))
}

#[test]
fn secondary_monitor_needs_matching_origin_and_physical_extent() {
    let monitor = RECT {
        left: -2560,
        top: -200,
        right: 0,
        bottom: 1240,
    };
    let origin = POINT { x: -2560, y: -200 };
    let client = RECT {
        right: 2560,
        bottom: 1440,
        ..Default::default()
    };
    assert!(covers(origin, client, monitor));
    assert!(!covers(POINT::default(), client, monitor));
    assert!(!covers(
        origin,
        RECT {
            bottom: 1439,
            ..client
        },
        monitor
    ));
    assert!(!covers(
        origin,
        RECT {
            right: 1707,
            bottom: 960,
            ..client
        },
        monitor
    ));
}
