//! Resolves YueYao's public detail page to its OpenList download site.

use super::common::SourceOutcome;
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{get_page, invalid_url, path_of, resolution_failed};
use crate::resource_search::html::{decode_html_text, host_of, resolve_url};
use crate::resource_search::openlist_download;
use regex::Regex;
use std::sync::OnceLock;

pub const SOURCE_ID: &str = "searchgal.yue-yao";

pub fn is_detail_page(url: &str) -> bool {
    matches!(
        host_of(url).as_deref(),
        Some("www.sayafx.vip" | "sayafx.vip")
    ) && path_of(url).is_some_and(|path| {
        path != "/"
            && path != "/search.xml"
            && !path.starts_with("/api/")
            && !path.starts_with("/feed/")
    })
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    if !is_detail_page(url) {
        return Err(invalid_url("月谣详情地址无效"));
    }
    let page = get_page(context, url, None)?;
    let file_url = openlist_link(&page.body, &page.final_url)
        .ok_or_else(|| resolution_failed("月谣详情页没有公开网盘文件入口"))?;
    let catalogue = crate::resource_search::catalogue(context.config);
    let source = openlist_download::source_for_url(&file_url, &catalogue)
        .ok_or_else(|| resolution_failed("月谣文件页没有对应的 OpenList 来源"))?;
    openlist_download::resolve(source.id(), &file_url, context)
}

fn openlist_link(html: &str, base: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r#"(?i)(?:https?:)?//dl\.sayafx\.vip/[^"'\s<>]+"#).expect("YueYao OpenList link")
    });
    pattern
        .find(html)
        .map(|hit| decode_html_text(hit.as_str()).replace("&amp;", "&"))
        .map(|link| resolve_url(base, &link))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn resolves_detail_to_openlist_file_page() {
        let detail = "https://www.sayafx.vip/archives/123/";
        let file_page = "https://dl.sayafx.vip/Games/CLANNAD.rar";
        let transport = CannedTransport::new()
            .with_response(
                detail,
                HttpResponse {
                    status: 200,
                    final_url: detail.into(),
                    content_type: "text/html".into(),
                    body: format!(r#"<a href="{file_page}">下载</a>"#),
                },
            )
            .with_response(
                "https://dl.sayafx.vip/api/fs/get",
                HttpResponse {
                    status: 200,
                    final_url: "https://dl.sayafx.vip/api/fs/get".into(),
                    content_type: "application/json".into(),
                    body: r#"{"code":200,"data":{"name":"CLANNAD.rar","is_dir":false,"size":17,"raw_url":"https://game.sayafx.vip/CLANNAD.rar","sign":"fixture"}}"#.into(),
                },
            );
        let request = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("YueYao OpenList flow resolves");
        assert_eq!(
            request.url,
            "https://dl.sayafx.vip/d/Games/CLANNAD.rar?sign=fixture"
        );
        assert_eq!(request.file_name.as_deref(), Some("CLANNAD.rar"));
    }
}
