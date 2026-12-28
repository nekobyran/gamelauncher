//! Site-search-page adapters parsed with the upstream regular expressions.
//!
//! Each adapter keeps the upstream endpoint, query parameter, match expression
//! and name post-processing so results stay identical to `SearchGal`.

use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, origin_of, resolve_url, strip_html, title_matches, unique_items,
};
use crate::resource_search::sources::common::{
    ensure_ok, html_body, send, shape, timed, SourceOutcome,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceKind, SourceProtocol, SourceSearchResult, SourceState,
};
use regex::Regex;
use std::sync::OnceLock;

#[allow(
    clippy::too_many_arguments,
    reason = "Each const is one upstream source metadata row with a fixed HTML protocol"
)]
const fn descriptor(
    id: &'static str,
    upstream_id: &'static str,
    name: &'static str,
    color: &'static str,
    tags: &'static [&'static str],
    magic: bool,
    state: SourceState,
    state_reason: Option<&'static str>,
    home: &'static str,
) -> SourceDescriptor {
    SourceDescriptor {
        id,
        upstream_id,
        name,
        color,
        tags,
        magic,
        kind: SourceKind::Remote,
        protocol: SourceProtocol::HtmlRegex,
        state,
        state_reason,
        home,
        requires_config: false,
        explicit_only: false,
    }
}

