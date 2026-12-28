//! Progressive search jobs.
//!
//! Each source has its own network latency. The launcher starts a job and polls it: each
//! finished source is visible immediately, the UI does not wait for the slowest
//! site, and a detail screen can re-run a single source straight from the cache.
//!
//! One detail screen usually knows several names for the same game, so a job takes
//! every alias at once and schedules one sweep over all sources: the aliases share
//! the worker pool instead of multiplying it, and hits that two aliases both
//! return collapse into one item per URL.

use crate::resource_search::catalog::{merged_catalog, SourceHandle};
use crate::resource_search::context::{SearchConfig, SearchContext};
use crate::resource_search::local_index;
use crate::resource_search::title_match::{filter_source_result, TitleMatcher};
use crate::resource_search::transport::{default_transport, SharedTransport};
use crate::resource_search::types::{SearchItem, SourceOutcome, SourceSearchResult};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const JOB_SCHEMA: &str = "gamelaucher.resource-search-job/v0.1";

/// Cached source answers stay valid for as long as upstream caches its own
/// static indexes.
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Completed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
pub struct JobSnapshot {
    pub schema: &'static str,
    pub job_id: u64,
    /// Every alias this job sweeps, in the order the caller supplied them.
    pub queries: Vec<String>,
    pub status: JobStatus,
    pub total: usize,
    pub completed: usize,
    pub cache_hits: usize,
    pub elapsed_ms: u64,
    /// Each returned alias advances its source revision, including empty answers.
    pub source_revisions: BTreeMap<String, u64>,
    /// Answers already available, even while other aliases are still running.
    pub results: Vec<SourceSearchResult>,
}

struct Job {
    queries: Vec<String>,
    matcher: TitleMatcher,
    total: usize,
    /// Number of answers each planned source must publish to finish.
    expected: Vec<usize>,
    started: Instant,
    cancelled: AtomicBool,
    state: Mutex<JobState>,
}

struct JobState {
    answers: Vec<SourceAccumulator>,
    revisions: Vec<u64>,
    completed: usize,
    status: JobStatus,
    cache_hits: usize,
}

fn jobs() -> &'static Mutex<BTreeMap<u64, Arc<Job>>> {
    static JOBS: OnceLock<Mutex<BTreeMap<u64, Arc<Job>>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Cache identity: session generation, source and alias. The generation is part
/// of the key so an answer fetched while the app was anonymous is never replayed
/// after the user logged in and the session became usable.
type CacheKey = (u64, String, String);

fn cache() -> &'static Mutex<BTreeMap<CacheKey, (Instant, SourceSearchResult)>> {
    static CACHE: OnceLock<Mutex<BTreeMap<CacheKey, (Instant, SourceSearchResult)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn cached(generation: u64, source_id: &str, query: &str) -> Option<SourceSearchResult> {
    let guard = cache().lock().expect("resource search cache mutex");
    guard
        .get(&(generation, source_id.to_string(), query.to_string()))
        .filter(|(stored_at, _)| stored_at.elapsed() < CACHE_TTL)
        .map(|(_, result)| result.clone())
}

fn store(generation: u64, source_id: &str, query: &str, result: &SourceSearchResult) {
    if result.error.is_some() || !matches!(result.outcome, SourceOutcome::Ok | SourceOutcome::Empty)
    {
        return;
    }
    let mut guard = cache().lock().expect("resource search cache mutex");
    // A catalogue sweep stores one entry per source, so expired answers are
    // dropped on every write instead of staying for the process lifetime.
    guard.retain(|_, (stored_at, _)| stored_at.elapsed() < CACHE_TTL);
    guard.insert(
        (generation, source_id.to_string(), query.to_string()),
        (Instant::now(), result.clone()),
    );
}

/// Drop cached answers, for example when the user asks for a hard refresh or the
/// session material changed without bumping `SearchConfig::session_generation`.
pub fn clear_cache() {
    cache().lock().expect("resource search cache mutex").clear();
}

/// Search one source, reusing a fresh cached answer when there is one.
pub fn search_cached(
    source_id: &str,
    query: &str,
    config: &SearchConfig,
    transport: &dyn crate::resource_search::transport::HttpTransport,
) -> SourceSearchResult {
    let generation = config.session_generation;
    if let Some(hit) = cached(generation, source_id, query) {
        return hit;
    }
    let result = crate::resource_search::search_source(source_id, query, config, transport);
    store(generation, source_id, query, &result);
    result
}

