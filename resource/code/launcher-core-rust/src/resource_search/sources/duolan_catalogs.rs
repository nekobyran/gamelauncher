//! Public catalogue contracts observed on Shionlib and NekoGAL.

use super::common::{ensure_ok, html_body, json_body, send, shape, timed, SourceOutcome};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, origin_of, resolve_url, title_matches, unique_items,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{SearchItem, SourceDescriptor, SourceSearchResult};
use regex::Regex;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SHARES_URL: &str =
    "https://pan.nekogal.top/api/v4/user/shares/1ZUd?page_size=50&order_direction=desc";

pub(super) struct CachedShares {
    fetched_at: Instant,
    entries: Vec<SearchItem>,
}

pub(super) fn search_shionlib(
    descriptor: SourceDescriptor,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(descriptor, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://shionlib.com/zh/search?q={}",
                encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        Ok(shionlib_items(&html_body(&response)?, query))
    })
}

pub(super) fn search_nekogal_site(
    descriptor: SourceDescriptor,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(descriptor, || {
        let request_url = format!(
            "https://www.nekogal.com/?s={}",
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(request_url.clone()))?;
        ensure_ok(&response)?;
        let final_url = if response.final_url.is_empty() {
            request_url.as_str()
        } else {
            response.final_url.as_str()
        };
        Ok(nekogal_items(&html_body(&response)?, final_url, query))
    })
}

