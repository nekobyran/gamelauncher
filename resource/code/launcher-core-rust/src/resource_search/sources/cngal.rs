//! CnGal official public search adapter.
//!
//! CnGal exposes an anonymous OpenAPI endpoint under `api.cngal.org`. The
//! `Types=Game` filter keeps only works, and each hit maps to the canonical
//! `https://www.cngal.org/entries/index/<id>` page. API documentation and site
//! source: <https://github.com/CnGal/CnGalWebSite> (MIT). Python client
//! reference: <https://github.com/LaoshuBaby/python-cngal> (MIT). No code is
//! copied.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{encode_query_value, unique_items};
use crate::resource_search::sources::common::{ensure_ok, json_body, send, shape, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;

pub const CNGAL: SourceDescriptor = SourceDescriptor {
    id: "freeweb.cngal",
    upstream_id: "cngal",
    name: "CnGal",
    color: "white",
    tags: &["NoReq", "OfficialPage", "GameDB"],
    magic: false,
    kind: crate::resource_search::types::SourceKind::Remote,
    protocol: SourceProtocol::JsonApi,
    state: SourceState::Enabled,
    state_reason: None,
    home: "https://www.cngal.org/",
    requires_config: false,
    explicit_only: false,
};

pub fn search_cngal(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(CNGAL, || {
        let url = format!(
            "https://api.cngal.org/api/home/Search?Text={}&Types=Game&Page=1",
            encode_query_value(query.trim())
        );
        let response = send(
            context,
            HttpRequest::get(url).with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let value = json_body(&response)?;
        let rows = value
            .pointer("/pagedResultDto/data")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("CnGal 搜索响应缺少 pagedResultDto.data"))?;

        let mut items = Vec::new();
        for row in rows {
            let Some(entry) = row.get("entry").filter(|entry| !entry.is_null()) else {
                continue;
            };
            if entry.get("type").and_then(Value::as_str) != Some("Game") {
                continue;
            }
            let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            items.push(SearchItem::with_tags(
                name.trim(),
                format!("https://www.cngal.org/entries/index/{id}"),
                vec!["OfficialPage".to_string(), "GameDB".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_game_entries_only() {
        let value: Value = serde_json::from_str(
            r#"{"pagedResultDto":{"data":[{"entry":{"id":6150,"type":"Game","name":"中国式地雷女"}},{"entry":null},{"entry":{"id":7,"type":"ProductionGroup","name":"group"}}]}}"#,
        )
        .unwrap();
        let rows = value
            .pointer("/pagedResultDto/data")
            .unwrap()
            .as_array()
            .unwrap();
        let games: Vec<_> = rows
            .iter()
            .filter_map(|row| row.get("entry").filter(|entry| !entry.is_null()))
            .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("Game"))
            .collect();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].get("id").unwrap().as_i64(), Some(6150));
    }
}
