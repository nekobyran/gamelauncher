//! Vector freeware library adapter.
//!
//! Vector's public download search lives on `search.vector.co.jp` and is
//! separate from the commercial shop search. Each hit links to a stable
//! `seNNNNNN` detail page. The `se` and download-page `fh` numbers are not the
//! same, so this adapter deliberately returns the detail URL; the download
//! resolver resolves the stable detail page through Vector's download pages
//! before handing a file to the native download queue.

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

pub const VECTOR_FREEWARE: SourceDescriptor = SourceDescriptor {
    id: "freeweb.vector-freeware",
    upstream_id: "vector-freeware",
    name: "Vector",
    color: "white",
    tags: &["NoReq", "DirectLink", "Freeware"],
    magic: false,
    kind: crate::resource_search::types::SourceKind::Remote,
    protocol: SourceProtocol::HtmlRegex,
    state: SourceState::Enabled,
    state_reason: None,
    home: "https://www.vector.co.jp/",
    requires_config: false,
    explicit_only: false,
};

fn result_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?s)<h2 class="item"><a href="(?:https?:)?//www\.vector\.co\.jp/soft/(?P<category>[a-z0-9]+)/game/se(?P<id>\d+)\.html" class="fn url">(?P<name>.*?)</a>"#,
        )
        .expect("vector result pattern")
    })
}

pub fn search_vector_freeware(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(VECTOR_FREEWARE, || {
        let url = format!(
            "https://search.vector.co.jp/search?query={}",
            encode_query_value(query.trim())
        );
        let response = send(
            context,
            HttpRequest::get(url).with_response_charset("euc-jp"),
        )?;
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
            let category = &capture["category"];
            let id = &capture["id"];
            let detail = format!("https://www.vector.co.jp/soft/{category}/game/se{id}.html");
            items.push(SearchItem::with_tags(
                name,
                detail,
                vec!["DetailPage".to_string(), "Freeware".to_string()],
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
        let html = r#"<h2 class="item"><a href="//www.vector.co.jp/soft/winnt/game/se292529.html" class="fn url">ギャルゲーマスター J 1.0</a>"#;
        let capture = result_pattern().captures(html).expect("hit");
        assert_eq!(&capture["category"], "winnt");
        assert_eq!(&capture["id"], "292529");
        assert_eq!(&capture["name"], "ギャルゲーマスター J 1.0");
    }
}
