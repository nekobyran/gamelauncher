//! Structured JSON search APIs.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    encode_path_segment, encode_query_value, resolve_url, strip_html, title_matches, unique_items,
};
use crate::resource_search::sources::common::{
    ensure_ok, json_body, needs_config, needs_user_config, remote, send, shape, timed, SourceError,
    SourceOutcome,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    codes, SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;

pub const DAO_HE_GAL: SourceDescriptor = remote(
    "searchgal.dao-he-gal",
    "DaoHeGal.ts",
    "稻荷GAL",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://inarigal.com/",
);

pub const FUFU_ACG: SourceDescriptor = remote(
    "searchgal.fufu-acg",
    "FuFuACG.ts",
    "FuFuACG",
    "white",
    &["LoginPay"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.fufugal.com",
);

pub const GAL_TU_SHU_GUAN: SourceDescriptor = remote(
    "searchgal.gal-tushuguan",
    "GalTuShuGuan.ts",
    "GAL图书馆",
    "lime",
    &["NoReq", "SplDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://gallibrary.pw/",
);

pub const JI_MENG_ACG: SourceDescriptor = remote(
    "searchgal.ji-meng-acg",
    "JiMengACG.ts",
    "绮梦ACG",
    "lime",
    &["Rep", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Disabled,
    Some("绮梦ACG 已关闭，保留源文件但不再注册"),
    "https://game.acgs.one/",
);

/// KisuGal moved to LyCorisGal. The successor keeps the same
/// `kun-touchgal-next` search payload and answers directly from its own
/// `POST /api/search` endpoint.
pub const KISU_GAL: SourceDescriptor = remote(
    "searchgal.kisu-gal",
    "KisuGal.ts",
    "KisuGal",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.lycorisgal.com/",
);

pub const KUN_GALGAME: SourceDescriptor = remote(
    "searchgal.kun-galgame",
    "KunGalgame.ts",
    "鲲Galgame",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.kungal.com/",
);

pub const NYSOURE: SourceDescriptor = remote(
    "searchgal.nysoure",
    "Nysoure.ts",
    "Nysoure",
    "lime",
    &["NoReq", "magic", "SuDrive"],
    true,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://nysoure.com/",
);

pub const ZI_YUAN_SHE: SourceDescriptor = remote(
    "searchgal.zi-yuan-she",
    "ZiYuanShe.ts",
    "紫缘Gal",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.galzy.moe/",
);

pub const KUN_GALGAME_BUDING: SourceDescriptor = remote(
    "searchgal2.patch.kun-galgame-buding",
    "KunGalgameBuDing.ts",
    "鲲Galgame补丁",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.moyu.moe/",
);

pub const TOUCHGAL: SourceDescriptor = needs_user_config(remote(
    "searchgal.touchgal",
    "TouchGal.ts",
    "TouchGal",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceProtocol::TouchGalApi,
    SourceState::Enabled,
    None,
    "https://www.touchgal.ink/",
));

pub const CHARLOTTE: SourceDescriptor = needs_user_config(remote(
    "searchgal.charlotte",
    "Charlotte.ts",
    "Charlotte",
    "white",
    &["Login"],
    false,
    SourceProtocol::CharlotteApi,
    SourceState::Enabled,
    None,
    "",
));

pub const JIU_LI_ACG: SourceDescriptor = needs_user_config(remote(
    "searchgal.jiu-li-acg",
    "JiuLiACG.ts",
    "玖黎ACG",
    "white",
    &["Login", "NoSplDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://jiuliacg.com/",
));

pub const VIKA_ACG: SourceDescriptor = remote(
    "searchgal.vika-acg",
    "VikaACG.ts",
    "VikaACG",
    "gold",
    &["LoginPay", "magic", "MixDrive"],
    true,
    SourceProtocol::JsonApi,
    SourceState::Disabled,
    Some("官方接口增加了客户端签名与设备校验（返回 400 非法的客户端），无法服务端直接抓取，故停用"),
    "https://www.vikacg.com/",
);

pub const QING_JI_ACG: SourceDescriptor = remote(
    "searchgal.qing-ji-acg",
    "QingJiACG.ts",
    "青桔ACG",
    "lime",
    &["NoReq", "SplDrive"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://x.qingju.org/",
);

pub const ZI_LING_MIAOMIAOWU: SourceDescriptor = remote(
    "searchgal.zi-ling-miaomiaowu",
    "ZiLingDeMiaoMiaoWu.ts",
    "梓澪の妙妙屋",
    "lime",
    &["NoReq", "SuDrive", "DetailPage"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://gal.games/",
);

const CHARLOTTE_PUBLIC_FALLBACK: &str = "charlotte_public_fallback";

pub fn search_qing_ji_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(QING_JI_ACG, || {
        let mut items = Vec::new();
        let mut page = 1;
        loop {
            let response = send(context, HttpRequest::get(format!(
                "https://x.qingju.org/api/v1/articles?page={page}&page_size=50&keyword={}&search_title=true&search_alias=true",
                encode_query_value(query.trim())
            )).with_accept("application/json")
              .with_user_agent("GameLauncher/0.1")
              .with_header("Sec-Fetch-Mode", "cors"))?;
            ensure_ok(&response)?;
            let json = json_body(&response)?;
            let articles = json
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| shape("青桔搜索响应缺少 data 数组"))?;
            for article in articles {
                let Some(id) = article.get("id").and_then(Value::as_i64) else {
                    continue;
                };
                let Some(title) = article.get("title").and_then(Value::as_str) else {
                    continue;
                };
                if title_matches(title, query) {
                    // Search cards always point at the public work page. Share
                    // URLs exposed by the resource API stay behind that page.
                    items.push(SearchItem::new(
                        title,
                        format!("{}zh-CN/articles/view?id={id}", QING_JI_ACG.home),
                    ));
                }
            }
            if articles.is_empty() || page >= number_at(&json, "/meta/total_pages").unwrap_or(1) {
                break;
            }
            page += 1;
        }
        Ok(crate::resource_search::html::unique_items(items))
    })
}

pub fn search_zi_ling_miaomiaowu(
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(ZI_LING_MIAOMIAOWU, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                // The public search API accepts limits from 1 through 15.
                "https://api.gal.games/v1/search?q={}&limit=15",
                encode_query_value(query.trim())
            ))
            .with_accept("application/vnd.api+json"),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let meta = json
            .get("meta")
            .ok_or_else(|| shape("梓澪搜索响应缺少 meta"))?;
        let games = meta
            .pointer("/games/items")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("梓澪搜索响应缺少 meta.games.items"))?;
        let files = meta
            .pointer("/files/items")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("梓澪搜索响应缺少 meta.files.items"))?;

        let mut items = Vec::new();
        for game in games {
            let Some(id) = game
                .get("id")
                .and_then(Value::as_i64)
                .filter(|id| *id > 0)
            else {
                continue;
            };
            let title = ["chineseName", "originalTitle"]
                .into_iter()
                .filter_map(|key| game.get(key).and_then(Value::as_str))
                .map(str::trim)
                .find(|title| !title.is_empty() && title_matches(*title, query));
            let Some(title) = title else {
                continue;
            };
            items.push(SearchItem::with_tags(
                title,
                format!("https://gal.games/games/{id}"),
                vec!["DetailPage".to_string()],
            ));
        }

        for file in files {
            let Some(name) = file
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let Some(path) = file
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
            else {
                continue;
            };
            if !title_matches(name, query) {
                continue;
            }
            items.push(
                SearchItem::with_tags(
                    name,
                    format!(
                        "https://gal.games/files?path={}",
                        encode_query_value(path)
                    ),
                    vec!["DetailPage".to_string()],
                )
                .with_directory(
                    file.get("kind")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| kind == "dir"),
                ),
            );
        }
        Ok(unique_items(items))
    })
}

