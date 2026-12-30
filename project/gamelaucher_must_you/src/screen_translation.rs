//! Screen translation image preparation, provider requests and offline platform OCR.

use std::io::Read;

use image::{RgbaImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    runtime_overlay::{RuntimeTranslationRegion, RuntimeTranslationResult},
    screen_translation_settings::{
        ScreenTranslationProfile, luna_base_uri, openai_completions_uri,
    },
};

const MAX_ENCODED_BYTES: usize = 4 * 1024 * 1024;
const MAX_DIMENSION: u32 = 1600;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct PreparedScreenImage {
    pub jpeg_bytes: Vec<u8>,
    pub sha256_hex: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub enum TranslationOutcome {
    Deduped,
    Fresh {
        image_hash: String,
        result: RuntimeTranslationResult,
    },
}

pub fn prepare_screen_rgba(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<PreparedScreenImage, String> {
    if width == 0 || height == 0 {
        return Err("截图为空。".into());
    }
    let image =
        RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "无法读取游戏截图。".to_owned())?;
    let longest = width.max(height);
    let image = if longest > MAX_DIMENSION {
        let scale = f64::from(MAX_DIMENSION) / f64::from(longest);
        let target_width = ((f64::from(width) * scale).round() as u32).max(1);
        let target_height = ((f64::from(height) * scale).round() as u32).max(1);
        image::imageops::resize(&image, target_width, target_height, FilterType::Triangle)
    } else {
        image
    };
    let mut quality = 82_u8;
    let encoded = loop {
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode_image(&image)
            .map_err(|_| "无法编码游戏截图。".to_owned())?;
        if bytes.len() <= MAX_ENCODED_BYTES || quality <= 46 {
            if bytes.len() > MAX_ENCODED_BYTES {
                return Err("压缩后的截图仍超过 4 MiB。".into());
            }
            break bytes;
        }
        quality -= 8;
    };
    let digest = Sha256::digest(&encoded);
    let mut sha256_hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(sha256_hex, "{byte:02x}");
    }
    Ok(PreparedScreenImage {
        jpeg_bytes: encoded,
        sha256_hex,
        width: image.width(),
        height: image.height(),
    })
}

pub fn translate_screen_rgba(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    force: bool,
    last_hash: Option<&str>,
    last_result: Option<&RuntimeTranslationResult>,
) -> Result<TranslationOutcome, String> {
    let prepared = prepare_screen_rgba(rgba, width, height)?;
    if !force && last_hash == Some(prepared.sha256_hex.as_str()) && last_result.is_some() {
        return Ok(TranslationOutcome::Deduped);
    }
    let result = translate_prepared(profile, api_key, &prepared)?;
    Ok(TranslationOutcome::Fresh {
        image_hash: prepared.sha256_hex,
        result,
    })
}

pub fn translate_prepared(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    prepared: &PreparedScreenImage,
) -> Result<RuntimeTranslationResult, String> {
    if profile.ocr_mode == "on-device" {
        let ocr = local_ocr::recognize(&prepared.jpeg_bytes, &profile.source_language)?;
        return translate_with_local_ocr(profile, api_key, prepared, &ocr);
    }
    if profile.provider == "luna-http" {
        return translate_with_luna(profile, prepared);
    }
    translate_with_openai(profile, api_key, prepared)
}

fn required_api_key(api_key: Option<&str>) -> Result<&str, String> {
    api_key
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "尚未保存 API 密钥。".to_owned())
}

fn required_model(profile: &ScreenTranslationProfile) -> Result<&str, String> {
    let model = profile.model.trim();
    if model.is_empty() {
        Err("请输入模型名称。".into())
    } else {
        Ok(model)
    }
}

