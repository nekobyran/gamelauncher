//! Offline file operations from Flutter's LocalVisionModelRuntime.
//! The model catalogue is fixed. No manifest can supply an executable command.
use crate::runtime_component_manager::InstallProgress;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[cfg(not(windows))]
pub(crate) fn run_local_model(
    _support_root: &Path,
    _component_id: &str,
    _inputs: &[PathBuf],
    _output: Option<&Path>,
    _cancel: &AtomicBool,
    _progress: impl FnMut(InstallProgress),
) -> Result<String, String> {
    Err("这两个离线模型套件仅支持 Windows x64。".into())
}

#[cfg(windows)]
mod catalog;
#[cfg(windows)]
mod inference;
#[cfg(windows)]
pub(crate) use inference::run_local_model;

#[cfg(windows)]
struct Suite {
    executable: &'static str,
    working_directory: &'static str,
    files: &'static [(&'static str, &'static str)],
}
