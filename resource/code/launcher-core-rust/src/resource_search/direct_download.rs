//! Resolves public source pages into the existing native download queue.
//!
//! OpenList sources keep their own `/api/fs/get` resolver. The extra public
//! sources added for free games expose either a stable archive URL or a short
//! page flow, so this module only turns those pages into an [`EnqueueRequest`];
//! the browser download queue still performs the actual GET.

use super::{
    context::SearchContext,
    html::{decode_html_text, host_of, is_http_url, origin_of, resolve_url, strip_html},
    openlist_download,
    sources::common::{ensure_ok, json_body, send, SourceError, SourceOutcome},
    sources::{
        dao_he_download, koyso_download, kungal_download, liang_zi_download, yue_yao_download,
        zi_yuan_download,
    },
    transport::{HttpRequest, HttpResponse},
};
use crate::browser_state::{percent_decode, EnqueueRequest};
use regex::Regex;
use std::sync::OnceLock;

const VECTOR_SOURCE: &str = "freeweb.vector-freeware";
const FREEM_SOURCE: &str = "freeweb.freem";
const ITCH_SOURCE: &str = "freeweb.itch-io";
const GAMEBANANA_SOURCE: &str = "freeweb.gamebanana";
const ARCHIVE_GAMES_SOURCE: &str = "freeweb.archive-games";
const GAMEJOLT_SOURCE: &str = "freeweb.gamejolt";
const CNGAL_SOURCE: &str = "freeweb.cngal";
const LIANG_ZI_SOURCE: &str = super::sources::wordpress::LIANG_ZI_ACG.id;
const SHINNKU_SOURCE: &str = "searchgal.zhen-hong-xiaozhan";
const VNS_SOURCE: &str = "searchgal.vns";
const MAO_MAO_SOURCE: &str = super::sources::openlist_fs::MAO_MAO_WANGPAN.id;
const DAO_HE_SOURCE: &str = dao_he_download::SOURCE_ID;
const KOYSO_SOURCE: &str = koyso_download::SOURCE_ID;
const KUN_GALGAME_SOURCE: &str = kungal_download::SOURCE_ID;
const YUE_YAO_SOURCE: &str = yue_yao_download::SOURCE_ID;
const ZI_YUAN_SOURCE: &str = zi_yuan_download::SOURCE_ID;

pub fn is_public_download_page(source_id: &str, url: &str) -> bool {
    match source_id {
        SHINNKU_SOURCE | VNS_SOURCE => shinnku_file_page(url).is_some(),
        DAO_HE_SOURCE => dao_he_download::is_detail_page(url),
        KOYSO_SOURCE => koyso_download::is_detail_page(url),
        KUN_GALGAME_SOURCE => kungal_download::is_detail_page(url),
        YUE_YAO_SOURCE => yue_yao_download::is_detail_page(url),
        ZI_YUAN_SOURCE => zi_yuan_download::is_detail_page(url),
        LIANG_ZI_SOURCE => liang_zi_download::is_detail_page(url),
        _ => false,
    }
}

/// Resolve one search hit. Unknown ids go through the unchanged OpenList
/// resolver, so every existing source keeps its current behaviour.
pub fn resolve(
    source_id: &str,
    url: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    match source_id {
        VECTOR_SOURCE => resolve_vector(url, context),
        FREEM_SOURCE => resolve_freem(url, context),
        ITCH_SOURCE => resolve_itch(url, context),
        GAMEBANANA_SOURCE => super::sources::gamebanana::resolve(url, context),
        ARCHIVE_GAMES_SOURCE => super::sources::archive_games::resolve(url, context),
        SHINNKU_SOURCE => resolve_shinnku(url, context),
        VNS_SOURCE if shinnku_file_page(url).is_some() || is_shinnku_archive(url) => {
            resolve_shinnku(url, context)
        }
        VNS_SOURCE => {
            let catalogue = super::catalogue(context.config);
            let source = openlist_download::source_for_url(url, &catalogue)
                .ok_or_else(|| web_only(source_id))?;
            resolve(source.id(), url, context)
        }
        DAO_HE_SOURCE => dao_he_download::resolve(url, context),
        KOYSO_SOURCE => koyso_download::resolve(url, context),
        KUN_GALGAME_SOURCE => kungal_download::resolve(url, context),
        YUE_YAO_SOURCE => yue_yao_download::resolve(url, context),
        ZI_YUAN_SOURCE => zi_yuan_download::resolve(url, context),
        LIANG_ZI_SOURCE => liang_zi_download::resolve(url, context),
        GAMEJOLT_SOURCE | CNGAL_SOURCE | MAO_MAO_SOURCE => Err(web_only(source_id)),
        _ => openlist_download::resolve(source_id, url, context),
    }
}