fn translate_with_openai(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    prepared: &PreparedScreenImage,
) -> Result<RuntimeTranslationResult, String> {
    let key = required_api_key(api_key)?;
    let model = required_model(profile)?;
    let uri = openai_completions_uri(&profile.endpoint).map_err(str::to_owned)?;
    let source_language = if profile.source_language.trim().is_empty() {
        "auto"
    } else {
        profile.source_language.trim()
    };
    let target_language = if profile.target_language.trim().is_empty() {
        "简体中文"
    } else {
        profile.target_language.trim()
    };
    let prompt = format!(
        "源语言：{source_language}\n目标语言：{target_language}\n请识别并翻译当前游戏画面，并返回每段文字的 0~1 归一化坐标。"
    );
    let system_prompt = if profile.system_prompt.trim().is_empty() {
        crate::screen_translation_settings::DEFAULT_SYSTEM_PROMPT
    } else {
        profile.system_prompt.trim()
    };
    let body = json!({
        "model": model,
        "temperature": 0.2,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": [
                {"type": "text", "text": prompt},
                {"type": "image_url", "image_url": {
                    "url": format!("data:image/jpeg;base64,{}", base64_encode(&prepared.jpeg_bytes)),
                    "detail": "high"
                }}
            ]}
        ]
    });
    let response = send_http(
        "POST",
        uri.as_str(),
        Some(&format!("Bearer {key}")),
        Some(&body.to_string()),
    )?;
    let decoded: Value =
        serde_json::from_str(&response).map_err(|_| "翻译服务返回了无法解析的数据。".to_owned())?;
    let content = openai_content(&decoded)?;
    parse_translation_result(&content, prepared)
}

fn translate_with_luna(
    profile: &ScreenTranslationProfile,
    prepared: &PreparedScreenImage,
) -> Result<RuntimeTranslationResult, String> {
    let base = luna_base_uri(&profile.endpoint).map_err(str::to_owned)?;
    let mut ocr_url = append_path(&base, "/api/ocr");
    if !profile.luna_ocr_id.trim().is_empty() {
        ocr_url
            .query_pairs_mut()
            .append_pair("id", profile.luna_ocr_id.trim());
    }
    let ocr_body = json!({"image": base64_encode(&prepared.jpeg_bytes)});
    let ocr_response = send_http("POST", ocr_url.as_str(), None, Some(&ocr_body.to_string()))?;
    let ocr_json: Value = parse_json_or_text(&ocr_response)?;
    let source = extract_text(&ocr_json).trim().to_owned();
    if source.is_empty() {
        return Err("LunaTranslator 未识别到文字。".into());
    }
    let translated = translate_text_with_luna(profile, &source)?;
    Ok(RuntimeTranslationResult {
        source_text: source,
        translated_text: translated,
        image_hash: prepared.sha256_hex.clone(),
        regions: Vec::new(),
    })
}

pub(crate) struct LocalImagePreview {
    pub rgba: std::sync::Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub engine: String,
    pub language: String,
    pub result: RuntimeTranslationResult,
}

pub(crate) fn preview_local_image(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    path: &std::path::Path,
) -> Result<LocalImagePreview, String> {
    if profile.ocr_mode != "on-device" {
        return Err("图片实测仅支持本机 OCR。".into());
    }
    let bytes = std::fs::read(path).map_err(|error| format!("读取图片失败，{error}"))?;
    if bytes.is_empty() {
        return Err("图片文件为空。".into());
    }
    let image = image::load_from_memory(&bytes)
        .map_err(|_| "图片已损坏或格式不受支持。".to_owned())?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let prepared = prepare_screen_rgba(image.into_raw(), width, height)?;
    let preview = image::load_from_memory(&prepared.jpeg_bytes)
        .map_err(|_| "无法解码本机 OCR 预览图。".to_owned())?
        .into_rgba8();
    let ocr = local_ocr::recognize(&prepared.jpeg_bytes, &profile.source_language)?;
    let result = translate_with_local_ocr(profile, api_key, &prepared, &ocr)?;
    Ok(LocalImagePreview {
        rgba: preview.into_raw().into(),
        width: prepared.width,
        height: prepared.height,
        engine: ocr.engine,
        language: ocr.language,
        result,
    })
}

