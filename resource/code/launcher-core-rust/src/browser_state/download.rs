//! The browser download engine.
//!
//! Tasks live in the native core, not in a Flutter page: a worker thread pool
//! keeps transferring while the page is closed, and every task writes a part
//! file plus `metadata.json` under `<storageRoot>/downloads/.tasks/<id>/`, so a
//! process restart resumes from the bytes that are really on disk.
//!
//! Resumption is never assumed. An attempt that asks for `bytes=N-` only appends
//! when the server answered `206` with a `Content-Range` that starts at `N`; a
//! `200` (server ignores ranges, or the `If-Range` validator changed), a `416`,
//! or a wrong offset restarts the part file from zero. A transfer that did not
//! reach the size the server or the page declared is reported as a failure, never
//! as a success.
//!
//! The control flow, the part-file plus `metadata.json` pair and the "publish
//! only when complete" rule follow the open source `lanzouplus` transfer module
//! (`library/transfer/{control,http_range,metadata,registry,entity}.rs`). Its
//! digest gate and multi-mirror fallback are intentionally not ported.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use super::store::{SessionMaterial, StateStore};
use super::transport::{self, RequestSpec, TransportError};
use super::{decode_base64, now_ms, BrowserStateError, Result};

/// Workers used when the caller does not choose a number.
pub const DEFAULT_MAX_PARALLEL: usize = 3;

/// Upper bound of the worker pool.
pub const MAX_PARALLEL_LIMIT: usize = 8;

/// Directory under the storage root that holds finished downloads.
pub const WORK_DIRECTORY: &str = "downloads";

/// Subdirectory of [`WORK_DIRECTORY`] holding one working directory per task.
pub const TASK_DIRECTORY: &str = ".tasks";

/// Per-task document describing the task.
pub const METADATA_FILE: &str = "metadata.json";

/// Per-task body of the transfer.
pub const PART_FILE: &str = "payload.part";

/// Largest `inlinePayloadBase64` the engine accepts.
pub const INLINE_PAYLOAD_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

/// Socket read size.
const READ_BUFFER_BYTES: usize = 256 * 1024;

/// Events retained for `state.poll`.
const EVENT_LIMIT: usize = 512;

/// Window used to compute the reported speed.
const SPEED_WINDOW_MS: i64 = 5000;

/// Minimum gap between two `progress` events of one task.
const PROGRESS_EVENT_INTERVAL_MS: i64 = 400;

/// Minimum gap between two `metadata.json` writes of one task.
const METADATA_FLUSH_INTERVAL_MS: i64 = 5000;

/// First retry delay; doubled per attempt.
const RETRY_BASE_DELAY_MS: i64 = 1500;

/// Retry delay ceiling.
const RETRY_MAX_DELAY_MS: i64 = 30000;

/// How many publish names one task may try before it reports the directory as
/// exhausted instead of reusing a name that is already taken.
const PUBLISH_NAME_LIMIT: usize = 10_000;

/// Task lifetime.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Queued,
    Resolving,
    Downloading,
    Pausing,
    Paused,
    Cancelling,
    Succeeded,
    Cancelled,
    Failed,
}

impl TaskState {
    /// Whether no further automatic work will happen in this state.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Cancelled | Self::Failed)
    }

    /// Whether the state holds bytes a later attempt can resume from.
    pub fn holds_partial_bytes(self) -> bool {
        matches!(
            self,
            Self::Paused | Self::Queued | Self::Failed | Self::Resolving
        )
    }
}

/// One download task.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub url: String,
    pub origin_host: String,
    pub display_name: String,
    pub file_name: String,
    pub directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Human readable work title from the site, separate from the archive name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_title: Option<String>,
    pub state: TaskState,
    pub committed_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    pub attempt: u32,
    pub max_attempts: u32,
    pub resumable: bool,
    /// Whether this task carries a task-scoped referrer in the private store.
    pub has_referrer: bool,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at_ms: Option<i64>,

    /// Bytes already present when this attempt started. Runtime only.
    #[serde(skip)]
    pub attempt_start_bytes: u64,
    /// Recent `(at_ms, committed_bytes)` samples. Runtime only.
    #[serde(skip)]
    pub samples: VecDeque<(i64, u64)>,
    /// Earliest time this task may be picked up again. Runtime only.
    #[serde(skip)]
    pub not_before_ms: Option<i64>,
    /// Last time a `progress` event was emitted. Runtime only.
    #[serde(skip)]
    pub last_progress_event_ms: i64,
    /// Last time `metadata.json` was written. Runtime only.
    #[serde(skip)]
    pub last_metadata_flush_ms: i64,
    /// A pause was requested while the transfer was running. Runtime only.
    #[serde(skip)]
    pub pause_requested: bool,
    /// A cancel was requested while the transfer was running. Runtime only.
    #[serde(skip)]
    pub cancel_requested: bool,
    /// The body was produced inside the page instead of fetched. Runtime only.
    #[serde(skip)]
    pub inline_payload: bool,
}

impl TaskRecord {
    /// Snapshot handed to Dart, including the derived speed and ETA.
    pub fn snapshot(&self) -> Value {
        let mut object = Map::new();
        object.insert("id".to_string(), json!(self.id));
        object.insert("url".to_string(), json!(self.url));
        object.insert("originHost".to_string(), json!(self.origin_host));
        object.insert("displayName".to_string(), json!(self.display_name));
        object.insert("fileName".to_string(), json!(self.file_name));
        object.insert("directory".to_string(), json!(self.directory));
        object.insert("state".to_string(), json!(self.state));
        object.insert("committedBytes".to_string(), json!(self.committed_bytes));
        object.insert("attempt".to_string(), json!(self.attempt));
        object.insert("maxAttempts".to_string(), json!(self.max_attempts));
        object.insert("resumable".to_string(), json!(self.resumable));
        object.insert("kind".to_string(), json!(self.kind));
        object.insert("hasReferrer".to_string(), json!(self.has_referrer));
        object.insert("createdAtMs".to_string(), json!(self.created_at_ms));
        object.insert("updatedAtMs".to_string(), json!(self.updated_at_ms));

        put_field(
            &mut object,
            "partition",
            self.partition.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "title",
            self.title.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "importTitle",
            self.import_title.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "totalBytes",
            self.total_bytes.map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "archiveFormat",
            self.archive_format.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "mimeType",
            self.mime_type.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "errorCode",
            self.error_code.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "errorMessage",
            self.error_message.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "targetPath",
            self.target_path.as_ref().map(|value| json!(value)),
        );
        put_field(
            &mut object,
            "completedAtMs",
            self.completed_at_ms.map(|value| json!(value)),
        );

        let (bytes_per_second, eta_seconds) = self.speed_and_eta();
        if let Some(value) = bytes_per_second {
            object.insert("bytesPerSecond".to_string(), json!(value));
        }
        if let Some(value) = eta_seconds {
            object.insert("etaSeconds".to_string(), json!(value));
        }
        Value::Object(object)
    }

    /// Bytes per second over the recent window, plus the ETA when it is knowable.
    fn speed_and_eta(&self) -> (Option<f64>, Option<f64>) {
        if self.state != TaskState::Downloading {
            return (None, None);
        }
        let (Some((first_at, first_bytes)), Some((last_at, last_bytes))) =
            (self.samples.front().copied(), self.samples.back().copied())
        else {
            return (None, None);
        };
        let elapsed_ms = last_at - first_at;
        if elapsed_ms < 250 || last_bytes <= first_bytes {
            return (None, None);
        }
        let bytes_per_second = (last_bytes - first_bytes) as f64 * 1000.0 / elapsed_ms as f64;
        if bytes_per_second <= 0.0 {
            return (None, None);
        }
        let eta = self.total_bytes.and_then(|total| {
            if total > last_bytes {
                Some((total - last_bytes) as f64 / bytes_per_second)
            } else {
                None
            }
        });
        (Some(round2(bytes_per_second)), eta.map(round2))
    }

