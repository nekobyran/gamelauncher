//! Resolves KunGalgame's public work APIs into the native download queue.

use super::common::{ensure_ok, json_body, send, shape, SourceError, SourceOutcome};
use super::json_api::KUN_GALGAME;
use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::direct_download::{
    enqueue, file_name, is_archive_name, path_of,
};
use crate::resource_search::html::{host_of, is_http_url};
use crate::resource_search::transport::{HttpRequest, HttpResponse};
use serde_json::Value;
use std::collections::BTreeSet;

pub const SOURCE_ID: &str = KUN_GALGAME.id;

const API_BASE: &str = "https://www.kungal.com/api/v1";

pub fn is_detail_page(url: &str) -> bool {
    work_id(url).is_some()
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let work_id = work_id(url).ok_or_else(|| invalid_detail())?;
    let detail = format!("https://www.kungal.com/galgame/{work_id}");
    let letmoe = request_json(
        context,
        HttpRequest::get(format!("{API_BASE}/works/{work_id}/letmoe-resources"))
            .with_accept("application/json"),
        url,
    )?;
    let letmoe = list_items(&letmoe, "letmoe resources")?;
    let direct_versions = letmoe
        .iter()
        .filter(|item| item.get("has_direct_download").and_then(Value::as_bool) == Some(true))
        .collect::<Vec<_>>();
    match direct_versions.as_slice() {
        [] => resolve_community_work(work_id, &detail, context),
        [version] => match resolve_letmoe_version(version, &detail, context)? {
            Some(request) => Ok(request),
            None => resolve_community_work(work_id, &detail, context),
        },
        versions => Err(web_choice(format!(
            "鲲Galgame 公开 {} 个直链版本，请打开作品页选择版本",
            versions.len()
        ))),
    }
}

fn resolve_community_work(
    work_id: &str,
    detail: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    let resources = request_json(
        context,
        HttpRequest::get(format!("{API_BASE}/works/{work_id}/resources"))
            .with_accept("application/json"),
        detail,
    )?;
    resolve_community(
        list_items(&resources, "works resources")?,
        detail,
        context,
    )
}

