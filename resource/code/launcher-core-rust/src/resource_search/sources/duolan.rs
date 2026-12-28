//! Additional multi-view sites with observed catalogue and search contracts.
//! The original directory is kept in resource/catalogs; sites already served
//! by SearchGal are not registered a second time here.

use super::common::{ensure_ok, json_body, remote, send, shape, timed};
use super::duolan_catalogs;
use super::dynamic::{DynamicSource, DynamicSourceDescriptor};
use super::{openlist_fs, openlist_index, wordpress, xinhuan};
use crate::resource_search::context::SearchContext;
use crate::resource_search::html::{
    decode_html_text, encode_query_value, host_of, origin_of, title_matches, unique_items,
};
use crate::resource_search::transport::HttpRequest;
use crate::resource_search::types::{
    SearchItem, SourceDescriptor, SourceProtocol, SourceSearchResult, SourceState,
};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const HACG_TIMEOUT_SECONDS: u64 = 30;

/// OpenList deployments covered by a built-in source under another canonical
/// host. Catalogue deduplication and URL resolution share this registry.
pub(crate) const OPENLIST_ALIASES: &[(&str, &str)] = &[
    ("05fx.022016.xyz", "searchgal.zero-five"),
    ("catcat.cloud", "searchgal.mao-mao-wangpan"),
    ("nullcloud.top", "searchgal.wei-zhi-yunpan"),
];

#[derive(Clone, Copy)]
enum Adapter {
    OpenList,
    OpenListIndex,
    WordPress,
    WordPressRest,
    Shionlib,
    Cloudreve,
    NekoGal,
    Xinhuan,
}

struct Site {
    descriptor: SourceDescriptor,
    adapter: Adapter,
}

const fn site_with_tags(
    id: &'static str,
    name: &'static str,
    home: &'static str,
    tags: &'static [&'static str],
    adapter: Adapter,
) -> Site {
    let protocol = match adapter {
        Adapter::OpenList | Adapter::OpenListIndex => SourceProtocol::OpenListFs,
        Adapter::WordPress => SourceProtocol::WordPress,
        Adapter::WordPressRest => SourceProtocol::WordPress,
        Adapter::Shionlib => SourceProtocol::HtmlRegex,
        Adapter::NekoGal => SourceProtocol::HtmlRegex,
        Adapter::Xinhuan => SourceProtocol::JsonApi,
        Adapter::Cloudreve => SourceProtocol::StaticIndex,
    };
    Site {
        descriptor: remote(
            id,
            "Nekostar/duolan",
            name,
            "lime",
            tags,
            false,
            protocol,
            SourceState::Enabled,
            None,
            home,
        ),
        adapter,
    }
}

const fn site(id: &'static str, name: &'static str, home: &'static str, adapter: Adapter) -> Site {
    site_with_tags(id, name, home, &["多览"], adapter)
}

