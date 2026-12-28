//! Per-profile API credentials protected with DPAPI or AndroidKeyStore.
//! Platforms without a secure store fail explicitly instead of writing plaintext secrets.

use std::{collections::BTreeMap, fs, path::PathBuf};

use crate::state::app_data_dir;

#[derive(Clone, Debug)]
pub struct TranslationSecretStore {
    path: PathBuf,
}

impl TranslationSecretStore {
    pub fn default_store() -> Self {
        Self {
            path: app_data_dir().join("translation-secrets.json"),
        }
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn read_api_key(&self, profile_id: &str) -> Result<Option<String>, String> {
        let values = self.load()?;
        let Some(encoded) = values.get(profile_id) else {
            return Ok(None);
        };
        let encrypted = decode_hex(encoded)?;
        let plain = unprotect(profile_id, &encrypted)?;
        String::from_utf8(plain)
            .map(Some)
            .map_err(|_| "已保存的 API 凭据不是有效的 UTF-8。".into())
    }

    pub fn write_api_key(&self, profile_id: &str, credential: &str) -> Result<(), String> {
        if credential.trim().is_empty() {
            return Ok(());
        }
        let encrypted = protect(profile_id, credential.as_bytes())?;
        let mut values = self.load()?;
        values.insert(profile_id.to_owned(), encode_hex(&encrypted));
        self.save(&values)
    }

    pub fn delete_api_key(&self, profile_id: &str) -> Result<(), String> {
        let mut values = self.load()?;
        if values.remove(profile_id).is_some() {
            self.save(&values)?;
        }
        Ok(())
    }

    fn load(&self) -> Result<BTreeMap<String, String>, String> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let bytes = fs::read(&self.path).map_err(|error| format!("无法读取凭据文件：{error}"))?;
        serde_json::from_slice(&bytes).map_err(|_| "凭据文件格式无效。".into())
    }

    fn save(&self, values: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("无法创建凭据目录：{error}"))?;
        }
        let bytes = serde_json::to_vec_pretty(values)
            .map_err(|error| format!("无法编码凭据文件：{error}"))?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, bytes).map_err(|error| format!("无法写入凭据文件：{error}"))?;
        fs::rename(&temporary, &self.path).map_err(|error| format!("无法替换凭据文件：{error}"))
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err("已保存的 API 凭据格式无效。".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&text[index..index + 2], 16)
                .map_err(|_| "已保存的 API 凭据格式无效。".into())
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn protect(_profile: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(plain, true)
}

#[cfg(target_os = "windows")]
fn unprotect(_profile: &str, encrypted: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(encrypted, false)
}

#[cfg(target_os = "android")]
fn protect(profile: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    crate::android_host::translation_credential(profile, plain, true)
}

#[cfg(target_os = "android")]
fn unprotect(profile: &str, encrypted: &[u8]) -> Result<Vec<u8>, String> {
    crate::android_host::translation_credential(profile, encrypted, false)
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn protect(_profile: &str, _plain: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前平台尚未接入系统安全存储，无法保存 API 凭据。".into())
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn unprotect(_profile: &str, _encrypted: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前平台尚未接入系统安全存储，无法读取 API 凭据。".into())
}

#[cfg(target_os = "windows")]
fn dpapi(input: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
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
        cb_data: u32::try_from(input.len()).map_err(|_| "API 凭据过长。".to_owned())?,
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
        return Err("Windows 系统安全存储未能处理 API 凭据。".into());
    }
    let result =
        unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(output.pb_data.cast());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_preserves_binary_blob() {
        let bytes = [0, 1, 15, 16, 127, 128, 255];
        assert_eq!(decode_hex(&encode_hex(&bytes)).unwrap(), bytes);
        assert!(decode_hex("0").is_err());
        assert!(decode_hex("zz").is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn dpapi_round_trip_does_not_store_plaintext() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("must-you-secret-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let store = TranslationSecretStore::at(root.join("secrets.json"));
        store
            .write_api_key("profile-one", "sk-test-not-a-real-key")
            .unwrap();
        let raw = std::fs::read_to_string(root.join("secrets.json")).unwrap();
        assert!(!raw.contains("sk-test-not-a-real-key"));
        assert_eq!(
            store.read_api_key("profile-one").unwrap().as_deref(),
            Some("sk-test-not-a-real-key")
        );
        store.delete_api_key("profile-one").unwrap();
        assert_eq!(store.read_api_key("profile-one").unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