fn web_only(source_id: &str) -> SourceError {
    let (code, message) = match source_id {
        GAMEJOLT_SOURCE => (
            "download_requires_web",
            "Game Jolt 的免费下载需要网页端会话，请打开项目页后使用网页下载",
        ),
        MAO_MAO_SOURCE => (
            "download_requires_web",
            "猫猫网盘要求在站点完成网页验证，请打开文件页面下载",
        ),
        CNGAL_SOURCE => (
            "unsupported_download_source",
            "CnGal 是游戏资料站，没有公开文件直链",
        ),
        _ => (
            "download_requires_web",
            "该来源没有可直接入队的公开文件，请打开来源页面",
        ),
    };
    SourceError::new(code, message)
}

pub(super) fn invalid_url(message: impl Into<String>) -> SourceError {
    SourceError::new("invalid_resource_url", message)
}

pub(super) fn resolution_failed(message: impl Into<String>) -> SourceError {
    SourceError::new("download_resolution_failed", message)
}

pub(super) fn path_of(url: &str) -> Option<&str> {
    let origin = origin_of(url)?;
    Some(url[origin.len()..].split(['?', '#']).next().unwrap_or("/"))
}

pub(super) fn is_archive_name(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [".zip", ".7z", ".rar", ".exe", ".lzh", ".tar", ".gz"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

pub(super) fn file_name(url: &str) -> Option<String> {
    let path = path_of(url)?;
    let name = path.rsplit('/').next()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(percent_decode(name))
}

pub(super) fn enqueue(
    url: String,
    referrer: Option<String>,
    title: Option<String>,
    file_name: Option<String>,
) -> EnqueueRequest {
    EnqueueRequest {
        partition: host_of(&url),
        url,
        file_name,
        title,
        referrer,
        ..EnqueueRequest::default()
    }
}

pub(super) fn get_page(
    context: &SearchContext<'_>,
    url: &str,
    referrer: Option<&str>,
) -> SourceOutcome<HttpResponse> {
    let mut request = HttpRequest::get(url);
    if let Some(referrer) = referrer {
        request = request.with_referer(referrer);
    }
    let response = send(context, request)?;
    ensure_ok(&response)?;
    Ok(response)
}

/// Verify a file URL without buffering the archive. The signed/proxied file
/// hosts used here understand a one-kilobyte range, and a HTML answer means the
/// page resolver followed a landing page instead of a file.
pub(super) fn probe_file(
    context: &SearchContext<'_>,
    url: &str,
    referrer: Option<&str>,
) -> SourceOutcome<HttpResponse> {
    let mut request = HttpRequest::get(url).with_header("Range", "bytes=0-1023");
    if let Some(referrer) = referrer {
        request = request.with_referer(referrer);
    }
    let response = send(context, request)?;
    ensure_ok(&response)?;
    let content_type = response.content_type.to_ascii_lowercase();
    if content_type.starts_with("text/html")
        || response
            .body
            .trim_start()
            .get(..1)
            .is_some_and(|first| first == "<")
    {
        return Err(resolution_failed("来源返回的是网页而不是下载文件"));
    }
    Ok(response)
}

fn shinnku_file_page(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if !matches!(host.as_str(), "shinnku.com" | "www.shinnku.com") {
        return None;
    }
    let path = path_of(url)?;
    if path.starts_with("/files/") && path.len() > "/files/".len() {
        return Some(format!("https://www.shinnku.com{path}"));
    }
    // The VNS index still links to Shinnku's retired API. Its path is the
    // current CDN object path under `file/shinnku`.
    let file = path.strip_prefix("/api/download/")?;
    (!file.is_empty()).then(|| format!("https://zd.shinnku.top/file/shinnku/{file}"))
}

fn is_shinnku_archive(url: &str) -> bool {
    is_http_url(url)
        && host_of(url).is_some_and(|host| host == "shinnku.top" || host.ends_with(".shinnku.top"))
        && path_of(url).is_some_and(|path| path.starts_with("/file/") && !path.ends_with('/'))
}

fn resolve_shinnku(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    if is_shinnku_archive(url) {
        return Ok(enqueue(url.to_string(), None, None, file_name(url)));
    }
    let page =
        shinnku_file_page(url).ok_or_else(|| invalid_url("真红小站下载需要站内文件详情页"))?;
    if is_shinnku_archive(&page) {
        return Ok(enqueue(page.clone(), None, None, file_name(&page)));
    }
    let response = get_page(context, &page, None)?;
    static ANCHOR: OnceLock<Regex> = OnceLock::new();
    let anchor = ANCHOR.get_or_init(|| {
        Regex::new(r#"(?is)<a\b([^>]*)>(.*?)</a>"#).expect("Shinnku download anchor")
    });
    static HREF: OnceLock<Regex> = OnceLock::new();
    let href = HREF.get_or_init(|| {
        Regex::new(r#"(?i)\bhref\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#)
            .expect("Shinnku download href")
    });
    let direct = anchor
        .captures_iter(&response.body)
        .filter(|entry| strip_html(&entry[2]).trim().contains("点击此处下载"))
        .filter_map(|entry| {
            let captures = href.captures(&entry[1])?;
            captures
                .get(1)
                .or_else(|| captures.get(2))
                .or_else(|| captures.get(3))
                .map(|matched| {
                    resolve_url(&response.final_url, &decode_html_text(matched.as_str()))
                })
        })
        .find(|url| is_shinnku_archive(url))
        .ok_or_else(|| resolution_failed("真红小站详情页没有公布文件链接"))?;
    let name = file_name(&direct);
    Ok(enqueue(direct, Some(page), None, name))
}

// ---------------------------------------------------------------------------
// Vector

fn vector_ftp_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?:https?:)?//ftp\.vector\.co\.jp/[^"'\s<]+"#)
            .expect("vector ftp url pattern")
    })
}

