//! winit 0.30 reports wheel deltas without the position in WM_MOUSEWHEEL.
//! Preserve the coordinates of the queued message on the event-loop thread.
//! Never move the OS cursor or synthesize a hover, click or drag.
use std::{cell::Cell, ffi::c_void};
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::{MSG, WM_MOUSEHWHEEL, WM_MOUSEWHEEL},
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

thread_local! {
    static WHEEL: Cell<Option<(isize, isize)>> = const { Cell::new(None) };
}

pub(super) fn observe(message: *const c_void) -> bool {
    // SAFETY: with_msg_hook provides a borrowed MSG during this call.
    let message = unsafe { &*message.cast::<MSG>() };
    let wheel = matches!(message.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
    WHEEL.set(wheel.then_some((message.hwnd as isize, message.lParam)));
    false
}

pub(super) fn take(window: &Window, scale: f64) -> Option<(f32, f32)> {
    let (receiver, coordinates) = WHEEL.take()?;
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    if handle.hwnd.get() != receiver {
        return None;
    }
    // Both coordinates are signed for monitors to the left or above primary.
    let mut point = POINT {
        x: i32::from(coordinates as i16),
        y: i32::from((coordinates >> 16) as i16),
    };
    // SAFETY: receiver is the current live window and point is writable.
    if unsafe { ScreenToClient(receiver as _, &mut point) } == 0 {
        return None;
    }
    Some((
        (f64::from(point.x) / scale) as f32,
        (f64::from(point.y) / scale) as f32,
    ))
}
