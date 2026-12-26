//! VNDB Kana metadata search and cover download used by `ScrapeSelectPage`.

use std::{
    fs,
    io::Read,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

const VNDB_ENDPOINT: &str = "https://api.vndb.org/kana/vn";
const RESULTS_LIMIT: u32 = 20;
const MAX_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; rv:109.0) Gecko/20100101 Firefox/119.0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameMetadataCandidate {
    pub source_id: Option<String>,
    pub source_label: Option<String>,
    pub title: String,
    pub cover_image_url: String,
    pub thumbnail_url: Option<String>,
    pub developer: Option<String>,
}

impl GameMetadataCandidate {
    pub fn display_image_url(&self) -> &str {
        self.thumbnail_url
            .as_deref()
            .filter(|url| !url.is_empty())
            .unwrap_or(&self.cover_image_url)
    }
}

pub fn search_vndb(keyword: &str) -> Result<Vec<GameMetadataCandidate>, String> {
    if keyword.trim().is_empty() {
        return Ok(Vec::new());
    }
    let payload = json!({
        "filters": ["search", "=", keyword.trim()],
        "fields": "id,title,alttitle,image{url,thumbnail},developers{name}",
        "results": RESULTS_LIMIT,
    });
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let response = agent
        .post(VNDB_ENDPOINT)
        .set("Content-Type", "application/json")
        .send_string(&payload.to_string())
        .map_err(|error| format!("VNDB 请求失败：{error}"))?;
    if response.status() != 200 {
        return Err(format!("VNDB 返回 HTTP {}", response.status()));
    }
    let body = response
        .into_string()
        .map_err(|error| format!("VNDB 响应无效：{error}"))?;
    let value: Value =
        serde_json::from_str(&body).map_err(|error| format!("VNDB 响应无效：{error}"))?;
    Ok(parse_vndb_results(&value))
}

fn parse_vndb_results(value: &Value) -> Vec<GameMetadataCandidate> {
    let Some(results) = value["results"].as_array() else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for item in results {
        let Some(item) = item.as_object() else {
            continue;
        };
        let id = item
            .get("id")
            .map(value_text)
            .filter(|text| !text.is_empty());
        let mut title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        if title.is_empty() {
            title = item
                .get("alttitle")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
        }
        if title.is_empty() {
            continue;
        }
        let mut cover_image_url = String::new();
        let mut thumbnail_url = None;
        if let Some(image) = item.get("image").and_then(Value::as_object) {
            if let Some(url) = image.get("url").and_then(Value::as_str) {
                cover_image_url = url.trim().to_owned();
            }
            if let Some(url) = image.get("thumbnail").and_then(Value::as_str) {
                let trimmed = url.trim();
                if !trimmed.is_empty() {
                    thumbnail_url = Some(trimmed.to_owned());
                }
            }
        }
        let developer = item
            .get("developers")
            .and_then(Value::as_array)
            .and_then(|developers| developers.first())
            .and_then(|developer| developer.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        candidates.push(GameMetadataCandidate {
            source_id: id,
            source_label: Some("VNDB".into()),
            title,
            cover_image_url,
            thumbnail_url,
            developer,
        });
    }
    candidates
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

pub fn download_cover_to_library(
    candidate: &GameMetadataCandidate,
    covers_directory: &Path,
) -> Option<String> {
    let mut urls = Vec::new();
    if let Some(thumbnail) = candidate.thumbnail_url.as_deref()
        && !thumbnail.trim().is_empty()
    {
        urls.push(thumbnail.trim().to_owned());
    }
    if !candidate.cover_image_url.trim().is_empty() {
        urls.push(candidate.cover_image_url.trim().to_owned());
    }
    for url in urls {
        if let Some(path) = download_one_cover(&url, candidate, covers_directory) {
            return Some(path);
        }
    }
    None
}

fn download_one_cover(
    url: &str,
    candidate: &GameMetadataCandidate,
    covers_directory: &Path,
) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .build();
    let response = agent
        .get(url)
        .set("User-Agent", USER_AGENT)
        .set("Referer", "https://vndb.org/")
        .call()
        .ok()?;
    if response.status() != 200 {
        return None;
    }
    let content_type = response
        .header("Content-Type")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return None;
    }
    let extension = extension_from_uri(&parsed)
        .or_else(|| extension_from_content_type(&content_type))
        .unwrap_or("jpg");
    fs::create_dir_all(covers_directory).ok()?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_micros());
    let safe_id = candidate
        .source_id
        .as_deref()
        .unwrap_or("metadata")
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let temporary = std::env::temp_dir().join(format!(
        "must-you-metadata-{safe_id}-{nonce}-{}.{extension}",
        std::process::id()
    ));
    fs::write(&temporary, bytes).ok()?;
    let imported = crate::local_cover::import_local_cover(&temporary, covers_directory);
    let _ = fs::remove_file(&temporary);
    imported.ok()
}

fn extension_from_uri(uri: &url::Url) -> Option<&'static str> {
    let lower = uri.path().to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("jpg")
    } else if lower.ends_with(".png") {
        Some("png")
    } else if lower.ends_with(".webp") {
        Some("webp")
    } else {
        None
    }
}

fn extension_from_content_type(content_type: &str) -> Option<&'static str> {
    if content_type.contains("jpeg") || content_type.contains("jpg") {
        Some("jpg")
    } else if content_type.contains("png") {
        Some("png")
    } else if content_type.contains("webp") {
        Some("webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vndb_payload_maps_titles_images_and_first_developer() {
        let value = json!({
            "results": [
                {
                    "id": "v123",
                    "title": "Example Story",
                    "alttitle": null,
                    "image": {
                        "url": "https://t.vndb.org/cv/1.jpg",
                        "thumbnail": "https://t.vndb.org/cv/1t.jpg"
                    },
                    "developers": [{"name": "Example Studio"}]
                },
                {"id": "v2", "title": "", "alttitle": "Alt Title"},
                {"id": "v3", "title": ""}
            ]
        });
        let candidates = parse_vndb_results(&value);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].source_id.as_deref(), Some("v123"));
        assert_eq!(candidates[0].title, "Example Story");
        assert_eq!(
            candidates[0].thumbnail_url.as_deref(),
            Some("https://t.vndb.org/cv/1t.jpg")
        );
        assert_eq!(candidates[0].developer.as_deref(), Some("Example Studio"));
        assert_eq!(candidates[1].title, "Alt Title");
        assert_eq!(candidates[1].display_image_url(), "");
    }

    #[test]
    fn image_extension_matches_flutter_uri_and_content_type_rules() {
        let jpg = url::Url::parse("https://t.vndb.org/cv/1.jpg").unwrap();
        let webp = url::Url::parse("https://t.vndb.org/cv/1.webp?size=1").unwrap();
        let unknown = url::Url::parse("https://t.vndb.org/cv/1").unwrap();
        assert_eq!(extension_from_uri(&jpg), Some("jpg"));
        assert_eq!(extension_from_uri(&webp), Some("webp"));
        assert_eq!(extension_from_uri(&unknown), None);
        assert_eq!(
            extension_from_content_type("image/jpeg; charset=binary"),
            Some("jpg")
        );
        assert_eq!(extension_from_content_type("image/png"), Some("png"));
        assert_eq!(
            extension_from_content_type("application/octet-stream"),
            None
        );
    }
}
