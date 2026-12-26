//! State for one independent catalogue detail route.

use crate::{
    resource_catalog_service::{
        CatalogFailure, CatalogRecord, CatalogService, Pending, ResourceCharacter,
        ResourceSourceCatalog, merge_records,
    },
    resource_detail_search::DetailSearchState,
    resource_guides::ResourceGuidesController,
};

struct SourceDetailPending {
    label: String,
    pending: Pending<CatalogRecord>,
}

pub enum CharactersState {
    NotRequested,
    Loading(Pending<Vec<ResourceCharacter>>),
    Ready(Vec<ResourceCharacter>),
    Failed,
}

pub struct ResourceDetailController {
    service: CatalogService,
    record: CatalogRecord,
    started: bool,
    detail_loading: bool,
    detail_error: Option<String>,
    detail_failures: Vec<String>,
    pending_details: Vec<SourceDetailPending>,
    loaded_details: Vec<CatalogRecord>,
    pub show_all_tags: bool,
    pub description_open: bool,
    guides: Option<ResourceGuidesController>,
    pub guides_open: bool,
    characters: CharactersState,
    pub characters_open: bool,
    show_guides_first: bool,
    search: DetailSearchState,
}

impl ResourceDetailController {
    pub fn new(record: CatalogRecord, show_guides_first: bool, service: CatalogService) -> Self {
        Self::new_with_context(record, show_guides_first, String::new(), service, None)
    }

    pub fn new_with_context(
        record: CatalogRecord,
        show_guides_first: bool,
        initial_query: String,
        service: CatalogService,
        sources: Option<ResourceSourceCatalog>,
    ) -> Self {
        let names = record.names().map(str::to_string).collect();
        let search = DetailSearchState::new(service.clone(), sources, names, initial_query);
        Self {
            service,
            record,
            started: false,
            detail_loading: true,
            detail_error: None,
            detail_failures: Vec::new(),
            pending_details: Vec::new(),
            loaded_details: Vec::new(),
            show_all_tags: false,
            description_open: false,
            guides: None,
            guides_open: show_guides_first,
            characters: CharactersState::NotRequested,
            characters_open: false,
            show_guides_first,
            search,
        }
    }

    pub fn record(&self) -> &CatalogRecord {
        &self.record
    }

    pub fn detail_loading(&self) -> bool {
        self.detail_loading
    }

    pub fn detail_error(&self) -> Option<&str> {
        self.detail_error.as_deref()
    }

    pub fn detail_failures(&self) -> &[String] {
        &self.detail_failures
    }

    pub fn guides(&self) -> Option<&ResourceGuidesController> {
        self.guides.as_ref()
    }

    pub fn guides_mut(&mut self) -> Option<&mut ResourceGuidesController> {
        self.guides.as_mut()
    }

    pub fn characters(&self) -> &CharactersState {
        &self.characters
    }

    pub fn search(&self) -> &DetailSearchState {
        &self.search
    }

    pub fn restart_search(&mut self) {
        self.search.start();
    }

    pub fn start_search_download(
        &mut self,
        source_id: &str,
        item: &crate::resource_catalog_service::ResourceSearchItem,
    ) -> bool {
        self.search.start_download(source_id, item)
    }

    pub fn shutdown(&mut self) {
        self.search.shutdown();
    }

    pub fn nextmoe_work_id(&self) -> Option<String> {
        self.record
            .references()
            .into_iter()
            .find(|reference| reference.provider == "nextmoe" && !reference.id.is_empty())
            .map(|reference| reference.id)
            .or_else(|| {
                (self.record.provider == "nextmoe" && !self.record.id.is_empty())
                    .then(|| self.record.id.clone())
            })
    }

    pub fn activate(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.detail_loading = true;
        self.detail_error = None;
        self.detail_failures.clear();
        self.loaded_details.clear();
        self.pending_details = self
            .record
            .references()
            .into_iter()
            .map(|reference| SourceDetailPending {
                label: provider_label(&reference.provider).to_string(),
                pending: self.service.detail(&reference.provider, &reference.id),
            })
            .collect();
        if self.guides_open && self.guides.is_none() {
            if let Some(work_id) = self.nextmoe_work_id() {
                let mut guides =
                    ResourceGuidesController::with_service(work_id, self.service.clone());
                guides.activate();
                self.guides = Some(guides);
            } else {
                self.guides_open = false;
            }
        }
    }

