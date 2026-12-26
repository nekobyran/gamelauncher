//! State controller for one NextMoe work's walkthroughs.

use crate::resource_catalog_service::{
    CatalogFailure, CatalogService, Pending, ResourceGuide, ResourceGuidePage,
};

pub struct ResourceGuidesController {
    service: CatalogService,
    work_id: String,
    started: bool,
    items: Vec<ResourceGuide>,
    cursor: Option<String>,
    loading: bool,
    error: Option<String>,
    selected: Option<ResourceGuide>,
    detail_loading: bool,
    pending_list: Option<(bool, Pending<ResourceGuidePage>)>,
    pending_detail: Option<(String, Pending<ResourceGuide>)>,
}

impl ResourceGuidesController {
    pub fn new(work_id: impl Into<String>) -> Self {
        Self::with_service(work_id, CatalogService::new())
    }

    pub fn with_service(work_id: impl Into<String>, service: CatalogService) -> Self {
        Self {
            service,
            work_id: work_id.into(),
            started: false,
            items: Vec::new(),
            cursor: None,
            loading: true,
            error: None,
            selected: None,
            detail_loading: false,
            pending_list: None,
            pending_detail: None,
        }
    }

    pub fn activate(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.load(false);
    }

    pub fn items(&self) -> &[ResourceGuide] {
        &self.items
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn selected(&self) -> Option<&ResourceGuide> {
        self.selected.as_ref()
    }

    pub fn detail_loading(&self) -> bool {
        self.detail_loading
    }

    pub fn has_more(&self) -> bool {
        self.cursor.is_some()
    }

    pub fn is_busy(&self) -> bool {
        self.loading || self.detail_loading
    }

    pub fn load_more(&mut self) {
        if self.loading || self.cursor.is_none() {
            return;
        }
        self.load(true);
    }

    fn load(&mut self, more: bool) {
        self.loading = true;
        self.error = None;
        self.pending_detail = None;
        let cursor = if more { self.cursor.clone() } else { None };
        self.pending_list = Some((
            more,
            self.service.guides(&self.work_id, None, cursor.as_deref()),
        ));
    }

    pub fn retry(&mut self) {
        if let Some(selected) = self.selected.clone() {
            self.select(selected);
        } else {
            self.load(false);
        }
    }

    pub fn select(&mut self, guide: ResourceGuide) {
        let id = guide.id.clone();
        self.selected = Some(guide);
        self.detail_loading = true;
        self.error = None;
        self.pending_list = None;
        self.pending_detail = Some((id.clone(), self.service.guide(&id)));
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some((more, mut pending)) = self.pending_list.take() {
            if let Some(result) = pending.try_take() {
                self.finish_list(more, result);
                changed = true;
            } else {
                self.pending_list = Some((more, pending));
            }
        }
        if let Some((id, mut pending)) = self.pending_detail.take() {
            if let Some(result) = pending.try_take() {
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|selected| selected.id == id)
                {
                    match result {
                        Ok(detail) => {
                            self.selected = Some(detail);
                            self.detail_loading = false;
                        }
                        Err(_) => {
                            self.detail_loading = false;
                            self.error = Some("攻略详情加载失败，请重试。".into());
                        }
                    }
                }
                changed = true;
            } else {
                self.pending_detail = Some((id, pending));
            }
        }
        changed
    }

