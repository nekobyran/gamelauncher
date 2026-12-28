//! Local Rust resource search over the aggregated galgame index.
//!
//! The module implements the upstream catalogue of `Moe-Sakura/SearchGal`
//! directly: every remote source gets its own adapter that talks to the site's
//! real search endpoint, parses the real answer and keeps upstream's source
//! state (including the sources upstream disabled and why). Local multi-view
//! JSON indexes are searched through the same API, so the launcher UI can show
//! one merged result list.
//!
//! Nothing here proxies the upstream search API and nothing fabricates a link:
//! an item only exists when the site itself returned it.

pub mod catalog;
pub mod context;
pub mod direct_download;
pub mod html;
pub mod jobs;
pub mod local_index;
pub mod openlist_download;
pub mod sources;
pub mod title_match;
pub mod transport;
pub mod types;

use crate::resource_search::catalog::{merged_catalog, SourceHandle};
use crate::resource_search::context::{SearchConfig, SearchContext};
use crate::resource_search::sources::remote_sources;
use crate::resource_search::title_match::{filter_source_result, TitleMatcher};
use crate::resource_search::transport::HttpTransport;
use crate::resource_search::types::{
    codes, SearchReport, SourceDescriptor, SourceOutcome, SourceSearchResult, SourceState,
    RESOURCE_SEARCH_SCHEMA,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Default fan-out for a search. Every source is an independent HTTP request, so
/// the search host bounds how many run at once instead of hammering all sites.
pub const DEFAULT_MAX_PARALLEL: usize = 32;
pub const MAX_PARALLEL: usize = 64;

pub fn source_descriptors() -> Vec<SourceDescriptor> {
    remote_sources()
        .into_iter()
        .map(|entry| entry.descriptor)
        .collect()
}

/// Static adapters, dynamically registered sources and local indexes in one
/// list, with duplicate hosts reported instead of searched twice.
pub fn catalogue(config: &SearchConfig) -> Vec<SourceHandle> {
    merged_catalog(local_index::discover_local_indexes(
        &config.local_index_dirs,
    ))
    .sources
}

/// JSON view of the source catalogue for `resourceSearch.sources`.
pub fn sources_json(config: &SearchConfig) -> Value {
    let merged = merged_catalog(local_index::discover_local_indexes(
        &config.local_index_dirs,
    ));
    let sources: Vec<Value> = merged
        .sources
        .iter()
        .map(SourceHandle::descriptor_json)
        .collect();
    let suppressed: Vec<Value> = merged
        .suppressed
        .iter()
        .map(|(source_id, duplicate_of)| {
            json!({ "source_id": source_id, "duplicate_of": duplicate_of })
        })
        .collect();
    let remote = merged
        .sources
        .iter()
        .filter(|handle| handle.kind() == types::SourceKind::Remote)
        .count();
    json!({
        "schema": RESOURCE_SEARCH_SCHEMA,
        "upstream": types::UPSTREAM_SEARCHGAL,
        "upstream_license": types::UPSTREAM_SEARCHGAL_LICENSE,
        "remote_count": remote,
        "local_count": merged.sources.len() - remote,
        "suppressed": suppressed,
        "sources": sources,
    })
}

fn placeholder(id: &'static str) -> SourceDescriptor {
    SourceDescriptor {
        id,
        upstream_id: id,
        name: id,
        color: "red",
        tags: &[],
        magic: false,
        kind: types::SourceKind::Remote,
        protocol: types::SourceProtocol::JsonApi,
        state: types::SourceState::Disabled,
        state_reason: None,
        home: "",
        requires_config: false,
        explicit_only: false,
    }
}

/// Search one source by id.
pub fn search_source(
    source_id: &str,
    query: &str,
    config: &SearchConfig,
    transport: &dyn HttpTransport,
) -> SourceSearchResult {
    let started = Instant::now();
    let catalogue = catalogue(config);
    let Some(handle) = catalogue.iter().find(|handle| handle.id() == source_id) else {
        return SourceSearchResult::failed(
            placeholder("unknown"),
            codes::UNKNOWN_SOURCE,
            format!("未知资源源：{source_id}"),
            started.elapsed().as_millis() as u64,
        );
    };
    if query.trim().is_empty() {
        return handle.skipped(
            codes::EMPTY_QUERY,
            "搜索关键词为空",
            started.elapsed().as_millis() as u64,
        );
    }
    let context = SearchContext::new(transport, config);
    let result = handle.search(query, &context);
    filter_source_result(&result, &TitleMatcher::new([query]))
}

/// Search one source and record whether it answers right now.
///
/// This is the retry entry for a source the catalogue reports as disabled. A
/// source that answers — with items or with a clean empty answer — is recorded as
/// available, so it joins the default fan-out from the next search on without a
/// rebuild and without losing the upstream state that is still shown next to it.
/// A source that fails keeps whatever state it had.
pub fn retry_source(
    source_id: &str,
    query: &str,
    config: &SearchConfig,
    transport: &dyn HttpTransport,
) -> SourceSearchResult {
    let result = search_source(source_id, query, config, transport);
    if matches!(result.outcome, SourceOutcome::Ok | SourceOutcome::Empty) {
        crate::resource_search::catalog::set_availability(source_id, SourceState::Enabled, None);
    }
    result
}

/// Run a search over the requested sources (or the whole catalogue).
///
/// The default plan is every default source, including the ones upstream marked
/// disabled: the catalogue state is a hint for the UI and not a filter, so a
/// site that came back reports its real outcome instead of vanishing from the
/// report. Opt-in sources only run when named explicitly, and a non-empty
/// `sources` selection narrows the plan to those ids.
pub fn search(
    query: &str,
    requested: Option<&[String]>,
    config: &SearchConfig,
    transport: &dyn HttpTransport,
    max_parallel: usize,
) -> SearchReport {
    let started = Instant::now();
    let trimmed = query.trim();
    let context = SearchContext::new(transport, config);

    let plan: Vec<SourceHandle> = catalogue(config)
        .into_iter()
        .filter(|handle| match requested {
            Some(ids) if !ids.is_empty() => ids.iter().any(|id| id == handle.id()),
            _ => !handle.explicit_only(),
        })
        .collect();

    if trimmed.is_empty() {
        let results = plan
            .iter()
            .map(|handle| handle.skipped(codes::EMPTY_QUERY, "搜索关键词为空", 0))
            .collect::<Vec<_>>();
        return report(String::new(), results, started);
    }

    if !transport.is_available() {
        let results = plan
            .iter()
            .map(|handle| handle.skipped(codes::NEEDS_CONFIG, "当前主机没有可用的 HTTP 传输", 0))
            .collect::<Vec<_>>();
        return report(trimmed.to_string(), results, started);
    }

    let matcher = TitleMatcher::new([trimmed]);
    let results = run_parallel(trimmed, &plan, &context, max_parallel.max(1), &matcher);
    report(trimmed.to_string(), results, started)
}

fn report(query: String, results: Vec<SourceSearchResult>, started: Instant) -> SearchReport {
    let total = results.len();
    SearchReport {
        schema: RESOURCE_SEARCH_SCHEMA,
        query,
        total,
        completed: total,
        elapsed_ms: started.elapsed().as_millis() as u64,
        results,
    }
}

/// Fan the plan out over `max_parallel` worker threads, keeping plan order in
/// the report so the UI stays stable between runs.
fn run_parallel(
    query: &str,
    plan: &[SourceHandle],
    context: &SearchContext<'_>,
    max_parallel: usize,
    matcher: &TitleMatcher,
) -> Vec<SourceSearchResult> {
    let workers = max_parallel.clamp(1, MAX_PARALLEL).min(plan.len()).max(1);
    if workers == 1 {
        return plan
            .iter()
            .map(|handle| filter_source_result(&handle.search(query, context), matcher))
            .collect();
    }

    let next = AtomicUsize::new(0);
    let collected: Mutex<Vec<(usize, SourceSearchResult)>> =
        Mutex::new(Vec::with_capacity(plan.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= plan.len() {
                    break;
                }
                let handle = &plan[index];
                let result = filter_source_result(&handle.search(query, context), matcher);
                collected
                    .lock()
                    .expect("resource search collection mutex")
                    .push((index, result));
            });
        }
    });

    let mut collected = collected
        .into_inner()
        .expect("resource search collection mutex");
    collected.sort_by_key(|(index, _)| *index);
    collected.into_iter().map(|(_, result)| result).collect()
}

