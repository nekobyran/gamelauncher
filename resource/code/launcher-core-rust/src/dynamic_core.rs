use crate::engine_contract::{EngineError, EngineErrorCode, DYNAMIC_CORE_ABI_VERSION};
use libloading::{Library, Symbol};
use std::path::{Path, PathBuf};

type AbiVersionFn = unsafe extern "C" fn() -> u32;

pub struct DynamicCoreHandle {
    _library: Library,
    path: PathBuf,
    abi_version: u32,
}

impl DynamicCoreHandle {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        Self::load_with_expected_abi(path, DYNAMIC_CORE_ABI_VERSION)
    }

    pub fn load_with_expected_abi(
        path: impl AsRef<Path>,
        expected_abi: u32,
    ) -> Result<Self, EngineError> {
        let path = path.as_ref();
        let library = unsafe { Library::new(path) }.map_err(|error| {
            EngineError::new(
                EngineErrorCode::DynamicLoad,
                format!("failed to load dynamic core {}: {error}", path.display()),
            )
        })?;
        let actual_abi = unsafe {
            let symbol: Symbol<AbiVersionFn> = library
                .get(b"gamelaucher_dynamic_core_abi_version\0")
                .map_err(|error| {
                    EngineError::new(
                        EngineErrorCode::MissingSymbol,
                        format!(
                            "dynamic core {} lacks gamelaucher_dynamic_core_abi_version: {error}",
                            path.display()
                        ),
                    )
                })?;
            symbol()
        };
        if actual_abi != expected_abi {
            return Err(EngineError::new(
                EngineErrorCode::AbiMismatch,
                format!(
                    "dynamic core {} ABI {} does not match expected {}",
                    path.display(),
                    actual_abi,
                    expected_abi
                ),
            ));
        }
        Ok(Self {
            _library: library,
            path: path.to_path_buf(),
            abi_version: actual_abi,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub const fn abi_version(&self) -> u32 {
        self.abi_version
    }
}