    fn touch(&mut self) {
        self.updated_at_ms = now_ms();
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Inserts one snapshot field that has a value.
///
/// A key with no value is left out instead of written as `null`, so a Dart
/// reader can tell "the engine has no total size yet" from "the total is zero".
fn put_field(object: &mut Map<String, Value>, name: &str, field: Option<Value>) {
    if let Some(field) = field {
        object.insert(name.to_string(), field);
    }
}

/// One record of the event stream read by `state.poll`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEvent {
    pub sequence: u64,
    pub at_ms: i64,
    pub task_id: String,
    pub kind: &'static str,
    pub from: Option<TaskState>,
    pub to: Option<TaskState>,
    pub message: Option<String>,
}

/// Request accepted by [`DownloadEngine::enqueue`].
#[derive(Clone, Debug, Default)]
pub struct EnqueueRequest {
    pub url: String,
    pub file_name: Option<String>,
    pub directory: Option<String>,
    pub partition: Option<String>,
    pub referrer: Option<String>,
    pub headers: Vec<(String, String)>,
    pub title: Option<String>,
    pub import_title: Option<String>,
    pub max_attempts: Option<u32>,
    pub mime_type: Option<String>,
    pub content_length: Option<u64>,
    pub inline_payload_base64: Option<String>,
}

struct Core {
    tasks: Vec<String>,
    by_id: BTreeMap<String, TaskRecord>,
    events: VecDeque<DownloadEvent>,
    sequence: u64,
    next_ordinal: u64,
    desired_workers: usize,
    next_worker_index: u64,
    workers: BTreeSet<u64>,
    retiring: BTreeSet<u64>,
}

impl Core {
    fn new(max_parallel: usize) -> Self {
        Self {
            tasks: Vec::new(),
            by_id: BTreeMap::new(),
            events: VecDeque::new(),
            sequence: 0,
            next_ordinal: 1,
            desired_workers: max_parallel,
            next_worker_index: 0,
            workers: BTreeSet::new(),
            retiring: BTreeSet::new(),
        }
    }

    fn record(
        &mut self,
        task_id: &str,
        kind: &'static str,
        from: Option<TaskState>,
        to: Option<TaskState>,
        message: Option<String>,
    ) {
        self.sequence += 1;
        self.events.push_back(DownloadEvent {
            sequence: self.sequence,
            at_ms: now_ms(),
            task_id: task_id.to_string(),
            kind,
            from,
            to,
            message,
        });
        while self.events.len() > EVENT_LIMIT {
            self.events.pop_front();
        }
    }

    fn state_of(&self, id: &str) -> Option<TaskState> {
        self.by_id.get(id).map(|task| task.state)
    }

    /// Takes the oldest runnable task, or `None` when nothing is ready.
    fn take_runnable(&mut self, now: i64) -> Option<String> {
        let id = self
            .tasks
            .iter()
            .filter(|id| {
                self.by_id.get(*id).is_some_and(|task| {
                    task.state == TaskState::Queued && task.not_before_ms.is_none_or(|at| at <= now)
                })
            })
            .min_by_key(|id| {
                self.by_id
                    .get(*id)
                    .map(|task| task.created_at_ms)
                    .unwrap_or(i64::MAX)
            })
            .cloned()?;
        if let Some(task) = self.by_id.get_mut(&id) {
            task.state = TaskState::Resolving;
            task.not_before_ms = None;
            task.touch();
        }
        self.record(
            &id,
            "state_changed",
            Some(TaskState::Queued),
            Some(TaskState::Resolving),
            None,
        );
        Some(id)
    }

    /// Milliseconds until the next delayed task becomes runnable.
    fn next_wake_ms(&self, now: i64) -> u64 {
        let earliest = self
            .by_id
            .values()
            .filter(|task| task.state == TaskState::Queued)
            .filter_map(|task| task.not_before_ms)
            .min();
        match earliest {
            Some(at) => (at - now).clamp(25, 500) as u64,
            None => 400,
        }
    }
}

struct Inner {
    storage_root: PathBuf,
    publish_root: PathBuf,
    task_root: PathBuf,
    store: Arc<Mutex<StateStore>>,
    core: Mutex<Core>,
    signal: Condvar,
    shutdown: AtomicBool,
}

/// The download engine of one storage root.
#[derive(Clone)]
pub struct DownloadEngine {
    inner: Arc<Inner>,
}

impl DownloadEngine {
    /// Opens the engine and re-registers every task found on disk.
    pub fn open(
        storage_root: &Path,
        store: Arc<Mutex<StateStore>>,
        max_parallel: usize,
    ) -> Result<Self> {
        let publish_root = storage_root.join(WORK_DIRECTORY);
        let task_root = publish_root.join(TASK_DIRECTORY);
        for directory in [&publish_root, &task_root] {
            fs::create_dir_all(directory).map_err(|error| {
                BrowserStateError::io(format!(
                    "download directory {} could not be created: {error}",
                    directory.display()
                ))
            })?;
        }
        let engine = Self {
            inner: Arc::new(Inner {
                storage_root: storage_root.to_path_buf(),
                publish_root,
                task_root,
                store,
                core: Mutex::new(Core::new(clamp_parallel(max_parallel))),
                signal: Condvar::new(),
                shutdown: AtomicBool::new(false),
            }),
        };
        engine.recover()?;
        engine.ensure_workers();
        Ok(engine)
    }

    /// Directory a finished download lands in unless the caller chooses another.
    pub fn work_root(&self) -> &Path {
        &self.inner.publish_root
    }

    pub fn storage_root(&self) -> &Path {
        &self.inner.storage_root
    }

    fn core(&self) -> MutexGuard<'_, Core> {
        self.inner
            .core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn store(&self) -> MutexGuard<'_, StateStore> {
        self.inner
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self) {
        self.inner.signal.notify_all();
    }

    /// Rebuilds the registry from `<storageRoot>/downloads/.tasks/*/metadata.json`.
    ///
    /// A task that was mid-transfer when the process ended goes back in the
    /// queue: the bytes it holds are read from the part file, so nothing is
    /// trusted from the previous run.
    fn recover(&self) -> Result<usize> {
        let entries = match fs::read_dir(&self.inner.task_root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => {
                return Err(BrowserStateError::io(format!(
                    "download directory {} could not be listed: {error}",
                    self.inner.task_root.display()
                )));
            }
        };
        let mut recovered = 0usize;
        let mut records: Vec<TaskRecord> = Vec::new();
        for entry in entries.flatten() {
            let metadata_path = entry.path().join(METADATA_FILE);
            let Ok(text) = fs::read_to_string(&metadata_path) else {
                continue;
            };
            let Ok(mut task) = serde_json::from_str::<TaskRecord>(&text) else {
                continue;
            };
            task.committed_bytes = path_length(&entry.path().join(PART_FILE));
            task.pause_requested = false;
            task.cancel_requested = false;
            task.samples.clear();
            task.not_before_ms = None;
            task.last_progress_event_ms = 0;
            task.last_metadata_flush_ms = 0;
            match task.state {
                TaskState::Succeeded | TaskState::Cancelled | TaskState::Failed => {}
                TaskState::Paused => recovered += 1,
                // Queued, resolving, downloading, pausing or cancelling was cut
                // short by the process end, so it goes back in line.
                _ => {
                    task.state = TaskState::Queued;
                    task.error_code = None;
                    task.error_message = None;
                    recovered += 1;
                }
            }
            records.push(task);
        }

        let mut core = self.core();
        for task in records {
            let ordinal = task
                .id
                .trim_start_matches('d')
                .parse::<u64>()
                .unwrap_or(0)
                .saturating_add(1);
            core.next_ordinal = core.next_ordinal.max(ordinal);
            core.tasks.push(task.id.clone());
            core.by_id.insert(task.id.clone(), task);
        }
        let mut ordered: Vec<(i64, String)> = core
            .tasks
            .iter()
            .map(|id| {
                (
                    core.by_id
                        .get(id)
                        .map(|task| task.created_at_ms)
                        .unwrap_or(0),
                    id.clone(),
                )
            })
            .collect();
        ordered.sort();
        core.tasks = ordered.into_iter().map(|(_, id)| id).collect();
        let revived: Vec<String> = core
            .by_id
            .values()
            .filter(|task| task.state == TaskState::Queued)
            .map(|task| task.id.clone())
            .collect();
        for id in revived {
            core.record(&id, "enqueued", None, Some(TaskState::Queued), None);
        }
        drop(core);
        Ok(recovered)
    }