fn string_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str)
}

fn number_at(value: &Value, pointer: &str) -> Option<i64> {
    value.pointer(pointer).and_then(Value::as_i64)
}

pub fn search_dao_he_gal(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(DAO_HE_GAL, || {
        let payload = serde_json::json!({
            "keywords": query.trim(),
            "page": 1,
            "pageSize": 24,
            "nsfw": "1",
        });
        let response = send(
            context,
            HttpRequest::post_json("https://inarigal.com/api/search", payload.to_string()),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        if json.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(shape("源站接口 返回 success: false"));
        }
        let list = json
            .pointer("/data/list")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 data.list"))?;
        let mut items = Vec::new();
        for entry in list {
            let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let name = entry
                .get("title_cn")
                .and_then(Value::as_str)
                .or_else(|| entry.get("title_jp").and_then(Value::as_str))
                .unwrap_or_default()
                .trim();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://inarigal.com/detail/{id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_fufu_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(FUFU_ACG, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://www.fufugal.com/so?query={}",
                encode_query_value(query.trim())
            ))
            .with_accept("application/json, text/plain, */*"),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
        let obj = json.get("obj").and_then(Value::as_array);
        let Some(obj) = obj.filter(|_| code == 0) else {
            let message = json
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("缺少 obj");
            return Err(shape(format!("源站接口 返回异常 {code}：{message}")));
        };
        // The site answers unmatched queries with random recommendations.
        let needle = query.trim().to_lowercase();
        let mut items = Vec::new();
        for entry in obj {
            let game_name = entry
                .get("game_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some(game_id) = entry.get("game_id").and_then(Value::as_i64) else {
                continue;
            };
            if !game_name.to_lowercase().contains(&needle) {
                continue;
            }
            items.push(SearchItem::new(
                game_name.trim(),
                format!("https://www.fufugal.com/detail?id={game_id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_gal_tu_shu_guan(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(GAL_TU_SHU_GUAN, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://gallibrary.pw/galgame/game/manyGame?page=1&type=1&count=1000&keyWord={}",
                encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if code != 200 {
            return Err(shape(format!("源站接口 返回异常 code {code}")));
        }
        let data = json
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 data"))?;
        let mut items = Vec::new();
        for entry in data {
            let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                continue;
            };
            // Entry 1 of listGameText is the Chinese title used upstream.
            let raw = entry
                .pointer("/listGameText/1/data")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let name = strip_html(raw).trim().to_string();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://gallibrary.pw/game.html?id={id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_ji_meng_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(JI_MENG_ACG, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://game.acgs.one/api/posts?filterType=search&filterSlug={}&page=1&pageSize=999999",
                encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let status = json
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if status != "success" {
            return Err(shape(format!("源站接口 返回 status: {status}")));
        }
        let data_set = json
            .pointer("/data/dataSet")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 data.dataSet"))?;
        let mut items = Vec::new();
        for entry in data_set {
            let name = entry
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            let permalink = entry
                .get("permalink")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.is_empty() || permalink.is_empty() {
                continue;
            }
            items.push(SearchItem::new(name, permalink));
        }
        Ok(items)
    })
}

pub fn search_kisu_gal(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(KISU_GAL, || {
        // Same kun-touchgal-next system as TouchGal, so the payload matches.
        let query_string = serde_json::json!([{ "type": "keyword", "name": query }]).to_string();
        let payload = serde_json::json!({
            "queryString": query_string,
            "limit": 12,
            "searchOption": {
                "searchInIntroduction": false,
                "searchInAlias": true,
                "searchInTag": false,
            },
            "page": 1,
            "selectedType": "all",
            "selectedLanguage": "all",
            "selectedPlatform": "all",
            "sortField": "resource_update_time",
            "sortOrder": "desc",
            "selectedYears": ["all"],
            "selectedMonths": ["all"],
        });
        let response = send(
            context,
            HttpRequest::post_json(format!("{}api/search", KISU_GAL.home), payload.to_string()),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let list = json
            .get("galgames")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 galgames"))?;
        let mut items = Vec::new();
        for entry in list {
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            let unique_id = entry
                .get("unique_id")
                .and_then(Value::as_str)
                .or_else(|| entry.get("uniqueId").and_then(Value::as_str))
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("{}{unique_id}", KISU_GAL.home),
            ));
        }
        Ok(items)
    })
}

pub fn search_kun_galgame(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(KUN_GALGAME, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://www.kungal.com/api/v1/search/works?q={}&page=1&limit=12&include_nsfw=true",
                encode_query_value(query.trim())
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let list = json.get("items").and_then(Value::as_array).ok_or_else(|| {
            let detail = json
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("缺少 items");
            shape(format!("源站接口 返回异常：{detail}"))
        })?;
        let mut items = Vec::new();
        for entry in list {
            let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
            let display = entry
                .get("display_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let localized = string_at(entry, "/localized/zh-Hans/value").unwrap_or(display);
            let name = localized.trim();
            if name.is_empty() || id.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://www.kungal.com/galgame/{}", encode_path_segment(id)),
            ));
        }
        Ok(items)
    })
}

