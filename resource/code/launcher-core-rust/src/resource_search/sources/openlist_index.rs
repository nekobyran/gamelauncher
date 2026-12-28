//! Local search of public OpenList directories when the site disables search.

use super::common::{bad_status, ensure_ok, send, shape, SourceError, SourceOutcome};
use super::openlist_cache::{self, Entry};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{encode_path_segment, host_of, TitleMatcher};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{SearchItem, SourceDescriptor, SourceSearchResult};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Identity of one directory page in memory: the host, the page, the login
/// generation and the exact session material of that host. The cookie and user
/// agent stay in memory and never reach [`openlist_cache`].
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct CacheKey {
    base: String,
    path: String,
    page: u64,
    generation: u64,
    cookie: String,
    user_agent: String,
}

fn cache_key(context: &SearchContext<'_>, base: &str, path: &str, page: u64) -> CacheKey {
    let host = host_of(base).unwrap_or_default();
    CacheKey {
        base: base.to_string(),
        path: path.to_string(),
        page,
        generation: context.config.session_generation,
        cookie: context
            .config
            .session_cookies
            .get(&host)
            .cloned()
            .unwrap_or_default(),
        user_agent: context
            .config
            .session_user_agents
            .get(&host)
            .cloned()
            .unwrap_or_default(),
    }
}

struct DirectoryPage {
    entries: Vec<Entry>,
    total: usize,
}

/// A page read from the site, or the authorization failure the site reported for
/// that directory. Only the second one is kept as a negative entry.
#[derive(Clone)]
enum Cached {
    Page(Instant, Arc<DirectoryPage>),
    Locked(Instant, SourceError),
}

impl Cached {
    /// When the request that produced this entry was issued.
    fn version(&self) -> Instant {
        match self {
            Self::Page(version, _) | Self::Locked(version, _) => *version,
        }
    }
}

#[derive(Default)]
struct DirectoryCache(Mutex<BTreeMap<CacheKey, Cached>>);

impl DirectoryCache {
    /// One sweep per search, so a lookup only has to inspect its own key.
    fn purge_expired(&self) {
        let mut guard = self.0.lock().expect("openlist directory cache");
        guard.retain(|_, value| value.version().elapsed() < openlist_cache::TTL);
    }

    fn lookup(&self, key: &CacheKey) -> Option<Cached> {
        let mut guard = self.0.lock().expect("openlist directory cache");
        let expired = guard
            .get(key)
            .is_some_and(|value| value.version().elapsed() >= openlist_cache::TTL);
        if expired {
            guard.remove(key);
        }
        guard.get(key).cloned()
    }

    /// The version of an entry is when its request was issued, so a response
    /// that arrives late never replaces one issued later. This holds for hits
    /// and for authorization failures alike.
    fn store(&self, key: CacheKey, incoming: Cached) {
        let mut guard = self.0.lock().expect("openlist directory cache");
        let keep = match guard.get(&key) {
            Some(existing) => existing.version() > incoming.version(),
            None => false,
        };
        if !keep {
            guard.insert(key, incoming);
        }
    }

    fn store_page(&self, key: CacheKey, started: Instant, page: Arc<DirectoryPage>) {
        self.store(key, Cached::Page(started, page));
    }

    fn store_locked(&self, key: CacheKey, started: Instant, error: SourceError) {
        self.store(key, Cached::Locked(started, error));
    }
}

// Directory indexing is slower than a site search. Return collected hits with an
// explicit incomplete-index status rather than occupying a worker indefinitely.
const SEARCH_BUDGET: Duration = Duration::from_secs(45);

#[derive(Default)]
struct DirectoryWalk {
    queue: VecDeque<(String, u64, usize)>,
    visited: BTreeSet<(String, u64, usize)>,
    active: usize,
    stopped: bool,
    /// A page read from the site during this search produced a hit.
    fresh_found: bool,
    items: Vec<SearchItem>,
    stored: Vec<openlist_cache::CachedPage>,
    failure: Option<SourceError>,
}

struct LoadedPage {
    page: Arc<DirectoryPage>,
    /// Present when this search read the page from the site rather than a cache.
    stored: Option<openlist_cache::CachedPage>,
}

struct ParseFailure {
    error: SourceError,
    locked: bool,
}

/// The fields the walk needs; every other member the site sends is skipped
/// without building a `serde_json::Value` for it.
#[derive(Deserialize)]
struct ListEnvelope {
    code: Option<u64>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: Option<ListData>,
}

#[derive(Deserialize)]
struct ListData {
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    content: Option<Vec<RawEntry>>,
}

#[derive(Deserialize)]
struct RawEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    is_dir: bool,
}

pub(super) fn search_index(
    descriptor: SourceDescriptor,
    base: &str,
    parent: &str,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    static CACHE: OnceLock<DirectoryCache> = OnceLock::new();
    search_with_cache(
        descriptor,
        base,
        parent,
        query,
        context,
        CACHE.get_or_init(DirectoryCache::default),
    )
}

fn check_work(context: &SearchContext<'_>, started: Instant) -> SourceOutcome<()> {
    if context.is_cancelled() {
        return Err(SourceError::new("cancelled", "目录检索已取消"));
    }
    if started.elapsed() >= SEARCH_BUDGET {
        return Err(SourceError::new(
            "index_incomplete",
            "公开目录索引仍未遍历完成；已返回本次找到的资源，重试会复用目录缓存",
        ));
    }
    Ok(())
}