/// Incrementally combines the already filtered answers for one source.
#[derive(Default)]
struct SourceAccumulator {
    items: BTreeMap<String, SearchItem>,
    elapsed_ms: u64,
    first_error: Option<SourceSearchResult>,
    incomplete: Option<(Option<String>, Option<&'static str>)>,
    last: Option<SourceSearchResult>,
    received: usize,
}

impl SourceAccumulator {
    /// `result` must already be filtered against every job alias.
    fn push_filtered(&mut self, mut result: SourceSearchResult) {
        self.elapsed_ms += result.elapsed_ms;
        self.received += 1;
        for item in std::mem::take(&mut result.items) {
            self.items.entry(item.url.clone()).or_insert(item);
        }
        result.count = 0;
        if result.outcome == SourceOutcome::Error && self.first_error.is_none() {
            self.first_error = Some(result.clone());
        }
        if result.error_code == Some("index_incomplete") && self.incomplete.is_none() {
            self.incomplete = Some((result.error.clone(), result.error_code));
        }
        self.last = Some(result);
    }

    fn snapshot(&self) -> Option<SourceSearchResult> {
        let last = self.last.as_ref()?;
        let mut merged = if self.items.is_empty() {
            self.first_error.clone().unwrap_or_else(|| last.clone())
        } else {
            last.clone()
        };
        merged.items = self.items.values().cloned().collect();
        merged.count = merged.items.len();
        merged.elapsed_ms = self.elapsed_ms;
        if !merged.items.is_empty() {
            merged.outcome = SourceOutcome::Ok;
            (merged.error, merged.error_code) = self.incomplete.clone().unwrap_or((None, None));
        } else if merged.outcome == SourceOutcome::Ok {
            merged.outcome = SourceOutcome::Empty;
        }
        Some(merged)
    }
}

#[cfg(test)]
mod directory_status_tests {
    use super::*;

