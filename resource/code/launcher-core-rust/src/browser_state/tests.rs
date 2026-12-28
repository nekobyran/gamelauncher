//! Browser state tests.
//!
//! Every test drives the engine through the resources dispatch envelope the C ABI
//! carries, so what is verified is the shipped method rather than a second code
//! path. The network tests talk to a real loopback HTTP server that honours byte
//! ranges, which is what makes a resumed offset a measurement instead of an
//! assumption.

use super::fixture::{sample_zip, Fixture};
use super::*;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// The engine is one process wide, so the tests run one at a time.
pub(crate) fn exclusive() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn temp_root(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "gamelaucher-browser-state-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("the temporary storage root exists");
    path
}

/// One storage root plus the exclusive engine lock.
struct Session {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Session {
    fn new(tag: &str) -> Self {
        let lock = exclusive();
        shutdown();
        Self {
            root: temp_root(tag),
            _lock: lock,
        }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn envelope(&self, method: &str, arguments: Value) -> String {
        json!({
            "method": format!("{DISPATCH_NAMESPACE}.{method}"),
            "arguments": arguments,
            "storageRoot": self.root.to_string_lossy(),
        })
        .to_string()
    }

    fn envelope_for(&self, method: &str, arguments: Value, root: &Path) -> String {
        json!({
            "method": format!("{DISPATCH_NAMESPACE}.{method}"),
            "arguments": arguments,
            "storageRoot": root.to_string_lossy(),
        })
        .to_string()
    }

    fn call(&self, method: &str, arguments: Value) -> Value {
        let response = dispatch_json(&self.envelope(method, arguments));
        serde_json::from_str(&response)
            .unwrap_or_else(|error| panic!("the response is not JSON ({error}): {response}"))
    }

    fn ok(&self, method: &str, arguments: Value) -> Value {
        let value = self.call(method, arguments);
        assert_eq!(
            value["ok"].as_bool(),
            Some(true),
            "expected success: {value}"
        );
        value["result"].clone()
    }

    fn failed(&self, method: &str, arguments: Value) -> String {
        let value = self.call(method, arguments);
        assert_eq!(
            value["ok"].as_bool(),
            Some(false),
            "expected failure: {value}"
        );
        value["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn initialize(&self) -> Value {
        self.ok("state.initialize", json!({}))
    }

    fn enqueue(&self, arguments: Value) -> Value {
        self.ok("download.enqueue", arguments)
    }

    fn task(&self, id: &str) -> Value {
        self.ok("download.status", json!({ "id": id }))
    }

    fn state_of(&self, id: &str) -> String {
        self.task(id)["state"]
            .as_str()
            .unwrap_or("unknown")
            .to_string()
    }

    fn wait_state(&self, id: &str, want: &str, timeout: Duration) -> Value {
        let reached = wait_until(timeout, || self.state_of(id) == want);
        let current = self.task(id);
        assert!(reached, "task {id} did not reach {want}: {current}");
        current
    }

    fn part_path(&self, id: &str) -> PathBuf {
        self.root
            .join("downloads")
            .join(".tasks")
            .join(id)
            .join("payload.part")
    }

    fn published(&self, name: &str) -> PathBuf {
        self.root.join("downloads").join(name)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        shutdown();
        // Give a worker that is still unwinding a moment before the directory goes.
        thread::sleep(Duration::from_millis(120));
        shutdown();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if predicate() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

// --------------------------------------------------------------- state store

#[test]
fn history_bookmarks_and_cache_round_trip_over_the_dispatch() {
    let session = Session::new("store");
    session.initialize();

    let first = session.ok(
        "history.upsert",
        json!({ "url": "https://example.com/a", "title": "A" }),
    );
    assert_eq!(first["host"].as_str(), Some("example.com"));
    // A repeat visit folds into the existing row instead of adding one.
    let again = session.ok(
        "history.upsert",
        json!({ "url": "https://EXAMPLE.com/a#section", "title": "A again" }),
    );
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["visits"].as_u64(), Some(2));
    session.ok(
        "history.upsert",
        json!({ "url": "https://example.com/b", "title": "B" }),
    );

    let listed = session.ok("history.list", json!({ "query": "B" }));
    assert_eq!(listed["total"].as_u64(), Some(1));
    assert_eq!(listed["entries"][0]["title"].as_str(), Some("B"));

    assert_eq!(
        session.ok("history.remove", json!({ "ids": [first["id"]] }))["removed"].as_u64(),
        Some(1)
    );
    assert_eq!(
        session.ok("history.clear", json!({}))["removed"].as_u64(),
        Some(1)
    );

    let bookmark = session.ok(
        "bookmark.upsert",
        json!({
            "url": "https://example.com/game",
            "title": "游戏",
            "tags": ["galgame", "galgame"],
        }),
    );
    assert_eq!(bookmark["folder"].as_str(), Some(""));
    assert_eq!(bookmark["tags"].as_array().map(Vec::len), Some(1));
    session.ok(
        "bookmark.upsert",
        json!({ "url": "https://example.com/other", "title": "other" }),
    );
    assert_eq!(
        session.ok(
            "bookmark.move",
            json!({ "ids": [bookmark["id"]], "folder": "galgame" })
        )["updated"]
            .as_u64(),
        Some(1)
    );
    let folder_view = session.ok("bookmark.list", json!({ "folder": "galgame" }));
    assert_eq!(folder_view["total"].as_u64(), Some(1));
    assert_eq!(folder_view["folders"][0].as_str(), Some("galgame"));
    assert_eq!(
        session.ok("bookmark.remove", json!({ "ids": [bookmark["id"]] }))["removed"].as_u64(),
        Some(1)
    );

    let put = session.ok(
        "cache.put",
        json!({
            "namespace": "page",
            "key": "https://example.com/a",
            "text": "cached body",
            "contentType": "text/html",
            "sourceUrl": "https://example.com/a",
        }),
    );
    assert_eq!(put["entry"]["sizeBytes"].as_u64(), Some(11));
    let hit = session.ok(
        "cache.get",
        json!({ "namespace": "page", "key": "https://example.com/a" }),
    );
    assert_eq!(hit["hit"].as_bool(), Some(true));
    assert_eq!(hit["text"].as_str(), Some("cached body"));
    assert_eq!(
        hit["bytesBase64"].as_str(),
        Some(encode_base64(b"cached body").as_str())
    );
    let stats = session.ok("cache.stats", json!({}));
    assert_eq!(stats["entries"].as_u64(), Some(1));
    assert_eq!(stats["totalBytes"].as_u64(), Some(11));

    let evicted = session.ok(
        "cache.evict",
        json!({ "namespace": "page", "key": "https://example.com/a" }),
    );
    assert_eq!(evicted["removed"].as_u64(), Some(1));
    assert_eq!(evicted["freedBytes"].as_u64(), Some(11));
    assert_eq!(
        session.ok(
            "cache.get",
            json!({ "namespace": "page", "key": "https://example.com/a" })
        )["hit"]
            .as_bool(),
        Some(false)
    );
}

#[test]
fn the_state_documents_land_under_the_storage_root() {
    let session = Session::new("documents");
    let opened = session.initialize();
    assert_eq!(opened["namespace"].as_str(), Some(DISPATCH_NAMESPACE));
    assert_eq!(opened["transport"].as_str(), Some(transport::TRANSPORT_ID));
    assert_eq!(
        opened["operations"].as_array().map(Vec::len),
        Some(OPERATIONS.len())
    );
    assert_eq!(
        session.ok(
            "history.upsert",
            json!({ "url": "https://example.com/a", "title": "A" })
        )["title"]
            .as_str(),
        Some("A")
    );
    session.ok(
        "session.update",
        json!({ "partition": "main", "cookie": "session=1" }),
    );

    let state = session.path().join("browser").join("state.json");
    let private = session.path().join("browser").join("session.json");
    assert!(state.exists(), "{} was not written", state.display());
    assert!(private.exists(), "{} was not written", private.display());
    let state_text = fs::read_to_string(&state).expect("state.json is readable");
    assert!(state_text.contains("https://example.com/a"));
    assert!(
        !state_text.contains("session=1"),
        "state.json must not hold secrets"
    );

    // A second initialize on the same root reports the same open engine.
    let again = session.initialize();
    assert_eq!(again["storageRoot"], opened["storageRoot"]);
}

#[test]
fn session_material_never_comes_back_out_of_a_method() {
    let session = Session::new("session");
    session.initialize();
    let secret = "super-secret-cookie-value";
    let agent = "SecretAgent/9.9";
    let updated = session.ok(
        "session.update",
        json!({
            "partition": "main",
            "cookie": secret,
            "userAgent": agent,
            "referrer": "https://example.com/from",
            "headers": { "X-Test": "1" },
        }),
    );
    assert_eq!(updated["hasCookie"].as_bool(), Some(true));
    assert_eq!(updated["hasUserAgent"].as_bool(), Some(true));
    assert_eq!(updated["cookieBytes"].as_u64(), Some(secret.len() as u64));

    let status = dispatch_json(&session.envelope("session.status", json!({})));
    assert!(!status.contains(secret), "a cookie leaked out: {status}");
    assert!(!status.contains(agent), "a user agent leaked out: {status}");
    let partitions = session.ok("session.status", json!({}));
    assert_eq!(partitions["partitionCount"].as_u64(), Some(1));
    assert_eq!(
        partitions["partitions"][0]["hasReferrer"].as_bool(),
        Some(true)
    );

    // The private document does hold the value, which is what makes the absence
    // in every method response meaningful.
    let private = fs::read_to_string(session.path().join("browser").join("session.json"))
        .expect("session.json is readable");
    assert!(private.contains(secret));

    assert_eq!(
        session.ok("session.clear", json!({ "partition": "main" }))["cleared"].as_u64(),
        Some(1)
    );
    assert_eq!(
        session.ok("session.status", json!({}))["partitionCount"].as_u64(),
        Some(0)
    );
}

#[test]
fn the_shared_session_reader_serves_the_live_state() {
    let session = Session::new("session-reader");
    session.initialize();
    session.ok(
        "session.update",
        json!({
            "partition": "example.com",
            "cookie": "sid=1",
            "userAgent": "Agent/1",
        }),
    );
    let material = session_materials(session.path()).expect("the live state reads");
    let entry = material
        .get("example.com")
        .expect("the pushed partition is served");
    assert_eq!(entry.cookie.as_deref(), Some("sid=1"));
    assert_eq!(entry.user_agent.as_deref(), Some("Agent/1"));

    // The reader answers from the open engine, so an update that lands after the
    // first read is visible without reopening the store.
    session.ok(
        "session.update",
        json!({ "partition": "example.com", "cookie": "sid=2" }),
    );
    let refreshed = session_materials(session.path()).expect("the live state reads");
    assert_eq!(
        refreshed["example.com"].cookie.as_deref(),
        Some("sid=2"),
        "the reader answered from a stale copy of the store"
    );
    assert_eq!(
        refreshed["example.com"].user_agent.as_deref(),
        Some("Agent/1"),
        "an update keeps the fields it did not mention"
    );

    session.ok("session.clear", json!({}));
    assert!(
        session_materials(session.path())
            .expect("the live state reads")
            .is_empty(),
        "cleared material is still served"
    );
}

#[test]
fn the_cache_drops_expired_rows_then_the_least_recently_used() {
    let session = Session::new("cache-eviction");
    session.ok("state.initialize", json!({ "cacheLimitBytes": 9000 }));

    for key in ["one", "two"] {
        session.ok(
            "cache.put",
            json!({
                "namespace": "page",
                "key": key,
                "bytesBase64": encode_base64(&vec![7u8; 4096]),
            }),
        );
    }
    // A short pause keeps the last-access ordering unambiguous.
    thread::sleep(Duration::from_millis(15));
    session.ok(
        "cache.put",
        json!({
            "namespace": "page",
            "key": "three",
            "bytesBase64": encode_base64(&vec![7u8; 4096]),
        }),
    );

    let listed = session.ok("cache.list", json!({ "namespace": "page" }));
    assert_eq!(listed["total"].as_u64(), Some(2), "{listed}");
    assert_eq!(
        session.ok("cache.get", json!({ "namespace": "page", "key": "one" }))["hit"].as_bool(),
        Some(false)
    );
    assert_eq!(
        session.ok("cache.get", json!({ "namespace": "page", "key": "three" }))["hit"].as_bool(),
        Some(true)
    );

    // A zero-lifetime row is treated as absent on the next read.
    session.ok(
        "cache.put",
        json!({ "namespace": "tmp", "key": "short", "text": "x", "ttlMs": 1 }),
    );
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        session.ok("cache.get", json!({ "namespace": "tmp", "key": "short" }))["hit"].as_bool(),
        Some(false)
    );
}

// ------------------------------------------------------------------ downloads

#[test]
fn a_real_zip_is_downloaded_published_and_offered_for_import() {
    let session = Session::new("download-zip");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/zip", server.base()),
        "fileName": "game.zip",
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    assert_eq!(task["kind"].as_str(), Some("archive"));
    assert_eq!(task["archiveFormat"].as_str(), Some("zip"));

    let finished = session.wait_state(&id, "succeeded", Duration::from_secs(30));
    assert_eq!(
        finished["totalBytes"].as_u64(),
        Some(sample_zip().len() as u64)
    );
    assert_eq!(
        finished["committedBytes"].as_u64(),
        Some(sample_zip().len() as u64)
    );

    let revealed = session.ok("download.reveal", json!({ "id": id }));
    assert_eq!(revealed["kind"].as_str(), Some("archive"));
    assert_eq!(revealed["archiveFormat"].as_str(), Some("zip"));
    let published = PathBuf::from(revealed["path"].as_str().expect("a published path"));
    assert_eq!(published, session.published("game.zip"));
    let bytes = fs::read(&published).expect("the published file is readable");
    assert_eq!(
        bytes,
        sample_zip(),
        "the published bytes differ from the resource"
    );
    assert_eq!(&bytes[..4], b"PK\x03\x04", "the payload is not a zip");
    assert!(
        !session.part_path(&id).exists(),
        "a published task must not leave a part file behind"
    );

    assert_eq!(
        session.ok("download.list", json!({ "status": "completed" }))["total"].as_u64(),
        Some(1)
    );
    assert_eq!(
        session.ok("download.forget", json!({ "ids": [id.clone()] }))["removed"].as_u64(),
        Some(1)
    );
    assert_eq!(
        session.failed("download.status", json!({ "id": id })),
        error_codes::TASK_NOT_FOUND
    );
    assert!(
        published.exists(),
        "forgetting a record must not delete the file"
    );
}

#[test]
fn a_response_that_declares_more_bytes_than_it_sends_is_never_a_success() {
    let session = Session::new("download-truncated");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/truncate", server.base()),
        "fileName": "half.zip",
        "maxAttempts": 1,
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    let reached = wait_until(Duration::from_secs(20), || {
        matches!(session.state_of(&id).as_str(), "failed" | "succeeded")
    });
    assert!(reached, "the task stayed in {}", session.state_of(&id));
    let finished = session.task(&id);
    assert_eq!(finished["state"].as_str(), Some("failed"), "{finished}");
    let code = finished["errorCode"].as_str().unwrap_or_default();
    assert!(
        matches!(code, "truncated_response" | "network"),
        "unexpected error code {code} in {finished}"
    );
    assert!(
        finished["targetPath"].is_null(),
        "a truncated transfer must not publish a file: {finished}"
    );
    assert!(
        !session.published("half.zip").exists(),
        "a truncated transfer must not publish a file"
    );
}

#[test]
fn pause_and_resume_continue_from_a_real_byte_range() {
    let session = Session::new("download-pause");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/slow?chunks=14&delayMs=80", server.base()),
        "fileName": "big.zip",
    }));
    let id = task["id"].as_str().expect("a task id").to_string();

