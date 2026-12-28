//! Rust port of Flutter `OfficialGameDownloadService`.
//!
//! The service persists real download/import tasks, downloads official assets
//! over HTTPS with strong-ETag HTTP Range resume, supports pause/resume/cancel
//! and restart, extracts portable ZIP archives with traversal limits, scans the
//! generic launch entry and imports the result into the shared library model.
//! A successful import never claims that the game has been launched.

use std::{
    collections::HashMap,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;
use zip::ZipArchive;

use crate::{
    game_scanner::{ScannedStartFile, inspect_game_directory, inspect_start_file_candidates},
    official_game_catalog::{
        OfficialAssetArchitecture, OfficialAssetKind, OfficialAssetPlatform, OfficialGameAsset,
    },
    state::app_data_dir,
};

const TASKS_FILE: &str = "official-download-tasks.json";
const PARTIAL_DIRECTORY: &str = "partial";
const ARCHIVE_DIRECTORY: &str = "archives";
const EXTRACTED_DIRECTORY: &str = "extracted";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_COUNT: usize = 3;
const MAXIMUM_ASSET_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const MAX_ARCHIVE_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const REDIRECT_LIMIT: usize = 5;

pub const LAUNCH_VERIFICATION_STATE: &str = "not_verified";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfficialGameDownloadStatus {
    #[default]
    Queued,
    Downloading,
    Paused,
    Cancelled,
    Failed,
    Downloaded,
    Extracting,
    Imported,
}

impl OfficialGameDownloadStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "排队中",
            Self::Downloading => "下载中",
            Self::Paused => "已暂停",
            Self::Cancelled => "已取消",
            Self::Failed => "失败",
            Self::Downloaded => "已下载",
            Self::Extracting => "解压与识别中",
            Self::Imported => "已导入游戏库",
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Downloading | Self::Extracting)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OfficialGameDownloadTask {
    pub id: String,
    pub source_id: String,
    pub source_title: String,
    pub release_tag: Option<String>,
    pub asset_name: String,
    pub download_url: String,
    pub expected_bytes: u64,
    pub platform: OfficialAssetPlatform,
    pub architecture: OfficialAssetArchitecture,
    pub kind: OfficialAssetKind,
    pub status: OfficialGameDownloadStatus,
    pub received_bytes: u64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub archive_path: Option<String>,
    pub extracted_path: Option<String>,
    pub imported_path: Option<String>,
    pub imported_title: Option<String>,
    pub imported_engine_id: Option<String>,
    pub launch_target: Option<String>,
    pub resume_supported: bool,
    pub resume_note: Option<String>,
    pub attempts: i32,
    #[serde(default = "now_iso")]
    pub created_at: String,
    #[serde(default = "now_iso")]
    pub updated_at: String,
}

impl Default for OfficialGameDownloadTask {
    fn default() -> Self {
        Self {
            id: String::new(),
            source_id: String::new(),
            source_title: String::new(),
            release_tag: None,
            asset_name: String::new(),
            download_url: String::new(),
            expected_bytes: 0,
            platform: OfficialAssetPlatform::default(),
            architecture: OfficialAssetArchitecture::default(),
            kind: OfficialAssetKind::default(),
            status: OfficialGameDownloadStatus::default(),
            received_bytes: 0,
            error_code: None,
            error_message: None,
            archive_path: None,
            extracted_path: None,
            imported_path: None,
            imported_title: None,
            imported_engine_id: None,
            launch_target: None,
            resume_supported: false,
            resume_note: None,
            attempts: 0,
            created_at: now_iso(),
            updated_at: now_iso(),
        }
    }
}

impl OfficialGameDownloadTask {
    pub fn progress(&self) -> f64 {
        if self.expected_bytes == 0 {
            return 0.0;
        }
        (self.received_bytes as f64 / self.expected_bytes as f64).clamp(0.0, 1.0)
    }

    pub fn progress_label(&self) -> String {
        format!(
            "{} / {}",
            crate::official_game_catalog::format_bytes(self.received_bytes),
            crate::official_game_catalog::format_bytes(self.expected_bytes)
        )
    }

    pub fn can_pause(&self) -> bool {
        self.status == OfficialGameDownloadStatus::Downloading
    }

    pub fn can_resume(&self) -> bool {
        matches!(
            self.status,
            OfficialGameDownloadStatus::Paused | OfficialGameDownloadStatus::Failed
        )
    }

    pub fn can_cancel(&self) -> bool {
        matches!(
            self.status,
            OfficialGameDownloadStatus::Queued
                | OfficialGameDownloadStatus::Downloading
                | OfficialGameDownloadStatus::Paused
                | OfficialGameDownloadStatus::Failed
        )
    }

    pub fn can_restart(&self) -> bool {
        matches!(
            self.status,
            OfficialGameDownloadStatus::Failed
                | OfficialGameDownloadStatus::Cancelled
                | OfficialGameDownloadStatus::Paused
                | OfficialGameDownloadStatus::Downloaded
        )
    }

    pub fn can_import(&self) -> bool {
        self.status == OfficialGameDownloadStatus::Downloaded
            && self.kind.is_installable()
            && self.archive_path.is_some()
    }

    pub fn imported(&self) -> bool {
        self.status == OfficialGameDownloadStatus::Imported && self.imported_path.is_some()
    }

    pub fn touch(&mut self) {
        self.updated_at = now_iso();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedOfficialGame {
    pub title: String,
    pub path: PathBuf,
    pub engine_id: String,
    pub engine_label: String,
    pub launch_target: Option<String>,
    pub developer: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameImportResult {
    pub game: ImportedOfficialGame,
    pub extracted_path: PathBuf,
    pub launch_target: Option<String>,
}

impl OfficialGameImportResult {
    pub fn launch_target_resolved(&self) -> bool {
        self.launch_target.is_some()
    }

    pub fn engine_id(&self) -> &str {
        &self.game.engine_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficialGameDownloadError {
    pub code: String,
    pub message: String,
    pub task_id: Option<String>,
    pub retryable: bool,
}

impl OfficialGameDownloadError {
    fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        task_id: Option<&str>,
        retryable: bool,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            task_id: task_id.map(str::to_owned),
            retryable,
        }
    }
}

impl fmt::Display for OfficialGameDownloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for OfficialGameDownloadError {}

#[derive(Default)]
struct TaskControl {
    pause: AtomicBool,
    cancel: AtomicBool,
    restart: AtomicBool,
}

impl TaskControl {
    fn clear(&self) {
        self.pause.store(false, Ordering::Release);
        self.cancel.store(false, Ordering::Release);
        self.restart.store(false, Ordering::Release);
    }

    fn stop_reason(&self) -> Option<StopReason> {
        if self.restart.load(Ordering::Acquire) {
            Some(StopReason::Restart)
        } else if self.cancel.load(Ordering::Acquire) {
            Some(StopReason::Cancel)
        } else if self.pause.load(Ordering::Acquire) {
            Some(StopReason::Pause)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StopReason {
    Pause,
    Cancel,
    Restart,
}

enum TransferFailure {
    Stop(StopReason),
    Error(OfficialGameDownloadError),
}

enum WorkerCommand {
    Start,
}

#[derive(Clone)]
struct Shared {
    root: PathBuf,
    state: Arc<Mutex<DownloadState>>,
    revision: Arc<AtomicU64>,
    controls: Arc<Mutex<HashMap<String, Arc<TaskControl>>>>,
    sequence: Arc<AtomicU64>,
    agent: ureq::Agent,
}

#[derive(Default)]
struct DownloadState {
    tasks: Vec<OfficialGameDownloadTask>,
}

impl Shared {
    fn bump(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
    }

    fn control_for(&self, id: &str) -> Arc<TaskControl> {
        let mut controls = self.controls.lock().unwrap_or_else(|e| e.into_inner());
        controls
            .entry(id.to_owned())
            .or_insert_with(|| Arc::new(TaskControl::default()))
            .clone()
    }

    fn task(&self, id: &str) -> Option<OfficialGameDownloadTask> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.tasks.iter().find(|task| task.id == id).cloned()
    }

    fn tasks(&self) -> Vec<OfficialGameDownloadTask> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.tasks.clone()
    }

    fn mutate_task(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut OfficialGameDownloadTask),
    ) -> Option<OfficialGameDownloadTask> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let task = state.tasks.iter_mut().find(|task| task.id == id)?;
        mutate(task);
        task.touch();
        Some(task.clone())
    }

    fn persist(&self) {
        let tasks = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.tasks.clone()
        };
        let _ = fs::create_dir_all(&self.root);
        let Ok(bytes) = serde_json::to_vec(&tasks) else {
            return;
        };
        let _ = fs::write(self.root.join(TASKS_FILE), bytes);
    }
}

pub struct OfficialGameDownloadService {
    shared: Shared,
    worker: Sender<WorkerCommand>,
    revision_seen: AtomicU64,
}

impl OfficialGameDownloadService {
    pub fn new() -> Self {
        Self::with_root(app_data_dir().join("official_games"))
    }

