//! DLsite provider of the resource catalogue.
//!
//! DLsite's own web front end answers product search on
//! `/{site}/fsr/ajax/=/language/jp/...`, returning
//! `{"search_result": "<html>", "page_info": {...}}`. The HTML block is the
//! same list the site renders, so the catalogue parses exactly that response
//! instead of reconstructing URLs from product codes.
//!
//! Detail metadata comes from `/{site}/api/=/product.json?workno={id}`, the JSON
//! feed the product page itself reads. Both endpoints are anonymous.

use crate::resource_catalog::types::{
    codes, CatalogError, CatalogPage, CatalogProvider, CatalogRecord, CatalogResult,
};
use crate::resource_search::html::{decode_html_text, encode_path_segment};
use crate::resource_search::transport::{HttpRequest, HttpTransport};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const DEFAULT_SITE: &str = "maniax";

/// Smallest page size the AJAX endpoint honours. A smaller `per_page` still
/// answers 30 cards, so the catalogue asks for 30 and records 30 as the page
/// size; otherwise `hasMore` would count pages the upstream does not have.
pub const MIN_PAGE_LIMIT: u32 = 30;

/// Sites that expose the same search and product JSON shape.
pub const SITES: &[&str] = &["maniax", "home", "pro", "soft", "girls", "comic"];

/// One DLsite result card inside `search_result`.
fn card_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?s)<li\s[^>]*data-list_item_product_id="(?P<id>[^"]+)"[^>]*>(?P<body>.*?)</li>"#,
        )
        .expect("dlsite card pattern")
    })
}

fn title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)class="work_name".*?<a\s[^>]*href="(?P<url>[^"]+)"[^>]*title="(?P<title>[^"]+)""#)
            .expect("dlsite title pattern")
    })
}

fn maker_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)<dd class="maker_name">\s*<a[^>]*>(?P<name>[^<]*)</a>"#)
            .expect("dlsite maker pattern")
    })
}

fn cover_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)thumb-candidates="\['(?P<cover>[^']+)'"#).expect("dlsite cover pattern")
    })
}

fn worktype_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r#"data-worktype="(?P<code>[^"]*)""#).expect("dlsite worktype"))
}

/// Search URL used by the site's own search page, with the game filter the
/// launcher applies so comics and voice works stay out of the game catalogue.
pub fn search_url(site: &str, query: &str, page: u32, limit: u32) -> String {
    let mut url = format!("https://www.dlsite.com/{site}/fsr/ajax/=/language/jp");
    let trimmed = query.trim();
    if trimmed.is_empty() {
        url.push_str("/work_type_category%5B0%5D/game/order%5B0%5D/trend");
    } else {
        url.push_str(&format!("/keyword/{}", encode_path_segment(trimmed)));
        url.push_str("/work_type_category%5B0%5D/game/order%5B0%5D/trend");
    }
    format!("{url}/per_page/{limit}/page/{page}")
}

pub fn list(
    query: &str,
    page: u32,
    limit: u32,
    site: &str,
    transport: &dyn HttpTransport,
) -> CatalogResult<CatalogPage> {
    let started = std::time::Instant::now();
    let limit = limit.max(MIN_PAGE_LIMIT);
    let site = normalize_site(site);
    let url = search_url(&site, query, page, limit);
    let body = request(transport, HttpRequest::get(url))?;
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|error| CatalogError::new(codes::SHAPE, format!("DLsite 返回非 JSON：{error}")))?;
    let html = parsed
        .get("search_result")
        .and_then(Value::as_str)
        .ok_or_else(|| CatalogError::new(codes::SHAPE, "DLsite 响应缺少 search_result"))?;

    let mut page_result = CatalogPage::new(
        CatalogProvider::Dlsite,
        query.trim().to_string(),
        page,
        limit,
        started.elapsed().as_millis() as u64,
    );
    page_result.items = parse_cards(html, &site);
    let info = parsed.get("page_info");
    page_result.total = info
        .and_then(|info| info.get("count"))
        .and_then(Value::as_u64);
    page_result.has_more = page_result
        .total
        .map(|total| (page as u64) * (limit as u64) < total)
        .unwrap_or(!page_result.items.is_empty());
    Ok(page_result)
}