fn resolve_letmoe_version(
    version: &Value,
    detail: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<Option<EnqueueRequest>> {
    let id = resource_id(version, "letmoe 资源")?;
    let title = text_field(version, "title");
    let body = request_json(
        context,
        HttpRequest::post_json(
            format!("{API_BASE}/letmoe-resources/{id}/downloads"),
            "{}",
        )
        .with_accept("application/json"),
        detail,
    )?;
    if body
        .get("composites")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
    {
        return Err(web_choice(
            "鲲Galgame 的公开直链包含多个文件，请打开作品页选择",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut mirrors = Vec::new();
    for mirror in body
        .get("mirrors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if mirror.get("is_hosted").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(url) = mirror
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| is_http_url(url))
        else {
            continue;
        };
        if !is_public_archive(url) || !seen.insert(url) {
            continue;
        }
        mirrors.push((
            url.to_string(),
            mirror.get("is_primary").and_then(Value::as_bool) == Some(true),
        ));
    }
    let target = match mirrors.as_slice() {
        [(url, _)] => url.clone(),
        [] => return Ok(None),
        mirrors => {
            let primary = mirrors
                .iter()
                .filter(|(_, primary)| *primary)
                .map(|(url, _)| url.clone())
                .collect::<Vec<_>>();
            match primary.as_slice() {
                [url] => url.clone(),
                _ => {
                    return Err(web_choice(
                        "鲲Galgame 的公开直链包含多个镜像，请打开作品页选择",
                    ));
                }
            }
        }
    };
    let name = file_name(&target)
        .ok_or_else(|| SourceError::new("download_resolution_failed", "鲲Galgame 直链缺少文件名"))?;
    Ok(Some(enqueue(
        target,
        Some(detail.to_string()),
        title,
        Some(name),
    )))
}

fn resolve_community(
    resources: &[Value],
    detail: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    let valid = resources
        .iter()
        .filter(|resource| resource.get("state").and_then(Value::as_str) == Some("valid"))
        .collect::<Vec<_>>();
    match valid.as_slice() {
        [] => Err(SourceError::new(
            "download_resolution_failed",
            "鲲Galgame 作品没有公开的游戏资源",
        )),
        [resource] => {
            let id = resource_id(resource, "社区资源")?;
            let body = request_json(
                context,
                HttpRequest::post_json(
                    format!("{API_BASE}/galgame-resources/{id}/downloads"),
                    "{}",
                )
                .with_accept("application/json"),
                detail,
            )?;
            let urls = body
                .get("download_urls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|url| is_http_url(url))
                .collect::<Vec<_>>();
            let target = match urls.as_slice() {
                [target] => *target,
                _ => {
                    return Err(web_choice(
                        "鲲Galgame 公开多个网盘或分享地址，请打开作品页选择",
                    ));
                }
            };
            if !is_public_archive(target) {
                return Err(web_choice(
                    "鲲Galgame 公开资源是网盘分享页，请打开作品页选择",
                ));
            }
            let name = file_name(target).ok_or_else(|| {
                SourceError::new("download_resolution_failed", "鲲Galgame 直链缺少文件名")
            })?;
            Ok(enqueue(
                target.to_string(),
                Some(detail.to_string()),
                text_field(resource, "title"),
                Some(name),
            ))
        }
        resources => Err(web_choice(format!(
            "鲲Galgame 公开 {} 个资源版本，请打开作品页选择版本或网盘",
            resources.len()
        ))),
    }
}

fn request_json(
    context: &SearchContext<'_>,
    request: HttpRequest,
    referrer: &str,
) -> SourceOutcome<Value> {
    let response = send(context, request.with_referer(referrer))?;
    ensure_public_or_login(&response)?;
    ensure_ok(&response)?;
    json_body(&response)
}

fn ensure_public_or_login(response: &HttpResponse) -> SourceOutcome<()> {
    let lower = response.body.to_ascii_lowercase();
    let explicit_login = [
        "login required",
        "please login",
        "please log in",
        "请登录",
        "需要登录",
        "登录后",
    ]
    .iter()
    .any(|marker| lower.contains(marker));
    if response.status == 401 || (response.status == 403 && explicit_login) {
        return Err(SourceError::new(
            "download_requires_login",
            "鲲Galgame 资源接口要求登录，请打开作品页登录后处理",
        ));
    }
    Ok(())
}

fn list_items<'a>(body: &'a Value, label: &str) -> SourceOutcome<&'a [Value]> {
    body.get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| shape(format!("鲲Galgame {label} 缺少 items")))
}

fn work_id(url: &str) -> Option<&str> {
    if !matches!(
        host_of(url).as_deref(),
        Some("kungal.com") | Some("www.kungal.com")
    ) {
        return None;
    }
    let id = path_of(url)?.strip_prefix("/galgame/")?;
    (!id.is_empty() && id.chars().all(|character| character.is_ascii_digit())).then_some(id)
}

fn resource_id<'a>(resource: &'a Value, label: &str) -> SourceOutcome<&'a str> {
    resource
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.chars().all(|character| character.is_ascii_digit()))
        .ok_or_else(|| shape(format!("鲲Galgame {label} 缺少有效 id")))
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn web_choice(message: impl Into<String>) -> SourceError {
    SourceError::new("download_requires_web", message)
}

fn invalid_detail() -> SourceError {
    SourceError::new(
        "invalid_resource_url",
        "鲲Galgame 资源需要公开的 /galgame/{id} 详情地址",
    )
}