    #[test]
    fn partial_directory_hits_keep_the_incomplete_status() {
        let mut result = SourceSearchResult::ok(
            crate::resource_search::sources::openlist_fs::WEI_ZHI_YUNPAN,
            vec![SearchItem::new("千恋万花", "https://source.test/game")],
            5,
        );
        result.error_code = Some("index_incomplete");
        result.error = Some("remaining directories are not indexed".into());
        let matcher = TitleMatcher::new(["千恋万花"]);
        let mut accumulator = SourceAccumulator::default();
        accumulator.push_filtered(filter_source_result(&result, &matcher));
        let merged = accumulator.snapshot().unwrap();
        assert_eq!(merged.count, 1);
        assert_eq!(merged.outcome, SourceOutcome::Ok);
        assert_eq!(merged.error_code, Some("index_incomplete"));
    }
}

fn is_aggregate_source(handle: &SourceHandle) -> bool {
    matches!(
        handle.id(),
        "searchgal.aggregate" | "searchgal.aggregate-mirror"
    )
}

fn plan_for(
    config: &SearchConfig,
    requested: Option<&[String]>,
    aggregate_title: Option<&str>,
) -> Vec<SourceHandle> {
    // The product contract is a search over every default source: a source that
    // upstream marked disabled is still planned and reports its real outcome,
    // because the site may work today and the UI shows the live state next to
    // the result. Opt-in sources are skipped unless the caller names them, or
    // unless one aggregate title folds the two SearchGal aggregate endpoints
    // into the default sweep.
    let include_aggregates = aggregate_title.is_some_and(|title| !title.trim().is_empty());
    let mut sources: Vec<_> = merged_catalog(local_index::discover_local_indexes(
        &config.local_index_dirs,
    ))
    .sources
    .into_iter()
    .filter(|handle| match requested {
        Some(ids) if !ids.is_empty() => ids.iter().any(|id| id == handle.id()),
        _ => !handle.explicit_only() || (include_aggregates && is_aggregate_source(handle)),
    })
    .collect();
    sources.sort_by_key(|source| {
        source.protocol() != crate::resource_search::types::SourceProtocol::OpenListFs
    });
    sources
}

fn publish(job: &Job, index: usize, result: &SourceSearchResult, matcher: &TitleMatcher) {
    let filtered = filter_source_result(result, matcher);
    publish_filtered(job, index, filtered);
}

fn publish_filtered(job: &Job, index: usize, result: SourceSearchResult) {
    let mut state = job.state.lock().expect("resource search job mutex");
    state.answers[index].push_filtered(result);
    state.revisions[index] += 1;
    if state.answers[index].received == job.expected[index] {
        state.completed += 1;
    }
}

/// Start a background search over every alias. The returned id is polled with
/// [`poll`]; the aliases share one worker pool, so a detail screen with three
/// names still shares at most `max_parallel` source workers. Directory sources
/// use their bounded local request pool while matching all aliases in one walk.
///
/// A non-empty `aggregate_title` that matches one of `queries` adds the two
/// opt-in SearchGal aggregate endpoints to the default plan and sweeps each
/// once with that title, while direct sources keep the full alias flow.
pub fn start(
    queries: &[String],
    requested: Option<&[String]>,
    aggregate_title: Option<&str>,
    config: SearchConfig,
    max_parallel: usize,
) -> u64 {
    static NEXT_JOB_ID: AtomicUsize = AtomicUsize::new(1);
    let job_id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed) as u64;
    let queries: Vec<String> = queries
        .iter()
        .map(|query| query.trim().to_string())
        .filter(|query| !query.is_empty())
        .collect();
    let aggregate_title = aggregate_title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string);
    // The dispatcher guarantees a supplied aggregate title is one of the
    // queries. Only a matched title enables the aggregate endpoints; without
    // one the ordinary query/alias flow is unchanged.
    let aggregate_query_index = aggregate_title
        .as_ref()
        .and_then(|title| queries.iter().position(|query| query == title));
    let plan = plan_for(
        &config,
        requested,
        aggregate_query_index.and(aggregate_title.as_deref()),
    );
    let total = plan.len();
    let expected: Vec<usize> = plan
        .iter()
        .map(|handle| {
            if aggregate_query_index.is_some() && is_aggregate_source(handle) {
                1
            } else {
                queries.len()
            }
        })
        .collect();
    let matcher = TitleMatcher::new(queries.iter().map(String::as_str));
    let job = Arc::new(Job {
        queries: queries.clone(),
        matcher,
        total,
        expected,
        started: Instant::now(),
        cancelled: AtomicBool::new(false),
        state: Mutex::new(JobState {
            answers: (0..total).map(|_| SourceAccumulator::default()).collect(),
            revisions: vec![0; total],
            completed: 0,
            status: JobStatus::Running,
            cache_hits: 0,
        }),
    });
    jobs()
        .lock()
        .expect("resource search jobs mutex")
        .insert(job_id, Arc::clone(&job));

    let worker_count = max_parallel.clamp(1, crate::resource_search::MAX_PARALLEL);
    std::thread::spawn(move || {
        let config = Arc::new(config);
        let transport = SharedTransport::new(default_transport());
        let context = SearchContext::new(&transport, &config).with_cancellation(&job.cancelled);
        let generation = config.session_generation;

        let equivalent_aliases: Vec<usize> = (1..queries.len())
            .filter(|&index| {
                crate::resource_search::html::title_matches(&queries[index], &queries[0])
                    && crate::resource_search::html::title_matches(&queries[0], &queries[index])
            })
            .collect();
        let alias_matchers: Vec<TitleMatcher> = queries
            .iter()
            .map(|query| TitleMatcher::new([query.as_str()]))
            .collect();
        let mut pending = VecDeque::new();
        let mut directory_queries: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        // Cached answers are already available. Publish them before any network
        // work so even one blocked worker cannot delay a warm source.
        for query_index in 0..queries.len() {
            for (index, handle) in plan.iter().enumerate() {
                // Both aggregate endpoints leave in the first alias round, but
                // their one task reads and caches the main-title index wherever
                // that alias sits in `queries`.
                let task_query_index = if is_aggregate_source(handle) {
                    match aggregate_query_index {
                        Some(main) if query_index == 0 => main,
                        Some(_) => continue,
                        None => query_index,
                    }
                } else {
                    query_index
                };
                let query = &queries[task_query_index];
                if let Some(hit) = cached(generation, handle.id(), query) {
                    job.state
                        .lock()
                        .expect("resource search job mutex")
                        .cache_hits += 1;
                    publish(&job, index, &hit, &job.matcher);
                } else {
                    if handle.uses_directory_index() {
                        let missing = directory_queries.entry(index).or_default();
                        if missing.is_empty() {
                            pending.push_back((index, task_query_index));
                        }
                        missing.push(task_query_index);
                    } else {
                        pending.push_back((index, task_query_index));
                    }
                }
            }
        }
        let pending = Mutex::new(pending);
        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                scope.spawn(|| loop {
                    if job.cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some((index, query_index)) =
                        pending.lock().expect("search task queue").pop_front()
                    else {
                        break;
                    };
                    let query = &queries[query_index];
                    let handle = &plan[index];
                    if let Some(missing) = directory_queries.get(&index) {
                        let aliases: Vec<String> = missing
                            .iter()
                            .map(|&index| queries[index].clone())
                            .collect();
                        let context = SearchContext::new(&transport, &config)
                            .with_cancellation(&job.cancelled)
                            .with_queries(&aliases);
                        let result = handle.search(query, &context);
                        if job.cancelled.load(Ordering::Relaxed) {
                            break;
                        }
                        for (alias_index, alias) in aliases.iter().enumerate() {
                            let mut answer = filter_source_result(
                                &result,
                                &alias_matchers[missing[alias_index]],
                            );
                            if alias_index > 0 {
                                answer.elapsed_ms = 0;
                            }
                            store(generation, handle.id(), alias, &answer);
                            publish_filtered(&job, index, answer);
                        }
                        continue;
                    }
                    let result = if let Some(hit) = cached(generation, handle.id(), query) {
                        job.state
                            .lock()
                            .expect("resource search job mutex")
                            .cache_hits += 1;
                        hit
                    } else {
                        let fresh = handle.search(query, &context);
                        store(generation, handle.id(), query, &fresh);
                        fresh
                    };
                    if job.cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    // Exact source APIs may require decorative punctuation.
                    // Resolve those equivalent spellings as soon as this source
                    // answers, before unrelated slow sites delay the alias round.
                    if query_index == 0 {
                        let mut queue = pending.lock().expect("search task queue");
                        for &alias in equivalent_aliases.iter().rev() {
                            if let Some(position) =
                                queue.iter().position(|task| *task == (index, alias))
                            {
                                let task = queue.remove(position).expect("pending alias");
                                queue.push_front(task);
                            }
                        }
                    }
                    publish(&job, index, &result, &job.matcher);
                });
            }
        });

        let mut state = job.state.lock().expect("resource search job mutex");
        state.status = if job.cancelled.load(Ordering::Relaxed) {
            JobStatus::Cancelled
        } else {
            JobStatus::Completed
        };
    });

    job_id
}