fn load_directory(
    base: &str,
    path: &str,
    page: u64,
    context: &SearchContext<'_>,
    cache: &DirectoryCache,
    started: Instant,
) -> SourceOutcome<LoadedPage> {
    let key = cache_key(context, base, path, page);
    match cache.lookup(&key) {
        Some(Cached::Page(_, page)) => return Ok(LoadedPage { page, stored: None }),
        Some(Cached::Locked(_, error)) => return Err(error),
        None => {}
    }
    check_work(context, started)?;
    let payload = serde_json::json!({"path":path,"password":"","page":page,"per_page":999999,"refresh":false});
    let request_started = Instant::now();
    let request_time = SystemTime::now();
    let response = send(
        context,
        HttpRequest::post_json(
            format!("{}/api/fs/list", base.trim_end_matches('/')),
            payload.to_string(),
        )
        .with_timeout(Duration::from_secs(10)),
    )?;
    if response.status == 403 {
        let error = bad_status(403);
        cache.store_locked(key, request_started, error.clone());
        return Err(error);
    }
    ensure_ok(&response)?;
    match parse_page(&response.body, path, page, request_time) {
        Ok(loaded) => {
            cache.store_page(key, request_started, Arc::clone(&loaded.page));
            Ok(loaded)
        }
        Err(failure) => {
            // A locked directory is a stable answer of this session; a network,
            // server or format error may be gone on the next search.
            if failure.locked {
                cache.store_locked(key, request_started, failure.error.clone());
            }
            Err(failure.error)
        }
    }
}

fn parse_page(
    body: &str,
    path: &str,
    page: u64,
    read_at: SystemTime,
) -> Result<LoadedPage, ParseFailure> {
    let failed = |error: SourceError| ParseFailure {
        error,
        locked: false,
    };
    let envelope: ListEnvelope = serde_json::from_str(body)
        .map_err(|error| failed(shape(format!("源站接口 返回非 JSON：{error}"))))?;
    if envelope.code != Some(200) {
        let code = envelope
            .code
            .map(|value| value.to_string())
            .unwrap_or_else(|| "null".to_string());
        return Err(ParseFailure {
            locked: matches!(envelope.code, Some(401) | Some(403)),
            error: shape(format!("目录 {path}：{}（code {code}）", envelope.message)),
        });
    }
    let data = envelope
        .data
        .ok_or_else(|| failed(shape("OpenList目录缺少data.total")))?;
    let total = data
        .total
        .ok_or_else(|| failed(shape("OpenList目录缺少data.total")))? as usize;
    let raw = if total == 0 {
        Vec::new()
    } else {
        data.content
            .filter(|content| !content.is_empty())
            .ok_or_else(|| failed(shape("OpenList目录分页缺少data.content")))?
    };
    let mut entries = Vec::with_capacity(raw.len());
    for entry in raw {
        let name = entry
            .name
            .ok_or_else(|| failed(shape("OpenList目录项缺少name")))?;
        entries.push(Entry {
            name,
            is_dir: entry.is_dir,
        });
    }
    let stored = openlist_cache::CachedPage {
        path: path.to_string(),
        page,
        total,
        read_at,
        entries: entries.clone(),
    };
    Ok(LoadedPage {
        page: Arc::new(DirectoryPage { entries, total }),
        stored: Some(stored),
    })
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(encode_path_segment)
        .collect::<Vec<_>>()
        .join("/")
}

struct PageScan {
    items: Vec<SearchItem>,
    children: Vec<(String, u64, usize)>,
}

/// Matching, encoding and child collection of one page, run without holding the
/// walk lock.
fn scan_page(
    matcher: &TitleMatcher,
    base: &str,
    path: &str,
    received: usize,
    page_number: u64,
    page: &DirectoryPage,
) -> PageScan {
    let mut scan = PageScan {
        items: Vec::new(),
        children: Vec::new(),
    };
    for entry in &page.entries {
        let child = format!("{}/{}", path.trim_end_matches('/'), entry.name);
        if matcher.matches_any(&entry.name) {
            scan.items.push(
                SearchItem::new(
                    &entry.name,
                    format!("{}/{}", base.trim_end_matches('/'), encode_path(&child)),
                )
                .with_directory(entry.is_dir),
            );
        } else if entry.is_dir {
            scan.children.push((child, 1, 0));
        }
    }
    let received = received + page.entries.len();
    if received < page.total {
        scan.children
            .push((path.to_string(), page_number + 1, received));
    }
    scan
}

/// Only a host whose requests carry no session material has a public listing
/// that is safe to keep between runs: a cookie, or a user agent the site bound
/// to that session, makes the answer belong to that login alone.
fn disk_allowed(context: &SearchContext<'_>, base: &str) -> bool {
    let Some(host) = host_of(base) else {
        return false;
    };
    if context.config.session_cookies.contains_key(&host) {
        return false;
    }
    match context.config.session_user_agents.get(&host) {
        Some(user_agent) => user_agent == crate::resource_search::transport::USER_AGENT,
        None => true,
    }
}

fn seed_from_disk(
    cache: &DirectoryCache,
    context: &SearchContext<'_>,
    source_id: &str,
    base: &str,
) {
    if !disk_allowed(context, base) {
        return;
    }
    let Some(directory) = context.config.openlist_cache_directory.as_deref() else {
        return;
    };
    for stored in openlist_cache::load(directory, source_id, base) {
        let fetched = Instant::now()
            .checked_sub(stored.age())
            .unwrap_or_else(Instant::now);
        let key = cache_key(context, base, &stored.path, stored.page);
        cache.store_page(
            key,
            fetched,
            Arc::new(DirectoryPage {
                total: stored.total,
                entries: stored.entries,
            }),
        );
    }
}