fn translate_with_local_ocr(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    prepared: &PreparedScreenImage,
    ocr: &LocalOcrResult,
) -> Result<RuntimeTranslationResult, String> {
    if ocr.regions.is_empty() {
        return Err("本机 OCR 未识别到带坐标的文字。".into());
    }
    let mut regions = Vec::new();
    let mut source_lines = Vec::new();
    let mut translated_lines = Vec::new();
    for region in ocr.regions.iter().take(32) {
        let translation = if profile.provider == "luna-http" {
            translate_text_with_luna(profile, &region.text)?
        } else {
            translate_text_with_openai(profile, api_key, &region.text)?
        };
        if translation.trim().is_empty() {
            return Err("翻译服务未返回逐区域译文。".into());
        }
        source_lines.push(region.text.clone());
        translated_lines.push(translation.clone());
        regions.push(RuntimeTranslationRegion {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
            source_text: region.text.clone(),
            translated_text: translation,
            confidence: region.confidence,
            coordinate_source: "local-ocr".into(),
        });
    }
    Ok(RuntimeTranslationResult {
        source_text: source_lines.join("\n"),
        translated_text: translated_lines.join("\n"),
        image_hash: prepared.sha256_hex.clone(),
        regions,
    })
}

fn translate_text_with_openai(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
    source: &str,
) -> Result<String, String> {
    let key = required_api_key(api_key)?;
    let model = required_model(profile)?;
    let uri = openai_completions_uri(&profile.endpoint).map_err(str::to_owned)?;
    let source_language = if profile.source_language.trim().is_empty() {
        "auto"
    } else {
        profile.source_language.trim()
    };
    let target_language = if profile.target_language.trim().is_empty() {
        "简体中文"
    } else {
        profile.target_language.trim()
    };
    let body = json!({
        "model": model,
        "temperature": 0.1,
        "messages": [
            {
                "role": "system",
                "content": format!(
                    "Translate the supplied game text from {source_language} to {target_language}. Return only the translation. Preserve meaning, names, tone, and line breaks."
                )
            },
            {"role": "user", "content": source}
        ]
    });
    let response = send_http(
        "POST",
        uri.as_str(),
        Some(&format!("Bearer {key}")),
        Some(&body.to_string()),
    )?;
    let decoded: Value =
        serde_json::from_str(&response).map_err(|_| "翻译服务返回了无法解析的数据。".to_owned())?;
    let translated = openai_content(&decoded)?.trim().to_owned();
    if translated.is_empty() {
        Err("翻译服务未返回逐区域译文。".into())
    } else {
        Ok(translated)
    }
}

fn translate_text_with_luna(
    profile: &ScreenTranslationProfile,
    source: &str,
) -> Result<String, String> {
    let base = luna_base_uri(&profile.endpoint).map_err(str::to_owned)?;
    let mut url = append_path(&base, "/api/translate");
    url.query_pairs_mut().append_pair("text", source);
    if !profile.luna_translator_id.trim().is_empty() {
        url.query_pairs_mut()
            .append_pair("id", profile.luna_translator_id.trim());
    }
    let response = send_http("GET", url.as_str(), None, None)?;
    let decoded = parse_json_or_text(&response)?;
    let translated = extract_text(&decoded).trim().to_owned();
    if translated.is_empty() {
        Err("LunaTranslator 未返回逐区域译文。".into())
    } else {
        Ok(translated)
    }
}

fn append_path(base: &url::Url, suffix: &str) -> url::Url {
    let path = base.path().trim_end_matches('/').to_owned();
    let mut url = base.clone();
    url.set_path(&format!("{path}{suffix}"));
    url
}

fn send_http(
    method: &str,
    url: &str,
    authorization: Option<&str>,
    body: Option<&str>,
) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(35))
        .build();
    let result = match method {
        "POST" => {
            let mut call = agent.post(url).set("Content-Type", "application/json");
            if let Some(authorization) = authorization {
                call = call.set("Authorization", authorization);
            }
            call.send_string(body.unwrap_or_default())
        }
        _ => {
            let mut call = agent.get(url);
            if let Some(authorization) = authorization {
                call = call.set("Authorization", authorization);
            }
            call.call()
        }
    };
    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("翻译服务请求失败（HTTP {code}）。"));
        }
        Err(ureq::Error::Transport(error)) => {
            let message = error.to_string().to_ascii_lowercase();
            return Err(
                if message.contains("timed out") || message.contains("timeout") {
                    "翻译服务请求超时。".into()
                } else {
                    "无法连接翻译服务。".into()
                },
            );
        }
    };
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法连接翻译服务。".to_owned())?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err("翻译服务响应超过 2 MiB。".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_json_or_text(body: &str) -> Result<Value, String> {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        return Ok(value);
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        Err("翻译服务返回了无法解析的数据。".into())
    } else {
        Ok(Value::String(trimmed.to_owned()))
    }
}