    /// Spawns workers until the pool matches the requested size.
    fn ensure_workers(&self) {
        let spawned: Vec<u64> = {
            let mut core = self.core();
            let mut spawned = Vec::new();
            while core.workers.len() < core.desired_workers {
                let index = core.next_worker_index;
                core.next_worker_index += 1;
                core.workers.insert(index);
                spawned.push(index);
            }
            spawned
        };
        for index in spawned {
            let inner = Arc::clone(&self.inner);
            let builder = thread::Builder::new().name(format!("browser-download-{index}"));
            if let Err(error) = builder.spawn(move || worker_loop(inner, index)) {
                let mut core = self.core();
                core.workers.remove(&index);
                core.record(
                    "",
                    "failed",
                    None,
                    None,
                    Some(format!("a download worker could not start: {error}")),
                );
                return;
            }
        }
    }

    /// Worker count of the pool.
    pub fn max_parallel(&self) -> usize {
        self.core().desired_workers
    }

    /// Changes the worker count, retiring or spawning workers as needed.
    pub fn set_max_parallel(&self, max_parallel: usize) -> usize {
        let desired = clamp_parallel(max_parallel);
        {
            let mut core = self.core();
            core.desired_workers = desired;
            let surplus = core.workers.len().saturating_sub(desired);
            let victims: Vec<u64> = core.workers.iter().rev().take(surplus).copied().collect();
            for index in victims {
                core.retiring.insert(index);
            }
        }
        self.notify();
        self.ensure_workers();
        desired
    }

