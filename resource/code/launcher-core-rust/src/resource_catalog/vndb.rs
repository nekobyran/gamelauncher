//! VNDB provider of the resource catalogue.
//!
//! Endpoint: the public Kana API `POST https://api.vndb.org/kana/vn`, the same
//! one the official documentation describes for anonymous queries. Every field
//! in [`CatalogRecord`] is requested from that response; nothing is invented.
//!
//! Paging is the API's own `page` argument (1 based). The API answers at most
//! 100 results per request and reports only whether more pages exist, so
//! [`CatalogPage::total`] stays `None` for this provider.

use crate::resource_catalog::types::{
    codes, CatalogError, CatalogPage, CatalogProvider, CatalogRecord, CatalogResult,
};
use crate::resource_search::transport::{
    HttpRequest, HttpTransport, TransportError, TransportErrorCode,
};
use serde_json::{json, Value};

pub const VN_ENDPOINT: &str = "https://api.vndb.org/kana/vn";

/// Fields of one list page. Tags stay out: VNDB answers up to ~200 per title,
/// which would dominate a 100 row page for data the listing does not show.
const LIST_FIELDS: &str =
    "id,title,alttitle,aliases,image{url,thumbnail},developers{name},released,description";

/// Fields of one detail lookup, including the full tag list.
const DETAIL_FIELDS: &str = "id,title,alttitle,aliases,image{url,thumbnail},developers{name},released,description,tags{name}";

pub fn list(
    query: &str,
    page: u32,
    limit: u32,
    transport: &dyn HttpTransport,
) -> CatalogResult<CatalogPage> {
    list_with_cover_size(query, page, limit, false, transport)
}

pub(super) fn list_with_cover_size(
    query: &str,
    page: u32,
    limit: u32,
    original_covers: bool,
    transport: &dyn HttpTransport,
) -> CatalogResult<CatalogPage> {
    let started = std::time::Instant::now();
    let mut body = serde_json::Map::new();
    let trimmed = query.trim();
    // With a keyword the documented `search` filter applies. Without one the
    // request omits `filters` entirely so the API walks the whole VN database
    // in `id` order; no synthetic date filter is asked for, so entries with an
    // unknown or unreleased date stay in the listing.
    if !trimmed.is_empty() {
        body.insert("filters".to_string(), json!(["search", "=", trimmed]));
    }
    body.insert("fields".to_string(), Value::String(LIST_FIELDS.to_string()));
    body.insert("results".to_string(), json!(limit));
    body.insert("page".to_string(), json!(page));
    body.insert("sort".to_string(), Value::String("id".to_string()));

    let response = send(transport, Value::Object(body))?;
    let parsed: Value = serde_json::from_str(&response)
        .map_err(|error| CatalogError::new(codes::SHAPE, format!("VNDB 返回非 JSON：{error}")))?;
    let results = parsed
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::new(codes::SHAPE, "VNDB 响应缺少 results 数组"))?;

    let mut page_result = CatalogPage::new(
        CatalogProvider::Vndb,
        trimmed.to_string(),
        page,
        limit,
        started.elapsed().as_millis() as u64,
    );
    page_result.has_more = parsed.get("more").and_then(Value::as_bool).unwrap_or(false);
    page_result.items = results
        .iter()
        .filter_map(|value| record_from_value(value, !original_covers))
        .collect();
    Ok(page_result)
}

pub fn detail(id: &str, transport: &dyn HttpTransport) -> CatalogResult<CatalogRecord> {
    let id = id.trim();
    if id.is_empty() {
        return Err(CatalogError::new(
            codes::INVALID_ARGUMENT,
            "VNDB 条目 id 不能为空",
        ));
    }
    let body = json!({
        "filters": ["id", "=", id],
        "fields": DETAIL_FIELDS,
        "results": 1,
    });
    let response = send(transport, body)?;
    let parsed: Value = serde_json::from_str(&response)
        .map_err(|error| CatalogError::new(codes::SHAPE, format!("VNDB 返回非 JSON：{error}")))?;
    let record = parsed
        .get("results")
        .and_then(Value::as_array)
        .and_then(|results| results.first())
        .and_then(|value| record_from_value(value, false))
        .ok_or_else(|| CatalogError::new(codes::NOT_FOUND, format!("VNDB 没有条目 {id}")))?;
    Ok(record)
}