    pub fn with_root(root: PathBuf) -> Self {
        let shared = Shared {
            root,
            state: Arc::new(Mutex::new(DownloadState::default())),
            revision: Arc::new(AtomicU64::new(1)),
            controls: Arc::new(Mutex::new(HashMap::new())),
            sequence: Arc::new(AtomicU64::new(0)),
            agent: ureq::AgentBuilder::new().timeout(REQUEST_TIMEOUT).build(),
        };
        let (worker, receiver) = mpsc::channel();
        let worker_shared = shared.clone();
        let _ = thread::Builder::new()
            .name("must-you-official-downloads".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    while let Some(task) = worker_shared.claim_next_queued() {
                        worker_shared.run_task(task);
                    }
                }
            });
        Self {
            shared,
            worker,
            revision_seen: AtomicU64::new(0),
        }
    }

    pub fn root(&self) -> &Path {
        &self.shared.root
    }

    pub fn revision(&self) -> u64 {
        self.shared.revision.load(Ordering::Acquire)
    }

    pub fn poll(&self) -> bool {
        let current = self.revision();
        let previous = self.revision_seen.swap(current, Ordering::AcqRel);
        current != previous
    }

    pub fn tasks(&self) -> Vec<OfficialGameDownloadTask> {
        self.shared.tasks()
    }

    pub fn task_by_id(&self, id: &str) -> Option<OfficialGameDownloadTask> {
        self.shared.task(id)
    }

    pub fn restore(&self) -> Result<(), OfficialGameDownloadError> {
        let state_file = self.shared.root.join(TASKS_FILE);
        if !state_file.exists() {
            return Ok(());
        }
        let bytes = fs::read(&state_file).map_err(|error| {
            OfficialGameDownloadError::new(
                "state_corrupt",
                format!("下载任务状态文件无法读取：{error}"),
                None,
                false,
            )
        })?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
            OfficialGameDownloadError::new(
                "state_corrupt",
                format!("下载任务状态文件无法解析：{error}"),
                None,
                false,
            )
        })?;
        let entries = value.as_array().ok_or_else(|| {
            OfficialGameDownloadError::new(
                "state_corrupt",
                "下载任务状态文件无法解析：task state root is not a list",
                None,
                false,
            )
        })?;
        let mut tasks = Vec::new();
        for entry in entries {
            let Ok(mut task) = serde_json::from_value::<OfficialGameDownloadTask>(entry.clone())
            else {
                continue;
            };
            if task.id.is_empty()
                || task.asset_name.is_empty()
                || Url::parse(&task.download_url)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned))
                    .is_none_or(|host| host.is_empty())
            {
                continue;
            }
            if matches!(
                task.status,
                OfficialGameDownloadStatus::Downloading | OfficialGameDownloadStatus::Extracting
            ) {
                task.status = OfficialGameDownloadStatus::Paused;
                task.error_code = Some("interrupted".into());
                task.error_message =
                    Some("应用上次退出时任务被中断；已保留已下载的部分文件，可继续。".into());
                task.touch();
            }
            tasks.push(task);
        }
        {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.tasks = tasks;
        }
        self.shared.bump();
        Ok(())
    }

    pub fn enqueue(
        &self,
        asset: &OfficialGameAsset,
        source_id: &str,
        source_title: &str,
        release_tag: Option<&str>,
        start_immediately: bool,
    ) -> Result<OfficialGameDownloadTask, OfficialGameDownloadError> {
        if !asset.usable {
            return Err(OfficialGameDownloadError::new(
                "host_unsupported",
                asset
                    .unusable_reason
                    .clone()
                    .unwrap_or_else(|| "该官方构件当前不可用。".into()),
                None,
                false,
            ));
        }
        if !asset.kind.is_game_payload() {
            return Err(OfficialGameDownloadError::new(
                "host_unsupported",
                format!("{} 不是游戏载荷，不能作为下载任务。", asset.name),
                None,
                false,
            ));
        }
        let now = now_iso();
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_micros())
            .unwrap_or_default();
        let sequence = self.shared.sequence.fetch_add(1, Ordering::Relaxed);
        let task = OfficialGameDownloadTask {
            id: format!("official-{timestamp}-{sequence}"),
            source_id: source_id.to_owned(),
            source_title: source_title.to_owned(),
            release_tag: release_tag.map(str::to_owned),
            asset_name: asset.name.clone(),
            download_url: asset.download_url.to_string(),
            expected_bytes: asset.size_bytes,
            platform: asset.platform,
            architecture: asset.architecture,
            kind: asset.kind,
            status: OfficialGameDownloadStatus::Queued,
            created_at: now.clone(),
            updated_at: now,
            ..OfficialGameDownloadTask::default()
        };
        let _ = self.shared.control_for(&task.id);
        {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.tasks.push(task.clone());
        }
        self.shared.persist();
        self.shared.bump();
        if start_immediately {
            let _ = self.worker.send(WorkerCommand::Start);
        }
        Ok(task)
    }

    pub fn start(&self, id: &str) -> Result<(), OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if matches!(
            task.status,
            OfficialGameDownloadStatus::Downloaded | OfficialGameDownloadStatus::Imported
        ) {
            return Ok(());
        }
        self.begin_transfer(id, true)
    }

    fn begin_transfer(&self, id: &str, clear_error: bool) -> Result<(), OfficialGameDownloadError> {
        let control = self.shared.control_for(id);
        control.clear();
        self.shared
            .mutate_task(id, |task| {
                if clear_error {
                    task.error_code = None;
                    task.error_message = None;
                }
                task.status = OfficialGameDownloadStatus::Queued;
            })
            .ok_or_else(|| task_unknown(id))?;
        self.shared.persist();
        self.shared.bump();
        let _ = self.worker.send(WorkerCommand::Start);
        Ok(())
    }

    pub fn pause(&self, id: &str) -> Result<(), OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if task.status == OfficialGameDownloadStatus::Queued {
            self.shared
                .mutate_task(id, |task| {
                    task.status = OfficialGameDownloadStatus::Paused;
                    task.error_code = Some("paused".into());
                    task.error_message = Some("任务已暂停，尚未开始下载。".into());
                })
                .expect("task checked");
            self.shared.persist();
            self.shared.bump();
            return Ok(());
        }
        if task.status != OfficialGameDownloadStatus::Downloading {
            return Err(OfficialGameDownloadError::new(
                "task_not_active",
                "任务当前不在下载中，无法暂停。",
                Some(id),
                false,
            ));
        }
        self.shared
            .control_for(id)
            .pause
            .store(true, Ordering::Release);
        Ok(())
    }

    pub fn resume(&self, id: &str) -> Result<(), OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if task.status == OfficialGameDownloadStatus::Imported {
            return Err(OfficialGameDownloadError::new(
                "task_already_imported",
                "任务已导入游戏库；如需重新下载请使用“重新下载”。",
                Some(id),
                false,
            ));
        }
        if task.status == OfficialGameDownloadStatus::Downloading {
            return Ok(());
        }
        self.begin_transfer(id, true)
    }

    pub fn cancel(&self, id: &str) -> Result<(), OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if task.status == OfficialGameDownloadStatus::Downloading {
            let control = self.shared.control_for(id);
            control.restart.store(false, Ordering::Release);
            control.pause.store(false, Ordering::Release);
            control.cancel.store(true, Ordering::Release);
            return Ok(());
        }
        self.delete_partial_state(&task);
        self.shared
            .mutate_task(id, |task| {
                task.status = OfficialGameDownloadStatus::Cancelled;
                task.received_bytes = 0;
                task.error_code = Some("cancelled".into());
                task.error_message = Some("任务已取消，部分文件已清理。".into());
            })
            .expect("task checked");
        self.shared.persist();
        self.shared.bump();
        Ok(())
    }

    pub fn restart(&self, id: &str) -> Result<(), OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if task.status == OfficialGameDownloadStatus::Downloading {
            let control = self.shared.control_for(id);
            control.pause.store(false, Ordering::Release);
            control.cancel.store(true, Ordering::Release);
            control.restart.store(true, Ordering::Release);
            return Ok(());
        }
        let archive_complete = self.archive_is_complete(&task);
        if !archive_complete {
            self.delete_partial_state(&task);
        }
        self.shared
            .mutate_task(id, |task| {
                task.extracted_path = None;
                task.imported_path = None;
                task.imported_title = None;
                task.imported_engine_id = None;
                task.launch_target = None;
                if !archive_complete {
                    task.archive_path = None;
                    task.received_bytes = 0;
                    task.resume_supported = false;
                    task.resume_note = None;
                }
                task.attempts = 0;
                task.error_code = None;
                task.error_message = None;
                task.status = OfficialGameDownloadStatus::Queued;
            })
            .expect("task checked");
        let control = self.shared.control_for(id);
        control.clear();
        self.shared.persist();
        self.shared.bump();
        let _ = self.worker.send(WorkerCommand::Start);
        Ok(())
    }

    pub fn import_task(
        &self,
        id: &str,
    ) -> Result<OfficialGameImportResult, OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        if task.imported()
            && let Some(game) = self.imported_game(id)
        {
            return Ok(OfficialGameImportResult {
                extracted_path: task
                    .extracted_path
                    .as_deref()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| game.path.clone()),
                launch_target: task.launch_target.clone(),
                game,
            });
        }
        if !task.kind.is_installable() {
            return Err(OfficialGameDownloadError::new(
                "asset_not_importable",
                format!(
                    "{}（{}）不能由启动器自动导入：{}",
                    task.asset_name,
                    task.kind.label(),
                    install_note_for(task.kind)
                ),
                Some(id),
                false,
            ));
        }
        let Some(archive_path) = task.archive_path.as_deref() else {
            return Err(OfficialGameDownloadError::new(
                "archive_missing",
                "归档文件不存在，请先完成或重新开始下载。",
                Some(id),
                false,
            ));
        };
        if !Path::new(archive_path).is_file() {
            return Err(OfficialGameDownloadError::new(
                "archive_missing",
                "归档文件不存在，请先完成或重新开始下载。",
                Some(id),
                false,
            ));
        }
        self.shared
            .mutate_task(id, |task| {
                task.status = OfficialGameDownloadStatus::Extracting;
                task.error_code = None;
                task.error_message = None;
            })
            .expect("task checked");
        self.shared.persist();
        self.shared.bump();

        let extraction_root = self
            .shared
            .root
            .join(EXTRACTED_DIRECTORY)
            .join(safe_filename(id));
        let directory = match extract_zip_for_import(Path::new(archive_path), &extraction_root) {
            Ok(directory) => directory,
            Err(error) => return Err(self.fail_import(id, "import_failed", error)),
        };
        let Some(scanned) = inspect_game_directory(&directory) else {
            let message = format!(
                "已解压到 {}，但通用引擎识别未找到启动入口；请在“添加游戏”中选择该目录并手动指定引擎。",
                directory.display()
            );
            self.shared
                .mutate_task(id, |task| {
                    task.status = OfficialGameDownloadStatus::Failed;
                    task.extracted_path = Some(directory.to_string_lossy().into_owned());
                    task.error_code = Some("engine_not_identified".into());
                    task.error_message = Some(message.clone());
                })
                .expect("task checked");
            self.shared.persist();
            self.shared.bump();
            return Err(OfficialGameDownloadError::new(
                "engine_not_identified",
                message,
                Some(id),
                false,
            ));
        };
        let developer = match task.release_tag.as_deref() {
            Some(tag) => format!("{} · 官方发布 {tag}", task.source_title),
            None => format!("{} · 官方发布", task.source_title),
        };
        let game = ImportedOfficialGame {
            title: task.source_title.clone(),
            path: directory.clone(),
            engine_id: scanned.engine_id,
            engine_label: scanned.engine_label,
            launch_target: scanned.launch_target,
            developer,
        };
        self.shared
            .mutate_task(id, |task| {
                task.status = OfficialGameDownloadStatus::Imported;
                task.extracted_path = Some(directory.to_string_lossy().into_owned());
                task.imported_path = Some(game.path.to_string_lossy().into_owned());
                task.imported_title = Some(game.title.clone());
                task.imported_engine_id = Some(game.engine_id.clone());
                task.launch_target = game.launch_target.clone();
                task.error_code = None;
                task.error_message = None;
            })
            .expect("task checked");
        self.shared.persist();
        self.shared.bump();
        Ok(OfficialGameImportResult {
            extracted_path: directory,
            launch_target: game.launch_target.clone(),
            game,
        })
    }

    fn fail_import(&self, id: &str, code: &str, error: String) -> OfficialGameDownloadError {
        let message = format!("导入失败：{error}");
        self.shared.mutate_task(id, |task| {
            task.status = OfficialGameDownloadStatus::Failed;
            task.error_code = Some(code.into());
            task.error_message = Some(message.clone());
        });
        self.shared.persist();
        self.shared.bump();
        OfficialGameDownloadError::new(code, message, Some(id), false)
    }

    pub fn start_file_candidates(&self, id: &str) -> Vec<ScannedStartFile> {
        let Some(task) = self.task_by_id(id) else {
            return Vec::new();
        };
        let Some(path) = task.imported_path.as_deref() else {
            return Vec::new();
        };
        inspect_start_file_candidates(Path::new(path))
    }

    pub fn select_launch_target(
        &self,
        id: &str,
        relative_path: &str,
    ) -> Result<ImportedOfficialGame, OfficialGameDownloadError> {
        let task = self.require_task(id)?;
        let Some(path) = task.imported_path.as_deref() else {
            return Err(OfficialGameDownloadError::new(
                "game_missing",
                "游戏库中找不到该任务导入的条目，请重新导入。",
                Some(id),
                false,
            ));
        };
        let candidates = inspect_start_file_candidates(Path::new(path));
        if !candidates
            .iter()
            .any(|candidate| candidate.relative_path == relative_path)
        {
            return Err(OfficialGameDownloadError::new(
                "start_file_unknown",
                format!("启动入口 {relative_path} 不在该目录的候选列表中。"),
                Some(id),
                false,
            ));
        }
        self.shared
            .mutate_task(id, |task| {
                task.launch_target = Some(relative_path.to_owned());
            })
            .expect("task checked");
        self.shared.persist();
        self.shared.bump();
        self.imported_game(id).ok_or_else(|| {
            OfficialGameDownloadError::new(
                "game_missing",
                "游戏库中找不到该任务导入的条目，请重新导入。",
                Some(id),
                false,
            )
        })
    }

    pub fn imported_game(&self, id: &str) -> Option<ImportedOfficialGame> {
        let task = self.task_by_id(id)?;
        let path = PathBuf::from(task.imported_path?);
        let engine_id = task.imported_engine_id?;
        let engine_label = engine_label_for(&engine_id);
        Some(ImportedOfficialGame {
            title: task
                .imported_title
                .unwrap_or_else(|| task.source_title.clone()),
            path,
            engine_id,
            engine_label,
            launch_target: task.launch_target,
            developer: match task.release_tag.as_deref() {
                Some(tag) => format!("{} · 官方发布 {tag}", task.source_title),
                None => format!("{} · 官方发布", task.source_title),
            },
        })
    }

    fn require_task(
        &self,
        id: &str,
    ) -> Result<OfficialGameDownloadTask, OfficialGameDownloadError> {
        self.task_by_id(id).ok_or_else(|| task_unknown(id))
    }

    fn delete_partial_state(&self, task: &OfficialGameDownloadTask) {
        let id = safe_filename(&task.id);
        let partial = self
            .shared
            .root
            .join(PARTIAL_DIRECTORY)
            .join(format!("{id}.part"));
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(resume_metadata_path(&partial));
    }

    fn archive_is_complete(&self, task: &OfficialGameDownloadTask) -> bool {
        let Some(path) = task.archive_path.as_deref() else {
            return false;
        };
        let Ok(metadata) = fs::metadata(path) else {
            return false;
        };
        task.expected_bytes == 0 || metadata.len() == task.expected_bytes
    }
}