    /// Stops the workers and re-queues the transfers that were running.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.notify();
        {
            let mut core = self.core();
            let running: Vec<String> = core
                .by_id
                .values()
                .filter(|task| {
                    matches!(
                        task.state,
                        TaskState::Downloading | TaskState::Resolving | TaskState::Pausing
                    )
                })
                .map(|task| task.id.clone())
                .collect();
            for id in running {
                if let Some(task) = core.by_id.get_mut(&id) {
                    task.state = TaskState::Queued;
                    task.pause_requested = false;
                    task.cancel_requested = false;
                    task.touch();
                }
                core.record(
                    &id,
                    "state_changed",
                    Some(TaskState::Downloading),
                    Some(TaskState::Queued),
                    Some("the core stopped; the transfer resumes at the next start".to_string()),
                );
            }
            self.notify();
        }
        for task in self.all_records() {
            if !task.state.is_terminal() {
                let _ = self.write_metadata(&task);
            }
        }
    }

    /// Worker threads still registered.
    pub fn pending_workers(&self) -> usize {
        self.core().workers.len()
    }

    fn all_records(&self) -> Vec<TaskRecord> {
        let core = self.core();
        core.by_id.values().cloned().collect()
    }

    fn metadata_dir(&self, id: &str) -> PathBuf {
        self.inner.task_root.join(id)
    }

    fn part_path(&self, id: &str) -> PathBuf {
        self.metadata_dir(id).join(PART_FILE)
    }

    fn metadata_path(&self, id: &str) -> PathBuf {
        self.metadata_dir(id).join(METADATA_FILE)
    }

    fn write_metadata(&self, task: &TaskRecord) -> Result<()> {
        let path = self.metadata_path(&task.id);
        let text = serde_json::to_string(task).map_err(|error| {
            BrowserStateError::io(format!("task {} could not be encoded: {error}", task.id))
        })?;
        write_atomic(&path, text.as_bytes())
    }

    // ------------------------------------------------------------------ public

    /// Adds one task and wakes a worker.
    pub fn enqueue(&self, request: EnqueueRequest) -> Result<TaskRecord> {
        let inline_bytes = match request.inline_payload_base64.as_deref() {
            Some(encoded) => Some(decode_base64(encoded.trim())?),
            None => None,
        };
        if let Some(bytes) = &inline_bytes {
            if bytes.len() as u64 > INLINE_PAYLOAD_LIMIT_BYTES {
                return Err(BrowserStateError::new(
                    "inline_payload_too_large",
                    format!(
                        "the page payload is {} bytes and the limit is {INLINE_PAYLOAD_LIMIT_BYTES}; \
                         hand an http or https URL to the native queue instead",
                        bytes.len()
                    ),
                ));
            }
        }
        if request.url.trim().is_empty() {
            return Err(BrowserStateError::invalid_request(
                "download.enqueue needs a url",
            ));
        }
        if inline_bytes.is_none() {
            transport::validate_url(&request.url)
                .map_err(|error| BrowserStateError::new(error.code(), error.message()))?;
        }

        let now = now_ms();
        let (id, ordinal) = {
            let mut core = self.core();
            let ordinal = core.next_ordinal;
            core.next_ordinal += 1;
            (format!("d{ordinal}"), ordinal)
        };
        let display_name = resolve_file_name(&request, ordinal);
        let directory = resolve_directory(self, request.directory.as_deref());
        let (kind, archive_format) = classify_download(&display_name, request.mime_type.as_deref());

        let mut task = TaskRecord {
            id: id.clone(),
            url: request.url.trim().to_string(),
            origin_host: transport::url_host(&request.url),
            display_name: display_name.clone(),
            file_name: display_name,
            directory: directory.to_string_lossy().into_owned(),
            partition: request.partition.clone(),
            title: request.title.clone(),
            import_title: request.import_title.clone(),
            state: TaskState::Queued,
            committed_bytes: 0,
            total_bytes: None,
            attempt: 1,
            max_attempts: request.max_attempts.unwrap_or(4).clamp(1, 10),
            resumable: false,
            has_referrer: false,
            kind: kind.to_string(),
            archive_format: archive_format.map(str::to_string),
            mime_type: request.mime_type.clone(),
            expected_bytes: request.content_length.filter(|value| *value > 0),
            validator: None,
            error_code: None,
            error_message: None,
            target_path: None,
            created_at_ms: now,
            updated_at_ms: now,
            completed_at_ms: None,
            attempt_start_bytes: 0,
            samples: VecDeque::new(),
            not_before_ms: None,
            last_progress_event_ms: 0,
            last_metadata_flush_ms: 0,
            pause_requested: false,
            cancel_requested: false,
            inline_payload: inline_bytes.is_some(),
        };

        // Per-task request material goes into the private session store and never
        // into metadata.json.
        if request.referrer.is_some() || !request.headers.is_empty() {
            self.store().session_update(
                &format!("task:{id}"),
                None,
                None,
                request.referrer.as_deref(),
                Some(request.headers.clone()),
                false,
            )?;
            task.has_referrer = request.referrer.is_some();
        } else {
            task.has_referrer = self
                .store()
                .material_for(request.partition.as_deref())
                .has_referrer();
        }

        fs::create_dir_all(self.metadata_dir(&id)).map_err(|error| {
            BrowserStateError::io(format!(
                "the task directory for {id} could not be created: {error}"
            ))
        })?;
        if let Some(bytes) = &inline_bytes {
            write_atomic(&self.part_path(&id), bytes)?;
            task.committed_bytes = bytes.len() as u64;
            task.total_bytes = Some(bytes.len() as u64);
            task.resumable = true;
        }
        self.write_metadata(&task)?;

        {
            let mut core = self.core();
            core.record(&id, "enqueued", None, Some(TaskState::Queued), None);
            core.tasks.push(id.clone());
            core.by_id.insert(id.clone(), task.clone());
        }
        self.notify();
        Ok(task)
    }

    /// Tasks newest first, optionally filtered to one status group.
    pub fn list(&self, status: &str, limit: usize, offset: usize) -> (usize, Vec<TaskRecord>) {
        let core = self.core();
        let mut rows: Vec<TaskRecord> = core
            .by_id
            .values()
            .filter(|task| match status {
                "active" => !task.state.is_terminal(),
                "completed" => matches!(task.state, TaskState::Succeeded),
                _ => true,
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| Reverse(row.created_at_ms));
        let total = rows.len();
        let page = rows.into_iter().skip(offset).take(limit).collect();
        (total, page)
    }

    pub fn status(&self, id: &str) -> Result<TaskRecord> {
        let core = self.core();
        core.by_id.get(id).cloned().ok_or_else(|| unknown_task(id))
    }

    /// Asks a task to stop transferring but keep its bytes.
    pub fn pause(&self, id: &str) -> Result<TaskRecord> {
        let mut core = self.core();
        let from = core.state_of(id).ok_or_else(|| unknown_task(id))?;
        let to = {
            let Some(task) = core.by_id.get_mut(id) else {
                return Err(unknown_task(id));
            };
            task.pause_requested = true;
            task.cancel_requested = false;
            match from {
                TaskState::Queued | TaskState::Resolving => TaskState::Paused,
                TaskState::Downloading => TaskState::Pausing,
                TaskState::Paused | TaskState::Pausing => from,
                other => {
                    return Err(BrowserStateError::new(
                        "task_not_active",
                        format!("task {id} is {other:?} and cannot be paused"),
                    ));
                }
            }
        };
        let snapshot = {
            let Some(task) = core.by_id.get_mut(id) else {
                return Err(unknown_task(id));
            };
            task.state = to;
            task.touch();
            task.clone()
        };
        if to != from {
            core.record(id, "state_changed", Some(from), Some(to), None);
        }
        drop(core);
        self.write_metadata(&snapshot)?;
        self.notify();
        Ok(snapshot)
    }

    /// Puts a paused task back in the queue at the byte it already holds.
    pub fn resume(&self, id: &str) -> Result<TaskRecord> {
        let mut core = self.core();
        let from = core.state_of(id).ok_or_else(|| unknown_task(id))?;
        if !matches!(from, TaskState::Paused | TaskState::Pausing) {
            return Err(BrowserStateError::new(
                "task_not_paused",
                format!("task {id} is {from:?} and is not waiting to be resumed"),
            ));
        }
        let snapshot = {
            let Some(task) = core.by_id.get_mut(id) else {
                return Err(unknown_task(id));
            };
            task.pause_requested = false;
            task.state = TaskState::Queued;
            task.not_before_ms = None;
            task.error_code = None;
            task.error_message = None;
            task.touch();
            task.clone()
        };
        core.record(
            id,
            "state_changed",
            Some(from),
            Some(TaskState::Queued),
            None,
        );
        drop(core);
        self.write_metadata(&snapshot)?;
        self.notify();
        Ok(snapshot)
    }

    /// Re-runs a failed or cancelled task from the bytes it already holds.
    pub fn retry(&self, id: &str) -> Result<TaskRecord> {
        let mut core = self.core();
        let from = core.state_of(id).ok_or_else(|| unknown_task(id))?;
        if !matches!(from, TaskState::Failed | TaskState::Cancelled) {
            return Err(BrowserStateError::new(
                "task_not_retryable",
                format!("task {id} is {from:?} and cannot be retried"),
            ));
        }
        let snapshot = {
            let Some(task) = core.by_id.get_mut(id) else {
                return Err(unknown_task(id));
            };
            task.attempt = 1;
            task.state = TaskState::Queued;
            task.not_before_ms = None;
            task.pause_requested = false;
            task.cancel_requested = false;
            task.error_code = None;
            task.error_message = None;
            task.completed_at_ms = None;
            task.touch();
            task.clone()
        };
        core.record(
            id,
            "state_changed",
            Some(from),
            Some(TaskState::Queued),
            None,
        );
        drop(core);
        self.write_metadata(&snapshot)?;
        self.notify();
        Ok(snapshot)
    }

    /// Stops a task and drops the bytes it held.
    pub fn cancel(&self, id: &str) -> Result<TaskRecord> {
        let mut core = self.core();
        let from = core.state_of(id).ok_or_else(|| unknown_task(id))?;
        if from == TaskState::Succeeded {
            return Err(BrowserStateError::new(
                "task_not_active",
                format!("task {id} already finished; use download.forget to drop the record"),
            ));
        }
        let (to, kind) = match from {
            TaskState::Cancelled => (TaskState::Cancelled, None),
            TaskState::Downloading | TaskState::Pausing | TaskState::Resolving => {
                (TaskState::Cancelling, Some("state_changed"))
            }
            _ => (TaskState::Cancelled, Some("cancelled")),
        };
        let snapshot = {
            let Some(task) = core.by_id.get_mut(id) else {
                return Err(unknown_task(id));
            };
            task.pause_requested = false;
            task.cancel_requested = true;
            task.not_before_ms = None;
            task.state = to;
            if to == TaskState::Cancelled {
                task.committed_bytes = 0;
                task.total_bytes = None;
                task.target_path = None;
                task.completed_at_ms = Some(now_ms());
                task.cancel_requested = false;
            }
            task.touch();
            task.clone()
        };
        if let Some(kind) = kind {
            core.record(id, kind, Some(from), Some(to), None);
        }
        drop(core);
        if to == TaskState::Cancelled {
            let _ = fs::remove_file(self.part_path(id));
        }
        self.write_metadata(&snapshot)?;
        self.notify();
        Ok(snapshot)
    }

    /// Drops terminal task records and their working directories.
    pub fn forget(&self, ids: &[String]) -> Result<usize> {
        let mut removed = 0usize;
        for id in ids {
            let removed_dir = {
                let mut core = self.core();
                let Some(task) = core.by_id.get(id) else {
                    continue;
                };
                if !task.state.is_terminal() {
                    return Err(BrowserStateError::new(
                        "task_not_terminal",
                        format!(
                            "task {id} is {:?}; cancel it before forgetting it",
                            task.state
                        ),
                    ));
                }
                let state = task.state;
                core.by_id.remove(id);
                core.tasks.retain(|candidate| candidate != id);
                core.record(id, "removed", Some(state), None, None);
                self.metadata_dir(id)
            };
            let _ = fs::remove_dir_all(removed_dir);
            removed += 1;
        }
        Ok(removed)
    }

    /// Result of `download.reveal`: where the finished payload is.
    pub fn reveal(&self, id: &str) -> Result<Value> {
        let task = self.status(id)?;
        if task.state != TaskState::Succeeded {
            return Err(BrowserStateError::new(
                "task_not_completed",
                format!(
                    "task {id} is {:?}; only a finished download has a file to import",
                    task.state
                ),
            ));
        }
        let Some(path) = task.target_path.clone() else {
            return Err(BrowserStateError::new(
                "task_not_completed",
                format!("task {id} finished without publishing a file"),
            ));
        };
        let size_bytes = path_length(Path::new(&path));
        let (kind, archive_format) = classify_download(&task.file_name, task.mime_type.as_deref());
        Ok(json!({
            "id": task.id,
            "path": path,
            "fileName": task.file_name,
            "kind": kind,
            "archiveFormat": archive_format,
            "sizeBytes": size_bytes,
            "url": task.url,
            "title": task.title,
        }))
    }

    /// Tasks touched since `since`, plus the events that describe why.
    pub fn poll(&self, since: u64, limit: usize) -> (u64, Vec<Value>, Vec<DownloadEvent>) {
        let core = self.core();
        let events: Vec<DownloadEvent> = core
            .events
            .iter()
            .filter(|event| event.sequence > since)
            .take(limit.max(1))
            .cloned()
            .collect();
        let mut changed: BTreeSet<&str> = BTreeSet::new();
        for event in &events {
            if !event.task_id.is_empty() {
                changed.insert(event.task_id.as_str());
            }
        }
        let tasks: Vec<Value> = core
            .by_id
            .values()
            .filter(|task| changed.contains(task.id.as_str()) || !task.state.is_terminal())
            .map(TaskRecord::snapshot)
            .collect();
        (core.sequence, tasks, events)
    }

    /// Aggregate counters for `state.snapshot`.
    pub fn stats(&self) -> Value {
        let core = self.core();
        let mut queued = 0usize;
        let mut downloading = 0usize;
        let mut paused = 0usize;
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        let mut cancelled = 0usize;
        let mut total_bytes = 0u64;
        let mut committed_bytes = 0u64;
        let mut bytes_per_second = 0.0f64;
        for task in core.by_id.values() {
            match task.state {
                TaskState::Queued | TaskState::Resolving => queued += 1,
                TaskState::Downloading | TaskState::Pausing | TaskState::Cancelling => {
                    downloading += 1
                }
                TaskState::Paused => paused += 1,
                TaskState::Succeeded => succeeded += 1,
                TaskState::Failed => failed += 1,
                TaskState::Cancelled => cancelled += 1,
            }
            total_bytes += task.total_bytes.unwrap_or(0);
            committed_bytes += task.committed_bytes;
            if let (Some(speed), _) = task.speed_and_eta() {
                bytes_per_second += speed;
            }
        }
        json!({
            "tasks": core.by_id.len(),
            "queued": queued,
            "downloading": downloading,
            "paused": paused,
            "succeeded": succeeded,
            "failed": failed,
            "cancelled": cancelled,
            "totalBytes": total_bytes,
            "committedBytes": committed_bytes,
            "bytesPerSecond": round2(bytes_per_second),
            "maxParallel": core.desired_workers,
            "workers": core.workers.len(),
        })
    }

    // ----------------------------------------------------------------- workers

    /// Runs one attempt of `id`, then either finishes it or re-queues it.
    fn run_attempt(&self, id: &str) {
        let outcome = self.transfer(id);
        let settle = match outcome {
            Attempt::Succeeded(path) => Settle::Succeeded(path.to_string_lossy().into_owned()),
            Attempt::Failed {
                code,
                message,
                retryable,
            } => Settle::Failed {
                code: code.to_string(),
                message,
                retryable,
            },
            Attempt::Paused => Settle::Paused,
            Attempt::Cancelled => Settle::Cancelled,
            Attempt::Interrupted => Settle::Interrupted,
        };

        let mut core = self.core();
        let Some(from) = core.state_of(id) else {
            return;
        };
        let Ok(applied) = apply_settle(&mut core, id, settle) else {
            return;
        };
        core.record(
            id,
            applied.kind,
            Some(from),
            Some(applied.to),
            applied.message.clone(),
        );
        let snapshot = applied.snapshot;
        drop(core);
        if applied.remove_part {
            let _ = fs::remove_file(self.part_path(&snapshot.id));
        }
        let _ = self.write_metadata(&snapshot);
        self.notify();
    }

    /// One real attempt against the network.
    fn transfer(&self, id: &str) -> Attempt {
        let task = match self.status(id) {
            Ok(task) => task,
            Err(_) => return Attempt::Interrupted,
        };
        match self.control_of(id) {
            Control::Cancel => return Attempt::Cancelled,
            Control::Pause => return Attempt::Paused,
            Control::Interrupt => return Attempt::Interrupted,
            Control::Run => {}
        }
        if let Err(error) = fs::create_dir_all(self.metadata_dir(id)) {
            return Attempt::Failed {
                code: "io",
                message: format!("the task directory could not be created: {error}"),
                retryable: true,
            };
        }

        if task.inline_payload {
            return self.finish_inline(&task);
        }

        let material = self.material_for(&task);
        let part_path = self.part_path(id);
        let committed = path_length(&part_path);

        let mut spec = RequestSpec::get(&task.url);
        spec.user_agent = material.user_agent.clone();
        spec.cookie = material.cookie.clone();
        spec.referrer = material.referrer.clone();
        spec.headers = self.transfer_headers(&material, &task);
        if committed > 0 {
            spec.range_from = Some(committed);
            spec.if_range = task.validator.clone();
        }

        let mut response = match transport::send(&spec) {
            Ok(response) => response,
            Err(error) => return self.transport_failure(error),
        };
        let restart = committed > 0 && response.head.status == 416;
        if restart {
            if response.head.total_bytes == Some(committed) {
                return self.complete_with_total(&task, Some(committed));
            }
            // The remote file changed. Leave the part intact until a fresh
            // request succeeds, and never write the 416 response body to it.
            spec.range_from = None;
            spec.if_range = None;
            response = match transport::send(&spec) {
                Ok(response) => response,
                Err(error) => return self.transport_failure(error),
            };
        }
        let head = response.head;

        // Decide whether this response may be appended to the part file.
        let mut append = committed > 0 && !restart;
        if committed > 0 && !restart {
            if head.is_usable_range(committed) {
                append = true;
            } else if head.status == 200 {
                // The server ignored the range or the validator changed, so the
                // part file cannot be spliced and restarts from zero.
                append = false;
            } else {
                return self.status_failure(head.status);
            }
        } else if head.status == 206 {
            // A partial body nobody asked for cannot be trusted as a whole file.
            return Attempt::Failed {
                code: "range_invalid",
                message: format!(
                    "the server answered 206 to a request without a Range header ({})",
                    task.url
                ),
                retryable: false,
            };
        } else if !(200..300).contains(&head.status) {
            return self.status_failure(head.status);
        }

        if head.status == 206 && !head.is_usable_range(committed) {
            // A 206 whose range does not start where it was asked to would splice
            // the file at the wrong offset.
            return Attempt::Failed {
                code: "range_invalid",
                message: format!(
                    "bytes={committed}- was requested and the server answered {}",
                    head.range_start
                        .map(|start| format!("bytes={start}-"))
                        .unwrap_or_else(|| "a range with no start".to_string())
                ),
                retryable: true,
            };
        }

        let validator = head.etag.clone().or_else(|| head.last_modified.clone());
        let total = head
            .total_bytes
            .or(task.expected_bytes)
            .filter(|value| *value > 0);
        let content_type = head
            .content_type
            .as_deref()
            .map(|value| value.split(';').next().unwrap_or(value).trim().to_string())
            .filter(|value| !value.is_empty());
        let resumable = head.accepts_ranges || head.status == 206 || total.is_some();

        {
            let mut core = self.core();
            let Some(record) = core.by_id.get_mut(id) else {
                return Attempt::Interrupted;
            };
            let from = record.state;
            record.state = TaskState::Downloading;
            record.total_bytes = total;
            record.validator = validator;
            record.resumable = resumable;
            if !append {
                record.committed_bytes = 0;
            }
            if content_type.is_some() {
                record.mime_type = content_type;
            }
            record.attempt_start_bytes = record.committed_bytes;
            record.samples.clear();
            record.samples.push_back((now_ms(), record.committed_bytes));
            record.touch();
            core.record(
                id,
                "state_changed",
                Some(from),
                Some(TaskState::Downloading),
                None,
            );
        }

        // A name the server declares is only taken when the caller did not choose
        // one, and it is sanitised before it can reach the file system.
        if let Some(declared) = head
            .content_disposition
            .as_deref()
            .and_then(transport::filename_from_disposition)
        {
            let sanitized = sanitize_file_name(&declared);
            if !sanitized.is_empty() {
                let mut core = self.core();
                if let Some(record) = core.by_id.get_mut(id) {
                    if record.file_name.starts_with("download-") {
                        let (kind, format) =
                            classify_download(&sanitized, record.mime_type.as_deref());
                        record.display_name = sanitized.clone();
                        record.file_name = sanitized;
                        record.kind = kind.to_string();
                        record.archive_format = format.map(str::to_string);
                    }
                }
            }
        }

        let mut file = match open_part_file(&part_path, append) {
            Ok(file) => file,
            Err(error) => {
                return Attempt::Failed {
                    code: "io",
                    message: format!("{} could not be opened: {error}", part_path.display()),
                    retryable: true,
                }
            }
        };

        let mut body = response.body;
        let mut buffer = vec![0u8; READ_BUFFER_BYTES];
        let mut committed = if append { committed } else { 0 };
        let mut last_flush = now_ms();
        loop {
            match self.control_of(id) {
                Control::Cancel => return Attempt::Cancelled,
                Control::Pause => return Attempt::Paused,
                Control::Interrupt => return Attempt::Interrupted,
                Control::Run => {}
            }
            let read = match body.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) => {
                    return Attempt::Failed {
                        code: "network",
                        message: format!("the transfer stopped after {committed} bytes: {error}"),
                        retryable: true,
                    }
                }
            };
            if let Err(error) = file.write_all(&buffer[..read]) {
                return Attempt::Failed {
                    code: "io",
                    message: format!("{} could not be written: {error}", part_path.display()),
                    retryable: false,
                };
            }
            committed += read as u64;
            let now = now_ms();
            let flush = now - last_flush >= METADATA_FLUSH_INTERVAL_MS;
            if flush {
                last_flush = now;
            }
            let (snapshot, emit_progress) = {
                let mut core = self.core();
                let Some(record) = core.by_id.get_mut(id) else {
                    return Attempt::Interrupted;
                };
                record.committed_bytes = committed;
                record.touch();
                record.samples.push_back((now, committed));
                while let Some((at, _)) = record.samples.front() {
                    if now - *at > SPEED_WINDOW_MS {
                        record.samples.pop_front();
                    } else {
                        break;
                    }
                }
                let emit_progress =
                    now - record.last_progress_event_ms >= PROGRESS_EVENT_INTERVAL_MS;
                if emit_progress {
                    record.last_progress_event_ms = now;
                }
                let snapshot = if flush {
                    record.last_metadata_flush_ms = now;
                    Some(record.clone())
                } else {
                    None
                };
                (snapshot, emit_progress)
            };
            if emit_progress {
                let mut core = self.core();
                core.record(
                    id,
                    "progress",
                    Some(TaskState::Downloading),
                    Some(TaskState::Downloading),
                    None,
                );
            }
            if let Some(snapshot) = snapshot {
                let _ = self.write_metadata(&snapshot);
            }
        }
        if let Err(error) = file.flush() {
            return Attempt::Failed {
                code: "io",
                message: format!("{} could not be flushed: {error}", part_path.display()),
                retryable: true,
            };
        }
        drop(file);

        let actual = path_length(&part_path);
        match total {
            Some(total) if actual != total => Attempt::Failed {
                code: "truncated_response",
                message: format!(
                    "the transfer ended at {actual} bytes of the declared {total}; the part file \
                     is kept so the next attempt resumes it"
                ),
                retryable: true,
            },
            Some(_) => self.complete_with_total(&task, total),
            None => {
                // Without a declared size the engine cannot verify the length, so
                // the finished task reports no total instead of a guess.
                if let Some(expected) = task.expected_bytes {
                    if expected != actual {
                        return Attempt::Failed {
                            code: "truncated_response",
                            message: format!(
                                "the page declared {expected} bytes and the transfer ended at {actual}"
                            ),
                            retryable: true,
                        };
                    }
                }
                self.complete_with_total(&task, None)
            }
        }
    }

    fn transfer_headers(
        &self,
        material: &SessionMaterial,
        task: &TaskRecord,
    ) -> Vec<(String, String)> {
        let mut headers = material.headers.clone();
        if let Some(mime) = task
            .mime_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
            {
                headers.push(("Accept".to_string(), mime.to_string()));
            }
        }
        headers
    }

    /// Request material of one task: the named partition, then task overrides.
    fn material_for(&self, task: &TaskRecord) -> SessionMaterial {
        let store = self.store();
        let mut material = store.material_for(task.partition.as_deref());
        let task_material = store.material_for(Some(&format!("task:{}", task.id)));
        drop(store);
        if task_material.user_agent.is_some() {
            material.user_agent = task_material.user_agent;
        }
        if task_material.cookie.is_some() {
            material.cookie = task_material.cookie;
        }
        if task_material.referrer.is_some() {
            material.referrer = task_material.referrer;
        }
        for (name, value) in task_material.headers {
            if let Some(slot) = material
                .headers
                .iter_mut()
                .find(|(existing, _)| existing.eq_ignore_ascii_case(&name))
            {
                slot.1 = value;
            } else {
                material.headers.push((name, value));
            }
        }
        material
    }

    /// Current control request of one task.
    fn control_of(&self, id: &str) -> Control {
        if self.inner.shutdown.load(Ordering::SeqCst) {
            return Control::Interrupt;
        }
        let core = self.core();
        let Some(task) = core.by_id.get(id) else {
            return Control::Interrupt;
        };
        if task.cancel_requested {
            Control::Cancel
        } else if task.pause_requested {
            Control::Pause
        } else {
            Control::Run
        }
    }

    fn transport_failure(&self, error: TransportError) -> Attempt {
        Attempt::Failed {
            code: error.code(),
            message: error.message(),
            retryable: error.retryable(),
        }
    }

    fn status_failure(&self, status: u16) -> Attempt {
        let retryable = status >= 500 || status == 408 || status == 429;
        let hint = match status {
            401 | 403 => " (the resource needs a login the page did not hand over)",
            404 => " (the resource is gone)",
            _ => "",
        };
        Attempt::Failed {
            code: "http_status",
            message: format!("the server answered HTTP {status}{hint}"),
            retryable,
        }
    }

    /// Publishes the part file and returns where it landed.
    ///
    /// Nothing is presented as a finished download before this rename: the part
    /// file is never a result, and an existing target is never overwritten.
    fn complete_with_total(&self, task: &TaskRecord, total: Option<u64>) -> Attempt {
        let part_path = self.part_path(&task.id);
        // A `Content-Disposition` name replaces a generated one while the body is
        // being read, so the publish reads the name and the directory off the live
        // record instead of the snapshot the attempt started with.
        let (file_name, directory) = {
            let core = self.core();
            match core.by_id.get(&task.id) {
                Some(record) => (record.file_name.clone(), PathBuf::from(&record.directory)),
                None => (task.file_name.clone(), PathBuf::from(&task.directory)),
            }
        };
        if let Err(error) = fs::create_dir_all(&directory) {
            return Attempt::Failed {
                code: "io",
                message: format!(
                    "the publish directory {} could not be created: {error}",
                    directory.display()
                ),
                retryable: false,
            };
        }
        let reservation = match reserve_target(&directory, &file_name) {
            Ok(reservation) => reservation,
            Err(error) => {
                return Attempt::Failed {
                    code: error.code,
                    message: error.message,
                    retryable: false,
                };
            }
        };
        let target = reservation.path.clone();
        if let Err(message) = publish_part(&part_path, &reservation) {
            // The claim is released, so a later attempt can take the name again
            // and nothing is left behind under it.
            let _ = fs::remove_file(&reservation.path);
            return Attempt::Failed {
                code: "io",
                message,
                retryable: false,
            };
        }
        if let Some(record) = self.core().by_id.get_mut(&task.id) {
            record.total_bytes = total;
            if let Some(total) = total {
                record.committed_bytes = total;
            }
            let (kind, format) = classify_download(&record.file_name, record.mime_type.as_deref());
            record.kind = kind.to_string();
            record.archive_format = format.map(str::to_string);
        }
        Attempt::Succeeded(target)
    }

    /// Publishes a body the page produced itself.
    fn finish_inline(&self, task: &TaskRecord) -> Attempt {
        let actual = path_length(&self.part_path(&task.id));
        // A size the page declared is checked first, because that is the number
        // the browser really knew when it handed the payload over.
        if let Some(expected) = task.expected_bytes {
            if expected != actual {
                return Attempt::Failed {
                    code: "truncated_response",
                    message: format!(
                        "the page declared {expected} bytes and {actual} bytes arrived"
                    ),
                    retryable: false,
                };
            }
        }
        match task.total_bytes {
            Some(total) if total != actual => Attempt::Failed {
                code: "inline_payload_lost",
                message: format!(
                    "the page payload was {total} bytes and {actual} bytes are on disk"
                ),
                retryable: false,
            },
            _ => self.complete_with_total(task, Some(actual)),
        }
    }
}

