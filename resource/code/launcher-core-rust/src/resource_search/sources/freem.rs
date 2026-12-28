//! Freem! free-game search adapter.
//!
//! Freem's public search endpoint (`/search/?keyword=`) is anonymous and its
//! result list links to `/win/game/<id>` detail pages. The actual archive link
//! is issued on `/dl/win/<id>` and expires after a short period, so this adapter
//! returns the stable detail page instead of persisting a one-time URL.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, strip_html, unique_items,
};
use crate::resource_search::sources::common::{ensure_ok, html_body, send, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;

pub const FREEM: SourceDescriptor = SourceDescriptor {
    id: "freeweb.freem",
    upstream_id: "freem",
    name: "Freem!",
    color: "white",
    tags: &["NoReq", "DetailPage", "DirectLink", "Freeware"],
    magic: false,
    kind: crate::resource_search::types::SourceKind::Remote,
    protocol: SourceProtocol::HtmlRegex,
    state: SourceState::Enabled,
    state_reason: None,
    home: "https://www.freem.ne.jp/",
    requires_config: false,
    explicit_only: false,
};

fn result_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?s)<li class="col">\s*<a href="/win/game/(?P<id>\d+)">\s*<figure class="thumb">.*?</figure>\s*<h3 class="pc">(?:<span class="rank-number"></span>)?(?P<name>.*?)</h3>"#,
        )
        .expect("freem result pattern")
    })
}

pub fn search_freem(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(FREEM, || {
        let url = format!(
            "https://www.freem.ne.jp/search/?keyword={}",
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(url))?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;

        let mut items = Vec::new();
        for capture in result_pattern().captures_iter(&html) {
            let name = strip_html(&decode_html_text(&capture["name"]))
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::with_tags(
                name,
                format!("https://www.freem.ne.jp/win/game/{}", &capture["id"]),
                vec!["DetailPage".to_string(), "FreeGame".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_hits() {
        let html = r#"<li class="col">            <a href="/win/game/32951">              <figure class="thumb"><img alt="x"></figure>              <h3 class="pc"><span class="rank-number"></span>ハピサマ！ -Happy Summer Memories-（ベータ版）</h3>            </a></li>"#;
        let capture = result_pattern().captures(html).expect("hit");
        assert_eq!(&capture["id"], "32951");
        assert_eq!(
            &capture["name"],
            "ハピサマ！ -Happy Summer Memories-（ベータ版）"
        );
    }
}
