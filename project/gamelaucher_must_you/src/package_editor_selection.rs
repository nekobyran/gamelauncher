//! File selection, target constraints and per-package entry discovery.
use super::*;
use crate::package_editor::title_from_game_path;

impl PackageEditorUi {
    pub(super) fn sync_identity(&mut self) {
        if !self.id_edited {
            let title = self.title.trim();
            // Show the original editor's general proposal before selection.
            // Once a source is bound it must fit the actual Wine installation.
            let glibc = !self.source_path.trim().is_empty()
                && self.target_platform == RuntimePlatform::Android
                && self.abi == AndroidAbi::Arm64V8a
                && self.runtime.wine_compatibility_layer == "wine9.2-glibc";
            self.application_id = suggested_application_id(
                if title.is_empty() { "game" } else { title },
                self.engine,
                glibc,
            );
        }
    }

    pub(super) fn sync_target(&mut self) {
        if self.engine.uses_wine_compatibility_runtime() {
            if self.abi.windows_runtime_min_sdk().is_none() {
                self.abi = AndroidAbi::Arm64V8a;
            }
            let floor = self.abi.windows_runtime_min_sdk().unwrap_or(29);
            if self
                .min_sdk
                .parse::<i32>()
                .map_or(true, |value| value < floor)
            {
                self.min_sdk = floor.to_string();
            }
            if self.abi == AndroidAbi::Arm64V8a && self.runtime.wine_direct_x_mode == "wined3d" {
                self.runtime.wine_graphics_driver = "virgl".into();
                self.runtime.wine_compatibility_layer = "wine9.2-glibc".into();
                self.runtime.wine_display_renderer = "gl".into();
            } else if self.abi == AndroidAbi::ArmeabiV7a {
                self.runtime.wine_compatibility_layer = "wine9.2-legacy".into();
                if self.runtime.wine_graphics_driver != "system-vulkan" {
                    self.runtime.wine_graphics_driver = "virgl".into();
                    self.runtime.wine_direct_x_mode = "wined3d".into();
                    self.runtime.wine_display_renderer = "gl".into();
                }
            }
        }
        self.sync_identity();
    }