pub const ACG_YINGYINGGUAI: SourceDescriptor = descriptor(
    "searchgal.acg-yingyingguai",
    "ACGYingYingGuai.ts",
    "ACG嘤嘤怪",
    "white",
    &["LoginRep", "SplDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://acgyyg.cc/",
);
pub const BI_AN_XING_LU: SourceDescriptor = descriptor(
    "searchgal.bi-an-xing-lu",
    "BiAnXingLu.ts",
    "彼岸星露",
    "lime",
    &[],
    false,
    SourceState::Disabled,
    Some("源站返回 521（Cloudflare 回源失败），站点已宕机，故停用"),
    "https://seve.yugal.cc/",
);
pub const GGBASES: SourceDescriptor = descriptor(
    "searchgal.ggbases",
    "GGBases.ts",
    "GGBases",
    "lime",
    &["NoReq", "BTmag"],
    false,
    SourceState::Disabled,
    Some("openresty WAF 按 searchgal UA 屏蔽，换 UA 即绕过站长主动屏蔽，故停用"),
    "https://www.ggbases.com/",
);
pub const GALGAMEX: SourceDescriptor = descriptor(
    "searchgal.galgamex",
    "GalgameX.ts",
    "Galgamex",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://www.galgamex.net",
);
pub const KOYSO: SourceDescriptor = descriptor(
    "searchgal.koyso",
    "Koyso.ts",
    "Koyso",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://playzip.com/",
);
pub const MIAO_YUAN_LINGYU: SourceDescriptor = descriptor(
    "searchgal.miao-yuan-lingyu",
    "MiaoYuanLingYu.ts",
    "喵源领域",
    "white",
    &["Login", "SuDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://www.nyantaku.com/",
);
pub const SAKUGAL: SourceDescriptor = descriptor(
    "searchgal.sakugal",
    "SakuGal.ts",
    "SakuGAL",
    "pink",
    &["NoReq", "SuDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://game.sakugal.one/",
);
pub const SHEN_SHI_TIANTANG: SourceDescriptor = descriptor(
    "searchgal.shen-shi-tiantang",
    "ShenShiTianTang.ts",
    "绅仕天堂",
    "white",
    &["Login", "magic", "SuDrive"],
    true,
    SourceState::Enabled,
    None,
    "https://www.chgal.com/",
);
pub const TIAN_YOU_ERCIYUAN: SourceDescriptor = descriptor(
    "searchgal.tian-you-erciyuan",
    "TianYouErCiYuan.ts",
    "天游二次元",
    "white",
    &["LoginPay", "MixDrive"],
    true,
    SourceState::Enabled,
    None,
    "https://www.tiangal.com/",
);
pub const ZHEN_HONG_XIAOZHAN: SourceDescriptor = descriptor(
    "searchgal.zhen-hong-xiaozhan",
    "ZhenHongXiaoZhan.ts",
    "真红小站",
    "lime",
    &["NoReq", "SuDrive", "DirectLink"],
    false,
    SourceState::Enabled,
    None,
    "https://www.shinnku.com",
);
pub const YOU_YU_DELOLI: SourceDescriptor = descriptor(
    "searchgal.you-yu-deloli",
    "YouYuDeloli.ts",
    "忧郁的loli",
    "lime",
    &["NoReq", "SuDrive"],
    false,
    SourceState::Enabled,
    None,
    "https://www.ttloli.com/",
);
pub const TWO_DFAN: SourceDescriptor = descriptor(
    "searchgal2.patch.two-dfan",
    "TWOdfan.ts",
    "2dfan",
    "white",
    &["LoginPay", "magic", "MixDrive"],
    true,
    SourceState::Disabled,
    Some("全站 Cloudflare 人机防护拦截，返回 403，服务端无法直接抓取，故停用"),
    "https://2dfan.com",
);

fn hits(pattern: &Regex, html: &str, base_url: &str, absolute: bool) -> Vec<SearchItem> {
    let base_origin = origin_of(base_url);
    let mut items = Vec::new();
    for capture in pattern.captures_iter(html) {
        let raw_name = decode_html_text(&capture["name"]);
        let name = strip_html(&raw_name).trim().to_string();
        if name.is_empty() {
            continue;
        }
        let raw_url = decode_html_text(&capture["url"]);
        let url = if absolute || raw_url.starts_with('/') {
            resolve_url(base_url, &raw_url)
        } else {
            raw_url.clone()
        };
        if base_origin.is_some() && absolute && origin_of(&url) != base_origin {
            continue;
        }
        items.push(SearchItem::new(name, url));
    }
    items
}

fn get_page(context: &SearchContext<'_>, url: String) -> SourceOutcome<String> {
    let response = send(context, HttpRequest::get(url))?;
    ensure_ok(&response)?;
    html_body(&response)
}

pub fn search_acg_yingyingguai(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(ACG_YINGYINGGUAI, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<a\s+target="_blank"\s+href="(?P<url>.*?)"\s+title="(?P<name>.*?)"\s+class="post-overlay">"#)
                .expect("acg pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://acgyyg.cc/?s={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        // The theme reuses this anchor class on plain post listings, and the
        // page carries the site navigation and cover ahead of the answer. The
        // match therefore runs on the search result container only, so the
        // reported items are the site's own answer to `?s=` and nothing else.
        let results = match html.find("post-list-view") {
            Some(index) => &html[index..],
            None => "",
        };
        Ok(hits(pattern, results, ACG_YINGYINGGUAI.home, false)
            .into_iter()
            .map(|item| {
                SearchItem::new(
                    crate::resource_search::sources::common::trim_suffix(
                        &item.name,
                        &["-ACG嘤嘤怪"],
                    ),
                    item.url,
                )
            })
            .collect())
    })
}

pub fn search_bi_an_xing_lu(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(BI_AN_XING_LU, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<div class="post-info">\s*?<h2><a {2}href="(?P<url>.*?)">(?P<name>.*?)</a></h2>"#)
                .expect("bi an xing lu pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://seve.yugal.cc/?s={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        Ok(hits(pattern, &html, BI_AN_XING_LU.home, false))
    })
}

pub fn search_ggbases(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(GGBASES, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<a index=\d+ id="bid(?P<url>\d*?)" name="title" c=".*?" target="_blank" href=".*?">(?P<name>.*?)</a>"#)
                .expect("ggbases pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://www.ggbases.com/search.so?p=0&title={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        // The site bold-wraps the matched keyword; upstream removes the tags first.
        let processed = html
            .replace("</b>", "")
            .replace("<b style='color:red'>", "");
        let items = hits(pattern, &processed, GGBASES.home, false)
            .into_iter()
            .map(|item| {
                SearchItem::new(
                    item.name,
                    format!("https://www.ggbases.com/view.so?id={}", item.url),
                )
            })
            .collect();
        Ok(items)
    })
}

pub fn search_galgamex(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(GALGAMEX, || {
        static ANCHOR: OnceLock<Regex> = OnceLock::new();
        static TITLE: OnceLock<Regex> = OnceLock::new();
        let anchor = ANCHOR.get_or_init(|| {
            Regex::new(r#"(?is)<a\b[^>]*href=["']([^"']*/game/[^"']+)["'][^>]*>([\s\S]*?)</a>"#)
                .expect("galgamex anchor")
        });
        let title = TITLE.get_or_init(|| {
            Regex::new(r#"(?is)<h[234]\b[^>]*>([\s\S]*?)</h[234]>"#).expect("galgamex title")
        });
        let html = get_page(
            context,
            format!(
                "https://www.galgamex.net/search?q={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        let mut items = Vec::new();
        for capture in anchor.captures_iter(&html) {
            let Some(heading) = title.captures(&capture[2]) else {
                continue;
            };
            let href = resolve_url(GALGAMEX.home, &decode_html_text(&capture[1]));
            let path = href
                .split("://")
                .nth(1)
                .and_then(|rest| rest.find('/').map(|index| &rest[index..]));
            let Some(path) = path else { continue };
            if origin_of(&href).as_deref() != Some("https://www.galgamex.net")
                || !path.split('?').next().unwrap_or(path).starts_with("/game/")
            {
                continue;
            }
            items.push(SearchItem::new(decode_html_text(&heading[1]), href));
        }
        Ok(unique_items(items))
    })
}

pub fn search_koyso(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(KOYSO, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<a class="game_item"\s+href="(?P<url>.+?)"\s*>.*?<span style="background-color: rgba\(128,128,128,0\)">(?P<name>.+?)</span>"#)
                .expect("koyso pattern")
        });
        let response = send(
            context,
            HttpRequest::get(format!(
                "https://playzip.com/?keywords={}",
                crate::resource_search::html::encode_query_value(query)
            )),
        )?;
        ensure_ok(&response)?;
        let html = html_body(&response)?;
        let base = if response.final_url.is_empty() {
            KOYSO.home
        } else {
            response.final_url.as_str()
        };
        Ok(hits(pattern, &html, base, true))
    })
}

pub fn search_miao_yuan_lingyu(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(MIAO_YUAN_LINGYU, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<div class="item-thumbnail">\s*<a target="_blank" href="(?P<url>.*?)">.+?" alt="(?P<name>.*?)" class="lazyload"#)
                .expect("miaoyuan pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://www.nyantaku.com/?type=post&s={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        Ok(hits(pattern, &html, MIAO_YUAN_LINGYU.home, false)
            .into_iter()
            .map(|item| {
                SearchItem::new(
                    crate::resource_search::sources::common::trim_suffix(
                        &item.name,
                        &["-喵源领域"],
                    ),
                    item.url,
                )
            })
            .collect())
    })
}

pub fn search_sakugal(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(SAKUGAL, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<a href="(?P<url>https://game\.sakugal\.one/game/\d+\.html)"[^>]*class="[^"]*font-semibold[^"]*"[^>]*>(?P<name>.*?)</a>"#)
                .expect("sakugal pattern")
        });
        let html = get_page(
            context,
            format!(
                "{}?s={}",
                SAKUGAL.home,
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        Ok(hits(pattern, &html, SAKUGAL.home, false))
    })
}

pub fn search_shen_shi_tiantang(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(SHEN_SHI_TIANTANG, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<h2 class="post-list-title">\s*<a href="(?P<url>.*?)" title=".+?" class="text-reset">(?P<name>.*?)</a>\s*</h2>\s*<span class="category-meta">"#)
                .expect("chgal pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://www.chgal.com/?s={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        Ok(hits(pattern, &html, SHEN_SHI_TIANTANG.home, false))
    })
}

pub fn search_tian_you_erciyuan(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(TIAN_YOU_ERCIYUAN, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<h2>\s*<a href="(?P<url>[^"]+)" title="(?P<name>[^"]+)""#)
                .expect("tiangal pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://www.tiangal.com/search/{}",
                crate::resource_search::html::encode_path_segment(query)
            ),
        )?;
        Ok(hits(
            pattern,
            &html,
            "https://www.tiangal.com/search/",
            true,
        ))
    })
}