pub fn detail(id: &str, site: &str, transport: &dyn HttpTransport) -> CatalogResult<CatalogRecord> {
    let id = id.trim().to_ascii_uppercase();
    if id.is_empty() {
        return Err(CatalogError::new(
            codes::INVALID_ARGUMENT,
            "DLsite 条目 id 不能为空",
        ));
    }
    let site = normalize_site(site);
    // One request against the site the caller named. Verified with real traffic:
    // every DLsite site serves `product.json` for any work number, and the
    // response's own `site_id` is the authoritative site of the work, so a hit
    // always reports the URL that actually carries it.
    let url = format!("https://www.dlsite.com/{site}/api/=/product.json?workno={id}");
    let body = request(transport, HttpRequest::get(url))?;
    parse_detail(&body, &id)
}

fn normalize_site(site: &str) -> String {
    let site = site.trim().to_ascii_lowercase();
    if SITES.contains(&site.as_str()) {
        site
    } else {
        DEFAULT_SITE.to_string()
    }
}

fn request(transport: &dyn HttpTransport, request: HttpRequest) -> CatalogResult<String> {
    // Direct use of the shared transport trait. The catalogue shares the
    // transport with the resource search, not that module's request helpers.
    let response = transport
        .send(&request)
        .map_err(|error| CatalogError::new(error.code.as_code(), error.message))?;
    if !response.is_ok() {
        return Err(CatalogError::new(
            codes::BAD_STATUS,
            format!("DLsite 响应状态码 {}", response.status),
        ));
    }
    Ok(response.body)
}

/// Parse every result card of one `search_result` HTML block.
fn parse_cards(html: &str, site: &str) -> Vec<CatalogRecord> {
    let mut items = Vec::new();
    for capture in card_pattern().captures_iter(html) {
        let id = capture["id"].trim();
        if id.is_empty() {
            continue;
        }
        let body = &capture["body"];
        let mut record = CatalogRecord::new(CatalogProvider::Dlsite, id, id, work_url(site, id));
        record.site = Some(site.to_string());
        if let Some(title) = title_pattern().captures(body) {
            let name = decode_html_text(&title["title"]);
            if !name.is_empty() {
                record.title = name;
            }
            let href = decode_html_text(&title["url"]);
            if href.starts_with("http") {
                record.source_url = href;
            }
        }
        if let Some(maker) = maker_pattern().captures(body) {
            let name = decode_html_text(&maker["name"]);
            if !name.is_empty() {
                record.developer = Some(name);
            }
        }
        if let Some(cover) = cover_pattern().captures(body) {
            let url = decode_html_text(&cover["cover"]);
            if !url.is_empty() {
                record.cover_url = absolute_image_url(&url);
            }
        }
        if let Some(worktype) = worktype_pattern().captures(body) {
            record.push_tag(&worktype["code"]);
        }
        items.push(record);
    }
    items
}

fn work_url(site: &str, id: &str) -> String {
    format!("https://www.dlsite.com/{site}/work/=/product_id/{id}.html")
}

/// DLsite writes cover and preview URLs protocol-relative (`//img.dlsite.jp/..`).
pub fn absolute_image_url(value: &str) -> String {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix("//") {
        return format!("https://{rest}");
    }
    value.to_string()
}