    let progressed = wait_until(Duration::from_secs(15), || {
        let current = session.task(&id);
        current["state"].as_str() == Some("downloading")
            && current["committedBytes"].as_u64().unwrap_or(0) > 4096
    });
    assert!(
        progressed,
        "the transfer never started: {}",
        session.task(&id)
    );

    let paused = session.ok("download.pause", json!({ "id": id }));
    assert!(
        matches!(paused["state"].as_str(), Some("pausing") | Some("paused")),
        "{paused}"
    );
    let paused = session.wait_state(&id, "paused", Duration::from_secs(15));
    let held = fs::metadata(session.part_path(&id))
        .expect("the part file is kept")
        .len();
    assert!(held > 0, "nothing was kept to resume from");
    assert_eq!(
        paused["committedBytes"].as_u64(),
        Some(held),
        "the reported progress must match the part file"
    );

    session.ok("download.resume", json!({ "id": id }));
    let finished = session.wait_state(&id, "succeeded", Duration::from_secs(40));
    assert_eq!(
        finished["totalBytes"].as_u64(),
        Some(sample_zip().len() as u64)
    );
    assert_eq!(
        fs::read(session.published("big.zip")).expect("the published file"),
        sample_zip()
    );

    let ranged: Vec<_> = server
        .requests_for("/slow")
        .into_iter()
        .filter_map(|record| record.range)
        .collect();
    assert_eq!(
        ranged.len(),
        1,
        "exactly one resume was expected: {ranged:?}"
    );
    assert_eq!(
        ranged[0],
        format!("bytes={held}-"),
        "the resume did not ask for the byte the part file ended at"
    );
    let requests = server.requests_for("/slow");
    assert!(requests.iter().all(|request| request.method == "GET"));
    assert_eq!(
        requests.last().unwrap().if_range.as_deref(),
        Some("\"fixture-v1\"")
    );
}

