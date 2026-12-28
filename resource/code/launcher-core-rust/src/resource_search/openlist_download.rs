//! Resolves an OpenList file into the existing native download queue contract.

use super::{
    catalog::SourceHandle,
    catalogue,
    context::SearchContext,
    direct_download::{is_archive_name, path_of},
    html::{encode_path_segment, encode_query_value, host_of, is_http_url, origin_of, resolve_url},
    sources::{
        common::{ensure_ok, json_body, send, SourceError, SourceOutcome},
        duolan::OPENLIST_ALIASES,
    },
    transport::HttpRequest,
    types::SourceProtocol,
};
use crate::browser_state::{percent_decode, EnqueueRequest};
use std::collections::BTreeSet;
use std::time::Duration;

pub fn source_for_url<'a>(url: &str, sources: &'a [SourceHandle]) -> Option<&'a SourceHandle> {
    sources
        .iter()
        .filter(|source| source.protocol() == SourceProtocol::OpenListFs)
        .filter(|source| path_under_site(url, source.home(), source.id()).is_some())
        .max_by_key(|source| source.home().trim_end_matches('/').len())
}

pub fn resolve(
    source_id: &str,
    url: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    resolve_inner(source_id, url, context, None)
}

/// Resolve an OpenList entry with a bounded `/api/fs/get` request.
///
/// The search CLI uses this for link enrichment so one slow share cannot hold
/// the whole response past the caller's budget.
pub fn resolve_with_timeout(
    source_id: &str,
    url: &str,
    context: &SearchContext<'_>,
    timeout: Duration,
) -> SourceOutcome<EnqueueRequest> {
    resolve_inner(source_id, url, context, Some(timeout))
}

/// Resolve a public OpenList file-page URL without a registered catalogue
/// source. The caller is responsible for restricting the host.
pub(super) fn resolve_public_file(
    url: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    let origin =
        origin_of(url).ok_or_else(|| SourceError::new("invalid_resource_url", "来源地址无效"))?;
    let path = percent_decode(
        path_of(url).ok_or_else(|| SourceError::new("invalid_resource_url", "资源路径无效"))?,
    );
    resolve_file_path(&origin, &path, None, context, Some(url))
}

/// Resolve a public OpenList folder containing one game archive or executable.
///
/// A folder with multiple candidates stays a web choice because the queue
/// contract carries exactly one file.
pub(super) fn resolve_directory(
    url: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    let origin =
        origin_of(url).ok_or_else(|| SourceError::new("invalid_resource_url", "来源地址无效"))?;
    let path = percent_decode(
        path_of(url).ok_or_else(|| SourceError::new("invalid_resource_url", "目录路径无效"))?,
    );
    let path = path.trim_end_matches('/');
    if path.is_empty() || path == "/" {
        return Err(SourceError::new(
            "invalid_resource_url",
            "OpenList 目录地址无效",
        ));
    }
    let response = send(
        context,
        HttpRequest::post_json(
            format!("{origin}/api/fs/list"),
            serde_json::json!({
                "path": path,
                "password": "",
                "page": 1,
                "per_page": 100,
                "refresh": false,
            })
            .to_string(),
        )
        .with_referer(url),
    )?;
    ensure_ok(&response)?;
    let body = json_body(&response)?;
    if body["code"].as_u64() != Some(200) {
        return Err(SourceError::new(
            "download_resolution_failed",
            format!(
                "源站无法读取公开目录（{}），请打开网页检查访问权限",
                body["message"].as_str().unwrap_or("未知错误")
            ),
        ));
    }
    let content = body
        .pointer("/data/content")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            SourceError::new(
                "download_resolution_failed",
                "OpenList 目录接口没有返回文件列表",
            )
        })?;
    let mut names = BTreeSet::new();
    for entry in content {
        if entry["is_dir"].as_bool() == Some(true) {
            continue;
        }
        let Some(name) = entry["name"].as_str().map(str::trim) else {
            continue;
        };
        if name.is_empty()
            || name.contains(['/', '\\'])
            || !is_archive_name(name)
        {
            continue;
        }
        names.insert(name.to_string());
    }
    let mut names = names.into_iter();
    let Some(name) = names.next() else {
        return Err(SourceError::new(
            "download_resolution_failed",
            "OpenList 目录没有公开的压缩包或程序文件",
        ));
    };
    if names.next().is_some() {
        return Err(SourceError::new(
            "download_requires_web",
            "OpenList 目录包含多个文件，请打开网页选择",
        ));
    }
    let file_path = format!("{path}/{name}");
    resolve_file_path(&origin, &file_path, None, context, Some(url))
}

