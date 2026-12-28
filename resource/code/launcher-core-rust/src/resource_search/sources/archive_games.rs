//! Internet Archive software search and public original-file resolution.
//!
//! Search is limited to `mediatype:software` and the item title. The metadata
//! API supplies the exact file list, so a direct link is emitted only for an
//! original public archive the item actually contains. Protocol reference:
//! <https://github.com/jjjake/internetarchive> (AGPL-3.0); no code is copied.
//! The actual archive GET stays in the native download queue.

use crate::browser_state::{percent_decode, EnqueueRequest};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    encode_path_segment, encode_query_value, host_of, unique_items,
};
use crate::resource_search::sources::common::{
    ensure_ok, json_body, remote, send, shape, timed, SourceError, SourceOutcome,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;

pub const ARCHIVE_GAMES: SourceDescriptor = remote(
    "freeweb.archive-games",
    "archive-games",
    "Internet Archive",
    "white",
    &["NoReq", "Software", "DirectLink"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://archive.org/",
);

const SEARCH_RESULTS: usize = 5;
const EXPANDED_RESULTS: usize = 3;
const FILES_PER_ITEM: usize = 4;
const ARCHIVE_EXTENSIONS: &[&str] = &[".zip", ".7z", ".rar", ".exe"];

struct ArchiveFile {
    name: String,
    size: Option<u64>,
}

fn invalid_url(message: impl Into<String>) -> SourceError {
    SourceError::new("invalid_resource_url", message)
}

fn resolution_failed(message: impl Into<String>) -> SourceError {
    SourceError::new("download_resolution_failed", message)
}

fn path_of(url: &str) -> &str {
    let Some(scheme_end) = url.find("://") else {
        return "";
    };
    let after_scheme = &url[scheme_end + 3..];
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    after_scheme[authority_end..]
        .split(['?', '#'])
        .next()
        .unwrap_or("")
}

fn valid_identifier(identifier: &str) -> bool {
    !identifier.is_empty()
        && identifier.len() <= 255
        && identifier.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn valid_file_path(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('\\')
        && name
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
        && !name.chars().any(char::is_control)
}

fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ARCHIVE_EXTENSIONS
        .iter()
        .any(|extension| lower.ends_with(extension))
}

fn size_of(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn archive_file(value: &Value) -> Option<ArchiveFile> {
    if value.get("source").and_then(Value::as_str) != Some("original") {
        return None;
    }
    if value.get("private").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| valid_file_path(name) && is_archive_name(name))?
        .to_string();
    Some(ArchiveFile {
        name,
        size: value.get("size").and_then(size_of),
    })
}

fn archive_files(value: &Value) -> SourceOutcome<Vec<ArchiveFile>> {
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| shape("Internet Archive metadata 响应缺少 files"))?;
    Ok(files.iter().filter_map(archive_file).collect())
}

fn metadata_title(value: &Value) -> Option<String> {
    value
        .get("metadata")?
        .get("title")?
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
}

fn access_restricted(value: &Value) -> bool {
    let Some(metadata) = value.get("metadata") else {
        return false;
    };
    ["access-restricted-item", "access-restricted"]
        .iter()
        .any(|key| {
            metadata.get(*key).is_some_and(|flag| {
                flag.as_bool() == Some(true)
                    || flag
                        .as_str()
                        .is_some_and(|text| text.eq_ignore_ascii_case("true"))
            })
        })
}

fn fetch_metadata(context: &SearchContext<'_>, identifier: &str) -> SourceOutcome<Value> {
    let response = send(
        context,
        HttpRequest::get(format!(
            "https://archive.org/metadata/{}",
            encode_path_segment(identifier)
        ))
        .with_accept("application/json"),
    )?;
    ensure_ok(&response)?;
    json_body(&response)
}

fn details_url(identifier: &str) -> String {
    format!(
        "https://archive.org/details/{}",
        encode_path_segment(identifier)
    )
}

fn download_url(identifier: &str, name: &str) -> String {
    let path = name
        .split('/')
        .map(encode_path_segment)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "https://archive.org/download/{}/{}",
        encode_path_segment(identifier),
        path
    )
}

