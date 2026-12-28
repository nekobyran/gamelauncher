//! Flutter `ScreenTranslationSettings` model and URL policy.

use serde::{Deserialize, Serialize};
use url::Url;

pub const DEFAULT_SYSTEM_PROMPT: &str = "识别图片中的所有游戏文字并翻译。仅输出 JSON：{\"source\":\"全部原文\",\"translation\":\"全部译文\",\"regions\":[{\"x\":0.1,\"y\":0.7,\"width\":0.8,\"height\":0.2,\"source\":\"区域原文\",\"translation\":\"区域译文\",\"confidence\":0.95}]}。x/y/width/height 必须是相对整张图片的 0~1 坐标；按阅读顺序输出，忽略纯装饰、按钮图标和无意义 HUD，保留人物名、换行和语气，不要解释。";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScreenTranslationProfile {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub endpoint: String,
    pub ocr_mode: String,
    pub model: String,
    pub source_language: String,
    pub target_language: String,
    pub system_prompt: String,
    pub luna_ocr_id: String,
    pub luna_translator_id: String,
}

impl Default for ScreenTranslationProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            provider: "openai-compatible".into(),
            endpoint: String::new(),
            ocr_mode: "remote-provider".into(),
            model: String::new(),
            source_language: "auto".into(),
            target_language: "简体中文".into(),
            system_prompt: DEFAULT_SYSTEM_PROMPT.into(),
            luna_ocr_id: String::new(),
            luna_translator_id: String::new(),
        }
    }
}

impl ScreenTranslationProfile {
    pub fn normalized(mut self) -> Self {
        self.id = self.id.trim().to_owned();
        if self.id.is_empty() {
            self.id = format!(
                "profile-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |duration| duration.as_micros())
            );
        }
        if self.provider != "luna-http" {
            self.provider = "openai-compatible".into();
        }
        if self.ocr_mode != "on-device" {
            self.ocr_mode = "remote-provider".into();
        }
        if self.source_language.trim().is_empty() {
            self.source_language = "auto".into();
        }
        if self.target_language.trim().is_empty() {
            self.target_language = "简体中文".into();
        }
        if self.system_prompt.trim().is_empty() {
            self.system_prompt = DEFAULT_SYSTEM_PROMPT.into();
        }
        self
    }

    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            self.provider_label().into()
        } else {
            self.name.trim().into()
        }
    }

    pub fn provider_label(&self) -> &'static str {
        if self.provider == "luna-http" {
            "LunaTranslator 本地服务"
        } else {
            "OpenAI 兼容"
        }
    }

    pub fn ocr_mode_label(&self) -> &'static str {
        if self.ocr_mode == "on-device" {
            "本机离线 OCR"
        } else {
            "服务端 OCR / 视觉模型"
        }
    }

    pub fn endpoint_label(&self) -> String {
        let Ok(url) = Url::parse(self.endpoint.trim()) else {
            return "未填写地址".into();
        };
        let Some(host) = url.host_str() else {
            return "未填写地址".into();
        };
        match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ScreenTranslationSettings {
    pub profiles: Vec<ScreenTranslationProfile>,
    pub active_profile_id: Option<String>,
    pub auto_translate_enabled: bool,
    pub auto_translate_interval_seconds: i32,
    pub replace_text_regions_enabled: bool,
    pub overlay_opacity_percent: i32,
    pub max_overlay_regions: i32,
}

impl Default for ScreenTranslationSettings {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            active_profile_id: None,
            auto_translate_enabled: false,
            auto_translate_interval_seconds: 4,
            replace_text_regions_enabled: true,
            overlay_opacity_percent: 88,
            max_overlay_regions: 24,
        }
    }
}