fn resolve_inner(
    source_id: &str,
    url: &str,
    context: &SearchContext<'_>,
    timeout: Option<Duration>,
) -> SourceOutcome<EnqueueRequest> {
    let source = catalogue(context.config)
        .into_iter()
        .find(|source| source.id() == source_id)
        .ok_or_else(|| SourceError::new("unknown_source", "资源来源不存在"))?;
    if source.protocol() != SourceProtocol::OpenListFs {
        return Err(SourceError::new(
            "unsupported_download_source",
            "此来源不提供OpenList文件直链",
        ));
    }
    // A site may be mounted under a path prefix (`https://host/openlist`), so the
    // API and the download routes live under that prefix while `fs/get` receives
    // the path below it.
    let site = source.home().trim_end_matches('/');
    let encoded = path_under_site(url, site, source_id)
        .ok_or_else(|| SourceError::new("invalid_resource_url", "资源链接不在所选来源目录内"))?;
    let encoded = encoded.strip_prefix("/d/").map_or(encoded.to_string(), |file| format!("/{file}"));
    let path = percent_decode(&encoded);
    resolve_file_path(site, &path, timeout, context, Some(url))
}

fn resolve_file_path(
    site: &str,
    path: &str,
    timeout: Option<Duration>,
    context: &SearchContext<'_>,
    referrer: Option<&str>,
) -> SourceOutcome<EnqueueRequest> {
    let mut request = HttpRequest::post_json(
        format!("{site}/api/fs/get"),
        serde_json::json!({"path":path,"password":""}).to_string(),
    );
    if let Some(referrer) = referrer {
        request = request.with_referer(referrer);
    }
    if let Some(timeout) = timeout {
        request = request.with_timeout(timeout);
    }
    let response = send(context, request)?;
    ensure_ok(&response)?;
    let effective_site = response
        .final_url
        .strip_suffix("/api/fs/get")
        .unwrap_or(site);
    let body = json_body(&response)?;
    if body["code"].as_u64() != Some(200) {
        return Err(SourceError::new(
            "download_resolution_failed",
            format!(
                "源站无法解析下载文件（状态 {}），可进入网页检查访问权限",
                body["code"]
            ),
        ));
    }
    let data = &body["data"];
    if !data.is_object() {
        return Err(SourceError::new(
            "download_resolution_failed",
            "源站没有返回文件信息",
        ));
    }
    if data["is_dir"].as_bool() == Some(true) {
        return Err(SourceError::new(
            "directory_not_downloadable",
            "这是目录，请进入网页选择其中的文件",
        ));
    }
    let sign = data["sign"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let raw = data["raw_url"].as_str().map(str::trim).unwrap_or_default();
    if !raw.is_empty()
        && !is_http_url(raw)
        && raw
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|part| part.contains(':'))
    {
        return Err(SourceError::new(
            "invalid_resource_url",
            "源站返回的下载地址不是 HTTP 链接",
        ));
    }
    let download = match absolute_raw_url(raw, effective_site) {
        // The site's own proxy address is the one that carries its session.
        Some(candidate) if same_site(&candidate, effective_site) => candidate,
        // A third-party address stays unless the site signed the path: the
        // same-origin `/d?sign` route is the one that answers a range request.
        Some(candidate) => match sign {
            Some(sign) => download_path_url(effective_site, &path, Some(sign)),
            None => candidate,
        },
        None if data["is_dir"].as_bool() == Some(false) => {
            download_path_url(effective_site, &path, sign)
        }
        None => {
            return Err(SourceError::new(
                "download_resolution_failed",
                "源站没有明确返回文件类型",
            ))
        }
    };
    let name = data["name"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok(EnqueueRequest {
        partition: host_of(&download),
        url: download,
        file_name: name.clone(),
        title: name,
        referrer: referrer.map(str::to_string),
        content_length: data["size"].as_u64(),
        ..EnqueueRequest::default()
    })
}

/// Resolve the address against the site's deployment root, including its mount path.
fn absolute_raw_url(raw: &str, site: &str) -> Option<String> {
    if raw.is_empty() || (raw.contains("://") && !is_http_url(raw)) {
        return None;
    }
    Some(resolve_url(
        &format!("{}/", site.trim_end_matches('/')),
        raw,
    ))
}

fn same_site(url: &str, site: &str) -> bool {
    origin_of(url)
        .zip(origin_of(site))
        .is_some_and(|(left, right)| left.eq_ignore_ascii_case(&right))
}

fn path_under_site<'a>(url: &'a str, site: &str, source_id: &str) -> Option<&'a str> {
    let site = site.trim_end_matches('/');
    let site_origin = origin_of(site)?;
    let url_origin = origin_of(url)?;
    if !url_origin.eq_ignore_ascii_case(&site_origin)
        && !is_registered_alias(url, &site_origin, source_id)
    {
        return None;
    }
    // An alias host can have a different length from the canonical origin.
    let path = url[url_origin.len()..]
        .split(['?', '#'])
        .next()
        .unwrap_or("/");
    strip_site_prefix(path, &site[site_origin.len()..])
}

