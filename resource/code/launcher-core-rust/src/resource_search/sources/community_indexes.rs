//! Community game indexes that are not WordPress sites.
//!
//! Endpoint semantics were checked against the public implementations:
//! - `luotianyou1234-beep/steamdl` (AGPL-3.0) for steamdownload.cn
//! - `Leivysallia/nyaa-rss` (MIT) for Sukebei RSS item fields
//! - Yohe's public Typecho search RSS at `/feed/search/{keyword}/`
//!
//! SteamDownload items are detail pages; they may expose a magnet or a netdisk
//! link but are not HTTP game archives. Sukebei items are BT view pages.
//! `xml_index` targets `<entry><url>` indexes, so the RSS parser below stays
//! local and uses the existing `regex` dependency.

use super::common::{ensure_ok, json_body, parse, remote, send, shape, timed};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_path_segment, encode_query_value, host_of, resolve_url, title_matches,
    unique_items,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    codes, SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const STEAMDOWNLOAD: SourceDescriptor = remote(
    "community.steamdownload",
    "community_indexes.rs",
    "Steam图书馆",
    "lime",
    &["NoReq", "DetailPage"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://steamdownload.cn/",
);

pub const SUKEBEI_GAMES: SourceDescriptor = remote(
    "community.sukebei-games",
    "community_indexes.rs",
    "Sukebei Games",
    "white",
    &["NoReq", "BTmag", "Torrent"],
    false,
    SourceProtocol::XmlIndex,
    SourceState::Enabled,
    None,
    // sukebei.nyaa.si drops the TLS handshake; the canonical nyaa.land network
    // serves the same Sukebei index on sukebei.nyaa.net.
    "https://sukebei.nyaa.net/",
);

pub const YOHE: SourceDescriptor = remote(
    "community.yohe",
    "community_indexes.rs",
    "柚盒",
    "white",
    &["Rep", "DetailPage"],
    false,
    SourceProtocol::XmlIndex,
    SourceState::Enabled,
    None,
    "https://yohe.one/",
);

pub const SOURCES: &[SourceDescriptor] = &[STEAMDOWNLOAD, SUKEBEI_GAMES, YOHE];

const UNKNOWN: SourceDescriptor = remote(
    "community.indexes.unknown",
    "community_indexes.rs",
    "unknown",
    "red",
    &[],
    false,
    SourceProtocol::JsonApi,
    SourceState::Disabled,
    None,
    "",
);

const SUKEBEI_GAMES_CATEGORY: &str = "1_3";

fn steamdownload_name(entry: &Value) -> String {
    let mut parts = Vec::new();
    for key in ["nameCn", "nameEn", "nameJa"] {
        if let Some(value) = entry.get(key).and_then(Value::as_str) {
            let value = decode_html_text(value);
            if !value.is_empty() && !parts.iter().any(|part| part == &value) {
                parts.push(value);
            }
        }
    }
    if parts.is_empty() {
        if let Some(value) = entry.get("name").and_then(Value::as_str) {
            let value = decode_html_text(value);
            if !value.is_empty() {
                parts.push(value);
            }
        }
    }
    parts.join(" / ")
}

fn push_tag(tags: &mut Vec<String>, value: Option<&str>, prefix: &str) {
    let Some(value) = value.map(str::trim) else {
        return;
    };
    if value.is_empty() {
        return;
    }
    let tag = if prefix.is_empty() {
        value.to_string()
    } else {
        format!("{prefix}:{value}")
    };
    tags.push(tag);
}

pub fn search_steamdownload(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(STEAMDOWNLOAD, || {
        let endpoint = format!(
            "https://steamdownload.cn/api/games?q={}&page=1&size=40",
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let entries = json
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("Steam图书馆 返回异常：缺少 items 数组"))?;

        let mut items = Vec::new();
        for entry in entries {
            let Some(id) = entry.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let name = steamdownload_name(entry);
            if name.is_empty() || !title_matches(&name, query) {
                continue;
            }
            let mut tags = vec!["DetailPage".to_string()];
            push_tag(&mut tags, entry.get("category").and_then(Value::as_str), "");
            push_tag(
                &mut tags,
                entry.get("source").and_then(Value::as_str),
                "source",
            );
            push_tag(
                &mut tags,
                entry.get("sizeText").and_then(Value::as_str),
                "size",
            );
            if let Some(seeds) = entry.get("seeds").and_then(Value::as_u64) {
                tags.push(format!("seeds:{seeds}"));
            }
            if entry.get("magnet").and_then(Value::as_str).is_some()
                || entry.get("torrentUrl").and_then(Value::as_str).is_some()
            {
                tags.push("BTmag".to_string());
            }
            items.push(SearchItem::with_tags(
                name,
                format!("https://steamdownload.cn/game/{id}"),
                tags,
            ));
        }
        Ok(unique_items(items))
    })
}

fn rss_items_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?s)<item>(.*?)</item>").expect("rss item pattern"))
}

fn rss_title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?s)<title>(.*?)</title>").expect("rss title pattern"))
}

fn rss_guid_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?s)<guid[^>]*>(.*?)</guid>").expect("rss guid pattern"))
}

fn rss_link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?s)<link>(.*?)</link>").expect("rss link pattern"))
}

fn rss_category_id_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?s)<nyaa:categoryId>(.*?)</nyaa:categoryId>")
            .expect("rss category id pattern")
    })
}

