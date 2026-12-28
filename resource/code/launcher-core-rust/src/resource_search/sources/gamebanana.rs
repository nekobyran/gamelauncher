//! GameBanana mod search and public file resolution.
//!
//! The public v11 API searches mods anonymously and exposes their files through
//! one additional detail request. Protocol reference:
//! <https://github.com/hedge-dev/HedgeModManager> (MIT) and
//! <https://github.com/gunfub/EFMI_Mod_Manager> (GPL-3.0); no code is copied.
//! The actual archive GET stays in the native download queue.

use crate::browser_state::EnqueueRequest;
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{encode_query_value, host_of, unique_items};
use crate::resource_search::sources::common::{
    ensure_ok, json_body, remote, send, shape, timed, SourceError, SourceOutcome,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;

pub const GAMEBANANA: SourceDescriptor = remote(
    "freeweb.gamebanana",
    "gamebanana",
    "GameBanana",
    "gold",
    &["NoReq", "Mod", "DirectLink"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://gamebanana.com/",
);

const SEARCH_RESULTS: usize = 5;
const EXPANDED_RESULTS: usize = 3;
const FILES_PER_MOD: usize = 4;

struct BananaFile {
    name: String,
    download_url: String,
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

fn positive_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .filter(|id| *id > 0)
}

fn download_id(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/dl/")?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains('/') {
        return None;
    }
    rest.parse().ok().filter(|id| *id > 0)
}

fn mod_id(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/mods/")?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains('/') {
        return None;
    }
    rest.parse().ok().filter(|id| *id > 0)
}

fn mod_profile_valid(url: &str, id: u64) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    (host == "gamebanana.com" || host == "www.gamebanana.com") && mod_id(path_of(url)) == Some(id)
}

fn download_url_valid(url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    (host == "gamebanana.com" || host == "www.gamebanana.com")
        && download_id(path_of(url)).is_some()
}

/// `/dl/{id}` redirects to the public CDN copy whose basename is the uploaded
/// file name (`_sFile`). HEAD is refused, so read one byte with a Range GET and
/// take the name from the redirect target instead of downloading the archive.
fn probe_file_name(context: &SearchContext<'_>, file_id: u64) -> Option<String> {
    let response = send(
        context,
        HttpRequest::get(format!("https://gamebanana.com/dl/{file_id}"))
            .with_header("Range", "bytes=0-0"),
    )
    .ok()?;
    if !response.is_ok() {
        return None;
    }
    file_name_of_url(&response.final_url)
}

fn file_name_of_url(url: &str) -> Option<String> {
    let host = host_of(url)?;
    if host != "gamebanana.com" && !host.ends_with(".gamebanana.com") {
        return None;
    }
    let name = path_of(url).rsplit('/').next()?.trim();
    name.contains('.').then(|| name.to_string())
}

fn fetch_mod_files(context: &SearchContext<'_>, mod_id: u64) -> SourceOutcome<Vec<BananaFile>> {
    let response = send(
        context,
        HttpRequest::get(format!(
            "https://gamebanana.com/apiv11/Mod/{mod_id}?_csvProperties=_aFiles"
        ))
        .with_accept("application/json"),
    )?;
    ensure_ok(&response)?;
    let value = json_body(&response)?;
    let files = value
        .get("_aFiles")
        .and_then(Value::as_array)
        .ok_or_else(|| shape("GameBanana 文件响应缺少 _aFiles"))?;

    Ok(files
        .iter()
        .filter_map(|file| {
            let name = file
                .get("_sFile")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())?
                .to_string();
            let download_url = file
                .get("_sDownloadUrl")
                .and_then(Value::as_str)
                .filter(|url| download_url_valid(url))?
                .to_string();
            let size = file.get("_nFilesize").and_then(positive_id);
            Some(BananaFile {
                name,
                download_url,
                size,
            })
        })
        .collect())
}

fn enqueue(
    url: String,
    referrer: Option<String>,
    file_name: Option<String>,
    content_length: Option<u64>,
) -> EnqueueRequest {
    EnqueueRequest {
        partition: host_of(&url),
        url,
        file_name,
        referrer,
        title: None,
        content_length,
        ..EnqueueRequest::default()
    }
}

pub fn search_gamebanana(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(GAMEBANANA, || {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://gamebanana.com/apiv11/Util/Search/Results?_sSearchString={}&_sModelName=Mod&_nPerpage={SEARCH_RESULTS}",
                encode_query_value(query)
            ))
            .with_accept("application/json"),
        )?;
        ensure_ok(&response)?;
        let value = json_body(&response)?;
        let records = value
            .get("_aRecords")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("GameBanana 搜索响应缺少 _aRecords"))?;

        let mut items = Vec::new();
        let mut expanded = 0;
        for record in records.iter().take(SEARCH_RESULTS) {
            let Some(id) = record.get("_idRow").and_then(positive_id) else {
                continue;
            };
            let Some(name) = record
                .get("_sName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let profile_url = record
                .get("_sProfileUrl")
                .and_then(Value::as_str)
                .filter(|url| mod_profile_valid(url, id))
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://gamebanana.com/mods/{id}"));
            let has_files = record
                .get("_bHasFiles")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            if has_files && expanded < EXPANDED_RESULTS {
                expanded += 1;
                if let Ok(files) = fetch_mod_files(context, id) {
                    let mut added = 0;
                    for file in files.into_iter().take(FILES_PER_MOD) {
                        items.push(
                            SearchItem::with_tags(
                                format!("{name} - {}", file.name),
                                file.download_url,
                                vec!["Mod".to_string(), "DirectLink".to_string()],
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

            items.push(SearchItem::with_tags(
                name,
                profile_url,
                vec!["Mod".to_string(), "DetailPage".to_string()],
            ));
        }
        Ok(unique_items(items))
    })
}

pub fn resolve(url: &str, context: &SearchContext<'_>) -> SourceOutcome<EnqueueRequest> {
    let host = host_of(url).ok_or_else(|| invalid_url("GameBanana 链接无效"))?;
    if host != "gamebanana.com" && host != "www.gamebanana.com" {
        return Err(invalid_url("资源链接与 GameBanana 来源不一致"));
    }
    if !url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        return Err(invalid_url("GameBanana 下载地址必须使用 HTTPS"));
    }

    let path = path_of(url);
    if let Some(file_id) = download_id(path) {
        let download_url = format!("https://gamebanana.com/dl/{file_id}");
        let file_name = probe_file_name(context, file_id);
        return Ok(enqueue(download_url, None, file_name, None));
    }

    let mod_id = mod_id(path).ok_or_else(|| invalid_url("不是 GameBanana 的模组或文件链接"))?;
    let referrer = format!("https://gamebanana.com/mods/{mod_id}");
    let file = fetch_mod_files(context, mod_id)?
        .into_iter()
        .next()
        .ok_or_else(|| resolution_failed("GameBanana 模组没有公开文件"))?;
    Ok(enqueue(
        file.download_url,
        Some(referrer),
        Some(file.name),
        file.size,
    ))
}

#[cfg(test)]
mod tests {
    use super::file_name_of_url;

    #[test]
    fn redirect_target_carries_the_real_file_name() {
        assert_eq!(
            file_name_of_url(
                "https://filecache53.gamebanana.com/mods/harveyscoolddlcthing_but_cooler_v2_.zip"
            )
            .as_deref(),
            Some("harveyscoolddlcthing_but_cooler_v2_.zip")
        );
        assert_eq!(file_name_of_url("https://gamebanana.com/dl/975043"), None);
        assert_eq!(file_name_of_url("https://example.com/mods/x.zip"), None);
    }
}