// The 2026-11-23 recheck found ACGCBK's anonymous `?s=` search working after
// its earlier Cloudflare 403. Its game detail hides download links unless the
// visitor logs in, so the descriptor carries `Login` instead of implying a
// direct download.
const SITES: &[Site] = &[
    site(
        "duolan.shionlib",
        "Shionlib",
        "https://shionlib.com",
        Adapter::Shionlib,
    ),
    site_with_tags(
        "duolan.xinhuan",
        "芯幻",
        "https://neohent.ai",
        &["多览", "Login", "DetailPage"],
        Adapter::Xinhuan,
    ),
    site_with_tags(
        "duolan.acgcbk",
        "ACGCBK（部分详情需登录）",
        "https://acgcbk.vip",
        &["多览", "Login", "DetailPage"],
        Adapter::WordPress,
    ),
    site(
        "duolan.nekogal-cloud",
        "NekoGAL 网盘",
        "https://pan.nekogal.top/profile/1ZUd",
        Adapter::Cloudreve,
    ),
    site(
        "duolan.yaas",
        "YAAS仓库",
        "https://alist-public.imoutoheaven.org",
        Adapter::OpenList,
    ),
    site(
        "duolan.sunshineboy",
        "阳光男孩仓库",
        "https://openlist.sunshineboy.top",
        Adapter::OpenList,
    ),
    site(
        "duolan.asmrgay",
        "ASMR基佬中心",
        "https://www.asmrgay.com",
        Adapter::OpenList,
    ),
    site(
        "duolan.sayafx-drive",
        "月谣网盘",
        "https://dl.sayafx.vip",
        Adapter::OpenList,
    ),
    site(
        "duolan.asuna-drive",
        "VNS仓库",
        "https://drive.saop.cc",
        Adapter::OpenList,
    ),
    site(
        "duolan.mzk",
        "橘子资源库",
        "https://mnt.mzk.cx",
        Adapter::OpenList,
    ),
    site(
        "duolan.bakadax",
        "达の资源站",
        "https://file.bakadax.top",
        Adapter::OpenListIndex,
    ),
    site(
        "duolan.mikiacg",
        "米洛次元",
        "https://drive.mikiacg.vip",
        Adapter::OpenListIndex,
    ),
    site(
        "duolan.mmpan",
        "喵喵盘",
        "https://pan.mmpan.top",
        Adapter::OpenList,
    ),
    site(
        "duolan.dianmiao",
        "电喵科技",
        "https://pan.110014.xyz",
        Adapter::OpenListIndex,
    ),
    site(
        "duolan.ciyuanw",
        "次元W社区",
        "https://0w01.top",
        Adapter::WordPressRest,
    ),
    site(
        "duolan.acggw",
        "ACG港湾",
        "https://www.acggw.me",
        Adapter::WordPress,
    ),
    // The multi-view entry `coklw.net` now redirects here. Use the canonical
    // host once so the same WordPress search is not registered twice.
    site(
        "duolan.moeatlas",
        "快乐屋洛丽塔",
        "https://moeatlas.xyz",
        Adapter::WordPressRest,
    ),
    site(
        "duolan.reimu",
        "灵梦御所",
        "https://blog.reimu.net",
        Adapter::WordPress,
    ),
    site(
        "duolan.hacg",
        "琉璃神社",
        "https://cdn.hacg.me/wp/",
        Adapter::WordPress,
    ),
    site(
        "duolan.mikuclub",
        "初音社",
        "https://www.mikuclub.win",
        Adapter::WordPressRest,
    ),
    // Public search remains anonymous, but Cloudreve v3 returns business code
    // 40007 for file downloads, so expose the login gate without a direct resolver.
    site_with_tags(
        "duolan.lspfls",
        "老色批",
        "https://lspfls.xyz",
        &["多览", "Login", "DetailPage"],
        Adapter::WordPress,
    ),
    // NekoGAL moved from WordPress to Next.js card markup; the site contract
    // remains an anonymous `?s=` search with same-origin `/archives/...` links.
    site_with_tags(
        "duolan.nekogal",
        "NekoGAL",
        "https://www.nekogal.com",
        &["多览", "DetailPage"],
        Adapter::NekoGal,
    ),
];

pub(crate) fn uses_directory_index(id: &str) -> bool {
    SITES
        .iter()
        .any(|site| site.descriptor.id == id && matches!(site.adapter, Adapter::OpenListIndex))
}

fn search_wordpress_rest(
    descriptor: SourceDescriptor,
    base_url: &str,
    query: &str,
    context: &SearchContext<'_>,
) -> SourceSearchResult {
    let endpoint = format!(
        "{}/wp-json/wp/v2/search?search={}&per_page=20&subtype=post",
        base_url.trim_end_matches('/'),
        encode_query_value(query.trim())
    );
    timed(descriptor, || {
        let response = send(context, HttpRequest::get(endpoint))?;
        ensure_ok(&response)?;
        let json = json_body(&response)?;
        let entries = json
            .as_array()
            .ok_or_else(|| shape("源站接口 返回异常：缺少数组"))?;
        let base_origin = origin_of(base_url);
        let mut items = Vec::new();
        for entry in entries {
            let title = entry
                .get("title")
                .and_then(|value| value.as_str())
                .map(decode_html_text)
                .unwrap_or_default();
            let url = entry
                .get("url")
                .and_then(|value| value.as_str())
                .map(decode_html_text)
                .unwrap_or_default();
            if title.is_empty()
                || url.is_empty()
                || !title_matches(&title, query)
                || base_origin
                    .as_ref()
                    .is_some_and(|origin| origin_of(&url).as_ref() != Some(origin))
            {
                continue;
            }
            items.push(SearchItem::new(title, url));
        }
        Ok(unique_items(items))
    })
}

