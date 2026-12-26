//! Progressive aggregated search owned by one catalogue detail route.

use std::{
    collections::{HashMap, HashSet},
    thread,
    time::Duration,
};

use crate::resource_catalog_service::{
    CatalogService, Pending, ResourceSearchItem, ResourceSearchJob, ResourceSearchSnapshot,
    ResourceSearchSourceResult, ResourceSourceCatalog,
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone)]
struct UrlOwner {
    source_id: String,
    can_download: bool,
}

struct DownloadPending {
    key: String,
    pending: Pending<String>,
}

#[derive(Clone, Debug)]
pub struct SearchGroup {
    pub name: String,
    pub items: Vec<ResourceSearchItem>,
}

enum SearchPhase {
    Idle,
    Starting(Pending<ResourceSearchJob>),
    Polling(Pending<ResourceSearchSnapshot>),
    Waiting {
        remaining: Duration,
        clock_started: bool,
    },
    Releasing(Pending<serde_json::Value>),
}

pub struct DetailSearchState {
    service: CatalogService,
    sources: Option<ResourceSourceCatalog>,
    names: Vec<String>,
    initial_query: String,
    started: bool,
    searching: bool,
    error: Option<String>,
    phase: SearchPhase,
    current_job: Option<u64>,
    orphan_starts: Vec<Pending<ResourceSearchJob>>,
    order: Vec<String>,
    groups: HashMap<String, SearchGroup>,
    url_owners: HashMap<String, UrlOwner>,
    pending_downloads: Vec<DownloadPending>,
    download_messages: HashMap<String, String>,
    answered: u64,
    expected: u64,
    last_completed: Option<u64>,
    last_status: Option<String>,
    seen_revisions: HashMap<String, u64>,
}

impl DetailSearchState {
    pub fn new(
        service: CatalogService,
        sources: Option<ResourceSourceCatalog>,
        names: Vec<String>,
        initial_query: String,
    ) -> Self {
        Self {
            service,
            sources,
            names,
            initial_query,
            started: false,
            searching: false,
            error: None,
            phase: SearchPhase::Idle,
            current_job: None,
            orphan_starts: Vec::new(),
            order: Vec::new(),
            groups: HashMap::new(),
            url_owners: HashMap::new(),
            pending_downloads: Vec::new(),
            download_messages: HashMap::new(),
            answered: 0,
            expected: 0,
            last_completed: None,
            last_status: None,
            seen_revisions: HashMap::new(),
        }
    }

    pub fn has_started(&self) -> bool {
        self.started
    }