fn nekogal_items(html: &str, base_url: &str, query: &str) -> Vec<SearchItem> {
    static CARD: OnceLock<Regex> = OnceLock::new();
    static ATTRIBUTE: OnceLock<Regex> = OnceLock::new();
    let card = CARD.get_or_init(|| {
        Regex::new(
            r#"(?s)<a\b([^>]*\bclass=["'][^"']*\bcard-link\b[^"']*["'][^>]*)>(.*?)</a>"#,
        )
        .expect("nekogal card")
    });
    let attribute = ATTRIBUTE.get_or_init(|| {
        Regex::new(r#"\b(href|aria-label)=["']([^"']*)["']"#).expect("nekogal anchor attribute")
    });
    let Some(base_origin) = origin_of(base_url) else {
        return Vec::new();
    };
    unique_items(
        card.captures_iter(html)
            .filter_map(|card| {
                let mut href = "";
                let mut label = "";
                for captures in attribute.captures_iter(&card[1]) {
                    let (_, [name, value]) = captures.extract();
                    match name {
                        "href" => href = value,
                        "aria-label" => label = value,
                        _ => {}
                    }
                }
                if href.is_empty() || !href.contains("/archives/") {
                    return None;
                }
                let url = resolve_url(base_url, &decode_html_text(href));
                if origin_of(&url).as_deref() != Some(base_origin.as_str()) {
                    return None;
                }
                let name = if label.is_empty() {
                    decode_html_text(&card[2])
                } else {
                    decode_html_text(label)
                };
                title_matches(&name, query).then(|| SearchItem::new(name, url))
            })
            .collect(),
    )
}

fn shionlib_items(html: &str, query: &str) -> Vec<SearchItem> {
    static CARD: OnceLock<Regex> = OnceLock::new();
    static TITLE: OnceLock<Regex> = OnceLock::new();
    let card = CARD.get_or_init(|| {
        Regex::new(r#"(?s)<a\b[^>]*href="(/zh/game/\d+)"[^>]*>(.*?)</a>"#)
            .expect("shionlib game card")
    });
    let title =
        TITLE.get_or_init(|| Regex::new(r"(?s)<p\b[^>]*>(.*?)</p>").expect("shionlib game title"));
    unique_items(
        card.captures_iter(html)
            .filter_map(|card| {
                let name = decode_html_text(&title.captures(&card[2])?[1]);
                title_matches(&name, query)
                    .then(|| SearchItem::new(name, format!("https://shionlib.com{}", &card[1])))
            })
            .collect(),
    )
}

pub(super) fn search_nekogal_cloud(
    descriptor: SourceDescriptor,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    static CACHE: OnceLock<Mutex<Option<CachedShares>>> = OnceLock::new();
    timed(descriptor, || {
        Ok(
            load_shares(context, CACHE.get_or_init(|| Mutex::new(None)))?
                .into_iter()
                .filter(|item| title_matches(&item.name, query))
                .collect(),
        )
    })
}

fn load_shares(
    context: &SearchContext<'_>,
    cache: &Mutex<Option<CachedShares>>,
) -> SourceOutcome<Vec<SearchItem>> {
    // One public index is shared by all aliases. Hold the lock while fetching so
    // simultaneous searches do not each crawl the complete profile.
    let mut cached = cache.lock().expect("nekogal public shares cache");
    if let Some(index) = cached.as_ref() {
        if index.fetched_at.elapsed() < Duration::from_secs(600) {
            return Ok(index.entries.clone());
        }
    }
    let mut entries = Vec::new();
    let mut url = SHARES_URL.to_string();
    loop {
        let response = send(
            context,
            HttpRequest::get(&url).with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let body = json_body(&response)?;
        if body.get("code").and_then(|code| code.as_i64()) != Some(0) {
            return Err(shape("公开分享列表返回错误，无法读取该用户的分享"));
        }
        let data = &body["data"];
        let shares = data["shares"]
            .as_array()
            .ok_or_else(|| shape("公开分享列表缺少 shares 数组"))?;
        entries.extend(shares.iter().filter_map(|share| {
            if share["expired"].as_bool() == Some(true) {
                return None;
            }
            Some(SearchItem::new(
                share["name"].as_str()?,
                share["url"].as_str()?,
            ))
        }));
        match data["pagination"]["next_token"]
            .as_str()
            .filter(|token| !token.is_empty())
        {
            Some(token) => {
                url = format!("{SHARES_URL}&next_page_token={}", encode_query_value(token))
            }
            None => break,
        }
    }
    let entries = unique_items(entries);
    *cached = Some(CachedShares {
        fetched_at: Instant::now(),
        entries: entries.clone(),
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn shionlib_extracts_only_matching_game_cards() {
        let html = r#"<a href="/zh/game/331" data-discover="true"><div><p class="text-base text-fg font-medium truncate">CLANNAD</p><p>Key和株式会社ビジュアルアーツ</p></div></a>
            <a href="/zh/game/123"><p>Other game</p></a>
            <a href="/zh/search?q=CLANNAD"><p>Search CLANNAD</p></a>"#;
        assert_eq!(
            shionlib_items(html, "CLANNAD"),
            vec![SearchItem::new(
                "CLANNAD",
                "https://shionlib.com/zh/game/331"
            )]
        );
        assert!(shionlib_items(html, "not-an-existing-title").is_empty());
    }

    #[test]
    fn nekogal_parses_current_nextjs_cards_and_keeps_internal_matches() {
        let html = r#"
            <article class="card">
                <a class="card-link" href="/archives/46" aria-label="【PC游戏/模拟器/汉化】CLANNAD">
                    <div class="card-body"><h3><mark class="search-hl">CLANNAD</mark></h3></div>
                </a>
            </article>
            <article class="card">
                <a class="card-link" href="/archives/47" aria-label="Other game">Other game</a>
            </article>
            <article class="card">
                <a class="card-link" href="https://example.com/archives/46" aria-label="CLANNAD">CLANNAD</a>
            </article>
            <article class="card">
                <a class="post-link" href="/archives/48" aria-label="CLANNAD">CLANNAD</a>
            </article>
        "#;
        assert_eq!(
            nekogal_items(html, "https://www.nekogal.com/?s=CLANNAD", "CLANNAD"),
            vec![SearchItem::new(
                "【PC游戏/模拟器/汉化】CLANNAD",
                "https://www.nekogal.com/archives/46"
            )]
        );
    }

    fn response(url: &str, body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: url.into(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn cloudreve_pages_public_shares_and_reuses_index_for_alias_searches() {
        let first =
            "https://pan.nekogal.top/api/v4/user/shares/1ZUd?page_size=50&order_direction=desc";
        let second = format!("{first}&next_page_token=next%2Fpage");
        let transport = CannedTransport::new()
            .with_response(first, response(first, r#"{"code":0,"data":{"shares":[{"name":"CLANNAD.rar","url":"https://pan.nekogal.top/s/first","expired":false},{"name":"Expired.zip","url":"https://pan.nekogal.top/s/expired","expired":true}],"pagination":{"next_token":"next/page"}}}"#))
            .with_response(&second, response(&second, r#"{"code":0,"data":{"shares":[{"name":"クラナド.7z","url":"https://pan.nekogal.top/s/second","expired":false}],"pagination":{}}}"#));
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        let cache = Mutex::new(None);
        let entries = load_shares(&context, &cache).unwrap();
        assert_eq!(
            entries,
            vec![
                SearchItem::new("CLANNAD.rar", "https://pan.nekogal.top/s/first"),
                SearchItem::new("クラナド.7z", "https://pan.nekogal.top/s/second")
            ]
        );
        assert_eq!(load_shares(&context, &cache).unwrap(), entries);
        assert_eq!(transport.requests.lock().unwrap().len(), 2);
    }

    #[test]
    fn cloudreve_does_not_cache_failed_or_partial_indexes() {
        let first =
            "https://pan.nekogal.top/api/v4/user/shares/1ZUd?page_size=50&order_direction=desc";
        let transport = CannedTransport::new().with_response(
            first,
            response(first, r#"{"code":40001,"msg":"login required"}"#),
        );
        let config = SearchConfig::default();
        let cache = Mutex::new(None);
        assert!(load_shares(&SearchContext::new(&transport, &config), &cache).is_err());
        assert!(cache.lock().unwrap().is_none());
    }
}