#[test]
fn changed_file_416_restarts_without_writing_the_error_body() {
    let session = Session::new("download-shrinking");
    let server = Fixture::start();
    session.initialize();
    let task = session
        .enqueue(json!({"url":format!("{}/shrinking", server.base()), "fileName":"changed.bin"}));
    let id = task["id"].as_str().unwrap();
    assert!(wait_until(Duration::from_secs(5), || session.task(id)
        ["committedBytes"]
        .as_u64()
        .unwrap_or(0)
        > 4096));
    session.ok("download.pause", json!({"id":id}));
    session.wait_state(id, "paused", Duration::from_secs(5));
    session.ok("download.resume", json!({"id":id}));
    assert!(
        wait_until(Duration::from_secs(4), || server
            .requests_for("/shrinking")
            .iter()
            .filter(|request| request.range.is_none())
            .count()
            == 2),
        "a 416 for a changed file must trigger a new full request"
    );
    session.wait_state(id, "succeeded", Duration::from_secs(5));
    assert_eq!(
        fs::read(session.published("changed.bin")).unwrap(),
        super::fixture::SHRUNK_BODY
    );
    let requests = server.requests_for("/shrinking");
    assert_eq!(requests[1].status, 416);
    assert!(requests.last().unwrap().range.is_none());
    assert!(requests.last().unwrap().if_range.is_none());
}