    pub fn toggle_guides(&mut self) {
        if self.guides_open {
            self.guides_open = false;
            self.guides = None;
            return;
        }
        let Some(work_id) = self.nextmoe_work_id() else {
            return;
        };
        self.guides_open = true;
        let mut guides = ResourceGuidesController::with_service(work_id, self.service.clone());
        guides.activate();
        self.guides = Some(guides);
    }

    pub fn toggle_characters(&mut self) {
        self.characters_open = !self.characters_open;
        if self.characters_open && matches!(self.characters, CharactersState::NotRequested) {
            self.load_characters();
        }
    }

    pub fn load_characters(&mut self) {
        let Some(work_id) = self.nextmoe_work_id() else {
            return;
        };
        self.characters = CharactersState::Loading(self.service.characters(&work_id));
    }

    pub fn toggle_tags(&mut self) {
        self.show_all_tags = !self.show_all_tags;
    }

    pub fn toggle_description(&mut self) {
        self.description_open = !self.description_open;
    }

    pub fn is_busy(&self) -> bool {
        self.detail_loading
            || self.guides().is_some_and(ResourceGuidesController::is_busy)
            || matches!(self.characters, CharactersState::Loading(_))
            || self.search.is_busy()
    }

    pub fn poll(&mut self, wall_elapsed: std::time::Duration) -> bool {
        let mut changed = false;
        if self.detail_loading && !self.pending_details.is_empty() {
            let mut remaining = Vec::new();
            let mut completed = Vec::new();
            for mut source in self.pending_details.drain(..) {
                if let Some(result) = source.pending.try_take() {
                    completed.push((source.label, result));
                } else {
                    remaining.push(source);
                }
            }
            self.pending_details = remaining;
            for (label, result) in completed {
                changed = true;
                match result {
                    Ok(detail) => self.loaded_details.push(detail),
                    Err(failure) => self
                        .detail_failures
                        .push(format_detail_failure(&label, failure)),
                }
            }
            if self.pending_details.is_empty() {
                self.finish_detail();
                changed = true;
            }
        }
        if matches!(self.characters, CharactersState::Loading(_)) {
            let state = std::mem::replace(&mut self.characters, CharactersState::NotRequested);
            if let CharactersState::Loading(mut pending) = state {
                if let Some(result) = pending.try_take() {
                    self.characters = match result {
                        Ok(items) => CharactersState::Ready(items),
                        Err(_) => CharactersState::Failed,
                    };
                    changed = true;
                } else {
                    self.characters = CharactersState::Loading(pending);
                }
            }
        }
        if let Some(guides) = &mut self.guides {
            changed |= guides.poll();
        }
        changed |= self.search.poll(wall_elapsed);
        changed
    }

    fn finish_detail(&mut self) {
        self.detail_loading = false;
        if self.loaded_details.is_empty() {
            self.detail_error = Some(if self.detail_failures.is_empty() {
                "来源资料加载失败，请重试。".into()
            } else {
                self.detail_failures.join("；")
            });
        } else {
            let loaded = std::mem::take(&mut self.loaded_details);
            let merged = merge_records(std::slice::from_ref(&self.record), loaded);
            if let Some(record) = merged.into_iter().next() {
                self.record = record;
            }
            self.detail_error = None;
        }
        if !self.show_guides_first {
            self.search.start();
        }
    }
}

fn format_detail_failure(label: &str, failure: CatalogFailure) -> String {
    format!("{label}：{}", failure.message)
}

