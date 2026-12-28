//! Community WordPress REST search sources.
//!
//! Every site below answered `/wp-json/wp/v2/search` anonymously during the
//! 2026-11-17 probe saved in
//! `.tmp/krkr-resource-matrix-20261117/wordpress-probe.json`.
//! `TIANGAL` is a JSON replacement for the existing
//! `html_regex::TIAN_YOU_ERCIYUAN` entry, never a second registration, and
//! keeps the legacy public source id so saved source selections keep working.
//! `XIAZAI_91` points at the site's own 91xia.cc mirror because the former
//! 91xiazai.xyz domain now redirects off-site.

use super::common::{ensure_ok, json_body, remote, send, shape, timed};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, host_of, unique_items, TitleMatcher,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    codes, SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use serde_json::Value;
use std::collections::BTreeSet;

const UPSTREAM_ID: &str = "community_wordpress.rs";

pub const GALGAME_WIKI: SourceDescriptor = remote(
    "community.wp.galgame-wiki",
    UPSTREAM_ID,
    "Galgame Wiki",
    "lime",
    &["DetailPage"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.galgamewiki.com/",
);

pub const HMGAL: SourceDescriptor = remote(
    "community.wp.hmgal",
    UPSTREAM_ID,
    "H萌Gal",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://hmgal.com/",
);

pub const YXGGAL: SourceDescriptor = remote(
    "community.wp.yxggal",
    UPSTREAM_ID,
    "缘汐馆",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://yxggal.top/",
);

pub const GDQS: SourceDescriptor = remote(
    "community.wp.gdqs",
    UPSTREAM_ID,
    "宫代千纱",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://gdqs.org/",
);

pub const XIAZAI_91: SourceDescriptor = remote(
    "community.wp.91xiazai",
    UPSTREAM_ID,
    "91绅士资源",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    // The site's own `/blog/本站域名` page lists 91kds.me, 91xiazai.xyz and
    // 91xia.cc; only 91xia.cc still serves the WordPress API anonymously.
    "https://91xia.cc/",
);

pub const DIAMIU: SourceDescriptor = remote(
    "community.wp.diamiu",
    UPSTREAM_ID,
    "迪亚米乌",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://diamiu.com/",
);

pub const DDACG: SourceDescriptor = remote(
    "community.wp.ddacg",
    UPSTREAM_ID,
    "点点资源",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://ddacg.org/",
);

pub const DFACG: SourceDescriptor = remote(
    "community.wp.dfacg",
    UPSTREAM_ID,
    "顶峰ACG",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://dfacg.org/",
);

pub const HGAMEFREE: SourceDescriptor = remote(
    "community.wp.hgamefree",
    UPSTREAM_ID,
    "H GAME分享平台",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://hgamefree.info/",
);

pub const ACGKNOW: SourceDescriptor = remote(
    "community.wp.acgknow",
    UPSTREAM_ID,
    "acgknow",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://acgknow.me/",
);

pub const ILLE13: SourceDescriptor = remote(
    "community.wp.ille13",
    UPSTREAM_ID,
    "ILLE13",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.ille13.com/",
);

pub const OTOMI_GAMES: SourceDescriptor = remote(
    "community.wp.otomi-games",
    UPSTREAM_ID,
    "Otomi Games",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://otomi-games.com/",
);

pub const LETAOKE: SourceDescriptor = remote(
    "community.wp.letaoke",
    UPSTREAM_ID,
    "LeTaoKe",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.letaoke.cn/",
);

pub const XBGAME: SourceDescriptor = remote(
    "community.wp.xbgame",
    UPSTREAM_ID,
    "小白游戏网",
    "lime",
    &["NoReq"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.xbgame.net/",
);

/// Article pages carry BT magnet links; this adapter only exposes the browser
/// URL and does not claim a direct download.
pub const FAPFORFUN: SourceDescriptor = remote(
    "community.wp.fapforfun",
    UPSTREAM_ID,
    "FapForFun",
    "white",
    &["NoReq", "Torrent"],
    false,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://fapforfun.net/",
);

/// Same site as `html_regex::TIAN_YOU_ERCIYUAN`
/// (`searchgal.tian-you-erciyuan`); register this JSON adapter in place of the
/// HTML adapter, not alongside it.
pub const TIANGAL: SourceDescriptor = remote(
    "searchgal.tian-you-erciyuan",
    "TianYouErCiYuan.ts",
    "天游二次元",
    "white",
    &["LoginPay", "MixDrive"],
    true,
    SourceProtocol::JsonApi,
    SourceState::Enabled,
    None,
    "https://www.tiangal.com/",
);

pub const TIANGAL_REPLACES: &str = "searchgal.tian-you-erciyuan";

pub const SOURCES: &[SourceDescriptor] = &[
    GALGAME_WIKI,
    HMGAL,
    YXGGAL,
    GDQS,
    XIAZAI_91,
    DIAMIU,
    DDACG,
    DFACG,
    HGAMEFREE,
    ACGKNOW,
    ILLE13,
    OTOMI_GAMES,
    LETAOKE,
    XBGAME,
    FAPFORFUN,
    TIANGAL,
];

const UNKNOWN: SourceDescriptor = remote(
    "community.wp.unknown",
    UPSTREAM_ID,
    "unknown",
    "red",
    &[],
    false,
    SourceProtocol::JsonApi,
    SourceState::Disabled,
    None,
    "",
);

fn same_site(home: &str, url: &str) -> bool {
    let Some(home) = host_of(home) else {
        return false;
    };
    let Some(url) = host_of(url) else {
        return false;
    };
    home.strip_prefix("www.").unwrap_or(&home) == url.strip_prefix("www.").unwrap_or(&url)
}

fn search_one(
    descriptor: SourceDescriptor,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    timed(descriptor, || {
        let keyword = query.trim();
        let wiki_matcher = (descriptor.id == GALGAME_WIKI.id).then(|| TitleMatcher::new([keyword]));
        let endpoint = format!(
            "{}/wp-json/wp/v2/search?per_page=40&search={}",
            descriptor.home.trim_end_matches('/'),
            encode_query_value(keyword)
        );
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let entries = json
            .as_array()
            .ok_or_else(|| shape("源站接口 返回异常：缺少数组"))?;

        let mut seen_ids = BTreeSet::new();
        let mut items = Vec::new();
        for entry in entries {
            let Some(id) = entry.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if !seen_ids.insert(id) {
                continue;
            }
            if entry
                .get("subtype")
                .and_then(Value::as_str)
                .is_some_and(|subtype| subtype != "post")
            {
                continue;
            }
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .map(decode_html_text)
                .unwrap_or_default();
            let url = entry
                .get("url")
                .and_then(Value::as_str)
                .map(decode_html_text)
                .unwrap_or_default();
            if title.is_empty() || url.is_empty() || !same_site(descriptor.home, &url) {
                continue;
            }
            if let Some(matcher) = &wiki_matcher {
                if !url
                    .strip_prefix(GALGAME_WIKI.home)
                    .is_some_and(|path| path.starts_with("wiki/") && path.ends_with(".html"))
                    || !matcher.matches_any(&title)
                {
                    continue;
                }
                items.push(SearchItem::with_tags(title, url, vec!["DetailPage".into()]));
            } else {
                items.push(SearchItem::new(title, url));
            }
        }
        Ok(unique_items(items))
    })
}

/// Search one community source by its descriptor id.
pub fn search(id: &str, query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
    match SOURCES.iter().copied().find(|source| source.id == id) {
        Some(descriptor) => search_one(descriptor, query, context),
        None => SourceSearchResult::failed(
            UNKNOWN,
            codes::UNKNOWN_SOURCE,
            format!("未知社区 WordPress 源：{id}"),
            0,
        ),
    }
}

macro_rules! search_functions {
    ($(($descriptor:ident, $function:ident)),+ $(,)?) => {
        $(
            pub fn $function(query: &str, context: &SearchContext<'_>) -> SourceSearchResult {
                search_one($descriptor, query, context)
            }
        )+
    };
}

search_functions!(
    (GALGAME_WIKI, search_galgame_wiki),
    (HMGAL, search_hmgal),
    (YXGGAL, search_yxggal),
    (GDQS, search_gdqs),
    (XIAZAI_91, search_91xiazai),
    (DIAMIU, search_diamiu),
    (DDACG, search_ddacg),
    (DFACG, search_dfacg),
    (HGAMEFREE, search_hgamefree),
    (ACGKNOW, search_acgknow),
    (ILLE13, search_ille13),
    (OTOMI_GAMES, search_otomi_games),
    (LETAOKE, search_letaoke),
    (XBGAME, search_xbgame),
    (FAPFORFUN, search_fapforfun),
    (TIANGAL, search_tiangal),
);