fn is_public_archive(url: &str) -> bool {
    let path = path_of(url).unwrap_or_default();
    is_archive_name(path) || path.to_ascii_lowercase().ends_with(".lz4")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::direct_download;
    use crate::resource_search::transport::CannedTransport;

    fn json_response(status: u16, body: impl Into<String>) -> HttpResponse {
        HttpResponse {
            status,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn single_public_letmoe_version_is_enqueued() {
        let detail = "https://www.kungal.com/galgame/86";
        let letmoe = format!("{API_BASE}/works/86/letmoe-resources");
        let downloads = format!("{API_BASE}/letmoe-resources/32/downloads");
        let target = "https://dl.imoe.uk/letmoe/CLANNAD.zip";
        let transport = CannedTransport::new()
            .with_response(
                &letmoe,
                json_response(
                    200,
                    r#"{"items":[{"id":"32","title":"クラナド","has_direct_download":true},{"id":"8369","title":"网盘版本","has_direct_download":false}]}"#,
                ),
            )
            .with_response(
                &downloads,
                json_response(
                    200,
                    r#"{"mirrors":[{"is_hosted":true,"is_primary":true,"url":"https://dl.imoe.uk/letmoe/CLANNAD.zip"}],"composites":[]}"#,
                ),
            );
        let request = direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .expect("public LetMoe direct version resolves");
        assert_eq!(request.url, target);
        assert_eq!(request.file_name.as_deref(), Some("CLANNAD.zip"));
        assert_eq!(request.title.as_deref(), Some("クラナド"));
        assert_eq!(request.referrer.as_deref(), Some(detail));
        assert_eq!(request.partition.as_deref(), Some("dl.imoe.uk"));
        assert!(direct_download::is_public_download_page(SOURCE_ID, detail));

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url, letmoe);
        assert_eq!(requests[1].url, downloads);
        assert_eq!(requests[1].referer.as_deref(), Some(detail));
        assert!(requests
            .iter()
            .all(|request| !request.url.ends_with("/works/86/resources")));
    }

    #[test]
    fn multiple_public_direct_versions_require_web_selection() {
        let detail = "https://www.kungal.com/galgame/86";
        let transport = CannedTransport::new()
            .with_response(
                format!("{API_BASE}/works/86/letmoe-resources"),
                json_response(
                    200,
                    r#"{"items":[{"id":"32","has_direct_download":true},{"id":"33","has_direct_download":true}]}"#,
                ),
            );
        let error = direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_requires_web");
        assert!(error.message.contains("选择版本"));
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn community_netdisk_link_remains_a_web_jump() {
        let detail = "https://www.kungal.com/galgame/86";
        let letmoe = format!("{API_BASE}/works/86/letmoe-resources");
        let letmoe_downloads = format!("{API_BASE}/letmoe-resources/32/downloads");
        let resources = format!("{API_BASE}/works/86/resources");
        let community_downloads = format!("{API_BASE}/galgame-resources/80909/downloads");
        let transport = CannedTransport::new()
            .with_response(
                &letmoe,
                json_response(
                    200,
                    r#"{"items":[{"id":"32","has_direct_download":true}]}"#,
                ),
            )
            .with_response(
                &letmoe_downloads,
                json_response(200, r#"{"mirrors":[],"composites":[]}"#),
            )
            .with_response(
                &resources,
                json_response(
                    200,
                    r#"{"items":[{"id":"80909","state":"valid","resource_type":"game","title":"百度网盘"}]}"#,
                ),
            )
            .with_response(
                &community_downloads,
                json_response(
                    200,
                    r#"{"download_urls":["https://pan.baidu.com/s/fixture"]}"#,
                ),
            );
        let error = direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_requires_web");
        assert!(error.message.contains("网盘"));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].url, letmoe);
        assert_eq!(requests[1].url, letmoe_downloads);
        assert_eq!(requests[2].url, resources);
        assert_eq!(requests[3].url, community_downloads);
    }

    #[test]
    fn explicit_login_response_is_reported_as_login_gate() {
        let detail = "https://www.kungal.com/galgame/86";
        let transport = CannedTransport::new().with_response(
            format!("{API_BASE}/works/86/letmoe-resources"),
            json_response(403, r#"{"detail":"login required"}"#),
        );
        let error = direct_download::resolve(
            SOURCE_ID,
            detail,
            &SearchContext::new(&transport, &SearchConfig::default()),
        )
        .unwrap_err();
        assert_eq!(error.code, "download_requires_login");
        assert!(error.message.contains("登录"));
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
    }
}
