//! HTML/URL helpers shared by the remote source adapters.
//!
//! These are direct Rust ports of `SearchGal`'s `utils/search.ts` behaviour
//! (tag stripping, entity decoding, same-origin link filtering, bot-challenge
//! detection) plus the small URL join/encode helpers the upstream code gets
//! from the WHATWG `URL` class.

use crate::resource_search::types::SearchItem;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub use crate::resource_search::title_match::{title_matches, TitleMatcher};

/// Strip every tag and decode the HTML entities the upstream decoder supports.
pub fn decode_html_text(value: &str) -> String {
    let stripped = strip_html(value);
    decode_entities(&stripped).trim().to_string()
}

pub fn strip_html(value: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"<[^>]*>").expect("tag regex"));
    tag.replace_all(value, "").to_string()
}

fn decode_entities(value: &str) -> String {
    static ENTITY: OnceLock<Regex> = OnceLock::new();
    let pattern = ENTITY.get_or_init(|| {
        Regex::new(r"&(#x[\da-fA-F]+|#\d+|amp|lt|gt|quot|apos|nbsp);").expect("entity regex")
    });
    pattern
        .replace_all(value, |captures: &regex::Captures<'_>| {
            let key = &captures[1];
            if let Some(hex) = key.strip_prefix("#x").or_else(|| key.strip_prefix("#X")) {
                return decode_code_point(u32::from_str_radix(hex, 16).ok(), &captures[0]);
            }
            if let Some(decimal) = key.strip_prefix('#') {
                return decode_code_point(decimal.parse::<u32>().ok(), &captures[0]);
            }
            match key.to_ascii_lowercase().as_str() {
                "amp" => "&".to_string(),
                "lt" => "<".to_string(),
                "gt" => ">".to_string(),
                "quot" => "\"".to_string(),
                "apos" => "'".to_string(),
                "nbsp" => " ".to_string(),
                _ => captures[0].to_string(),
            }
        })
        .to_string()
}

fn decode_code_point(code: Option<u32>, original: &str) -> String {
    match code {
        Some(code) if code > 0 && code <= 0x10ffff => char::from_u32(code)
            .map(String::from)
            .unwrap_or_else(|| original.to_string()),
        _ => original.to_string(),
    }
}

/// Keep the first item per URL and drop entries without a usable http(s) link.
pub fn unique_items(items: Vec<SearchItem>) -> Vec<SearchItem> {
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if item.name.trim().is_empty() || !is_http_url(&item.url) {
            continue;
        }
        if seen.insert(item.url.clone()) {
            kept.push(item);
        }
    }
    kept
}

pub fn is_http_url(value: &str) -> bool {
    let lowered = value.to_ascii_lowercase();
    lowered.starts_with("http://") || lowered.starts_with("https://")
}

/// Site root (`scheme://host`) of an absolute URL.
pub fn origin_of(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some(format!("{}://{}", &url[..scheme_end], &rest[..host_end]))
}

pub fn host_of(url: &str) -> Option<String> {
    let origin = origin_of(url)?;
    let scheme_end = origin.find("://")? + 3;
    Some(origin[scheme_end..].to_ascii_lowercase())
}

/// Join `href` against `base` the way `new URL(href, base)` does for the link
/// shapes these sites actually emit: absolute, protocol relative, root
/// relative and path relative.
pub fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if is_http_url(href) {
        return href.to_string();
    }
    let Some(origin) = origin_of(base) else {
        return href.to_string();
    };
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.split("://").next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    if href.starts_with('/') {
        return format!("{origin}{href}");
    }
    let base_path = {
        let scheme_end = base.find("://").map(|index| index + 3).unwrap_or(0);
        let after_host = &base[scheme_end..];
        match after_host.find('/') {
            Some(index) => &after_host[index..],
            None => "/",
        }
    };
    let base_path = base_path.split(['?', '#']).next().unwrap_or("/");
    let directory = match base_path.rfind('/') {
        Some(index) => &base_path[..=index],
        None => "/",
    };
    format!("{origin}{directory}{href}")
}

