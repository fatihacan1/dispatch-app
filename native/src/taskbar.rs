//! The taskbar that hides itself. A maximised window without a title bar of Windows' own covers the edge the bar waits behind, so
//! the pointer never reaches it: two pixels stay free there. When the room for windows changes, a maximised window follows.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::Win32::{Foundation::{HWND, LPARAM, RECT, WPARAM}, Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow}, UI::{HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi}, Shell::{ABM_GETAUTOHIDEBAREX, APPBARDATA, SHAppBarMessage}, WindowsAndMessaging::*}};

/// The edges with a hidden bar, one bit each: left, top, right, bottom.
static EDGES: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);
const ROOM: i32 = 2;

fn full(w: HWND) -> bool { unsafe { IsZoomed(w).as_bool() && GetWindowLongPtrW(w, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 } }
fn leave(r: &mut RECT, edges: u32) { if edges & 1 != 0 { r.left += ROOM } if edges & 2 != 0 { r.top += ROOM } if edges & 4 != 0 { r.right -= ROOM } if edges & 8 != 0 { r.bottom -= ROOM } }

/// After the app has answered a message of its window.
pub fn after(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 && full(w) => leave(unsafe { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] }, EDGES.load(Relaxed)),
        WM_SETTINGCHANGE if wp.0 as u32 == SPI_SETWORKAREA.0 => look(w),
        WM_DISPLAYCHANGE | WM_EXITSIZEMOVE => look(w),
        WM_SIZE if wp.0 as u32 == SIZE_MAXIMIZED => look(w),
        WM_ACTIVATE if wp.0 & 0xffff != 0 => look(w),
        _ => {}
    }
}
/// Asks Windows on another thread: the question goes to the Explorer, which may be slow and must not hold the window.
pub fn look(w: HWND) {
    AGAIN.store(true, Relaxed); if BUSY.swap(true, Relaxed) { return } let w = w.0 as isize;
    std::thread::spawn(move || { let w = HWND(w as *mut _); loop { while AGAIN.swap(false, Relaxed) { fit(w); } BUSY.store(false, Relaxed); if !AGAIN.load(Relaxed) || BUSY.swap(true, Relaxed) { return } } });
}
fn fit(w: HWND) {
    unsafe {
        if !full(w) || IsIconic(w).as_bool() { return }
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() }; if !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() { return }
        let edges = (0..4u32).filter(|e| { let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, uEdge: *e, rc: i.rcMonitor, ..Default::default() }; SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut d) != 0 }).fold(0, |a, e| a | 1 << e);
        let new = EDGES.swap(edges, Relaxed) != edges; let d = GetDpiForWindow(w); let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d); let (x, y) = (GetSystemMetricsForDpi(SM_CXFRAME, d) + pad, GetSystemMetricsForDpi(SM_CYFRAME, d) + pad);
        let a = i.rcWork; let want = RECT { left: a.left - x, top: a.top - y, right: a.right + x, bottom: a.bottom + y }; let mut now = RECT::default(); if GetWindowRect(w, &mut now).is_err() { return }
        if new || now != want { let _ = SetWindowPos(w, None, want.left, want.top, want.right - want.left, want.bottom - want.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_edge_of_the_hidden_bar_stays_free() {
        let r = RECT { left: 0, top: 0, right: 100, bottom: 80 }; let on = |e| { let mut r = r; leave(&mut r, e); (r.left, r.top, r.right, r.bottom) };
        assert_eq!(on(0), (0, 0, 100, 80)); assert_eq!(on(8), (0, 0, 100, 78)); assert_eq!(on(1), (2, 0, 100, 80)); assert_eq!(on(6), (0, 2, 98, 80));
    }
}