#[test]
fn a_server_that_ignores_ranges_restarts_instead_of_splicing() {
    let session = Session::new("download-norange");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/norange?chunks=40&delayMs=150", server.base()),
        "fileName": "restart.zip",
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    let progressed = wait_until(Duration::from_secs(15), || {
        session.task(&id)["committedBytes"].as_u64().unwrap_or(0) > 4096
    });
    assert!(
        progressed,
        "the transfer never started: {}",
        session.task(&id)
    );
    session.ok("download.pause", json!({ "id": id }));
    session.wait_state(&id, "paused", Duration::from_secs(15));
    let held = fs::metadata(session.part_path(&id))
        .expect("the part file is kept")
        .len();
    assert!(held > 0);
    assert!(
        held < sample_zip().len() as u64,
        "the pause landed after the whole body arrived, so the resume had nothing to fetch"
    );

    session.ok("download.resume", json!({ "id": id }));
    session.wait_state(&id, "succeeded", Duration::from_secs(40));
    assert_eq!(
        fs::read(session.published("restart.zip")).expect("the published file"),
        sample_zip(),
        "a server that ignores Range must restart the part file, not append to it"
    );

    let requested: Vec<_> = server
        .requests_for("/norange")
        .into_iter()
        .map(|record| record.range)
        .collect();
    assert_eq!(
        requested.len(),
        2,
        "two attempts were expected: {requested:?}"
    );
    assert!(requested[0].is_none(), "the first attempt needs no range");
    assert_eq!(requested[1], Some(format!("bytes={held}-")));
}