fn provider_label(provider: &str) -> &str {
    match provider {
        "vndb" => "VNDB",
        "dlsite" => "DLsite",
        "nextmoe" => "NextMoe",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{sync::Arc, thread, time::Duration};

    fn record(provider: &str, id: &str, title: &str) -> CatalogRecord {
        CatalogRecord {
            provider: provider.into(),
            id: id.into(),
            title: title.into(),
            source_url: String::new(),
            ..CatalogRecord::default()
        }
    }

    fn settle(controller: &mut ResourceDetailController) {
        for _ in 0..2000 {
            controller.poll(Duration::from_millis(100));
            if !controller.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("detail worker did not settle");
    }

    #[test]
    fn merged_source_details_keep_successes_and_report_partial_failures() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let service = CatalogService::from_fn({
            let calls = Arc::clone(&calls);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                calls.lock().expect("calls").push(request.clone());
                match request["method"].as_str().unwrap_or_default() {
                    "search.start" => return json!({"ok": true, "error": null, "result": {"jobId": 4, "queries": ["Initial"]}}).to_string(),
                    "search.poll" => return json!({"ok": true, "error": null, "result": {
                        "job_id": 4, "queries": ["Initial"], "status": "completed",
                        "total": 0, "completed": 0, "results": [], "source_revisions": {}
                    }}).to_string(),
                    "search.release" => return json!({"ok": true, "error": null, "result": {"jobId": 4}}).to_string(),
                    _ => {}
                }
                let provider = request["arguments"]["provider"]
                    .as_str()
                    .unwrap_or_default();
                if provider == "dlsite" {
                    json!({"ok": false, "result": null, "error": {"code": "transport_timeout", "message": "超时"}}).to_string()
                } else {
                    let mut item = record(
                        provider,
                        request["arguments"]["id"].as_str().unwrap_or_default(),
                        "Detailed",
                    );
                    if provider == "nextmoe" {
                        item.description = Some("本地化详情".into());
                        item.links
                            .push(crate::resource_catalog_service::CatalogLink {
                                label: "VNDB".into(),
                                url: "https://vndb.org/v120".into(),
                            });
                    }
                    json!({"ok": true, "error": null, "result": item}).to_string()
                }
            }
        });
        let mut initial = record("vndb", "v120", "Initial");
        initial.source_references = vec![
            crate::resource_catalog_service::ResourceSourceReference {
                provider: "vndb".into(),
                id: "v120".into(),
                source_url: String::new(),
                title: "Initial".into(),
            },
            crate::resource_catalog_service::ResourceSourceReference {
                provider: "dlsite".into(),
                id: "RJ012345".into(),
                source_url: String::new(),
                title: "Initial".into(),
            },
            crate::resource_catalog_service::ResourceSourceReference {
                provider: "nextmoe".into(),
                id: "86".into(),
                source_url: String::new(),
                title: "Initial".into(),
            },
        ];
        let mut controller = ResourceDetailController::new(initial, false, service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.detail_failures(), ["DLsite：超时"]);
        assert_eq!(controller.detail_error(), None);
        assert_eq!(
            controller.record().description.as_deref(),
            Some("本地化详情")
        );
        assert_eq!(controller.record().source_references.len(), 3);
        assert_eq!(
            calls
                .lock()
                .expect("calls")
                .iter()
                .filter(|request| request["method"] == "catalog.detail")
                .count(),
            3
        );
    }

    #[test]
    fn all_detail_failures_are_visible_and_character_results_decode() {
        let service = CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "catalog.detail" => json!({"ok": false, "result": null, "error": {"code": "transport_network", "message": "离线"}}).to_string(),
                "catalog.characters" => json!({"ok": true, "error": null, "result": {"items": [{
                    "id": "c1", "name": "角色甲", "imageUrl": "https://images.example/c1.png", "role": "主角"
                }]}}).to_string(),
                "search.start" => json!({"ok": true, "error": null, "result": {"jobId": 5, "queries": ["Failed"]}}).to_string(),
                "search.poll" => json!({"ok": true, "error": null, "result": {
                    "job_id": 5, "queries": ["Failed"], "status": "completed",
                    "total": 0, "completed": 0, "results": [], "source_revisions": {}
                }}).to_string(),
                "search.release" => json!({"ok": true, "error": null, "result": {"jobId": 5}}).to_string(),
                other => panic!("unexpected {other}"),
            }
        });
        let initial = record("nextmoe", "86", "Failed");
        let mut controller = ResourceDetailController::new(initial, false, service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.detail_error(), Some("NextMoe：离线"));
        controller.toggle_characters();
        settle(&mut controller);
        match controller.characters() {
            CharactersState::Ready(items) => {
                assert_eq!(items[0].name, "角色甲");
                assert_eq!(items[0].image_url, "https://images.example/c1.png");
            }
            _ => panic!("characters should be ready"),
        }
    }
}