pub fn search_nysoure(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(NYSOURE, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://nysoure.com/api/resource/search?keyword={}&page=1",
                encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        if json.get("success").and_then(Value::as_bool) != Some(true) {
            return Err(shape("源站接口 返回 success: false"));
        }
        let list = json
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 data"))?;
        let mut items = Vec::new();
        for entry in list {
            let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let name = entry
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://nysoure.com/resources/{id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_zi_yuan_she(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(ZI_YUAN_SHE, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://www.galzy.moe/api/search?q={}",
                encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let hits = json
            .get("hits")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 hits"))?;
        let mut items = Vec::new();
        for entry in hits {
            let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let mut name = String::new();
            let mut first_title = String::new();
            let preferred = entry
                .get("titles_obj")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_else(|| {
                    entry
                        .get("titles")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                });
            for value in preferred {
                let (title, lang) = match &value {
                    Value::String(text) => (text.clone(), String::new()),
                    Value::Object(_) => (
                        value
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        value
                            .get("lang")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    _ => continue,
                };
                if first_title.is_empty() {
                    first_title = title.clone();
                }
                if lang == "zh-Hans" || lang == "zh-Hant" {
                    name = title;
                    break;
                }
            }
            if name.is_empty() {
                name = first_title;
            }
            if name.trim().is_empty() {
                name = "未知".to_string();
            }
            items.push(SearchItem::new(
                name.trim(),
                format!("https://www.galzy.moe/{id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_kun_galgame_buding(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(KUN_GALGAME_BUDING, || {
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://www.moyu.moe/api/v1/search?keywords={}&type=galgame&limit=24&page=1&content_limit=all",
                encode_query_value(query.trim())
            )),
        )?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if code != 0 {
            let message = json
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            return Err(shape(format!("源站接口 返回错误码 {code}: {message}")));
        }
        let list = json
            .pointer("/data/items")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 items"))?;
        let mut items = Vec::new();
        for entry in list {
            let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let name = ["/name/zh-cn", "/name/display_name", "/name/ja-jp"]
                .iter()
                .find_map(|pointer| string_at(entry, pointer))
                .or_else(|| entry.get("name_zh_cn").and_then(Value::as_str))
                .or_else(|| entry.get("name_ja_jp").and_then(Value::as_str))
                .or_else(|| entry.get("name_en_us").and_then(Value::as_str))
                .or_else(|| entry.get("name_zh_tw").and_then(Value::as_str))
                .unwrap_or_default()
                .trim();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://www.moyu.moe/galgame/{id}"),
            ));
        }
        Ok(items)
    })
}