fn vector_file_page_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(
            r#"(?:https?:)?//www\.vector\.co\.jp/download/file/[a-z0-9]+/game/fh\d+\.html|/download/file/[a-z0-9]+/game/fh\d+\.html"#,
        )
        .expect("vector file page pattern")
    })
}

fn vector_detail_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^/soft/[a-z0-9]+/game/se\d+\.html$").expect("vector detail path pattern")
    })
}

fn vector_dl_page_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^/soft/dl/[a-z0-9]+/game/se\d+\.html$")
            .expect("vector intermediate download pattern")
    })
}

fn vector_dl_page_from_html(html: &str, base: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        Regex::new(r#"(?:https?:)?//www\.vector\.co\.jp/soft/dl/[a-z0-9]+/game/se\d+\.html|/soft/dl/[a-z0-9]+/game/se\d+\.html"#)
            .expect("vector intermediate download url")
    });
    pattern
        .find(html)
        .map(|hit| resolve_url(base, hit.as_str().replace("&amp;", "&").as_str()))
}

fn vector_file_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^/download/file/[a-z0-9]+/game/fh\d+\.html$")
            .expect("vector file path pattern")
    })
}

fn vector_ftp_from_html(html: &str, base: &str) -> Option<String> {
    vector_ftp_pattern()
        .find(html)
        .map(|hit| resolve_url(base, hit.as_str().replace("&amp;", "&").as_str()))
}

fn vector_file_page_from_html(html: &str, base: &str) -> Option<String> {
    vector_file_page_pattern()
        .find(html)
        .map(|hit| resolve_url(base, hit.as_str().replace("&amp;", "&").as_str()))
}

fn resolve_vector(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let host = host_of(url).ok_or_else(|| invalid_url("Vector 链接无效"))?;
    if host == "ftp.vector.co.jp" {
        if !is_archive_name(url) {
            return Err(invalid_url("Vector 文件链接缺少压缩包后缀"));
        }
        probe_file(context, url, None)?;
        return Ok(enqueue(
            url.to_string(),
            None,
            file_name(url),
            file_name(url),
        ));
    }
    if host != "www.vector.co.jp" {
        return Err(invalid_url("资源链接与 Vector 来源不一致"));
    }
    let path = path_of(url).ok_or_else(|| invalid_url("Vector 链接无效"))?;
    if vector_file_pattern().is_match(path) {
        return vector_from_file_page(url, context);
    }
    if vector_detail_pattern().is_match(path) {
        let detail = get_page(context, url, None)?;
        if let Some(dl_page) = vector_dl_page_from_html(&detail.body, url) {
            let download = get_page(context, &dl_page, Some(url))?;
            return vector_from_landing_page(&dl_page, &download.body, context);
        }
        return vector_from_landing_page(url, &detail.body, context);
    }
    if vector_dl_page_pattern().is_match(path) {
        let download = get_page(context, url, None)?;
        return vector_from_landing_page(url, &download.body, context);
    }
    Err(invalid_url("不是 Vector 的详情或下载文件页"))
}