    pub fn is_searching(&self) -> bool {
        self.searching
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn answered(&self) -> u64 {
        self.answered
    }

    pub fn expected(&self) -> u64 {
        self.expected
    }

    pub fn group(&self, source_id: &str) -> Option<&SearchGroup> {
        self.groups.get(source_id)
    }

    pub fn source_name(&self, source_id: &str, fallback: &str) -> String {
        self.sources
            .as_ref()
            .and_then(|catalog| catalog.find(source_id))
            .map_or_else(|| fallback.to_string(), |source| source.name.clone())
    }

    pub fn ordered_sources(&self) -> Vec<&str> {
        let openlist = |id: &str| {
            self.sources
                .as_ref()
                .and_then(|catalog| catalog.find(id))
                .is_some_and(|source| source.protocol == "open-list-fs")
        };
        let direct = |id: &str| {
            self.sources
                .as_ref()
                .and_then(|catalog| catalog.find(id))
                .is_some_and(|source| source.tags.iter().any(|tag| tag == "DirectLink"))
        };
        let hits: Vec<&str> = self
            .order
            .iter()
            .map(String::as_str)
            .filter(|id| {
                self.groups
                    .get(*id)
                    .is_some_and(|group| !group.items.is_empty())
            })
            .collect();
        let mut ordered = Vec::with_capacity(hits.len());
        ordered.extend(hits.iter().copied().filter(|id| openlist(id)));
        ordered.extend(
            hits.iter()
                .copied()
                .filter(|id| !openlist(id) && direct(id)),
        );
        ordered.extend(
            hits.iter()
                .copied()
                .filter(|id| !openlist(id) && !direct(id)),
        );
        ordered
    }

    pub fn is_busy(&self) -> bool {
        !self.orphan_starts.is_empty()
            || !matches!(self.phase, SearchPhase::Idle)
            || !self.pending_downloads.is_empty()
    }

    pub fn is_direct_download(&self, source_id: &str, item: &ResourceSearchItem) -> bool {
        if item.is_directory == Some(true) {
            return false;
        }
        let Some(source) = self
            .sources
            .as_ref()
            .and_then(|catalog| catalog.find(source_id))
        else {
            return item.tags.iter().any(|tag| tag == "DirectLink");
        };
        if source.protocol == "open-list-fs" {
            return item.is_directory == Some(false);
        }
        item.tags.iter().any(|tag| tag == "DirectLink")
            || source.tags.iter().any(|tag| tag == "DirectLink")
    }

    pub fn is_resolved_file(&self, source_id: &str, item: &ResourceSearchItem) -> bool {
        if let Some(source) = self
            .sources
            .as_ref()
            .and_then(|catalog| catalog.find(source_id))
            && source.protocol == "open-list-fs"
        {
            return item.is_directory == Some(false);
        }
        item.is_directory == Some(false) && item.tags.iter().any(|tag| tag == "DirectLink")
    }

    pub fn is_pending_download(&self, source_id: &str, item: &ResourceSearchItem) -> bool {
        let key = format!("{source_id}:{}", item.url);
        self.pending_downloads
            .iter()
            .any(|pending| pending.key == key)
    }

    pub fn download_message(&self, source_id: &str, item: &ResourceSearchItem) -> Option<&str> {
        self.download_messages
            .get(&format!("{source_id}:{}", item.url))
            .map(String::as_str)
    }

    pub fn start_download(&mut self, source_id: &str, item: &ResourceSearchItem) -> bool {
        if !self.is_direct_download(source_id, item)
            || self.is_pending_download(source_id, item)
            || item.url.is_empty()
        {
            return false;
        }
        let key = format!("{source_id}:{}", item.url);
        self.download_messages.remove(&key);
        let import_title = trusted_import_title(source_id, item);
        let pending = self
            .service
            .download_resource(source_id, &item.url, import_title.as_deref());
        self.pending_downloads
            .push(DownloadPending { key, pending });
        true
    }

    pub fn start(&mut self) {
        if self.names.is_empty() {
            return;
        }
        self.stop_current();
        if let SearchPhase::Starting(pending) =
            std::mem::replace(&mut self.phase, SearchPhase::Idle)
        {
            self.orphan_starts.push(pending);
        }
        self.reset_results();
        self.started = true;
        self.searching = true;
        self.error = None;
        let requested = self.initial_query.trim();
        let query = if self.names.iter().any(|name| name == requested) {
            requested.to_string()
        } else {
            self.names[0].clone()
        };
        let mut queries = vec![query.clone()];
        for name in &self.names {
            let trimmed = name.trim();
            if !trimmed.is_empty() && !queries.iter().any(|existing| existing == trimmed) {
                queries.push(trimmed.to_string());
            }
        }
        let aggregate = self.names.first().map(String::as_str);
        let aliases = &queries[1..];
        self.phase =
            SearchPhase::Starting(self.service.start_search(&query, aliases, aggregate, None));
    }

    fn reset_results(&mut self) {
        self.order.clear();
        self.groups.clear();
        self.url_owners.clear();
        self.answered = 0;
        self.expected = 0;
        self.last_completed = None;
        self.last_status = None;
        self.seen_revisions.clear();
    }

    fn stop_current(&mut self) {
        if let Some(job_id) = self.current_job.take() {
            stop_job(&self.service, job_id);
        }
    }

    pub fn shutdown(&mut self) {
        self.stop_current();
        if let SearchPhase::Starting(pending) =
            std::mem::replace(&mut self.phase, SearchPhase::Idle)
        {
            cleanup_orphan_start(pending, self.service.clone());
        }
        for pending in self.orphan_starts.drain(..) {
            cleanup_orphan_start(pending, self.service.clone());
        }
    }

    pub fn poll(&mut self, wall_elapsed: Duration) -> bool {
        let mut changed = false;
        let mut remaining_downloads = Vec::new();
        for mut download in self.pending_downloads.drain(..) {
            if let Some(result) = download.pending.try_take() {
                match result {
                    Ok(_id) => {
                        self.download_messages
                            .insert(download.key, "已加入下载队列".into());
                    }
                    Err(failure) => {
                        self.download_messages.insert(download.key, failure.message);
                    }
                }
                changed = true;
            } else {
                remaining_downloads.push(download);
            }
        }
        self.pending_downloads = remaining_downloads;
        let mut remaining_orphans = Vec::new();
        for mut pending in self.orphan_starts.drain(..) {
            if let Some(result) = pending.try_take() {
                if let Ok(job) = result {
                    stop_job(&self.service, job.job_id);
                }
                changed = true;
            } else {
                remaining_orphans.push(pending);
            }
        }
        self.orphan_starts = remaining_orphans;

        let phase = std::mem::replace(&mut self.phase, SearchPhase::Idle);
        match phase {
            SearchPhase::Idle => {}
            SearchPhase::Starting(mut pending) => {
                if let Some(result) = pending.try_take() {
                    changed = true;
                    match result {
                        Ok(job) => {
                            let id = job.job_id;
                            self.current_job = Some(id);
                            self.phase = SearchPhase::Polling(self.service.poll_search(id));
                        }
                        Err(failure) => {
                            self.searching = false;
                            self.error = Some(format!("{}：{}", failure.code, failure.message));
                        }
                    }
                } else {
                    self.phase = SearchPhase::Starting(pending);
                }
            }
            SearchPhase::Polling(mut pending) => {
                if let Some(result) = pending.try_take() {
                    changed = true;
                    match result {
                        Ok(snapshot) => {
                            self.apply_snapshot(snapshot.clone());
                            if snapshot.status != "running" {
                                self.searching = false;
                                if let Some(job_id) = self.current_job.take() {
                                    self.phase =
                                        SearchPhase::Releasing(self.service.release_search(job_id));
                                }
                            } else {
                                self.phase = SearchPhase::Waiting {
                                    remaining: POLL_INTERVAL,
                                    clock_started: false,
                                };
                            }
                        }
                        Err(failure) => {
                            self.searching = false;
                            self.error = Some(format!("{}：{}", failure.code, failure.message));
                            if let Some(job_id) = self.current_job.take() {
                                self.phase =
                                    SearchPhase::Releasing(self.service.release_search(job_id));
                            }
                        }
                    }
                } else {
                    self.phase = SearchPhase::Polling(pending);
                }
            }
            SearchPhase::Waiting {
                mut remaining,
                mut clock_started,
            } => {
                if !clock_started {
                    clock_started = true;
                } else {
                    remaining = remaining.saturating_sub(wall_elapsed);
                }
                if remaining.is_zero() {
                    if let Some(job_id) = self.current_job {
                        self.phase = SearchPhase::Polling(self.service.poll_search(job_id));
                    }
                } else {
                    self.phase = SearchPhase::Waiting {
                        remaining,
                        clock_started,
                    };
                }
            }
            SearchPhase::Releasing(mut pending) => {
                if let Some(_result) = pending.try_take() {
                    changed = true;
                } else {
                    self.phase = SearchPhase::Releasing(pending);
                }
            }
        }
        changed
    }

    fn apply_snapshot(&mut self, snapshot: ResourceSearchSnapshot) {
        let mut progressed = false;
        for result in &snapshot.results {
            let revision = snapshot.source_revisions.get(&result.source_id).copied();
            if let Some(revision) = revision
                && self.seen_revisions.get(&result.source_id) != Some(&revision)
            {
                self.seen_revisions
                    .insert(result.source_id.clone(), revision);
                self.apply_source_result(result);
                progressed = true;
            }
        }
        if !progressed
            && !snapshot.results.is_empty()
            && (self.last_completed != Some(snapshot.completed)
                || self.last_status.as_deref() != Some(snapshot.status.as_str()))
        {
            self.apply_source_result(&snapshot.results[0]);
        }
        self.answered = snapshot.completed;
        self.expected = snapshot.total;
        self.last_completed = Some(snapshot.completed);
        self.last_status = Some(snapshot.status);
    }

    fn apply_source_result(&mut self, result: &ResourceSearchSourceResult) {
        let source_id = result.source_id.clone();
        let existing = self.groups.remove(&source_id);
        let mut group = existing.clone().unwrap_or_else(|| SearchGroup {
            name: result.name.clone(),
            items: Vec::new(),
        });
        for item in &result.items {
            if item.url.is_empty() {
                continue;
            }
            let direct = self.is_direct_download(&source_id, item);
            let Some(owner) = self.url_owners.get(&item.url).cloned() else {
                group.items.push(item.clone());
                self.url_owners.insert(
                    item.url.clone(),
                    UrlOwner {
                        source_id: source_id.clone(),
                        can_download: direct,
                    },
                );
                continue;
            };
            if owner.source_id == source_id {
                if !direct || owner.can_download {
                    continue;
                }
                if let Some(index) = group.items.iter().position(|entry| entry.url == item.url) {
                    group.items[index] = item.clone();
                    self.url_owners.insert(
                        item.url.clone(),
                        UrlOwner {
                            source_id: source_id.clone(),
                            can_download: true,
                        },
                    );
                }
                continue;
            }
            if !direct || owner.can_download {
                continue;
            }
            if let Some(other) = self.groups.get_mut(&owner.source_id) {
                other.items.retain(|entry| entry.url != item.url);
            }
            group.items.push(item.clone());
            self.url_owners.insert(
                item.url.clone(),
                UrlOwner {
                    source_id: source_id.clone(),
                    can_download: true,
                },
            );
        }
        if existing.is_none() && !group.items.is_empty() {
            self.order.push(source_id.clone());
        }
        if existing.is_some() || !group.items.is_empty() {
            self.groups.insert(source_id, group);
        }
    }
}

fn trusted_import_title(source_id: &str, item: &ResourceSearchItem) -> Option<String> {
    let title = item.name.trim();
    if title.is_empty() {
        return None;
    }
    let lower_title = title.to_lowercase();
    if [".zip", ".7z", ".rar", ".exe", ".lzh", ".tar", ".gz"]
        .iter()
        .any(|suffix| lower_title.ends_with(suffix))
    {
        return None;
    }
    let uri = url::Url::parse(&item.url).ok()?;
    let host = uri.host_str()?.to_lowercase();
    let path = uri.path();
    let known_detail = match source_id {
        "freeweb.vector-freeware" => host == "www.vector.co.jp" && is_vector_game_detail(path),
        "freeweb.freem" => host == "www.freem.ne.jp" && is_freem_game_detail(path),
        "freeweb.itch-io" => host.ends_with(".itch.io") && !path.starts_with("/file/"),
        _ => false,
    };
    known_detail.then(|| title.to_string())
}

fn is_vector_game_detail(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("/soft/") else {
        return false;
    };
    let Some((product, tail)) = rest.split_once("/game/") else {
        return false;
    };
    let Some(number) = tail
        .strip_prefix("se")
        .and_then(|value| value.strip_suffix(".html"))
    else {
        return false;
    };
    !product.is_empty()
        && product
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
        && !number.is_empty()
        && number.chars().all(|ch| ch.is_ascii_digit())
}

fn is_freem_game_detail(path: &str) -> bool {
    path.strip_prefix("/win/game/")
        .is_some_and(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_digit()))
}

