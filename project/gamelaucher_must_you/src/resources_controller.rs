//! Presentation state for the merged resource catalogue.
//!
//! Provider calls run on native worker threads. A response is applied only for
//! the generation, query and mode that issued it, matching the Flutter page's
//! safeguards against a slow older keyword replacing a newer view.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use serde_json::Value;

use crate::resource_catalog_service::{
    CatalogFailure, CatalogPage, CatalogRecord, CatalogService, Pending, ResourceCatalogAggregate,
    ResourceCatalogSourcePage, ResourceProvider, ResourceSourceCatalog, merge_records,
};

const DEBOUNCE: Duration = Duration::from_millis(320);

struct MergedPending {
    generation: u64,
    query: String,
    guide_works: bool,
    reset: bool,
    pending: Pending<ResourceCatalogAggregate>,
}

struct GuideWorksPending {
    generation: u64,
    query: String,
    reset: bool,
    pending: Pending<CatalogPage>,
}

struct RetryPending {
    generation: u64,
    query: String,
    tag_id: Option<String>,
    provider_ids: Vec<String>,
    pending: Pending<ResourceCatalogAggregate>,
}

pub struct ResourcesController {
    service: CatalogService,
    started: bool,
    providers: Vec<ResourceProvider>,
    sources: Option<Value>,
    records: Vec<CatalogRecord>,
    source_pages: Vec<ResourceCatalogSourcePage>,
    retrying_sources: HashSet<String>,
    loading: bool,
    loading_more: bool,
    error: Option<String>,
    query: String,
    guide_mode: bool,
    guide_cursor: Option<String>,
    tag_id: Option<String>,
    tag_label: Option<String>,
    list_generation: u64,
    pending_providers: Option<Pending<Vec<ResourceProvider>>>,
    pending_sources: Option<Pending<Value>>,
    pending_merged: Option<MergedPending>,
    pending_guides: Option<GuideWorksPending>,
    pending_retry: Option<RetryPending>,
    debounce: Option<Duration>,
    debounce_clock_started: bool,
}

impl Default for ResourcesController {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourcesController {
    pub fn new() -> Self {
        Self::with_service(CatalogService::new())
    }

    pub fn with_service(service: CatalogService) -> Self {
        Self {
            service,
            started: false,
            providers: Vec::new(),
            sources: None,
            records: Vec::new(),
            source_pages: Vec::new(),
            retrying_sources: HashSet::new(),
            loading: true,
            loading_more: false,
            error: None,
            query: String::new(),
            guide_mode: false,
            guide_cursor: None,
            tag_id: None,
            tag_label: None,
            list_generation: 0,
            pending_providers: None,
            pending_sources: None,
            pending_merged: None,
            pending_guides: None,
            pending_retry: None,
            debounce: None,
            debounce_clock_started: false,
        }
    }

    pub fn activate(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.bootstrap();
    }

    pub fn service(&self) -> CatalogService {
        self.service.clone()
    }