impl ScreenTranslationSettings {
    pub fn normalize(&mut self) {
        for profile in &mut self.profiles {
            *profile = profile.clone().normalized();
        }
        if !self
            .active_profile_id
            .as_ref()
            .is_some_and(|id| self.profiles.iter().any(|profile| profile.id == *id))
        {
            self.active_profile_id = self.profiles.first().map(|profile| profile.id.clone());
        }
        self.auto_translate_interval_seconds = self.auto_translate_interval_seconds.clamp(1, 15);
        self.overlay_opacity_percent = self.overlay_opacity_percent.clamp(35, 100);
        self.max_overlay_regions = self.max_overlay_regions.clamp(1, 32);
    }

    pub fn active_profile(&self) -> Option<&ScreenTranslationProfile> {
        let id = self.active_profile_id.as_ref()?;
        self.profiles.iter().find(|profile| profile.id == *id)
    }

    pub fn interval_options(&self) -> Vec<i32> {
        let mut options = vec![1, 2, 3, 4, 5, 8, 10, 15];
        options.push(self.auto_translate_interval_seconds);
        options.sort_unstable();
        options.dedup();
        options
    }

    pub fn region_options(&self) -> Vec<i32> {
        let mut options = vec![4, 8, 12, 16, 24, 32];
        options.push(self.max_overlay_regions);
        options.sort_unstable();
        options.dedup();
        options
    }

    pub fn upsert_profile(&mut self, profile: ScreenTranslationProfile) {
        let profile = profile.normalized();
        if let Some(index) = self.profiles.iter().position(|item| item.id == profile.id) {
            self.profiles[index] = profile;
        } else {
            self.profiles.push(profile);
        }
        if self.active_profile_id.is_none() {
            self.active_profile_id = self.profiles.first().map(|profile| profile.id.clone());
        }
        self.normalize();
    }

    pub fn remove_profile(&mut self, id: &str) {
        self.profiles.retain(|profile| profile.id != id);
        if self.active_profile_id.as_deref() == Some(id) {
            self.active_profile_id = self.profiles.first().map(|profile| profile.id.clone());
        }
        self.normalize();
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    )
}

pub fn validate_base_url(raw: &str, allow_local_http: bool) -> Result<Url, &'static str> {
    let url = Url::parse(raw.trim()).map_err(|_| "请输入完整的 http:// 或 https:// 地址。")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("仅支持 HTTP 或 HTTPS 地址。");
    }
    let Some(host) = url.host_str() else {
        return Err("请输入完整的 http:// 或 https:// 地址。");
    };
    if !url.username().is_empty() || url.password().is_some() {
        return Err("地址中不能包含账号或密码。");
    }
    if url.scheme() == "http" && !(allow_local_http && is_loopback_host(host)) {
        return Err("公网 API 必须使用 HTTPS；本机 Luna 服务可使用 HTTP。");
    }
    let mut url = url;
    url.set_fragment(None);
    Ok(url)
}

pub fn openai_completions_uri(raw: &str) -> Result<Url, &'static str> {
    let mut url = validate_base_url(raw, false)?;
    let path = url.path().trim_end_matches('/').to_owned();
    let next = if path.ends_with("/chat/completions") {
        path
    } else if path.ends_with("/v1") {
        format!("{path}/chat/completions")
    } else {
        format!("{path}/v1/chat/completions")
    };
    url.set_path(&next);
    Ok(url)
}

pub fn luna_base_uri(raw: &str) -> Result<Url, &'static str> {
    let mut url = validate_base_url(raw, true)?;
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

pub fn validate_profile_endpoint(profile: &ScreenTranslationProfile) -> Result<(), &'static str> {
    if profile.name.trim().is_empty() {
        return Err("请输入名称");
    }
    if profile.endpoint.trim().is_empty() {
        return Err("请输入服务地址");
    }
    if profile.provider == "luna-http" {
        luna_base_uri(&profile.endpoint)?;
    } else {
        if profile.model.trim().is_empty() {
            return Err("请输入模型名称");
        }
        openai_completions_uri(&profile.endpoint)?;
    }
    Ok(())
}

