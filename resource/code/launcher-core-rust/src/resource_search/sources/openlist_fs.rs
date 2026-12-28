//! OpenList / Alist `/api/fs/search` pan sites.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::encode_path_segment;
use crate::resource_search::sources::common::{ensure_ok, json_body, remote, send, shape, timed};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};

pub const MAO_MAO_WANGPAN: SourceDescriptor = remote(
    "searchgal.mao-mao-wangpan",
    "MaoMaoWangPan.ts",
    "猫猫网盘",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::OpenListFs,
    SourceState::Enabled,
    None,
    "https://catcat.cloud",
);

pub const WEI_ZHI_YUNPAN: SourceDescriptor = remote(
    "searchgal.wei-zhi-yunpan",
    "WeiZhiYunPan.ts",
    "未知云盘",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::OpenListFs,
    SourceState::Enabled,
    None,
    "https://www.nullcloud.top",
);

pub const ZERO_FIVE: SourceDescriptor = remote(
    "searchgal.zero-five",
    "ZeroFive.ts",
    "05的资源小站",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::OpenListFs,
    SourceState::Enabled,
    None,
    "https://www.022016.xyz",
);

/// Only expose the site's GalGame partition in game resource searches.
const MAO_MAO_SHARE_PREFIX: &str = "/GalGame/SP后端1[GalGame分区]/";

pub(super) fn search_fs(
    descriptor: SourceDescriptor,
    api_url: &str,
    base_url: &str,
    parent: &str,
    share_prefix: Option<&str>,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(descriptor, || {
        let mut items = Vec::new();
        let mut page = 1;
        let mut received = 0;
        loop {
            let payload = serde_json::json!({
                "parent": parent,
                "keywords": query,
                "scope": 0,
                "page": page,
                "per_page": 999999,
                "password": "",
            });
            let response = send(
                context,
                HttpRequest::post_json(api_url, payload.to_string()),
            )?;
            ensure_ok(&response)?;
            let json = json_body(&response)?;
            // The pan software reports application level failures inside a 200.
            let message = json
                .get("message")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            if message != "success" {
                let code = json
                    .get("code")
                    .and_then(|value| value.as_u64())
                    .unwrap_or_default();
                return Err(shape(format!("源站接口 返回 {message}（code {code}）")));
            }
            let total = json.pointer("/data/total").and_then(|v| v.as_u64());
            if total == Some(0) {
                break;
            }
            let content = json
                .pointer("/data/content")
                .and_then(|value| value.as_array())
                .ok_or_else(|| shape("源站接口 返回异常：缺少 data.content"))?;

            received += content.len() as u64;
            for entry in content {
                let name = entry
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent = entry
                    .get("parent")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                if let Some(prefix) = share_prefix {
                    if !parent.starts_with(prefix) {
                        continue;
                    }
                }
                let path = format!("{}/{}", parent.trim_matches('/'), name);
                let encoded = path
                    .split('/')
                    .filter(|segment| !segment.is_empty())
                    .map(encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                items.push(
                    SearchItem::new(
                        name.trim(),
                        format!("{}/{encoded}", base_url.trim_end_matches('/')),
                    )
                    .with_directory(entry["is_dir"].as_bool().unwrap_or(false)),
                );
            }
            if content.is_empty()
                || total.is_some_and(|total| received >= total)
                || (total.is_none() && content.len() < 999999)
            {
                break;
            }
            if context.is_cancelled() {
                break;
            }
            page += 1;
        }
        Ok(items)
    })
}

pub fn search_mao_mao_wangpan(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    let mut result = search_fs(
        MAO_MAO_WANGPAN,
        "https://catcat.cloud/api/fs/search",
        "https://catcat.cloud",
        "/GalGame/",
        Some(MAO_MAO_SHARE_PREFIX),
        query,
        context,
    );
    for item in &mut result.items {
        if item.is_directory == Some(false) {
            item.tags.push("需要网页验证".to_string());
        }
    }
    result
}

pub fn search_wei_zhi_yunpan(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_fs(
        WEI_ZHI_YUNPAN,
        "https://www.nullcloud.top/api/fs/search",
        "https://www.nullcloud.top",
        "/",
        None,
        query,
        context,
    )
}

pub fn search_zero_five(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    search_fs(
        ZERO_FIVE,
        "https://www.022016.xyz/api/fs/search",
        "https://www.022016.xyz",
        "/",
        None,
        query,
        context,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn mao_mao_uses_restored_source_search_and_keeps_galgame_partition() {
        let endpoint = "https://catcat.cloud/api/fs/search";
        let transport = CannedTransport::new().with_response(endpoint, HttpResponse {
            status: 200,
            final_url: endpoint.into(),
            content_type: "application/json".into(),
            body: serde_json::json!({"code":200,"message":"success","data":{"total":2,"content":[
                {"name":"千恋万花.rar","parent":"/GalGame/SP后端1[GalGame分区]/合集","is_dir":false},
                {"name":"千恋万花","parent":"/comic/完结漫画","is_dir":true}
            ]}}).to_string(),
        });
        let config = SearchConfig::default();
        let result = search_mao_mao_wangpan("千恋万花", &SearchContext::new(&transport, &config));
        assert_eq!(result.items.len(), 1, "{result:?}");
        assert_eq!(result.items[0].is_directory, Some(false));
        assert!(result.items[0]
            .url
            .starts_with("https://catcat.cloud/GalGame/"));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, endpoint);
    }

    #[test]
    fn search_requests_full_pages_and_preserves_server_capped_pagination() {
        use crate::resource_search::transport::{HttpTransport, TransportError};
        struct Pages;
        impl HttpTransport for Pages {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                let payload: serde_json::Value =
                    serde_json::from_str(request.json_body.as_ref().unwrap()).unwrap();
                assert_eq!(payload["per_page"], 999999);
                let page = payload["page"].as_u64().unwrap();
                let range = if page == 1 { 0..2 } else { 2..3 };
                let content: Vec<_> = range
                    .map(|index| {
                        serde_json::json!({
                            "name":format!("千恋万花-{index}.7z"),"parent":"/Games","is_dir":false
                        })
                    })
                    .collect();
                Ok(HttpResponse { status:200, final_url:request.url.clone(),
                    content_type:"application/json".into(),
                    body:serde_json::json!({"code":200,"message":"success","data":{"total":3,"content":content}}).to_string() })
            }
        }
        let config = SearchConfig::default();
        let result = search_wei_zhi_yunpan("千恋万花", &SearchContext::new(&Pages, &config));
        assert_eq!(result.items.len(), 3, "{result:?}");
        assert!(result.items.last().unwrap().name.ends_with("2.7z"));
    }

    #[test]
    fn file_links_accept_a_relative_parent_and_encode_reserved_name_characters() {
        let transport = CannedTransport::new().with_response(
            "https://www.nullcloud.top/api/fs/search",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".into(),
                body: r#"{"message":"success","data":{"content":[{"name":"CLANNAD #1.zip","parent":"Games"}]}}"#.into(),
            },
        );
        let config = SearchConfig::default();
        let result = search_wei_zhi_yunpan("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items[0].url,
            "https://www.nullcloud.top/Games/CLANNAD%20%231.zip"
        );
    }
}
