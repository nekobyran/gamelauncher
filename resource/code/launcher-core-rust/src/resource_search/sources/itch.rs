//! itch.io free-project search adapter.
//!
//! `https://itch.io/search?q=` is anonymous and returns the normal game grid.
//! Paid projects carry a `price_tag` in their cell and are dropped here. The
//! returned URL is the real project page: itch's file endpoint is a POST that
//! issues a short-lived signed URL, so storing a direct file link would expire.
//! Reference client behaviour: <https://github.com/DragoonAethis/itch-dl>
//! (MIT); no code is copied.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, host_of, strip_html, unique_items,
};
use crate::resource_search::sources::common::{ensure_ok, html_body, send, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;

pub const ITCH_IO: SourceDescriptor = SourceDescriptor {
    id: "freeweb.itch-io",
    upstream_id: "itch-io",
    name: "itch.io",
    color: "pink",
    tags: &["NoReq", "DetailPage", "DirectLink", "FreeGame"],
    magic: false,
    kind: crate::resource_search::types::SourceKind::Remote,
    protocol: SourceProtocol::HtmlRegex,
    state: SourceState::Enabled,
    state_reason: None,
    home: "https://itch.io/",
    requires_config: false,
    explicit_only: false,
};

fn title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)<a\b([^>]*class="title game_link"[^>]*)>(.*?)</a>"#)
            .expect("itch title pattern")
    })
}

fn href_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r#"href="([^"]+)""#).expect("itch href pattern"))
}

pub fn search_itch(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(ITCH_IO, || {
        let url = format!(
            "https://itch.io/search?q={}",
            encode_query_value(query.trim())
        );
        let response = send(context, HttpRequest::get(url))?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;

        let mut items = Vec::new();
        let mut rest = html.as_str();
        while let Some(start) = rest.find("data-game_id=") {
            rest = &rest[start..];
            let end = rest[1..]
                .find("data-game_id=")
                .map(|index| index + 1)
                .unwrap_or(rest.len());
            let block = &rest[..end];
            rest = &rest[end..];
            if block.contains("price_tag") {
                continue;
            }
            let Some(capture) = title_pattern().captures(block) else {
                continue;
            };
            let Some(href) = href_pattern()
                .captures(&capture[1])
                .map(|href| decode_html_text(&href[1]))
            else {
                continue;
            };
            let Some(host) = host_of(&href) else {
                continue;
            };
            if !host.ends_with(".itch.io") {
                continue;
            }
            let name = strip_html(&decode_html_text(&capture[2]))
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::with_tags(
                name,
                href,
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
    fn skips_paid_cells_and_keeps_free_cells() {
        let html = r#"<div data-game_id="1" class="game_cell"><div class="game_cell_data"><div class="game_title"><a data-action="game_grid" href="https://studio.itch.io/free-game" data-label="game:1:title" class="title game_link">Free Game</a></div></div></div><div data-game_id="2" class="game_cell"><div class="game_cell_data"><div class="game_title"><a data-action="game_grid" href="https://studio.itch.io/paid-game" data-label="game:2:title" class="title game_link">Paid Game</a></div><div title="Pay $5" class="price_tag meta_tag"><div class="price_value">$5</div></div></div></div>"#;
        let free_block = &html[..html.find("data-game_id=\"2\"").unwrap()];
        assert!(!free_block.contains("price_tag"));
        let capture = title_pattern().captures(free_block).expect("free title");
        assert_eq!(&capture[2], "Free Game");
        let paid_block = &html[html.find("data-game_id=\"2\"").unwrap()..];
        assert!(paid_block.contains("price_tag"));
        assert_eq!(
            href_pattern()
                .captures(&title_pattern().captures(paid_block).unwrap()[1])
                .unwrap()[1]
                .to_string(),
            "https://studio.itch.io/paid-game"
        );
    }
}