#[test]
fn an_interrupted_transfer_survives_a_core_restart() {
    let session = Session::new("download-restart");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/slow?chunks=20&delayMs=120", server.base()),
        "fileName": "restart-me.zip",
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    let progressed = wait_until(Duration::from_secs(15), || {
        session.task(&id)["committedBytes"].as_u64().unwrap_or(0) > 8192
    });
    assert!(
        progressed,
        "the transfer never started: {}",
        session.task(&id)
    );

    assert_eq!(
        session.ok("state.shutdown", json!({}))["shutdown"].as_bool(),
        Some(true)
    );
    thread::sleep(Duration::from_millis(250));
    let held = fs::metadata(session.part_path(&id))
        .expect("the part file outlives the engine")
        .len();
    assert!(held > 0, "nothing was kept across the restart");

    // A fresh engine on the same root reads metadata.json and the part file.
    let reopened = session.initialize();
    assert_eq!(reopened["recoveredTasks"].as_u64(), Some(1), "{reopened}");
    let revived = session.task(&id);
    assert!(
        matches!(
            revived["state"].as_str(),
            Some("queued") | Some("resolving") | Some("downloading")
        ),
        "the task was not revived: {revived}"
    );

    session.wait_state(&id, "succeeded", Duration::from_secs(60));
    assert_eq!(
        fs::read(session.published("restart-me.zip")).expect("the published file"),
        sample_zip()
    );

    let ranged: Vec<_> = server
        .requests_for("/slow")
        .into_iter()
        .filter_map(|record| record.range)
        .collect();
    assert_eq!(
        ranged.len(),
        1,
        "exactly one resume was expected: {ranged:?}"
    );
    let resumed_at = ranged[0]
        .trim_start_matches("bytes=")
        .trim_end_matches('-')
        .parse::<u64>()
        .expect("a byte offset");
    assert!(
        resumed_at >= held,
        "the restart resumed at {resumed_at}, before the {held} bytes already on disk"
    );
}

#[test]
fn the_worker_pool_never_exceeds_the_requested_concurrency() {
    let session = Session::new("download-concurrency");
    let server = Fixture::start();
    session.initialize();
    session.ok("download.setConcurrency", json!({ "maxParallel": 2 }));

    let mut ids: Vec<String> = Vec::new();
    for index in 0..4 {
        let task = session.enqueue(json!({
            "url": format!("{}/slow?chunks=8&delayMs=60", server.base()),
            "fileName": format!("pool-{index}.zip"),
        }));
        ids.push(task["id"].as_str().expect("a task id").to_string());
    }

    let mut peak = 0usize;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        let listed = session.ok("download.list", json!({ "status": "active" }));
        let running = listed["tasks"]
            .as_array()
            .map(|tasks| {
                tasks
                    .iter()
                    .filter(|task| {
                        matches!(
                            task["state"].as_str(),
                            Some("resolving") | Some("downloading")
                        )
                    })
                    .count()
            })
            .unwrap_or(0);
        peak = peak.max(running);
        if ids
            .iter()
            .all(|id| matches!(session.state_of(id).as_str(), "succeeded" | "failed"))
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(peak <= 2, "the pool ran {peak} transfers at once");
    assert!(peak >= 1, "the pool never ran anything");
    for id in &ids {
        assert_eq!(
            session.state_of(id),
            "succeeded",
            "task {id} did not finish"
        );
    }

    assert_eq!(
        session.ok("download.setConcurrency", json!({ "maxParallel": 99 }))["maxParallel"].as_u64(),
        Some(download::MAX_PARALLEL_LIMIT as u64)
    );
    assert_eq!(
        session.ok("download.setConcurrency", json!({ "maxParallel": 1 }))["maxParallel"].as_u64(),
        Some(1)
    );
}

