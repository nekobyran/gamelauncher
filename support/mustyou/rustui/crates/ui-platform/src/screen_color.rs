//! 单次屏幕取色宿主接口。
//! Windows 取色行为参考 FlutterDesign `screen_color_picker_bridge.cpp`（Apache-2.0）：
//! <https://github.com/microsoft/PowerToys> 的屏幕像素采样方法。

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScreenColorError {
    Busy,
    Unavailable,
    SampleFailed,
    Platform(String),
}

impl std::fmt::Display for ScreenColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => f.write_str("screen color picker is already active"),
            Self::Unavailable => f.write_str("screen color picker is unavailable"),
            Self::SampleFailed => f.write_str("could not read the selected screen pixel"),
            Self::Platform(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for ScreenColorError {}

/// Windows 10/11 使用与 dynamic_color 1.9.0 相同的用户强调色。
/// 仅在启动、系统主题变化或窗口重新激活时查询，不在绘制循环中读注册表。
/// https://github.com/material-foundation/flutter-packages/tree/main/packages/dynamic_color
#[cfg(all(windows, feature = "native"))]
pub fn system_accent_rgb() -> Option<[u8; 3]> {
    use windows_sys::{
        Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        core::w,
    };
    let read = |path, name| {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // Both strings are static UTF-16 literals. Only a DWORD may be written.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path,
                name,
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };
        (status == 0).then_some(value.to_le_bytes())
    };
    if let Some([r, g, b, _]) = read(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
        w!("AccentColorMenu"),
    ) {
        return Some([r, g, b]);
    }
    read(
        w!(r"Software\Microsoft\Windows\DWM"),
        w!("ColorizationColor"),
    )
    .map(|[b, g, r, _]| [r, g, b])
}

#[cfg(not(all(windows, feature = "native")))]
pub fn system_accent_rgb() -> Option<[u8; 3]> {
    None
}

/// `Ok(None)` 表示取消，`Ok(Some(argb))` 是单个不透明 sRGB 像素。
pub type ScreenColorResult = Result<Option<u32>, ScreenColorError>;

#[cfg(all(target_os = "windows", feature = "screen-color-picker"))]
mod windows;

#[cfg(all(target_os = "windows", feature = "screen-color-picker"))]
pub use windows::ScreenColorPicker;

#[cfg(not(all(target_os = "windows", feature = "screen-color-picker")))]
#[derive(Default)]
pub struct ScreenColorPicker;

#[cfg(not(all(target_os = "windows", feature = "screen-color-picker")))]
impl ScreenColorPicker {
    pub fn new() -> Self {
        Self
    }
    pub fn available(&self) -> bool {
        false
    }
    pub fn begin(&mut self) -> Result<(), ScreenColorError> {
        Err(ScreenColorError::Unavailable)
    }
    pub fn poll(&mut self) -> Option<ScreenColorResult> {
        None
    }
    pub fn cancel(&mut self) -> Result<(), ScreenColorError> {
        Ok(())
    }
}