fn vector_from_landing_page(
    page_url: &str,
    html: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    if let Some(file_url) = vector_ftp_from_html(html, page_url) {
        probe_file(context, &file_url, Some(page_url))?;
        return Ok(enqueue(
            file_url.clone(),
            Some(page_url.to_string()),
            file_name(&file_url),
            file_name(&file_url),
        ));
    }
    let file_page = vector_file_page_from_html(html, page_url)
        .ok_or_else(|| resolution_failed("Vector 下载页没有 download/file 链接"))?;
    vector_from_file_page(&file_page, context)
}

fn vector_from_file_page(
    file_page: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<EnqueueRequest> {
    let page_host = host_of(file_page).ok_or_else(|| invalid_url("Vector 文件页无效"))?;
    if page_host != "www.vector.co.jp" {
        return Err(invalid_url("Vector 文件页域名无效"));
    }
    let response = get_page(context, file_page, None)?;
    let file_url = vector_ftp_from_html(&response.body, file_page)
        .ok_or_else(|| resolution_failed("Vector 下载页没有公开 FTP 文件链接"))?;
    probe_file(context, &file_url, Some(file_page))?;
    Ok(enqueue(
        file_url.clone(),
        Some(file_page.to_string()),
        file_name(&file_url),
        file_name(&file_url),
    ))
}

// ---------------------------------------------------------------------------
// Freem!

fn freem_detail_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^/win/game/\d+$").expect("freem detail pattern"))
}

fn freem_dl_page_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^/dl/win/\d+$").expect("freem dl page pattern"))
}

fn freem_file_page_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^/dl/download/win/\d+/[A-Za-z0-9]+$").expect("freem file page pattern")
    })
}

fn freem_link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"href="(/dl/(?:win/\d+|download/win/\d+/[A-Za-z0-9]+))""#)
            .expect("freem link pattern")
    })
}

fn freem_link_from_html(html: &str, base: &str, file_page: bool) -> Option<String> {
    for capture in freem_link_pattern().captures_iter(html) {
        let link = resolve_url(base, &capture[1]);
        let path = path_of(&link).unwrap_or_default();
        let matches = if file_page {
            freem_file_page_pattern().is_match(path)
        } else {
            freem_dl_page_pattern().is_match(path)
        };
        if matches {
            return Some(link);
        }
    }
    None
}

fn resolve_freem(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    if host_of(url).as_deref() != Some("www.freem.ne.jp") {
        return Err(invalid_url("资源链接与 Freem! 来源不一致"));
    }
    let path = path_of(url).ok_or_else(|| invalid_url("Freem! 链接无效"))?;
    let mut referrer = url.to_string();
    let file_page = if freem_file_page_pattern().is_match(path) {
        url.to_string()
    } else if freem_dl_page_pattern().is_match(path) {
        let page = get_page(context, url, None)?;
        freem_link_from_html(&page.body, url, true)
            .ok_or_else(|| resolution_failed("Freem! 下载页没有文件链接"))?
    } else if freem_detail_pattern().is_match(path) {
        let page = get_page(context, url, None)?;
        let dl_page = freem_link_from_html(&page.body, url, false)
            .ok_or_else(|| resolution_failed("Freem! 详情页没有下载入口"))?;
        referrer = dl_page.clone();
        let page = get_page(context, &dl_page, Some(url))?;
        freem_link_from_html(&page.body, &dl_page, true)
            .ok_or_else(|| resolution_failed("Freem! 下载确认页没有文件链接"))?
    } else {
        return Err(invalid_url("不是 Freem! 的详情或下载页"));
    };

    // The confirm page redirects to the archive CDN. A ranged GET keeps the
    // resolver from buffering the whole game while preserving the redirect.
    let response = probe_file(context, &file_page, Some(&referrer))?;
    let download = response.final_url;
    if !download.starts_with("http")
        || path_of(&download).is_some_and(|path| freem_file_page_pattern().is_match(path))
    {
        return Err(resolution_failed("Freem! 下载确认页没有跳转到最终文件地址"));
    }
    let content_type = response.content_type.to_ascii_lowercase();
    if !is_archive_name(&download)
        && !content_type.contains("zip")
        && !content_type.contains("octet-stream")
    {
        return Err(resolution_failed("Freem! 没有解析到压缩包文件"));
    }
    let name = if is_archive_name(&download) {
        file_name(&download)
    } else {
        None
    };
    Ok(enqueue(download, Some(referrer), name.clone(), name))
}