pub fn search_touchgal(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(TOUCHGAL, || {
        let Some(token) = context.config.touchgal_api_token.as_deref() else {
            return Err(needs_config(
                "TouchGal 需要 developer.touchgal.com 申请的 TOUCHGAL_API_TOKEN",
            ));
        };
        let keyword = query.trim();
        let length = keyword.chars().count();
        if !(3..=100).contains(&length) {
            return Ok(Vec::new());
        }
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://developer.touchgal.com/api/v1/games/search?keyword={}&page=1&limit=12&allowNsfw=true",
                encode_query_value(keyword)
            ))
            .with_accept("application/json")
            .with_bearer(token),
        )?;
        let json: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        if !response.is_ok() || json.get("success").and_then(Value::as_bool) != Some(true) {
            let code = string_at(&json, "/error/code")
                .map(str::to_string)
                .unwrap_or_else(|| response.status.to_string());
            let message = string_at(&json, "/error/message")
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {}", response.status));
            return Err(SourceError::new(
                codes::BAD_STATUS,
                format!("源站接口 响应异常 {code}：{message}"),
            ));
        }
        let list = json
            .pointer("/data/items")
            .and_then(Value::as_array)
            .ok_or_else(|| shape("源站接口 返回异常：缺少 items"))?;
        let mut items = Vec::new();
        for entry in list {
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            let unique_id = entry
                .get("uniqueId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            items.push(SearchItem::new(
                name,
                format!("https://www.touchgal.ink/{unique_id}"),
            ));
        }
        Ok(items)
    })
}

fn integration_site_root(value: &str) -> Option<String> {
    let value = value.trim();
    let (scheme, rest) = value.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let suffix = &rest[authority_end..];
    let host = authority.split(':').next().unwrap_or_default();
    if authority.is_empty()
        || host.is_empty()
        || !(suffix.is_empty() || suffix == "/")
        || authority.contains('@')
        || authority.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some(format!("https://{authority}/"))
}

fn search_charlotte_integration(
    keyword: &str,
    context: &SearchContext<'_>,
    site: &str,
    api_key: &str,
) -> SourceOutcome<Vec<SearchItem>> {
    let response = send(
        context,
        HttpRequest::get(format!(
            "{site}api/integration/search?q={}&limit=12",
            encode_query_value(keyword)
        ))
        .with_accept("application/json")
        .with_header("X-API-Key", api_key),
    )?;

    match response.status {
        401 | 403 | 404 => {
            return Err(SourceError::new(
                CHARLOTTE_PUBLIC_FALLBACK,
                format!(
                    "Charlotte 源站接口不可用（HTTP {}），改用公开搜索",
                    response.status
                ),
            ))
        }
        429 => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                "Charlotte 源站接口：请求过于频繁（HTTP 429），请稍后重试",
            ))
        }
        300..=399 => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                "Charlotte 源站接口：接口发生重定向，请将 CHARLOTTE_BASE_URL 设置为最终站点地址",
            ))
        }
        status if !(200..300).contains(&status) => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                format!("Charlotte 源站接口：响应异常 HTTP {status}"),
            ))
        }
        _ => {}
    }

    let json = json_body(&response).map_err(|_| {
        shape("Charlotte 源站接口：响应不是有效 JSON，请检查接口地址及人机质询规则")
    })?;
    let list = json
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| shape("Charlotte 源站接口：响应格式错误：缺少 items 数组"))?;
    if list.len() > 12 {
        return Err(shape("Charlotte 源站接口：响应格式错误：结果数量超过限制"));
    }

    let mut items = Vec::new();
    let mut seen = Vec::new();
    for entry in list {
        let Some(id) = entry.get("id").and_then(Value::as_i64).filter(|id| *id > 0) else {
            return Err(shape(
                "Charlotte 源站接口：响应格式错误：游戏条目不符合接口约定",
            ));
        };
        let title = entry
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if title.is_empty()
            || path != format!("/games/{id}")
            || entry.get("isNsfw").and_then(Value::as_bool).is_none()
        {
            return Err(shape(
                "Charlotte 源站接口：响应格式错误：游戏条目不符合接口约定",
            ));
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        items.push(SearchItem::new(title, resolve_url(site, path)));
    }
    Ok(items)
}

