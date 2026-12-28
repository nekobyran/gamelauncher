//! Public NextMoe catalogue and walkthrough adapter.
use super::types::{
    codes, CatalogError, CatalogLink, CatalogPage, CatalogProvider, CatalogRecord, CatalogResult,
};
use crate::resource_search::html::is_http_url;
use crate::resource_search::transport::{HttpRequest, HttpTransport};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const API: &str = "https://api.nextmoe.dev/v2/catalog";

fn encode(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
fn valid_id(id: &str) -> CatalogResult<&str> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CatalogError::new(
            codes::INVALID_ARGUMENT,
            "NextMoe id 必须为数字",
        ));
    }
    Ok(id)
}
fn get(path: &str, transport: &dyn HttpTransport) -> CatalogResult<Value> {
    let response = transport
        .send(&HttpRequest::get(format!("{API}{path}")).with_accept("application/json"))
        .map_err(|e| CatalogError::new(e.code.as_code(), e.message))?;
    if !response.is_ok() {
        let code = if response.status == 404 {
            codes::NOT_FOUND
        } else {
            codes::BAD_STATUS
        };
        return Err(CatalogError::new(
            code,
            format!("NextMoe 响应状态码 {}", response.status),
        ));
    }
    serde_json::from_str(&response.body)
        .map_err(|e| CatalogError::new(codes::SHAPE, format!("NextMoe 返回非 JSON：{e}")))
}
fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
fn translated<'a>(value: &'a Value, localized: &str, field: &str) -> &'a str {
    value
        .get(localized)
        .and_then(|v| v.get("zh-Hans").or_else(|| v.get("zh")))
        .and_then(|v| v.get("value"))
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| str_field(value, field))
}
fn items(value: &Value) -> CatalogResult<&Vec<Value>> {
    value
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::new(codes::SHAPE, "NextMoe 响应缺少 items 数组"))
}
fn source_label(source: &str) -> String {
    match source.trim().to_ascii_lowercase().as_str() {
        "vndb" => "VNDB".to_string(),
        "bangumi" => "Bangumi".to_string(),
        "erogamescape" => "ErogameScape".to_string(),
        "nextmoe" => "NextMoe".to_string(),
        "howlongtobeat" => "HowLongToBeat".to_string(),
        "steam" => "Steam".to_string(),
        "dlsite" => "DLsite".to_string(),
        _ => source.trim().to_string(),
    }
}
fn rating_scale(value: &Value, source: &str, score: f64) -> u32 {
    match source.trim().to_ascii_lowercase().as_str() {
        "vndb" | "bangumi" | "nextmoe" => return 10,
        "erogamescape" | "howlongtobeat" | "steam" => return 100,
        "dlsite" => return 5,
        _ => {}
    }
    if let Some(peak) = value
        .get("distribution")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|bucket| bucket.get("score"))
        .filter_map(Value::as_u64)
        .max()
        .filter(|peak| *peak > 0)
    {
        return peak as u32;
    }
    if score > 10.0 {
        100
    } else {
        10
    }
}
fn record(value: &Value) -> Option<CatalogRecord> {
    let id = value.get("id")?.as_str()?;
    let title = translated(value, "localized", "display_name");
    if title.is_empty() {
        return None;
    }
    let mut r = CatalogRecord::new(
        CatalogProvider::Nextmoe,
        id,
        title,
        format!("{API}/works/{id}?view=full"),
    );
    r.push_alias(str_field(value, "display_name"));
    r.push_alias(str_field(value, "latin"));
    if let Some(titles) = value.get("titles").and_then(Value::as_array) {
        for t in titles {
            r.push_alias(str_field(t, "title"));
        }
    }
    if let Some(localized) = value.get("localized").and_then(Value::as_object) {
        for t in localized.values() {
            r.push_alias(str_field(t, "value"));
        }
    }
    let cover_url = value
        .pointer("/cover/url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if is_http_url(cover_url) {
        r.cover_url = cover_url.to_string();
    }
    r.released = value
        .get("release_date")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(intros) = value.get("intros").and_then(Value::as_array) {
        r.description = intros
            .iter()
            .find(|i| matches!(str_field(i, "lang"), "zh-Hans" | "zh"))
            .or_else(|| intros.first())
            .and_then(|i| i.get("value"))
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    if let Some(companies) = value.get("companies").and_then(Value::as_array) {
        r.developer = companies
            .iter()
            .find(|company| str_field(company, "attribution_role") == "developer")
            .map(|company| translated(company, "localized", "display_name").to_string())
            .filter(|name| !name.is_empty());
    }
    if let Some(ratings) = value.get("ratings").and_then(Value::as_array) {
        r.rating = ratings.iter().find_map(|v| {
            let source = str_field(v, "source").trim();
            let score = v.get("score").filter(|s| s.is_number())?;
            if source.is_empty() {
                return None;
            }
            Some(format!(
                "{} {}/{}",
                source_label(source),
                score,
                rating_scale(v, source, score.as_f64().unwrap_or(0.0))
            ))
        });
    }
    if let Some(tags) = value.get("tags").and_then(Value::as_array) {
        for t in tags {
            let name = translated(t, "localized", "display_name").trim();
            if name.is_empty() {
                continue;
            }
            r.push_tag(name);
            if let Some(id) = t.get("id").and_then(Value::as_str) {
                r.tag_ids.insert(name.to_string(), id.to_string());
            }
        }
    }
    if let Some(links) = value.get("links").and_then(Value::as_array) {
        for l in links {
            let url = str_field(l, "url").trim();
            if is_http_url(url) {
                r.links.push(CatalogLink {
                    label: str_field(l, "source").trim().to_string(),
                    url: url.to_string(),
                });
            }
        }
    }
    Some(r)
}
pub fn list(
    query: &str,
    page: u32,
    limit: u32,
    tag_id: Option<&str>,
    transport: &dyn HttpTransport,
) -> CatalogResult<CatalogPage> {
    let start = std::time::Instant::now();
    let page = page.clamp(1, 10_000 / limit);
    let mut path = format!("/works?page={page}&limit={limit}");
    if !query.is_empty() {
        path.push_str(&format!("&q={}", encode(query)));
    }
    if let Some(tag) = tag_id {
        path.push_str(&format!("&tag_id={}", encode(tag)));
    }
    let data = get(&path, transport)?;
    let mut result = CatalogPage::new(
        CatalogProvider::Nextmoe,
        query.to_string(),
        page,
        limit,
        start.elapsed().as_millis() as u64,
    );
    result.total = data.get("total").and_then(Value::as_u64);
    result.items = items(&data)?.iter().filter_map(record).collect();
    result.has_more = page < 10_000 / limit
        && result
            .total
            .map(|total| u64::from(page) * u64::from(limit) < total)
            .unwrap_or_else(|| data.get("next_cursor").and_then(Value::as_str).is_some());
    Ok(result)
}
/// Works that actually have a walkthrough, in walkthrough order.
///
/// `/walkthroughs` already lists works without a `work_id` filter, so the first
/// request only collects the distinct `work_id`s of the page. The second
/// request fetches their metadata through the official batch endpoint and
/// re-orders the records to the walkthrough order.
pub fn guide_works(
    limit: Option<u32>,
    cursor: Option<&str>,
    transport: &dyn HttpTransport,
) -> CatalogResult<CatalogPage> {
    let start = std::time::Instant::now();
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let mut path = format!("/walkthroughs?limit={limit}");
    if let Some(c) = cursor.filter(|c| !c.is_empty()) {
        path.push_str(&format!("&cursor={}", encode(c)));
    }
    let data = get(&path, transport)?;
    let mut work_ids: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for item in items(&data)? {
        let id = str_field(item, "work_id").trim();
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if seen.insert(id) {
            work_ids.push(id);
        }
    }
    let mut result = CatalogPage::new(CatalogProvider::Nextmoe, String::new(), 1, limit, 0);
    result.next_cursor = data
        .get("next_cursor")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    result.has_more = result.next_cursor.is_some();
    if !work_ids.is_empty() {
        let works = get(&format!("/works?ids={}", work_ids.join(",")), transport)?;
        let by_id: BTreeMap<&str, &Value> = items(&works)?
            .iter()
            .filter_map(|value| Some((value.get("id")?.as_str()?, value)))
            .collect();
        result.items = work_ids
            .iter()
            .filter_map(|id| by_id.get(id).and_then(|value| record(value)))
            .collect();
    }
    result.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(result)
}
pub fn detail(id: &str, transport: &dyn HttpTransport) -> CatalogResult<CatalogRecord> {
    let data = get(&format!("/works/{}?view=full", valid_id(id)?), transport)?;
    record(&data).ok_or_else(|| CatalogError::new(codes::SHAPE, "NextMoe 作品缺少 id 或名称"))
}
pub fn characters(id: &str, transport: &dyn HttpTransport) -> CatalogResult<Value> {
    let id = valid_id(id)?;
    let mut cursor = String::new();
    let mut characters = Vec::new();
    let mut seen = HashSet::new();
    for _ in 0..100 {
        let data = get(
            &format!(
                "/works/{id}/characters?limit=100{}",
                if cursor.is_empty() {
                    String::new()
                } else {
                    format!("&cursor={}", encode(&cursor))
                }
            ),
            transport,
        )?;
        let before = characters.len();
        characters.extend(
            items(&data)?
                .iter()
                .take(10_000usize.saturating_sub(before))
                .map(|v| json!({"id":str_field(v,"id"),"name":translated(v,"localized","display_name"),"imageUrl":v.pointer("/image/url").and_then(Value::as_str).unwrap_or(""),"role":str_field(v,"roster_role")})),
        );
        let next = data
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let Some(next) = next else { break };
        if next == cursor
            || characters.len() >= 10_000
            || characters.len() == before
            || !seen.insert(next.clone())
        {
            break;
        }
        cursor = next;
    }
    Ok(json!({"items":characters}))
}
fn guide_summary(v: &Value) -> Value {
    json!({"id":str_field(v,"id"),"workId":str_field(v,"work_id"),"source":str_field(v,"source"),"sourceUrl":str_field(v,"source_url"),"language":str_field(v,"lang"),"endingCount":v.get("ending_count").and_then(Value::as_u64).unwrap_or(0),"saveCount":v.get("save_count").and_then(Value::as_u64).unwrap_or(0)})
}
pub fn guides(
    id: &str,
    limit: Option<u32>,
    cursor: Option<&str>,
    transport: &dyn HttpTransport,
) -> CatalogResult<Value> {
    let mut path = format!(
        "/walkthroughs?work_id={}&limit={}",
        valid_id(id)?,
        limit.unwrap_or(30).clamp(1, 100)
    );
    if let Some(c) = cursor.filter(|c| !c.is_empty()) {
        path.push_str(&format!("&cursor={}", encode(c)));
    }
    let data = get(&path, transport)?;
    let mut result = json!({"items":items(&data)?.iter().map(guide_summary).collect::<Vec<_>>()});
    if let Some(cursor) = data.get("next_cursor").and_then(Value::as_str) {
        result["nextCursor"] = json!(cursor);
    }
    Ok(result)
}
fn guide_routes(data: &Value) -> Vec<Value> {
    let chart = &data["chart"];
    let mut names = BTreeMap::new();
    for (kind, field) in [
        ("entries", "label"),
        ("saves", "label"),
        ("endings", "name"),
    ] {
        if let Some(values) = chart.get(kind).and_then(Value::as_array) {
            for v in values {
                names.insert(
                    str_field(v, "key").to_string(),
                    translated(v, "localized", field).to_string(),
                );
            }
        }
    }
    let name = |key: &str| names.get(key).cloned().unwrap_or_else(|| key.to_string());
    let node = |v: &Value| name(str_field(v, "key"));
    let mut routes: Vec<(String, Vec<Value>)> = Vec::new();
    if let Some(sections) = chart.get("sections").and_then(Value::as_array) {
        for s in sections {
            routes.push((
                str_field(s, "key").to_string(),
                vec![json!(translated(s, "localized", "title"))],
            ));
        }
    }
    if let Some(segments) = chart.get("segments").and_then(Value::as_array) {
        for s in segments {
            let key = str_field(s, "section_key");
            let idx = routes
                .iter()
                .position(|(k, _)| k == key)
                .unwrap_or_else(|| {
                    routes.push((key.to_string(), vec![json!("攻略")]));
                    routes.len() - 1
                });
            let mut condition = translated(s, "condition_localized", "condition").to_string();
            let mut required = s
                .get("requires_ending_keys")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(&name)
                .collect::<Vec<_>>();
            if let Some(entry) = chart
                .get("entries")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|e| str_field(e, "key") == str_field(&s["from_node"], "key"))
            {
                let unlocked = name(str_field(entry, "unlocked_by_ending_key"));
                if !unlocked.is_empty() {
                    required.push(unlocked);
                }
            }
            // One ending can be registered both on the segment and on its
            // entry; keep the merged prerequisite label in source order once.
            let mut seen = HashSet::new();
            required.retain(|value| !value.is_empty() && seen.insert(value.clone()));
            if !required.is_empty() {
                if !condition.is_empty() {
                    condition.push_str("；");
                }
                condition.push_str(&format!("前置结局：{}", required.join("、")));
            }
            let steps = s
                .get("steps")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|step| {
                    let mut text = translated(step, "localized", "text").to_string();
                    if text.is_empty() {
                        text = name(str_field(step, "save_key"));
                    }
                    let mut output = json!({"kind":str_field(step,"step_type"),"text":text});
                    let remark = translated(step, "remark_localized", "remark");
                    if !remark.is_empty() {
                        output["remark"] = json!(remark);
                    }
                    let alternatives = step
                        .get("alternatives")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|a| translated(a, "localized", "text"))
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>();
                    if !alternatives.is_empty() {
                        output["alternatives"] = json!(alternatives);
                    }
                    output
                })
                .collect::<Vec<_>>();
            routes[idx].1.push(json!({"from":node(&s["from_node"]),"to":node(&s["to_node"]),"condition":condition,"steps":steps}));
        }
    }
    routes
        .into_iter()
        .filter_map(|(_, mut r)| {
            if r.len() <= 1 {
                None
            } else {
                let title = r.remove(0);
                Some(json!({"title":title,"segments":r}))
            }
        })
        .collect()
}
pub fn guide(id: &str, transport: &dyn HttpTransport) -> CatalogResult<Value> {
    let data = get(
        &format!("/walkthroughs/{}?view=full", valid_id(id)?),
        transport,
    )?;
    let mut output = guide_summary(&data);
    output["routes"] = json!(guide_routes(&data));
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    fn json_response(body: Value) -> HttpResponse {
        HttpResponse {
            status: 200,
            final_url: String::new(),
            content_type: "application/json".into(),
            body: body.to_string(),
        }
    }

    #[test]
    fn characters_stop_on_repeated_cursor_without_new_items() {
        let transport = CannedTransport::new()
            .with_response(
                "https://api.nextmoe.dev/v2/catalog/works/86/characters?limit=100",
                json_response(json!({"items":[{"id":"1","display_name":"角色"}],"next_cursor":"cur_A"})),
            )
            .with_response(
                "https://api.nextmoe.dev/v2/catalog/works/86/characters?limit=100&cursor=cur_A",
                json_response(json!({"items":[],"next_cursor":"cur_A"})),
            );
        let result = characters("86", &transport).unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(transport.requests.lock().unwrap().len(), 2);
    }

    #[test]
    fn localized_details_and_walkthrough_nodes() {
        let work = json!({"id":"86","display_name":"原名","localized":{"zh-Hans":{"value":"中文名"}},"titles":[{"title":"别名"}],"cover":{"url":"javascript:alert(1)"},"ratings":[{"source":"vndb","score":8.73,"distribution":[{"score":10,"count":1}]}],"links":[{"source":"bad","url":"javascript:alert(1)"},{"source":"bad","url":"file:///etc/passwd"},{"source":"vndb","url":" https://vndb.org/v4 "}],"tags":[{"id":"1","display_name":"剧情"},{"id":"2","display_name":"  "}]});
        let r = record(&work).unwrap();
        assert_eq!(r.title, "中文名");
        assert_eq!(r.aliases, vec!["原名", "别名"]);
        assert_eq!(r.rating.as_deref(), Some("VNDB 8.73/10"));
        assert_eq!(r.tag_ids["剧情"], "1");
        assert_eq!(r.tags, vec!["剧情"]);
        assert!(r.cover_url.is_empty());
        assert_eq!(r.links.len(), 1);
        assert_eq!(r.links[0].url, "https://vndb.org/v4");
        let data = json!({"chart":{"sections":[{"key":"s","title":"线路"}],"entries":[{"key":"start","label":"开始","unlocked_by_ending_key":"e"}],"saves":[{"key":"sv","label":"存档一"}],"endings":[{"key":"e","name":"结局一"}],"segments":[{"section_key":"s","from_node":{"key":"start"},"to_node":{"key":"sv"},"condition":null,"requires_ending_keys":[],"steps":[{"step_type":"save","save_key":"sv"}]}]}});
        let routes = guide_routes(&data);
        let segment = &routes[0]["segments"][0];
        assert_eq!(segment["from"], "开始");
        assert_eq!(segment["to"], "存档一");
        assert_eq!(segment["condition"], "前置结局：结局一");
        assert_eq!(segment["steps"][0]["text"], "存档一");
    }
}
