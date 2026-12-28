use std::fmt;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClipboardWriteId(pub u64);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClipboardWriteError {
    Unavailable,
    Failed(String),
}

impl fmt::Display for ClipboardWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("the system clipboard is unavailable"),
            Self::Failed(error) => write!(f, "clipboard write failed ({error})"),
        }
    }
}

impl std::error::Error for ClipboardWriteError {}

/// Read plain text on an explicit desktop paste action. Do not poll the clipboard.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub fn read_clipboard_text() -> Result<String, arboard::Error> {
    arboard::Clipboard::new()?.get_text()
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) fn write_desktop(
    clipboard: &mut Option<arboard::Clipboard>,
    text: String,
) -> Result<(), ClipboardWriteError> {
    // On X11, the selection remains available while our connection owns it.
    let clipboard = match clipboard {
        Some(clipboard) => clipboard,
        None => clipboard.insert(arboard::Clipboard::new().map_err(desktop_error)?),
    };
    clipboard.set_text(text).map_err(desktop_error)
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn desktop_error(error: arboard::Error) -> ClipboardWriteError {
    match error {
        arboard::Error::ClipboardNotSupported => ClipboardWriteError::Unavailable,
        other => ClipboardWriteError::Failed(other.to_string()),
    }
}

#[cfg(target_os = "android")]
pub(crate) fn write_android(
    app: &crate::AndroidApp,
    text: &str,
) -> Result<(), ClipboardWriteError> {
    use jni::objects::JValue;
    crate::android_ime::with_activity(app, |env, activity| {
        let service = env.new_string("clipboard")?;
        let manager = env
            .call_method(
                activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&service)],
            )?
            .l()?;
        if manager.is_null() {
            return Ok(false);
        }
        let label = env.new_string("Must You")?;
        let text = env.new_string(text)?;
        let clip = env
            .call_static_method(
                "android/content/ClipData",
                "newPlainText",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                &[JValue::Object(&label), JValue::Object(&text)],
            )?
            .l()?;
        env.call_method(
            &manager,
            "setPrimaryClip",
            "(Landroid/content/ClipData;)V",
            &[JValue::Object(&clip)],
        )?;
        Ok(true)
    })
    .map_err(ClipboardWriteError::Failed)
    .and_then(|written| {
        written
            .then_some(())
            .ok_or(ClipboardWriteError::Unavailable)
    })
}

#[cfg(target_os = "ios")]
pub(crate) fn write_ios(text: &str) -> Result<(), ClipboardWriteError> {
    objc2::MainThreadMarker::new().ok_or(ClipboardWriteError::Unavailable)?;
    let pasteboard = objc2_ui_kit::UIPasteboard::generalPasteboard();
    let text = objc2_foundation::NSString::from_str(text);
    // The event loop is on the main thread and this call owns its string.
    unsafe { pasteboard.setString(Some(&text)) };
    Ok(())
}

#[cfg(target_family = "wasm")]
pub(crate) fn write_web(
    text: &str,
    completed: impl FnOnce(Result<(), ClipboardWriteError>) + 'static,
) {
    let Some(window) = web_sys::window() else {
        completed(Err(ClipboardWriteError::Unavailable));
        return;
    };
    let clipboard = window.navigator().clipboard();
    if clipboard.is_undefined() || clipboard.is_null() {
        completed(Err(ClipboardWriteError::Unavailable));
        return;
    }
    // Start the operation in the input callback, while browser activation is valid.
    let write = clipboard.write_text(text);
    wasm_bindgen_futures::spawn_local(async move {
        let result = wasm_bindgen_futures::JsFuture::from(write)
            .await
            .map(|_| ())
            .map_err(|_| ClipboardWriteError::Failed("browser denied the clipboard write".into()));
        completed(result);
    });
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::write_desktop;
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
    };

    #[test]
    #[ignore = "writes to a disposable, externally verified Win32 window station"]
    fn writes_text_in_isolated_station() {
        let expected = std::env::var("MUST_YOU_CLIPBOARD_TEST_STATION")
            .expect("the isolation harness must supply its station name");
        let mut name = [0_u16; 256];
        let mut needed = 0;
        // The station handle is borrowed from the process and the output buffer
        // remains valid for the duration of the Win32 call.
        let read = unsafe {
            let station = GetProcessWindowStation();
            assert!(!station.is_null(), "the process must have a window station");
            GetUserObjectInformationW(
                station,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                std::mem::size_of_val(&name) as u32,
                &mut needed,
            )
        };
        assert_ne!(read, 0, "could not verify the process window station");
        let length = name
            .iter()
            .position(|unit| *unit == 0)
            .expect("station name terminator");
        let actual = String::from_utf16(&name[..length]).expect("UTF-16 station name");
        assert_eq!(actual, expected);
        assert!(
            !actual.eq_ignore_ascii_case("WinSta0"),
            "never write the user's clipboard"
        );
        write_desktop(&mut None, "Must You clipboard probe\n跨端🧪".into()).unwrap();
    }
}