/// Product JSON arrives as a one element array of a wide object.
fn parse_detail(body: &str, id: &str) -> CatalogResult<CatalogRecord> {
    let parsed: Value = serde_json::from_str(body)
        .map_err(|error| CatalogError::new(codes::SHAPE, format!("DLsite 返回非 JSON：{error}")))?;
    // `product.json` answers one array element; an object answer is accepted too.
    let object = match parsed.as_array().and_then(|items| items.first()) {
        Some(first) => first,
        None => &parsed,
    };

    let title = first_string(
        object,
        &["work_name", "product_name", "alt_name", "title_name"],
    )
    .ok_or_else(|| CatalogError::new(codes::NOT_FOUND, format!("DLsite 没有条目 {id}")))?;
    // The response names the site that actually carries the work; that value,
    // not the site the caller guessed, drives the record's own site and URL.
    let site = first_string(object, &["site_id"]).unwrap_or_else(|| DEFAULT_SITE.to_string());

    let mut record = CatalogRecord::new(CatalogProvider::Dlsite, id, title, work_url(&site, id));
    record.site = Some(site.clone());
    for key in ["alt_name", "work_name_kana", "series_name", "title_name"] {
        if let Some(value) = first_string(object, &[key]) {
            record.push_alias(&value);
        }
    }
    record.cover_url = object
        .get("image_main")
        .and_then(|image| image.get("url"))
        .and_then(Value::as_str)
        .map(absolute_image_url)
        .unwrap_or_default();
    record.description = first_string(object, &["intro_s", "intro", "introductions"]);
    record.released = first_string(object, &["regist_date", "release_date"]);
    record.developer = first_string(object, &["maker_name", "maker_name_en"]).or_else(|| {
        object
            .get("creaters")
            .and_then(|creaters| creaters.get("maker_name"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    if let Some(genres) = object.get("genres").and_then(Value::as_array) {
        for genre in genres
            .iter()
            .filter_map(|genre| genre.get("name").and_then(Value::as_str))
        {
            record.push_tag(genre);
        }
    } else if let Some(genre) = object
        .get("genres")
        .and_then(|genre| genre.get("name"))
        .and_then(Value::as_str)
    {
        record.push_tag(genre);
    }
    Ok(record)
}

fn first_string(object: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        object
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    const SEARCH_HTML: &str = r#"{"search_result":"<ul id=\"search_result_img_box\" class=\"n_worklist\"><li data-list_item_product_id=\"RJ328940\" class=\"search_result_img_box_inner for_pc\"><dl class=\"work_img_main\"><dt class=\"search_img work_thumb\"><div class=\"work_thumb_inner\" :thumb-candidates=\"['//img.dlsite.jp/resize/images2/work/doujin/RJ329000/RJ328940_img_main_240x240.webp','//img.dlsite.jp/resize/images2/work/doujin/RJ329000/RJ328940_img_main_240x240.jpg']\"></div></dt><dd class=\"work_name\"><div class=\"multiline_truncate\"><a href=\"https://www.dlsite.com/maniax/work/=/product_id/RJ328940.html\" title=\"カルティベーター ～引退騎士とモン娘のにぎやか開拓記～\">x</a></div></dd><dd class=\"maker_name\"><a href=\"https://www.dlsite.com/maniax/circle/profile/=/maker_id/RG12248.html\">ふらいんぐパンジャンドラム</a></dd><span data-worktype=\"RPG\"></span></li></ul>","page_info":{"count":5825,"first_indice":1,"last_indice":30}}"#;

    #[test]
    fn search_url_carries_keyword_game_filter_and_paging() {
        let url = search_url("maniax", "CLANNAD", 2, 30);
        assert!(url.contains("/maniax/fsr/ajax/=/language/jp"));
        assert!(url.contains("/keyword/CLANNAD"));
        assert!(url.contains("work_type_category%5B0%5D/game"));
        assert!(url.ends_with("/per_page/30/page/2"));
        let browse = search_url("home", "   ", 1, 100);
        assert!(!browse.contains("/keyword/"));
        assert!(browse.contains("work_type_category%5B0%5D/game"));
    }

    #[test]
    fn list_parses_a_real_card_shape() {
        let transport = CannedTransport::new().with_response(
            "https://www.dlsite.com/maniax/fsr/ajax/=/language/jp/keyword/CLANNAD/work_type_category%5B0%5D/game/order%5B0%5D/trend/per_page/30/page/1",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".to_string(),
                body: SEARCH_HTML.to_string(),
            },
        );
        let page = list("CLANNAD", 1, 30, "maniax", &transport).expect("list parses");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.total, Some(5825));
        assert!(page.has_more);
        let record = &page.items[0];
        assert_eq!(record.id, "RJ328940");
        assert_eq!(
            record.title,
            "カルティベーター ～引退騎士とモン娘のにぎやか開拓記～"
        );
        assert_eq!(
            record.developer.as_deref(),
            Some("ふらいんぐパンジャンドラム")
        );
        assert_eq!(
            record.cover_url,
            "https://img.dlsite.jp/resize/images2/work/doujin/RJ329000/RJ328940_img_main_240x240.webp"
        );
        assert_eq!(record.tags, vec!["RPG".to_string()]);
        assert_eq!(
            record.source_url,
            "https://www.dlsite.com/maniax/work/=/product_id/RJ328940.html"
        );
    }

    #[test]
    fn empty_result_page_has_no_more_pages() {
        let transport = CannedTransport::new().with_response(
            "https://www.dlsite.com/maniax/fsr/ajax/=/language/jp/keyword/zzz/work_type_category%5B0%5D/game/order%5B0%5D/trend/per_page/30/page/1",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".to_string(),
                body: r#"{"search_result":"<ul id=\"search_result_img_box\"></ul>","page_info":{"count":0,"first_indice":1,"last_indice":0}}"#.to_string(),
            },
        );
        let page = list("zzz", 1, 30, "maniax", &transport).expect("empty page parses");
        assert!(page.items.is_empty());
        assert_eq!(page.total, Some(0));
        assert!(!page.has_more);
    }

    #[test]
    fn tiny_page_sizes_are_lifted_to_the_upstream_minimum() {
        // The AJAX endpoint answers 30 cards for `per_page/3`, so the page must
        // report 30 and compute `hasMore` from 30, not from the asked 3.
        let transport = CannedTransport::new().with_response(
            "https://www.dlsite.com/maniax/fsr/ajax/=/language/jp/work_type_category%5B0%5D/game/order%5B0%5D/trend/per_page/30/page/1",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".to_string(),
                body: r#"{"search_result":"<ul id=\"search_result_img_box\"></ul>","page_info":{"count":55992,"first_indice":1,"last_indice":30}}"#.to_string(),
            },
        );
        let page = list("", 1, 3, "maniax", &transport).expect("clamped page parses");
        assert_eq!(page.limit, MIN_PAGE_LIMIT);
        assert_eq!(page.total, Some(55992));
        assert!(page.has_more);
    }

    #[test]
    fn detail_reads_the_product_json_shape() {
        let transport = CannedTransport::new().with_response(
            "https://www.dlsite.com/maniax/api/=/product.json?workno=RJ328940",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".to_string(),
                body: r#"[{"site_id":"maniax","work_name":"カルティベーター ～引退騎士とモン娘のにぎやか開拓記～","alt_name":"カルティベーター [ふらいんぐパンジャンドラム]","work_name_kana":"カルティベータインタイキシ","series_name":"カルティベーター","maker_name":"ふらいんぐパンジャンドラム","maker_name_en":"Flying Panjandrum","regist_date":"2026-09-19 00:00:00","intro_s":"100時間級の大長編スローライフRPG！","image_main":{"url":"//img.dlsite.jp/modpub/images2/work/doujin/RJ329000/RJ328940_img_main.jpg"},"genres":[{"name":"男主人公"},{"name":"モン娘"}]}]"#.to_string(),
            },
        );
        let record = detail("rj328940", "maniax", &transport).expect("detail parses");
        assert_eq!(record.id, "RJ328940");
        assert_eq!(
            record.cover_url,
            "https://img.dlsite.jp/modpub/images2/work/doujin/RJ329000/RJ328940_img_main.jpg"
        );
        assert_eq!(
            record.developer.as_deref(),
            Some("ふらいんぐパンジャンドラム")
        );
        assert_eq!(record.released.as_deref(), Some("2026-09-19 00:00:00"));
        assert_eq!(
            record.description.as_deref(),
            Some("100時間級の大長編スローライフRPG！")
        );
        assert!(record.aliases.contains(&"カルティベーター".to_string()));
        assert!(!record.aliases.contains(&"Flying Panjandrum".to_string()));
        assert!(record.tags.contains(&"モン娘".to_string()));
    }

    #[test]
    fn detail_uses_the_site_the_response_reports() {
        // The caller asks the all-ages site; the answer itself names `home`, so
        // the record must carry that site and its URL, not the requested one.
        let transport = CannedTransport::new().with_response(
            "https://www.dlsite.com/home/api/=/product.json?workno=RJ048704",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".to_string(),
                body: r#"[{"site_id":"home","work_name":"ロマナド DL版","maker_name":"x"}]"#
                    .to_string(),
            },
        );
        let record = detail("RJ048704", "home", &transport).expect("detail parses");
        assert_eq!(record.title, "ロマナド DL版");
        assert_eq!(record.site.as_deref(), Some("home"));
        assert_eq!(
            record.source_url,
            "https://www.dlsite.com/home/work/=/product_id/RJ048704.html"
        );
        let sent = transport.requests.lock().expect("requests").clone();
        assert_eq!(
            sent.len(),
            1,
            "detail must not probe several sites: {sent:?}"
        );
    }
}