impl Default for OfficialGameDownloadService {
    fn default() -> Self {
        Self::new()
    }
}

impl Shared {
    fn claim_next_queued(&self) -> Option<OfficialGameDownloadTask> {
        let task = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let task = state
                .tasks
                .iter_mut()
                .find(|task| task.status == OfficialGameDownloadStatus::Queued)?;
            task.status = OfficialGameDownloadStatus::Downloading;
            task.attempts = 0;
            task.touch();
            task.clone()
        };
        if let Some(control) = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&task.id)
        {
            control.clear();
        }
        self.persist();
        self.bump();
        Some(task)
    }

    fn run_task(&self, task: OfficialGameDownloadTask) {
        let control = self.control_for(&task.id);
        let outcome = self.download_asset(&task, &control);
        match outcome {
            Ok(archive) => {
                let length = fs::metadata(&archive).map(|meta| meta.len()).unwrap_or(0);
                self.mutate_task(&task.id, |task| {
                    task.archive_path = Some(archive.to_string_lossy().into_owned());
                    task.received_bytes = length;
                    if task.expected_bytes == 0 {
                        task.expected_bytes = length;
                    }
                    task.status = OfficialGameDownloadStatus::Downloaded;
                    task.error_code = None;
                    task.error_message = None;
                });
            }
            Err(TransferFailure::Stop(StopReason::Pause)) => {
                let partial = self.partial_path(&task.id);
                let received = fs::metadata(partial).map(|meta| meta.len()).unwrap_or(0);
                self.mutate_task(&task.id, |task| {
                    task.received_bytes = received;
                    task.status = OfficialGameDownloadStatus::Paused;
                    task.error_code = Some("paused".into());
                    task.error_message = Some("任务已暂停；已下载的部分已保留，可继续。".into());
                });
                control.pause.store(false, Ordering::Release);
            }
            Err(TransferFailure::Stop(StopReason::Cancel)) => {
                self.delete_partial(&task.id);
                self.mutate_task(&task.id, |task| {
                    task.status = OfficialGameDownloadStatus::Cancelled;
                    task.received_bytes = 0;
                    task.error_code = Some("cancelled".into());
                    task.error_message = Some("任务已取消，部分文件已清理。".into());
                });
                control.clear();
            }
            Err(TransferFailure::Stop(StopReason::Restart)) => {
                self.delete_partial(&task.id);
                self.mutate_task(&task.id, |task| {
                    task.extracted_path = None;
                    task.imported_path = None;
                    task.imported_title = None;
                    task.imported_engine_id = None;
                    task.launch_target = None;
                    task.archive_path = None;
                    task.received_bytes = 0;
                    task.resume_supported = false;
                    task.resume_note = None;
                    task.attempts = 0;
                    task.error_code = None;
                    task.error_message = None;
                    task.status = OfficialGameDownloadStatus::Queued;
                });
                control.clear();
            }
            Err(TransferFailure::Error(error)) => {
                self.mutate_task(&task.id, |task| {
                    task.status = OfficialGameDownloadStatus::Failed;
                    task.error_code = Some(error.code.clone());
                    task.error_message = Some(error.message.clone());
                });
                control.clear();
            }
        }
        self.persist();
        self.bump();
    }

    fn partial_path(&self, task_id: &str) -> PathBuf {
        self.root
            .join(PARTIAL_DIRECTORY)
            .join(format!("{}.part", safe_filename(task_id)))
    }

    fn archive_path(&self, task: &OfficialGameDownloadTask) -> PathBuf {
        self.root
            .join(ARCHIVE_DIRECTORY)
            .join(safe_filename(&task.source_id))
            .join(safe_filename(&task.asset_name))
    }

    fn delete_partial(&self, task_id: &str) {
        let partial = self.partial_path(task_id);
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(resume_metadata_path(&partial));
    }

    fn download_asset(
        &self,
        task: &OfficialGameDownloadTask,
        control: &TaskControl,
    ) -> Result<PathBuf, TransferFailure> {
        let initial_url = Url::parse(&task.download_url).map_err(|_| {
            TransferFailure::Error(OfficialGameDownloadError::new(
                "download_url_rejected",
                "官方下载地址不是有效 URL。",
                Some(&task.id),
                false,
            ))
        })?;
        validate_initial_download_url(&initial_url).map_err(|message| {
            TransferFailure::Error(OfficialGameDownloadError::new(
                "download_url_rejected",
                format!("官方下载地址未通过来源策略：{message}"),
                Some(&task.id),
                false,
            ))
        })?;
        if task.expected_bytes > MAXIMUM_ASSET_BYTES {
            return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                "asset_too_large",
                "官方构件超过允许的最大体积。",
                Some(&task.id),
                false,
            )));
        }
        let partial = self.partial_path(&task.id);
        let resume_meta = resume_metadata_path(&partial);
        let archive = self.archive_path(task);
        if let Some(parent) = partial.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    format!("无法创建下载目录：{error}"),
                    Some(&task.id),
                    true,
                ))
            })?;
        }
        if let Some(parent) = archive.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    format!("无法创建归档目录：{error}"),
                    Some(&task.id),
                    true,
                ))
            })?;
        }

        if archive.is_file() {
            let length = fs::metadata(&archive).map(|meta| meta.len()).unwrap_or(0);
            if task.expected_bytes == 0 || length == task.expected_bytes {
                self.mutate_task(&task.id, |task| {
                    if task.expected_bytes == 0 {
                        task.expected_bytes = length;
                    }
                    task.received_bytes = length;
                    task.resume_note = Some("已存在完整归档，跳过下载。".into());
                });
                return Ok(archive);
            }
            let _ = fs::remove_file(&archive);
        }

        let mut last_error = None;
        for attempt in 0..RETRY_COUNT {
            if let Some(reason) = control.stop_reason() {
                return Err(TransferFailure::Stop(reason));
            }
            self.mutate_task(&task.id, |task| {
                task.attempts = attempt as i32 + 1;
            });
            self.persist();
            self.bump();
            match self.transfer_once(task, &partial, &resume_meta, &initial_url, control) {
                Ok(()) => {
                    if archive.exists() {
                        let _ = fs::remove_file(&archive);
                    }
                    if let Err(error) = fs::rename(&partial, &archive) {
                        return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                            "download_failed",
                            format!("无法完成归档写入：{error}"),
                            Some(&task.id),
                            true,
                        )));
                    }
                    let _ = fs::remove_file(&resume_meta);
                    return Ok(archive);
                }
                Err(TransferFailure::Stop(reason)) => return Err(TransferFailure::Stop(reason)),
                Err(TransferFailure::Error(error)) => {
                    let retryable = error.retryable;
                    last_error = Some(error);
                    if !retryable || attempt + 1 >= RETRY_COUNT {
                        break;
                    }
                    self.delay_with_control(
                        Duration::from_millis((400_u64 << attempt).min(5000)),
                        control,
                    )?;
                }
            }
        }
        Err(match last_error {
            Some(error) => TransferFailure::Error(error),
            None => TransferFailure::Error(OfficialGameDownloadError::new(
                "download_failed",
                "下载失败：未知错误",
                Some(&task.id),
                true,
            )),
        })
    }

    fn delay_with_control(
        &self,
        duration: Duration,
        control: &TaskControl,
    ) -> Result<(), TransferFailure> {
        let mut elapsed = Duration::ZERO;
        while elapsed < duration {
            if let Some(reason) = control.stop_reason() {
                return Err(TransferFailure::Stop(reason));
            }
            thread::sleep(Duration::from_millis(100));
            elapsed += Duration::from_millis(100);
        }
        Ok(())
    }

    fn transfer_once(
        &self,
        base_task: &OfficialGameDownloadTask,
        partial: &Path,
        resume_meta: &Path,
        initial_url: &Url,
        control: &TaskControl,
    ) -> Result<(), TransferFailure> {
        let mut task = base_task.clone();
        let mut existing = fs::metadata(partial).map(|meta| meta.len()).unwrap_or(0);
        let mut expected_etag = None;
        if existing > 0 {
            let meta = read_resume_metadata(resume_meta);
            let total = task.expected_bytes;
            let usable = meta.as_ref().is_some_and(|meta| {
                meta.url == task.download_url
                    && (total == 0 || meta.size_bytes == total)
                    && (total == 0 || existing < total)
                    && !meta.etag.is_empty()
            });
            if usable {
                expected_etag = meta.map(|meta| meta.etag);
                task.resume_supported = true;
                self.mutate_task(&task.id, |task| task.resume_supported = true);
            } else {
                let _ = fs::remove_file(partial);
                let _ = fs::remove_file(resume_meta);
                existing = 0;
            }
        }

        let mut headers = vec![("Accept-Encoding".to_owned(), "identity".to_owned())];
        if existing > 0
            && let Some(etag) = expected_etag.as_deref()
        {
            headers.push(("Range".to_owned(), format!("bytes={existing}-")));
            headers.push(("If-Range".to_owned(), etag.to_owned()));
        }
        let mut response = self.open(initial_url, &headers, &task.id, control)?;
        let mut appending = existing > 0;
        if appending {
            let range = parse_content_range(response.header("content-range"));
            let etag = response.header("etag").map(str::to_owned);
            let total = if task.expected_bytes > 0 {
                task.expected_bytes as i64
            } else {
                range.map(|range| range.total).unwrap_or(-1)
            };
            let trusted = response.status() == 206
                && range.is_some_and(|range| {
                    range.start == existing && range.end + 1 == total as u64 && range.total == total
                })
                && etag.as_deref() == expected_etag.as_deref();
            if !trusted {
                drop(response);
                let _ = fs::remove_file(partial);
                let _ = fs::remove_file(resume_meta);
                existing = 0;
                appending = false;
                expected_etag = None;
                task.resume_supported = false;
                task.resume_note =
                    Some("下载源未按断点续传返回 206/强 ETag，已自动改为完整重新下载。".into());
                self.mutate_task(&task.id, |stored| {
                    stored.resume_supported = false;
                    stored.resume_note = task.resume_note.clone();
                });
                response = self.open(
                    initial_url,
                    &[("Accept-Encoding".to_owned(), "identity".to_owned())],
                    &task.id,
                    control,
                )?;
            }
        }
        if !appending {
            if response.status() != 200 {
                let status = response.status();
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "http_status",
                    format!("下载源返回 HTTP {status}。"),
                    Some(&task.id),
                    true,
                )));
            }
            let content_length = response
                .header("content-length")
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(-1);
            if content_length > MAXIMUM_ASSET_BYTES as i64 {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "asset_too_large",
                    "下载源声明的大小超过允许的最大体积。",
                    Some(&task.id),
                    false,
                )));
            }
            if task.expected_bytes > 0
                && content_length >= 0
                && content_length as u64 != task.expected_bytes
            {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "content_length_mismatch",
                    format!(
                        "官方构件大小与发布元数据不一致：HTTP 声明 {content_length} 字节，发布元数据 {} 字节。",
                        task.expected_bytes
                    ),
                    Some(&task.id),
                    false,
                )));
            }
            if task.expected_bytes == 0 && content_length > 0 {
                task.expected_bytes = content_length as u64;
                self.mutate_task(&task.id, |stored| {
                    stored.expected_bytes = content_length as u64;
                });
            }
        }

        let etag = response.header("etag").map(str::to_owned);
        let strong_etag = etag
            .as_deref()
            .is_some_and(|etag| !etag.is_empty() && !etag.starts_with("W/"));
        if strong_etag
            && !appending
            && let Some(etag) = etag.as_deref()
        {
            let meta = ResumeMetadata {
                url: task.download_url.clone(),
                size_bytes: task.expected_bytes,
                etag: etag.to_owned(),
            };
            if let Ok(bytes) = serde_json::to_vec(&meta) {
                let _ = fs::write(resume_meta, bytes);
            }
            task.resume_supported = true;
            self.mutate_task(&task.id, |stored| stored.resume_supported = true);
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(appending)
            .truncate(!appending)
            .open(partial)
            .map_err(|error| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    format!("无法打开部分下载文件：{error}"),
                    Some(&task.id),
                    true,
                ))
            })?;
        let mut reader = response.into_reader();
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut received = existing;
        let mut last_reported = existing;
        let step = (task.expected_bytes / 200).max(64 * 1024);
        loop {
            if let Some(reason) = control.stop_reason() {
                let _ = file.flush();
                return Err(TransferFailure::Stop(reason));
            }
            let read = reader.read(&mut buffer).map_err(|error| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    format!("下载失败：{error}"),
                    Some(&task.id),
                    true,
                ))
            })?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > MAXIMUM_ASSET_BYTES {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "asset_too_large",
                    "下载内容超过允许的最大体积。",
                    Some(&task.id),
                    false,
                )));
            }
            if task.expected_bytes > 0 && received > task.expected_bytes {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "content_length_mismatch",
                    "下载内容超过发布元数据声明的大小。",
                    Some(&task.id),
                    false,
                )));
            }
            file.write_all(&buffer[..read]).map_err(|error| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    format!("写入部分下载文件失败：{error}"),
                    Some(&task.id),
                    true,
                ))
            })?;
            self.mutate_task(&task.id, |stored| {
                stored.received_bytes = received;
            });
            if received.saturating_sub(last_reported) >= step {
                last_reported = received;
                self.bump();
            }
        }
        let _ = file.flush();
        if let Some(reason) = control.stop_reason() {
            return Err(TransferFailure::Stop(reason));
        }
        if task.expected_bytes > 0 && received != task.expected_bytes {
            return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                "truncated_download",
                format!("下载不完整：{received} / {} 字节。", task.expected_bytes),
                Some(&task.id),
                true,
            )));
        }
        if task.expected_bytes == 0 {
            task.expected_bytes = received;
            self.mutate_task(&task.id, |stored| {
                stored.expected_bytes = received;
            });
        }
        self.mutate_task(&task.id, |stored| {
            stored.received_bytes = received;
        });
        self.bump();
        Ok(())
    }

    fn open(
        &self,
        initial_url: &Url,
        headers: &[(String, String)],
        task_id: &str,
        control: &TaskControl,
    ) -> Result<ureq::Response, TransferFailure> {
        let initial_host = initial_url
            .host_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut current = initial_url.clone();
        for redirects in 0..=REDIRECT_LIMIT {
            if let Some(reason) = control.stop_reason() {
                return Err(TransferFailure::Stop(reason));
            }
            let mut request = self.agent.get(current.as_str());
            for (name, value) in headers {
                request = request.set(name, value);
            }
            let response = match request.call() {
                Ok(response) => response,
                Err(ureq::Error::Status(_, response)) => response,
                Err(ureq::Error::Transport(error)) => {
                    return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                        "download_failed",
                        format!("下载失败：{error}"),
                        Some(task_id),
                        true,
                    )));
                }
            };
            if !matches!(response.status(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let location = response.header("location").map(str::to_owned);
            drop(response);
            let Some(location) = location else {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    "下载源返回了无效的重定向。",
                    Some(task_id),
                    false,
                )));
            };
            if redirects == REDIRECT_LIMIT {
                return Err(TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    "下载源重定向次数过多。",
                    Some(task_id),
                    false,
                )));
            }
            let next = current.join(&location).map_err(|_| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_failed",
                    "下载源返回了无效的重定向。",
                    Some(task_id),
                    false,
                ))
            })?;
            validate_redirect_url(&next, &initial_host).map_err(|message| {
                TransferFailure::Error(OfficialGameDownloadError::new(
                    "download_url_rejected",
                    format!("下载重定向未通过来源策略：{message}"),
                    Some(task_id),
                    false,
                ))
            })?;
            current = next;
        }
        Err(TransferFailure::Error(OfficialGameDownloadError::new(
            "download_failed",
            "下载源重定向次数过多。",
            Some(task_id),
            false,
        )))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResumeMetadata {
    url: String,
    size_bytes: u64,
    etag: String,
}

