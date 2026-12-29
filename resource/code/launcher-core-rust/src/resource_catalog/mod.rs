//! Local Rust resource catalogue over VNDB and DLsite.
//!
//! This module owns the typed catalogue API: argument parsing, provider
//! dispatch and the record/page types. The providers ([`vndb`], [`dlsite`])
//! issue the real requests.
//!
//! The central resource dispatcher publishes this API as the `catalog.*`
//! operations and owns the single request/response envelope:
//!
//! ```text
//! catalog.providers  -> providers_json()
//! catalog.list       { provider, query, page, limit, site?, originalCovers? } -> parse_list + list
//! catalog.detail     { provider, id, site? }                 -> DetailRequest::parse + detail
//! ```
//!
//! `list` and `detail` return the typed [`CatalogPage`] / [`CatalogRecord`], or a
//! [`CatalogError`] the dispatcher maps onto its own failure channel.

pub mod dlsite;
pub mod nextmoe;
pub mod types;
pub mod vndb;

pub use crate::resource_catalog::types::CatalogError;
use crate::resource_catalog::types::{
    codes, normalize_limit, normalize_page, CatalogPage, CatalogProvider, CatalogRecord,
    CATALOG_SCHEMA,
};
use crate::resource_search::transport::HttpTransport;
use serde_json::{json, Map, Value};

/// Provider ids this catalogue serves, in listing order.
pub fn provider_ids() -> Vec<&'static str> {
    CatalogProvider::ALL
        .iter()
        .map(|provider| provider.id())
        .collect()
}

/// `resourceCatalog.providers` payload for the UI.
pub fn providers_json() -> Value {
    let providers: Vec<Value> = CatalogProvider::ALL
        .iter()
        .map(|provider| {
            json!({
                "id": provider.id(),
                "label": provider.label(),
                "home": provider.home(),
            })
        })
        .collect();
    json!({
        "schema": CATALOG_SCHEMA,
        "providers": providers,
    })
}

/// Parsed `resourceCatalog.list` arguments.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListRequest {
    pub provider: CatalogProvider,
    pub query: String,
    pub page: u32,
    pub limit: u32,
    /// Opt in only when the client decodes covers at its own display width.
    pub original_covers: bool,
    /// Only meaningful for DLsite; other providers ignore it.
    pub site: String,
    pub tag_id: Option<String>,
}

/// Parsed `resourceCatalog.detail` arguments.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetailRequest {
    pub provider: CatalogProvider,
    pub id: String,
    pub site: String,
}

fn provider_from(arguments: &Map<String, Value>) -> Result<CatalogProvider, CatalogError> {
    let raw = arguments
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(|| CatalogError::new(codes::INVALID_ARGUMENT, "缺少 provider 参数"))?;
    CatalogProvider::from_id(raw).ok_or_else(|| {
        CatalogError::new(
            codes::UNKNOWN_PROVIDER,
            format!("未知资源库 {raw}，支持：{}", provider_ids().join(", ")),
        )
    })
}

pub fn parse_list(arguments: &Map<String, Value>) -> Result<ListRequest, CatalogError> {
    let provider = provider_from(arguments)?;
    Ok(ListRequest {
        provider,
        original_covers: arguments.get("originalCovers").and_then(Value::as_bool).unwrap_or(false),
        query: arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        page: normalize_page(
            arguments
                .get("page")
                .and_then(Value::as_u64)
                .map(|value| value as u32),
        ),
        limit: normalize_limit(
            arguments
                .get("limit")
                .and_then(Value::as_u64)
                .map(|value| value as u32),
        ),
        tag_id: arguments
            .get("tagId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string),
        site: arguments
            .get("site")
            .and_then(Value::as_str)
            .unwrap_or(dlsite::DEFAULT_SITE)
            .trim()
            .to_string(),
    })
}

impl DetailRequest {
    pub fn parse(arguments: &Map<String, Value>) -> Result<Self, CatalogError> {
        let provider = provider_from(arguments)?;
        let id = arguments
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| CatalogError::new(codes::INVALID_ARGUMENT, "缺少 id 参数"))?;
        Ok(Self {
            provider,
            id: id.to_string(),
            site: arguments
                .get("site")
                .and_then(Value::as_str)
                .unwrap_or(dlsite::DEFAULT_SITE)
                .trim()
                .to_string(),
        })
    }
}

/// One remote page. The provider module owns the request and the parse.
pub fn list(
    request: &ListRequest,
    transport: &dyn HttpTransport,
) -> Result<CatalogPage, CatalogError> {
    match request.provider {
        CatalogProvider::Vndb => vndb::list_with_cover_size(
            &request.query, request.page, request.limit, request.original_covers, transport,
        ),
        CatalogProvider::Nextmoe => nextmoe::list(
            &request.query,
            request.page,
            request.limit,
            request.tag_id.as_deref(),
            transport,
        ),
        CatalogProvider::Dlsite => dlsite::list(
            &request.query,
            request.page,
            request.limit,
            &request.site,
            transport,
        ),
    }
}