fn stop_job(service: &CatalogService, job_id: u64) {
    // Both requests run on native workers. Dropping the receivers only drops
    // their completion notifications; the core still cancels and releases.
    let _ = service.cancel_search(job_id);
    let _ = service.release_search(job_id);
}

fn cleanup_orphan_start(mut pending: Pending<ResourceSearchJob>, service: CatalogService) {
    let _ = thread::Builder::new()
        .name("gamelauncher-search-orphan".into())
        .spawn(move || {
            loop {
                if let Some(result) = pending.try_take() {
                    if let Ok(job) = result {
                        stop_job(&service, job.job_id);
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{
        sync::{Arc, Mutex},
        time::Instant,
    };

    fn settle(search: &mut DetailSearchState, wall: Duration) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            search.poll(wall);
            if !search.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("search worker did not settle");
    }

    #[test]
    fn progressive_snapshots_deduplicate_urls_and_release_the_job() {
        let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
        let polls = Arc::new(Mutex::new(0_u32));
        let service = CatalogService::from_fn({
            let requests = Arc::clone(&requests);
            let polls = Arc::clone(&polls);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                requests.lock().expect("requests").push(request.clone());
                let result = match request["method"].as_str().unwrap_or_default() {
                    "search.start" => {
                        assert_eq!(request["arguments"]["query"], "标题");
                        assert_eq!(request["arguments"]["aggregateTitle"], "标题");
                        json!({"jobId": 7, "queries": ["标题", "别名"]})
                    }
                    "search.poll" => {
                        let mut count = polls.lock().expect("polls");
                        *count += 1;
                        if *count == 1 {
                            json!({
                                "job_id": 7, "queries": ["标题"], "status": "running",
                                "total": 2, "completed": 1,
                                "source_revisions": {"one": 1},
                                "results": [{"source_id": "one", "name": "来源一",
                                    "outcome": "ok", "count": 2,
                                    "items": [
                                        {"name": "结果一", "url": "https://a.example/1"},
                                        {"name": "结果二", "url": "https://a.example/2"}
                                    ]}]
                            })
                        } else {
                            json!({
                                "job_id": 7, "queries": ["标题"], "status": "completed",
                                "total": 2, "completed": 2,
                                "source_revisions": {"one": 1, "two": 1},
                                "results": [
                                    {"source_id": "one", "name": "来源一", "outcome": "ok",
                                     "count": 2, "items": [
                                        {"name": "结果一", "url": "https://a.example/1"},
                                        {"name": "结果二", "url": "https://a.example/2"}
                                     ]},
                                    {"source_id": "two", "name": "来源二", "outcome": "ok",
                                     "count": 2, "items": [
                                        {"name": "重复", "url": "https://a.example/1"},
                                        {"name": "独立", "url": "https://b.example/3"}
                                     ]}
                                ]
                            })
                        }
                    }
                    "search.release" => json!({"jobId": 7}),
                    other => panic!("unexpected {other}"),
                };
                json!({"ok": true, "error": null, "result": result}).to_string()
            }
        });
        let names = vec!["标题".to_string(), "别名".to_string()];
        let mut search = DetailSearchState::new(service, None, names, String::new());
        search.start();
        assert!(search.has_started() && search.is_searching());
        settle(&mut search, POLL_INTERVAL);
        assert!(search.error().is_none());
        let sources = search.ordered_sources();
        assert_eq!(sources, ["one", "two"]);
        assert_eq!(search.group("one").expect("group one").items.len(), 2);
        assert_eq!(search.group("two").expect("group two").items.len(), 1);
        assert_eq!(search.answered(), 2);
        assert_eq!(search.expected(), 2);
        let requests = requests.lock().expect("requests");
        assert_eq!(
            requests
                .iter()
                .filter(|request| request["method"] == "search.poll")
                .count(),
            2
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| request["method"] == "search.release")
                .count(),
            1
        );
    }

    #[test]
    fn restart_cancels_the_previous_job_and_discards_its_snapshot() {
        let cancelled = Arc::new(Mutex::new(Vec::<u64>::new()));
        let service = CatalogService::from_fn({
            let cancelled = Arc::clone(&cancelled);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                let method = request["method"].as_str().unwrap_or_default();
                let result = match method {
                    "search.start" => json!({"jobId": 3, "queries": ["标题"]}),
                    "search.poll" => json!({
                        "job_id": 3, "queries": ["标题"], "status": "running",
                        "total": 3, "completed": 0, "results": []
                    }),
                    "search.cancel" => {
                        cancelled
                            .lock()
                            .expect("cancel")
                            .push(request["arguments"]["jobId"].as_u64().unwrap_or_default());
                        json!({"jobId": 3})
                    }
                    "search.release" => json!({"jobId": 3}),
                    other => panic!("unexpected {other}"),
                };
                json!({"ok": true, "error": null, "result": result}).to_string()
            }
        });
        let mut search = DetailSearchState::new(service, None, vec!["标题".into()], String::new());
        search.start();
        let deadline = Instant::now() + Duration::from_secs(2);
        while search.current_job.is_none() && Instant::now() < deadline {
            search.poll(Duration::ZERO);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(search.current_job, Some(3));
        search.start();
        let deadline = Instant::now() + Duration::from_secs(2);
        while cancelled.lock().expect("cancel").is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(cancelled.lock().expect("cancel").as_slice(), [3]);
        assert!(search.is_searching());
        search.shutdown();
    }

    #[test]
    fn source_catalog_priority_names_openlist_then_direct_sources() {
        let groups = ["plain", "direct", "open"];
        let sources = ResourceSourceCatalog {
            sources: vec![
                crate::resource_catalog_service::ResourceSourceDescriptor {
                    id: "plain".into(),
                    name: "普通来源".into(),
                    ..Default::default()
                },
                crate::resource_catalog_service::ResourceSourceDescriptor {
                    id: "direct".into(),
                    name: "解析来源".into(),
                    tags: vec!["DirectLink".into()],
                    ..Default::default()
                },
                crate::resource_catalog_service::ResourceSourceDescriptor {
                    id: "open".into(),
                    name: "网盘".into(),
                    protocol: "open-list-fs".into(),
                    ..Default::default()
                },
            ],
        };
        let service = CatalogService::from_fn(|_| "{}".into());
        let mut search =
            DetailSearchState::new(service, Some(sources), vec!["标题".into()], String::new());
        for id in groups {
            search.order.push(id.into());
            search.groups.insert(
                id.into(),
                SearchGroup {
                    name: id.into(),
                    items: vec![ResourceSearchItem {
                        name: id.into(),
                        url: format!("https://{id}.example"),
                        ..Default::default()
                    }],
                },
            );
        }
        assert_eq!(search.ordered_sources(), ["open", "direct", "plain"]);
        assert_eq!(search.source_name("open", "fallback"), "网盘");
        assert!(HashSet::<&str>::from_iter(search.ordered_sources()).contains("direct"));
    }

    #[test]
    fn direct_result_queues_native_download_with_trusted_title_and_message() {
        let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
        let service = CatalogService::from_fn({
            let release = Arc::clone(&release);
            let requests = Arc::clone(&requests);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                requests.lock().expect("requests").push(request.clone());
                let (lock, wake) = &*release;
                let mut released = lock.lock().expect("gate");
                while !*released {
                    released = wake.wait(released).expect("gate wait");
                }
                json!({"ok": true, "error": null, "result": {"id": "download-7"}}).to_string()
            }
        });
        let sources = ResourceSourceCatalog {
            sources: vec![crate::resource_catalog_service::ResourceSourceDescriptor {
                id: "freeweb.freem".into(),
                name: "Freem!".into(),
                tags: vec!["DirectLink".into()],
                ..Default::default()
            }],
        };
        let mut search =
            DetailSearchState::new(service, Some(sources), vec!["标题".into()], String::new());
        let item = ResourceSearchItem {
            name: "游戏标题".into(),
            url: "https://www.freem.ne.jp/win/game/123".into(),
            tags: Vec::new(),
            is_directory: Some(false),
        };
        search.order.push("freeweb.freem".into());
        search.groups.insert(
            "freeweb.freem".into(),
            SearchGroup {
                name: "Freem!".into(),
                items: vec![item.clone()],
            },
        );
        assert!(search.is_direct_download("freeweb.freem", &item));
        assert!(search.is_resolved_file("freeweb.freem", &item) == false);
        assert!(search.start_download("freeweb.freem", &item));
        assert!(search.is_pending_download("freeweb.freem", &item));
        assert!(!search.start_download("freeweb.freem", &item));
        search.poll(Duration::ZERO);
        assert!(search.download_message("freeweb.freem", &item).is_none());

        let (lock, wake) = &*release;
        *lock.lock().expect("gate") = true;
        wake.notify_all();
        let deadline = Instant::now() + Duration::from_secs(2);
        while search.download_message("freeweb.freem", &item).is_none() && Instant::now() < deadline
        {
            search.poll(Duration::ZERO);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            search.download_message("freeweb.freem", &item),
            Some("已加入下载队列")
        );
        assert!(!search.is_pending_download("freeweb.freem", &item));
        let requests = requests.lock().expect("requests");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["method"], "search.download");
        assert_eq!(requests[0]["arguments"]["sourceId"], "freeweb.freem");
        assert_eq!(requests[0]["arguments"]["importTitle"], "游戏标题");
    }
}