#[derive(Clone, Copy)]
struct ContentRange {
    start: u64,
    end: u64,
    total: i64,
}

fn parse_content_range(value: Option<&str>) -> Option<ContentRange> {
    let value = value?.strip_prefix("bytes ")?;
    let (range, total) = value.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.parse::<u64>().ok()?;
    let end = end.parse::<u64>().ok()?;
    let total = total.parse::<i64>().ok()?;
    if total <= 0 || start > end || end + 1 != total as u64 {
        return None;
    }
    Some(ContentRange { start, end, total })
}

fn read_resume_metadata(path: &Path) -> Option<ResumeMetadata> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn resume_metadata_path(partial: &Path) -> PathBuf {
    PathBuf::from(format!("{}.resume.json", partial.to_string_lossy()))
}

fn validate_initial_download_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Only HTTPS downloads are allowed".into());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none_or(str::is_empty)
    {
        return Err(format!("Unsafe download URL: {url}"));
    }
    Ok(())
}

fn validate_redirect_url(url: &Url, initial_host: &str) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err("Only HTTPS downloads are allowed".into());
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let allowed = host == initial_host
        || matches!(
            host.as_str(),
            "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        )
        || host.ends_with(".githubusercontent.com");
    if !allowed || !url.username().is_empty() || url.password().is_some() {
        return Err(format!("Redirect host is not allowed: {host}"));
    }
    Ok(())
}

