//! Resolves DaoHeGAL's public detail page to its public archive URL.

use super::common::{ensure_ok, json_body, send, SourceOutcome};
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{
    enqueue, file_name, invalid_url, path_of, resolution_failed,
};
use crate::resource_search::html::{host_of, is_http_url, resolve_url};
use crate::resource_search::transport::HttpRequest;
use serde_json::{json, Value};

pub const SOURCE_ID: &str = "searchgal.dao-he-gal";

const SITE: &str = "https://inarigal.com";
const DETAIL_API: &str = "https://inarigal.com/api/pages/detail";
const DOWNLOAD_GROUPS: &[&str] = &["translated", "original", "ai_translated"];

pub fn is_detail_page(url: &str) -> bool {
    detail_id(url).is_some()
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let id = detail_id(url).ok_or_else(|| invalid_url("稻荷GAL 详情地址无效"))?;
    let response = send(
        context,
        HttpRequest::post_json(
            DETAIL_API,
            json!({
                "id": id,
                "nsfw": "1",
                "include_hidden_intro": 0,
                "fresh": 0,
            })
            .to_string(),
        )
        .with_referer(url)
        .with_header("x-nsfw-enabled", "1"),
    )?;
    ensure_ok(&response)?;
    let detail = json_body(&response)?;
    if detail.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(resolution_failed("稻荷GAL 详情接口返回失败"));
    }
    let resource = public_download(&detail)
        .ok_or_else(|| resolution_failed("稻荷GAL 详情没有公开游戏资源"))?;
    let download_url = resource
        .get("download_url")
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| resolution_failed("稻荷GAL 文件资源缺少下载入口"))?;
    let endpoint = resolve_url(SITE, download_url);
    if host_of(&endpoint).as_deref() != Some("inarigal.com") {
        return Err(invalid_url("稻荷GAL 文件入口域名无效"));
    }
    let separator = if endpoint.contains('?') { '&' } else { '?' };
    let response = send(
        context,
        HttpRequest::get(format!("{endpoint}{separator}format=json"))
            .with_accept("application/json")
            .with_referer(url),
    )?;
    ensure_ok(&response)?;
    let file = json_body(&response)?;
    if file.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(resolution_failed("稻荷GAL 文件接口返回失败"));
    }
    let target = file
        .get("url")
        .or_else(|| file.pointer("/data/url"))
        .and_then(Value::as_str)
        .filter(|url| is_http_url(url))
        .ok_or_else(|| resolution_failed("稻荷GAL 文件接口没有返回 HTTP 文件地址"))?;
    let title = resource
        .get("resource_title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string);
    let name = title
        .as_deref()
        .and_then(|title| resource_file_name(title, target));
    Ok(enqueue(
        target.to_string(),
        Some(url.to_string()),
        title,
        name,
    ))
}

fn detail_id(url: &str) -> Option<&str> {
    if host_of(url).as_deref() != Some("inarigal.com") {
        return None;
    }
    let id = path_of(url)?.strip_prefix("/detail/")?;
    (!id.is_empty() && id.chars().all(|character| character.is_ascii_digit())).then_some(id)
}

fn public_download(detail: &Value) -> Option<&Value> {
    DOWNLOAD_GROUPS.iter().find_map(|group| {
        detail
            .pointer(&format!("/data/downloads/{group}"))
            .and_then(Value::as_array)?
            .iter()
            .find(|resource| {
                resource
                    .get("download_url")
                    .and_then(Value::as_str)
                    .is_some_and(|url| !url.trim().is_empty())
            })
    })
}

fn resource_file_name(title: &str, url: &str) -> Option<String> {
    let extension = file_name(url)?.rsplit_once('.')?.1.to_string();
    Some(format!("{title}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn json_response(body: impl Into<String>) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn resolves_public_detail_to_archive() {
        let detail = "https://inarigal.com/detail/91";
        let endpoint = "https://inarigal.com/api/getdownload/5238";
        let target = "https://files.invalid/CLANNAD.zip";
        let transport = CannedTransport::new()
            .with_response(
                DETAIL_API,
                json_response(
                    r#"{"success":true,"data":{"downloads":{"translated":[{"id":5238,"resource_title":"CLANNAD fixture","download_url":"/api/getdownload/5238"}]}}}"#,
                ),
            )
            .with_response(
                format!("{endpoint}?format=json"),
                json_response(r#"{"success":true,"url":"https://files.invalid/CLANNAD.zip"}"#),
            );
        let request = crate::resource_search::direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("DaoHeGAL public detail flow resolves");
        assert_eq!(request.url, target);
        assert_eq!(request.referrer.as_deref(), Some(detail));
        assert_eq!(request.title.as_deref(), Some("CLANNAD fixture"));
        assert_eq!(request.file_name.as_deref(), Some("CLANNAD fixture.zip"));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0]
            .json_body
            .as_deref()
            .unwrap()
            .contains(r#""id":"91""#));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(name, value)| *name == "x-nsfw-enabled" && value == "1"));
        assert_eq!(requests[1].url, format!("{endpoint}?format=json"));
    }

    #[test]
    fn patch_only_detail_returns_no_public_game_resource() {
        let detail = "https://inarigal.com/detail/91";
        let transport = CannedTransport::new().with_response(
            DETAIL_API,
            json_response(
                r#"{"success":true,"data":{"downloads":{"patch":[{"id":5238,"resource_title":"patch fixture","download_url":"/api/getdownload/5238"}]}}}"#,
            ),
        );
        let error = crate::resource_search::direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_resolution_failed");
        assert!(error.message.contains("没有公开游戏资源"));
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
    }
}
