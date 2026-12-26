//! Minimal Unicode clipboard bridge for explicit user copy/paste actions.

pub fn set_text(text: &str) -> Result<(), &'static str> {
    platform_set_text(text)
}

pub fn get_text() -> Result<String, &'static str> {
    platform_get_text()
}

#[cfg(target_os = "windows")]
fn platform_set_text(text: &str) -> Result<(), &'static str> {
    use std::{ptr, thread};
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = wide.len().checked_mul(2).ok_or("剪贴板文本过长")?;
    unsafe {
        let memory = GlobalAlloc(0x0002, bytes);
        if memory.is_null() {
            return Err("无法分配剪贴板内存");
        }
        let buffer = GlobalLock(memory);
        if buffer.is_null() {
            GlobalFree(memory);
            return Err("无法锁定剪贴板内存");
        }
        ptr::copy_nonoverlapping(wide.as_ptr().cast::<u8>(), buffer.cast::<u8>(), bytes);
        GlobalUnlock(memory);
        if OpenClipboard(ptr::null_mut()) == 0 {
            GlobalFree(memory);
            return Err("无法打开系统剪贴板");
        }
        EmptyClipboard();
        if SetClipboardData(13, memory).is_null() {
            GlobalFree(memory);
        }
        CloseClipboard();
    }
    let _ = thread::yield_now();
    Ok(())
}

#[cfg(target_os = "windows")]
fn platform_get_text() -> Result<String, &'static str> {
    use std::{ptr, slice};
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板");
        }
        let handle = GetClipboardData(13);
        if handle.is_null() {
            CloseClipboard();
            return Ok(String::new());
        }
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            CloseClipboard();
            return Err("无法读取剪贴板文本");
        }
        let mut length = 0usize;
        let wide = pointer.cast::<u16>();
        while *wide.add(length) != 0 && length < 16 * 1024 * 1024 {
            length += 1;
        }
        let result = String::from_utf16_lossy(slice::from_raw_parts(wide, length));
        GlobalUnlock(handle);
        CloseClipboard();
        Ok(result)
    }
}

#[cfg(target_os = "android")]
fn platform_set_text(text: &str) -> Result<(), &'static str> {
    crate::android_host::set_clipboard_text(text).map_err(|_| "Android 剪贴板写入失败")
}

#[cfg(target_os = "android")]
fn platform_get_text() -> Result<String, &'static str> {
    crate::android_host::get_clipboard_text().map_err(|_| "Android 剪贴板读取失败")
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn platform_set_text(_text: &str) -> Result<(), &'static str> {
    Err("当前平台尚未接入剪贴板")
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn platform_get_text() -> Result<String, &'static str> {
    Err("当前平台尚未接入剪贴板")
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(owner: *mut core::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GetClipboardData(format: u32) -> *mut core::ffi::c_void;
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut core::ffi::c_void;
    fn GlobalLock(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GlobalUnlock(memory: *mut core::ffi::c_void) -> i32;
    fn GlobalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}