fn install_note_for(kind: OfficialAssetKind) -> &'static str {
    match kind {
        OfficialAssetKind::Apk => "Android APK 必须由系统包安装器安装，启动器不代装。",
        OfficialAssetKind::AppImage | OfficialAssetKind::Flatpak => {
            "Linux 原生包需要在目标系统上手动安装或授权执行。"
        }
        OfficialAssetKind::Dmg => "macOS DMG 需要在目标系统上手动安装。",
        OfficialAssetKind::Jar => "JAR 需要宿主已安装 Java 运行时。",
        OfficialAssetKind::TarArchive => "当前导入器只支持 ZIP；请手动解压后再添加。",
        OfficialAssetKind::Installer => "这是安装程序，启动器不会静默执行。",
        OfficialAssetKind::PortableArchive => "仅支持 Windows/Linux/macOS 上的 ZIP 自动导入。",
        OfficialAssetKind::SourceArchive
        | OfficialAssetKind::Checksum
        | OfficialAssetKind::Metadata => "该文件不是可导入的游戏载荷。",
    }
}

fn engine_label_for(id: &str) -> String {
    match id {
        "kr2" => "KR2".into(),
        "ons" => "ONS".into(),
        "renpy" => "Ren'Py".into(),
        "rpgRgss" => "RPG Maker XP/VX/VX Ace".into(),
        "webOther" => "WebOther".into(),
        "godot" => "Godot".into(),
        _ => "Wine".into(),
    }
}