/// What one attempt decided.
enum Attempt {
    Succeeded(PathBuf),
    Failed {
        code: &'static str,
        message: String,
        retryable: bool,
    },
    Paused,
    Cancelled,
    Interrupted,
}

/// How one attempt was written back into the registry.
enum Settle {
    Succeeded(String),
    Failed {
        code: String,
        message: String,
        retryable: bool,
    },
    Paused,
    Cancelled,
    Interrupted,
}

/// Outcome of writing a settle decision into one task record.
struct Applied {
    kind: &'static str,
    to: TaskState,
    message: Option<String>,
    remove_part: bool,
    snapshot: TaskRecord,
}

/// Writes one settle decision into the registry, keeping the code readable.
fn apply_settle(core: &mut Core, id: &str, settle: Settle) -> std::result::Result<Applied, ()> {
    let Some(task) = core.by_id.get_mut(id) else {
        return Err(());
    };
    let applied = match settle {
        Settle::Succeeded(path) => {
            task.state = TaskState::Succeeded;
            task.target_path = Some(path);
            task.error_code = None;
            task.error_message = None;
            task.completed_at_ms = Some(now_ms());
            task.touch();
            Applied {
                kind: "succeeded",
                to: TaskState::Succeeded,
                message: None,
                remove_part: false,
                snapshot: task.clone(),
            }
        }
        Settle::Failed {
            code,
            message,
            retryable,
        } => {
            task.attempt += 1;
            task.error_code = Some(code);
            task.error_message = Some(message.clone());
            if !retryable || task.attempt > task.max_attempts {
                task.state = TaskState::Failed;
                task.touch();
                Applied {
                    kind: "failed",
                    to: TaskState::Failed,
                    message: Some(message),
                    remove_part: false,
                    snapshot: task.clone(),
                }
            } else {
                let delay = retry_delay_ms(task.attempt);
                task.state = TaskState::Queued;
                task.not_before_ms = Some(now_ms() + delay);
                task.touch();
                Applied {
                    kind: "retry_scheduled",
                    to: TaskState::Queued,
                    message: Some(format!("{message}; attempt {} in {delay} ms", task.attempt)),
                    remove_part: false,
                    snapshot: task.clone(),
                }
            }
        }
        Settle::Paused => {
            task.state = TaskState::Paused;
            task.pause_requested = false;
            task.touch();
            Applied {
                kind: "state_changed",
                to: TaskState::Paused,
                message: None,
                remove_part: false,
                snapshot: task.clone(),
            }
        }
        Settle::Cancelled => {
            task.state = TaskState::Cancelled;
            task.cancel_requested = false;
            task.committed_bytes = 0;
            task.total_bytes = None;
            task.target_path = None;
            task.completed_at_ms = Some(now_ms());
            task.touch();
            Applied {
                kind: "cancelled",
                to: TaskState::Cancelled,
                message: None,
                remove_part: true,
                snapshot: task.clone(),
            }
        }
        Settle::Interrupted => {
            task.state = TaskState::Queued;
            task.pause_requested = false;
            task.cancel_requested = false;
            task.touch();
            Applied {
                kind: "state_changed",
                to: TaskState::Queued,
                message: None,
                remove_part: false,
                snapshot: task.clone(),
            }
        }
    };
    Ok(applied)
}

