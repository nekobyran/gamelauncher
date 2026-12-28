//! Typed plugin discovery and the first-party preferences adapter.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;
use ui_flutterdesign::theme::{
    AppAppearancePalette, AppAppearancePreferences, AppTextScalePreferences,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum Capability {
    Available,
    PermissionDenied(String),
    Unsupported(String),
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub api: u32,
    pub version: String,
    pub platforms: BTreeMap<String, String>,
}

pub trait Plugin {
    type Request;
    type Response;
    type Error;

    fn manifest(&self) -> PluginManifest;
    fn capability(&self) -> Capability;
    fn call(&mut self, command: Self::Request) -> Result<Self::Response, Self::Error>;
}

#[derive(Debug, Error)]
pub enum PreferencesError {
    #[error("preferences file {path}: {error}")]
    Io { path: PathBuf, error: io::Error },
    #[error("preferences data {path}: {error}")]
    Data {
        path: PathBuf,
        error: serde_json::Error,
    },
}

#[derive(Clone, Debug)]
pub struct Preferences {
    path: PathBuf,
}

impl Preferences {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Keep the app's text scale separate from the host settings document.
    pub fn text_scale_store(&self) -> Self {
        Self::new(
            self.path
                .with_file_name(format!("{}.json", AppTextScalePreferences::KEY)),
        )
    }

    pub fn load_text_scale(
        &self,
        scale: &mut AppTextScalePreferences,
    ) -> Result<bool, PreferencesError> {
        let Some(token) = scale.ensure_loaded() else {
            return Ok(false);
        };
        match self.text_scale_store().load::<f64>() {
            Ok(value) => Ok(scale.apply_loaded(token, value)),
            Err(error) => {
                scale.load_failed();
                Err(error)
            }
        }
    }

    pub fn save_text_scale(
        &self,
        scale: &mut AppTextScalePreferences,
        value: f64,
    ) -> Result<(), PreferencesError> {
        self.text_scale_store().save(&scale.commit(value))
    }

    pub fn appearance_store(&self) -> Self {
        Self::new(
            self.path
                .with_file_name(format!("{}.json", AppAppearancePreferences::KEY)),
        )
    }

    pub fn load_appearance(
        &self,
        appearance: &mut AppAppearancePreferences,
    ) -> Result<bool, PreferencesError> {
        let revision = appearance.revision();
        let Some(palette) = self.appearance_store().load::<AppAppearancePalette>()? else {
            return Ok(false);
        };
        Ok(appearance.apply_loaded(revision, palette))
    }

    /// Publish first. The exclusive borrow orders writes, and save syncs and
    /// replaces the file before returning. Callers can retry a failed write.
    pub fn save_appearance(
        &self,
        appearance: &mut AppAppearancePreferences,
        palette: AppAppearancePalette,
    ) -> Result<(), PreferencesError> {
        appearance.set_palette(palette);
        self.appearance_store().save(&palette)
    }

    pub fn load<T: DeserializeOwned>(&self) -> Result<Option<T>, PreferencesError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(self.io_error(error)),
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| self.data_error(error))
    }

    pub fn save<T: Serialize>(&self, value: &T) -> Result<(), PreferencesError> {
        use io::Write;
        let bytes = serde_json::to_vec_pretty(value).map_err(|error| self.data_error(error))?;
        let directory = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory).map_err(|error| self.io_error(error))?;
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| self.io_error(error))?;
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|error| self.io_error(error))?;
        file.persist(&self.path)
            .map_err(|error| self.io_error(error.error))?;
        Ok(())
    }

    fn io_error(&self, error: io::Error) -> PreferencesError {
        PreferencesError::Io {
            path: self.path.clone(),
            error,
        }
    }

    fn data_error(&self, error: serde_json::Error) -> PreferencesError {
        PreferencesError::Data {
            path: self.path.clone(),
            error,
        }
    }
}

#[derive(Clone, Debug)]
pub enum PreferencesRequest {
    Read,
    Write(serde_json::Value),
}

impl Plugin for Preferences {
    type Request = PreferencesRequest;
    type Response = Option<serde_json::Value>;
    type Error = PreferencesError;

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "preferences".to_owned(),
            api: 1,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            platforms: ["windows", "linux", "macos"]
                .map(|p| (p.to_owned(), "native".to_owned()))
                .into(),
        }
    }

    fn capability(&self) -> Capability {
        if cfg!(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        )) {
            Capability::Available
        } else {
            Capability::Unsupported("desktop preference file adapter".to_owned())
        }
    }

    fn call(&mut self, command: Self::Request) -> Result<Self::Response, Self::Error> {
        match command {
            PreferencesRequest::Read => self.load(),
            PreferencesRequest::Write(value) => self.save(&value).map(|()| None),
        }
    }
}

pub fn desktop_preferences() -> Option<Preferences> {
    let location = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|p| p.join("Library/Application Support"))
    } else if cfg!(target_os = "linux") {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join(".config"))
            })
    } else {
        None
    };
    location.map(|directory| Preferences::new(directory.join("RustUI/settings.json")))
}