/// Read available answers, including sources whose later aliases are still running.
pub fn poll(job_id: u64) -> Option<JobSnapshot> {
    let job = jobs()
        .lock()
        .expect("resource search jobs mutex")
        .get(&job_id)
        .cloned()?;
    let state = job.state.lock().expect("resource search job mutex");
    let mut results = Vec::new();
    let mut source_revisions = BTreeMap::new();
    for (answer, revision) in state.answers.iter().zip(&state.revisions) {
        if answer.received == 0 {
            continue;
        }
        if let Some(result) = answer.snapshot() {
            source_revisions.insert(result.source_id.clone(), *revision);
            results.push(result);
        }
    }
    Some(JobSnapshot {
        schema: JOB_SCHEMA,
        job_id,
        queries: job.queries.clone(),
        status: state.status,
        total: job.total,
        completed: state.completed,
        cache_hits: state.cache_hits,
        elapsed_ms: job.started.elapsed().as_millis() as u64,
        source_revisions,
        results,
    })
}

/// Ask a running job to stop. Finished sources stay readable through [`poll`].
pub fn cancel(job_id: u64) -> bool {
    let job = jobs()
        .lock()
        .expect("resource search jobs mutex")
        .get(&job_id)
        .cloned();
    match job {
        Some(job) => {
            job.cancelled.store(true, Ordering::Relaxed);
            let mut state = job.state.lock().expect("resource search job mutex");
            if state.status == JobStatus::Running {
                state.status = JobStatus::Cancelled;
            }
            true
        }
        None => false,
    }
}