/// Control request read between two socket reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Control {
    Run,
    Pause,
    Cancel,
    Interrupt,
}

fn worker_loop(inner: Arc<Inner>, index: u64) {
    loop {
        let next = {
            let mut core = inner
                .core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                if inner.shutdown.load(Ordering::SeqCst) {
                    core.workers.remove(&index);
                    core.retiring.remove(&index);
                    inner.signal.notify_all();
                    return;
                }
                if core.retiring.remove(&index) {
                    core.workers.remove(&index);
                    inner.signal.notify_all();
                    return;
                }
                let now = now_ms();
                if let Some(id) = core.take_runnable(now) {
                    break Some(id);
                }
                let wait = core.next_wake_ms(now);
                let (guard, _) = inner
                    .signal
                    .wait_timeout(core, Duration::from_millis(wait))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                core = guard;
            }
        };
        if let Some(id) = next {
            let engine = DownloadEngine {
                inner: Arc::clone(&inner),
            };
            engine.run_attempt(&id);
        }
    }
}

fn retry_delay_ms(attempt: u32) -> i64 {
    let shift = attempt.saturating_sub(1).min(6);
    (RETRY_BASE_DELAY_MS << shift).min(RETRY_MAX_DELAY_MS)
}

fn clamp_parallel(value: usize) -> usize {
    value.clamp(1, MAX_PARALLEL_LIMIT)
}