// ---------------------------------------------------------------------------
// itch.io

fn itch_upload_id_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r#"data-upload_id="(\d+)""#).expect("itch upload id"))
}

fn itch_title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)<strong[^>]*title="([^"]+)"[^>]*class="name""#)
            .expect("itch upload title")
    })
}

struct ItchUpload {
    id: String,
    title: String,
    windows: bool,
}

fn itch_uploads(html: &str) -> Vec<ItchUpload> {
    let ids: Vec<_> = itch_upload_id_pattern().captures_iter(html).collect();
    let mut uploads = Vec::with_capacity(ids.len());
    for (index, capture) in ids.iter().enumerate() {
        let start = capture.get(0).map(|hit| hit.start()).unwrap_or(0);
        let end = ids
            .get(index + 1)
            .and_then(|next| next.get(0).map(|hit| hit.start()))
            .unwrap_or(html.len());
        let block = &html[start..end];
        let title = itch_title_pattern()
            .captures(block)
            .map(|hit| strip_html(&hit[1]).trim().to_string())
            .unwrap_or_default();
        uploads.push(ItchUpload {
            id: capture[1].to_string(),
            title,
            windows: block.contains("icon-windows8") || block.contains("Download for Windows"),
        });
    }
    uploads
}

fn resolve_itch(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let host = host_of(url).ok_or_else(|| invalid_url("itch.io 链接无效"))?;
    if !host.ends_with(".itch.io") {
        return Err(invalid_url("资源链接与 itch.io 来源不一致"));
    }
    let path = path_of(url).ok_or_else(|| invalid_url("itch.io 链接无效"))?;
    if path == "/" || path.contains("/download/") || path.contains("/file/") {
        return Err(invalid_url("请使用 itch.io 项目详情页"));
    }
    let page = get_page(context, url, None)?;
    let uploads = itch_uploads(&page.body);
    if uploads.is_empty() && (page.body.contains("buy_btn") || page.body.contains("/purchase")) {
        return Err(SourceError::new(
            "paid_download_requires_web",
            "该项目是付费或自定义价格项目，请打开 itch.io 项目页完成购买/捐赠后下载",
        ));
    }
    let Some(upload) = uploads
        .iter()
        .find(|upload| upload.windows)
        .or_else(|| uploads.first())
    else {
        return Err(SourceError::new(
            "download_requires_web",
            "该项目页没有公开免费上传文件，请打开 itch.io 项目页查看",
        ));
    };

    let base = url.trim_end_matches('/');
    let endpoint = format!("{base}/file/{}?source=view_game&as_props=1", upload.id);
    let response = send(
        context,
        HttpRequest::post_form(endpoint, "")
            .with_accept("application/json")
            .with_referer(url),
    )?;
    ensure_ok(&response)?;
    let body = json_body(&response)?;
    let download = body
        .get("url")
        .and_then(serde_json::Value::as_str)
        .filter(|value| is_http_url(value))
        .ok_or_else(|| resolution_failed("itch.io 没有返回免费文件地址"))?
        .to_string();
    let file = probe_file(context, &download, Some(url))?;
    let download = if file.final_url.starts_with("http") {
        file.final_url
    } else {
        download
    };
    let title = if upload.title.is_empty() {
        None
    } else {
        Some(upload.title.clone())
    };
    Ok(enqueue(download, Some(url.to_string()), title, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::{SearchConfig, SearchContext};
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn html_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "text/html".into(),
            body: body.into(),
        }
    }

    fn archive_response() -> HttpResponse {
        HttpResponse {
            status: 206,
            final_url: String::new(),
            content_type: "application/zip".into(),
            body: "PK\u{3}\u{4}fixture".into(),
        }
    }

    #[test]
    fn vns_legacy_shinnku_api_uses_the_current_public_cdn() {
        let legacy = "https://www.shinnku.com/api/download/0/win/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1/game.7z";
        let current =
            "https://zd.shinnku.top/file/shinnku/0/win/%E5%8D%83%E6%81%8B%E4%B8%87%E8%8A%B1/game.7z";
        assert_eq!(shinnku_file_page(legacy).as_deref(), Some(current));
        assert!(is_public_download_page(VNS_SOURCE, legacy));
        let request = resolve(
            VNS_SOURCE,
            legacy,
            &SearchContext::new(&CannedTransport::new(), &SearchConfig::default()),
        )
        .expect("legacy Shinnku URL maps to the current CDN");
        assert_eq!(request.url, current);
    }

    #[test]
    fn vector_follows_detail_dl_page_fh_page_then_ftp() {
        let detail = "https://www.vector.co.jp/soft/win95/game/se488670.html";
        let dl_page = "https://www.vector.co.jp/soft/dl/win95/game/se488670.html";
        let fh_page = "https://www.vector.co.jp/download/file/win95/game/fh617200.html";
        let ftp = "https://ftp.vector.co.jp/61/72/3084/Fatamorgana_trial_ver3.02.zip";
        let transport = CannedTransport::new()
            .with_response(
                detail,
                html_response(r#"<a href="/soft/dl/win95/game/se488670.html">download</a>"#),
            )
            .with_response(
                dl_page,
                html_response(
                    r#"<a href="/download/file/win95/game/fh617200.html">download</a>"#,
                ),
            )
            .with_response(
                fh_page,
                html_response(
                    r#"<a href="https://ftp.vector.co.jp/61/72/3084/Fatamorgana_trial_ver3.02.zip">file</a>"#,
                ),
            )
            .with_response(ftp, archive_response());
        let config = SearchConfig::default();
        let request = resolve(
            VECTOR_SOURCE,
            detail,
            &SearchContext::new(&transport, &config),
        )
        .expect("real Vector three-stage flow resolves");
        assert_eq!(request.url, ftp);
        assert_eq!(request.referrer.as_deref(), Some(fh_page));
        assert_eq!(
            request.file_name.as_deref(),
            Some("Fatamorgana_trial_ver3.02.zip")
        );
    }

    #[test]
    fn freem_links_and_itch_uploads_are_parsed() {
        let html = r#"<a href="/dl/win/32951">DL</a>"#;
        assert_eq!(
            freem_link_from_html(html, "https://www.freem.ne.jp/win/game/32951", false).as_deref(),
            Some("https://www.freem.ne.jp/dl/win/32951")
        );
        let token =
            r#"<a href="/dl/download/win/32951/f1dac854b981816c1de1346bf6972364">download</a>"#;
        assert_eq!(
            freem_link_from_html(token, "https://www.freem.ne.jp/dl/win/32951", true).as_deref(),
            Some("https://www.freem.ne.jp/dl/download/win/32951/f1dac854b981816c1de1346bf6972364")
        );
        let uploads = itch_uploads(
            r#"<div data-upload_id="10275610"><span title="Download for Linux"></span><strong title="LINUX" class="name">LINUX</strong></div><div data-upload_id="10275613"><span title="Download for Windows"></span><strong title="WIN" class="name">WIN</strong></div>"#,
        );
        assert_eq!(uploads.len(), 2);
        assert!(uploads[1].windows);
        assert_eq!(uploads[1].id, "10275613");
    }

    #[test]
    fn freem_follows_detail_to_token_redirect_to_archive() {
        let detail = "https://www.freem.ne.jp/win/game/32951";
        let dl_page = "https://www.freem.ne.jp/dl/win/32951";
        let token =
            "https://www.freem.ne.jp/dl/download/win/32951/f1dac854b981816c1de1346bf6972364";
        let archive =
            "https://downloads.example.test/archives/win/4617/sample-archive.zip";
        let transport = CannedTransport::new()
            .with_response(
                detail,
                html_response(r#"<a href="/dl/win/32951">download</a>"#),
            )
            .with_response(
                dl_page,
                html_response(
                    r#"<a href="/dl/download/win/32951/f1dac854b981816c1de1346bf6972364">download</a>"#,
                ),
            )
            .with_response(
                token,
                HttpResponse {
                    status: 206,
                    final_url: archive.into(),
                    content_type: "application/zip".into(),
                    body: "PK\u{3}\u{4}fixture".into(),
                },
            );
        let config = SearchConfig::default();
        let request = resolve(
            FREEM_SOURCE,
            detail,
            &SearchContext::new(&transport, &config),
        )
        .expect("real Freem detail flow resolves");
        assert_eq!(request.url, archive);
        assert_eq!(request.referrer.as_deref(), Some(dl_page));
        assert_eq!(
            request.file_name.as_deref(),
            Some("sample-archive.zip")
        );
    }
}