fn search_charlotte_public(
    keyword: &str,
    context: &SearchContext<'_>,
) -> SourceOutcome<Vec<SearchItem>> {
    let response = send(
        context,
        HttpRequest::get(format!(
            "https://www.sharotto.com/api/search?q={}&type=games&limit=12",
            encode_query_value(keyword)
        ))
        .with_accept("application/json"),
    )?;
    ensure_ok(&response)?;
    let json = json_body(&response)?;
    let list = json
        .pointer("/games/items")
        .and_then(Value::as_array)
        .ok_or_else(|| shape("Charlotte 公开搜索响应缺少 games.items"))?;

    let mut items = Vec::new();
    for entry in list {
        let Some(id) = entry.get("id").and_then(Value::as_i64).filter(|id| *id > 0) else {
            continue;
        };
        let Some(title) = entry
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|title| !title.is_empty())
        else {
            continue;
        };
        let mut tags = vec!["DetailPage".to_string(), "Login".to_string()];
        if entry.get("isNsfw").and_then(Value::as_bool) == Some(true) {
            tags.push("NSFW".to_string());
        }
        items.push(SearchItem::with_tags(
            title,
            format!("https://www.sharotto.com/games/{id}"),
            tags,
        ));
    }
    Ok(unique_items(items))
}

pub fn search_charlotte(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(CHARLOTTE, || {
        let keyword = query.trim();
        if keyword.is_empty() || keyword.chars().count() > 100 {
            return Ok(Vec::new());
        }

        let (Some(base_url), Some(api_key)) = (
            context.config.charlotte_base_url.as_deref(),
            context.config.charlotte_api_key.as_deref(),
        ) else {
            return search_charlotte_public(keyword, context);
        };

        let Some(site) = integration_site_root(base_url) else {
            return Err(needs_config("CHARLOTTE_BASE_URL 必须为 HTTPS 站点根地址"));
        };

        match search_charlotte_integration(keyword, context, &site, api_key) {
            Ok(items) => Ok(items),
            Err(error) if error.code == CHARLOTTE_PUBLIC_FALLBACK => {
                search_charlotte_public(keyword, context)
            }
            Err(error) => Err(error),
        }
    })
}

fn search_jiu_li_integration(
    keyword: &str,
    context: &SearchContext<'_>,
    site: &str,
    api_key: &str,
) -> SourceOutcome<Vec<SearchItem>> {
    const RESULT_LIMIT: usize = 50;

    let response = send(
        context,
        HttpRequest::get(format!(
            "{site}api/integration/search?q={}&limit={RESULT_LIMIT}",
            encode_query_value(keyword)
        ))
        .with_accept("application/json")
        .with_header("X-API-Key", api_key),
    )?;

    match response.status {
        401 | 403 => {
            return Err(needs_config(format!(
                "玖黎ACG 接口认证失败（HTTP {}），请检查 JIULIACG_API_KEY",
                response.status
            )))
        }
        429 => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                "玖黎ACG 接口：请求过于频繁（HTTP 429），请稍后重试",
            ))
        }
        300..=399 => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                "玖黎ACG 接口发生重定向，请将站点地址设置为最终地址",
            ))
        }
        status if !(200..300).contains(&status) => {
            return Err(SourceError::new(
                codes::BAD_STATUS,
                format!("玖黎ACG 接口响应异常 HTTP {status}"),
            ))
        }
        _ => {}
    }

    let json = json_body(&response)
        .map_err(|_| shape("玖黎ACG 接口响应不是有效 JSON，请检查站点地址和访问规则"))?;
    let list = json
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| shape("玖黎ACG 接口响应格式错误：缺少 items 数组"))?;

    let mut items = Vec::new();
    let mut seen = Vec::new();
    for entry in list {
        let Some(id) = entry.get("id").and_then(Value::as_i64).filter(|id| *id > 0) else {
            return Err(shape(
                "玖黎ACG 接口响应格式错误：游戏条目不符合接口约定",
            ));
        };
        let title = entry
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if title.is_empty()
            || path != format!("/games/{id}")
            || entry.get("isNsfw").and_then(Value::as_bool).is_none()
        {
            return Err(shape(
                "玖黎ACG 接口响应格式错误：游戏条目不符合接口约定",
            ));
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        items.push(SearchItem::new(title, resolve_url(site, path)));
        if items.len() == RESULT_LIMIT {
            break;
        }
    }
    Ok(items)
}

pub fn search_jiu_li_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(JIU_LI_ACG, || {
        let keyword = query.trim();
        if keyword.is_empty() || keyword.chars().count() > 100 || keyword.contains('\0') {
            return Ok(Vec::new());
        }

        let base_url = context
            .config
            .jiuliacg_base_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let api_key = context
            .config
            .jiuliacg_api_key
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        let (Some(base_url), Some(api_key)) = (base_url, api_key) else {
            return Err(needs_config(
                "玖黎ACG 需要配置站点地址与 JIULIACG_API_KEY",
            ));
        };

        let Some(site) = integration_site_root(base_url) else {
            return Err(needs_config(
                "玖黎ACG 站点地址必须为 HTTPS 站点根地址",
            ));
        };
        search_jiu_li_integration(keyword, context, &site, api_key)
    })
}