fn send(transport: &dyn HttpTransport, body: Value) -> CatalogResult<String> {
    let request = HttpRequest::post_json(VN_ENDPOINT, body.to_string());
    // The catalogue calls the shared HTTP abstraction directly. It shares the
    // transport itself with the resource search, not that module's request
    // helpers, so a change to those helpers cannot alter catalogue behaviour.
    let response = match transport.send(&request) {
        Ok(response) => response,
        Err(error) if transient_disconnect(&error) => transport
            .send(&request)
            .map_err(|error| CatalogError::new(error.code.as_code(), error.message))?,
        Err(error) => {
            return Err(CatalogError::new(error.code.as_code(), error.message));
        }
    };
    if !response.is_ok() {
        return Err(CatalogError::new(
            codes::BAD_STATUS,
            format!("VNDB 响应状态码 {}", response.status),
        ));
    }
    Ok(response.body)
}

/// One retry for a connection that closed during TLS setup or before a complete
/// response arrived. VNDB occasionally drops such a connection without an HTTP
/// answer. Certificate verification, DNS/HTTP failures and timeouts keep their
/// single-attempt outcome so a real configuration or upstream problem is not
/// hidden by a second request.
fn transient_disconnect(error: &TransportError) -> bool {
    if !matches!(
        error.code,
        TransportErrorCode::Tls | TransportErrorCode::Network
    ) {
        return false;
    }
    let message = error.message.to_ascii_lowercase();
    if message.contains("certificate")
        || message.contains("unknown issuer")
        || message.contains("cert verify")
    {
        return false;
    }
    [
        "unexpected end of file",
        "connection reset",
        "connection closed",
        "connection aborted",
        "broken pipe",
    ]
    .iter()
    .any(|marker| message.contains(marker))
}