    fn bootstrap(&mut self) {
        self.loading = true;
        self.error = None;
        self.pending_providers = Some(self.service.providers());
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn guide_mode(&self) -> bool {
        self.guide_mode
    }

    pub fn tag_label(&self) -> Option<&str> {
        self.tag_label.as_deref()
    }

    pub fn records(&self) -> &[CatalogRecord] {
        &self.records
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    pub fn loading_more(&self) -> bool {
        self.loading_more
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn sources(&self) -> &[ResourceCatalogSourcePage] {
        &self.source_pages
    }

    pub fn source_catalog(&self) -> Option<ResourceSourceCatalog> {
        self.sources
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }

    pub fn is_retrying(&self, provider_id: &str) -> bool {
        self.retrying_sources.contains(provider_id)
    }

    pub fn is_retrying_any(&self) -> bool {
        !self.retrying_sources.is_empty()
    }

    pub fn has_more(&self) -> bool {
        self.source_pages.iter().any(|source| source.has_more)
    }

    pub fn is_busy(&self) -> bool {
        self.pending_providers.is_some()
            || self.pending_sources.is_some()
            || self.pending_merged.is_some()
            || self.pending_guides.is_some()
            || self.pending_retry.is_some()
            || self.debounce.is_some()
            || self.loading_more
            || self.retrying_sources.iter().next().is_some()
    }

    pub fn on_query_changed(&mut self, value: String) {
        self.query = value;
        self.tag_id = None;
        self.tag_label = None;
        self.debounce = Some(DEBOUNCE);
        self.debounce_clock_started = false;
    }

    pub fn submit(&mut self) {
        self.debounce = None;
        self.reload();
    }

    pub fn reload(&mut self) {
        self.debounce = None;
        if self.providers.is_empty() {
            self.bootstrap();
        } else {
            self.begin_page(true);
        }
    }

    pub fn clear_query(&mut self) {
        self.debounce = None;
        self.query.clear();
        self.begin_page(true);
    }

    pub fn select_mode(&mut self, index: usize) {
        let guide_mode = index == 1;
        if self.guide_mode == guide_mode {
            return;
        }
        self.debounce = None;
        self.guide_mode = guide_mode;
        self.records.clear();
        self.source_pages.clear();
        self.tag_id = None;
        self.tag_label = None;
        self.begin_page(true);
    }

    pub fn select_tag(&mut self, label: String, id: String) {
        self.debounce = None;
        self.guide_mode = false;
        self.query.clear();
        self.records.clear();
        self.source_pages.clear();
        self.tag_id = Some(id);
        self.tag_label = Some(label);
        self.begin_page(true);
    }

    pub fn clear_tag(&mut self) {
        self.tag_id = None;
        self.tag_label = None;
        self.records.clear();
        self.source_pages.clear();
        self.begin_page(true);
    }

    pub fn load_more(&mut self) {
        self.begin_page(false);
    }

    pub fn retry_failed(&mut self) {
        let ids: Vec<String> = self
            .source_pages
            .iter()
            .filter(|source| source.failure.is_some())
            .map(|source| source.provider.id.clone())
            .collect();
        self.retry_sources(&ids);
    }

    pub fn retry_source(&mut self, provider_id: &str) {
        self.retry_sources(&[provider_id.to_string()]);
    }

    fn requested_providers(&self) -> Vec<ResourceProvider> {
        if self.guide_mode || self.tag_id.is_some() {
            return self
                .providers
                .iter()
                .filter(|provider| provider.id == "nextmoe")
                .cloned()
                .collect();
        }
        self.providers.clone()
    }

    fn begin_page(&mut self, reset: bool) {
        let query = self.query.clone();
        let guide_works = self.guide_mode && query.is_empty();
        let requested = self.requested_providers();
        let targets: Vec<ResourceProvider> = if reset {
            requested
        } else {
            requested
                .into_iter()
                .filter(|provider| {
                    self.source_pages
                        .iter()
                        .any(|source| source.provider.id == provider.id && source.has_more)
                })
                .collect()
        };
        if !guide_works && targets.is_empty() {
            if !reset {
                self.loading_more = false;
                return;
            }
            self.loading = false;
            self.records.clear();
            self.source_pages.clear();
            return;
        }
        let generation = if reset {
            self.list_generation = self.list_generation.wrapping_add(1);
            self.list_generation
        } else {
            self.list_generation
        };
        let mut pages = HashMap::new();
        for provider in &targets {
            let page = if reset {
                1
            } else {
                self.source_pages
                    .iter()
                    .find(|source| source.provider.id == provider.id)
                    .map_or(1, |source| source.page.saturating_add(1))
            };
            pages.insert(provider.id.clone(), page);
        }
        if reset {
            self.loading = true;
            self.error = None;
        } else {
            self.loading_more = true;
        }
        self.pending_merged = None;
        self.pending_guides = None;
        if guide_works {
            let cursor = if reset {
                None
            } else {
                self.guide_cursor.clone()
            };
            self.pending_guides = Some(GuideWorksPending {
                generation,
                query,
                reset,
                pending: self.service.guide_works(cursor.as_deref()),
            });
        } else {
            self.pending_merged = Some(MergedPending {
                generation,
                query: query.clone(),
                guide_works,
                reset,
                pending: self
                    .service
                    .list_merged(targets, query, pages, self.tag_id.clone()),
            });
        }
    }

    fn retry_sources(&mut self, provider_ids: &[String]) {
        if provider_ids.is_empty() || !self.retrying_sources.is_empty() {
            return;
        }
        let sources: Vec<ResourceCatalogSourcePage> = self
            .source_pages
            .iter()
            .filter(|source| source.failure.is_some() && provider_ids.contains(&source.provider.id))
            .cloned()
            .collect();
        if sources.is_empty() {
            return;
        }
        let mut ids = Vec::new();
        let mut pages = HashMap::new();
        for source in &sources {
            ids.push(source.provider.id.clone());
            pages.insert(source.provider.id.clone(), source.page);
            self.retrying_sources.insert(source.provider.id.clone());
        }
        let providers: Vec<ResourceProvider> =
            sources.into_iter().map(|source| source.provider).collect();
        let pending =
            self.service
                .list_merged(providers, self.query.clone(), pages, self.tag_id.clone());
        self.pending_retry = Some(RetryPending {
            generation: self.list_generation,
            query: self.query.clone(),
            tag_id: self.tag_id.clone(),
            provider_ids: ids,
            pending,
        });
    }

    /// Advance debounce time and collect finished native requests.
    pub fn poll(&mut self, wall_elapsed: Duration) -> bool {
        let mut changed = false;
        if let Some(remaining) = &mut self.debounce {
            if !self.debounce_clock_started {
                // The first frame was triggered by the edit itself. Its wall
                // delta reaches back to an idle period before the edit.
                self.debounce_clock_started = true;
            } else {
                *remaining = remaining.saturating_sub(wall_elapsed);
                if remaining.is_zero() {
                    self.debounce = None;
                    self.debounce_clock_started = false;
                    self.begin_page(true);
                    changed = true;
                }
            }
        }
        if let Some(mut pending) = self.pending_providers.take() {
            if let Some(result) = pending.try_take() {
                match result {
                    Ok(providers) => {
                        self.providers = providers;
                        self.pending_sources = Some(self.service.search_sources());
                    }
                    Err(failure) => {
                        self.loading = false;
                        self.error = Some(format!("读取资源库失败：{}", failure.message));
                    }
                }
                changed = true;
            } else {
                self.pending_providers = Some(pending);
            }
        }
        if let Some(mut pending) = self.pending_sources.take() {
            if let Some(result) = pending.try_take() {
                if let Ok(sources) = result {
                    self.sources = Some(sources);
                }
                self.begin_page(true);
                changed = true;
            } else {
                self.pending_sources = Some(pending);
            }
        }
        if let Some(mut pending) = self.pending_merged.take() {
            if let Some(result) = pending.pending.try_take() {
                changed |= self.finish_merged(
                    pending.generation,
                    &pending.query,
                    pending.guide_works,
                    pending.reset,
                    result,
                );
            } else {
                self.pending_merged = Some(pending);
            }
        }
        if let Some(mut pending) = self.pending_guides.take() {
            if let Some(result) = pending.pending.try_take() {
                changed |=
                    self.finish_guides(pending.generation, &pending.query, pending.reset, result);
            } else {
                self.pending_guides = Some(pending);
            }
        }
        if let Some(mut pending) = self.pending_retry.take() {
            if let Some(result) = pending.pending.try_take() {
                changed |= self.finish_retry(
                    pending.generation,
                    &pending.query,
                    pending.tag_id.as_deref(),
                    &pending.provider_ids,
                    result,
                );
            } else {
                self.pending_retry = Some(pending);
            }
        }
        changed
    }

    fn finish_merged(
        &mut self,
        generation: u64,
        query: &str,
        guide_works: bool,
        reset: bool,
        result: Result<ResourceCatalogAggregate, CatalogFailure>,
    ) -> bool {
        if generation != self.list_generation
            || query != self.query
            || guide_works != (self.guide_mode && self.query.is_empty())
        {
            return false;
        }
        match result {
            Ok(aggregate) => {
                let all_failed = aggregate.all_failed();
                self.records = if reset {
                    aggregate.records.clone()
                } else {
                    merge_records(&self.records, aggregate.records.clone())
                };
                if reset {
                    self.source_pages.clear();
                }
                for source in aggregate.sources {
                    if let Some(existing) = self
                        .source_pages
                        .iter_mut()
                        .find(|entry| entry.provider.id == source.provider.id)
                    {
                        *existing = source;
                    } else {
                        self.source_pages.push(source);
                    }
                }
                self.loading = false;
                self.loading_more = false;
                self.error = if reset && all_failed && self.records.is_empty() {
                    Some(self.failure_summary())
                } else {
                    None
                };
            }
            Err(failure) => {
                self.loading = false;
                self.loading_more = false;
                self.error = Some(format!("读取资源库失败：{}", failure.message));
                if reset {
                    self.records.clear();
                    self.source_pages.clear();
                    if guide_works {
                        self.guide_cursor = None;
                    }
                }
            }
        }
        true
    }

    fn finish_guides(
        &mut self,
        generation: u64,
        query: &str,
        reset: bool,
        result: Result<CatalogPage, CatalogFailure>,
    ) -> bool {
        if generation != self.list_generation
            || query != self.query
            || !(self.guide_mode && self.query.is_empty())
        {
            return false;
        }
        match result {
            Ok(page) => {
                let mut seen: HashSet<String> = self
                    .records
                    .iter()
                    .map(|record| format!("{}-{}", record.provider, record.id))
                    .collect();
                if reset {
                    self.records.clear();
                    seen.clear();
                }
                for record in page.items {
                    if seen.insert(format!("{}-{}", record.provider, record.id)) {
                        self.records.push(record);
                    }
                }
                self.guide_cursor = page.next_cursor;
                if reset {
                    self.source_pages.clear();
                }
                self.loading = false;
                self.loading_more = false;
            }
            Err(failure) => {
                self.loading = false;
                self.loading_more = false;
                self.error = Some(format!("读取攻略库失败：{}", failure.message));
                if reset {
                    self.records.clear();
                    self.source_pages.clear();
                    self.guide_cursor = None;
                }
            }
        }
        true
    }

    fn finish_retry(
        &mut self,
        generation: u64,
        query: &str,
        tag_id: Option<&str>,
        provider_ids: &[String],
        result: Result<ResourceCatalogAggregate, CatalogFailure>,
    ) -> bool {
        let mut changed = false;
        for provider_id in provider_ids {
            changed |= self.retrying_sources.remove(provider_id);
        }
        if generation != self.list_generation
            || query != self.query
            || tag_id != self.tag_id.as_deref()
        {
            return changed;
        }
        match result {
            Ok(aggregate) => {
                self.records = merge_records(&self.records, aggregate.records);
                for source in aggregate.sources {
                    if let Some(existing) = self
                        .source_pages
                        .iter_mut()
                        .find(|entry| entry.provider.id == source.provider.id)
                    {
                        *existing = source;
                    } else {
                        self.source_pages.push(source);
                    }
                }
                self.error = None;
            }
            Err(failure) => {
                self.error = Some(format!("重试失败：{}", failure.message));
            }
        }
        true
    }

    fn failure_summary(&self) -> String {
        let failures =
            self.source_pages
                .iter()
                .filter_map(|source| {
                    source.failure.as_ref().map(|failure| {
                        format!("{} {}", source.provider.label, failure.message.trim())
                    })
                })
                .collect::<Vec<_>>()
                .join("；");
        format!("全部来源加载失败：{failures}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        sync::{Arc, Condvar, Mutex},
        thread,
    };

    fn providers_answer() -> Value {
        json!({"ok": true, "error": null, "result": {"providers": [
            {"id": "vndb", "label": "VNDB", "home": "https://vndb.org/"},
            {"id": "dlsite", "label": "DLsite", "home": "https://www.dlsite.com/"},
            {"id": "nextmoe", "label": "NextMoe", "home": "https://www.kungal.com/"}
        ]}})
    }

    fn page_answer(provider: &str, page: u32, query: &str, title: &str, has_more: bool) -> Value {
        json!({"ok": true, "error": null, "result": {
            "provider": provider, "query": query, "page": page, "limit": 30,
            "hasMore": has_more,
            "items": [{"id": format!("{provider}-{page}"), "provider": provider,
                       "title": title, "coverUrl": "", "sourceUrl": ""}]
        }})
    }

    fn settle(controller: &mut ResourcesController) {
        for _ in 0..2000 {
            controller.poll(Duration::ZERO);
            if !controller.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("resource workers did not settle");
    }

    #[test]
    fn bootstrap_merges_real_pages_and_only_loads_more_from_unfinished_providers() {
        let log = Arc::new(Mutex::new(Vec::<Value>::new()));
        let service = CatalogService::from_fn({
            let log = Arc::clone(&log);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                log.lock().expect("log").push(request.clone());
                let method = request["method"].as_str().unwrap_or_default();
                let args = &request["arguments"];
                match method {
                    "catalog.providers" => providers_answer().to_string(),
                    "search.sources" => {
                        json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                    }
                    "catalog.list" => {
                        let provider = args["provider"].as_str().unwrap_or_default();
                        let page = args["page"].as_u64().unwrap_or(1) as u32;
                        let more = provider == "vndb" && page == 1;
                        let title = if page == 2 {
                            "Page Two".into()
                        } else {
                            format!("Work {provider}")
                        };
                        page_answer(provider, page, "", &title, more).to_string()
                    }
                    other => panic!("unexpected method {other}"),
                }
            }
        });
        let mut controller = ResourcesController::with_service(service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.records().len(), 3, "{:?}", controller.error());
        assert!(controller.has_more());
        let first_lists = log
            .lock()
            .expect("log")
            .iter()
            .filter(|request| {
                request["method"] == "catalog.list" && request["arguments"]["page"] == 1
            })
            .count();
        assert_eq!(first_lists, 3);

        controller.load_more();
        settle(&mut controller);
        assert_eq!(controller.records().len(), 4);
        assert!(!controller.has_more());
        let second = log
            .lock()
            .expect("log")
            .iter()
            .filter(|request| {
                request["method"] == "catalog.list" && request["arguments"]["page"] == 2
            })
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0]["arguments"]["provider"], "vndb");
    }

    #[test]
    fn debounce_starts_at_320ms_and_a_new_keyword_discards_slow_old_results() {
        let log = Arc::new(Mutex::new(Vec::<Value>::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let service = CatalogService::from_fn({
            let log = Arc::clone(&log);
            let release = Arc::clone(&release);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                log.lock().expect("log").push(request.clone());
                let method = request["method"].as_str().unwrap_or_default();
                let args = &request["arguments"];
                match method {
                    "catalog.providers" => providers_answer().to_string(),
                    "search.sources" => {
                        json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                    }
                    "catalog.list" => {
                        let provider = args["provider"].as_str().unwrap_or_default();
                        let query = args["query"].as_str().unwrap_or_default();
                        if query == "old" {
                            let (lock, wake) = &*release;
                            let mut released = lock.lock().expect("gate");
                            while !*released {
                                released = wake.wait(released).expect("gate wait");
                            }
                        }
                        let title = if query == "new" {
                            format!("New {provider}")
                        } else {
                            format!("Empty {provider}")
                        };
                        page_answer(provider, 1, query, &title, false).to_string()
                    }
                    other => panic!("unexpected method {other}"),
                }
            }
        });
        let mut controller = ResourcesController::with_service(service);
        controller.activate();
        settle(&mut controller);
        assert!(
            controller
                .records()
                .iter()
                .all(|record| record.title.starts_with("Empty "))
        );

        controller.on_query_changed("old".into());
        controller.poll(Duration::from_secs(30));
        controller.poll(Duration::from_millis(319));
        let old_requests = || {
            log.lock()
                .expect("log")
                .iter()
                .filter(|request| {
                    request["method"] == "catalog.list" && request["arguments"]["query"] == "old"
                })
                .count()
        };
        assert_eq!(old_requests(), 0, "320ms has not elapsed yet");
        controller.poll(Duration::from_millis(1));
        for _ in 0..2000 {
            if old_requests() > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(old_requests() > 0);

        controller.on_query_changed("new".into());
        controller.poll(Duration::from_secs(30));
        controller.poll(DEBOUNCE);
        for _ in 0..2000 {
            controller.poll(Duration::ZERO);
            if controller
                .records()
                .iter()
                .all(|record| record.title.starts_with("New "))
                && !controller.records().is_empty()
            {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let titles_before = controller
            .records()
            .iter()
            .map(|record| record.title.clone())
            .collect::<Vec<_>>();
        assert_eq!(titles_before.len(), 3);
        assert!(titles_before.iter().all(|title| title.starts_with("New ")));

        let (lock, wake) = &*release;
        *lock.lock().expect("gate") = true;
        wake.notify_all();
        thread::sleep(Duration::from_millis(5));
        controller.poll(Duration::ZERO);
        assert!(
            controller
                .records()
                .iter()
                .all(|record| record.title.starts_with("New "))
        );
        let new_requests = log
            .lock()
            .expect("log")
            .iter()
            .filter(|request| {
                request["method"] == "catalog.list" && request["arguments"]["query"] == "new"
            })
            .count();
        assert_eq!(
            new_requests, 3,
            "only the three current providers are queried"
        );
    }

    #[test]
    fn guide_mode_uses_walkthrough_cursor_and_search_stays_on_nextmoe() {
        let log = Arc::new(Mutex::new(Vec::<Value>::new()));
        let service = CatalogService::from_fn({
            let log = Arc::clone(&log);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                log.lock().expect("log").push(request.clone());
                let method = request["method"].as_str().unwrap_or_default();
                let args = &request["arguments"];
                match method {
                    "catalog.providers" => providers_answer().to_string(),
                    "search.sources" => {
                        json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                    }
                    "catalog.list" => page_answer(
                        "nextmoe",
                        1,
                        args["query"].as_str().unwrap_or(""),
                        "Searched work",
                        false,
                    )
                    .to_string(),
                    "catalog.guideWorks" => {
                        let more = args.get("cursor").is_none();
                        json!({"ok": true, "error": null, "result": {
                            "provider": "nextmoe", "page": 1, "hasMore": more,
                            "nextCursor": if more { Some("cursor-2") } else { None },
                            "items": [{"id": if more { "g1" } else { "g2" }, "provider": "nextmoe",
                                       "title": if more { "Guided One" } else { "Guided Two" },
                                       "coverUrl": "", "sourceUrl": ""}]
                        }})
                        .to_string()
                    }
                    other => panic!("unexpected method {other}"),
                }
            }
        });
        let mut controller = ResourcesController::with_service(service);
        controller.activate();
        settle(&mut controller);
        controller.select_mode(1);
        settle(&mut controller);
        assert_eq!(controller.records().len(), 1);
        assert_eq!(controller.records()[0].title, "Guided One");
        controller.load_more();
        settle(&mut controller);
        assert_eq!(controller.records().len(), 2);
        assert_eq!(controller.records()[1].title, "Guided Two");
        let guide_calls = log
            .lock()
            .expect("log")
            .iter()
            .filter(|request| request["method"] == "catalog.guideWorks")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(guide_calls.len(), 2);
        assert!(guide_calls[0]["arguments"].get("cursor").is_none());
        assert_eq!(guide_calls[1]["arguments"]["cursor"], "cursor-2");

        controller.on_query_changed("foo".into());
        controller.poll(Duration::from_secs(30));
        controller.poll(DEBOUNCE);
        settle(&mut controller);
        assert_eq!(controller.records()[0].title, "Searched work");
        let searched = log
            .lock()
            .expect("log")
            .iter()
            .find(|request| {
                request["method"] == "catalog.list" && request["arguments"]["query"] == "foo"
            })
            .cloned()
            .expect("guide search request");
        assert_eq!(searched["arguments"]["provider"], "nextmoe");
    }

    #[test]
    fn retry_replaces_only_the_failed_source_and_clears_the_failure() {
        let attempts = Arc::new(Mutex::new(HashMap::<String, u32>::new()));
        let service = CatalogService::from_fn({
            let attempts = Arc::clone(&attempts);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                let method = request["method"].as_str().unwrap_or_default();
                let args = &request["arguments"];
                match method {
                    "catalog.providers" => providers_answer().to_string(),
                    "search.sources" => {
                        json!({"ok": true, "error": null, "result": {"sources": []}}).to_string()
                    }
                    "catalog.list" => {
                        let provider = args["provider"].as_str().unwrap_or_default();
                        let attempt = {
                            let mut counts = attempts.lock().expect("attempts");
                            let attempt = counts.entry(provider.into()).or_default();
                            *attempt += 1;
                            *attempt
                        };
                        if provider == "dlsite" && attempt == 1 {
                            json!({"ok": false, "result": null, "error": {"code": "upstream_status", "message": "限流"}}).to_string()
                        } else {
                            page_answer(provider, 1, "", &format!("Work {provider}"), false)
                                .to_string()
                        }
                    }
                    other => panic!("unexpected method {other}"),
                }
            }
        });
        let mut controller = ResourcesController::with_service(service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.records().len(), 2);
        assert!(controller.error().is_none());
        assert!(
            controller
                .sources()
                .iter()
                .any(|source| source.provider.id == "dlsite" && source.failure.is_some())
        );

        controller.retry_source("dlsite");
        settle(&mut controller);
        assert_eq!(controller.records().len(), 3);
        assert!(
            controller
                .sources()
                .iter()
                .all(|source| source.failure.is_none())
        );
        assert!(!controller.is_retrying("dlsite"));
    }

    #[test]
    fn all_failed_initial_load_exposes_the_source_summary() {
        let service = CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.providers" => providers_answer().to_string(),
                "search.sources" => json!({"ok": true, "error": null, "result": {"sources": []}}).to_string(),
                "catalog.list" => json!({"ok": false, "result": null, "error": {"code": "transport_network", "message": "离线"}}).to_string(),
                other => panic!("unexpected method {other}"),
            }
        });
        let mut controller = ResourcesController::with_service(service);
        controller.activate();
        settle(&mut controller);
        assert!(controller.records().is_empty());
        let error = controller.error().expect("all failed error");
        assert!(
            error.starts_with("全部来源加载失败：VNDB 离线；DLsite 离线；NextMoe 离线"),
            "{error}"
        );
    }
}