pub fn search_zhen_hong_xiaozhan(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(ZHEN_HONG_XIAOZHAN, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)hover:underline" href="(?P<url>.+?)">\s*(?P<name>.+?)\s*</a>"#)
                .expect("shinnku pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://www.shinnku.com/search?q={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        let items = hits(pattern, &html, ZHEN_HONG_XIAOZHAN.home, false)
            .into_iter()
            .filter(|item| title_matches(&item.name, query))
            .map(|item| {
                let url = if item.url.starts_with("http") {
                    item.url
                } else {
                    format!("https://www.shinnku.com{}", item.url)
                };
                SearchItem::new(item.name, url)
            })
            .collect();
        Ok(unique_items(items))
    })
}

/// `ttloli` answers the first request with a small script that computes the
/// real search URL; upstream follows it manually to keep the `__check` token.
pub fn search_you_yu_deloli(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(YOU_YU_DELOLI, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        static REDIRECT: OnceLock<Regex> = OnceLock::new();
        static LITERAL: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<p style="text-align: center;"> <a href=".*?" target="_blank">.*?<p style="text-align: center;"> <a href="(?P<url>.*?)" title="(?P<name>.*?)"> <img src="#)
                .expect("ttloli pattern")
        });
        let redirect = REDIRECT.get_or_init(|| {
            Regex::new(r#"window\.location\s*=\s*([\s\S]+?);"#).expect("ttloli redirect")
        });
        let literal = LITERAL.get_or_init(|| Regex::new(r#""([^"]*)""#).expect("ttloli literal"));

        let first_url = format!(
            "https://www.ttloli.com/?s={}&submit=",
            crate::resource_search::html::encode_query_value(query)
        );
        let first = send(context, HttpRequest::get(first_url.clone()))?;
        ensure_ok(&first)?;
        let first_html = html_body(&first)?;

        let html = match redirect.captures(&first_html) {
            None => first_html,
            Some(captures) => {
                let target: String = literal
                    .captures_iter(&captures[1])
                    .map(|inner| inner[1].to_string())
                    .collect();
                if target.is_empty() {
                    return Err(shape("忧郁的loli 反爬跳转页未包含目标地址"));
                }
                let second = send(
                    context,
                    HttpRequest::get(resolve_url(YOU_YU_DELOLI.home, &target))
                        .with_referer(first_url),
                )?;
                ensure_ok(&second)?;
                html_body(&second)?
            }
        };

        let items = hits(pattern, &html, YOU_YU_DELOLI.home, false)
            .into_iter()
            .filter(|item| item.name != "详细更新日志")
            .collect();
        Ok(items)
    })
}

