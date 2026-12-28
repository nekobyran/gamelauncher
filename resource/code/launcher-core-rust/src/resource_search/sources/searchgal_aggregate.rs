//! SearchGal's public aggregate and the GalNook v1.1.20 mirror.
//!
//! Both endpoints answer a form `POST` with `game=<title>` using
//! `text/event-stream`, while the body is actually newline-delimited JSON:
//! progress lines, then one `result` object per site. A `data:` prefix is
//! accepted as well. The aggregate fans out to many upstream sites, so both
//! adapters are opt-in and stay out of the default search sweep.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{encode_query_value, is_http_url};
use crate::resource_search::sources::common::{
    ensure_ok, opt_in, remote, send, shape, timed, SourceOutcome as SourceResult,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

const AGGREGATE_URL: &str = "https://netlify.api.searchgal.top/gal";
const MIRROR_URL: &str = "https://gal.0721ciallo.top/gal";
const ITEMS_PER_SITE: usize = 40;
/// The aggregate streams stay open while upstream sites finish, so the
/// transport's short default can cut the body before the last sites answer.
const AGGREGATE_TIMEOUT: Duration = Duration::from_secs(30);

pub const SEARCHGAL_AGGREGATE: SourceDescriptor = opt_in(remote(
    "searchgal.aggregate",
    "GalNook.aggregate",
    "SearchGal 聚合",
    "gold",
    &["NoReq", "Aggregate"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://netlify.api.searchgal.top/",
));

pub const SEARCHGAL_AGGREGATE_MIRROR: SourceDescriptor = opt_in(remote(
    "searchgal.aggregate-mirror",
    "GalNook.aggregate-mirror",
    "SearchGal 镜像",
    "white",
    &["NoReq", "Aggregate", "Mirror"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://gal.0721ciallo.top/",
));

pub fn search_aggregate(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(SEARCHGAL_AGGREGATE, || {
        search_endpoint(AGGREGATE_URL, query, context)
    })
}

pub fn search_aggregate_mirror(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(SEARCHGAL_AGGREGATE_MIRROR, || {
        search_endpoint(MIRROR_URL, query, context)
    })
}

fn search_endpoint(
    endpoint: &str,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceResult<Vec<SearchItem>> {
    let response = send(
        context,
        HttpRequest::post_form(
            endpoint,
            format!("game={}", encode_query_value(query.trim())),
        )
        .with_timeout(AGGREGATE_TIMEOUT),
    )?;
    ensure_ok(&response)?;
    parse_stream(&response.body)
}

fn parse_stream(body: &str) -> SourceResult<Vec<SearchItem>> {
    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();
    let mut json_lines = 0usize;
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let payload = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        if payload.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(payload) else {
            continue;
        };
        json_lines += 1;
        let Some(result) = value.get("result") else {
            continue;
        };
        collect_site(result, &mut items, &mut seen_urls);
    }
    if json_lines == 0 && !body.trim().is_empty() {
        return Err(shape("SearchGal 聚合接口返回的不是逐行 JSON"));
    }
    Ok(items)
}

fn collect_site(result: &Value, items: &mut Vec<SearchItem>, seen_urls: &mut BTreeSet<String>) {
    let mut tags = Vec::new();
    if let Some(name) = result
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        tags.push(name.to_string());
    }
    for tag in result
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
    {
        if !tag.is_empty() && !tags.iter().any(|existing| existing == tag) {
            tags.push(tag.to_string());
        }
    }

    let Some(site_items) = result.get("items").and_then(Value::as_array) else {
        return;
    };
    let mut kept = 0;
    for item in site_items {
        if kept >= ITEMS_PER_SITE {
            break;
        }
        let Some(name) = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let Some(url) = item
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|url| is_http_url(url))
        else {
            continue;
        };
        if !seen_urls.insert(url.to_string()) {
            continue;
        }
        items.push(SearchItem::with_tags(name, url, tags.clone()));
        kept += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpMethod, HttpResponse};
    use crate::resource_search::types::SourceOutcome;

    fn stream_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "text/event-stream; charset=utf-8".into(),
            body: body.into(),
        }
    }

    #[test]
    fn parses_ndjson_and_data_lines_with_site_tags() {
        let body = concat!(
            "{\"total\":2}\n",
            "{\"progress\":{\"completed\":1,\"total\":2}}\n",
            "data: {\"progress\":{\"completed\":2,\"total\":2},\"result\":{\"name\":\"View A\",\"color\":\"lime\",\"tags\":[\"NoReq\",\"SuDrive\"],\"items\":[",
            "{\"name\":\"Game A\",\"url\":\"https://example.test/a\"},",
            "{\"name\":\"Duplicate\",\"url\":\"https://example.test/a\"},",
            "{\"name\":\"Bad scheme\",\"url\":\"javascript:alert(1)\"}]}}\n",
            "{\"result\":{\"name\":\"View B\",\"tags\":[\"NoReq\"],\"items\":[",
            "{\"name\":\"Game B\",\"url\":\"https://example.test/b\"}]}}\n",
        );
        let transport = CannedTransport::new().with_response(AGGREGATE_URL, stream_response(body));
        let config = SearchConfig::default();
        let result = search_aggregate("ATRI", &SearchContext::new(&transport, &config));

        assert_eq!(result.outcome, SourceOutcome::Ok);
        assert_eq!(
            result.items,
            vec![
                SearchItem::with_tags(
                    "Game A",
                    "https://example.test/a",
                    vec!["View A".into(), "NoReq".into(), "SuDrive".into()],
                ),
                SearchItem::with_tags(
                    "Game B",
                    "https://example.test/b",
                    vec!["View B".into(), "NoReq".into()],
                ),
            ]
        );
        let request = transport
            .requests
            .lock()
            .expect("canned transport mutex")
            .first()
            .cloned()
            .expect("aggregate request");
        assert_eq!(request.method, HttpMethod::Post);
        assert_eq!(request.form_body.as_deref(), Some("game=ATRI"));
        assert!(request.json_body.is_none());
    }

    #[test]
    fn caps_each_site_at_forty_and_dedupes_urls_across_sites() {
        let mut body = String::new();
        for site in 0..2 {
            let entries: Vec<String> = (0..45)
                .map(|index| {
                    format!(
                        "{{\"name\":\"Site {site} item {index}\",\"url\":\"https://example.test/{site}/{index}\"}}"
                    )
                })
                .collect();
            body.push_str(&format!(
                "{{\"result\":{{\"name\":\"View {site}\",\"tags\":[],\"items\":[{}]}}}}\n",
                entries.join(",")
            ));
        }
        let items = parse_stream(&body).expect("aggregate stream");
        assert_eq!(items.len(), 80);
        assert_eq!(
            items
                .iter()
                .filter(|item| item.tags.len() == 1 && item.tags[0] == "View 0")
                .count(),
            40
        );

        let duplicate = concat!(
            "{\"result\":{\"name\":\"A\",\"tags\":[],\"items\":[",
            "{\"name\":\"one\",\"url\":\"https://example.test/same\"},",
            "{\"name\":\"two\",\"url\":\"https://example.test/same\"}]}}\n",
            "{\"result\":{\"name\":\"B\",\"tags\":[],\"items\":[",
            "{\"name\":\"three\",\"url\":\"https://example.test/same\"}]}}\n",
        );
        let items = parse_stream(duplicate).expect("dedupe stream");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://example.test/same");
    }

    #[test]
    fn mirror_posts_to_its_public_endpoint() {
        let body = "{\"result\":{\"name\":\"View\",\"tags\":[],\"items\":[{\"name\":\"Game\",\"url\":\"https://example.test/mirror\"}]}}\n";
        let transport = CannedTransport::new().with_response(MIRROR_URL, stream_response(body));
        let config = SearchConfig::default();
        let result = search_aggregate_mirror("ATRI", &SearchContext::new(&transport, &config));
        assert_eq!(result.outcome, SourceOutcome::Ok);
        assert_eq!(
            transport
                .requests
                .lock()
                .expect("canned transport mutex")
                .first()
                .map(|request| request.url.as_str()),
            Some(MIRROR_URL)
        );
    }
}