fn openai_content(value: &Value) -> Result<String, String> {
    let choices = value
        .get("choices")
        .and_then(Value::as_array)
        .ok_or_else(|| "模型响应缺少 choices。".to_owned())?;
    let message = choices
        .first()
        .and_then(|choice| choice.get("message"))
        .ok_or_else(|| "模型响应缺少 message。".to_owned())?;
    match message.get("content") {
        Some(Value::String(content)) => Ok(content.clone()),
        Some(Value::Array(parts)) => {
            let text = parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            if text.is_empty() {
                Err("模型响应缺少文本内容。".into())
            } else {
                Ok(text)
            }
        }
        _ => Err("模型响应缺少文本内容。".into()),
    }
}

fn extract_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(extract_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => {
            for key in [
                "text",
                "translation",
                "translated",
                "result",
                "source",
                "ocr",
            ] {
                if let Some(text) = map.get(key).and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    return text.trim().to_owned();
                }
            }
            for key in ["data", "value", "content"] {
                if let Some(nested) = map.get(key) {
                    let text = extract_text(nested);
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

pub fn parse_translation_result(
    content: &str,
    prepared: &PreparedScreenImage,
) -> Result<RuntimeTranslationResult, String> {
    let mut normalized = content.trim();
    if normalized.starts_with("```") {
        normalized = normalized.trim_start_matches("```");
        normalized = normalized.strip_prefix("json").unwrap_or(normalized);
        normalized = normalized.trim_start();
        normalized = normalized.trim_end_matches("```").trim_end();
    }
    let mut source = String::new();
    let mut translation = String::new();
    let mut regions = Vec::new();
    if let Ok(decoded) = serde_json::from_str::<Value>(normalized) {
        match decoded {
            Value::Object(map) => {
                source = first_string(&map, &["source", "original", "ocr", "text"]);
                translation =
                    first_string(&map, &["translation", "translated", "target", "result"]);
                let raw_regions = map
                    .get("regions")
                    .or_else(|| map.get("boxes"))
                    .or_else(|| map.get("items"))
                    .or_else(|| map.get("lines"));
                regions = parse_regions(raw_regions, prepared);
            }
            Value::Array(items) => {
                regions = parse_regions(Some(&Value::Array(items)), prepared);
            }
            _ => {}
        }
    } else {
        translation = normalized.to_owned();
    }
    if !regions.is_empty() {
        if source.is_empty() {
            source = regions
                .iter()
                .map(|region| region.source_text.trim())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
        }
        if translation.is_empty() {
            translation = regions
                .iter()
                .map(|region| region.translated_text.trim())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    if translation.trim().is_empty() {
        if normalized.is_empty() {
            return Err("模型未返回译文。".into());
        }
        translation = normalized.to_owned();
    }
    Ok(RuntimeTranslationResult {
        source_text: source,
        translated_text: translation,
        image_hash: prepared.sha256_hex.clone(),
        regions,
    })
}

fn parse_regions(
    raw: Option<&Value>,
    prepared: &PreparedScreenImage,
) -> Vec<RuntimeTranslationRegion> {
    let mut value = raw;
    if let Some(Value::Object(map)) = value {
        value = map
            .get("regions")
            .or_else(|| map.get("boxes"))
            .or_else(|| map.get("items"))
            .or_else(|| map.get("lines"))
            .or_else(|| map.get("data"));
    }
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for item in items.iter().take(32) {
        let Some(map) = item.as_object() else {
            continue;
        };
        let Some((x, y, width, height)) = parse_bounds(map, prepared) else {
            continue;
        };
        let source = first_string(map, &["source", "original", "ocr", "text"]);
        let translation = first_string(map, &["translation", "translated", "target", "result"]);
        let source = limited_text(&source, 100);
        let translation = limited_text(&translation, 100);
        let confidence = first_number(map, &["confidence", "score", "probability"])
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if source.trim().is_empty()
            || translation.trim().is_empty()
            || width <= 0.0
            || height <= 0.0
            || x >= 1.0
            || y >= 1.0
        {
            continue;
        }
        result.push(RuntimeTranslationRegion {
            x,
            y,
            width,
            height,
            source_text: source,
            translated_text: translation,
            confidence,
            coordinate_source: "provider-bbox".into(),
        });
    }
    result
}

fn parse_bounds(
    map: &Map<String, Value>,
    prepared: &PreparedScreenImage,
) -> Option<(f64, f64, f64, f64)> {
    let mut x = first_number(map, &["x", "left"]);
    let mut y = first_number(map, &["y", "top"]);
    let mut width = first_number(map, &["width", "w"]);
    let mut height = first_number(map, &["height", "h"]);
    if width.is_none()
        && let (Some(left), Some(right)) = (
            first_number(map, &["left"]).or(x),
            first_number(map, &["right", "x2"]),
        )
    {
        x = Some(left);
        width = Some(right - left);
    }
    if height.is_none()
        && let (Some(top), Some(bottom)) = (
            first_number(map, &["top"]).or(y),
            first_number(map, &["bottom", "y2"]),
        )
    {
        y = Some(top);
        height = Some(bottom - top);
    }
    if (x.is_none() || y.is_none() || width.is_none() || height.is_none())
        && let Some(box_value) = map
            .get("box")
            .or_else(|| map.get("bbox"))
            .or_else(|| map.get("rect"))
            .or_else(|| map.get("position"))
    {
        let mut values = Vec::new();
        collect_numbers(box_value, &mut values);
        if values.len() >= 4 {
            if values.len() == 4 {
                let candidate_x = x.unwrap_or(values[0]);
                let candidate_y = y.unwrap_or(values[1]);
                x = Some(candidate_x);
                y = Some(candidate_y);
                let looks_like_corners = values[2] > candidate_x && values[3] > candidate_y;
                width = width.or(Some(if looks_like_corners {
                    values[2] - candidate_x
                } else {
                    values[2]
                }));
                height = height.or(Some(if looks_like_corners {
                    values[3] - candidate_y
                } else {
                    values[3]
                }));
            } else {
                let pairs = values.chunks_exact(2).collect::<Vec<_>>();
                let min_x = pairs
                    .iter()
                    .map(|pair| pair[0])
                    .fold(f64::INFINITY, f64::min);
                let min_y = pairs
                    .iter()
                    .map(|pair| pair[1])
                    .fold(f64::INFINITY, f64::min);
                let max_x = pairs
                    .iter()
                    .map(|pair| pair[0])
                    .fold(f64::NEG_INFINITY, f64::max);
                let max_y = pairs
                    .iter()
                    .map(|pair| pair[1])
                    .fold(f64::NEG_INFINITY, f64::max);
                x = x.or(Some(min_x));
                y = y.or(Some(min_y));
                width = width.or(Some(max_x - min_x));
                height = height.or(Some(max_y - min_y));
            }
        }
    }
    let (mut x, mut y, mut width, mut height) = (x?, y?, width?, height?);
    if x > 1.0001 || y > 1.0001 || width > 1.0001 || height > 1.0001 {
        x /= f64::from(prepared.width);
        y /= f64::from(prepared.height);
        width /= f64::from(prepared.width);
        height /= f64::from(prepared.height);
    }
    let normalized_x = x.clamp(0.0, 0.99);
    let normalized_y = y.clamp(0.0, 0.99);
    let normalized_width = width.clamp(
        1.0 / f64::from(prepared.width).max(1.0),
        (1.0 - normalized_x).max(1.0 / f64::from(prepared.width).max(1.0)),
    );
    let normalized_height = height.clamp(
        1.0 / f64::from(prepared.height).max(1.0),
        (1.0 - normalized_y).max(1.0 / f64::from(prepared.height).max(1.0)),
    );
    Some((
        normalized_x,
        normalized_y,
        normalized_width,
        normalized_height,
    ))
}

fn collect_numbers(value: &Value, output: &mut Vec<f64>) {
    match value {
        Value::Number(number) => {
            if let Some(number) = number.as_f64() {
                output.push(number);
            }
        }
        Value::String(text) => {
            if let Ok(number) = text.trim().parse::<f64>() {
                output.push(number);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_numbers(item, output);
            }
        }
        _ => {}
    }
}

fn first_string(map: &Map<String, Value>, keys: &[&str]) -> String {
    keys.iter()
        .filter_map(|key| map.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_default()
}

fn first_number(map: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for key in keys {
        match map.get(*key) {
            Some(Value::Number(number)) => {
                if let Some(number) = number.as_f64() {
                    return Some(number);
                }
            }
            Some(Value::String(text)) => {
                if let Ok(number) = text.trim().parse::<f64>() {
                    return Some(number);
                }
            }
            _ => {}
        }
    }
    None
}

fn limited_text(text: &str, limit: usize) -> String {
    text.trim().chars().take(limit).collect()
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = u32::from(chunk[0]);
        let b = u32::from(*chunk.get(1).unwrap_or(&0));
        let c = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (a << 16) | (b << 8) | c;
        output.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        output.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        output.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    output
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(target_os = "android", derive(serde::Deserialize))]
struct LocalOcrResult {
    engine: String,
    language: String,
    regions: Vec<LocalOcrRegion>,
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(target_os = "android", derive(serde::Deserialize))]
struct LocalOcrRegion {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    text: String,
    confidence: f64,
}

pub(crate) fn ensure_local_ocr(source_language: &str) -> Result<(), String> {
    local_ocr::ensure_available(source_language.trim())
}

#[cfg(windows)]
mod local_ocr {
    use std::collections::HashMap;

    use super::{LocalOcrRegion, LocalOcrResult};
    use windows::{
        Globalization::Language,
        Graphics::Imaging::BitmapDecoder,
        Media::Ocr::OcrEngine,
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
        Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
        core::HSTRING,
    };

    pub fn recognize(jpeg_bytes: &[u8], source_language: &str) -> Result<LocalOcrResult, String> {
        if jpeg_bytes.is_empty() || jpeg_bytes.len() > 4 * 1024 * 1024 {
            return Err("本机 OCR 输入图片为空或超过 4 MiB。".into());
        }
        with_engine(source_language, |engine| {
            recognize_inner(jpeg_bytes, engine)
        })
    }

    pub fn ensure_available(source_language: &str) -> Result<(), String> {
        with_engine(source_language, |_| Ok(()))
    }

    fn with_engine<T>(
        source_language: &str,
        operation: impl FnOnce(OcrEngine) -> Result<T, String>,
    ) -> Result<T, String> {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let should_uninitialize = initialized.is_ok();
        let result = create_engine(source_language).and_then(operation);
        if should_uninitialize {
            unsafe {
                CoUninitialize();
            }
        }
        result
    }

    fn recognize_inner(jpeg_bytes: &[u8], engine: OcrEngine) -> Result<LocalOcrResult, String> {
        let stream =
            InMemoryRandomAccessStream::new().map_err(|_| "本机 OCR 模型不可用。".to_owned())?;
        let writer = DataWriter::CreateDataWriter(&stream)
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?;
        writer
            .WriteBytes(jpeg_bytes)
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?;
        writer
            .StoreAsync()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?
            .join()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?;
        writer
            .FlushAsync()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?
            .join()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?;
        let _ = writer.DetachStream();
        stream
            .Seek(0)
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?;
        let decoder = BitmapDecoder::CreateAsync(&stream)
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?
            .join()
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?;
        let image_width = decoder
            .PixelWidth()
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?;
        let image_height = decoder
            .PixelHeight()
            .map_err(|_| "本机 OCR 无法读取这张图片。".to_owned())?;
        let max_dimension = OcrEngine::MaxImageDimension().unwrap_or(4096);
        if image_width == 0
            || image_height == 0
            || image_width > max_dimension
            || image_height > max_dimension
        {
            return Err("本机 OCR 无法读取这张图片。".into());
        }
        let bitmap = decoder
            .GetSoftwareBitmapAsync()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?
            .join()
            .map_err(|_| "本机 OCR 模型不可用。".to_owned())?;
        let recognized = engine
            .RecognizeAsync(&bitmap)
            .map_err(|_| "本机 OCR 执行失败。".to_owned())?
            .join()
            .map_err(|_| "本机 OCR 执行失败。".to_owned())?;
        let lines = recognized
            .Lines()
            .map_err(|_| "本机 OCR 执行失败。".to_owned())?;
        let line_count = lines.Size().map_err(|_| "本机 OCR 执行失败。".to_owned())?;
        let mut regions = Vec::new();
        for index in 0..line_count.min(32) {
            let line = lines
                .GetAt(index)
                .map_err(|_| "本机 OCR 执行失败。".to_owned())?;
            let text = line
                .Text()
                .map_err(|_| "本机 OCR 执行失败。".to_owned())?
                .to_string_lossy();
            let text = text.trim().chars().take(4000).collect::<String>();
            if text.is_empty() {
                continue;
            }
            let mut left = f64::INFINITY;
            let mut top = f64::INFINITY;
            let mut right = 0.0_f64;
            let mut bottom = 0.0_f64;
            let words = line.Words().map_err(|_| "本机 OCR 执行失败。".to_owned())?;
            let word_count = words.Size().map_err(|_| "本机 OCR 执行失败。".to_owned())?;
            for word_index in 0..word_count {
                let word = words
                    .GetAt(word_index)
                    .map_err(|_| "本机 OCR 执行失败。".to_owned())?;
                let bounds = word
                    .BoundingRect()
                    .map_err(|_| "本机 OCR 执行失败。".to_owned())?;
                let x = f64::from(bounds.X);
                let y = f64::from(bounds.Y);
                let width = f64::from(bounds.Width);
                let height = f64::from(bounds.Height);
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + width);
                bottom = bottom.max(y + height);
            }
            if !left.is_finite() || !top.is_finite() || right <= left || bottom <= top {
                continue;
            }
            let x = (left / f64::from(image_width)).clamp(0.0, 0.99);
            let y = (top / f64::from(image_height)).clamp(0.0, 0.99);
            let width = ((right - left) / f64::from(image_width))
                .clamp(1.0 / f64::from(image_width), 1.0 - x);
            let height = ((bottom - top) / f64::from(image_height))
                .clamp(1.0 / f64::from(image_height), 1.0 - y);
            regions.push(LocalOcrRegion {
                x,
                y,
                width,
                height,
                text,
                confidence: 0.0,
            });
        }
        if regions.is_empty() {
            return Err("本机 OCR 未识别到带坐标的文字。".into());
        }
        let language = engine
            .RecognizerLanguage()
            .and_then(|language| language.LanguageTag())
            .map_err(|_| "无法读取本机 OCR 识别语言。".to_owned())?
            .to_string_lossy();
        Ok(LocalOcrResult {
            engine: "Windows.Media.Ocr".into(),
            language,
            regions,
        })
    }

    fn create_engine(source_language: &str) -> Result<OcrEngine, String> {
        let tag = resolve_language_tag(source_language);
        if tag.is_empty() {
            return OcrEngine::TryCreateFromUserProfileLanguages()
                .map_err(|_| "本机未安装所选语言的 OCR 模型。".to_owned());
        }
        let language = Language::CreateLanguage(&HSTRING::from(tag))
            .map_err(|_| "本机未安装所选语言的 OCR 模型。".to_owned())?;
        let supported = OcrEngine::IsLanguageSupported(&language).unwrap_or(false);
        if !supported {
            return Err("本机未安装所选语言的 OCR 模型。".into());
        }
        OcrEngine::TryCreateFromLanguage(&language)
            .map_err(|_| "本机未安装所选语言的 OCR 模型。".to_owned())
    }

    fn resolve_language_tag(source_language: &str) -> String {
        let normalized = source_language.trim().to_ascii_lowercase();
        if normalized.is_empty() || normalized == "auto" {
            return String::new();
        }
        let aliases: HashMap<&str, &str> = HashMap::from([
            ("ja", "ja"),
            ("jp", "ja"),
            ("zh", "zh-Hans"),
            ("ko", "ko"),
            ("kr", "ko"),
            ("en", "en"),
        ]);
        if let Some(tag) = aliases.get(normalized.as_str()) {
            return (*tag).into();
        }
        if normalized.contains("japanese")
            || source_language.contains("日语")
            || source_language.contains("日文")
        {
            return "ja".into();
        }
        if normalized.contains("traditional")
            || source_language.contains("繁体")
            || source_language.contains("繁體")
            || source_language.contains("漢語")
        {
            return "zh-Hant".into();
        }
        if normalized.contains("chinese")
            || normalized.contains("simplified")
            || source_language.contains("简体")
            || source_language.contains("中文")
            || source_language.contains("汉语")
        {
            return "zh-Hans".into();
        }
        if normalized.contains("korean")
            || source_language.contains("韩语")
            || source_language.contains("韓語")
        {
            return "ko".into();
        }
        if normalized.contains("english")
            || source_language.contains("英语")
            || source_language.contains("英語")
        {
            return "en".into();
        }
        source_language.trim().to_owned()
    }
}

#[cfg(target_os = "android")]
mod local_ocr {
    use super::LocalOcrResult;

    pub fn ensure_available(source_language: &str) -> Result<(), String> {
        crate::android_host::check_ocr_language(source_language)
    }

    pub fn recognize(jpeg_bytes: &[u8], source_language: &str) -> Result<LocalOcrResult, String> {
        let response = crate::android_host::recognize_screen(jpeg_bytes, source_language)?;
        let value: serde_json::Value =
            serde_json::from_str(&response).map_err(|_| "本机 OCR 返回格式无效。".to_owned())?;
        if let Some(code) = value["error"].as_str() {
            let message = match code {
                "local_ocr_image_invalid" => "本机 OCR 无法读取这张图片。",
                "local_ocr_language_unavailable" => "本机未安装所选语言的 OCR 模型。",
                "local_ocr_empty" => "本机 OCR 未识别到带坐标的文字。",
                "local_ocr_cancelled" => "已取消本机 OCR。",
                _ => "本机 OCR 执行失败。",
            };
            return Err(message.to_owned());
        }
        serde_json::from_value(value).map_err(|_| "本机 OCR 返回的文字区域无效。".to_owned())
    }
}

#[cfg(not(any(windows, target_os = "android")))]
mod local_ocr {
    use super::LocalOcrResult;

    pub fn ensure_available(_source_language: &str) -> Result<(), String> {
        Err("当前平台未提供本机 OCR。".into())
    }

    pub fn recognize(_jpeg_bytes: &[u8], _source_language: &str) -> Result<LocalOcrResult, String> {
        Err("当前平台未提供本机 OCR。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared(width: u32, height: u32) -> PreparedScreenImage {
        PreparedScreenImage {
            jpeg_bytes: Vec::new(),
            sha256_hex: "hash".into(),
            width,
            height,
        }
    }

    #[test]
    fn parses_plain_and_structured_regions() {
        let plain = parse_translation_result("你好，世界", &prepared(320, 180)).unwrap();
        assert_eq!(plain.translated_text, "你好，世界");
        assert!(plain.regions.is_empty());

        let content = r#"{
            "source": "Hello",
            "translation": "你好",
            "regions": [
                {"x": 10, "y": 20, "width": 150, "height": 30, "source": "Hello", "translation": "你好", "confidence": 0.9}
            ]
        }"#;
        let parsed = parse_translation_result(content, &prepared(300, 100)).unwrap();
        assert_eq!(parsed.source_text, "Hello");
        assert_eq!(parsed.translated_text, "你好");
        assert_eq!(parsed.regions.len(), 1);
        let region = &parsed.regions[0];
        assert!((region.x - 10.0 / 300.0).abs() < 1e-9);
        assert!((region.y - 20.0 / 100.0).abs() < 1e-9);
        assert_eq!(region.coordinate_source, "provider-bbox");
    }

    #[test]
    fn prepares_jpeg_and_hash_for_large_capture() {
        let width = 1800;
        let height = 1000;
        let rgba = vec![64_u8; (width * height * 4) as usize];
        let prepared = prepare_screen_rgba(rgba, width, height).unwrap();
        assert!(prepared.width <= MAX_DIMENSION);
        assert!(prepared.height <= MAX_DIMENSION);
        assert!(prepared.jpeg_bytes.starts_with(&[0xFF, 0xD8]));
        assert_eq!(prepared.sha256_hex.len(), 64);
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
    }

    #[test]
    fn action_mapping_matches_windows_virtual_keys() {
        assert_eq!(
            crate::runtime_overlay::virtual_keys_for_action("ctrl+Z"),
            vec![0x11, 0x5A]
        );
        assert_eq!(
            crate::runtime_overlay::virtual_keys_for_action("F12"),
            vec![0x7B]
        );
        assert!(crate::runtime_overlay::virtual_keys_for_action("unknown").is_empty());
    }
}