pub fn sources() -> Vec<Arc<DynamicSource>> {
    static SOURCES: OnceLock<Vec<Arc<DynamicSource>>> = OnceLock::new();
    SOURCES
        .get_or_init(|| {
            SITES
                .iter()
                .filter(|site| !is_openlist_alias(site.descriptor.home))
                .map(|site| {
                    let descriptor = site.descriptor;
                    let adapter = site.adapter;
                    Arc::new(DynamicSource {
                        descriptor: DynamicSourceDescriptor {
                            id: descriptor.id.into(),
                            upstream_id: descriptor.upstream_id.into(),
                            name: descriptor.name.into(),
                            color: descriptor.color.into(),
                            tags: descriptor.tags.iter().map(|tag| (*tag).into()).collect(),
                            magic: descriptor.magic,
                            kind: descriptor.kind,
                            protocol: descriptor.protocol,
                            state: descriptor.state,
                            state_reason: None,
                            home: descriptor.home.into(),
                            requires_config: false,
                        },
                        search: Arc::new(move |query, context| match adapter {
                            Adapter::OpenListIndex => openlist_index::search_index(
                                descriptor,
                                descriptor.home,
                                "/",
                                query,
                                context,
                            ),
                            Adapter::OpenList => openlist_fs::search_fs(
                                descriptor,
                                &format!("{}/api/fs/search", descriptor.home),
                                descriptor.home,
                                "/",
                                None,
                                query,
                                context,
                            ),
                            Adapter::WordPress => {
                                let timeout = (descriptor.id == "duolan.hacg")
                                    .then_some(Duration::from_secs(HACG_TIMEOUT_SECONDS));
                                wordpress::search_wordpress(
                                    descriptor,
                                    descriptor.home,
                                    query,
                                    context,
                                    timeout,
                                )
                            }
                            Adapter::WordPressRest => {
                                search_wordpress_rest(descriptor, descriptor.home, query, context)
                            }
                            Adapter::Shionlib => {
                                duolan_catalogs::search_shionlib(descriptor, query, context)
                            }
                            Adapter::Cloudreve => {
                                duolan_catalogs::search_nekogal_cloud(descriptor, query, context)
                            }
                            Adapter::NekoGal => {
                                duolan_catalogs::search_nekogal_site(descriptor, query, context)
                            }
                            Adapter::Xinhuan => xinhuan::search(descriptor, query, context),
                        }),
                    })
                })
                .collect()
        })
        .clone()
}