/// Match only aliases registered to this canonical source.
fn is_registered_alias(url: &str, site_origin: &str, source_id: &str) -> bool {
    let Some(url_origin) = origin_of(url) else {
        return false;
    };
    if !origin_scheme(&url_origin)
        .zip(origin_scheme(site_origin))
        .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right))
        || origin_port(&url_origin) != origin_port(site_origin)
    {
        return false;
    }
    let Some(host) = host_of(&url_origin) else {
        return false;
    };
    let host = match origin_port(&url_origin) {
        Some(port) => {
            let suffix = format!(":{port}");
            host.strip_suffix(suffix.as_str()).unwrap_or(&host)
        }
        None => host.as_str(),
    };
    OPENLIST_ALIASES
        .iter()
        .any(|(alias, owner)| *owner == source_id && host.eq_ignore_ascii_case(alias))
}

fn origin_scheme(origin: &str) -> Option<&str> {
    origin.get(..origin.find("://")?)
}

fn origin_port(origin: &str) -> Option<&str> {
    let authority = origin.get(origin.find("://")? + 3..)?;
    let (_, port) = authority.rsplit_once(':')?;
    (!port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())).then_some(port)
}

/// Path below the site mount point (`/openlist` in `https://host/openlist/a.zip`).
fn strip_site_prefix<'a>(path: &'a str, site_path: &str) -> Option<&'a str> {
    if site_path.is_empty() {
        return Some(path);
    }
    match path.strip_prefix(site_path) {
        Some("") => Some("/"),
        Some(rest) if rest.starts_with('/') => Some(rest),
        _ => None,
    }
}