    fn finish_list(&mut self, more: bool, result: Result<ResourceGuidePage, CatalogFailure>) {
        match result {
            Ok(page) => {
                if !more {
                    self.items.clear();
                }
                self.items.extend(page.items);
                self.cursor = page.next_cursor;
                self.loading = false;
            }
            Err(_) => {
                self.loading = false;
                self.error = Some("攻略加载失败，请重试。".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{sync::Arc, thread, time::Duration};

    fn guide(id: &str, source: &str, routes: bool) -> Value {
        json!({
            "id": id, "workId": "86", "source": source,
            "sourceUrl": "https://guides.example/86",
            "language": "zh-Hans", "endingCount": 3, "saveCount": 5,
            "routes": if routes { json!([{
                "title": "主线", "segments": [{
                    "from": "开始", "to": "结局A", "condition": "选择正确",
                    "steps": [{"kind": "choice", "text": "相信她",
                               "remark": "关键选项", "alternatives": ["离开", "等待"]}]
                }]
            }]) } else { json!([]) }
        })
    }

    fn settle(controller: &mut ResourceGuidesController) {
        for _ in 0..2000 {
            controller.poll();
            if !controller.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("guide worker did not settle");
    }

    #[test]
    fn list_paginates_and_selected_detail_decodes_routes() {
        let requests = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let service = CatalogService::from_fn({
            let requests = Arc::clone(&requests);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                requests.lock().expect("requests").push(request.clone());
                let method = request["method"].as_str().unwrap_or_default();
                let args = &request["arguments"];
                let result = match method {
                    "catalog.guides" if args.get("cursor").is_none() => json!({
                        "items": [guide("g1", "来源一", false)], "nextCursor": "page-2"
                    }),
                    "catalog.guides" => json!({"items": [guide("g2", "", false)]}),
                    "catalog.guide" if args["id"] == "g1" => guide("g1", "来源一", true),
                    other => panic!("unexpected {other}"),
                };
                json!({"ok": true, "error": null, "result": result}).to_string()
            }
        });
        let mut controller = ResourceGuidesController::with_service("86", service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.items().len(), 1);
        assert!(controller.has_more());
        controller.load_more();
        settle(&mut controller);
        assert_eq!(controller.items().len(), 2);
        assert!(!controller.has_more());

        controller.select(controller.items()[0].clone());
        assert!(controller.detail_loading());
        settle(&mut controller);
        let detail = controller.selected().expect("selected detail");
        assert_eq!(detail.routes[0].title, "主线");
        assert_eq!(detail.routes[0].segments[0].steps[0].kind, "choice");
        assert_eq!(
            detail.routes[0].segments[0].steps[0]
                .alternatives
                .as_slice(),
            ["离开", "等待"]
        );
        let calls = requests.lock().expect("requests");
        assert_eq!(
            calls
                .iter()
                .filter(|request| request["method"] == "catalog.guides")
                .count(),
            2
        );
        assert!(calls.iter().any(|request| {
            request["method"] == "catalog.guide" && request["arguments"]["id"] == "g1"
        }));
    }

    #[test]
    fn list_and_detail_failures_expose_source_text_and_retry() {
        let attempts = Arc::new(std::sync::Mutex::new(0_u32));
        let service = CatalogService::from_fn({
            let attempts = Arc::clone(&attempts);
            move |raw| {
                let request: Value = serde_json::from_str(raw).expect("request JSON");
                let mut count = attempts.lock().expect("attempts");
                *count += 1;
                if request["method"] == "catalog.guides" && *count == 1 {
                    json!({"ok": false, "result": null, "error": {"code": "transport_network", "message": "离线"}}).to_string()
                } else if request["method"] == "catalog.guide" && *count == 3 {
                    json!({"ok": false, "result": null, "error": {"code": "parse_failed", "message": "bad"}}).to_string()
                } else if request["method"] == "catalog.guides" {
                    json!({"ok": true, "error": null, "result": {"items": [guide("g1", "来源", false)]}}).to_string()
                } else {
                    json!({"ok": true, "error": null, "result": guide("g1", "来源", true)})
                        .to_string()
                }
            }
        });
        let mut controller = ResourceGuidesController::with_service("86", service);
        controller.activate();
        settle(&mut controller);
        assert_eq!(controller.error(), Some("攻略加载失败，请重试。"));
        controller.retry();
        settle(&mut controller);
        assert!(controller.error().is_none());
        assert_eq!(controller.items().len(), 1);
        controller.select(controller.items()[0].clone());
        settle(&mut controller);
        assert_eq!(controller.error(), Some("攻略详情加载失败，请重试。"));
        assert!(controller.selected().is_some());
        controller.retry();
        settle(&mut controller);
        assert!(controller.error().is_none());
        assert_eq!(
            controller.selected().expect("retried detail").routes.len(),
            1
        );
    }
}