pub fn search_vika_acg(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    timed(VIKA_ACG, || {
        let mut items = Vec::new();
        let mut page = 1;
        loop {
            let response = send(
                context,
                HttpRequest::post_json(
                    "https://www.vikacg.com/api/vikacg/v1/searchPosts",
                    serde_json::json!({"search": query.trim(), "paged": page, "page_count": 100})
                        .to_string(),
                )
                .with_header("x-client-name", "VikACG Moonlight")
                .with_header("architecture", "AixPot")
                .with_header("Sec-Fetch-Mode", "cors"),
            )?;
            if !response.is_ok() {
                let detail = serde_json::from_str::<Value>(&response.body).ok();
                let message = detail
                    .as_ref()
                    .and_then(|json| string_at(json, "/message"))
                    .unwrap_or("搜索请求被拒绝");
                return Err(SourceError::new(
                    codes::BAD_STATUS,
                    format!("VikACG HTTP {}：{message}", response.status),
                ));
            }
            ensure_ok(&response)?;
            let json = json_body(&response)?;
            if json.get("status").and_then(Value::as_str) != Some("success") {
                return Err(shape(
                    string_at(&json, "/message").unwrap_or("VikACG 搜索失败"),
                ));
            }
            let list = json
                .pointer("/data/list")
                .and_then(Value::as_array)
                .ok_or_else(|| shape("VikACG 搜索响应缺少 data.list"))?;
            for entry in list {
                let Some(id) = entry.get("id").and_then(Value::as_i64) else {
                    continue;
                };
                let title = entry
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if title.is_empty() {
                    continue;
                }
                items.push(SearchItem::new(
                    title,
                    format!("https://www.vikacg.com/p/{id}"),
                ));
            }
            if list.is_empty() || page >= number_at(&json, "/data/pages").unwrap_or(1) {
                break;
            }
            page += 1;
        }
        // The public API searches full post bodies too. Keep game-title hits
        // from every returned page so a common footer mentioning the game does
        // not fill the cards with unrelated recent posts.
        Ok(crate::resource_search::html::unique_items(
            items
                .into_iter()
                .filter(|item| crate::resource_search::html::title_matches(&item.name, query))
                .collect(),
        ))
    })
}