/// JSON view of a search report for `resourceSearch.search`.
pub fn search_json(
    query: &str,
    requested: Option<&[String]>,
    config: &SearchConfig,
    transport: &dyn HttpTransport,
    max_parallel: usize,
) -> Value {
    let report = search(query, requested, config, transport, max_parallel);
    let mut value = serde_json::to_value(&report).expect("search report serializes");
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "by_outcome".to_string(),
            json!({
                "ok": count_outcome(&report, SourceOutcome::Ok),
                "empty": count_outcome(&report, SourceOutcome::Empty),
                "error": count_outcome(&report, SourceOutcome::Error),
                "skipped": count_outcome(&report, SourceOutcome::Skipped),
            }),
        );
    }
    value
}

fn count_outcome(report: &SearchReport, outcome: SourceOutcome) -> usize {
    report
        .results
        .iter()
        .filter(|result| result.outcome == outcome)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::transport::{
        CannedTransport, HttpResponse, TransportError, TransportErrorCode,
    };

    fn json_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".to_string(),
            body: body.to_string(),
        }
    }

    #[test]
    fn catalogue_covers_every_upstream_module() {
        let sources = source_descriptors();
        let ids: Vec<&str> = sources.iter().map(|d| d.upstream_id).collect();
        let expected_upstream_modules = [
            "ACGYingYingGuai.ts",
            "BiAnXingLu.ts",
            "Charlotte.ts",
            "DaoHeGal.ts",
            "FuFuACG.ts",
            "GGBases.ts",
            "GalTuShuGuan.ts",
            "GalgameX.ts",
            "JiMengACG.ts",
            "JiuLiACG.ts",
            "KisuGal.ts",
            "Koyso.ts",
            "KunGalgame.ts",
            "LiSiTanACG.ts",
            "LiangZiACG.ts",
            "MaoMaoWangPan.ts",
            "MiaoYuanLingYu.ts",
            "Nysoure.ts",
            "QingJiACG.ts",
            "SakuGal.ts",
            "ShenShiTianTang.ts",
            "TianYouErCiYuan.ts",
            "TouchGal.ts",
            "VNS.ts",
            "VikaACG.ts",
            "WeiZhiYunPan.ts",
            "YingZhiGuang.ts",
            "YouYuDeloli.ts",
            "YueYao.ts",
            "ZeroFive.ts",
            "ZhenHongXiaoZhan.ts",
            "ZiLingDeMiaoMiaoWu.ts",
            "ZiYuanShe.ts",
            "xxacg.ts",
            "KunGalgameBuDing.ts",
            "TWOdfan.ts",
            "GalNook.aggregate",
            "GalNook.aggregate-mirror",
        ];
        for expected in &expected_upstream_modules {
            assert!(ids.contains(expected), "missing upstream module {expected}");
        }
        assert_eq!(
            sources
                .iter()
                .filter(|source| source.id == "community.yohe")
                .count(),
            1,
            "community.yohe must be registered exactly once"
        );
        assert_eq!(
            ids.iter()
                .filter(|id| expected_upstream_modules.contains(*id))
                .count(),
            expected_upstream_modules.len()
        );
    }

    #[test]
    fn empty_query_is_skipped_for_every_source() {
        let transport = CannedTransport::new();
        let report = search("   ", None, &SearchConfig::default(), &transport, 4);
        assert!(report.total > 0);
        assert!(report
            .results
            .iter()
            .all(|result| result.outcome == SourceOutcome::Skipped));
    }

    #[test]
    fn multi_view_sites_join_the_catalogue_without_duplicating_vikacg() {
        let sources = catalogue(&SearchConfig::default());
        assert!(sources.iter().any(|source| source.id() == "duolan.nekogal"));
        assert_eq!(
            sources
                .iter()
                .filter(|source| source.home().contains("vikacg.com"))
                .count(),
            1
        );
    }

    #[test]
    fn default_search_plans_every_source_including_upstream_disabled() {
        let transport = CannedTransport::new().with_error(
            "https://seve.yugal.cc/?s=ATRI",
            TransportError::new(TransportErrorCode::Network, "boom"),
        );
        let config = SearchConfig::default();
        let report = search("ATRI", None, &config, &transport, 2);
        assert_eq!(report.total, report.results.len());
        // Other tests register and remove temporary sources while this search
        // runs. The built-in catalogue remains the stable all-source contract.
        for source in catalogue(&config).into_iter().filter(|source| {
            !source.explicit_only()
                && (matches!(source, SourceHandle::Static(_))
                    || source.upstream_id() == "Nekostar/duolan")
        }) {
            assert!(
                report
                    .results
                    .iter()
                    .any(|result| result.source_id == source.id()),
                "missing built-in source {}",
                source.id()
            );
        }

        // `bi-an-xing-lu` carries upstream's disabled state, and the product
        // contract plans it anyway so the UI can show what the site does today.
        let disabled = report
            .results
            .iter()
            .find(|result| result.source_id == "searchgal.bi-an-xing-lu")
            .expect("upstream disabled source is part of the default plan");
        assert_eq!(disabled.outcome, SourceOutcome::Error);
        assert_eq!(disabled.error_code, Some(codes::NETWORK));
    }

    #[test]
    fn explicit_selection_narrows_the_plan() {
        let transport = CannedTransport::new().with_error(
            "https://seve.yugal.cc/?s=ATRI",
            TransportError::new(TransportErrorCode::Network, "boom"),
        );
        let requested = vec!["searchgal.bi-an-xing-lu".to_string()];
        let forced = search(
            "ATRI",
            Some(&requested),
            &SearchConfig::default(),
            &transport,
            2,
        );
        assert_eq!(forced.results.len(), 1);
        assert_eq!(forced.results[0].source_id, "searchgal.bi-an-xing-lu");
        assert_eq!(forced.results[0].outcome, SourceOutcome::Error);
        assert_eq!(forced.results[0].error_code, Some(codes::NETWORK));
    }

    #[test]
    fn aggregate_sources_are_listed_but_opt_in_only() {
        let config = SearchConfig::default();
        let sources = catalogue(&config);
        for id in ["searchgal.aggregate", "searchgal.aggregate-mirror"] {
            let source = sources
                .iter()
                .find(|source| source.id() == id)
                .unwrap_or_else(|| panic!("missing opt-in source {id}"));
            assert!(source.explicit_only());
        }
        let listed = sources_json(&config);
        let listed = listed["sources"].as_array().expect("sources array");
        for id in ["searchgal.aggregate", "searchgal.aggregate-mirror"] {
            assert!(listed
                .iter()
                .any(|source| source["id"] == id && source["explicit_only"] == true));
        }

        let report = search("   ", None, &config, &CannedTransport::new(), 2);
        for id in ["searchgal.aggregate", "searchgal.aggregate-mirror"] {
            assert!(
                !report.results.iter().any(|result| result.source_id == id),
                "default sweep must not query {id}"
            );
        }

        let requested = vec![
            "searchgal.aggregate".to_string(),
            "searchgal.aggregate-mirror".to_string(),
        ];
        let aggregate = CannedTransport::new()
            .with_response(
                "https://netlify.api.searchgal.top/gal",
                json_response(
                    r#"{"result":{"name":"View A","tags":["NoReq"],"items":[{"name":"ATRI","url":"https://example.test/aggregate"}]}}"#,
                ),
            )
            .with_response(
                "https://gal.0721ciallo.top/gal",
                json_response(
                    r#"{"result":{"name":"View B","tags":["NoReq"],"items":[{"name":"ATRI","url":"https://example.test/mirror"}]}}"#,
                ),
            );
        let selected = search("ATRI", Some(&requested), &config, &aggregate, 2);
        assert_eq!(selected.total, 2);
        assert_eq!(selected.completed, 2);
        assert_eq!(
            selected
                .results
                .iter()
                .filter(|result| result.outcome == SourceOutcome::Ok)
                .count(),
            2
        );
    }

    #[test]
    fn missing_transport_reports_skip_instead_of_network() {
        let report = search(
            "ATRI",
            None,
            &SearchConfig::default(),
            &crate::resource_search::transport::UnavailableTransport {
                reason: "no transport wired",
            },
            2,
        );
        assert!(report.completed > 0);
        assert!(report
            .results
            .iter()
            .all(|result| result.outcome == SourceOutcome::Skipped));
    }

    #[test]
    fn dao_he_gal_parses_real_payload_shape() {
        let transport = CannedTransport::new().with_response(
            "https://inarigal.com/api/search",
            json_response(
                r#"{"success":true,"data":{"list":[{"id":492,"title_cn":"亚托莉 -我挚爱的时光-","title_jp":"ATRI -My Dear Moments-"}]},"message":"搜索成功"}"#,
            ),
        );
        let result = search_source(
            "searchgal.dao-he-gal",
            "亚托莉",
            &SearchConfig::default(),
            &transport,
        );
        assert_eq!(result.outcome, SourceOutcome::Ok);
        assert_eq!(result.items[0].name, "亚托莉 -我挚爱的时光-");
        assert_eq!(result.items[0].url, "https://inarigal.com/detail/492");
    }
}