fn record_from_value(value: &Value, prefer_thumbnail: bool) -> Option<CatalogRecord> {
    let id = value.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())?;

    let mut record = CatalogRecord::new(
        CatalogProvider::Vndb,
        id,
        title,
        format!("https://vndb.org/{id}"),
    );
    if let Some(alt) = value.get("alttitle").and_then(Value::as_str) {
        record.push_alias(alt);
    }
    if let Some(aliases) = value.get("aliases").and_then(Value::as_array) {
        for alias in aliases.iter().filter_map(Value::as_str) {
            record.push_alias(alias);
        }
    }
    let image = value.get("image");
    let cover = image
        .and_then(|image| {
            let primary = if prefer_thumbnail { "thumbnail" } else { "url" };
            let fallback = if prefer_thumbnail { "url" } else { "thumbnail" };
            image
                .get(primary)
                .and_then(Value::as_str)
                .filter(|url| !url.trim().is_empty())
                .or_else(|| image.get(fallback).and_then(Value::as_str))
        })
        .unwrap_or("")
        .trim();
    record.cover_url = cover.to_string();
    record.description = value
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    record.released = value
        .get("released")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    record.developer = value
        .get("developers")
        .and_then(Value::as_array)
        .and_then(|developers| {
            developers
                .iter()
                .filter_map(|developer| developer.get("name").and_then(Value::as_str))
                .map(str::trim)
                .find(|name| !name.is_empty())
        })
        .map(str::to_string);
    if let Some(tags) = value.get("tags").and_then(Value::as_array) {
        for tag in tags
            .iter()
            .filter_map(|tag| tag.get("name").and_then(Value::as_str))
        {
            record.push_tag(tag);
        }
    }
    Some(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::transport::{
        CannedTransport, HttpResponse, TransportError, TransportErrorCode,
    };
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct ScriptedTransport {
        outcomes: Mutex<VecDeque<Result<HttpResponse, TransportError>>>,
        attempts: Mutex<usize>,
    }

    impl ScriptedTransport {
        fn new(outcomes: impl IntoIterator<Item = Result<HttpResponse, TransportError>>) -> Self {
            Self {
                outcomes: Mutex::new(outcomes.into_iter().collect()),
                attempts: Mutex::new(0),
            }
        }

        fn attempts(&self) -> usize {
            *self.attempts.lock().expect("attempt count")
        }
    }

    impl HttpTransport for ScriptedTransport {
        fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            *self.attempts.lock().expect("attempt count") += 1;
            self.outcomes
                .lock()
                .expect("scripted outcomes")
                .pop_front()
                .expect("scripted transport ran out of outcomes")
        }
    }

    fn transport_error(
        code: TransportErrorCode,
        message: &str,
    ) -> Result<HttpResponse, TransportError> {
        Err(TransportError::new(code, message))
    }

    fn response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: VN_ENDPOINT.to_string(),
            content_type: "application/json".to_string(),
            body: body.to_string(),
        }
    }

    #[test]
    fn list_maps_the_documented_payload() {
        let transport = CannedTransport::new().with_response(
            VN_ENDPOINT,
            response(
                r#"{"more":true,"results":[{"id":"v11","title":"Fate/stay night","alttitle":null,
                "aliases":["fsn","フェイト／ステイナイト"],
                "image":{"url":"https://t.vndb.org/cv/71/89071.jpg","thumbnail":"https://t.vndb.org/cv.t/71/89071.jpg"},
                "developers":[{"id":"p6","name":"TYPE-MOON"}],"released":"2004-01-30",
                "description":"A Holy Grail War."}]}"#,
            ),
        );
        let page = list("Fate", 1, 20, &transport).expect("list parses");
        assert_eq!(page.provider, "vndb");
        assert!(page.has_more);
        assert_eq!(page.items.len(), 1);
        let record = &page.items[0];
        assert_eq!(record.id, "v11");
        assert_eq!(record.title, "Fate/stay night");
        assert_eq!(
            record.aliases,
            vec!["fsn".to_string(), "フェイト／ステイナイト".to_string()]
        );
        assert_eq!(record.cover_url, "https://t.vndb.org/cv.t/71/89071.jpg");
        assert_eq!(record.developer.as_deref(), Some("TYPE-MOON"));
        assert_eq!(record.released.as_deref(), Some("2004-01-30"));
        assert_eq!(record.source_url, "https://vndb.org/v11");
        assert!(
            record.tags.is_empty(),
            "the list fields do not request tags"
        );
    }

    #[test]
    fn cover_selection_preserves_detail_quality_and_handles_missing_thumbnail() {
        let value = json!({
            "id": "v11",
            "title": "Fate/stay night",
            "image": {"url": "full.jpg", "thumbnail": "small.jpg"},
        });
        assert_eq!(record_from_value(&value, true).unwrap().cover_url, "small.jpg");
        assert_eq!(record_from_value(&value, false).unwrap().cover_url, "full.jpg");

        let without_thumbnail = json!({
            "id": "v11",
            "title": "Fate/stay night",
            "image": {"url": "full.jpg"},
        });
        assert_eq!(
            record_from_value(&without_thumbnail, true).unwrap().cover_url,
            "full.jpg"
        );
    }

    #[test]
    fn list_without_keyword_omits_filters_to_walk_the_whole_database() {
        let transport = CannedTransport::new()
            .with_response(VN_ENDPOINT, response(r#"{"more":false,"results":[]}"#));
        let page = list("   ", 2, 50, &transport).expect("browse parses");
        assert!(page.items.is_empty());
        assert_eq!(page.page, 2);
        let sent = transport.requests.lock().expect("requests").clone();
        assert_eq!(sent.len(), 1);
        let body: Value =
            serde_json::from_str(sent[0].json_body.as_deref().expect("json body")).expect("json");
        assert!(
            body.get("filters").is_none(),
            "an unfiltered browse must not fabricate a date filter: {body}"
        );
        assert_eq!(body["page"], json!(2));
        assert_eq!(body["results"], json!(50));
        assert_eq!(body["sort"], json!("id"));
    }

    #[test]
    fn list_applies_the_search_filter() {
        let transport = CannedTransport::new()
            .with_response(VN_ENDPOINT, response(r#"{"more":false,"results":[]}"#));
        list("ATRI", 1, 20, &transport).expect("search parses");
        let sent = transport.requests.lock().expect("requests").clone();
        let body: Value =
            serde_json::from_str(sent[0].json_body.as_deref().expect("json body")).expect("json");
        assert_eq!(body["filters"], json!(["search", "=", "ATRI"]));
    }

    #[test]
    fn detail_reports_not_found_for_an_empty_result_set() {
        let transport = CannedTransport::new()
            .with_response(VN_ENDPOINT, response(r#"{"more":false,"results":[]}"#));
        let error = detail("v99999999", &transport).expect_err("missing entry fails");
        assert_eq!(error.code, codes::NOT_FOUND);
    }

    #[test]
    fn list_retries_one_transient_tls_eof_and_then_succeeds() {
        let transport = ScriptedTransport::new([
            transport_error(
                TransportErrorCode::Tls,
                "tls connection init failed: unexpected end of file",
            ),
            Ok(response(r#"{"more":false,"results":[]}"#)),
        ]);

        let page = list("CLANNAD", 1, 20, &transport).expect("retry succeeds");

        assert!(page.items.is_empty());
        assert_eq!(transport.attempts(), 2);
    }

    #[test]
    fn list_retries_each_transient_disconnect_message_once() {
        for message in [
            "connection reset by peer",
            "connection closed before message completed",
        ] {
            let transport = ScriptedTransport::new([
                transport_error(TransportErrorCode::Network, message),
                Ok(response(r#"{"more":false,"results":[]}"#)),
            ]);

            list("CLANNAD", 1, 20, &transport).expect("retry succeeds");

            assert_eq!(transport.attempts(), 2, "message: {message}");
        }
    }

    #[test]
    fn list_stops_after_two_persistent_transient_disconnects() {
        let transport = ScriptedTransport::new([
            transport_error(
                TransportErrorCode::Tls,
                "tls connection init failed: unexpected end of file",
            ),
            transport_error(
                TransportErrorCode::Tls,
                "tls connection init failed: unexpected end of file",
            ),
        ]);

        let error = list("CLANNAD", 1, 20, &transport).expect_err("second disconnect fails");

        assert_eq!(error.code, codes::TLS);
        assert_eq!(transport.attempts(), 2);
    }

    #[test]
    fn list_does_not_retry_certificate_verification_failure() {
        let transport = ScriptedTransport::new([transport_error(
            TransportErrorCode::Tls,
            "invalid peer certificate: UnknownIssuer",
        )]);

        let error = list("CLANNAD", 1, 20, &transport).expect_err("certificate failure fails");

        assert_eq!(error.code, codes::TLS);
        assert_eq!(transport.attempts(), 1);
    }

    #[test]
    fn list_does_not_retry_an_http_business_status() {
        let transport = ScriptedTransport::new([Ok(HttpResponse {
            status: 429,
            final_url: VN_ENDPOINT.to_string(),
            content_type: "application/json".to_string(),
            body: r#"{"error":"rate limited"}"#.to_string(),
        })]);

        let error = list("CLANNAD", 1, 20, &transport).expect_err("HTTP 429 fails");

        assert_eq!(error.code, codes::BAD_STATUS);
        assert_eq!(transport.attempts(), 1);
    }
}