#[cfg(test)]
mod current_site_tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpMethod, HttpResponse};

    fn json_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.into(),
        }
    }

    fn json_api_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/vnd.api+json".into(),
            body: body.into(),
        }
    }

    #[test]
    fn vika_uses_public_search_endpoint_and_client_headers() {
        let transport = CannedTransport::new().with_response(
            "https://www.vikacg.com/api/vikacg/v1/searchPosts",
            json_response(r#"{"status":"success","data":{"list":[{"id":637580,"title":"Summer Pockets"},{"id":392,"title":"CLANNAD"}],"count":2,"pages":1}}"#),
        );
        let config = SearchConfig::default();
        let result = search_vika_acg("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new("CLANNAD", "https://www.vikacg.com/p/392")]
        );
        let requests = transport.requests.lock().unwrap();
        let request = &requests[0];
        assert!(request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("X-Client-Name")));
        assert!(request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("Architecture")));
        assert!(request
            .headers
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("Sec-Fetch-Mode") && value == "cors"));
        assert_eq!(
            serde_json::from_str::<Value>(request.json_body.as_ref().unwrap()).unwrap()["search"],
            "CLANNAD"
        );
    }

    #[test]
    fn qingju_reads_migrated_public_article_search() {
        let transport = CannedTransport::new().with_response(
            "https://x.qingju.org/api/v1/articles?page=1&page_size=50&keyword=CLANNAD&search_title=true&search_alias=true",
            json_response(r#"{"data":[{"id":13,"title":"CLANNAD","redirect_url":"https://external.invalid/share"},{"id":99,"title":"Summer Pockets","redirect_url":""}],"meta":{"total":2,"total_pages":1}}"#),
        );
        let config = SearchConfig::default();
        let result = search_qing_ji_acg("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(QING_JI_ACG.id, "searchgal.qing-ji-acg");
        assert_eq!(QING_JI_ACG.state, SourceState::Enabled);
        assert_eq!(QING_JI_ACG.tags, ["NoReq", "SplDrive"].as_slice());
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "CLANNAD",
                "https://x.qingju.org/zh-CN/articles/view?id=13"
            )]
        );
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].url,
            "https://x.qingju.org/api/v1/articles?page=1&page_size=50&keyword=CLANNAD&search_title=true&search_alias=true"
        );
    }

    #[test]
    fn qingju_zero_title_matches_returns_empty() {
        let transport = CannedTransport::new().with_response(
            "https://x.qingju.org/api/v1/articles?page=1&page_size=50&keyword=CLANNAD&search_title=true&search_alias=true",
            json_response(r#"{"data":[{"id":99,"title":"Summer Pockets","redirect_url":""}],"meta":{"total":1,"total_pages":1}}"#),
        );
        let config = SearchConfig::default();
        let result = search_qing_ji_acg("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.source_id, "searchgal.qing-ji-acg");
        assert_eq!(result.outcome, crate::resource_search::types::SourceOutcome::Empty);
        assert!(result.items.is_empty());
    }

    #[test]
    fn ziling_reads_public_games_and_file_pages_with_title_filtering() {
        let endpoint = "https://api.gal.games/v1/search?q=CLANNAD&limit=15";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_api_response(
                r#"{"meta":{
                    "games":{"items":[
                        {"id":11139,"chineseName":"CLANNAD | 克兰纳德","originalTitle":"CLANNAD"},
                        {"id":16158,"chineseName":"恋爱花店","originalTitle":"The Flower Shop"}
                    ]},
                    "files":{"items":[
                        {"kind":"file","name":"CLANNAD HD Edition.zip","path":"/Games/CLANNAD HD Edition.zip"},
                        {"kind":"dir","name":"CLANNAD","path":"/Games/CLANNAD"},
                        {"kind":"file","name":"Summer Pockets.zip","path":"/Games/Summer Pockets.zip"}
                    ]}
                }}"#,
            ),
        );
        let config = SearchConfig::default();
        let result =
            search_zi_ling_miaomiaowu("CLANNAD", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.source_id, "searchgal.zi-ling-miaomiaowu");
        assert_eq!(ZI_LING_MIAOMIAOWU.state, SourceState::Enabled);
        assert_eq!(
            ZI_LING_MIAOMIAOWU.tags,
            ["NoReq", "SuDrive", "DetailPage"].as_slice()
        );
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://gal.games/games/11139",
                "https://gal.games/files?path=%2FGames%2FCLANNAD+HD+Edition.zip",
                "https://gal.games/files?path=%2FGames%2FCLANNAD",
            ]
        );
        assert_eq!(result.items[0].is_directory, None);
        assert_eq!(result.items[1].is_directory, Some(false));
        assert_eq!(result.items[2].is_directory, Some(true));
        assert!(result
            .items
            .iter()
            .all(|item| item.tags.len() == 1 && item.tags[0] == "DetailPage"));

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, endpoint);
        assert_eq!(requests[0].accept, Some("application/vnd.api+json"));
    }

    #[test]
    fn ziling_zero_title_matches_returns_empty() {
        let endpoint = "https://api.gal.games/v1/search?q=CLANNAD&limit=15";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_api_response(
                r#"{"meta":{
                    "games":{"items":[
                        {"id":16158,"chineseName":"恋爱花店","originalTitle":"The Flower Shop"}
                    ]},
                    "files":{"items":[
                        {"kind":"file","name":"Summer Pockets.zip","path":"/Games/Summer Pockets.zip"}
                    ]}
                }}"#,
            ),
        );
        let config = SearchConfig::default();
        let result =
            search_zi_ling_miaomiaowu("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(result.outcome, crate::resource_search::types::SourceOutcome::Empty);
        assert!(result.items.is_empty());
    }

    #[test]
    fn kisu_uses_migrated_lycoris_source_endpoint() {
        assert_eq!(KISU_GAL.home, "https://www.lycorisgal.com/");
        assert_eq!(KISU_GAL.state, SourceState::Enabled);
        let transport = CannedTransport::new().with_response(
            "https://www.lycorisgal.com/api/search",
            json_response(r#"{"galgames":[{"name":"CLANNAD","unique_id":"532bec1e"}]}"#),
        );
        let config = SearchConfig::default();
        let result = search_kisu_gal("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "CLANNAD",
                "https://www.lycorisgal.com/532bec1e"
            )]
        );
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, HttpMethod::Post);
        assert_eq!(requests[0].url, "https://www.lycorisgal.com/api/search");
    }

    #[test]
    fn charlotte_accepts_https_origin_with_and_without_trailing_slash() {
        for base_url in ["https://example.test", "https://example.test/"] {
            let endpoint = "https://example.test/api/integration/search?q=CLANNAD&limit=12";
            let transport = CannedTransport::new().with_response(
                endpoint,
                json_response(
                    r#"{"items":[{"id":1,"title":"CLANNAD","path":"/games/1","isNsfw":false}]}"#,
                ),
            );
            let config = SearchConfig::default().with_charlotte(base_url, "charlotte-test-key");

            let result = search_charlotte("CLANNAD", &SearchContext::new(&transport, &config));

            assert!(result.error.is_none(), "{base_url}: {:?}", result.error);
            assert_eq!(
                result.items,
                vec![SearchItem::new("CLANNAD", "https://example.test/games/1")]
            );
            let requests = transport.requests.lock().unwrap();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert_eq!(request.method, HttpMethod::Get);
            assert_eq!(request.url, endpoint);
            assert_eq!(request.accept, Some("application/json"));
            assert!(request.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("X-API-Key") && value == "charlotte-test-key"
            }));
        }
    }

    #[test]
    fn charlotte_public_search_works_without_config() {
        let endpoint = "https://www.sharotto.com/api/search?q=CLANNAD&type=games&limit=12";
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(
                r#"{"games":{"items":[
                    {"id":5,"title":"CLANNAD","isNsfw":false},
                    {"id":37,"title":"CLANNAD - 被光守望着的坡道","isNsfw":false}
                ],"total":2,"totalPages":1,"page":1},"hasResultsInAllModes":true}"#,
            ),
        );
        let config = SearchConfig::default();
        let result = search_charlotte("CLANNAD", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].url, "https://www.sharotto.com/games/5");
        assert!(result.items[0].tags.contains(&"DetailPage".to_string()));
        assert!(result.items[0].tags.contains(&"Login".to_string()));
    }

    #[test]
    fn charlotte_falls_back_to_public_search_when_integration_is_rejected() {
        let integration = "https://example.test/api/integration/search?q=CLANNAD&limit=12";
        let public = "https://www.sharotto.com/api/search?q=CLANNAD&type=games&limit=12";
        let transport = CannedTransport::new()
            .with_response(
                integration,
                HttpResponse {
                    status: 401,
                    final_url: integration.into(),
                    content_type: "application/json".into(),
                    body: r#"{"error":"missing credential"}"#.into(),
                },
            )
            .with_response(
                public,
                json_response(
                    r#"{"games":{"items":[{"id":5,"title":"CLANNAD","isNsfw":false}],"total":1,"totalPages":1,"page":1}}"#,
                ),
            );
        let config = SearchConfig::default().with_charlotte("https://example.test", "test-key");
        let result = search_charlotte("CLANNAD", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(
            result.items,
            vec![SearchItem::with_tags(
                "CLANNAD",
                "https://www.sharotto.com/games/5",
                vec!["DetailPage".into(), "Login".into()]
            )]
        );
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url, integration);
        assert_eq!(requests[1].url, public);
    }

    #[test]
    fn charlotte_rejects_non_origin_https_urls_without_sending_request() {
        for base_url in [
            "http://example.test",
            "https://example.test/api",
            "https://example.test/path/",
            "https://example.test?query=1",
            "https://example.test#fragment",
            "https://user@example.test",
        ] {
            let transport = CannedTransport::new();
            let config = SearchConfig::default().with_charlotte(base_url, "charlotte-test-key");

            let result = search_charlotte("CLANNAD", &SearchContext::new(&transport, &config));

            assert_eq!(result.error_code, Some(codes::NEEDS_CONFIG), "{base_url}");
            assert!(result
                .error
                .as_deref()
                .is_some_and(|error| error.contains("HTTPS 站点根地址")));
            assert!(
                transport.requests.lock().unwrap().is_empty(),
                "{base_url} sent a request"
            );
        }
    }

    #[test]
    fn jiuli_without_config_returns_needs_config_without_an_anonymous_request() {
        assert_eq!(JIU_LI_ACG.id, "searchgal.jiu-li-acg");
        assert!(JIU_LI_ACG.requires_config);
        for config in [
            SearchConfig::default(),
            SearchConfig::default().with_jiuliacg(" ", " "),
        ] {
            let transport = CannedTransport::new();
            let result = search_jiu_li_acg("CLANNAD", &SearchContext::new(&transport, &config));

            assert_eq!(result.outcome, crate::resource_search::types::SourceOutcome::Error);
            assert_eq!(result.error_code, Some(codes::NEEDS_CONFIG));
            assert!(result
                .error
                .as_deref()
                .is_some_and(|error| error.contains("需要配置")));
            assert!(transport.requests.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn jiuli_maps_the_protected_integration_search_contract() {
        let endpoint = "https://example.test/api/integration/search?q=CLANNAD&limit=50";
        let mut entries: Vec<Value> = (1..=51)
            .map(|id| {
                serde_json::json!({
                    "id": id,
                    "title": format!("游戏 {id}"),
                    "path": format!("/games/{id}"),
                    "isNsfw": false,
                })
            })
            .collect();
        let first = entries[0].clone();
        entries.insert(0, first);
        let transport = CannedTransport::new().with_response(
            endpoint,
            json_response(&serde_json::json!({ "items": entries }).to_string()),
        );
        let config = SearchConfig::default().with_jiuliacg("https://example.test/", "fixture-key");

        let result = search_jiu_li_acg("  CLANNAD  ", &SearchContext::new(&transport, &config));

        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.items.len(), 50);
        assert_eq!(result.items[0].name, "游戏 1");
        assert_eq!(result.items[0].url, "https://example.test/games/1");
        assert_eq!(result.items[49].name, "游戏 50");

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, endpoint);
        assert_eq!(requests[0].accept, Some("application/json"));
        assert!(requests[0].headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("X-API-Key") && value == "fixture-key"
        }));
    }

    #[test]
    fn jiuli_http_401_and_403_use_the_configuration_authorization_error() {
        for status in [401, 403] {
            let endpoint = "https://example.test/api/integration/search?q=CLANNAD&limit=50";
            let transport = CannedTransport::new().with_response(
                endpoint,
                HttpResponse {
                    status,
                    final_url: endpoint.into(),
                    content_type: "application/json".into(),
                    body: r#"{"message":"API key is invalid"}"#.into(),
                },
            );
            let config =
                SearchConfig::default().with_jiuliacg("https://example.test", "fixture-key");

            let result =
                search_jiu_li_acg("CLANNAD", &SearchContext::new(&transport, &config));

            assert_eq!(result.error_code, Some(codes::NEEDS_CONFIG));
            assert!(result
                .error
                .as_deref()
                .is_some_and(|error| error.contains(&format!("HTTP {status}"))));
            assert!(!result
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("fixture-key"));
        }
    }
}