    pub(super) fn choose_source(&mut self, value: String, engine: GameEngineType) {
        // The selected file may have disappeared while the engine step was
        // open. A stale selection must not silently become its parent folder.
        let (path, kind) = match crate::package_editor::selected_game_source(&value) {
            Ok(selected) => selected,
            Err(error) => {
                self.message = Some(error.message);
                return;
            }
        };
        if kind.is_file()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
        {
            self.archive = Some((path, engine));
            self.ask_confirmation();
            return;
        }
        let directory = if kind.is_dir() {
            path.clone()
        } else {
            let Some(parent) = path.parent() else {
                self.message = Some("找不到游戏所在目录".into());
                return;
            };
            parent.to_owned()
        };
        let explicit = kind.is_file().then(|| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        self.apply_source(path.to_string_lossy().into_owned(), directory, explicit, engine);
    }

    fn apply_source(
        &mut self,
        value: String,
        directory: PathBuf,
        explicit: Option<String>,
        engine: GameEngineType,
    ) {
        // Only commit the new engine after selection and any ZIP extraction
        // succeed. Cancelling an archive must leave the existing job intact.
        self.engine = engine;
        self.variant = None;
        self.message = None;
        self.start_file = explicit.unwrap_or_default();
        if !self.title_edited {
            self.title = title_from_game_path(&directory);
        }
        self.source_path = value;
        self.package_path = directory.to_string_lossy().into_owned();
        self.sync_target();
        self.reload_candidates();
    }

    pub(super) fn extract_archive(&mut self) {
        let Some((path, engine)) = self.archive.take() else {
            return;
        };
        let (sender, rx) = mpsc::channel();
        let storage = PathBuf::from(&self.output_root).join("import");
        let job = thread::Builder::new()
            .name("package-archive".into())
            .spawn(move || {
                let result = crate::official_game_download::extract_zip_for_import(&path, &storage)
                    .map(|root| (path.to_string_lossy().into_owned(), root, engine));
                let _ = sender.send(result);
            });
        match job {
            Ok(_) => self.unpack = Some(rx),
            Err(e) => self.message = Some(format!("无法开始解压 {e}")),
        }
    }

    pub(super) fn reload_candidates(&mut self) {
        self.candidates.clear();
        self.scan = None;
        if self.package_path.is_empty() {
            self.start_file.clear();
            return;
        }
        let directory = PathBuf::from(&self.package_path);
        let engine = self.engine;
        let (sender, rx) = mpsc::channel();
        let job = thread::Builder::new()
            .name("package-entries".into())
            .spawn(move || {
                let _ = sender.send(scan_package_source(&directory, engine));
            });
        match job {
            Ok(_) => self.scan = Some(rx),
            Err(e) => self.message = Some(format!("启动入口扫描失败 {e}")),
        }
    }

    pub(super) fn poll_files(&mut self) -> bool {
        if let Some(unpack) = self.unpack.as_ref() {
            let result = match unpack.try_recv() {
                Ok(value) => value,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => Err("解压任务意外中止".into()),
            };
            self.unpack = None;
            match result {
                Ok((source, root, engine)) => {
                    match crate::package_editor::resolve_package_source(&source, &root.to_string_lossy()) {
                        Ok(paths) => self.apply_source(
                            paths.selected_game_source_path,
                            PathBuf::from(paths.selected_game_staging_path),
                            None,
                            engine,
                        ),
                        Err(error) => self.message = Some(error.message),
                    }
                }
                Err(message) => self.message = Some(message),
            }
            return true;
        }
        let Some(scan) = self.scan.as_ref() else {
            return false;
        };
        let result = match scan.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("扫描任务意外中止".into()),
        };
        self.scan = None;
        match result {
            Err(message) => self.message = Some(message),
            Ok(scan) => {
                let mut candidates = scan.files;
                if self.variant.is_none() {
                    self.variant = scan.variant;
                }
                let wine = self.engine.uses_wine_compatibility_runtime()
                    && self.target_platform == RuntimePlatform::Android;
                if wine {
                    candidates.retain(|path| path.to_ascii_lowercase().ends_with(".exe"));
                }
                if !self.start_file.is_empty()
                    && (!wine || self.start_file.to_ascii_lowercase().ends_with(".exe"))
                    && Path::new(&self.package_path)
                        .join(&self.start_file)
                        .is_file()
                {
                    if !candidates.contains(&self.start_file) {
                        candidates.insert(0, self.start_file.clone());
                    }
                } else {
                    self.start_file = candidates.first().cloned().unwrap_or_default();
                }
                self.candidates = candidates;
            }
        }
        true
    }

    pub(super) fn choose(&mut self, id: &str, value: String) {
        self.message = None;
        match id {
            "package-editor-engine" => {
                if let Some(engine) = GameEngineType::from_id(&value) {
                    self.engine = engine;
                    self.variant = None;
                    self.start_file.clear();
                    self.sync_target();
                    self.reload_candidates();
                }
            }
            "package-editor-target" | "package-editor-target-platform" => {
                if let Some(platform) = platform_from_id(&value) {
                    self.target_platform = platform;
                    self.sync_target();
                    self.reload_candidates();
                }
            }
            "package-editor-abi" => {
                if let Some(abi) = AndroidAbi::parse_user_value(&value) {
                    self.abi = abi;
                    self.sync_target();
                }
            }
            "package-editor-start-file" => self.start_file = value,
            "package-editor-runtime-variant" => self.variant = GameRuntimeVariant::from_id(&value),
            "package-editor-keymap" => {
                self.profile = self.profiles.iter().position(|p| p.id == value)
            }
            _ => {
                self.choose_runtime(id, value);
                if id == "package-editor-wine-graphics-driver" {
                    self.sync_identity();
                }
            }
        }
    }
}