fn is_openlist_alias(home: &str) -> bool {
    host_of(home).is_some_and(|host| {
        let host = host.strip_prefix("www.").unwrap_or(&host);
        OPENLIST_ALIASES.iter().any(|(alias, _)| *alias == host)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::context::{SearchConfig, SearchContext};
    use crate::resource_search::transport::{CannedTransport, HttpResponse};
    use crate::resource_search::types::SearchItem;

    #[test]
    fn site_list_keeps_vikacg_in_the_upstream_adapter_only() {
        assert!(!sources()
            .iter()
            .any(|source| source.descriptor.home.contains("vikacg")));
    }

    #[test]
    fn openlist_aliases_are_not_registered_as_duplicate_sources() {
        let sources = sources();
        for (alias, owner) in OPENLIST_ALIASES {
            assert!(
                sources.iter().all(|source| host_of(&source.descriptor.home)
                    .map_or(true, |host| {
                        host.strip_prefix("www.").unwrap_or(&host) != *alias
                    })),
                "OpenList alias {alias} must stay owned by {owner}"
            );
            assert!(
                crate::resource_search::sources::find(owner).is_some(),
                "missing canonical source {owner}"
            );
        }
    }

    #[test]
    fn additional_sites_execute_the_observed_protocol_with_their_own_identity() {
        let transport = CannedTransport::new().with_response(
            "https://www.nekogal.com/?s=CLANNAD", HttpResponse {
                status: 200, final_url: "https://www.nekogal.com/?s=CLANNAD".into(),
                content_type: "text/html".into(),
                body: r#"<article class="card"><a class="card-link" href="/archives/46" aria-label="【PC游戏/模拟器/汉化】CLANNAD"><div class="card-body"><span class="card-edition">PC游戏/模拟器/汉化</span><h3><mark class="search-hl">CLANNAD</mark></h3></div></a></article>"#.into(),
            },
        );
        let config = SearchConfig::default();
        let sources = sources();
        let mmpan = sources
            .iter()
            .find(|source| source.descriptor.id == "duolan.mmpan")
            .unwrap();
        assert_eq!(mmpan.descriptor.home, "https://pan.mmpan.top");
        assert_eq!(mmpan.descriptor.protocol, SourceProtocol::OpenListFs);
        let xinhuan = sources
            .iter()
            .find(|source| source.descriptor.id == "duolan.xinhuan")
            .unwrap();
        assert_eq!(xinhuan.descriptor.home, "https://neohent.ai");
        assert!(xinhuan
            .descriptor
            .tags
            .iter()
            .any(|tag| *tag == "Login"));
        assert_eq!(xinhuan.descriptor.protocol, SourceProtocol::JsonApi);
        assert_eq!(
            sources
                .iter()
                .find(|source| source.descriptor.id == "duolan.acgcbk")
                .unwrap()
                .descriptor
                .name,
            "ACGCBK（部分详情需登录）"
        );
        let lspfls = sources
            .iter()
            .find(|source| source.descriptor.id == "duolan.lspfls")
            .unwrap();
        assert!(lspfls
            .descriptor
            .tags
            .iter()
            .any(|tag| *tag == "Login"));
        assert!(lspfls
            .descriptor
            .tags
            .iter()
            .any(|tag| *tag == "DetailPage"));
        let source = sources
            .into_iter()
            .find(|source| source.descriptor.id == "duolan.nekogal")
            .unwrap();
        assert_eq!(source.descriptor.protocol, SourceProtocol::HtmlRegex);
        let result = (source.search)("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(result.source_id, "duolan.nekogal");
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "【PC游戏/模拟器/汉化】CLANNAD",
                "https://www.nekogal.com/archives/46"
            )]
        );
    }

    #[test]
    fn ciyuanw_uses_its_wordpress_rest_search_and_filters_titles() {
        let endpoint =
            "https://0w01.top/wp-json/wp/v2/search?search=CLANNAD&per_page=20&subtype=post";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "application/json".into(),
                body: r#"[
                    {"id":108839,"title":"Clannad side stories","url":"https://0w01.top/108839.html"},
                    {"id":1,"title":"Unrelated post","url":"https://0w01.top/1.html"}
                ]"#
                .into(),
            },
        );
        let config = SearchConfig::default();
        let source = sources()
            .into_iter()
            .find(|source| source.descriptor.id == "duolan.ciyuanw")
            .unwrap();
        assert_eq!(source.descriptor.home, "https://0w01.top");

        let result = (source.search)("CLANNAD", &SearchContext::new(&transport, &config));

        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "Clannad side stories",
                "https://0w01.top/108839.html"
            )]
        );
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, endpoint);
    }

    #[test]
    fn mikuclub_uses_public_search_instead_of_the_broken_legacy_redirect() {
        let endpoint =
            "https://www.mikuclub.win/wp-json/wp/v2/search?search=CLANNAD&per_page=20&subtype=post";
        let transport = CannedTransport::new().with_response(
            endpoint,
            HttpResponse {
                status: 200,
                final_url: endpoint.into(),
                content_type: "application/json".into(),
                body: r#"[{"title":"CLANNAD 中文版","url":"https://www.mikuclub.win/3149483"}]"#
                    .into(),
            },
        );
        let source = sources()
            .into_iter()
            .find(|source| source.descriptor.id == "duolan.mikuclub")
            .unwrap();
        let config = SearchConfig::default();
        let result = (source.search)("CLANNAD", &SearchContext::new(&transport, &config));
        assert_eq!(
            result.items,
            vec![SearchItem::new(
                "CLANNAD 中文版",
                "https://www.mikuclub.win/3149483"
            )]
        );
    }

    #[test]
    fn hacg_sets_source_timeout_without_changing_other_wordpress_sources() {
        let hacg_url = "https://cdn.hacg.me/wp/?s=ATRI";
        let acg_url = "https://www.acggw.me/?s=ATRI";
        let transport = CannedTransport::new()
            .with_response(
                hacg_url,
                HttpResponse {
                    status: 200,
                    final_url: hacg_url.into(),
                    content_type: "text/html".into(),
                    body: r#"<h1 class="entry-title"><a href="https://cdn.hacg.me/wp/78752.html">ATRI</a></h1>"#
                        .into(),
                },
            )
            .with_response(
                acg_url,
                HttpResponse {
                    status: 200,
                    final_url: acg_url.into(),
                    content_type: "text/html".into(),
                    body: r#"<h3 class="item-title"><a href="https://www.acggw.me/123.html">ATRI</a></h3>"#
                        .into(),
                },
            );
        let sources = sources();
        let hacg = sources
            .iter()
            .find(|source| source.descriptor.id == "duolan.hacg")
            .unwrap();
        let acg = sources
            .iter()
            .find(|source| source.descriptor.id == "duolan.acggw")
            .unwrap();
        let config = SearchConfig::default();

        let hacg_result = (hacg.search)("ATRI", &SearchContext::new(&transport, &config));
        let acg_result = (acg.search)("ATRI", &SearchContext::new(&transport, &config));

        assert_eq!(hacg_result.items.len(), 1);
        assert_eq!(acg_result.items.len(), 1);
        let requests = transport.requests.lock().unwrap();
        assert_eq!(
            requests[0].timeout,
            Some(Duration::from_secs(HACG_TIMEOUT_SECONDS))
        );
        assert_eq!(requests[1].timeout, None);
    }
}
