//! Added for Dispatch: the size of everything in one window, as Windows does it with the density of a screen. GPUI is told that the
//! window is smaller by this factor and its screen denser by the same, so text, pictures and the mouse follow together.
//! AppKit keeps its own points: whatever goes to it or comes from it is converted where the two meet.
use objc2::runtime::AnyObject;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};

static WINDOW: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());
static PERCENT: AtomicU32 = AtomicU32::new(100);

/// How much bigger this window (an NSWindow) shows its content; 1 for every window but the one that was set.
pub(crate) fn zoom_of(window: *const AnyObject) -> f32 {
    if !window.is_null() && std::ptr::eq(WINDOW.load(Relaxed), window) { PERCENT.load(Relaxed) as f32 / 100. } else { 1. }
}

/// Sets the zoom of a GPUI window in percent and lays it out again. Call it on the main thread, outside of any update of the app.
///
/// # Safety
/// `ns_view` is the live view of a GPUI window.
pub unsafe fn set_window_zoom(ns_view: *mut std::ffi::c_void, percent: u32) {
    let view = unsafe { &*ns_view.cast::<AnyObject>() };
    let window: *mut AnyObject = unsafe { objc2::msg_send![view, window] };
    if window.is_null() { return }
    WINDOW.store(window, Relaxed); PERCENT.store(percent.clamp(25, 400), Relaxed);
    unsafe { crate::window::lay_out_again(view) };
}
