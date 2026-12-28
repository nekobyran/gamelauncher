//! Resolves GalZY's public browser-facing BFF download contract.

use super::common::{ensure_ok, json_body, send, SourceError, SourceOutcome};
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{
    enqueue, invalid_url, path_of, probe_file, resolution_failed,
};
use crate::resource_search::html::{host_of, is_http_url, origin_of, resolve_url};
use crate::resource_search::transport::HttpRequest;
use serde_json::{json, Value};

pub const SOURCE_ID: &str = "searchgal.zi-yuan-she";

const SITE: &str = "https://www.galzy.moe";

pub fn is_detail_page(url: &str) -> bool {
    detail_id(url).is_some()
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let game_id = detail_id(url).ok_or_else(|| invalid_url("紫缘Gal 详情地址无效"))?;
    let file_list = bff(context, url, "game.getFileList", json!({ "id": game_id }))?;
    let files = file_list
        .get("game")
        .and_then(Value::as_array)
        .map(|games| {
            let mut files = Vec::new();
            for game in games {
                collect_files(game, &mut files);
            }
            files
        })
        .unwrap_or_default();
    if files.len() > 1 {
        return Err(SourceError::new(
            "download_requires_web",
            "紫缘Gal 的该资源包含多个文件，请打开详情页选择文件",
        ));
    }
    let file = files
        .first()
        .copied()
        .ok_or_else(|| resolution_failed("紫缘Gal 文件列表没有公开文件"))?;
    let file_id = file
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| resolution_failed("紫缘Gal 文件缺少路径 ID"))?;
    let file_name = file
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let download = bff(
        context,
        url,
        "game.dwAcConst",
        json!({ "path": file_id, "game_id": game_id }),
    )?;
    let raw_url = download
        .get("raw_url")
        .and_then(Value::as_str)
        .filter(|raw| !raw.is_empty())
        .ok_or_else(|| resolution_failed("紫缘Gal 下载接口没有返回 raw_url"))?;
    let target = resolve_url(url, raw_url);
    if !is_http_url(&target) {
        return Err(resolution_failed("紫缘Gal 下载地址不是 HTTP 链接"));
    }
    let file = probe_file(context, &target, Some(url))?;
    let download = if file.final_url.starts_with("http") {
        file.final_url
    } else {
        target
    };
    Ok(enqueue(
        download,
        Some(url.to_string()),
        file_name.clone(),
        file_name,
    ))
}

fn detail_id(url: &str) -> Option<&str> {
    if !matches!(host_of(url).as_deref(), Some("www.galzy.moe" | "galzy.moe")) {
        return None;
    }
    let id = path_of(url)?.trim_start_matches('/');
    let number = id.strip_prefix('v')?;
    (!number.is_empty() && number.chars().all(|character| character.is_ascii_digit())).then_some(id)
}

fn collect_files<'a>(entry: &'a Value, files: &mut Vec<&'a Value>) {
    if entry.get("type").and_then(Value::as_str) == Some("file")
        && entry.get("id").and_then(Value::as_str).is_some()
    {
        files.push(entry);
        return;
    }
    if let Some(children) = entry.get("children").and_then(Value::as_array) {
        for child in children {
            collect_files(child, files);
        }
    }
}

fn bff(
    context: &SearchContext<'_>,
    page_url: &str,
    operation: &str,
    data: Value,
) -> SourceOutcome<Value> {
    let origin = origin_of(SITE).ok_or_else(|| invalid_url("紫缘Gal 站点地址无效"))?;
    let endpoint = format!("{origin}/api/_bff/{operation}");
    let response = send(
        context,
        HttpRequest::post_json(endpoint, json!({ "data": data }).to_string())
            .with_accept("application/json")
            .with_referer(page_url)
            .with_header("Origin", origin),
    )?;
    ensure_ok(&response)?;
    json_body(&response)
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
    fn follows_public_single_file_bff_flow() {
        let detail = "https://www.galzy.moe/v27448";
        let list_url = "https://www.galzy.moe/api/_bff/game.getFileList";
        let download_url = "https://www.galzy.moe/api/_bff/game.dwAcConst";
        let raw = "https://object.invalid/ATRI.7z?token=fixture";
        let transport = CannedTransport::new()
            .with_response(
                list_url,
                json_response(
                    r#"{"game":[{"id":"folder-1","name":"ATRI","type":"folder","children":[{"id":"file-1","name":"ATRI.7z","type":"file"}]}],"canManage":false}"#,
                ),
            )
            .with_response(
                download_url,
                json_response(r#"{"raw_url":"https://object.invalid/ATRI.7z?token=fixture"}"#),
            )
            .with_response(
                raw,
                HttpResponse {
                    status: 206,
                    final_url: raw.into(),
                    content_type: "application/octet-stream".into(),
                    body: "fixture".into(),
                },
            );
        let request = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("GalZY single file flow resolves");
        assert_eq!(request.url, raw);
        assert_eq!(request.file_name.as_deref(), Some("ATRI.7z"));
        assert_eq!(request.referrer.as_deref(), Some(detail));
        let requests = transport.requests.lock().unwrap();
        assert!(requests[0]
            .json_body
            .as_deref()
            .unwrap()
            .contains(r#""id":"v27448""#));
        assert!(requests[1]
            .json_body
            .as_deref()
            .unwrap()
            .contains(r#""game_id":"v27448""#));
    }

    #[test]
    fn multi_file_list_stays_on_the_web_page() {
        let detail = "https://www.galzy.moe/v27448";
        let transport = CannedTransport::new().with_response(
            "https://www.galzy.moe/api/_bff/game.getFileList",
            json_response(
                r#"{"game":[{"id":"folder-1","name":"ATRI","type":"folder","children":[{"id":"file-1","name":"part1.7z","type":"file"},{"id":"file-2","name":"part2.7z","type":"file"}]}]}"#,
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
