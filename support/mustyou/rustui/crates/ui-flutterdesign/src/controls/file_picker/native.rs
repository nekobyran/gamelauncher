//! Native read-only implementation of FlutterDesign's `IoAppFileBrowserPlatform`.
//! `list_directory` follows the source's metadata/stat behavior but never opens
//! file contents. Execute requests off the UI thread.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{AppFileBrowserPlatform, AppFileEntry, AppPlatformError};

#[derive(Clone, Copy, Debug, Default)]
pub struct IoAppFileBrowserPlatform;

fn io_error(error: io::Error) -> AppPlatformError {
    AppPlatformError {
        code: format!("{:?}", error.kind()),
        // std::io::Error contains the OS error, not the requested path.
        message: error.to_string(),
    }
}

fn readable(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    match fs::read_dir(path) {
        Ok(mut directory) => directory.next().is_none_or(|entry| entry.is_ok()),
        Err(_) => false,
    }
}

fn string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn epoch_seconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).ok(),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).ok()?;
            seconds
                .checked_add(if duration.subsec_nanos() != 0 { 1 } else { 0 })?
                .checked_neg()
        }
    }
}

impl AppFileBrowserPlatform for IoAppFileBrowserPlatform {
    fn initial_directory(&mut self) -> Result<String, AppPlatformError> {
        #[cfg(target_os = "android")]
        for candidate in ["/storage/emulated/0", "/sdcard"] {
            if readable(Path::new(candidate)) {
                return Ok(candidate.into());
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(candidate) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            let path = PathBuf::from(candidate);
            if readable(&path) {
                return Ok(string(&path));
            }
        }
        if let Some(candidate) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let path = PathBuf::from(candidate);
            if readable(&path) {
                return Ok(string(&path));
            }
        }
        std::env::current_dir()
            .map(|path| string(&path))
            .map_err(io_error)
    }

    fn root_directories(&mut self) -> Result<Vec<String>, AppPlatformError> {
        let mut roots = Vec::new();
        #[cfg(target_os = "windows")]
        for letter in b'A'..=b'Z' {
            let path = format!("{}:\\", char::from(letter));
            if readable(Path::new(&path)) {
                roots.push(path);
            }
        }
        #[cfg(target_os = "android")]
        for path in ["/storage/emulated/0", "/sdcard", "/storage"] {
            if readable(Path::new(path)) && !roots.iter().any(|root| root == path) {
                roots.push(path.to_owned());
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "android")))]
        roots.push("/".to_owned());

        let current = std::env::current_dir().map_err(io_error)?;
        for path in [std::env::temp_dir(), current] {
            let value = string(&path);
            if readable(&path) && !roots.contains(&value) {
                roots.push(value);
            }
        }
        let initial = self.initial_directory()?;
        if !roots.contains(&initial) {
            roots.push(initial);
        }
        Ok(roots)
    }

    fn list_directory(&mut self, path: &str) -> Result<Vec<AppFileEntry>, AppPlatformError> {
        let directory = fs::read_dir(path).map_err(io_error)?;
        let mut entries = Vec::new();
        for item in directory {
            let item = item.map_err(io_error)?;
            let path = item.path();
            // A row can disappear while listing, as in the Dart implementation.
            let metadata = match fs::metadata(&path) {
                Ok(stat) => stat,
                Err(_) => continue,
            };
            entries.push(AppFileEntry {
                path: string(&path),
                name: item.file_name().to_string_lossy().into_owned(),
                is_directory: metadata.is_dir(),
                size: metadata.is_file().then_some(metadata.len()),
                modified: metadata.modified().ok().and_then(epoch_seconds),
            });
        }
        entries.sort_by(|a, b| {
            b.is_directory
                .cmp(&a.is_directory)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    fn parent_directory(&mut self, path: &str) -> Result<Option<String>, AppPlatformError> {
        let current = Path::new(path);
        let Some(parent) = current.parent() else {
            return Ok(None);
        };
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        Ok((parent != current).then(|| string(parent)))
    }
}