fn search_with_cache(
    descriptor: SourceDescriptor,
    base: &str,
    parent: &str,
    query: &str,
    context: &SearchContext<'_>,
    cache: &DirectoryCache,
) -> SourceSearchResult {
    let started = Instant::now();
    cache.purge_expired();
    let mut root = format!("/{}", parent.trim_matches('/'))
        .trim_end_matches('/')
        .to_string();
    if root.is_empty() {
        root = "/".into();
    }
    seed_from_disk(cache, context, descriptor.id, base);
    let matcher = if context.queries.is_empty() {
        TitleMatcher::new([query])
    } else {
        TitleMatcher::new(context.queries.iter().map(String::as_str))
    };
    let persist = disk_allowed(context, base) && context.config.openlist_cache_directory.is_some();
    let state = Mutex::new(DirectoryWalk {
        queue: VecDeque::from([(root, 1, 0)]),
        ..DirectoryWalk::default()
    });
    let changed = Condvar::new();
    let parallel = context
        .config
        .max_parallel
        .clamp(1, crate::resource_search::MAX_PARALLEL);
    // A finished request immediately exposes its children to free workers.
    // A slow mount no longer holds every ready directory behind a batch join.
    std::thread::scope(|scope| {
        for _ in 0..parallel {
            scope.spawn(|| loop {
                let (path, page, received) = {
                    let mut walk = state.lock().expect("openlist walk");
                    loop {
                        if walk.stopped {
                            return;
                        }
                        if let Err(error) = check_work(context, started) {
                            walk.failure = Some(error);
                            walk.stopped = true;
                            changed.notify_all();
                            return;
                        }
                        if let Some(next) = walk.queue.pop_front() {
                            if walk.visited.insert(next.clone()) {
                                walk.active += 1;
                                break next;
                            }
                        } else if walk.active == 0 {
                            walk.stopped = true;
                            changed.notify_all();
                            return;
                        } else {
                            walk = changed.wait(walk).expect("openlist ready directories");
                        }
                    }
                };
                let loaded = load_directory(base, &path, page, context, cache, started);
                // Matching, encoding and child collection stay off the walk lock.
                let scanned = match &loaded {
                    Ok(loaded) => Some(scan_page(
                        &matcher,
                        base,
                        &path,
                        received,
                        page,
                        &loaded.page,
                    )),
                    Err(_) => None,
                };
                let fresh = matches!(&loaded, Ok(loaded) if loaded.stored.is_some());
                let mut walk = state.lock().expect("openlist walk");
                walk.active -= 1;
                match loaded {
                    Ok(loaded) => {
                        if persist {
                            if let Some(stored) = loaded.stored {
                                walk.stored.push(stored);
                            }
                        }
                        let scan = scanned.expect("a loaded page is always scanned");
                        // A cached page still contributes its hits, but only a
                        // page this search read may end the walk early: otherwise
                        // a warm cache would stop at the first stored match and
                        // never reach the directories behind it.
                        if !scan.items.is_empty() && fresh {
                            walk.fresh_found = true;
                        }
                        walk.items.extend(scan.items);
                        walk.queue.extend(scan.children);
                    }
                    Err(error) => {
                        if error.code == "cancelled" || error.code == "index_incomplete" {
                            walk.stopped = true;
                            walk.failure = Some(error);
                        } else {
                            walk.failure.get_or_insert(error);
                        }
                    }
                }
                if walk.fresh_found || (walk.queue.is_empty() && walk.active == 0) {
                    walk.stopped = true;
                }
                changed.notify_all();
            });
        }
    });
    let mut walk = state.into_inner().expect("finished openlist walk");
    if persist && !walk.stored.is_empty() {
        if let Some(directory) = context.config.openlist_cache_directory.as_deref() {
            openlist_cache::save(directory, descriptor.id, base, &walk.stored);
        }
    }
    if walk.fresh_found && !walk.queue.is_empty() && !context.is_cancelled() {
        walk.failure = Some(SourceError::new(
            "index_incomplete",
            "已找到资源文件或游戏目录；其余公开目录尚未遍历，重新搜索会复用目录缓存",
        ));
    }
    let mut result =
        SourceSearchResult::ok(descriptor, walk.items, started.elapsed().as_millis() as u64);
    if let Some(error) = walk.failure {
        if result.items.is_empty() {
            result.outcome = crate::resource_search::types::SourceOutcome::Error;
        }
        result.error_code = Some(error.code);
        result.error = Some(error.message);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::{SearchConfig, SearchContext};
    use crate::resource_search::sources::openlist_fs::WEI_ZHI_YUNPAN;
    use crate::resource_search::transport::{
        HttpRequest, HttpResponse, HttpTransport, TransportError,
    };
    use std::collections::BTreeMap;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    };

    #[test]
    fn aliases_match_in_one_directory_walk() {
        struct Aliases(Mutex<Vec<String>>);
        impl HttpTransport for Aliases {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let path = payload["path"].as_str().unwrap();
                self.0.lock().unwrap().push(path.into());
                assert_eq!(path, "/", "matching folders do not need another walk");
                Ok(HttpResponse {
                    status: 200,
                    final_url: request.url.clone(),
                    content_type: "application/json".into(),
                    body: serde_json::json!({"code":200,"data":{"total":3,"content":[
                        {"name":"千恋万花","is_dir":true},
                        {"name":"Senren Banka","is_dir":true},
                        {"name":"Other game","is_dir":true}
                    ]}})
                    .to_string(),
                })
            }
        }
        let queries: Vec<String> = vec!["千恋万花".into(), "Senren Banka".into()];
        let transport = Aliases(Mutex::new(Vec::new()));
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config).with_queries(&queries);
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://aliases.test",
            "/",
            &queries[0],
            &context,
            &DirectoryCache::default(),
        );
        assert_eq!(result.items.len(), 2);
        assert_eq!(*transport.0.lock().unwrap(), vec!["/"]);
        assert_eq!(result.error_code, Some("index_incomplete"));
    }

    #[test]
    fn fast_directory_children_do_not_wait_for_a_slow_peer() {
        use std::sync::{mpsc, Condvar};
        struct Tree {
            leaf: mpsc::Sender<()>,
            gate: (Mutex<bool>, Condvar),
        }
        impl HttpTransport for Tree {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let entries = match payload["path"].as_str().unwrap() {
                    "/" => vec![
                        serde_json::json!({"name":"Slow","is_dir":true}),
                        serde_json::json!({"name":"Fast","is_dir":true}),
                    ],
                    "/Fast" => vec![serde_json::json!({"name":"Leaf","is_dir":true})],
                    "/Fast/Leaf" => {
                        self.leaf.send(()).unwrap();
                        vec![serde_json::json!({"name":"千恋万花.7z","is_dir":false})]
                    }
                    "/Slow" => {
                        let mut ready = self.gate.0.lock().unwrap();
                        while !*ready {
                            ready = self.gate.1.wait(ready).unwrap();
                        }
                        vec![]
                    }
                    path => panic!("unexpected path {path}"),
                };
                Ok(HttpResponse { status:200, final_url:request.url.clone(), content_type:"application/json".into(),
                    body:serde_json::json!({"code":200,"data":{"total":entries.len(),"content":entries}}).to_string() })
            }
        }
        let (leaf, receiver) = mpsc::channel();
        let transport = Tree {
            leaf,
            gate: (Mutex::new(false), Condvar::new()),
        };
        let config = SearchConfig {
            max_parallel: 2,
            ..SearchConfig::default()
        };
        let advanced = std::thread::scope(|scope| {
            let search = scope.spawn(|| {
                search_with_cache(
                    WEI_ZHI_YUNPAN,
                    "https://pipeline.test",
                    "/",
                    "千恋万花",
                    &SearchContext::new(&transport, &config),
                    &DirectoryCache::default(),
                )
            });
            let advanced = receiver.recv_timeout(Duration::from_secs(1)).is_ok();
            *transport.gate.0.lock().unwrap() = true;
            transport.gate.1.notify_all();
            assert_eq!(search.join().unwrap().items.len(), 1);
            advanced
        });
        assert!(
            advanced,
            "ready children must run before a slow peer finishes"
        );
    }

    #[test]
    fn matching_game_folders_return_without_listing_other_games() {
        struct Games(Mutex<Vec<String>>);
        impl HttpTransport for Games {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let path = payload["path"].as_str().unwrap();
                self.0.lock().unwrap().push(path.into());
                assert_eq!(
                    payload["per_page"], 999999,
                    "read the upstream's full directory page"
                );
                let entries = if path == "/" {
                    vec![
                        serde_json::json!({"name":"千恋万花","is_dir":true}),
                        serde_json::json!({"name":"千恋万花 汉化版","is_dir":true}),
                        serde_json::json!({"name":"Other game","is_dir":true}),
                    ]
                } else {
                    vec![]
                };
                Ok(HttpResponse {
                    status: 200, final_url: request.url.clone(), content_type: "application/json".into(),
                    body: serde_json::json!({"code":200,"data":{"total":entries.len(),"content":entries}}).to_string(),
                })
            }
        }
        let transport = Games(Mutex::new(vec![]));
        let config = SearchConfig::default();
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://game-folders.test",
            "/",
            "千恋万花",
            &SearchContext::new(&transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(result.items.len(), 2);
        assert!(result
            .items
            .iter()
            .all(|item| item.is_directory == Some(true)));
        assert_eq!(*transport.0.lock().unwrap(), vec!["/"]);
        assert_eq!(result.error_code, Some("index_incomplete"));
    }

    #[test]
    fn configured_directory_concurrency_avoids_serial_batches() {
        use std::sync::{mpsc, Condvar};
        struct Tree {
            entered: mpsc::Sender<()>,
            gate: (Mutex<bool>, Condvar),
        }
        impl HttpTransport for Tree {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let content = if payload["path"] == "/" {
                    (0..crate::resource_search::MAX_PARALLEL)
                        .map(|i| serde_json::json!({"name":format!("Dir{i}"),"is_dir":true}))
                        .collect::<Vec<_>>()
                } else {
                    self.entered.send(()).unwrap();
                    let (lock, changed) = &self.gate;
                    let mut ready = lock.lock().unwrap();
                    while !*ready {
                        ready = changed.wait(ready).unwrap();
                    }
                    vec![]
                };
                Ok(HttpResponse { status:200, final_url:request.url.clone(), content_type:"application/json".into(), body:serde_json::json!({"code":200,"data":{"total":content.len(),"content":content}}).to_string() })
            }
        }
        let (entered, waiting) = mpsc::channel();
        let transport = Tree {
            entered,
            gate: (Mutex::new(false), Condvar::new()),
        };
        let config = SearchConfig {
            max_parallel: crate::resource_search::MAX_PARALLEL,
            ..SearchConfig::default()
        };
        let cache = DirectoryCache::default();
        let active = std::thread::scope(|scope| {
            let search = scope.spawn(|| {
                search_with_cache(
                    WEI_ZHI_YUNPAN,
                    "https://parallel-index.test",
                    "/",
                    "missing-game",
                    &SearchContext::new(&transport, &config),
                    &cache,
                )
            });
            let mut active = 0;
            while active < crate::resource_search::MAX_PARALLEL
                && waiting.recv_timeout(Duration::from_secs(1)).is_ok()
            {
                active += 1;
            }
            *transport.gate.0.lock().unwrap() = true;
            transport.gate.1.notify_all();
            let result = search.join().unwrap();
            assert!(result.items.is_empty());
            assert!(result.error.is_none());
            active
        });
        assert_eq!(
            active,
            crate::resource_search::MAX_PARALLEL,
            "independent directory pages must share one network round"
        );
    }

    #[test]
    fn matching_first_page_does_not_wait_for_remaining_directory_pages() {
        struct Pages(Mutex<Vec<u64>>);
        impl HttpTransport for Pages {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let page = payload["page"].as_u64().unwrap();
                self.0.lock().unwrap().push(page);
                let content = (0..100).map(|i| serde_json::json!({"name":if page==1 && i==0 {"千恋万花.7z".into()} else {format!("other-{page}-{i}.zip")},"is_dir":false})).collect::<Vec<_>>();
                Ok(HttpResponse {
                    status: 200,
                    final_url: request.url.clone(),
                    content_type: "application/json".into(),
                    body: serde_json::json!({"code":200,"data":{"total":200,"content":content}})
                        .to_string(),
                })
            }
        }
        let transport = Pages(Mutex::new(vec![]));
        let config = SearchConfig::default();
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://first-page.test",
            "/",
            "千恋万花",
            &SearchContext::new(&transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(result.items.len(), 1);
        assert_eq!(
            *transport.0.lock().unwrap(),
            vec![1],
            "file hits must return before requesting another page"
        );
        assert_eq!(result.error_code, Some("index_incomplete"));
    }

    #[test]
    fn returns_first_file_hits_without_walking_unrelated_remaining_directories() {
        struct Tree(Mutex<Vec<String>>);
        impl HttpTransport for Tree {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                let path = payload["path"].as_str().unwrap();
                self.0.lock().unwrap().push(path.into());
                let content = if path == "/" {
                    (0..12)
                        .map(|i| serde_json::json!({"name":format!("Dir{i}"),"is_dir":true}))
                        .collect::<Vec<_>>()
                } else if path == "/Dir0" {
                    vec![serde_json::json!({"name":"千恋＊万花.7z","is_dir":false})]
                } else {
                    vec![]
                };
                Ok(HttpResponse { status:200, final_url:request.url.clone(), content_type:"application/json".into(),
                    body:serde_json::json!({"code":200,"data":{"total":content.len(),"content":content}}).to_string() })
            }
        }
        let transport = Tree(Mutex::new(Vec::new()));
        let config = SearchConfig {
            max_parallel: 1,
            ..SearchConfig::default()
        };
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://first-hit.test",
            "/",
            "千恋万花",
            &SearchContext::new(&transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(result.items.len(), 1);
        assert!(!transport.0.lock().unwrap().contains(&"/Dir1".into()));
        assert_eq!(result.error_code, Some("index_incomplete"));
    }

    enum Reply {
        Entries(Vec<(&'static str, bool)>),
        Locked,
        ServerError,
    }

    struct Fixture {
        requests: Mutex<Vec<String>>,
        replies: BTreeMap<String, Reply>,
    }

    impl Fixture {
        fn new(replies: impl IntoIterator<Item = (&'static str, Reply)>) -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
                replies: replies
                    .into_iter()
                    .map(|(path, reply)| (path.to_string(), reply))
                    .collect(),
            }
        }

        fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }

        fn request_count(&self, path: &str) -> usize {
            self.requests().iter().filter(|seen| *seen == path).count()
        }
    }

    impl HttpTransport for Fixture {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            let payload: serde_json::Value =
                serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
            let path = payload["path"].as_str().unwrap().to_string();
            self.requests.lock().unwrap().push(path.clone());
            let reply = self
                .replies
                .get(&path)
                .expect("every requested directory is scripted");
            let body = match reply {
                Reply::Entries(entries) => serde_json::json!({
                    "code": 200,
                    "message": "success",
                    "data": {
                        "total": entries.len(),
                        "content": entries
                            .iter()
                            .map(|(name, is_dir)| serde_json::json!({
                                "name": name,
                                "is_dir": is_dir,
                                "size": 7,
                            }))
                            .collect::<Vec<_>>(),
                    },
                }),
                Reply::Locked => serde_json::json!({
                    "code": 403,
                    "message": "password is incorrect or you have no permission",
                }),
                Reply::ServerError => serde_json::json!({
                    "code": 500,
                    "message": "internal error",
                }),
            };
            Ok(HttpResponse {
                status: 200,
                final_url: request.url.clone(),
                content_type: "application/json".into(),
                body: body.to_string(),
            })
        }
    }

    fn scratch_cache_dir(name: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        std::env::temp_dir().join(format!(
            "gamelaucher-openlist-index-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn a_locked_directory_is_not_requested_twice_in_one_generation() {
        let transport = Fixture::new([
            ("/", Reply::Entries(vec![("Locked", true), ("Open", true)])),
            ("/Locked", Reply::Locked),
            ("/Open", Reply::Entries(vec![])),
        ]);
        let config = SearchConfig::default();
        let cache = DirectoryCache::default();
        let context = SearchContext::new(&transport, &config);
        let first = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://locked.test",
            "/",
            "missing",
            &context,
            &cache,
        );
        assert_eq!(first.error_code, Some("unexpected_payload"), "{first:?}");
        assert_eq!(transport.request_count("/Locked"), 1);
        let after_first = transport.requests().len();

        let second = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://locked.test",
            "/",
            "missing",
            &context,
            &cache,
        );
        assert_eq!(
            transport.requests().len(),
            after_first,
            "a locked directory must come from the negative cache"
        );
        assert_eq!(
            second.error_code,
            Some("unexpected_payload"),
            "the real authorization error is still reported"
        );
        assert!(second.error.is_some_and(|error| error.contains("password")));
    }

    #[test]
    fn a_new_session_generation_requests_a_locked_directory_again() {
        let transport = Fixture::new([
            ("/", Reply::Entries(vec![("Locked", true)])),
            ("/Locked", Reply::Locked),
        ]);
        let cache = DirectoryCache::default();
        let first = SearchConfig {
            session_generation: 7,
            ..SearchConfig::default()
        };
        let second = SearchConfig {
            session_generation: 8,
            ..SearchConfig::default()
        };
        let _ = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://generation.test",
            "/",
            "missing",
            &SearchContext::new(&transport, &first),
            &cache,
        );
        assert_eq!(transport.request_count("/Locked"), 1);
        let _ = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://generation.test",
            "/",
            "missing",
            &SearchContext::new(&transport, &second),
            &cache,
        );
        assert_eq!(
            transport.request_count("/Locked"),
            2,
            "a new login must ask the directory again"
        );
    }

    #[test]
    fn a_server_error_is_requested_again_on_the_next_search() {
        let transport = Fixture::new([
            ("/", Reply::Entries(vec![("Broken", true)])),
            ("/Broken", Reply::ServerError),
        ]);
        let config = SearchConfig::default();
        let cache = DirectoryCache::default();
        let context = SearchContext::new(&transport, &config);
        let first = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://error.test",
            "/",
            "missing",
            &context,
            &cache,
        );
        assert_eq!(first.error_code, Some("unexpected_payload"));
        let _ = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://error.test",
            "/",
            "missing",
            &context,
            &cache,
        );
        assert_eq!(
            transport.request_count("/Broken"),
            2,
            "a transient failure must not be remembered"
        );
    }

    #[test]
    fn a_public_page_is_reused_from_disk_by_a_new_cache_instance() {
        let directory = scratch_cache_dir("reuse");
        let config = SearchConfig {
            openlist_cache_directory: Some(directory.clone()),
            ..SearchConfig::default()
        };
        let first_transport = Fixture::new([("/", Reply::Entries(vec![("千恋万花.7z", false)]))]);
        let first = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://disk.test",
            "/",
            "千恋万花",
            &SearchContext::new(&first_transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(first.items.len(), 1, "{first:?}");

        let second_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let second = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://disk.test",
            "/",
            "千恋万花",
            &SearchContext::new(&second_transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(second.items, first.items);
        assert!(
            second_transport.requests().is_empty(),
            "a fresh cache instance reads the page from disk"
        );
        let written =
            std::fs::read_to_string(directory.join(format!("{}.json", WEI_ZHI_YUNPAN.id)))
                .expect("the page is persisted");
        assert!(!written.contains("password"), "{written}");
        assert!(!written.contains("cookie"), "{written}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn expired_pages_and_authenticated_hosts_do_not_use_the_disk_cache() {
        let directory = scratch_cache_dir("expired");
        let stale = openlist_cache::CachedPage {
            path: "/".into(),
            page: 1,
            total: 1,
            read_at: SystemTime::now()
                .checked_sub(openlist_cache::TTL + Duration::from_secs(60))
                .expect("a past instant"),
            entries: vec![openlist_cache::Entry {
                name: "千恋万花.7z".into(),
                is_dir: false,
            }],
        };
        openlist_cache::save(
            &directory,
            WEI_ZHI_YUNPAN.id,
            "https://expired.test",
            &[stale],
        );
        let expired_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let config = SearchConfig {
            openlist_cache_directory: Some(directory.clone()),
            ..SearchConfig::default()
        };
        let expired = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://expired.test",
            "/",
            "千恋万花",
            &SearchContext::new(&expired_transport, &config),
            &DirectoryCache::default(),
        );
        assert!(expired.items.is_empty());
        assert_eq!(
            expired_transport.requests().len(),
            1,
            "an expired page is not reused"
        );

        let auth_directory = scratch_cache_dir("auth");
        let seeded = openlist_cache::CachedPage {
            path: "/Other".into(),
            page: 1,
            total: 1,
            read_at: SystemTime::now(),
            entries: vec![openlist_cache::Entry {
                name: "千恋万花.7z".into(),
                is_dir: false,
            }],
        };
        openlist_cache::save(
            &auth_directory,
            WEI_ZHI_YUNPAN.id,
            "https://auth.test",
            &[seeded],
        );
        let auth_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let auth_config = SearchConfig {
            openlist_cache_directory: Some(auth_directory.clone()),
            ..SearchConfig::default()
        }
        .with_session_cookie("auth.test", "sid=1");
        let authenticated = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://auth.test",
            "/",
            "千恋万花",
            &SearchContext::new(&auth_transport, &auth_config),
            &DirectoryCache::default(),
        );
        assert!(authenticated.items.is_empty());
        assert_eq!(
            auth_transport.requests().len(),
            1,
            "a host with a session must not replay a public page"
        );
        assert_eq!(
            openlist_cache::load(&auth_directory, WEI_ZHI_YUNPAN.id, "https://auth.test").len(),
            1,
            "nothing is written for an authenticated host"
        );
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&auth_directory);
    }

    #[test]
    fn a_cached_match_does_not_stop_the_walk_before_the_rest_is_visited() {
        let transport = Fixture::new([
            ("/", Reply::Entries(vec![("A", true)])),
            ("/A", Reply::Entries(vec![("A1", true), ("B", true)])),
            (
                "/A/A1",
                Reply::Entries(vec![("A-Game.7z", false), ("千恋万花.7z", false)]),
            ),
            ("/A/B", Reply::Entries(vec![("千恋万花 汉化版.7z", false)])),
        ]);
        let config = SearchConfig {
            max_parallel: 1,
            ..SearchConfig::default()
        };
        let cache = DirectoryCache::default();
        let context = SearchContext::new(&transport, &config);
        let warm = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://stale.test",
            "/",
            "A-Game",
            &context,
            &cache,
        );
        assert_eq!(warm.items.len(), 1, "{warm:?}");
        assert_eq!(transport.request_count("/A/B"), 0);

        let second = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://stale.test",
            "/",
            "千恋万花",
            &context,
            &cache,
        );
        assert_eq!(second.items.len(), 2, "{second:?}");
        assert_eq!(
            transport.request_count("/A/B"),
            1,
            "a cached match must not end the walk"
        );
    }

    #[test]
    fn session_material_is_part_of_the_directory_cache_key() {
        let base = "https://scope.test";
        let cache = DirectoryCache::default();
        let generation = 5;
        let first = SearchConfig {
            session_generation: generation,
            ..SearchConfig::default()
        }
        .with_session_cookie("scope.test", "sid=1");
        let second = SearchConfig {
            session_generation: generation,
            ..SearchConfig::default()
        }
        .with_session_cookie("scope.test", "sid=2");
        let public = SearchConfig {
            session_generation: generation,
            ..SearchConfig::default()
        };

        let first_transport = Fixture::new([("/", Reply::Entries(vec![("千恋万花.7z", false)]))]);
        let first_result = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&first_transport, &first),
            &cache,
        );
        assert_eq!(first_result.items.len(), 1, "{first_result:?}");
        assert_eq!(first_transport.requests().len(), 1);

        let second_transport = Fixture::new([("/", Reply::Entries(vec![("千恋万花.7z", false)]))]);
        let second_result = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&second_transport, &second),
            &cache,
        );
        assert_eq!(second_result.items.len(), 1, "{second_result:?}");
        assert_eq!(
            second_transport.requests().len(),
            1,
            "another cookie of the same generation must read its own page"
        );

        let public_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let public_result = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&public_transport, &public),
            &cache,
        );
        assert_eq!(
            public_transport.requests().len(),
            1,
            "a public search must ask instead of reading a private page"
        );
        assert!(
            public_result.items.is_empty(),
            "the private page must not answer a public search: {public_result:?}"
        );
    }

    #[test]
    fn seeding_from_disk_keeps_a_newer_memory_page() {
        let directory = scratch_cache_dir("seed");
        let config = SearchConfig {
            openlist_cache_directory: Some(directory.clone()),
            ..SearchConfig::default()
        };
        let base = "https://seed.test";
        let cache = DirectoryCache::default();
        let first_transport = Fixture::new([("/", Reply::Entries(vec![("千恋万花.7z", false)]))]);
        let first = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&first_transport, &config),
            &cache,
        );
        assert_eq!(first.items.len(), 1, "{first:?}");

        // Replace the stored page with an older one that answers differently.
        let stored = directory.join(format!("{}.json", WEI_ZHI_YUNPAN.id));
        std::fs::remove_file(&stored).expect("the stored page is replaceable");
        openlist_cache::save(
            &directory,
            WEI_ZHI_YUNPAN.id,
            base,
            &[openlist_cache::CachedPage {
                path: "/".into(),
                page: 1,
                total: 1,
                read_at: SystemTime::now()
                    .checked_sub(Duration::from_secs(300))
                    .expect("a past instant"),
                entries: vec![openlist_cache::Entry {
                    name: "OldOnly.7z".into(),
                    is_dir: false,
                }],
            }],
        );

        let second_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let second = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&second_transport, &config),
            &cache,
        );
        assert_eq!(
            second.items, first.items,
            "an older stored page must not replace the page this session read"
        );
        assert!(second_transport.requests().is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_custom_user_agent_excludes_the_disk_cache() {
        let directory = scratch_cache_dir("user-agent");
        let base = "https://ua.test";
        openlist_cache::save(
            &directory,
            WEI_ZHI_YUNPAN.id,
            base,
            &[openlist_cache::CachedPage {
                path: "/".into(),
                page: 1,
                total: 1,
                read_at: SystemTime::now(),
                entries: vec![openlist_cache::Entry {
                    name: "千恋万花.7z".into(),
                    is_dir: false,
                }],
            }],
        );

        let custom = SearchConfig {
            openlist_cache_directory: Some(directory.clone()),
            session_user_agents: BTreeMap::from([(
                "ua.test".to_string(),
                "LauncherCustom/1.0".to_string(),
            )]),
            ..SearchConfig::default()
        };
        let custom_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let custom_result = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&custom_transport, &custom),
            &DirectoryCache::default(),
        );
        assert!(
            custom_result.items.is_empty(),
            "a custom user agent must not read the public page: {custom_result:?}"
        );
        assert_eq!(custom_transport.requests().len(), 1);
        let stored = openlist_cache::load(&directory, WEI_ZHI_YUNPAN.id, base);
        assert_eq!(stored.len(), 1);
        assert_eq!(
            stored[0].entries[0].name, "千恋万花.7z",
            "an answer of a custom user agent is not persisted"
        );

        let default_agent = SearchConfig {
            openlist_cache_directory: Some(directory.clone()),
            session_user_agents: BTreeMap::from([(
                "ua.test".to_string(),
                crate::resource_search::transport::USER_AGENT.to_string(),
            )]),
            ..SearchConfig::default()
        };
        let default_transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let default_result = search_with_cache(
            WEI_ZHI_YUNPAN,
            base,
            "/",
            "千恋万花",
            &SearchContext::new(&default_transport, &default_agent),
            &DirectoryCache::default(),
        );
        assert_eq!(
            default_result.items.len(),
            1,
            "the default user agent still reuses the public page"
        );
        assert!(default_transport.requests().is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_late_response_never_replaces_one_issued_later() {
        let transport = Fixture::new([("/", Reply::Entries(vec![]))]);
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        let key = cache_key(&context, "https://race.test", "/", 1);
        let cache = DirectoryCache::default();
        let past = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("a past instant");

        // The later request answered 403 first, then the earlier 200 arrives.
        cache.store_locked(
            key.clone(),
            Instant::now(),
            SourceError::new("unexpected_payload", "password is incorrect"),
        );
        cache.store_page(
            key.clone(),
            past,
            Arc::new(DirectoryPage {
                entries: Vec::new(),
                total: 0,
            }),
        );
        assert!(
            matches!(cache.lookup(&key), Some(Cached::Locked(..))),
            "an older 200 must not replace a newer 403"
        );

        // The later request answered 200 first, then the earlier 403 arrives.
        cache.store_page(
            key.clone(),
            Instant::now(),
            Arc::new(DirectoryPage {
                entries: Vec::new(),
                total: 0,
            }),
        );
        cache.store_locked(
            key.clone(),
            past,
            SourceError::new("unexpected_payload", "password is incorrect"),
        );
        assert!(
            matches!(cache.lookup(&key), Some(Cached::Page(..))),
            "an older 403 must not replace a newer 200"
        );
    }

    struct DirectoryTransport {
        requests: Mutex<Vec<(String, u64)>>,
        cancelled: Option<AtomicBool>,
        denied: bool,
    }

    impl HttpTransport for DirectoryTransport {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            assert!(request.url.ends_with("/api/fs/list"));
            let body: serde_json::Value =
                serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
            let path = body["path"].as_str().unwrap();
            let page = body["page"].as_u64().unwrap();
            self.requests.lock().unwrap().push((path.into(), page));
            if let Some(cancelled) = &self.cancelled {
                cancelled.store(true, Ordering::Relaxed);
            }
            let body = if self.denied {
                serde_json::json!({"code":403,"message":"password required"})
            } else {
                match (path, page) {
                    ("/", 1) => {
                        serde_json::json!({"code":200,"data":{"total":2,"content":[{"name":"Key","is_dir":true}]}})
                    }
                    ("/", 2) => {
                        serde_json::json!({"code":200,"data":{"total":2,"content":[{"name":"Other","is_dir":true}]}})
                    }
                    ("/Key", 1) => {
                        serde_json::json!({"code":200,"data":{"total":0,"content":[]}})
                    }
                    ("/Other", 1) => {
                        serde_json::json!({"code":200,"data":{"total":1,"content":[{"name":"CLANNAD #1.zip","is_dir":false}]}})
                    }
                    _ => panic!("unexpected directory {path} page {page}"),
                }
            };
            Ok(HttpResponse {
                status: 200,
                final_url: request.url.clone(),
                content_type: "application/json".into(),
                body: body.to_string(),
            })
        }
    }

    fn transport() -> DirectoryTransport {
        DirectoryTransport {
            requests: Mutex::new(Vec::new()),
            cancelled: None,
            denied: false,
        }
    }

    #[test]
    fn indexes_every_page_and_reuses_directory_cache_for_aliases() {
        let transport = transport();
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        let cache = DirectoryCache::default();
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://index.test",
            "/",
            "CLANNAD",
            &context,
            &cache,
        );
        assert_eq!(result.items.len(), 1, "{result:?}");
        assert_eq!(
            result.items[0].url,
            "https://index.test/Other/CLANNAD%20%231.zip"
        );
        let requests = transport.requests.lock().unwrap().len();
        assert_eq!(
            requests, 4,
            "the game on a later directory page must remain discoverable"
        );
        let alias = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://index.test",
            "/",
            "clannad",
            &context,
            &cache,
        );
        assert_eq!(alias.items, result.items);
        assert_eq!(transport.requests.lock().unwrap().len(), requests);
    }

    #[test]
    fn cancellation_stops_before_another_directory_request() {
        let mut transport = transport();
        transport.cancelled = Some(AtomicBool::new(false));
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config)
            .with_cancellation(transport.cancelled.as_ref().unwrap());
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://cancel.test",
            "/",
            "CLANNAD",
            &context,
            &DirectoryCache::default(),
        );
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
        assert_eq!(result.error_code, Some("cancelled"));
    }

    #[test]
    fn authentication_failure_is_not_an_empty_success() {
        let mut transport = transport();
        transport.denied = true;
        let config = SearchConfig::default();
        let result = search_with_cache(
            WEI_ZHI_YUNPAN,
            "https://private.test",
            "/",
            "CLANNAD",
            &SearchContext::new(&transport, &config),
            &DirectoryCache::default(),
        );
        assert_eq!(
            result.outcome,
            crate::resource_search::types::SourceOutcome::Error
        );
        assert!(result.error.unwrap().contains("password required"));
    }
}
