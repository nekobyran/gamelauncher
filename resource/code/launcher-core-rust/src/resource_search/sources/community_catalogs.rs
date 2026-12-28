//! Community game catalogue searches with stable public detail pages.
//!
//! The launcher opens each site's game detail page in the browser.

use super::common::{ensure_ok, html_body, json_body, remote, send, shape, timed};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_path_segment, encode_query_value, resolve_url, title_matches,
    unique_items, TitleMatcher,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const UPSTREAM_ID: &str = "community_catalogs.rs";

pub const GALGAMEBOX: SourceDescriptor = remote(
    "community.galgamebox",
    UPSTREAM_ID,
    "GalgameBox",
    "lime",
    &["Login", "DetailPage"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://galgamebox.com/",
);

pub const GALGAME_ZONE: SourceDescriptor = remote(
    "community.galgame-zone",
    UPSTREAM_ID,
    "Gal领域",
    "lime",
    &["DetailPage"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://galgame.zone/",
);

pub const HIKARINAGI: SourceDescriptor = remote(
    "community.hikarinagi",
    UPSTREAM_ID,
    "Hikarinagi",
    "lime",
    &["DetailPage"],
    false,
    SourceProtocol::HtmlRegex,
    SourceState::Enabled,
    None,
    "https://www.hikarinagi.org/",
);

pub const YOUYING: SourceDescriptor = remote(
    "community.youying",
    UPSTREAM_ID,
    "游映",
    "lime",
    &["DetailPage"],
    false,
    SourceProtocol::HtmlRegex,
    SourceState::Enabled,
    None,
    "https://gal.zhoumocloud.com/",
);

pub fn search_hikarinagi(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_game_links(HIKARINAGI, "search", "/galgames/", query, context)
}

pub fn search_youying(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_game_links(YOUYING, "", "/game/", query, context)
}

fn search_game_links(
    descriptor: SourceDescriptor,
    search_path: &str,
    detail_prefix: &str,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    static LINKS: OnceLock<Regex> = OnceLock::new();
    timed(descriptor, || {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let endpoint = format!(
            "{}{search_path}?q={}",
            descriptor.home,
            encode_query_value(keyword)
        );
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;
        let links = LINKS.get_or_init(|| {
            Regex::new(r#"(?is)<a\b[^>]*\s+href\s*=\s*["'](/[^"']+)["'][^>]*>(.*?)</a\s*>"#)
                .expect("game catalogue link")
        });
        let matcher = TitleMatcher::new([keyword]);
        let items = links
            .captures_iter(&html)
            .filter_map(|link| {
                let path = &link[1];
                let id = path.strip_prefix(detail_prefix)?;
                if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let title = decode_html_text(&link[2]);
                matcher.matches_any(&title).then(|| {
                    SearchItem::with_tags(
                        title,
                        resolve_url(descriptor.home, path),
                        vec!["DetailPage".into()],
                    )
                })
            })
            .collect();
        Ok(unique_items(items))
    })
}

fn alias_tags(name: &str, aliases: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut tags = Vec::new();
    for alias in aliases {
        let alias = alias.trim();
        if alias.is_empty() || alias.eq_ignore_ascii_case(name) {
            continue;
        }
        let tag = format!("别名: {alias}");
        if tags.contains(&tag) {
            continue;
        }
        tags.push(tag);
        if tags.len() == 2 {
            break;
        }
    }
    tags
}

fn is_adult_rating(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "r18" | "adult" | "18+"
    )
}

pub fn search_galgamebox(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(GALGAMEBOX, || {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }

        let response = send(
            context,
            HttpRequest::get(format!(
                "https://galgamebox.com/api/games?title={}&limit=20",
                encode_query_value(keyword)
            ))
            .with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let games = json
            .pointer("/data/games")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("GalgameBox 搜索响应缺少 data.games"))?;

        let mut items = Vec::new();
        for game in games {
            let Some(name) = game
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let Some(unique_id) = game
                .get("uniqueId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };

            let aliases: Vec<String> = game
                .get("altNames")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            if !title_matches(name, keyword)
                && !aliases.iter().any(|alias| title_matches(alias, keyword))
            {
                continue;
            }

            let mut tags = vec!["DetailPage".to_string(), "Login".to_string()];
            if game.get("isNsfw").and_then(Value::as_bool) == Some(true) {
                tags.push("NSFW".to_string());
            }
            tags.extend(alias_tags(name, aliases));
            items.push(SearchItem::with_tags(
                name.to_string(),
                format!(
                    "https://galgamebox.com/game/{}",
                    encode_path_segment(unique_id)
                ),
                tags,
            ));
        }
        Ok(unique_items(items))
    })
}

fn galgame_zone_aliases(entry: &Value) -> Vec<String> {
    entry
        .pointer("/highlightResult/alias/value")
        .and_then(Value::as_str)
        .map(|raw| {
            decode_html_text(raw)
                .split([',', '，'])
                .map(str::trim)
                .filter(|alias| !alias.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn search_galgame_zone(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(GALGAME_ZONE, || {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }

        let response = send(
            context,
            HttpRequest::get(format!(
                "https://galgame.zone/api/search?q={}",
                encode_query_value(keyword)
            ))
            .with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let results = json
            .get("results")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("Gal领域 搜索响应缺少 results"))?;

        let mut items = Vec::new();
        for entry in results {
            let Some(game) = entry.get("game") else {
                continue;
            };
            let Some(name) = game
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let Some(id) = game
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };

            let aliases = galgame_zone_aliases(entry);
            if !title_matches(name, keyword)
                && !aliases.iter().any(|alias| title_matches(alias, keyword))
            {
                continue;
            }

            let mut tags = vec!["DetailPage".to_string()];
            if game
                .get("ageRating")
                .and_then(Value::as_str)
                .is_some_and(is_adult_rating)
            {
                tags.push("NSFW".to_string());
            }
            tags.extend(alias_tags(name, aliases));
            items.push(SearchItem::with_tags(
                name.to_string(),
                format!("https://galgame.zone/games/{}", encode_path_segment(id)),
                tags,
            ));
        }
        Ok(unique_items(items))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn json_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn galgamebox_uses_title_filter_and_detail_routes() {
        let endpoint = "https://galgamebox.com/api/games?title=CLANNAD&limit=20";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(
                r#"{"data":{"games":[
                    {"name":"Clannad: 光芒守护的小镇","uniqueId":"tm9r3py9","altNames":["CLANNAD - 被光守望着的坡道"],"isNsfw":false},
                    {"name":"CLANNAD","uniqueId":"g43qpoxx","altNames":["CLANNAD","クラナド","团子大家族"],"isNsfw":false}
                ],"total":2}}"#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_galgamebox("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[1].url, "https://galgamebox.com/game/g43qpoxx");
        assert!(result.items[1].tags.contains(&"DetailPage".to_string()));
        assert!(result.items[1].tags.contains(&"Login".to_string()));
        assert!(result.items[1].tags.contains(&"别名: クラナド".to_string()));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests[0].url, endpoint);
    }

    #[test]
    fn galgamebox_keeps_chinese_title_and_nsfw_marker() {
        let endpoint = "https://galgamebox.com/api/games?title=%E5%8D%83%E6%81%8B&limit=20";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(
                r#"{"data":{"games":[{"name":"千恋＊万花","uniqueId":"f8wuh9vj","altNames":["Senren＊Banka"],"isNsfw":true}],"total":1}}"#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_galgamebox("千恋", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].name, "千恋＊万花");
        assert!(result.items[0].tags.contains(&"NSFW".to_string()));
        assert!(result.items[0]
            .tags
            .contains(&"别名: Senren＊Banka".to_string()));
    }

    #[test]
    fn galgame_zone_filters_fuzzy_results_and_keeps_alias_hits() {
        let endpoint = "https://galgame.zone/api/search?q=CLANNAD";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(
                r#"{"results":[
                    {"game":{"id":"zone-a","name":"CLANNAD-HD","ageRating":"all"}},
                    {"game":{"id":"zone-x","name":"Unrelated","ageRating":"all"}},
                    {"game":{"id":"zone-b","name":"CLANNAD-被光守望着的坡道","ageRating":"r18"},
                     "highlightResult":{"alias":{"value":"<em>CLANNAD</em>-光見守る坂道で,CLANNAD Side Stories"}}}
                ],"total":3,"hasMore":false}"#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_galgame_zone("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].url, "https://galgame.zone/games/zone-a");
        assert_eq!(result.items[1].url, "https://galgame.zone/games/zone-b");
        assert!(result.items[1].tags.contains(&"NSFW".to_string()));
        assert!(result.items[1]
            .tags
            .contains(&"别名: CLANNAD-光見守る坂道で".to_string()));
    }

    #[test]
    fn galgame_zone_keeps_alias_only_chinese_hit() {
        let endpoint = "https://galgame.zone/api/search?q=%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(
                r#"{"results":[
                    {"game":{"id":"zone-c","name":"千恋万花","ageRating":"r18"}},
                    {"game":{"id":"zone-x","name":"莉琉花点缀万千夜色","ageRating":"r18"}},
                    {"game":{"id":"zone-d","name":"Senren Banka","ageRating":"all"},
                     "highlightResult":{"alias":{"value":"千恋＊万花,Senren＊Banka"}}}
                ],"total":3,"hasMore":false}"#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_galgame_zone("千恋万花", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].name, "千恋万花");
        assert_eq!(result.items[1].name, "Senren Banka");
        assert!(result.items[1]
            .tags
            .contains(&"别名: 千恋＊万花".to_string()));
    }
}