struct ConnectionRequest {
    method: &'static str,
    url: String,
    authorization: Option<String>,
    body: Option<String>,
}

fn build_connection_request(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
) -> Result<ConnectionRequest, String> {
    validate_profile_endpoint(profile).map_err(str::to_owned)?;
    if profile.provider == "luna-http" {
        let mut url = luna_base_uri(&profile.endpoint).map_err(str::to_owned)?;
        let path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&format!("{path}/api/list"));
        return Ok(ConnectionRequest {
            method: "GET",
            url: url.into(),
            authorization: None,
            body: None,
        });
    }
    let key = api_key
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "尚未保存 API 密钥。".to_owned())?;
    let url = openai_completions_uri(&profile.endpoint).map_err(str::to_owned)?;
    let body = serde_json::json!({
        "model": profile.model.trim(),
        "max_tokens": 1,
        "messages": [{"role": "user", "content": "Reply OK."}],
    });
    Ok(ConnectionRequest {
        method: "POST",
        url: url.into(),
        authorization: Some(format!("Bearer {key}")),
        body: Some(body.to_string()),
    })
}

pub fn test_connection(
    profile: &ScreenTranslationProfile,
    api_key: Option<&str>,
) -> Result<String, String> {
    if profile.ocr_mode == "on-device" {
        crate::screen_translation::ensure_local_ocr(&profile.source_language)?;
    }
    let request = build_connection_request(profile, api_key)?;
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(10))
        .redirects(0)
        .build();
    let response = match (request.method, request.body.as_deref()) {
        ("POST", Some(body)) => {
            let mut call = agent
                .post(&request.url)
                .set("Content-Type", "application/json");
            if let Some(authorization) = request.authorization.as_deref() {
                call = call.set("Authorization", authorization);
            }
            call.send_string(body)
        }
        _ => {
            let mut call = agent.get(&request.url);
            if let Some(authorization) = request.authorization.as_deref() {
                call = call.set("Authorization", authorization);
            }
            call.call()
        }
    };
    match response {
        Ok(response) => {
            if response.status() != 200 {
                return Err(format!("翻译服务返回 HTTP {}", response.status()));
            }
            let _ = response.into_string();
            Ok(if profile.provider == "luna-http" {
                "连接成功：LunaTranslator /api/list 可用。".into()
            } else {
                "连接成功：OPENAI 兼容接口已接受请求。".into()
            })
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("翻译服务返回 HTTP {code}")),
        Err(error) => Err(format!("无法连接翻译服务：{error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_requests_match_flutter_endpoints_methods_and_payload() {
        let openai = ScreenTranslationProfile {
            id: "profile-one".into(),
            name: "OpenAI".into(),
            provider: "openai-compatible".into(),
            endpoint: "https://api.example.com/v1".into(),
            model: "vision-model".into(),
            ..ScreenTranslationProfile::default()
        }
        .normalized();
        let request = build_connection_request(&openai, Some("sk-test")).expect("request builds");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://api.example.com/v1/chat/completions");
        assert_eq!(request.authorization.as_deref(), Some("Bearer sk-test"));
        let body: serde_json::Value =
            serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["model"], "vision-model");
        assert_eq!(body["max_tokens"], 1);
        assert_eq!(body["messages"][0]["content"], "Reply OK.");
        assert!(build_connection_request(&openai, None).is_err());

        let luna = ScreenTranslationProfile {
            name: "Luna".into(),
            provider: "luna-http".into(),
            endpoint: "http://127.0.0.1:5000/base".into(),
            ..ScreenTranslationProfile::default()
        }
        .normalized();
        let request = build_connection_request(&luna, None).expect("luna request builds");
        assert_eq!(request.method, "GET");
        assert_eq!(request.url, "http://127.0.0.1:5000/base/api/list");
        assert!(request.authorization.is_none());
        assert!(request.body.is_none());
    }
}