#[test]
fn a_page_payload_is_published_without_a_network_request() {
    let session = Session::new("download-inline");
    session.initialize();
    let payload = sample_zip();
    let task = session.enqueue(json!({
        "url": "blob:https://example.com/5d0a",
        "fileName": "from-page.zip",
        "inlinePayloadBase64": encode_base64(&payload),
        "contentLength": payload.len(),
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    assert_eq!(task["kind"].as_str(), Some("archive"));
    let finished = session.wait_state(&id, "succeeded", Duration::from_secs(20));
    assert_eq!(finished["totalBytes"].as_u64(), Some(payload.len() as u64));
    assert_eq!(
        fs::read(session.published("from-page.zip")).expect("the published file"),
        payload
    );

    // A payload that does not match what the page declared is refused.
    let mismatch = session.enqueue(json!({
        "url": "blob:https://example.com/other",
        "fileName": "mismatch.zip",
        "inlinePayloadBase64": encode_base64(b"PK\x03\x04 short"),
        "contentLength": 9999,
    }));
    let mismatch_id = mismatch["id"].as_str().expect("a task id").to_string();
    let settled = wait_until(Duration::from_secs(15), || {
        session.state_of(&mismatch_id) == "failed"
    });
    assert!(settled, "{}", session.task(&mismatch_id));
    assert_eq!(
        session.task(&mismatch_id)["errorCode"].as_str(),
        Some("truncated_response")
    );
}

#[test]
fn control_methods_reject_the_wrong_state() {
    let session = Session::new("download-control");
    let server = Fixture::start();
    session.initialize();

    // A slow transfer is genuinely active, so the queue can be driven through
    // every state a control method has to refuse.
    let active = session.enqueue(json!({
        "url": format!("{}/slow?chunks=30&delayMs=150", server.base()),
        "fileName": "active.zip",
    }));
    let active_id = active["id"].as_str().expect("a task id").to_string();
    assert!(wait_until(Duration::from_secs(15), || {
        session.state_of(&active_id) == "downloading"
    }));
    assert_eq!(
        session.failed("download.forget", json!({ "ids": [active_id] })),
        error_codes::TASK_NOT_TERMINAL
    );

    session.ok("download.pause", json!({ "id": active_id }));
    session.wait_state(&active_id, "paused", Duration::from_secs(15));
    assert_eq!(
        session.failed("download.reveal", json!({ "id": active_id })),
        error_codes::TASK_NOT_COMPLETED
    );
    assert_eq!(
        session.failed("download.retry", json!({ "id": active_id })),
        error_codes::TASK_NOT_RETRYABLE
    );

    let cancelled = session.ok("download.cancel", json!({ "id": active_id }));
    assert_eq!(cancelled["state"].as_str(), Some("cancelled"));
    assert_eq!(cancelled["committedBytes"].as_u64(), Some(0));
    assert!(
        !session.part_path(&active_id).exists(),
        "cancel drops the part file"
    );
    assert_eq!(
        session.ok("download.forget", json!({ "ids": [active_id] }))["removed"].as_u64(),
        Some(1)
    );

    // A finished inline task is the other half of the matrix.
    let done = session.enqueue(json!({
        "url": "blob:https://example.com/x",
        "fileName": "done.zip",
        "inlinePayloadBase64": encode_base64(b"PK\x03\x04 tiny"),
    }));
    let done_id = done["id"].as_str().expect("a task id").to_string();
    session.wait_state(&done_id, "succeeded", Duration::from_secs(20));
    assert_eq!(
        session.failed("download.pause", json!({ "id": done_id })),
        error_codes::TASK_NOT_ACTIVE
    );
    assert_eq!(
        session.failed("download.resume", json!({ "id": done_id })),
        error_codes::TASK_NOT_PAUSED
    );
    assert_eq!(
        session.failed("download.cancel", json!({ "id": done_id })),
        error_codes::TASK_NOT_ACTIVE
    );
    assert_eq!(
        session.failed("download.status", json!({ "id": "d999" })),
        error_codes::TASK_NOT_FOUND
    );
}

#[test]
fn a_retry_recovers_a_failed_transfer() {
    let session = Session::new("download-retry");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/flaky?failFirst=1", server.base()),
        "fileName": "flaky.zip",
        "maxAttempts": 4,
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    let finished = session.wait_state(&id, "succeeded", Duration::from_secs(40));
    assert_eq!(
        finished["totalBytes"].as_u64(),
        Some(sample_zip().len() as u64)
    );
    assert!(finished["attempt"].as_u64().unwrap_or(0) >= 2, "{finished}");
    assert_eq!(
        fs::read(session.published("flaky.zip")).expect("the published file"),
        sample_zip()
    );
    assert_eq!(server.requests_for("/flaky").len(), 2);
}

#[test]
fn two_downloads_of_one_name_publish_two_files_and_keep_the_existing_one() {
    let session = Session::new("download-same-name");
    let server = Fixture::start();
    session.initialize();

    // A file already published under the name keeps its bytes.
    let existing = session.published("game.zip");
    fs::create_dir_all(existing.parent().expect("the publish directory"))
        .expect("the publish directory exists");
    fs::write(&existing, b"already here").expect("the existing file is writable");

    let url = format!("{}/zip", server.base());
    let first = session.enqueue(json!({ "url": url, "fileName": "game.zip" }));
    let second = session.enqueue(json!({ "url": url, "fileName": "game.zip" }));
    let first_id = first["id"].as_str().expect("a task id").to_string();
    let second_id = second["id"].as_str().expect("a task id").to_string();
    session.wait_state(&first_id, "succeeded", Duration::from_secs(30));
    session.wait_state(&second_id, "succeeded", Duration::from_secs(30));

    let mut paths = vec![
        session.task(&first_id)["targetPath"]
            .as_str()
            .expect("a published path")
            .to_string(),
        session.task(&second_id)["targetPath"]
            .as_str()
            .expect("a published path")
            .to_string(),
    ];
    paths.sort();
    assert_eq!(
        paths[0],
        session.published("game (1).zip").to_string_lossy()
    );
    assert_eq!(
        paths[1],
        session.published("game (2).zip").to_string_lossy()
    );
    for path in &paths {
        assert_eq!(
            fs::read(path).expect("a published file is readable"),
            sample_zip(),
            "{path} does not hold the resource"
        );
    }
    assert_eq!(
        fs::read(&existing).expect("the existing file is readable"),
        b"already here",
        "a publish must never overwrite a file that was already there"
    );
}

#[test]
fn a_publish_onto_another_volume_lands_a_complete_file() {
    let Some(directory) = other_volume_directory() else {
        return;
    };
    let session = Session::new("download-other-volume");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/zip", server.base()),
        "fileName": "cross.zip",
        "directory": directory.to_string_lossy(),
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    session.wait_state(&id, "succeeded", Duration::from_secs(30));

    let published = directory.join("cross.zip");
    assert_eq!(
        fs::read(&published).expect("the published file is readable"),
        sample_zip(),
        "the bytes on the other volume differ from the resource"
    );
    let leftovers: Vec<PathBuf> = fs::read_dir(&directory)
        .expect("the target directory is readable")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "publishing")
        })
        .collect();
    assert!(
        leftovers.is_empty(),
        "a temporary publish file was left behind: {leftovers:?}"
    );

    let _ = fs::remove_dir_all(&directory);
}

