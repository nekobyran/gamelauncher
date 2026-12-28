//! ノベルゲームコレクション (NovelGameCollection) free visual novel search.
//!
//! The public search box on `/games/index` navigates to
//! `/games/index?title=<keyword>`; each hit links to a stable
//! `/games/show/<id>` introduction page. The site terms require linking to the
//! introduction page rather than a game file or delivery server, so this
//! adapter deliberately returns detail pages only.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{decode_html_text, encode_query_value, unique_items};
use crate::resource_search::sources::common::{ensure_ok, html_body, remote, send, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;

pub const NOVELGAME: SourceDescriptor = remote(
    "freeweb.novelgame",
    "novelgame",
    "ノベルゲームコレクション",
    "white",
    &["NoReq", "DetailPage", "BrowserGame", "Freeware"],
    false,
    SourceProtocol::HtmlRegex,
    SourceState::Enabled,
    None,
    "https://novelgame.jp/",
);

const ORIGIN: &str = "https://novelgame.jp";

fn result_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?s)<a href="/games/show/(?P<id>\d+)"[^>]*>\s*<div class="thumbnail">.*?</div>\s*<div class="gameTextWrap">\s*<strong>(?P<name>.*?)</strong>"#,
        )
        .expect("novelgame result pattern")
    })
}

pub fn search_novelgame(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(NOVELGAME, || {
        let url = format!(
            "{ORIGIN}/games/index?title={}",
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(url))?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;

        let mut items = Vec::new();
        for capture in result_pattern().captures_iter(&html) {
            let name = decode_html_text(&capture["name"]).trim().to_string();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::with_tags(
                name,
                format!("{ORIGIN}/games/show/{}", &capture["id"]),
                vec![
                    "DetailPage".to_string(),
                    "BrowserGame".to_string(),
                    "Freeware".to_string(),
                ],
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

    #[test]
    fn parses_filtered_search_hits() {
        let endpoint =
            "https://novelgame.jp/games/index?title=%E5%85%AC%E8%A1%86%E9%9B%BB%E8%A9%B1";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "text/html; charset=utf-8".into(),
                body: r#"
                    <span class="count">2 件</span>
                    <ul class="gameList listView">
                    <li><a href="/games/show/10150" class="">
                    <div class="thumbnail"><img src="https://cdn.invalid/a.png" alt="東京デジタル"></div>
                    <div class="gameTextWrap"><strong>東京デジタル</strong></div></a></li>
                    <li><a href="/games/show/1059" class="">
                    <div class="thumbnail"><img src="https://cdn.invalid/b.png" alt="公衆電話"></div>
                    <div class="gameTextWrap"><strong>公衆電話</strong></div></a></li>
                    </ul>
                "#
                .into(),
            },
        );
        let config = SearchConfig::default();
        let result = search_novelgame("公衆電話", &SearchContext::new(&transport, &config));

        assert_eq!(result.items.len(), 2, "{result:?}");
        assert_eq!(result.items[0].name, "東京デジタル");
        assert_eq!(result.items[1].url, "https://novelgame.jp/games/show/1059");
        assert_eq!(result.items[1].is_directory, None);
    }
}