/// The signed `/d/<path>` route OpenList serves itself.
///
/// The signature covers the decoded path, so only the address is encoded and the
/// site returned query stays out of it.
fn download_path_url(site: &str, path: &str, sign: Option<&str>) -> String {
    let encoded = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(encode_path_segment)
        .collect::<Vec<_>>()
        .join("/");
    let mut url = format!("{}/d/{encoded}", site.trim_end_matches('/'));
    if let Some(sign) = sign {
        url.push_str("?sign=");
        url.push_str(&encode_query_value(sign));
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::{
        context::{SearchConfig, SearchContext},
        transport::{CannedTransport, HttpResponse},
    };

    #[test]
    fn direct_download_preserves_signed_raw_url_and_origin_referrer() {
        let transport=CannedTransport::new().with_response("https://www.nullcloud.top/api/fs/get",HttpResponse {
            status:200,final_url:String::new(),content_type:"application/json".into(),
            body:r#"{"code":200,"data":{"name":"千恋万花.7z","is_dir":false,"size":17,"raw_url":"https://download.invalid/game.7z?sign=test-signature","header":"<p>Site banner, not HTTP request headers</p>"}}"#.into(),
        });
        let config = SearchConfig::default();
        let request = resolve(
            "searchgal.wei-zhi-yunpan",
            "https://www.nullcloud.top/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z",
            &SearchContext::new(&transport, &config),
        )
        .unwrap();
        assert_eq!(
            request.url,
            "https://download.invalid/game.7z?sign=test-signature"
        );
        assert_eq!(request.file_name.as_deref(), Some("千恋万花.7z"));
        assert_eq!(request.content_length, Some(17));
        assert_eq!(request.partition.as_deref(), Some("download.invalid"));
        assert!(request
            .referrer
            .unwrap()
            .starts_with("https://www.nullcloud.top/"));
        assert!(request.headers.is_empty());
    }

    #[test]
    fn a_directory_and_a_link_from_another_origin_do_not_create_file_downloads() {
        let transport = CannedTransport::new().with_response(
            "https://www.nullcloud.top/api/fs/get",
            HttpResponse {
                status: 200,
                final_url: String::new(),
                content_type: "application/json".into(),
                body: r#"{"code":200,"data":{"name":"Games","is_dir":true}}"#.into(),
            },
        );
        let config = SearchConfig::default();
        let context = SearchContext::new(&transport, &config);
        assert_eq!(
            resolve(
                "searchgal.wei-zhi-yunpan",
                "https://www.nullcloud.top/Games",
                &context
            )
            .unwrap_err()
            .code,
            "directory_not_downloadable"
        );
        assert_eq!(
            resolve(
                "searchgal.wei-zhi-yunpan",
                "https://another.invalid/Games",
                &context
            )
            .unwrap_err()
            .code,
            "invalid_resource_url"
        );
    }

    #[test]
    fn registered_openlist_aliases_resolve_only_for_their_canonical_source() {
        let config = SearchConfig::default();
        let sources = catalogue(&config);
        let alias_url = "https://05fx.022016.xyz/README.md";
        assert_eq!(
            source_for_url(alias_url, &sources).map(|source| source.id()),
            Some("searchgal.zero-five")
        );
        assert_eq!(
            source_for_url("https://www.022016.xyz/README.md", &sources)
                .map(|source| source.id()),
            Some("searchgal.zero-five")
        );
        assert_eq!(
            path_under_site(
                "https://05fx.022016.xyz/openlist/README.md",
                "https://www.022016.xyz/openlist",
                "searchgal.zero-five",
            ),
            Some("/README.md")
        );
        assert_eq!(
            path_under_site(
                "https://05fx.022016.xyz:8443/README.md",
                "https://www.022016.xyz:8443",
                "searchgal.zero-five",
            ),
            Some("/README.md")
        );
        assert!(path_under_site(
            "https://05fx.022016.xyz/README.md",
            "https://www.022016.xyz/openlist",
            "searchgal.zero-five",
        )
        .is_none());
        assert!(path_under_site(
            alias_url,
            "https://www.nullcloud.top",
            "searchgal.wei-zhi-yunpan",
        )
        .is_none());
        assert!(source_for_url("http://05fx.022016.xyz/README.md", &sources).is_none());
        assert!(source_for_url("https://05fx.022016.xyz:8443/README.md", &sources).is_none());
        assert!(source_for_url("https://www.05fx.022016.xyz/README.md", &sources).is_none());
        assert!(source_for_url("https://unknown.022016.xyz/README.md", &sources).is_none());

        let transport = CannedTransport::new();
        assert_eq!(
            resolve(
                "searchgal.wei-zhi-yunpan",
                alias_url,
                &SearchContext::new(&transport, &config),
            )
            .unwrap_err()
            .code,
            "invalid_resource_url"
        );
        assert!(transport.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn alias_download_resolution_uses_the_canonical_site_api() {
        let endpoint = "https://www.022016.xyz/api/fs/get";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "application/json".into(),
                body: r#"{"code":200,"data":{"name":"README.md","is_dir":false,"size":12,"raw_url":"/p/README.md"}}"#.into(),
            },
        );
        let config = SearchConfig::default();
        let alias_url = "https://05fx.022016.xyz/README.md";
        let request = resolve(
            "searchgal.zero-five",
            alias_url,
            &SearchContext::new(&transport, &config),
        )
        .unwrap();

        assert_eq!(request.url, "https://www.022016.xyz/p/README.md");
        assert_eq!(request.referrer.as_deref(), Some(alias_url));
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, endpoint);
        let payload: serde_json::Value =
            serde_json::from_str(requests[0].json_body.as_deref().unwrap()).unwrap();
        assert_eq!(payload["path"], "/README.md");
    }

    #[test]
    fn invalid_metadata_and_non_http_raw_urls_are_rejected() {
        for body in [
            r#"{"code":200,"data":null}"#,
            r#"{"code":200,"data":{"name":"a.7z"}}"#,
            r#"{"code":200,"data":{"is_dir":false,"raw_url":"data:text/plain,invalid"}}"#,
        ] {
            let transport = CannedTransport::new().with_response(
                "https://www.nullcloud.top/api/fs/get",
                HttpResponse {
                    status: 200,
                    final_url: String::new(),
                    content_type: "application/json".into(),
                    body: body.into(),
                },
            );
            let config = SearchConfig::default();
            assert!(resolve(
                "searchgal.wei-zhi-yunpan",
                "https://www.nullcloud.top/Games/a.7z",
                &SearchContext::new(&transport, &config),
            )
            .is_err());
        }
    }

    #[test]
    fn relative_and_signed_download_links_stay_on_the_source_origin() {
        fn resolve_body(body: &str) -> crate::browser_state::EnqueueRequest {
            let transport = CannedTransport::new().with_response(
                "https://www.nullcloud.top/api/fs/get",
                HttpResponse {
                    status: 200,
                    final_url: String::new(),
                    content_type: "application/json".into(),
                    body: body.into(),
                },
            );
            let config = SearchConfig::default();
            resolve(
                "searchgal.wei-zhi-yunpan",
                "https://www.nullcloud.top/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z",
                &SearchContext::new(&transport, &config),
            )
            .unwrap()
        }

        let root_relative = resolve_body(
            r#"{"code":200,"data":{"name":"千恋万花.7z","is_dir":false,"size":17,"raw_url":"/p/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z"}}"#,
        );
        assert_eq!(
            root_relative.url,
            "https://www.nullcloud.top/p/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z"
        );
        assert_eq!(
            root_relative.partition.as_deref(),
            Some("www.nullcloud.top")
        );

        let protocol_relative = resolve_body(
            r#"{"code":200,"data":{"name":"千恋万花.7z","is_dir":false,"raw_url":"//www.nullcloud.top/p/Games/a.7z"}}"#,
        );
        assert_eq!(
            protocol_relative.url,
            "https://www.nullcloud.top/p/Games/a.7z"
        );

        // No raw address, but the site signed the path: the same-origin `/d`
        // route is the one that answers a range request.
        let signed = resolve_body(
            r#"{"code":200,"data":{"name":"千恋万花.7z","is_dir":false,"size":17,"raw_url":"","sign":"test-signature"}}"#,
        );
        assert_eq!(
            signed.url,
            "https://www.nullcloud.top/d/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z?sign=test-signature"
        );
        assert_eq!(signed.partition.as_deref(), Some("www.nullcloud.top"));

        let third_party_signed = resolve_body(
            r#"{"code":200,"data":{"name":"a.7z","raw_url":"https://download.invalid/a.7z","sign":"test+signature="}}"#,
        );
        assert_eq!(
            third_party_signed.url,
            "https://www.nullcloud.top/d/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z?sign=test%2Bsignature%3D"
        );
        assert_eq!(
            third_party_signed.partition.as_deref(),
            Some("www.nullcloud.top")
        );

        let unsigned = resolve_body(r#"{"code":200,"data":{"name":"a.7z","is_dir":false}}"#);
        assert_eq!(
            unsigned.url,
            "https://www.nullcloud.top/d/Games/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1.7z"
        );
        assert_eq!(
            absolute_raw_url("p/file.7z", "https://example.invalid/openlist").as_deref(),
            Some("https://example.invalid/openlist/p/file.7z")
        );
    }
}