pub fn search_two_dfan(query: &str, context: &SearchContext) -> SourceSearchResult {
    timed(TWO_DFAN, || {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(r#"(?s)<h3\b[^>]*class="subject-card-title"[^>]*>\s*<a\b[^>]*href="(?P<url>/subjects/\d+)"[^>]*>(?P<name>.*?)</a>\s*</h3>"#)
                .expect("2dfan pattern")
        });
        let html = get_page(
            context,
            format!(
                "https://2dfan.com/search?keyword={}",
                crate::resource_search::html::encode_query_value(query)
            ),
        )?;
        let items = hits(pattern, &html, TWO_DFAN.home, false)
            .into_iter()
            .map(|item| {
                let url = resolve_url("https://2dfan.com", &item.url);
                SearchItem::new(item.name, url)
            })
            .collect();
        Ok(unique_items(items))
    })
}

#[cfg(test)]
mod current_site_tests {
    use super::*;
    use crate::resource_search::context::SearchConfig;
    use crate::resource_search::transport::{CannedTransport, HttpResponse};

    #[test]
    fn sakugal_reads_current_domain_title_links_without_cover_duplicates() {
        let url = "https://game.sakugal.one/?s=CLANNAD";
        let transport = CannedTransport::new().with_response(
            url,
            HttpResponse {
                status: 200,
                final_url: url.into(),
                content_type: "text/html".into(),
                body: r#"<a href="https://game.sakugal.one/game/32.html" class="media-diy">cover</a>
                <a href="https://game.sakugal.one/game/32.html" class="card-title text-left font-semibold" title="CLANNAD"><b>CLANNAD</b></a>"#
                    .into(),
            },
        );
        let config = SearchConfig::default();
        let result = search_sakugal("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "CLANNAD",
                "https://game.sakugal.one/game/32.html"
            )]
        );
        assert_eq!(SAKUGAL.home, "https://game.sakugal.one/");
    }

    #[test]
    fn two_dfan_reads_current_subject_cards_without_cover_duplicates() {
        let url = "https://2dfan.com/search?keyword=CLANNAD";
        let transport = CannedTransport::new().with_response(
            url,
            HttpResponse {
                status: 200,
                final_url: url.into(),
                content_type: "text/html".into(),
                body: r#"<a href="/subjects/21"><img alt="CLANNAD"></a>
              <h3 class="subject-card-title">
                <a data-nexus-content-link="true" href="/subjects/21">CLANNAD</a>
              </h3><a href="/subjects/21/walkthroughs">7</a>"#
                    .into(),
            },
        );
        let config = SearchConfig::default();
        let result = search_two_dfan("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new("CLANNAD", "https://2dfan.com/subjects/21")]
        );
    }
}