/// Forget one job and everything it collected.
///
/// A detail page closes by cancelling and releasing, so the two calls can
/// interleave. The workers hold their own `Arc` to the job, which means a job
/// removed from the map while still running would keep sweeping every alias with
/// no remaining handle to stop it. Releasing therefore stops a running job first.
pub fn release(job_id: u64) -> bool {
    let job = jobs()
        .lock()
        .expect("resource search jobs mutex")
        .remove(&job_id);
    match job {
        Some(job) => {
            job.cancelled.store(true, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// Number of jobs that have not reached a terminal state yet.
pub fn active_jobs() -> usize {
    let guard = jobs().lock().expect("resource search jobs mutex");
    guard
        .values()
        .filter(|job| {
            job.state
                .lock()
                .map(|state| state.status == JobStatus::Running)
                .unwrap_or(false)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_source_is_visible_while_the_only_worker_is_blocked() {
        use crate::resource_search::sources::{
            register_dynamic_source, DynamicSource, DynamicSourceDescriptor,
        };
        use crate::resource_search::types::{SourceKind, SourceProtocol, SourceState};
        use std::sync::{mpsc, Condvar};
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (entered, waiting) = mpsc::channel();
        let ids = vec![
            "test.cache-slow".to_string(),
            "test.cache-ready".to_string(),
        ];
        for id in &ids {
            let id = id.clone();
            let source_id = id.clone();
            let gate = Arc::clone(&gate);
            let entered = entered.clone();
            register_dynamic_source(DynamicSource {
                descriptor: DynamicSourceDescriptor {
                    id: id.clone(),
                    name: id.clone(),
                    home: format!("https://{id}.invalid"),
                    upstream_id: "test".into(),
                    color: "lime".into(),
                    tags: vec![],
                    magic: false,
                    kind: SourceKind::Remote,
                    protocol: if id.ends_with("slow") {
                        SourceProtocol::OpenListFs
                    } else {
                        SourceProtocol::JsonApi
                    },
                    state: SourceState::Enabled,
                    state_reason: None,
                    requires_config: false,
                },
                search: Arc::new(move |_, _| {
                    if source_id.ends_with("slow") {
                        let _ = entered.send(());
                        let (lock, changed) = &*gate;
                        let mut ready = lock.lock().unwrap();
                        while !*ready {
                            ready = changed.wait(ready).unwrap();
                        }
                    }
                    let mut result = SourceSearchResult::ok(
                        crate::resource_search::sources::html_regex::GALGAMEX,
                        vec![],
                        1,
                    );
                    result.source_id = source_id.clone();
                    result
                }),
            })
            .unwrap();
        }
        let mut answer = SourceSearchResult::ok(
            crate::resource_search::sources::html_regex::GALGAMEX,
            vec![SearchItem::new(
                "cached-game",
                "https://cache-ready.invalid/game",
            )],
            1,
        );
        answer.source_id = ids[1].clone();
        store(62020, &ids[1], "cached-game", &answer);
        let job = start(
            &["cached-game".into()],
            Some(&ids),
            None,
            SearchConfig {
                session_generation: 62020,
                ..SearchConfig::default()
            },
            1,
        );
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let snapshot = poll(job).unwrap();
        {
            let (lock, changed) = &*gate;
            *lock.lock().unwrap() = true;
            changed.notify_all();
        }
        cancel(job);
        release(job);
        for id in &ids {
            crate::resource_search::sources::dynamic::unregister(id);
        }
        assert_eq!(
            snapshot.cache_hits, 1,
            "cached answers must bypass the network worker queue"
        );
        assert!(snapshot
            .results
            .iter()
            .any(|result| result.source_id == ids[1] && result.count == 1));
    }

    #[test]
    fn configurable_parallel_runs_more_than_eight_sources_when_requested() {
        use crate::resource_search::sources::{
            register_dynamic_source, DynamicSource, DynamicSourceDescriptor,
        };
        use crate::resource_search::types::{SourceKind, SourceProtocol, SourceState};
        use std::sync::{mpsc, Condvar};
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (started, waiting) = mpsc::channel();
        let ids = (0..12)
            .map(|i| format!("test.parallel-{i}"))
            .collect::<Vec<_>>();
        for id in &ids {
            let gate = Arc::clone(&gate);
            let started = started.clone();
            let source_id = id.clone();
            register_dynamic_source(DynamicSource {
                descriptor: DynamicSourceDescriptor {
                    id: id.clone(),
                    name: id.clone(),
                    home: format!("https://{id}.invalid"),
                    upstream_id: "test".into(),
                    color: "lime".into(),
                    tags: vec![],
                    magic: false,
                    kind: SourceKind::Remote,
                    protocol: SourceProtocol::JsonApi,
                    state: SourceState::Enabled,
                    state_reason: None,
                    requires_config: false,
                },
                search: Arc::new(move |_, _| {
                    let _ = started.send(());
                    let (lock, changed) = &*gate;
                    let mut released = lock.lock().unwrap();
                    while !*released {
                        released = changed.wait(released).unwrap();
                    }
                    let mut result = SourceSearchResult::ok(
                        crate::resource_search::sources::html_regex::GALGAMEX,
                        vec![],
                        1,
                    );
                    result.source_id = source_id.clone();
                    result
                }),
            })
            .unwrap();
        }
        let job = start(
            &["parallel-test".into()],
            Some(&ids),
            None,
            SearchConfig::default(),
            12,
        );
        let mut active = 0;
        while active < 12 && waiting.recv_timeout(Duration::from_secs(1)).is_ok() {
            active += 1;
        }
        {
            let (lock, changed) = &*gate;
            *lock.lock().unwrap() = true;
            changed.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while poll(job).unwrap().status == JobStatus::Running {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        release(job);
        for id in &ids {
            crate::resource_search::sources::dynamic::unregister(id);
        }
        assert_eq!(
            active, 12,
            "requested concurrency must not be capped at the former default of eight"
        );
    }

    #[test]
    fn punctuation_alias_hit_precedes_a_later_slow_source() {
        use crate::resource_search::sources::{
            register_dynamic_source, DynamicSource, DynamicSourceDescriptor,
        };
        use crate::resource_search::types::{SourceKind, SourceProtocol, SourceState};
        use std::sync::{mpsc, Condvar};
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (started, waiting) = mpsc::channel();
        for (id, slow) in [
            ("test.punctuation-fast", false),
            ("test.punctuation-slow", true),
        ] {
            let gate = Arc::clone(&gate);
            let started = started.clone();
            register_dynamic_source(DynamicSource {
                descriptor: DynamicSourceDescriptor {
                    id: id.into(),
                    name: id.into(),
                    home: format!("https://{id}.invalid"),
                    upstream_id: "test".into(),
                    color: "lime".into(),
                    tags: vec![],
                    magic: false,
                    kind: SourceKind::Remote,
                    protocol: SourceProtocol::JsonApi,
                    state: SourceState::Enabled,
                    state_reason: None,
                    requires_config: false,
                },
                search: Arc::new(move |query, _| {
                    if slow && query == "千恋万花" {
                        let _ = started.send(());
                        let (lock, changed) = &*gate;
                        let mut released = lock.lock().unwrap();
                        while !*released {
                            released = changed.wait(released).unwrap();
                        }
                    }
                    let mut result = SourceSearchResult::ok(
                        crate::resource_search::sources::html_regex::GALGAMEX,
                        if !slow && query == "千恋＊万花" {
                            vec![SearchItem::new(
                                "千恋＊万花.7z",
                                "https://punctuation.invalid/game.7z",
                            )]
                        } else {
                            vec![]
                        },
                        1,
                    );
                    result.source_id = id.into();
                    result
                }),
            })
            .unwrap();
        }
        let ids = vec![
            "test.punctuation-fast".into(),
            "test.punctuation-slow".into(),
        ];
        let job = start(
            &["千恋万花".into(), "千恋＊万花".into()],
            Some(&ids),
            None,
            SearchConfig::default(),
            1,
        );
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let snapshot = poll(job).unwrap();
        {
            let (lock, changed) = &*gate;
            *lock.lock().unwrap() = true;
            changed.notify_all();
        }
        cancel(job);
        release(job);
        for id in &ids {
            crate::resource_search::sources::dynamic::unregister(id);
        }
        assert_eq!(
            snapshot
                .results
                .iter()
                .find(|result| result.source_id == ids[0])
                .unwrap()
                .count,
            1,
            "equivalent punctuation aliases must not wait behind unrelated slow sources"
        );
    }

    #[test]
    fn primary_hits_are_visible_before_slow_alias_and_other_sources_are_not_starved() {
        use crate::resource_search::sources::{
            register_dynamic_source, DynamicSource, DynamicSourceDescriptor,
        };
        use crate::resource_search::types::{SourceKind, SourceProtocol, SourceState};
        use std::sync::{mpsc, Condvar};
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (started, waiting) = mpsc::channel();
        let descriptor = crate::resource_search::sources::html_regex::GALGAMEX;
        for (id, host, slow) in [
            ("test.progress-source-a", "https://progress-a.invalid", true),
            (
                "test.progress-source-b",
                "https://progress-b.invalid",
                false,
            ),
        ] {
            let gate = Arc::clone(&gate);
            let started = started.clone();
            register_dynamic_source(DynamicSource {
                descriptor: DynamicSourceDescriptor {
                    id: id.into(),
                    name: id.into(),
                    home: host.into(),
                    upstream_id: "test".into(),
                    color: "lime".into(),
                    tags: vec![],
                    magic: false,
                    kind: SourceKind::Remote,
                    protocol: SourceProtocol::JsonApi,
                    state: SourceState::Enabled,
                    state_reason: None,
                    requires_config: false,
                },
                search: Arc::new(move |query, _| {
                    if query == "Senren Banka" && slow {
                        let _ = started.send(());
                        let (lock, changed) = &*gate;
                        let mut released = lock.lock().unwrap();
                        while !*released {
                            released = changed.wait(released).unwrap();
                        }
                    }
                    let mut result = SourceSearchResult::ok(
                        descriptor,
                        if query == "千恋万花" {
                            vec![SearchItem::new("千恋＊万花.7z", format!("{host}/game.7z"))]
                        } else {
                            vec![]
                        },
                        1,
                    );
                    result.source_id = id.into();
                    result
                }),
            })
            .unwrap();
        }
        let ids = vec![
            "test.progress-source-a".into(),
            "test.progress-source-b".into(),
        ];
        let job = start(
            &["千恋万花".into(), "Senren Banka".into()],
            Some(&ids),
            None,
            SearchConfig::default(),
            1,
        );
        waiting
            .recv_timeout(Duration::from_secs(3))
            .expect("slow alias began");
        let partial = poll(job).unwrap();
        {
            let (lock, changed) = &*gate;
            *lock.lock().unwrap() = true;
            changed.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let final_snapshot = loop {
            let snapshot = poll(job).unwrap();
            if snapshot.status == JobStatus::Completed {
                break snapshot;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        release(job);
        for id in &ids {
            crate::resource_search::sources::dynamic::unregister(id);
        }
        assert_eq!(
            partial.results.len(),
            2,
            "other source primary hit must precede slow alias"
        );
        assert_eq!(
            partial.completed, 0,
            "unfinished aliases are not completed sources"
        );
        assert!(partial.results.iter().all(|source| source.count == 1));
        assert_eq!(final_snapshot.completed, 2);
        assert!(final_snapshot
            .results
            .iter()
            .all(|source| source.count == 1));
    }

    #[test]
    fn incomplete_directory_hits_are_not_cached_as_a_complete_answer() {
        let source = crate::resource_search::sources::openlist_fs::MAO_MAO_WANGPAN;
        let mut result = SourceSearchResult::ok(
            source,
            vec![SearchItem::new("CLANNAD", "https://catcat.cloud/CLANNAD")],
            45_000,
        );
        result.error = Some("index incomplete".into());
        result.error_code = Some("index_incomplete");
        store(777, source.id, "incomplete-test", &result);
        assert!(cached(777, source.id, "incomplete-test").is_none());
    }

    #[test]
    fn alias_merge_keeps_named_games_and_drops_full_text_only_hits() {
        let descriptor = crate::resource_search::sources::html_regex::GALGAMEX;
        let result = SourceSearchResult::ok(
            descriptor,
            vec![
                SearchItem::new(
                    "极客侦探：恒悬迷踪",
                    "https://www.galgamex.net/game/txa5zuwb",
                ),
                SearchItem::new(
                    "亚托莉 -我挚爱的时光-",
                    "https://www.galgamex.net/game/8c597813",
                ),
            ],
            10,
        );
        let matcher = TitleMatcher::new(["ATRI", "亚托莉 -我挚爱的时光-"]);
        let mut accumulator = SourceAccumulator::default();
        accumulator.push_filtered(filter_source_result(&result, &matcher));
        let merged = accumulator.snapshot().unwrap();
        assert_eq!(merged.count, 1);
        assert_eq!(
            merged.items[0].url,
            "https://www.galgamex.net/game/8c597813"
        );
    }

    #[test]
    fn incremental_alias_accumulator_preserves_publication_metadata() {
        let descriptor = crate::resource_search::sources::html_regex::GALGAMEX;
        let queries = ["千恋万花", "千恋＊万花", "Senren Banka"];
        let matcher = TitleMatcher::new(queries);
        let mut accumulator = SourceAccumulator::default();

        let mut first = SourceSearchResult::ok(
            descriptor,
            vec![SearchItem::new("千恋＊万花.7z", "https://source.test/same")],
            11,
        );
        first.source_id = "first-metadata".into();
        accumulator.push_filtered(filter_source_result(&first, &matcher));
        assert_eq!(accumulator.snapshot().unwrap().count, 1);

        let mut second = SourceSearchResult::ok(
            descriptor,
            vec![
                SearchItem::new("千恋万花 second title", "https://source.test/same"),
                SearchItem::new("Senren Banka.7z", "https://source.test/second"),
            ],
            7,
        );
        second.source_id = "last-metadata".into();
        second.error_code = Some("index_incomplete");
        second.error = Some("remaining directories are not indexed".into());
        accumulator.push_filtered(filter_source_result(&second, &matcher));

        let merged = accumulator.snapshot().unwrap();
        assert_eq!(merged.count, 2);
        assert_eq!(merged.elapsed_ms, 18);
        assert_eq!(merged.source_id, "last-metadata");
        assert_eq!(merged.outcome, SourceOutcome::Ok);
        assert_eq!(merged.error_code, Some("index_incomplete"));
        assert_eq!(
            merged.error.as_deref(),
            Some("remaining directories are not indexed")
        );
        assert_eq!(
            merged
                .items
                .iter()
                .find(|item| item.url == "https://source.test/same")
                .unwrap()
                .name,
            "千恋＊万花.7z"
        );
    }

    #[test]
    fn incremental_alias_accumulator_keeps_error_priority_in_either_order() {
        let descriptor = crate::resource_search::sources::html_regex::GALGAMEX;
        let matcher = TitleMatcher::new(["千恋万花"]);
        for reverse in [false, true] {
            let mut error = SourceSearchResult::ok(descriptor, vec![], 3);
            error.source_id = "error-metadata".into();
            error.outcome = SourceOutcome::Error;
            error.error_code = Some("network");
            error.error = Some("temporary failure".into());
            let mut empty = SourceSearchResult::ok(descriptor, vec![], 4);
            empty.source_id = "empty-metadata".into();

            let mut accumulator = SourceAccumulator::default();
            let results = if reverse {
                [empty, error]
            } else {
                [error, empty]
            };
            for result in results {
                accumulator.push_filtered(filter_source_result(&result, &matcher));
            }

            let merged = accumulator.snapshot().unwrap();
            assert_eq!(merged.outcome, SourceOutcome::Error);
            assert_eq!(merged.source_id, "error-metadata");
            assert_eq!(merged.error_code, Some("network"));
            assert_eq!(merged.error.as_deref(), Some("temporary failure"));
            assert_eq!(merged.elapsed_ms, 7);
            assert!(merged.items.is_empty());
        }
    }

    #[test]
    fn jobs_without_network_still_complete_with_skipped_sources() {
        let mut config = SearchConfig {
            session_generation: 62021,
            ..SearchConfig::default()
        };
        let directory = std::env::temp_dir().join("gamelaucher-jobs-test");
        std::fs::create_dir_all(&directory).expect("temp dir");
        config.local_index_dirs.push(directory);

        let requested = vec!["searchgal.acg-yingyingguai".to_string()];
        let job_id = start(
            &["jobs-without-network".to_string()],
            Some(&requested),
            None,
            config,
            2,
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let snapshot = poll(job_id).expect("job exists");
            if snapshot.status != JobStatus::Running {
                assert_eq!(snapshot.total, 1);
                assert_eq!(snapshot.completed, 1);
                break;
            }
            assert!(Instant::now() < deadline, "job did not finish in time");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(release(job_id));
        assert!(poll(job_id).is_none());
    }
}