fn path_length(path: &Path) -> u64 {
    fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn unknown_task(id: &str) -> BrowserStateError {
    BrowserStateError::new("task_not_found", format!("no download task {id}"))
}

fn open_part_file(path: &Path, append: bool) -> std::io::Result<fs::File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if append {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .read(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length))?;
        Ok(file)
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }
}

/// Writes through a sibling temporary file and renames it into place.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            BrowserStateError::io(format!(
                "{} could not be created: {error}",
                parent.display()
            ))
        })?;
    }
    let temporary = path.with_extension("writing");
    fs::write(&temporary, bytes).map_err(|error| {
        BrowserStateError::io(format!(
            "{} could not be written: {error}",
            temporary.display()
        ))
    })?;
    fs::rename(&temporary, path).map_err(|error| {
        BrowserStateError::io(format!("{} could not be replaced: {error}", path.display()))
    })
}

/// A publish name this task owns.
///
/// The claim is the file itself: [`reserve_target`] creates it with `create_new`,
/// so a name another task already claimed fails with `AlreadyExists` instead of
/// being shared. Nothing is published under the name until the complete part file
/// replaces the placeholder.
#[derive(Debug)]
struct Reservation {
    path: PathBuf,
}

/// Claims the next free publish name for `file_name` in `directory`.
///
/// `directory` must exist. An exhausted directory is an error: falling back to a
/// taken name would overwrite a file this engine promised not to overwrite.
fn reserve_target(directory: &Path, file_name: &str) -> Result<Reservation> {
    reserve_target_within(directory, file_name, PUBLISH_NAME_LIMIT)
}

fn reserve_target_within(directory: &Path, file_name: &str, limit: usize) -> Result<Reservation> {
    let (stem, extension) = split_name(file_name);
    for index in 0..limit {
        let name = match index {
            0 => file_name.to_string(),
            index => match &extension {
                Some(extension) => format!("{stem} ({index}).{extension}"),
                None => format!("{stem} ({index})"),
            },
        };
        let path = directory.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                drop(file);
                return Ok(Reservation { path });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(BrowserStateError::io(format!(
                    "{} could not be claimed: {error}",
                    path.display()
                )));
            }
        }
    }
    Err(BrowserStateError::io(format!(
        "every name for {file_name} is taken in {}; tried {limit} names",
        directory.display()
    )))
}

/// Whether a rename failed only because its two paths are on different volumes.
///
/// This is the one rename failure the engine recovers from. Windows reports
/// `ERROR_NOT_SAME_DEVICE` (17) for a move across drives; the standard library
/// maps it to `CrossesDevices`, and the raw code is checked as well so a build
/// that reports it differently still takes the copy path.
fn is_cross_device(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::CrossesDevices
        || (cfg!(windows) && error.raw_os_error() == Some(17))
}

/// Moves the part file onto the claimed name.
///
/// A rename publishes: the name goes from an empty placeholder to the complete
/// file in one step, or stays a placeholder. Only a rename that really crosses a
/// volume falls back to a copy, and that copy is written to a temporary file in
/// the target directory first, so a half copied body is never visible under the
/// published name.
fn publish_part(part_path: &Path, reservation: &Reservation) -> std::result::Result<(), String> {
    match fs::rename(part_path, &reservation.path) {
        Ok(()) => Ok(()),
        Err(error) if is_cross_device(&error) => {
            let temporary = sibling_temporary(&reservation.path);
            let copied = fs::copy(part_path, &temporary)
                .and_then(|_| fs::rename(&temporary, &reservation.path));
            if let Err(error) = copied {
                let _ = fs::remove_file(&temporary);
                return Err(format!(
                    "{} could not be copied to {}: {error}",
                    part_path.display(),
                    reservation.path.display()
                ));
            }
            let _ = fs::remove_file(part_path);
            Ok(())
        }
        Err(error) => Err(format!(
            "{} could not be moved to {}: {error}",
            part_path.display(),
            reservation.path.display()
        )),
    }
}

/// `dir/name.ext.publishing`, the file a cross-volume publish fills first.
fn sibling_temporary(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| {
            let mut name = name.to_os_string();
            name.push(".publishing");
            name
        })
        .unwrap_or_else(|| std::ffi::OsString::from("publish.publishing"));
    path.with_file_name(name)
}

fn split_name(file_name: &str) -> (String, Option<String>) {
    match file_name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            (stem.to_string(), Some(extension.to_string()))
        }
        _ => (file_name.to_string(), None),
    }
}

/// The name a task publishes under, chosen from the request, then the URL.
fn resolve_file_name(request: &EnqueueRequest, ordinal: u64) -> String {
    if let Some(name) = request.file_name.as_deref() {
        let sanitized = sanitize_file_name(name);
        if !sanitized.is_empty() {
            return sanitized;
        }
    }
    if let Some(segment) = url_last_segment(&request.url) {
        let sanitized = sanitize_file_name(&percent_decode(&segment));
        if !sanitized.is_empty() && sanitized.contains('.') {
            return sanitized;
        }
    }
    format!("download-{ordinal}")
}