fn file_name(name: &str) -> Option<String> {
    let name = name.rsplit('/').next()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn enqueue(
    url: String,
    referrer: Option<String>,
    file_name: Option<String>,
    title: Option<String>,
    content_length: Option<u64>,
) -> EnqueueRequest {
    EnqueueRequest {
        partition: host_of(&url),
        url,
        file_name,
        referrer,
        title,
        content_length,
        ..EnqueueRequest::default()
    }
}

fn windows_score(name: &str) -> usize {
    let lower = name.to_ascii_lowercase();
    let mut score = 0;
    let windows_name = lower.contains("windows")
        || lower.contains("[win")
        || lower.contains("_win")
        || lower.contains("-win")
        || lower.contains(" win")
        || ((lower.contains("win32") || lower.contains("win64")) && !lower.contains("darwin"));
    if windows_name {
        score += 4;
    }
    if lower.ends_with(".exe") {
        score += 3;
    }
    score
}

fn choose_details_file(files: &[ArchiveFile]) -> Option<&ArchiveFile> {
    let best = files.iter().map(|file| windows_score(&file.name)).max()?;
    if best > 0 {
        return files.iter().find(|file| windows_score(&file.name) == best);
    }
    (files.len() == 1).then(|| &files[0])
}

pub fn search_archive_games(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(ARCHIVE_GAMES, || {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let escaped = query.replace('\\', "\\\\").replace('"', "\\\"");
        let lucene_query = format!("mediatype:software AND title:\"{escaped}\"");
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://archive.org/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title&rows={SEARCH_RESULTS}&page=1&output=json",
                encode_query_value(&lucene_query)
            ))
            .with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let value = json_body(&response)?;
        let docs = value
            .pointer("/response/docs")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("Internet Archive 搜索响应缺少 response.docs"))?;

        let mut items = Vec::new();
        let mut expanded = 0;
        for doc in docs.iter().take(SEARCH_RESULTS) {
            let Some(identifier) = doc
                .get("identifier")
                .and_then(Value::as_str)
                .filter(|identifier| valid_identifier(identifier))
            else {
                continue;
            };
            let Some(title) = doc
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|title| !title.is_empty())
            else {
                continue;
            };

            if expanded < EXPANDED_RESULTS {
                expanded += 1;
                if let Ok(metadata) = fetch_metadata(context, identifier) {
                    if let Ok(files) = archive_files(&metadata) {
                        if !access_restricted(&metadata) {
                            let mut added = 0;
                            for file in files.iter().take(FILES_PER_ITEM) {
                                items.push(
                                    SearchItem::with_tags(
                                        format!("{title} - {}", file.name),
                                        download_url(identifier, &file.name),
                                        vec!["DirectLink".to_string()],
                                    )
                                    .with_directory(false),
                                );
                                added += 1;
                            }
                            if added > 0 {
                                continue;
                            }
                        }
                    }
                }
            }

            items.push(SearchItem::with_tags(
                title,
                details_url(identifier),
                vec!["DetailPage".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let host = host_of(url).ok_or_else(|| invalid_url("Internet Archive 链接无效"))?;
    if host != "archive.org" && host != "www.archive.org" {
        return Err(invalid_url("资源链接与 Internet Archive 来源不一致"));
    }
    if !url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        return Err(invalid_url("Internet Archive 下载地址必须使用 HTTPS"));
    }

    let path = path_of(url).trim_end_matches('/');
    if let Some(rest) = path.strip_prefix("/download/") {
        let (identifier, name) = rest
            .split_once('/')
            .ok_or_else(|| invalid_url("Internet Archive 直链缺少文件名"))?;
        let identifier = percent_decode(identifier);
        let name = percent_decode(name);
        if !valid_identifier(&identifier) || !valid_file_path(&name) {
            return Err(invalid_url("Internet Archive 直链路径无效"));
        }

        let metadata = fetch_metadata(context, &identifier)?;
        if access_restricted(&metadata) {
            return Err(SourceError::new(
                "download_requires_web",
                "该 Internet Archive 档案受访问限制，不能作为公开直链下载",
            ));
        }
        let files = archive_files(&metadata)?;
        let file = files
            .iter()
            .find(|file| file.name == name)
            .ok_or_else(|| resolution_failed("Internet Archive 档案没有该公开原始文件"))?;
        return Ok(enqueue(
            download_url(&identifier, &file.name),
            Some(details_url(&identifier)),
            file_name(&file.name),
            metadata_title(&metadata),
            file.size,
        ));
    }

    if let Some(identifier) = path.strip_prefix("/details/") {
        let identifier = percent_decode(identifier);
        if !valid_identifier(&identifier) {
            return Err(invalid_url("Internet Archive 档案标识无效"));
        }
        let metadata = fetch_metadata(context, &identifier)?;
        if access_restricted(&metadata) {
            return Err(SourceError::new(
                "download_requires_web",
                "该 Internet Archive 档案受访问限制，不能作为公开直链下载",
            ));
        }
        let files = archive_files(&metadata)?;
        let file = choose_details_file(&files).ok_or_else(|| {
            resolution_failed("该档案没有唯一可确认平台的公开原始压缩文件，请选择具体文件")
        })?;
        return Ok(enqueue(
            download_url(&identifier, &file.name),
            Some(details_url(&identifier)),
            file_name(&file.name),
            metadata_title(&metadata),
            file.size,
        ));
    }

    Err(invalid_url("不是 Internet Archive 的详情页或公开文件直链"))
}
