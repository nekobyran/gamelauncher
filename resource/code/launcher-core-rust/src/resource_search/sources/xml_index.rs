//! Static `search.xml` index sites.
//!
//! Upstream downloads the whole index and filters titles locally; the Rust host
//! keeps that behaviour so a query hit never depends on a live search endpoint.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{decode_html_text, resolve_url, title_matches};
use crate::resource_search::sources::common::{ensure_ok, remote, send, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;

pub const LI_SI_TAN_ACG: SourceDescriptor = remote(
    "searchgal.li-si-tan-acg",
    "LiSiTanACG.ts",
    "莉斯坦ACG",
    "lime",
    &["NoReq", "NoSplDrive"],
    false,
    SourceProtocol::XmlIndex,
    SourceState::Disabled,
    Some("已迁站 singureo.com 并改为 SPA 客户端搜索，原 search.xml 索引下线，无可调用接口，故停用"),
    "https://www.limulu.moe",
);

pub const YING_ZHI_GUANG: SourceDescriptor = remote(
    "searchgal.ying-zhi-guang",
    "YingZhiGuang.ts",
    "萤ノ光",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::XmlIndex,
    SourceState::Disabled,
    Some("上游迁移域名 yinghu.asia 的 search.xml 实测返回 404，现站点未提供游戏索引，故停用"),
    "https://www.yinghu.asia",
);

pub const YUE_YAO: SourceDescriptor = remote(
    "searchgal.yue-yao",
    "YueYao.ts",
    "月谣",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::XmlIndex,
    SourceState::Enabled,
    None,
    "https://www.sayafx.vip",
);

fn entry_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?s)<entry>.*?<title>(.*?)</title>.*?<url>(.*?)</url>.*?</entry>")
            .expect("xml index entry pattern")
    })
}

fn search_xml_index(
    descriptor: SourceDescriptor,
    data_url: &str,
    base_url: &str,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(descriptor, || {
        let response = send(context, HttpRequest::get(data_url))?;
        ensure_ok(&response)?;
        let mut items = Vec::new();
        for capture in entry_pattern().captures_iter(&response.body) {
            let raw_title = capture[1].trim();
            let title = decode_html_text(
                raw_title
                    .strip_prefix("<![CDATA[")
                    .and_then(|s| s.strip_suffix("]]>"))
                    .unwrap_or(raw_title),
            );
            let path = decode_html_text(capture[2].trim());
            if title.is_empty() || path.is_empty() || !title_matches(&title, query) {
                continue;
            }
            items.push(SearchItem::new(title, resolve_url(base_url, &path)));
        }
        Ok(items)
    })
}

pub fn search_li_si_tan_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_xml_index(
        LI_SI_TAN_ACG,
        "https://www.limulu.moe/search.xml",
        "https://www.limulu.moe",
        query,
        context,
    )
}

pub fn search_ying_zhi_guang(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_xml_index(
        YING_ZHI_GUANG,
        "https://www.yinghu.asia/search.xml",
        "https://www.yinghu.asia",
        query,
        context,
    )
}

pub fn search_yue_yao(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_xml_index(
        YUE_YAO,
        "https://www.sayafx.vip/search.xml",
        "https://www.sayafx.vip",
        query,
        context,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::{
        context::SearchConfig,
        transport::{CannedTransport, HttpResponse},
    };

    #[test]
    fn xml_matches_alias_case_and_decodes_titles_and_absolute_links() {
        let transport = CannedTransport::new().with_response("https://www.sayafx.vip/search.xml", HttpResponse {status:200,final_url:String::new(),content_type:"text/xml".into(),body:r#"<search><entry><title><![CDATA[【官中】AIR &amp; You]]></title><url>https://www.sayafx.vip/air/</url></entry><entry><title>其他文章</title><url>/other/</url></entry></search>"#.into()});
        let config = SearchConfig::default();
        let result = search_yue_yao("air", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "【官中】AIR & You",
                "https://www.sayafx.vip/air/"
            )]
        );
    }
}
