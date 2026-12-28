//! Koyso's public download page contract.

use super::common::{ensure_ok, send, SourceOutcome};
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{
    enqueue, get_page, invalid_url, path_of, probe_file, resolution_failed,
};
use crate::resource_search::html::{encode_query_value, host_of, is_http_url};
use crate::resource_search::transport::HttpRequest;
use regex::Regex;
use ring::digest::{digest, SHA256};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SOURCE_ID: &str = "searchgal.koyso";

const SITE: &str = "https://playzip.com";
const API_URL: &str = "https://playzip.com/api/getGamesDownloadUrl";

pub fn is_detail_page(url: &str) -> bool {
    detail_id(url).is_some()
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let id = detail_id(url).ok_or_else(|| invalid_url("Koyso 详情地址无效"))?;
    let download_page = format!("{SITE}/download/{id}");
    let page = get_page(context, &download_page, Some(url))?;
    let secret =
        secret_key(&page.body).ok_or_else(|| resolution_failed("Koyso 下载页没有公开签名参数"))?;
    let timestamp = current_unix_seconds();
    let signature = sha256_hex(format!("{timestamp}{id}{secret}").as_bytes());
    let form = format!(
        "id={}&timestamp={timestamp}&secretKey={signature}&canvasId=0",
        encode_query_value(id)
    );
    let response = send(
        context,
        HttpRequest::post_form(API_URL, form)
            .with_accept("application/json")
            .with_referer(&download_page)
            .with_header("Origin", SITE),
    )?;
    ensure_ok(&response)?;
    let target: String = serde_json::from_str(&response.body)
        .map_err(|error| resolution_failed(format!("Koyso 下载接口返回异常：{error}")))?;
    if !is_http_url(&target) {
        return Err(resolution_failed("Koyso 下载接口没有返回 HTTP 文件地址"));
    }
    let file = probe_file(context, &target, Some(&download_page))?;
    let download = if file.final_url.starts_with("http") {
        file.final_url
    } else {
        target
    };
    Ok(enqueue(download, Some(download_page), None, None))
}

fn detail_id(url: &str) -> Option<&str> {
    if host_of(url).as_deref() != Some("playzip.com") {
        return None;
    }
    let id = path_of(url)?.strip_prefix("/game/")?;
    (!id.is_empty() && id.chars().all(|character| character.is_ascii_digit())).then_some(id)
}

fn secret_key(html: &str) -> Option<&str> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN
        .get_or_init(|| Regex::new(r#"secretKey\s*=\s*"([^"]+)""#).expect("Koyso download secret"));
    pattern
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str())
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn sha256_hex(input: &[u8]) -> String {
    let digest = digest(&SHA256, input);
    let mut output = String::with_capacity(digest.as_ref().len() * 2);
    for byte in digest.as_ref() {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn html(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "text/html".into(),
            body: body.into(),
        }
    }

    #[test]
    fn follows_public_download_page_contract() {
        let detail = "https://playzip.com/game/199";
        let download_page = "https://playzip.com/download/199";
        let target = "https://cdn.invalid/game.bin?token=fixture";
        let transport = CannedTransport::new()
            .with_response(
                download_page,
                html(r#"<script>const secretKey="fixture-secret";</script>"#),
            )
            .with_response(
                API_URL,
                HttpResponse {
                    status: 200,
                    final_url: API_URL.into(),
                    content_type: "application/json".into(),
                    body: format!("\"{target}\""),
                },
            )
            .with_response(
                target,
                HttpResponse {
                    status: 206,
                    final_url: target.into(),
                    content_type: "application/octet-stream".into(),
                    body: "fixture".into(),
                },
            );
        let request = resolve(
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("Koyso public flow resolves");
        assert_eq!(request.url, target);
        assert_eq!(request.referrer.as_deref(), Some(download_page));
        let requests = transport.requests.lock().unwrap();
        let form = requests[1].form_body.as_deref().unwrap();
        assert!(form.starts_with("id=199&timestamp="));
        assert!(form.contains("&secretKey="));
        assert!(form.ends_with("&canvasId=0"));
    }

    #[test]
    fn sha256_hex_matches_standard_vector() {
        assert_eq!(
            sha256_hex(b"test"),
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        );
    }
}