/// One remote detail lookup.
pub fn detail(
    request: &DetailRequest,
    transport: &dyn HttpTransport,
) -> Result<CatalogRecord, CatalogError> {
    match request.provider {
        CatalogProvider::Vndb => vndb::detail(&request.id, transport),
        CatalogProvider::Dlsite => dlsite::detail(&request.id, &request.site, transport),
        CatalogProvider::Nextmoe => nextmoe::detail(&request.id, transport),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn arguments(pairs: &[(&str, Value)]) -> Map<String, Value> {
        let mut map = Map::new();
        for (key, value) in pairs {
            map.insert((*key).to_string(), value.clone());
        }
        map
    }

    #[test]
    fn list_arguments_default_and_clamp() {
        let parsed = parse_list(&arguments(&[("provider", json!("vndb"))])).expect("parses");
        assert_eq!(parsed.query, "");
        assert_eq!(parsed.page, 1);
        assert_eq!(parsed.limit, types::DEFAULT_PAGE_LIMIT);
        assert_eq!(parsed.site, "maniax");

        let clamped = parse_list(&arguments(&[
            ("provider", json!("DLsite")),
            ("query", json!("  CLANNAD  ")),
            ("page", json!(0)),
            ("limit", json!(9000)),
        ]))
        .expect("parses");
        assert_eq!(clamped.provider, CatalogProvider::Dlsite);
        assert_eq!(clamped.query, "CLANNAD");
        assert_eq!(clamped.page, 1);
        assert_eq!(clamped.limit, types::MAX_PAGE_LIMIT);
    }

    #[test]
    fn unknown_provider_is_reported_not_guessed() {
        let error = parse_list(&arguments(&[("provider", json!("imdb"))])).expect_err("rejects");
        assert_eq!(error.code, codes::UNKNOWN_PROVIDER);
        let missing = parse_list(&Map::new()).expect_err("rejects");
        assert_eq!(missing.code, codes::INVALID_ARGUMENT);
    }

    #[test]
    fn detail_requires_an_id() {
        let error =
            DetailRequest::parse(&arguments(&[("provider", json!("vndb"))])).expect_err("rejects");
        assert_eq!(error.code, codes::INVALID_ARGUMENT);
    }

    #[test]
    fn typed_list_dispatches_to_the_named_provider() {
        let transport = CannedTransport::new().with_response(
            vndb::VN_ENDPOINT,
            HttpResponse {
                status: 200,
                final_url: vndb::VN_ENDPOINT.to_string(),
                content_type: "application/json".to_string(),
                body: r#"{"more":false,"results":[{"id":"v11","title":"Fate/stay night","aliases":["fsn"]}]}"#.to_string(),
            },
        );
        let request = parse_list(&arguments(&[
            ("provider", json!("vndb")),
            ("query", json!("Fate")),
        ]))
        .expect("parses");
        let page = list(&request, &transport).expect("page");
        assert_eq!(page.schema, CATALOG_SCHEMA);
        assert_eq!(page.provider, "vndb");
        assert_eq!(page.items[0].id, "v11");
        assert_eq!(page.items[0].aliases, vec!["fsn".to_string()]);
    }

    #[test]
    fn typed_list_keeps_a_provider_failure_as_the_catalogue_error() {
        let transport = CannedTransport::new().with_error(
            vndb::VN_ENDPOINT,
            crate::resource_search::transport::TransportError::new(
                crate::resource_search::transport::TransportErrorCode::Timeout,
                "no answer",
            ),
        );
        let request = parse_list(&arguments(&[
            ("provider", json!("vndb")),
            ("query", json!("ATRI")),
        ]))
        .expect("parses");
        let error = list(&request, &transport).expect_err("timeout propagates");
        assert_eq!(error.code, codes::TIMEOUT);
    }

    #[test]
    fn typed_detail_dispatches_to_the_named_provider() {
        let transport = CannedTransport::new().with_response(
            vndb::VN_ENDPOINT,
            HttpResponse {
                status: 200,
                final_url: vndb::VN_ENDPOINT.to_string(),
                content_type: "application/json".to_string(),
                body: r#"{"more":false,"results":[{"id":"v11","title":"Fate/stay night"}]}"#
                    .to_string(),
            },
        );
        let request = DetailRequest::parse(&arguments(&[
            ("provider", json!("vndb")),
            ("id", json!("v11")),
        ]))
        .expect("parses");
        let record = detail(&request, &transport).expect("record");
        assert_eq!(record.id, "v11");
        assert_eq!(record.title, "Fate/stay night");
    }

    #[test]
    fn providers_json_lists_both_providers() {
        let value = providers_json();
        assert_eq!(value["providers"][0]["id"], json!("vndb"));
        assert_eq!(value["providers"][1]["id"], json!("dlsite"));
    }
}
