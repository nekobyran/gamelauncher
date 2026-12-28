//! WordPress `?s=` sites, ported from `utils/wordpress.ts`.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, origin_of, parse_post_headings, resolve_url,
    title_matches, unique_items,
};
use crate::resource_search::sources::common::{
    ensure_ok, html_body, parse, remote, send, timed, SourceOutcome,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;
use std::time::Duration;

pub const LIANG_ZI_ACG: SourceDescriptor = remote(
    "searchgal.liang-zi-acg",
    "LiangZiACG.ts",
    "量子acg",
    "lime",
    &["NoReq", "SuDrive", "DetailPage", "DirectLink"],
    false,
    SourceProtocol::WordPress,
    SourceState::Enabled,
    None,
    "https://lzacg.cc/",
);

pub const XXACG: SourceDescriptor = remote(
    "searchgal.xxacg",
    "xxacg.ts",
    "xxacg",
    "white",
    &["Login", "magic", "NoSplDrive"],
    true,
    SourceProtocol::WordPress,
    SourceState::Enabled,
    None,
    "https://xxacg.net/",
);

pub(super) fn search_wordpress(
    descriptor: SourceDescriptor,
    base_url: &str,
    query: &str,
    context: &SearchContext<'_>,
    timeout: Option<Duration>,
) -> SourceSearchResult {
    search_wordpress_with(
        descriptor,
        base_url,
        query,
        context,
        timeout,
        |html, effective| Ok(parse_post_headings(html, effective)),
    )
}

fn search_wordpress_with<F>(
    descriptor: SourceDescriptor,
    base_url: &str,
    query: &str,
    context: &SearchContext<'_>,
    timeout: Option<Duration>,
    parse_results: F,
) -> SourceSearchResult
where
    F: FnOnce(&str, &str) -> SourceOutcome<Vec<SearchItem>>,
{
    timed(descriptor, || {
        let mut request = HttpRequest::get(format!(
            "{}{}s={}",
            base_url.trim_end_matches('/'),
            "/?",
            encode_query_value(query.trim())
        ));
        if let Some(timeout) = timeout {
            request = request.with_timeout(timeout);
        }
        let response = send(context, request)?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;
        let effective = if response.final_url.is_empty() {
            base_url
        } else {
            response.final_url.as_str()
        };
        parse_results(&html, effective)
    })
}

fn xxacg_main_results(html: &str) -> Option<&str> {
    let main_start = html.find(r#"<div class="col-md-8">"#)?;
    let main = &html[main_start..];
    let sidebar_start = main.find(r#"<aside class="col-md-4">"#)?;
    Some(&main[..sidebar_start])
}

fn parse_xxacg_results(
    html: &str,
    base_url: &str,
    query: &str,
) -> SourceOutcome<Vec<SearchItem>> {
    let main = xxacg_main_results(html)
        .ok_or_else(|| parse("xxacg 搜索页缺少主结果区或其侧栏边界"))?;

    // Keep the shared WordPress parser for the normal entry-title markup. The
    // fallback only handles the search template's additional h4.title cards.
    let mut items = parse_post_headings(main, base_url);
    static TITLE_HEADING: OnceLock<Regex> = OnceLock::new();
    static ANCHOR: OnceLock<Regex> = OnceLock::new();
    let heading = TITLE_HEADING.get_or_init(|| {
        Regex::new(
            r#"<h4\b[^>]*class=["'][^"']*\btitle\b[^"']*["'][^>]*>([\s\S]*?)</h4>"#,
        )
        .expect("xxacg title heading regex")
    });
    let anchor = ANCHOR.get_or_init(|| {
        Regex::new(r#"<a\b[^>]*href=(?:"([^"]*)"|'([^']*)')[^>]*>([\s\S]*?)</a>"#)
            .expect("xxacg anchor regex")
    });
    let base_origin = origin_of(base_url);
    for capture in heading.captures_iter(main) {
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
        items.push(SearchItem::new(
            decode_html_text(&anchor_capture[3]),
            url,
        ));
    }

    let mut items: Vec<SearchItem> = unique_items(items)
        .into_iter()
        .filter(|item| title_matches(&item.name, query))
        .collect();
    for item in &mut items {
        item.tags.push("Login".to_string());
    }
    Ok(items)
}

pub fn search_liang_zi_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_wordpress(LIANG_ZI_ACG, "https://lzacg.cc/", query, context, None)
}

pub fn search_xxacg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_wordpress_with(
        XXACG,
        "https://xxacg.net/",
        query,
        context,
        None,
        |html, effective| parse_xxacg_results(html, effective, query),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn html_response(body: impl Into<String>) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "text/html; charset=UTF-8".into(),
            body: body.into(),
        }
    }

    #[test]
    fn xxacg_keeps_only_matching_main_results_and_marks_login() {
        let transport = CannedTransport::new().with_response(
            "https://xxacg.net/?s=NUKITASHI",
            html_response(
                r#"
                <div class="col-md-8">
                  <article>
                    <h4 class="entry-title title">
                      <a href="/resources/nukitashi-2.html">NUKITASHI 2</a>
                    </h4>
                  </article>
                  <article>
                    <h4 class="title">
                      <a href="https://xxacg.net/resources/nukitashi.html">NUKITASHI</a>
                    </h4>
                  </article>
                  <article>
                    <h4 class="title">
                      <a href="/resources/unrelated.html">Summer Pockets</a>
                    </h4>
                  </article>
                </div>
                <aside class="col-md-4">
                  <h4 class="title">
                    <a href="/resources/sidebar.html">NUKITASHI sidebar</a>
                  </h4>
                </aside>
                "#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_xxacg("NUKITASHI", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.source_id, "searchgal.xxacg");
        assert_eq!(result.items.len(), 2);
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://xxacg.net/resources/nukitashi-2.html",
                "https://xxacg.net/resources/nukitashi.html"
            ]
        );
        assert!(result
            .items
            .iter()
            .all(|item| item.tags.len() == 1 && item.tags[0] == "Login"));
    }

    #[test]
    fn xxacg_empty_main_results_do_not_parse_sidebar_titles() {
        let transport = CannedTransport::new().with_response(
            "https://xxacg.net/?s=CLANNAD",
            html_response(
                r#"
                <div class="col-md-8">
                  <h2>未找到</h2>
                </div>
                <aside class="col-md-4">
                  <h4 class="title">
                    <a href="/resources/sidebar.html">CLANNAD sidebar</a>
                  </h4>
                  <h4 class="entry-title">
                    <a href="/resources/sidebar-2.html">CLANNAD sidebar 2</a>
                  </h4>
                </aside>
                "#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_xxacg("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.outcome, crate::resource_search::types::SourceOutcome::Empty);
        assert_eq!(result.source_id, "searchgal.xxacg");
        assert!(result.items.is_empty());
    }
}