/// A writable directory on a volume other than the temporary one.
///
/// A cross-volume publish is only meaningful when the machine really has a second
/// volume, so a single volume host skips that test instead of pretending.
fn other_volume_directory() -> Option<PathBuf> {
    let temporary_drive = std::env::temp_dir()
        .components()
        .next()
        .map(|component| component.as_os_str().to_string_lossy().to_ascii_lowercase())?;
    for root in ["D:\\", "E:\\", "C:\\"] {
        if root.to_ascii_lowercase().starts_with(&temporary_drive) || !Path::new(root).exists() {
            continue;
        }
        let directory = Path::new(root)
            .join("vibecoding")
            .join("temp")
            .join(format!("gamelaucher-cross-volume-{}", std::process::id()));
        if fs::create_dir_all(&directory).is_ok() {
            return Some(directory);
        }
    }
    None
}

#[test]
fn a_server_name_is_only_taken_when_the_caller_did_not_choose_one() {
    let session = Session::new("download-disposition");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({ "url": format!("{}/named", server.base()) }));
    let id = task["id"].as_str().expect("a task id").to_string();
    let finished = session.wait_state(&id, "succeeded", Duration::from_secs(30));
    assert_eq!(
        finished["fileName"].as_str(),
        Some("游戏.zip"),
        "{finished}"
    );
    assert_eq!(finished["kind"].as_str(), Some("archive"));
    assert!(
        session.published("游戏.zip").exists(),
        "the declared name was not used: {finished} in {}",
        session.published("").display()
    );
    let sibling = session.published("download-1");
    assert!(
        !sibling.exists(),
        "the generated name was published instead"
    );

    let chosen = session.enqueue(json!({
        "url": format!("{}/named", server.base()),
        "fileName": "mine.zip",
    }));
    let chosen_id = chosen["id"].as_str().expect("a task id").to_string();
    session.wait_state(&chosen_id, "succeeded", Duration::from_secs(30));
    assert_eq!(
        session.task(&chosen_id)["fileName"].as_str(),
        Some("mine.zip")
    );
    assert!(session.published("mine.zip").exists());
}

