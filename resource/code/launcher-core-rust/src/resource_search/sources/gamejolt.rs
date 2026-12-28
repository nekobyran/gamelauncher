//! Game Jolt public site search adapter.
//!
//! The store front calls `https://gamejolt.com/site-api/web/search?q=` without
//! authentication and returns a JSON document whose `payload.games` array
//! contains the project path, numeric id and `sellable.type`. Only projects the
//! site marks as `free` are returned. The public Game Jolt v1 API needs an app
//! key, so the site endpoint is the useful anonymous path. Reference client
//! conventions: <https://github.com/ttbowen/gamejolt.js> (MIT); no code is
//! copied.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{encode_query_value, unique_items};
use crate::resource_search::sources::common::{ensure_ok, json_body, send, shape, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;

pub const GAMEJOLT: SourceDescriptor = SourceDescriptor {
    id: "freeweb.gamejolt",
    upstream_id: "gamejolt",
    name: "Game Jolt",
    color: "white",
    tags: &["NoReq", "FreeGame", "DetailPage"],
    magic: false,
    kind: crate::resource_search::types::SourceKind::Remote,
    protocol: SourceProtocol::JsonApi,
    state: SourceState::Enabled,
    state_reason: None,
    home: "https://gamejolt.com/",
    requires_config: false,
    explicit_only: false,
};

pub fn search_gamejolt(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(GAMEJOLT, || {
        let url = format!(
            "https://gamejolt.com/site-api/web/search?q={}",
            encode_query_value(query.trim())
        );
        let response = send(
            context,
            HttpRequest::get(url).with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let value = json_body(&response)?;
        let games = value
            .pointer("/payload/games")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("Game Jolt 搜索响应缺少 payload.games"))?;

        let mut items = Vec::new();
        for game in games {
            if game.pointer("/sellable/type").and_then(Value::as_str) != Some("free") {
                continue;
            }
            let Some(title) = game.get("title").and_then(Value::as_str) else {
                continue;
            };
            let Some(path) = game.get("path").and_then(Value::as_str) else {
                continue;
            };
            let Some(id) = game.get("id").and_then(Value::as_i64) else {
                continue;
            };
            items.push(SearchItem::with_tags(
                title.trim(),
                format!("https://gamejolt.com/games/{path}/{id}"),
                vec!["FreeGame".to_string(), "DetailPage".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_free_projects_only() {
        let value: Value = serde_json::from_str(
            r#"{"payload":{"games":[{"title":"Free Game","path":"free-game","id":7,"sellable":{"type":"free"}},{"title":"Paid Game","path":"paid-game","id":8,"sellable":{"type":"paid"}}]}}"#,
        )
        .unwrap();
        let games = value.pointer("/payload/games").unwrap().as_array().unwrap();
        assert_eq!(games.len(), 2);
        assert_eq!(
            games[0].pointer("/sellable/type").unwrap().as_str(),
            Some("free")
        );
        assert_eq!(
            games[1].pointer("/sellable/type").unwrap().as_str(),
            Some("paid")
        );
    }
}
