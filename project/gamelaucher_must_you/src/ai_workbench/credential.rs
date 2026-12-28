//! Platform protection for the AI credential, isolated from translation profiles.

#[cfg(target_os = "windows")]
pub(super) fn protect(plain: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(plain, true)
}

#[cfg(target_os = "windows")]
pub(super) fn unprotect(encrypted: &[u8]) -> Result<Vec<u8>, ()> {
    dpapi(encrypted, false)
}

#[cfg(target_os = "android")]
pub(super) fn protect(plain: &[u8]) -> Result<Vec<u8>, ()> {
    crate::android_host::workbench_credential(plain, true).map_err(|_| ())
}

#[cfg(target_os = "android")]
pub(super) fn unprotect(encrypted: &[u8]) -> Result<Vec<u8>, ()> {
    crate::android_host::workbench_credential(encrypted, false).map_err(|_| ())
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub(super) fn protect(_plain: &[u8]) -> Result<Vec<u8>, ()> {
    Err(())
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
pub(super) fn unprotect(_encrypted: &[u8]) -> Result<Vec<u8>, ()> {
    Err(())
}

#[cfg(target_os = "windows")]
fn dpapi(input: &[u8], encrypt: bool) -> Result<Vec<u8>, ()> {
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            description: *const u16,
            optional_entropy: *const DataBlob,
            reserved: *mut core::ffi::c_void,
            prompt: *const core::ffi::c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            description: *mut *mut u16,
            optional_entropy: *const DataBlob,
            reserved: *mut core::ffi::c_void,
            prompt: *const core::ffi::c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }
    let input_blob = DataBlob {
        cb_data: u32::try_from(input.len()).map_err(|_| ())?,
        pb_data: input.as_ptr().cast_mut(),
    };
    let mut output = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input_blob,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0x1,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input_blob,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                0x1,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pb_data.is_null() {
        return Err(());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(output.pb_data.cast());
    }
    Ok(bytes)
}