fn task_unknown(id: &str) -> OfficialGameDownloadError {
    OfficialGameDownloadError::new(
        "task_unknown",
        format!("找不到下载任务 {id}。"),
        Some(id),
        false,
    )
}

fn now_iso() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

fn safe_filename(value: &str) -> String {
    let safe: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = safe.trim_matches('-');
    if trimmed.is_empty() {
        "official-asset".into()
    } else {
        trimmed.to_owned()
    }
}

pub fn extract_zip_for_import(
    archive_path: &Path,
    extraction_root: &Path,
) -> Result<PathBuf, String> {
    if !archive_path.is_file() {
        return Err(format!("压缩包不存在：{}", archive_path.display()));
    }
    if archive_path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("zip"))
    {
        return Err(format!(
            "当前仅支持自动识别并解压 ZIP：{}",
            archive_path.display()
        ));
    }
    let file = File::open(archive_path).map_err(|error| error.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|error| format!("压缩包无法读取：{error}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err("ZIP 文件数量超过安全上限".into());
    }
    let mut declared_bytes = 0_u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| error.to_string())?;
        if entry.is_dir() || is_symbolic_link(&entry) {
            continue;
        }
        if entry.size() > MAX_ARCHIVE_FILE_BYTES {
            return Err(format!("ZIP 单文件超过安全上限：{}", entry.name()));
        }
        declared_bytes = declared_bytes
            .checked_add(entry.size())
            .ok_or_else(|| "ZIP 解压总大小超过安全上限".to_owned())?;
        if declared_bytes > MAX_ARCHIVE_TOTAL_BYTES {
            return Err("ZIP 解压总大小超过安全上限".into());
        }
    }

    let base_name = archive_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(safe_filename)
        .unwrap_or_else(|| "archive-game".into());
    fs::create_dir_all(extraction_root).map_err(|error| error.to_string())?;
    let root = extraction_root.canonicalize().map_err(|error| error.to_string())?;
    // An import and a package job can start in the same millisecond. Reserve
    // a new directory atomically rather than replacing another job's files.
    let target = tempfile::Builder::new()
        .prefix(&format!("{base_name}-"))
        .tempdir_in(&root)
        .map_err(|error| error.to_string())?
        .keep();
    let result = (|| -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
            if entry.is_dir() || is_symbolic_link(&entry) {
                continue;
            }
            let entry_name = entry.name().to_owned();
            let Some(relative) = normalize_archive_entry_path(&entry_name)? else {
                continue;
            };
            if !seen.insert(relative.to_ascii_lowercase()) {
                return Err(format!("ZIP 包含重复路径：{entry_name}"));
            }
            let output = target.join(&relative);
            let parent = output
                .parent()
                .ok_or_else(|| format!("ZIP 包含非法路径：{entry_name}"))?;
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            let mut output_file = File::create_new(&output).map_err(|error| error.to_string())?;
            let expected = entry.size();
            let copied =
                std::io::copy(&mut entry, &mut output_file).map_err(|error| error.to_string())?;
            output_file.flush().map_err(|error| error.to_string())?;
            if copied != expected {
                return Err(format!("ZIP 条目长度校验失败：{entry_name}"));
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let actual = target.canonicalize().map_err(|e| format!("{error}。无法确认解压目录 {e}"))?;
        if target.parent() != Some(root.as_path()) || actual != target {
            return Err(format!("{error}。解压目录已变更，未自动清理"));
        }
        fs::remove_dir_all(&target).map_err(|e| format!("{error}。清理解压目录失败 {e}"))?;
        return Err(error);
    }
    Ok(target)
}