/// `URLSearchParams.set` style encoding: spaces become `+`.
pub fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b' ' => out.push('+'),
            b'*' | b'-' | b'.' | b'0'..=b'9' | b'A'..=b'Z' | b'_' | b'a'..=b'z' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `encodeURIComponent` style encoding: spaces become `%20`.
pub fn encode_path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'!'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'-'
            | b'.'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b'_'
            | b'a'..=b'z'
            | b'~' => out.push(*byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Upstream rejects pages that are really an anti-bot interstitial.
pub fn assert_search_page(html: &str) -> Result<(), String> {
    static CHALLENGE: OnceLock<Regex> = OnceLock::new();
    let challenge = CHALLENGE.get_or_init(|| {
        Regex::new(
            r#"<title>\s*(?:Just a moment|Attention Required)|id=["']challenge-form["']|window\.location\s*=\s*["']/\?__ch"#,
        )
        .expect("challenge regex")
    });
    if challenge.is_match(html) {
        return Err("资源平台要求人机验证，不能在服务端直接搜索".to_string());
    }
    Ok(())
}

/// Shared WordPress/`item-heading` parser, ported from `parsePostHeadings`.
pub fn parse_post_headings(html: &str, base_url: &str) -> Vec<SearchItem> {
    static HEADING: OnceLock<Regex> = OnceLock::new();
    static ANCHOR: OnceLock<Regex> = OnceLock::new();
    let heading = HEADING.get_or_init(|| {
        Regex::new(
            r#"<h[1-4]\b[^>]*class=["'][^"']*(?:item-title|item-heading|entry-title|post-list-title|media-heading)[^"']*["'][^>]*>([\s\S]*?)</h[1-4]>"#,
        )
        .expect("heading regex")
    });
    let anchor = ANCHOR.get_or_init(|| {
        // Rust's regex engine has no backreferences, so the quoting character is
        // spelled out as two branches instead of `(["'])...\1`.
        Regex::new(r#"<a\b[^>]*href=(?:"([^"]*)"|'([^']*)')[^>]*>([\s\S]*?)</a>"#)
            .expect("anchor regex")
    });

    let base_origin = origin_of(base_url);
    let mut items = Vec::new();
    for capture in heading.captures_iter(html) {
        let Some(anchor_capture) = anchor.captures(&capture[1]) else {
            continue;
        };
        let Some(href) = anchor_capture.get(1).or_else(|| anchor_capture.get(2)) else {
            continue;
        };
        let url = resolve_url(base_url, &decode_html_text(href.as_str()));
        if base_origin.is_some() && origin_of(&url) != base_origin {
            continue;
        }
        items.push(SearchItem::new(decode_html_text(&anchor_capture[3]), url));
    }
    unique_items(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_matching_distinguishes_acronyms_from_words_and_handles_decorations() {
        assert!(!title_matches(
            "METAL GEAR SOLID 4: Guns of the Patriots",
            "ATRI"
        ));
        assert!(title_matches("【PC】ATRI -My Dear Moments-", "ATRI"));
        assert!(title_matches("千恋＊万花", "千恋万花"));
    }

    #[test]
    fn title_matcher_preserves_existing_single_query_semantics() {
        let fixed_expectations = [
            ("ATRI", "ATRI", true),
            ("ATRI", "【PC】ATRI -My Dear Moments-", true),
            ("ATRI", "METAL GEAR SOLID 4: Guns of the Patriots", false),
            ("千恋＊万花", "千恋万花", true),
            ("千恋万花", "千恋·万花", true),
            ("千恋万花", "Senren Banka", false),
            ("", "ATRI", false),
            ("---", "ATRI", false),
            ("＊·－", "＊·－", false),
            ("İ", "i", true),
            ("İstanbul", "istanbul", true),
            ("i", "İstanbul", false),
            ("Café", "Cafe\u{301}", false),
            ("é", "e\u{301}", false),
            ("ＣＬＡＮＮＡＤ", "ＣＬＡＮＮＡＤ", true),
        ];
        for (query, title, expected) in fixed_expectations {
            assert_eq!(
                TitleMatcher::new([query]).matches_any(title),
                expected,
                "fixed query={query:?}, title={title:?}"
            );
            assert_eq!(
                title_matches(title, query),
                expected,
                "existing behaviour changed for query={query:?}, title={title:?}"
            );
        }

        let queries = [
            "ATRI",
            "Senren Banka",
            "千恋＊万花",
            "METAL GEAR SOLID 4",
            "CLANNAD",
        ];
        let titles = [
            "【PC】ATRI -My Dear Moments-",
            "METAL GEAR SOLID 4: Guns of the Patriots",
            "千恋万花 汉化版",
            "Senren＊Banka",
            "CLANNAD #1.zip",
            "unrelated",
        ];
        for query in queries {
            let matcher = TitleMatcher::new([query]);
            for title in titles {
                assert_eq!(
                    matcher.matches_any(title),
                    title_matches(title, query),
                    "query={query:?}, title={title:?}"
                );
            }
        }

        let matcher = TitleMatcher::new(queries);
        assert!(matcher.matches_any("【PC】ATRI -My Dear Moments-"));
        assert!(matcher.matches_any("千恋万花 汉化版"));
        assert!(matcher.matches_any("Senren Banka"));
        assert!(!matcher.matches_any("unrelated"));
    }

    #[test]
    fn decodes_entities_and_strips_tags() {
        assert_eq!(decode_html_text("<b>ATRI</b> &amp; You"), "ATRI & You");
        assert_eq!(decode_html_text("&#65;&#x42;"), "AB");
        assert_eq!(decode_html_text("a&nbsp;b"), "a b");
    }

    #[test]
    fn joins_urls_like_the_upstream_url_class() {
        assert_eq!(
            resolve_url("https://a.cc/x", "https://b.cc/y"),
            "https://b.cc/y"
        );
        assert_eq!(resolve_url("https://a.cc/x", "/y"), "https://a.cc/y");
        assert_eq!(resolve_url("https://a.cc/x", "y"), "https://a.cc/y");
        assert_eq!(resolve_url("https://a.cc/d/e", "y"), "https://a.cc/d/y");
        assert_eq!(resolve_url("https://a.cc/x", "//b.cc/y"), "https://b.cc/y");
    }

    #[test]
    fn encodes_query_values() {
        assert_eq!(encode_query_value("ATRI"), "ATRI");
        assert_eq!(encode_query_value("亚托莉"), "%E4%BA%9A%E6%89%98%E8%8E%89");
        assert_eq!(encode_query_value("a b"), "a+b");
        assert_eq!(encode_path_segment("a b"), "a%20b");
    }

    #[test]
    fn rejects_challenge_pages() {
        assert!(assert_search_page("<title>Just a moment...</title>").is_err());
        assert!(assert_search_page("<title>Attention Required! | Cloudflare</title>").is_err());
        assert!(assert_search_page("<title>搜索结果</title>").is_ok());
    }

    #[test]
    fn parses_post_headings_on_the_same_origin_only() {
        let html = r#"<h2 class="post-list-title"><a href="/p/1" title="x" class="text-reset">ATRI</a></h2>
            <h2 class="post-list-title"><a href="https://other.cc/p/2" title="y" class="text-reset">Nope</a></h2>"#;
        let items = parse_post_headings(html, "https://a.cc/");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "ATRI");
        assert_eq!(items[0].url, "https://a.cc/p/1");
    }

    #[test]
    fn parses_item_and_entry_title_variants() {
        let acg = parse_post_headings(
            r#"<h3 class="item-title line2"><a href="https://www.acggw.me/123.html">ATRI</a></h3>"#,
            "https://www.acggw.me/",
        );
        assert_eq!(
            acg,
            vec![SearchItem::new("ATRI", "https://www.acggw.me/123.html")]
        );

        let hacg = parse_post_headings(
            r#"<h1 class="entry-title"><a href="https://cdn.hacg.me/wp/78752.html" rel="bookmark">[FrontWing]ATRI</a></h1>"#,
            "https://cdn.hacg.me/wp/",
        );
        assert_eq!(
            hacg,
            vec![SearchItem::new(
                "[FrontWing]ATRI",
                "https://cdn.hacg.me/wp/78752.html"
            )]
        );
    }
}
