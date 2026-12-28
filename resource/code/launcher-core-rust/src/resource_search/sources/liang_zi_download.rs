//! Resolves LiangZiACG's public WordPress article to its OpenList entry.

use super::common::SourceOutcome;
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{
    get_page, invalid_url, is_archive_name, path_of, resolution_failed,
};
use crate::resource_search::html::{
    decode_html_text, host_of, is_http_url, origin_of, resolve_url,
};
use crate::resource_search::openlist_download;
use crate::resource_search::sources::common::SourceError;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

const SITE_HOST: &str = "lzacg.cc";
const OPENLIST_HOST: &str = "ods.lzacg.one";

pub fn is_detail_page(url: &str) -> bool {
    if !matches!(
        host_of(url).as_deref(),
        Some(SITE_HOST) | Some("www.lzacg.cc")
    ) {
        return false;
    }
    let Some(path) = path_of(url) else {
        return false;
    };
    let id = path.trim_matches('/');
    !id.is_empty() && id.chars().all(|character| character.is_ascii_digit())
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    if !is_detail_page(url) {
        return Err(invalid_url("量子ACG 详情地址无效"));
    }
    let page = get_page(context, url, None)?;
    let article = article_html(&page.body);
    let base = if page.final_url.is_empty() {
        url
    } else {
        page.final_url.as_str()
    };
    let links = public_openlist_links(article, base);
    let Some(folder) = links.first() else {
        if login_required(article) {
            return Err(SourceError::new(
                "download_requires_login",
                "量子ACG 详情要求登录后查看，请打开网页登录后处理",
            ));
        }
        return Err(resolution_failed(
            "量子ACG 详情没有公开的 OpenList 游戏文件入口",
        ));
    };
    if links.len() > 1 {
        return Err(SourceError::new(
            "download_requires_web",
            "量子ACG 详情公开多个 OpenList 入口，请打开网页选择",
        ));
    }
    if is_archive_name(path_of(folder).unwrap_or_default()) {
        openlist_download::resolve_public_file(folder, context)
    } else {
        openlist_download::resolve_directory(folder, context)
    }
}

fn article_html(html: &str) -> &str {
    let Some(start) = html.find("<article") else {
        return html;
    };
    let body = &html[start..];
    match body.find("</article>") {
        Some(end) => &body[..end],
        None => body,
    }
}

fn public_openlist_links(html: &str, base: &str) -> Vec<String> {
    static ANCHOR: OnceLock<Regex> = OnceLock::new();
    let anchor = ANCHOR.get_or_init(|| {
        Regex::new(r#"(?is)<a\b[^>]*\bhref\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))[^>]*>"#)
            .expect("LiangZiACG anchor")
    });
    let mut seen = BTreeSet::new();
    let mut links = Vec::new();
    for capture in anchor.captures_iter(html) {
        let Some(href) = capture
            .get(1)
            .or_else(|| capture.get(2))
            .or_else(|| capture.get(3))
        else {
            continue;
        };
        let url = resolve_url(base, &decode_html_text(href.as_str()));
        if !is_http_url(&url) || host_of(&url).as_deref() != Some(OPENLIST_HOST) {
            continue;
        }
        let Some(path) = path_of(&url) else {
            continue;
        };
        let lower = path.to_ascii_lowercase();
        if path == "/"
            || lower.starts_with("/api/")
            || lower.starts_with("/apk/")
            || lower.starts_with("/tool/")
            || lower.ends_with(".apk")
        {
            continue;
        }
        let origin = origin_of(&url).unwrap_or_default();
        let key = format!("{origin}{}", path.trim_end_matches('/'));
        if seen.insert(key) {
            links.push(url);
        }
    }
    links
}

fn login_required(html: &str) -> bool {
    [
        "需要登录后才能解锁",
        "登录后解锁",
        "登录后查看",
        "请先登录",
        "请登录后操作",
    ]
    .iter()
    .any(|marker| html.contains(marker))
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
            content_type: "text/html; charset=utf-8".into(),
            body: body.into(),
        }
    }

    fn json_response(body: impl Into<String>) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn one_public_folder_is_listed_and_its_single_archive_is_enqueued() {
        let detail = "https://lzacg.cc/2186";
        let folder = "https://ods.lzacg.one/kr/029/";
        let file = "https://ods.lzacg.one/d/kr/029/029.zip?sign=fixture";
        let transport = CannedTransport::new()
            .with_response(
                detail,
                html_response(
                    r#"<header>登录</header><article><a href="https://ods.lzacg.one/kr/029/">OSS</a>
                    <a href="https://ods.lzacg.one/kr/029/">重复</a>
                    <a href="https://mega.nz/folder/fixture">MEGA</a>
                    <a href="https://ods.lzacg.one/tool/public/Tyranor-Next.apk">工具</a></article>"#,
                ),
            )
            .with_response(
                "https://ods.lzacg.one/api/fs/list",
                json_response(
                    r#"{"code":200,"message":"success","data":{"content":[{"name":"029.zip","is_dir":false,"size":953064877},{"name":"cover.webp","is_dir":false,"size":10}],"total":2}}"#,
                ),
            )
            .with_response(
                "https://ods.lzacg.one/api/fs/get",
                json_response(
                    r#"{"code":200,"message":"success","data":{"name":"029.zip","is_dir":false,"size":953064877,"raw_url":"https://oss.lzacg.one/kr/029/029.zip","sign":"fixture"}}"#,
                ),
            );
        let request = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("public LiangZiACG article resolves");
        assert_eq!(request.url, file);
        assert_eq!(request.file_name.as_deref(), Some("029.zip"));
        assert_eq!(request.content_length, Some(953064877));
        assert_eq!(request.referrer.as_deref(), Some(folder));
        assert_eq!(request.partition.as_deref(), Some("ods.lzacg.one"));
        assert!(
            crate::resource_search::direct_download::is_public_download_page(
                super::super::wordpress::LIANG_ZI_ACG.id,
                detail,
            )
        );

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        let listed: serde_json::Value =
            serde_json::from_str(requests[1].json_body.as_deref().unwrap()).unwrap();
        assert_eq!(listed["path"], "/kr/029");
        let fetched: serde_json::Value =
            serde_json::from_str(requests[2].json_body.as_deref().unwrap()).unwrap();
        assert_eq!(fetched["path"], "/kr/029/029.zip");
        assert_eq!(requests[2].referer.as_deref(), Some(folder));
    }

    #[test]
    fn login_gate_stays_a_visible_web_requirement() {
        let detail = "https://lzacg.cc/9999";
        let transport = CannedTransport::new().with_response(
            detail,
            html_response("<article><p>该内容需要登录后才能解锁</p></article>"),
        );
        let error = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_requires_login");
        assert!(error.message.contains("登录"));
    }

    #[test]
    fn multiple_public_folders_are_not_chosen_arbitrarily() {
        let detail = "https://lzacg.cc/9998";
        let transport = CannedTransport::new().with_response(
            detail,
            html_response(
                r#"<article><a href="https://ods.lzacg.one/kr/001/">PC</a>
                <a href="https://ods.lzacg.one/kr/002/">HD</a></article>"#,
            ),
        );
        let error = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_requires_web");
    }
}