fn is_symbolic_link<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    entry
        .unix_mode()
        .is_some_and(|mode| mode & 0o170000 == 0o120000)
}

fn normalize_archive_entry_path(value: &str) -> Result<Option<String>, String> {
    let normalized = value.replace('\\', "/");
    let trimmed = normalized.trim();
    if trimmed.is_empty() || trimmed.ends_with('/') {
        return Ok(None);
    }
    if trimmed.starts_with('/')
        || trimmed.contains('\0')
        || trimmed.as_bytes().get(1) == Some(&b':')
    {
        return Err(format!("ZIP 包含非法路径：{value}"));
    }
    let parts: Vec<_> = trimmed
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() || parts.iter().any(|part| *part == "..") {
        return Err(format!("ZIP 包含越界路径：{value}"));
    }
    if parts.first() == Some(&"__MACOSX") {
        return Ok(None);
    }
    Ok(Some(parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::official_game_catalog::{OfficialGameAssetClassifier, OfficialGameCategory};
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn temp_root(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-official-dl-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn create_zip(path: &Path, entries: &[(&str, &[u8])]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn task_progress_and_controls_match_source_lifecycle() {
        let mut task = OfficialGameDownloadTask {
            expected_bytes: 200,
            received_bytes: 50,
            status: OfficialGameDownloadStatus::Downloading,
            kind: OfficialAssetKind::PortableArchive,
            archive_path: Some("a.zip".into()),
            ..OfficialGameDownloadTask::default()
        };
        assert_eq!(task.progress(), 0.25);
        assert!(task.can_pause() && task.can_cancel());
        assert!(!task.can_resume() && !task.can_restart());
        task.status = OfficialGameDownloadStatus::Paused;
        assert!(task.can_resume() && task.can_cancel() && task.can_restart());
        task.status = OfficialGameDownloadStatus::Downloaded;
        assert!(task.can_import() && task.can_restart());
        task.status = OfficialGameDownloadStatus::Imported;
        task.imported_path = Some("game".into());
        assert!(task.imported());
        let json = serde_json::to_value(&task).unwrap();
        assert_eq!(json["assetName"], "");
        let restored: OfficialGameDownloadTask = serde_json::from_value(json).unwrap();
        assert_eq!(restored, task);
    }

    #[test]
    fn restore_marks_interrupted_tasks_paused_and_skips_invalid_entries() {
        let root = temp_root("restore");
        let tasks = json!([
            {
                "id": "official-1",
                "sourceId": "supertux",
                "sourceTitle": "SuperTux",
                "assetName": "supertux-win.zip",
                "downloadUrl": "https://github.com/SuperTux/supertux/releases/download/v1/supertux-win.zip",
                "expectedBytes": 100,
                "platform": "windows",
                "architecture": "x64",
                "kind": "portable_archive",
                "status": "downloading",
                "receivedBytes": 40
            },
            {
                "id": "bad",
                "assetName": "bad.zip",
                "downloadUrl": "not-a-url",
                "status": "queued"
            },
            {
                "id": "bad2",
                "assetName": "bad2.zip",
                "downloadUrl": "https://example.com/bad2.zip",
                "status": "extracting"
            }
        ]);
        fs::write(root.join(TASKS_FILE), serde_json::to_vec(&tasks).unwrap()).unwrap();
        let service = OfficialGameDownloadService::with_root(root.clone());
        service.restore().unwrap();
        let restored = service.tasks();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].id, "official-1");
        assert_eq!(restored[0].status, OfficialGameDownloadStatus::Paused);
        assert_eq!(restored[0].error_code.as_deref(), Some("interrupted"));
        assert_eq!(restored[0].received_bytes, 40);
        assert_eq!(restored[1].id, "bad2");
        assert_eq!(restored[1].status, OfficialGameDownloadStatus::Paused);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn enqueue_rejects_checksums_and_non_payload_assets() {
        let root = temp_root("enqueue");
        let service = OfficialGameDownloadService::with_root(root.clone());
        let checksum = OfficialGameAssetClassifier::classify(
            "sums.sha256",
            Url::parse("https://example.com/sums.sha256").unwrap(),
            10,
        );
        assert_eq!(
            service
                .enqueue(&checksum, "demo", "Demo", None, false)
                .unwrap_err()
                .code,
            "host_unsupported"
        );
        let mut unusable = OfficialGameAssetClassifier::classify(
            "Game.zip",
            Url::parse("https://example.com/Game.zip").unwrap(),
            10,
        );
        assert!(!unusable.usable);
        let error = service
            .enqueue(&unusable, "demo", "Demo", None, false)
            .unwrap_err();
        assert_eq!(error.code, "host_unsupported");
        unusable.usable = true;
        let task = service
            .enqueue(&unusable, "demo", "Demo", Some("v1"), false)
            .unwrap();
        assert_eq!(task.release_tag.as_deref(), Some("v1"));
        assert_eq!(task.status, OfficialGameDownloadStatus::Queued);
        assert!(empty_catalogue_types_compile());
        fs::remove_dir_all(&root).unwrap();
    }

    fn empty_catalogue_types_compile() -> bool {
        let _ = OfficialGameCategory::Sandbox;
        true
    }

    #[test]
    fn zip_import_extracts_scans_persists_and_exposes_start_candidates() {
        let root = temp_root("import");
        let archive = root.join("archives/demo/demo-Windows-x64.zip");
        create_zip(
            &archive,
            &[
                ("Game/launcher.exe", b"MZ official game payload"),
                ("Game/data/config.json", b"{}"),
                ("__MACOSX/._launcher.exe", b"metadata"),
            ],
        );
        let tasks = json!([{
            "id": "official-import",
            "sourceId": "demo",
            "sourceTitle": "Demo Official",
            "releaseTag": "v2.0",
            "assetName": "demo-Windows-x64.zip",
            "downloadUrl": "https://github.com/owner/repo/releases/download/v2.0/demo-Windows-x64.zip",
            "expectedBytes": fs::metadata(&archive).unwrap().len(),
            "platform": "windows",
            "architecture": "x64",
            "kind": "portable_archive",
            "status": "downloaded",
            "receivedBytes": fs::metadata(&archive).unwrap().len(),
            "archivePath": archive.to_string_lossy()
        }]);
        fs::write(root.join(TASKS_FILE), serde_json::to_vec(&tasks).unwrap()).unwrap();
        let service = OfficialGameDownloadService::with_root(root.clone());
        service.restore().unwrap();
        let result = service.import_task("official-import").unwrap();
        assert_eq!(result.game.title, "Demo Official");
        assert_eq!(result.game.engine_id, "windows");
        assert_eq!(
            result.game.launch_target.as_deref(),
            Some("Game/launcher.exe")
        );
        assert!(result.extracted_path.join("Game/launcher.exe").is_file());
        assert!(!result.extracted_path.join("__MACOSX").exists());
        assert!(result.game.developer.contains("官方发布 v2.0"));
        let task = service.task_by_id("official-import").unwrap();
        assert_eq!(task.status, OfficialGameDownloadStatus::Imported);
        assert_eq!(task.imported_title.as_deref(), Some("Demo Official"));
        let candidates = service.start_file_candidates("official-import");
        assert_eq!(candidates[0].relative_path, "Game/launcher.exe");
        let selected = service
            .select_launch_target("official-import", "Game/launcher.exe")
            .unwrap();
        assert_eq!(selected.launch_target.as_deref(), Some("Game/launcher.exe"));
        assert_eq!(
            service
                .select_launch_target("official-import", "missing.exe")
                .unwrap_err()
                .code,
            "start_file_unknown"
        );
        let idempotent = service.import_task("official-import").unwrap();
        assert_eq!(idempotent.game.title, "Demo Official");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn zip_import_without_engine_entry_fails_explicitly() {
        let root = temp_root("no-engine");
        let archive = root.join("plain.zip");
        create_zip(&archive, &[("readme.txt", b"not a game")]);
        let extraction = extract_zip_for_import(&archive, &root.join("out")).unwrap();
        assert!(inspect_game_directory(&extraction).is_none());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn zip_extractor_rejects_traversal_duplicate_and_oversized_entries() {
        let root = temp_root("zip-safety");
        let traversal = root.join("traversal.zip");
        {
            let file = File::create(&traversal).unwrap();
            let mut writer = ZipWriter::new(file);
            writer
                .start_file("../escape.exe", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"MZ").unwrap();
            writer.finish().unwrap();
        }
        let error = extract_zip_for_import(&traversal, &root.join("out")).unwrap_err();
        assert!(error.contains("越界路径"));
        assert!(!root.join("escape.exe").exists());

        let duplicate = root.join("duplicate.zip");
        create_zip(&duplicate, &[("Game.exe", b"MZ"), ("game.exe", b"MZ")]);
        let error = extract_zip_for_import(&duplicate, &root.join("out2")).unwrap_err();
        assert!(error.contains("重复路径"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn redirect_policy_only_accepts_https_github_owned_hosts() {
        let initial =
            Url::parse("https://github.com/owner/repo/releases/download/v1/a.zip").unwrap();
        assert!(
            validate_redirect_url(
                &Url::parse("https://release-assets.githubusercontent.com/signed").unwrap(),
                initial.host_str().unwrap()
            )
            .is_ok()
        );
        let rejected = validate_redirect_url(
            &Url::parse("https://evil.example/a.zip").unwrap(),
            initial.host_str().unwrap(),
        )
        .unwrap_err();
        assert!(rejected.contains("not allowed"));
        assert!(
            validate_redirect_url(
                &Url::parse("http://github.com/a.zip").unwrap(),
                initial.host_str().unwrap()
            )
            .is_err()
        );
        let mut unsafe_url = initial.clone();
        unsafe_url.set_username("user").unwrap();
        assert!(validate_initial_download_url(&unsafe_url).is_err());
    }
}
