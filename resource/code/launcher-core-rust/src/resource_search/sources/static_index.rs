//! Sites that publish one static JSON index instead of a search endpoint.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{decode_html_text, strip_html, title_matches, unique_items};
use crate::resource_search::sources::common::{
    ensure_ok, html_body, json_body, remote, send, shape, timed,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const VNS: SourceDescriptor = remote(
    "searchgal.vns",
    "VNS.ts",
    "VNS",
    "lime",
    &["NoReq", "Fast"],
    false,
    SourceProtocol::StaticIndex,
    SourceState::Enabled,
    None,
    "https://vns.saop.cc/",
);

/// The site moved its index from `gal.saop.cc/data.json` to `vns.saop.cc/index.json`
/// (`https://vns.saop.cc/index.json` answers with the entry list, `1` item for
/// `ATRI` and `2` for `CLANNAD`). Entry bodies (`/p/<id>/`) live on the new host.
///
/// Entry pages redirect browsers to an unrelated site. Read their static
/// diversion section and return a verified resource link instead of the page.
const INDEX_URL: &str = "https://vns.saop.cc/index.json";
/// Origin the index used to publish, still present in every entry's `permalink`.
const LEGACY_ORIGIN: &str = "https://gal.saop.cc";
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

struct CachedIndex {
    fetched_at: Instant,
    entries: Vec<(String, String)>,
}

fn cache() -> &'static Mutex<Option<CachedIndex>> {
    static CACHE: OnceLock<Mutex<Option<CachedIndex>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn load_index(
    context: &SearchContext<'_>,
) -> Result<Vec<(String, String)>, crate::resource_search::sources::common::SourceError> {
    if let Some(cached) = cache().lock().expect("vns cache mutex").as_ref() {
        if cached.fetched_at.elapsed() < CACHE_TTL {
            return Ok(cached.entries.clone());
        }
    }
    let response = send(context, HttpRequest::get(INDEX_URL))?;
    ensure_ok(&response)?;
    let json = json_body(&response)?;
    let list = json
        .as_array()
        .ok_or_else(|| shape("源站接口 返回异常：索引不是数组"))?;
    let mut entries = Vec::with_capacity(list.len());
    for entry in list {
        let title = entry
            .get("title")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let permalink = entry
            .get("permalink")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if title.is_empty() || permalink.is_empty() {
            continue;
        }
        // The stored permalinks still point at the retired origin, which now
        // bounces to an unrelated page. Only the origin is rewritten; the entry
        // path stays exactly as the index published it.
        let permalink = match permalink.strip_prefix(LEGACY_ORIGIN) {
            Some(path) => format!("https://vns.saop.cc{path}"),
            None => permalink.to_string(),
        };
        entries.push((title.to_string(), permalink));
    }
    let mut guard = cache().lock().expect("vns cache mutex");
    *guard = Some(CachedIndex {
        fetched_at: Instant::now(),
        entries: entries.clone(),
    });
    Ok(entries)
}

pub fn search_vns(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(VNS, || {
        let entries = load_index(context)?;
        let mut items = Vec::new();
        for (title, permalink) in entries
            .into_iter()
            .filter(|(title, _)| title_matches(title, query))
        {
            let response = send(context, HttpRequest::get(permalink))?;
            ensure_ok(&response)?;
            // The source already publishes the resource links. Opening or
            // downloading them is a user action, not part of title discovery.
            items.extend(diversion_links(&title, &html_body(&response)?));
        }
        Ok(unique_items(items))
    })
}

fn diversion_links(title: &str, html: &str) -> Vec<SearchItem> {
    static SECTION: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    let section = SECTION.get_or_init(|| {
        Regex::new(r#"(?s)<h2\b[^>]*>\s*分流\s*</h2>(.*?)(?:</article>|<h2\b|$)"#)
            .expect("vns diversion section")
    });
    let link = LINK.get_or_init(|| {
        Regex::new(r#"(?s)<a\b[^>]*href=(?:"([^"]+)"|'([^']+)'|([^\s>]+))[^>]*>(.*?)</a>"#)
            .expect("vns diversion links")
    });
    let Some(section) = section.captures(html) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for capture in link.captures_iter(&section[1]) {
        if !strip_html(&capture[4]).contains("点击下载") {
            continue;
        }
        let href = capture
            .get(1)
            .or_else(|| capture.get(2))
            .or_else(|| capture.get(3))
            .expect("href capture")
            .as_str();
        let url = decode_html_text(href);
        // OpenList's file page is stable, unlike its signed /d/ download URL.
        let url = match url.strip_prefix("https://zi0.cc/d/") {
            Some(path) => format!("https://zi0.cc/{}", path.split('?').next().unwrap_or(path)),
            None => url,
        };
        items.push(SearchItem::new(title, url));
    }
    unique_items(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_index_matches_title_punctuation_without_probing_each_download_link() {
        use crate::resource_search::{
            context::SearchConfig,
            transport::{CannedTransport, HttpResponse},
        };
        *cache().lock().unwrap() = None;
        let transport = CannedTransport::new()
            .with_response(INDEX_URL, HttpResponse { status:200,final_url:INDEX_URL.into(),content_type:"application/json".into(),
                body:r#"[{"title":"千恋＊万花 / Senren * Banka","permalink":"https://vns.saop.cc/p/10953/"}]"#.into() })
            .with_response("https://vns.saop.cc/p/10953/",HttpResponse { status:200,final_url:String::new(),content_type:"text/html".into(),
                body:r#"<h2>分流</h2><a href="https://pan.test/game.7z">点击下载</a></article>"#.into() });
        let config = SearchConfig::default();
        let result = search_vns("千恋万花", &SearchContext::new(&transport, &config));
        *cache().lock().unwrap() = None;
        assert_eq!(result.count, 1, "{result:?}");
        assert_eq!(result.items[0].url, "https://pan.test/game.7z");
    }

    #[test]
    fn diversion_uses_resource_links_and_not_the_redirecting_entry() {
        let html = r#"<a href="https://wrong.example/">推荐</a>
          <h2 id=分流>分流</h2><ol><li><a href="https://zi0.cc/">梓澪</a>
          <a href="https://zi0.cc/d/games/CLANNAD.zip?sign=fixture">点击下载</a></li></ol>
          </article><a href="https://footer.example/">footer</a>"#;
        let links = diversion_links("CLANNAD", html);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "https://zi0.cc/games/CLANNAD.zip");
        assert!(links[0].name.contains("CLANNAD"));
    }
}