#[test]
fn a_finished_task_keeps_its_record_when_the_core_restarts() {
    let session = Session::new("download-history");
    session.initialize();
    let task = session.enqueue(json!({
        "url": "blob:https://example.com/z",
        "fileName": "kept.zip",
        "inlinePayloadBase64": encode_base64(&sample_zip()),
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    session.wait_state(&id, "succeeded", Duration::from_secs(20));
    shutdown();
    let reopened = session.initialize();
    assert_eq!(reopened["recoveredTasks"].as_u64(), Some(0), "{reopened}");
    let kept = session.task(&id);
    assert_eq!(kept["state"].as_str(), Some("succeeded"));
    assert_eq!(
        kept["targetPath"].as_str(),
        Some(session.published("kept.zip").to_string_lossy().as_ref())
    );
}

// ------------------------------------------------------------------- protocol

#[test]
fn malformed_requests_are_answered_with_machine_codes() {
    assert_eq!(failed_document("not json"), error_codes::INVALID_JSON);
    assert_eq!(
        failed_document(&json!({ "method": "browser.state.snapshot" }).to_string()),
        error_codes::MISSING_STORAGE_ROOT
    );

    let session = Session::new("protocol");
    session.initialize();
    assert_eq!(
        session.failed("download.enqueue", json!({ "url": "file:///etc/passwd" })),
        "invalid_url"
    );
    assert_eq!(
        session.failed(
            "download.enqueue",
            json!({ "url": "https://example.com/a", "inlinePayloadBase64": "not base64!" })
        ),
        error_codes::INVALID_REQUEST
    );
    assert_eq!(
        session.failed("download.list", json!({ "status": "elsewhere" })),
        error_codes::INVALID_REQUEST
    );
    assert_eq!(
        session.failed("cache.put", json!({ "namespace": "n", "key": "k" })),
        error_codes::INVALID_REQUEST
    );
    assert_eq!(
        session.failed("session.update", json!({})),
        error_codes::INVALID_REQUEST
    );
}

fn failed_document(document: &str) -> String {
    let value: Value =
        serde_json::from_str(&dispatch_json(document)).expect("a JSON response document");
    assert_eq!(value["ok"].as_bool(), Some(false), "{value}");
    value["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn a_live_task_keeps_the_engine_on_its_storage_root() {
    let session = Session::new("locked");
    let other = temp_root("locked-other");
    let server = Fixture::start();
    session.initialize();

    let task = session.enqueue(json!({
        "url": format!("{}/slow?chunks=30&delayMs=150", server.base()),
        "fileName": "locked.zip",
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    assert!(wait_until(Duration::from_secs(15), || {
        session.state_of(&id) == "downloading"
    }));

    let locked = failed_document(&session.envelope_for("history.list", json!({}), &other));
    assert_eq!(locked, error_codes::STATE_LOCKED);
    // The open root still answers while the other one is refused.
    session.ok("history.list", json!({}));

    // Once the queue is empty the root may change again.
    session.ok("download.cancel", json!({ "id": id }));
    session.wait_state(&id, "cancelled", Duration::from_secs(20));
    let moved = dispatch_json(&session.envelope_for("history.list", json!({}), &other));
    let moved: Value = serde_json::from_str(&moved).expect("a JSON response document");
    assert_eq!(moved["ok"].as_bool(), Some(true), "{moved}");
    let _ = fs::remove_dir_all(&other);
}

#[test]
fn the_poll_stream_describes_what_the_queue_did() {
    let session = Session::new("protocol-poll");
    session.initialize();
    let task = session.enqueue(json!({
        "url": "blob:https://example.com/poll",
        "fileName": "poll.zip",
        "inlinePayloadBase64": encode_base64(&sample_zip()),
    }));
    let id = task["id"].as_str().expect("a task id").to_string();
    session.wait_state(&id, "succeeded", Duration::from_secs(20));

    let snapshot = session.ok("state.snapshot", json!({}));
    let revision = snapshot["revision"].as_u64().expect("a revision");
    assert!(revision > 0, "{snapshot}");
    assert_eq!(
        snapshot["stats"]["downloads"]["succeeded"].as_u64(),
        Some(1)
    );
    assert_eq!(snapshot["stats"]["historyEntries"].as_u64(), Some(0));
    assert_eq!(
        snapshot["stats"]["cache"]["limitBytes"].as_u64(),
        Some(CACHE_LIMIT_BYTES)
    );

    let polled = session.ok("state.poll", json!({ "sinceRevision": 0 }));
    let kinds: Vec<&str> = polled["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"enqueued"), "{kinds:?}");
    assert!(kinds.contains(&"succeeded"), "{kinds:?}");
    assert_eq!(polled["revision"].as_u64(), Some(revision));

    // A poll that is already up to date reports nothing new.
    let quiet = session.ok("state.poll", json!({ "sinceRevision": revision }));
    assert_eq!(quiet["events"].as_array().map(Vec::len), Some(0));
}