fn rss_category_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?s)<nyaa:category>(.*?)</nyaa:category>").expect("rss category pattern")
    })
}

fn rss_size_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r"(?s)<nyaa:size>(.*?)</nyaa:size>").expect("rss size pattern"))
}

fn rss_seeders_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?s)<nyaa:seeders>(.*?)</nyaa:seeders>").expect("rss seeders pattern")
    })
}

fn rss_tag(body: &str, pattern: &Regex) -> Option<String> {
    let raw = pattern.captures(body)?.get(1)?.as_str().trim();
    let raw = raw
        .strip_prefix("<![CDATA[")
        .and_then(|value| value.strip_suffix("]]>"))
        .unwrap_or(raw);
    let value = decode_html_text(raw);
    (!value.is_empty()).then_some(value)
}

fn view_url(body: &str) -> Option<String> {
    if let Some(guid) = rss_tag(body, rss_guid_pattern()) {
        let url = resolve_url(SUKEBEI_GAMES.home, &guid);
        if url.contains("/view/") && host_of(&url) == host_of(SUKEBEI_GAMES.home) {
            return Some(url);
        }
    }
    let link = rss_tag(body, rss_link_pattern())?;
    let id = link.rsplit('/').next()?.strip_suffix(".torrent")?.trim();
    (!id.is_empty()).then(|| format!("{}view/{id}", SUKEBEI_GAMES.home))
}

pub fn search_sukebei_games(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(SUKEBEI_GAMES, || {
        let endpoint = format!(
            "{}?page=rss&q={}&c={SUKEBEI_GAMES_CATEGORY}",
            SUKEBEI_GAMES.home,
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        if !response.body.contains("<rss") && !response.body.contains("<channel") {
            return Err(parse("Sukebei 返回非 RSS 内容"));
        }

        let mut items = Vec::new();
        for capture in rss_items_pattern().captures_iter(&response.body) {
            let body = &capture[1];
            let category_id = rss_tag(body, rss_category_id_pattern()).unwrap_or_default();
            if category_id != SUKEBEI_GAMES_CATEGORY {
                continue;
            }
            let Some(title) = rss_tag(body, rss_title_pattern()) else {
                continue;
            };
            if !title_matches(&title, query) {
                continue;
            }
            let Some(url) = view_url(body) else {
                continue;
            };
            let mut tags = vec!["BTmag".to_string(), "Torrent".to_string()];
            tags.push(category_id);
            if let Some(category) = rss_tag(body, rss_category_pattern()) {
                tags.push(category);
            }
            if let Some(size) = rss_tag(body, rss_size_pattern()) {
                tags.push(format!("size:{size}"));
            }
            if let Some(seeders) = rss_tag(body, rss_seeders_pattern()) {
                tags.push(format!("seeders:{seeders}"));
            }
            items.push(SearchItem::with_tags(title, url, tags));
        }
        Ok(unique_items(items))
    })
}

pub fn search_yohe(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(YOHE, || {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }

        let endpoint = format!("{}feed/search/{}/", YOHE.home, encode_path_segment(keyword));
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        if !response.body.contains("<rss") && !response.body.contains("<channel") {
            return Err(parse("柚盒 返回非 RSS 内容"));
        }

        let mut items = Vec::new();
        for capture in rss_items_pattern().captures_iter(&response.body) {
            let body = &capture[1];
            let Some(title) = rss_tag(body, rss_title_pattern()) else {
                continue;
            };
            if !title_matches(&title, keyword) {
                continue;
            }
            let Some(url) = rss_tag(body, rss_link_pattern()) else {
                continue;
            };
            if host_of(&url) != host_of(YOHE.home) || !url.starts_with("https://yohe.one/game/") {
                continue;
            }
            items.push(SearchItem::with_tags(
                title,
                url,
                vec!["DetailPage".to_string(), "Rep".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

pub fn search(id: &str, query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    if id == STEAMDOWNLOAD.id {
        return search_steamdownload(query, context);
    }
    if id == SUKEBEI_GAMES.id {
        return search_sukebei_games(query, context);
    }
    if id == YOHE.id {
        return search_yohe(query, context);
    }
    SourceSearchResult::failed(
        UNKNOWN,
        codes::UNKNOWN_SOURCE,
        format!("未知社区索引源：{id}"),
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn yohe_uses_shared_canonical_title_filter_on_public_search_rss() {
        let endpoint = "https://yohe.one/feed/search/CLANNAD/";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "application/rss+xml".into(),
                body: r#"<?xml version="1.0"?><rss><channel>
                    <item><title>【PC+ONS】CLANNAD</title><link>https://yohe.one/game/10.html</link></item>
                    <item><title>planetarian</title><link>https://yohe.one/game/38.html</link></item>
                    <item><title>【PC】CLANNAD:光見守る坂道で</title><link>https://yohe.one/game/81.html</link></item>
                    <item><title>off-site</title><link>https://example.test/game/1.html</link></item>
                </channel></rss>"#
                    .into(),
            },
        );
        let config = SearchConfig::default();
        let result = search_yohe("CLANNAD", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        // The shared canonical policy removes only known platform groups.
        // `PC+ONS` is not a known platform label, so the first item does not
        // match `CLANNAD`; the `PC`-only group does.
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].url, "https://yohe.one/game/81.html");
        assert_eq!(result.items[0].name, "【PC】CLANNAD:光見守る坂道で");
        assert!(result.items[0].tags.contains(&"Rep".to_string()));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests[0].url, endpoint);
    }
}