fn url_last_segment(url: &str) -> Option<String> {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    // Only the path is a name source. A URL whose path is empty or ends at a
    // directory separator names nothing, and a host is not a file name.
    let path = match without_query.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map(|(_, path)| path).unwrap_or(""),
        None => without_query,
    };
    let segment = path.rsplit('/').next().unwrap_or("");
    if segment.is_empty() {
        return None;
    }
    Some(segment.to_string())
}

/// Strips everything a file name must not carry on Windows or POSIX.
pub fn sanitize_file_name(name: &str) -> String {
    let trimmed = name.trim().trim_matches(['.', ' ']);
    let mut out = String::with_capacity(trimmed.len());
    for character in trimmed.chars() {
        let rejected = character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
            );
        out.push(if rejected { '_' } else { character });
    }
    let mut out = out.trim_matches(['.', '_', ' ']).to_string();
    if out.len() > 180 {
        let (stem, extension) = split_name(&out);
        let keep = 180usize.saturating_sub(extension.as_ref().map_or(0, |value| value.len() + 1));
        let stem: String = stem.chars().take(keep).collect();
        out = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem,
        };
    }
    if out.is_empty() || out == "." || out == ".." {
        String::new()
    } else {
        out
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where a task publishes: the requested directory, else `<storageRoot>/downloads`.
fn resolve_directory(engine: &DownloadEngine, requested: Option<&str>) -> PathBuf {
    let Some(requested) = requested.map(str::trim).filter(|value| !value.is_empty()) else {
        return engine.work_root().to_path_buf();
    };
    let path = PathBuf::from(requested);
    if path.is_absolute() {
        path
    } else {
        engine.storage_root().join(path)
    }
}

/// Archive family of a name, or `None` when it is an ordinary file.
pub fn archive_format(name: &str, mime_type: Option<&str>) -> Option<&'static str> {
    let lowered = name.trim().to_ascii_lowercase();
    for (suffix, format) in [
        (".tar.gz", "tar.gz"),
        (".tgz", "tar.gz"),
        (".tar.bz2", "tar.bz2"),
        (".tbz2", "tar.bz2"),
        (".tar.xz", "tar.xz"),
        (".txz", "tar.xz"),
        (".tar.zst", "tar.zst"),
        (".tar", "tar"),
        (".zip", "zip"),
        (".rar", "rar"),
        (".7z", "7z"),
        (".gz", "gz"),
        (".bz2", "bz2"),
        (".xz", "xz"),
        (".zst", "zst"),
        (".lzh", "lzh"),
        (".lha", "lzh"),
        (".cab", "cab"),
        (".iso", "iso"),
        (".apk", "apk"),
        (".aab", "aab"),
        (".jar", "jar"),
        (".war", "jar"),
        (".wim", "wim"),
        (".arj", "arj"),
    ] {
        if lowered.ends_with(suffix) {
            return Some(format);
        }
    }
    let mime = mime_type.map(|value| value.to_ascii_lowercase())?;
    let mime = mime.split(';').next().unwrap_or(&mime).trim();
    match mime {
        "application/zip" | "application/x-zip-compressed" => Some("zip"),
        "application/x-rar-compressed" | "application/vnd.rar" => Some("rar"),
        "application/x-7z-compressed" => Some("7z"),
        "application/x-tar" => Some("tar"),
        "application/gzip" | "application/x-gzip" => Some("gz"),
        "application/x-bzip2" => Some("bz2"),
        "application/x-xz" => Some("xz"),
        "application/vnd.android.package-archive" => Some("apk"),
        _ => None,
    }
}

/// Classification handed to the import hand-off.
pub fn classify_download(
    name: &str,
    mime_type: Option<&str>,
) -> (&'static str, Option<&'static str>) {
    match archive_format(name, mime_type) {
        Some(format) => ("archive", Some(format)),
        None => ("file", None),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn archive_formats_are_recognised_from_name_and_mime() {
        assert_eq!(archive_format("game.zip", None), Some("zip"));
        assert_eq!(archive_format("GAME.ZIP", None), Some("zip"));
        assert_eq!(archive_format("pack.tar.gz", None), Some("tar.gz"));
        assert_eq!(archive_format("app.apk", None), Some("apk"));
        assert_eq!(archive_format("setup.7z", None), Some("7z"));
        assert_eq!(archive_format("movie.mkv", None), None);
        assert_eq!(
            archive_format("payload.bin", Some("application/zip")),
            Some("zip")
        );
        assert_eq!(
            classify_download("game.zip", None),
            ("archive", Some("zip"))
        );
        assert_eq!(classify_download("notes.txt", None), ("file", None));
    }

    #[test]
    fn file_names_never_carry_a_path_or_control_character() {
        assert_eq!(sanitize_file_name("..\\..\\evil.zip"), "evil.zip");
        assert_eq!(sanitize_file_name("C:\\games\\a.zip"), "C__games_a.zip");
        assert_eq!(sanitize_file_name("  ..  "), "");
        assert_eq!(sanitize_file_name("ok name.zip"), "ok name.zip");
        assert_eq!(sanitize_file_name("a\u{0}b.zip"), "a_b.zip");
    }

    #[test]
    fn retry_delay_grows_then_stops_at_the_ceiling() {
        assert_eq!(retry_delay_ms(1), RETRY_BASE_DELAY_MS);
        assert_eq!(retry_delay_ms(2), RETRY_BASE_DELAY_MS * 2);
        assert_eq!(retry_delay_ms(20), RETRY_MAX_DELAY_MS);
    }

    #[test]
    fn the_last_url_segment_ignores_query_and_fragment() {
        assert_eq!(
            url_last_segment("https://example.com/a/game.zip?token=1#x"),
            Some("game.zip".to_string())
        );
        // A URL without a path names nothing: the caller falls back to
        // `download-<ordinal>` instead of turning a host into a file name.
        assert_eq!(url_last_segment("https://example.com/"), None);
        assert_eq!(url_last_segment("https://example.com"), None);
        assert_eq!(url_last_segment("https://example.com/a/"), None);
    }

    #[test]
    fn a_publish_name_is_claimed_exclusively() {
        let directory =
            std::env::temp_dir().join(format!("gamelaucher-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("temporary directory");

        let first = reserve_target(&directory, "game.zip").expect("the name is free");
        assert_eq!(first.path, directory.join("game.zip"));
        // The claim is the file, so a second task with the same name cannot take
        // it even though nothing has been published into it yet.
        let second = reserve_target(&directory, "game.zip").expect("the next name is free");
        assert_eq!(second.path, directory.join("game (1).zip"));

        // An existing file under the name keeps its bytes.
        fs::write(&first.path, b"published").expect("the first file is writable");
        let third = reserve_target(&directory, "game.zip").expect("the next name is free");
        assert_eq!(third.path, directory.join("game (2).zip"));
        assert_eq!(
            fs::read(&first.path).expect("the first file is readable"),
            b"published"
        );

        // An exhausted directory is an error, never a taken name.
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_exhausted_publish_directory_is_an_error() {
        let directory =
            std::env::temp_dir().join(format!("gamelaucher-publish-full-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("temporary directory");
        for _ in 0..2 {
            reserve_target_within(&directory, "game.zip", 2).expect("a free name");
        }
        let error = reserve_target_within(&directory, "game.zip", 2)
            .expect_err("a full directory is refused");
        assert!(error.message.contains("game.zip"), "{}", error.message);
        assert!(
            directory.join("game.zip").exists(),
            "the refused call must leave the first claim alone"
        );
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn only_a_cross_volume_rename_is_treated_as_cross_device() {
        assert!(!is_cross_device(&std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied"
        )));
        assert!(!is_cross_device(&std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing"
        )));
    }

    #[test]
    fn parallel_requests_are_clamped_into_the_supported_range() {
        assert_eq!(clamp_parallel(0), 1);
        assert_eq!(clamp_parallel(3), 3);
        assert_eq!(clamp_parallel(99), MAX_PARALLEL_LIMIT);
    }
}
