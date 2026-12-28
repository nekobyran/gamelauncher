//! Xinhuan's public search API and visible download information.

use super::common::{bad_status, json_body, send, shape, timed};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, host_of, strip_html, title_matches, unique_items,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{SearchItem, SourceDescriptor, SourceSearchResult};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const SEARCH_API: &str = "https://api.xhcyv.com/api/v1/search/threads";
const PAGE_SIZE: usize = 20;
const MAX_SEARCH_PAGES: usize = 50;
const SEARCH_BUDGET: Duration = Duration::from_secs(8);
const DETAIL_BUDGET: Duration = Duration::from_secs(8);

static GAME_CATEGORY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:游戏|game|gal|pc|mod(?:/整合/adv)?|安卓|android|krkr|ons)\s*$")
        .expect("Xinhuan game category")
});
static LOGIN_GATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"需要登录后才能解锁|登录后解锁").expect("Xinhuan login gate"));
static LINE_BREAK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").expect("Xinhuan line break"));

pub(super) fn search(
    source: SourceDescriptor,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(source, || {
        let mut items = Vec::new();
        let search_deadline = Instant::now() + SEARCH_BUDGET;
        let mut page = 1;
        let mut has_more = true;
        while has_more
            && page <= MAX_SEARCH_PAGES
            && !context.is_cancelled()
            && Instant::now() < search_deadline
        {
            let endpoint = format!(
                "{SEARCH_API}?q={}&page={page}&page_size={PAGE_SIZE}",
                encode_query_value(query.trim())
            );
            let remaining = search_deadline.saturating_duration_since(Instant::now());
            let request = HttpRequest::get(endpoint).with_timeout(remaining.min(SEARCH_BUDGET));
            let response = match send(context, request) {
                Ok(response) => response,
                Err(error) if page == 1 => return Err(error),
                Err(_) => break,
            };
            if !response.is_ok() {
                if page == 1 {
                    return Err(bad_status(response.status));
                }
                break;
            }
            let json = match json_body(&response) {
                Ok(json) => json,
                Err(error) if page == 1 => return Err(error),
                Err(_) => break,
            };
            let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
            if code != 0 {
                if page == 1 {
                    let message = json
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("缺少 data.items");
                    return Err(shape(format!("芯幻搜索接口返回异常 {code}：{message}")));
                }
                break;
            }
            let entries = json
                .pointer("/data/items")
                .and_then(Value::as_array)
                .ok_or_else(|| shape("芯幻搜索接口返回异常：缺少 data.items"))?;
            if entries.is_empty() {
                break;
            }
            for entry in entries {
                push_entry(&mut items, source, query, entry);
            }
            has_more = json
                .pointer("/data/pagination/has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            page += 1;
        }

        let mut results = Vec::new();
        let deadline = Instant::now() + DETAIL_BUDGET;
        for mut item in items {
            if item
                .tags
                .iter()
                .any(|tag| tag == "需要登录解锁" || tag == "访问受限")
            {
                results.push(item);
                continue;
            }
            let timeout = deadline.saturating_duration_since(Instant::now());
            if !timeout.is_zero() {
                let request =
                    HttpRequest::get(&item.url).with_timeout(timeout.min(Duration::from_secs(3)));
                if let Ok(response) = send(context, request) {
                    if response.is_ok() {
                        results.extend(post_downloads(&mut item, &response.body));
                    }
                }
            }
            results.push(item);
        }
        Ok(unique_items(results))
    })
}

fn push_entry(
    items: &mut Vec<SearchItem>,
    source: SourceDescriptor,
    query: &str,
    entry: &Value,
) {
    let name = entry
        .get("title")
        .and_then(Value::as_str)
        .map(decode_html_text)
        .unwrap_or_default();
    let path = entry
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let category = entry
        .pointer("/category/name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if name.is_empty()
        || path.is_empty()
        || !GAME_CATEGORY.is_match(category.trim())
        || !title_matches(&name, query)
    {
        return;
    }
    let url = if path.starts_with("http://") || path.starts_with("https://") {
        path.to_string()
    } else {
        format!("{}{}", source.home.trim_end_matches('/'), path)
    };
    let mut item = SearchItem::new(name, url);
    let login_required = entry
        .get("login_required")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let restricted = entry
        .get("restricted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let download_points = entry
        .get("download_points")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if login_required {
        item.tags.push("需要登录解锁".to_string());
    }
    if restricted && !login_required {
        item.tags.push("访问受限".to_string());
    }
    if download_points > 0 {
        item.tags.push("需积分解锁".to_string());
    }
    items.push(item);
}

fn post_downloads(item: &mut SearchItem, html: &str) -> Vec<SearchItem> {
    let Some((_, body)) = html.split_once("<div class=\"prose-bbs\">") else {
        return Vec::new();
    };
    let body = body.split("</article>").next().unwrap_or(body);
    // The lock notice lives outside the prose block, so inspect the whole post.
    if LOGIN_GATE.is_match(html) {
        item.tags.push("需要登录解锁".to_string());
        return Vec::new();
    }
    let body = LINE_BREAK.replace_all(body, " ");
    let text = decode_html_text(&strip_html(&body));
    unique_items(
        text.split_whitespace()
            .filter_map(|raw| {
                let url = raw.trim_matches(&[',', ';', '，', '；', '、', ')', '）'][..]);
                if !url.starts_with("https://") || !url.contains("/s/") {
                    return None;
                }
                let host = host_of(url)?;
                matches!(
                    host.as_str(),
                    "pan.quark.cn" | "pan.xunlei.com" | "drive.uc.cn" | "pan.baidu.com"
                )
                .then(|| SearchItem::with_tags(&item.name, url, vec!["网盘分享".into()]))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::{SearchConfig, SearchContext};
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn public_search_filters_game_categories_and_preserves_br_separated_shares() {
        let query = "测试游戏";
        let endpoint = format!(
            "{SEARCH_API}?q={}&page=1&page_size={PAGE_SIZE}",
            encode_query_value(query)
        );
        let transport = CannedTransport::new()
            .with_response(
                endpoint,
                HttpResponse {
                    status: 200,
                    final_url: SEARCH_API.into(),
                    content_type: "application/json".into(),
                    body: r#"{"code":0,"message":"success","data":{"items":[
                        {"title":"测试游戏 公开","url":"/101","category":{"name":"游戏"},"download_points":0},
                        {"title":"测试游戏 积分","url":"/102","category":{"name":"MOD/整合/ADV"},"download_points":5},
                        {"title":"测试游戏 写真","url":"/103","category":{"name":"三次元"},"download_points":0},
                        {"title":"测试游戏 权限","url":"/104","category":{"name":"游戏"},"restricted":true},
                        {"title":"测试游戏 登录","url":"/105","category":{"name":"游戏"},"login_required":true}
                    ],"pagination":{"page":1,"page_size":20,"total":5,"has_more":false}}}"#
                    .into(),
                },
            )
            .with_response(
                "https://neohent.ai/101",
                HttpResponse {
                    status: 200,
                    final_url: "https://neohent.ai/101".into(),
                    content_type: "text/html".into(),
                    body: r#"<div class="prose-bbs"><p>https://pan.quark.cn/s/example<br />https://pan.xunlei.com/s/example<br /><a href="https://drive.uc.cn/s/example">https://drive.uc.cn/s/example</a></p></div></article><p>https://pan.quark.cn/s/hidden</p>"#
                        .into(),
                },
            )
            .with_response(
                "https://neohent.ai/102",
                HttpResponse {
                    status: 200,
                    final_url: "https://neohent.ai/102".into(),
                    content_type: "text/html".into(),
                    body: r#"<div class="prose-bbs"><p>公开正文没有分享地址</p></div></article>"#
                        .into(),
                },
            );
        let source = crate::resource_search::sources::duolan::sources()
            .into_iter()
            .find(|source| source.descriptor.id == "duolan.xinhuan")
            .unwrap();
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        let result = (source.search)(query, &context);

        assert_eq!(result.outcome, crate::resource_search::types::SourceOutcome::Ok);
        assert!(result
            .items
            .iter()
            .any(|item| item.url == "https://neohent.ai/101"));
        assert!(result.items.iter().any(|item| {
            item.url == "https://neohent.ai/102"
                && item.tags.iter().any(|tag| tag == "需积分解锁")
                && !item.tags.iter().any(|tag| tag == "需要登录解锁")
        }));
        assert!(!result
            .items
            .iter()
            .any(|item| item.url == "https://neohent.ai/103"));
        assert!(result.items.iter().any(|item| {
            item.url == "https://neohent.ai/104"
                && item.tags.iter().any(|tag| tag == "访问受限")
                && !item.tags.iter().any(|tag| tag == "需要登录解锁")
        }));
        assert!(result.items.iter().any(|item| {
            item.url == "https://neohent.ai/105"
                && item.tags.iter().any(|tag| tag == "需要登录解锁")
        }));
        let share_urls: Vec<_> = result
            .items
            .iter()
            .filter(|item| item.tags.iter().any(|tag| tag == "网盘分享"))
            .map(|item| item.url.as_str())
            .collect();
        assert_eq!(
            share_urls,
            [
                "https://pan.quark.cn/s/example",
                "https://pan.xunlei.com/s/example",
                "https://drive.uc.cn/s/example"
            ]
        );
        let request_urls: Vec<_> = transport
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| request.url.clone())
            .collect();
        assert!(request_urls
            .iter()
            .any(|url| url.as_str() == "https://neohent.ai/102"));
        assert!(!request_urls
            .iter()
            .any(|url| url.as_str() == "https://neohent.ai/104"));
        assert!(!request_urls
            .iter()
            .any(|url| url.as_str() == "https://neohent.ai/105"));
    }

    #[test]
    fn public_search_follows_has_more_and_keeps_filters_on_later_pages() {
        let query = "测试分页";
        let encoded = encode_query_value(query);
        let first = format!("{SEARCH_API}?q={encoded}&page=1&page_size={PAGE_SIZE}");
        let second = format!("{SEARCH_API}?q={encoded}&page=2&page_size={PAGE_SIZE}");
        let transport = CannedTransport::new()
            .with_response(
                first.clone(),
                HttpResponse {
                    status: 200,
                    final_url: first.clone(),
                    content_type: "application/json".into(),
                    body: r#"{"code":0,"message":"success","data":{"items":[
                        {"title":"测试分页 第一页","url":"/201","category":{"name":"游戏"}}
                    ],"pagination":{"page":1,"page_size":20,"total":21,"has_more":true}}}"#
                        .into(),
                },
            )
            .with_response(
                second.clone(),
                HttpResponse {
                    status: 200,
                    final_url: second.clone(),
                    content_type: "application/json".into(),
                    body: r#"{"code":0,"message":"success","data":{"items":[
                        {"title":"测试分页 第二页","url":"/202","category":{"name":"GAL"}},
                        {"title":"其他作品","url":"/203","category":{"name":"游戏"}},
                        {"title":"测试分页 写真","url":"/204","category":{"name":"三次元"}}
                    ],"pagination":{"page":2,"page_size":20,"total":21,"has_more":false}}}"#
                        .into(),
                },
            )
            .with_response(
                "https://neohent.ai/201",
                HttpResponse {
                    status: 200,
                    final_url: "https://neohent.ai/201".into(),
                    content_type: "text/html".into(),
                    body: r#"<div class="prose-bbs"><p>公开正文没有分享地址</p></div></article>"#
                        .into(),
                },
            )
            .with_response(
                "https://neohent.ai/202",
                HttpResponse {
                    status: 200,
                    final_url: "https://neohent.ai/202".into(),
                    content_type: "text/html".into(),
                    body: r#"<div class="prose-bbs"><p>公开正文没有分享地址</p></div></article>"#
                        .into(),
                },
            );
        let source = crate::resource_search::sources::duolan::sources()
            .into_iter()
            .find(|source| source.descriptor.id == "duolan.xinhuan")
            .unwrap();
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        let result = (source.search)(query, &context);

        let urls: Vec<_> = result.items.iter().map(|item| item.url.as_str()).collect();
        assert!(urls.contains(&"https://neohent.ai/201"));
        assert!(urls.contains(&"https://neohent.ai/202"));
        assert!(!urls.contains(&"https://neohent.ai/203"));
        assert!(!urls.contains(&"https://neohent.ai/204"));
        let requests: Vec<_> = transport
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| request.url.clone())
            .collect();
        assert!(requests.contains(&first));
        assert!(requests.contains(&second));
        assert!(!requests.iter().any(|url| url.contains("page=3")));
    }

    #[test]
    fn visible_share_block_yields_supported_urls() {
        let mut item = SearchItem::new("测试游戏", "https://neohent.ai/298797");
        let extra = post_downloads(
            &mut item,
            r#"<div class="prose-bbs"><div>
                https://pan.quark.cn/s/example
                https://pan.xunlei.com/s/example
                https://drive.uc.cn/s/example
                https://example.com/s/ignored
            </div></article><p>https://pan.quark.cn/s/hidden</p>"#,
        );

        assert!(item.tags.is_empty());
        assert_eq!(extra.len(), 3);
        assert_eq!(
            extra
                .iter()
                .map(|item| item.url.as_str())
                .collect::<Vec<_>>(),
            [
                "https://pan.quark.cn/s/example",
                "https://pan.xunlei.com/s/example",
                "https://drive.uc.cn/s/example"
            ]
        );
    }

    #[test]
    fn login_gate_outside_prose_blocks_hidden_shares() {
        let mut item = SearchItem::new("测试资源", "https://neohent.ai/356923");
        let extra = post_downloads(
            &mut item,
            r#"<div class="prose-bbs"><p>https://pan.baidu.com/s/hidden</p></div>
               <section><div>为防止资源被炸档，需要登录后才能解锁</div>
               <button>登录后解锁</button></section>"#,
        );

        assert_eq!(item.tags, ["需要登录解锁"]);
        assert!(extra.is_empty());
    }
}
