//! Headless one-shot resource search for the AstrBot adapter.
//!
//! The positional command returns a resolved search. The AstrBot cache uses
//! `--stable <keyword>` to save candidates and `--refresh-links` with that
//! document on stdin when it needs current download addresses. On refresh
//! failure it uses `--filter-cached` to reapply the shared title filter offline.
//!
//! The command runs the same aggregate search as the launcher, filters titles
//! with the shared matcher, enriches known OpenList files and prints the AstrBot
//! document on stdout. It does not read stored credentials.

use gamelaucher_core::resource_search::context::{SearchConfig, SearchContext};
use gamelaucher_core::resource_search::html::{is_http_url, origin_of};
use gamelaucher_core::resource_search::title_match::{
    is_media_title, title_key, MatchRank, TitleMatcher,
};
use gamelaucher_core::resource_search::transport::{
    default_transport, HttpRequest, HttpResponse, HttpTransport, TransportError, TransportErrorCode,
};
use gamelaucher_core::resource_search::types::{SearchReport, SourceProtocol};
use gamelaucher_core::resource_search::{catalogue, search};
use gamelaucher_core::resource_search::{direct_download, openlist_download};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

const MAX_QUERY_CHARS: usize = 80;
const RESOLVE_BUDGET: Duration = Duration::from_secs(12);
// AstrBot's refresh deadline is 2500 ms; leave headroom for parsing and output.
const CACHED_RESOLVE_BUDGET: Duration = Duration::from_millis(1900);
// A single cached work can need multiple public API calls; AstrBot allows 7500 ms.
const SINGLE_CACHED_RESOLVE_BUDGET: Duration = Duration::from_secs(6);
const RESOLVE_REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const RESOLVE_PARALLEL: usize = 6;
const OPENLIST_NOISE_SUFFIXES: &[&str] = &[
    ".webp", ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".avif", ".svg", ".mp4", ".mkv", ".avi",
    ".mov", ".wmv", ".flv", ".webm", ".m4v", ".mp3", ".flac", ".wav", ".ogg", ".m4a", ".aac",
    ".opus", ".srt", ".ass", ".ssa", ".vtt", ".sub", ".idx", ".txt", ".nfo",
];

#[derive(Deserialize, Serialize)]
struct SearchDocument {
    query: String,
    matches: Vec<TitleMatch>,
}

#[derive(Deserialize, Serialize)]
struct TitleMatch {
    title: String,
    links: Vec<ResultLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_index: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ResultLink {
    source: String,
    url: String,
    #[serde(default)]
    direct: bool,
    #[serde(default)]
    openlist: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source_id: String,
    #[serde(default, rename = "refreshable")]
    resolvable: bool,
}

struct MatchGroup {
    title: String,
    rank: MatchRank,
    title_cost: (usize, usize),
    links: Vec<ResultLink>,
    urls: HashSet<String>,
    first_seen: usize,
}

struct LinkResolutionJob {
    group_index: usize,
    source_id: String,
    url: String,
    source: String,
    openlist: bool,
}

struct DownloadTransport<'a> {
    transport: &'a dyn HttpTransport,
    deadline: Instant,
}

impl HttpTransport for DownloadTransport<'_> {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(TransportError::new(
                TransportErrorCode::Timeout,
                "link refresh timed out",
            ));
        }
        let timeout = request.timeout.unwrap_or(RESOLVE_REQUEST_TIMEOUT);
        self.transport
            .send(&request.clone().with_timeout(timeout.min(remaining)))
    }
}

enum Command {
    Search { query: String, stable: bool },
    Refresh,
    FilterCached,
}

fn main() {
    let started = Instant::now();
    let command = match cli_command(env::args_os().skip(1).collect()) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };

    let config = SearchConfig::default();
    let transport = default_transport();
    let document = match command {
        Command::Search { query, stable } => {
            let report = search(&query, None, &config, transport, config.max_parallel);
            let mut document = build_document(query, &report, &config);
            retain_stable_download_paths(&mut document.matches, &config);
            if !stable {
                document.matches =
                    enrich_links(document.matches, &config, transport, RESOLVE_BUDGET);
            }
            document
        }
        Command::Refresh => {
            let mut document: SearchDocument = match serde_json::from_reader(io::stdin().lock()) {
                Ok(document) => document,
                Err(_) => {
                    eprintln!("cannot read stable resource search document");
                    std::process::exit(2);
                }
            };
            let budget = cached_resolve_budget(&document.matches);
            preserve_original_indexes(&mut document.matches);
            retain_game_titles(&mut document);
            retain_stable_download_paths(&mut document.matches, &config);
            document.matches = enrich_links(
                document.matches,
                &config,
                transport,
                budget.saturating_sub(started.elapsed()),
            );
            document
        }
        Command::FilterCached => {
            let mut document: SearchDocument = match serde_json::from_reader(io::stdin().lock()) {
                Ok(document) => document,
                Err(_) => {
                    eprintln!("cannot read stable resource search document");
                    std::process::exit(2);
                }
            };
            preserve_original_indexes(&mut document.matches);
            retain_game_titles(&mut document);
            document
        }
    };
    let encoded = match serde_json::to_string(&document) {
        Ok(encoded) => encoded,
        Err(error) => {
            eprintln!("cannot encode resource search result: {error}");
            std::process::exit(1);
        }
    };

    let mut stdout = io::stdout().lock();
    if let Err(error) = writeln!(stdout, "{encoded}") {
        if error.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("cannot write resource search result: {error}");
            std::process::exit(1);
        }
    }
}

fn cached_resolve_budget(matches: &[TitleMatch]) -> Duration {
    if matches.len() == 1 {
        SINGLE_CACHED_RESOLVE_BUDGET
    } else {
        CACHED_RESOLVE_BUDGET
    }
}

fn preserve_original_indexes(matches: &mut [TitleMatch]) {
    for (index, group) in matches.iter_mut().enumerate() {
        group.original_index.get_or_insert(index);
    }
}

fn cli_command(arguments: Vec<OsString>) -> Result<Command, &'static str> {
    let (raw, stable) = match arguments.as_slice() {
        [flag] if flag.as_os_str() == "--refresh-links" => return Ok(Command::Refresh),
        [flag] if flag.as_os_str() == "--filter-cached" => return Ok(Command::FilterCached),
        [keyword] => (keyword, false),
        [flag, keyword] if flag.as_os_str() == "--stable" => (keyword, true),
        _ => {
            return Err(
                "usage: gamelauncher-resource-search [--stable] <keyword> | --refresh-links | --filter-cached",
            )
        }
    };
    let keyword = raw.to_str().ok_or("keyword must be valid UTF-8")?;
    let query: String = keyword.trim().chars().take(MAX_QUERY_CHARS).collect();
    if query.is_empty() {
        return Err("keyword must not be empty");
    }
    Ok(Command::Search { query, stable })
}

fn build_document(query: String, report: &SearchReport, config: &SearchConfig) -> SearchDocument {
    let matcher = TitleMatcher::new([query.as_str()]);
    let sources = catalogue(config);
    let openlist_sources: HashSet<String> = sources
        .iter()
        .filter(|source| source.protocol() == SourceProtocol::OpenListFs)
        .map(|source| source.id().to_string())
        .collect();
    let openlist_homes: HashMap<String, String> = sources
        .iter()
        .filter(|source| source.protocol() == SourceProtocol::OpenListFs)
        .map(|source| (source.id().to_string(), source.home().to_string()))
        .collect();
    let mut groups = Vec::new();
    let mut group_indexes = HashMap::new();

    for source in &report.results {
        let source_name = if source.name.trim().is_empty() {
            source.source_id.as_str()
        } else {
            source.name.trim()
        };
        for item in &source.items {
            let title = item.name.trim();
            let url = item.url.trim();
            if title.is_empty() || !is_http_url(url) {
                continue;
            }
            let Some(rank) = matcher.best_rank(title) else {
                continue;
            };
            if !is_game_title(title, url, &query, &matcher) {
                continue;
            }
            let key = title_key(title);
            if key.is_empty() {
                continue;
            }

            let index = match group_indexes.get(&key) {
                Some(index) => *index,
                None => {
                    let index = groups.len();
                    group_indexes.insert(key, index);
                    groups.push(MatchGroup {
                        title: title.to_string(),
                        rank,
                        title_cost: title_cost(title),
                        links: Vec::new(),
                        urls: HashSet::new(),
                        first_seen: index,
                    });
                    index
                }
            };
            let group = &mut groups[index];
            let candidate_cost = title_cost(title);
            if candidate_cost < group.title_cost {
                group.title = title.to_string();
                group.title_cost = candidate_cost;
            }
            if group.urls.insert(url.to_string()) {
                let openlist_source_id = openlist_download::source_for_url(url, &sources)
                    .map(|handle| handle.id().to_string())
                    .or_else(|| {
                        openlist_sources
                            .contains(&source.source_id)
                            .then(|| source.source_id.clone())
                    });
                let openlist = openlist_source_id.is_some();
                let is_directory = item.is_directory == Some(true);
                let browser_verify = item.tags.iter().any(|tag| tag == "需要网页验证");
                if openlist && is_non_game_openlist_file(title, url, is_directory) {
                    continue;
                }
                let download_page =
                    direct_download::is_public_download_page(&source.source_id, url);
                let direct = !is_directory
                    && !browser_verify
                    && ((!download_page && has_direct_tag(&item.tags))
                        || openlist_source_id.as_deref().is_some_and(|source_id| {
                            openlist_route_is_direct(url, source_id, &openlist_homes)
                        })
                        || (!openlist && !download_page && looks_like_file_url(url)));
                group.links.push(ResultLink {
                    source: result_source_label(source_name, &item.tags, browser_verify),
                    url: url.to_string(),
                    direct,
                    openlist,
                    source_id: openlist_source_id.unwrap_or_else(|| source.source_id.clone()),
                    resolvable: (openlist || download_page)
                        && !is_directory
                        && !direct
                        && !browser_verify,
                });
            }
        }
    }

    groups.sort_by(|left, right| {
        left.rank
            .cmp(&right.rank)
            .then_with(|| right.links.len().cmp(&left.links.len()))
            .then_with(|| left.first_seen.cmp(&right.first_seen))
    });

    let matches: Vec<TitleMatch> = groups
        .into_iter()
        .filter(|group| !group.links.is_empty())
        .map(|mut group| {
            sort_links(&mut group.links);
            TitleMatch {
                title: group.title,
                links: group.links,
                original_index: None,
            }
        })
        .collect();

    SearchDocument { query, matches }
}

fn enrich_links(
    mut matches: Vec<TitleMatch>,
    config: &SearchConfig,
    transport: &'static dyn HttpTransport,
    budget: Duration,
) -> Vec<TitleMatch> {
    let mut jobs = Vec::new();
    for (group_index, group) in matches.iter().enumerate() {
        for link in &group.links {
            if link.resolvable {
                jobs.push(LinkResolutionJob {
                    group_index,
                    source_id: link.source_id.clone(),
                    url: link.url.clone(),
                    source: link.source.clone(),
                    openlist: link.openlist,
                });
            }
        }
    }
    let resolved = resolve_jobs(&jobs, config, transport, budget);
    for job in jobs {
        let Some(url) = resolved.get(&(job.source_id.clone(), job.url.clone())) else {
            continue;
        };
        let group = &mut matches[job.group_index];
        if let Some(existing) = group.links.iter_mut().find(|link| &link.url == url) {
            existing.direct = true;
            existing.openlist |= job.openlist;
            continue;
        }
        if job.openlist && is_non_game_openlist_file(&group.title, url, false) {
            continue;
        }
        group.links.push(ResultLink {
            source: job.source,
            url: url.clone(),
            direct: true,
            openlist: job.openlist,
            source_id: job.source_id,
            resolvable: false,
        });
    }
    for group in &mut matches {
        sort_links(&mut group.links);
    }
    matches
}

fn resolve_jobs(
    jobs: &[LinkResolutionJob],
    config: &SearchConfig,
    transport: &'static dyn HttpTransport,
    budget: Duration,
) -> HashMap<(String, String), String> {
    if jobs.is_empty() {
        return HashMap::new();
    }
    let requests: Vec<(String, String)> = {
        let mut seen = HashSet::new();
        jobs.iter()
            .filter_map(|job| {
                seen.insert((job.source_id.clone(), job.url.clone()))
                    .then_some((job.source_id.clone(), job.url.clone()))
            })
            .collect()
    };
    let deadline = Instant::now() + budget;
    let next = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(requests);
    let config = Arc::new(config.clone());
    let (sender, receiver) = mpsc::channel();
    let workers = RESOLVE_PARALLEL.min(requests.len());
    for _ in 0..workers {
        let (next, requests, config, sender) = (
            Arc::clone(&next),
            Arc::clone(&requests),
            Arc::clone(&config),
            sender.clone(),
        );
        std::thread::spawn(move || {
            let transport = DownloadTransport {
                transport,
                deadline,
            };
            let context = SearchContext::new(&transport, &config);
            loop {
                if Instant::now() >= deadline {
                    break;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some((source_id, url)) = requests.get(index) else {
                    break;
                };
                let Ok(download) = direct_download::resolve(source_id, url, &context) else {
                    continue;
                };
                if !is_http_url(&download.url) {
                    continue;
                }
                if sender
                    .send(((source_id.clone(), url.clone()), download.url))
                    .is_err()
                {
                    break;
                }
            }
        });
    }
    drop(sender);
    let mut resolved = HashMap::new();
    while let Ok((key, url)) =
        receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        resolved.insert(key, url);
    }
    resolved
}

fn openlist_route_is_direct(
    url: &str,
    source_id: &str,
    openlist_homes: &HashMap<String, String>,
) -> bool {
    openlist_homes
        .get(source_id)
        .is_some_and(|home| openlist_file_page(url, home).is_some())
}

fn openlist_file_page(url: &str, home: &str) -> Option<String> {
    let home = home.trim_end_matches('/');
    let home_origin = origin_of(home)?;
    let url_origin = origin_of(url)?;
    if !home_origin.eq_ignore_ascii_case(&url_origin) {
        return None;
    }
    let site_path = &home[home_origin.len()..];
    let path = url[url_origin.len()..]
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let file = path.strip_prefix(site_path)?.strip_prefix("/d/")?;
    if file.is_empty() {
        return None;
    }
    Some(format!("{home}/{file}"))
}

fn retain_stable_download_paths(matches: &mut [TitleMatch], config: &SearchConfig) {
    let homes: HashMap<String, String> = catalogue(config)
        .into_iter()
        .filter(|source| source.protocol() == SourceProtocol::OpenListFs)
        .map(|source| (source.id().to_string(), source.home().to_string()))
        .collect();
    for work in matches {
        let mut seen = HashSet::new();
        work.links.retain_mut(|link| {
            let openlist = link.openlist || homes.contains_key(&link.source_id);
            if openlist && is_non_game_openlist_file(&work.title, &link.url, false) {
                return false;
            }
            if let Some(page) = homes
                .get(&link.source_id)
                .and_then(|home| openlist_file_page(&link.url, home))
            {
                link.url = page;
                link.direct = false;
                link.resolvable = true;
            }
            if direct_download::is_public_download_page(&link.source_id, &link.url) {
                link.direct = false;
                link.resolvable = true;
            }
            seen.insert((link.source_id.clone(), link.url.clone()))
        });
    }
}

fn has_direct_tag(tags: &[String]) -> bool {
    tags.iter()
        .any(|tag| tag.eq_ignore_ascii_case("DirectLink"))
}

fn result_source_label(source_name: &str, tags: &[String], browser_verify: bool) -> String {
    if browser_verify {
        return format!("{source_name}（需网页验证）");
    }
    let mut limits = Vec::new();
    if tags
        .iter()
        .any(|tag| tag == "需要登录解锁" || tag == "Login")
    {
        limits.push("需登录");
    }
    if tags.iter().any(|tag| tag == "需积分解锁") {
        limits.push("需积分解锁");
    }
    if tags.iter().any(|tag| tag == "访问受限") {
        limits.push("访问受限");
    }
    if limits.is_empty() {
        source_name.to_string()
    } else {
        format!("{source_name}（{}）", limits.join("、"))
    }
}

fn retain_game_titles(document: &mut SearchDocument) {
    let matcher = TitleMatcher::new([document.query.as_str()]);
    for group in &mut document.matches {
        group
            .links
            .retain(|link| is_game_title(&group.title, &link.url, &document.query, &matcher));
    }
    document.matches.retain(|group| !group.links.is_empty());
}

fn is_game_title(title: &str, url: &str, query: &str, matcher: &TitleMatcher) -> bool {
    if !matcher.matches_any(title) {
        return false;
    }
    static DOUJINSHI: OnceLock<Regex> = OnceLock::new();
    let doujinshi = DOUJINSHI
        .get_or_init(|| Regex::new(r"(?i)同人[誌志]|doujinshi").expect("doujinshi pattern"));
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let path = origin_of(path).map_or(path, |origin| &path[origin.len()..]);
    let path = decode_url_path(path);
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    if doujinshi.is_match(parent) && !is_media_title(query) {
        return false;
    }
    if title_key(title) == title_key(query) {
        return true;
    }
    let mut outside = String::new();
    let mut inside = String::new();
    let mut closing = None;
    for character in title.chars() {
        if let Some(end) = closing {
            if character == end {
                closing = None;
                inside.push(' ');
            } else {
                inside.push(character);
            }
        } else if let Some(end) = match character {
            '(' => Some(')'),
            '（' => Some('）'),
            '[' => Some(']'),
            '【' => Some('】'),
            _ => None,
        } {
            closing = Some(end);
        } else {
            outside.push(character);
        }
    }
    static MEDIA_PATH: OnceLock<Regex> = OnceLock::new();
    let media_path = MEDIA_PATH.get_or_init(|| Regex::new(
        r"(?i)漫画|同人志|同人誌|画集|イラスト|画像|音楽|音声|音乐|专辑|動畫|动画|动漫|manga|doujin|comic|soundtrack|/cg/|music|album|artbook|/image"
    ).expect("media path pattern"));
    if !media_path.is_match(&path) {
        return true;
    }
    if matcher.matches_any(&inside)
        && !matcher.matches_any(&outside)
        && !is_title_metadata(&outside)
    {
        return false;
    }
    for separator in ['-', '－', '—', '_'] {
        if let Some((prefix, suffix)) = title.rsplit_once(separator) {
            if title_key(suffix) == title_key(query) && !is_title_metadata(prefix) {
                return false;
            }
        }
    }
    true
}

fn decode_url_path(value: &str) -> String {
    let mut result = Vec::with_capacity(value.len());
    let mut bytes = value.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' && bytes.len() >= 2 {
            let mut rest = bytes.clone();
            if let (Some(a), Some(b)) = (rest.next(), rest.next()) {
                if let (Some(a), Some(b)) = ((a as char).to_digit(16), (b as char).to_digit(16)) {
                    result.push((a * 16 + b) as u8);
                    bytes = rest;
                    continue;
                }
            }
        }
        result.push(byte);
    }
    String::from_utf8_lossy(&result).into_owned()
}

fn is_title_metadata(text: &str) -> bool {
    static METADATA: OnceLock<Regex> = OnceLock::new();
    METADATA.get_or_init(|| Regex::new(
        r"(?i)^(?:[\W_]|pc|windows|android|ios|switch|steam|ps[345v]|游戏|汉化|漢化|中文|简体|繁体|完整|官方|移植|硬盘|整合|珍藏|限定|版|端|v[0-9.]+)*$"
    ).expect("metadata pattern")).is_match(text)
}

fn is_non_game_openlist_file(title: &str, url: &str, is_directory: bool) -> bool {
    !is_directory
        && [title, url].iter().any(|value| {
            let path = value
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            OPENLIST_NOISE_SUFFIXES
                .iter()
                .any(|suffix| path.ends_with(suffix))
        })
}

fn looks_like_file_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    [
        ".zip", ".7z", ".rar", ".tar", ".tar.gz", ".gz", ".exe", ".lzh", ".iso", ".apk",
    ]
    .iter()
    .any(|suffix| path.ends_with(suffix))
}

fn link_priority(link: &ResultLink) -> u8 {
    match (link.openlist, link.direct) {
        (true, true) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    }
}

fn sort_links(links: &mut [ResultLink]) {
    links.sort_by(|left, right| {
        link_priority(left)
            .cmp(&link_priority(right))
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.url.cmp(&right.url))
    });
}

fn title_cost(title: &str) -> (usize, usize) {
    (
        title
            .chars()
            .filter(|character| !character.is_alphanumeric())
            .count(),
        title.chars().count(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamelaucher_core::resource_search::sources::openlist_fs::WEI_ZHI_YUNPAN;
    use gamelaucher_core::resource_search::transport::{CannedTransport, HttpResponse};
    use gamelaucher_core::resource_search::types::{
        SearchItem, SourceDescriptor, SourceKind, SourceOutcome, SourceProtocol,
        SourceSearchResult, SourceState, RESOURCE_SEARCH_SCHEMA,
    };

    fn link(url: &str, direct: bool, openlist: bool) -> ResultLink {
        ResultLink {
            source: "source".into(),
            url: url.into(),
            direct,
            openlist,
            source_id: "searchgal.wei-zhi-yunpan".into(),
            resolvable: false,
        }
    }

    #[test]
    fn link_order_is_openlist_direct_then_other_direct_then_details() {
        let mut links = vec![
            link("https://example.test/page", false, false),
            link("https://openlist.test/detail", false, true),
            link("https://example.test/file.zip", true, false),
            link("https://openlist.test/d/file.zip", true, true),
        ];
        sort_links(&mut links);
        assert_eq!(
            links
                .iter()
                .map(|link| link.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://openlist.test/d/file.zip",
                "https://example.test/file.zip",
                "https://openlist.test/detail",
                "https://example.test/page",
            ]
        );
    }

    #[test]
    fn cached_refresh_budget_tracks_group_count_and_preserves_indexes() {
        let mut matches = vec![
            TitleMatch {
                title: "CLANNAD".into(),
                links: vec![link("https://example.test/first", false, false)],
                original_index: Some(3),
            },
            TitleMatch {
                title: "CLANNAD".into(),
                links: vec![link("https://example.test/second", false, false)],
                original_index: None,
            },
        ];
        assert_eq!(cached_resolve_budget(&[]), CACHED_RESOLVE_BUDGET);
        assert_eq!(
            cached_resolve_budget(&matches[..1]),
            Duration::from_secs(6)
        );
        assert_eq!(cached_resolve_budget(&matches), CACHED_RESOLVE_BUDGET);

        preserve_original_indexes(&mut matches);
        assert_eq!(matches[0].original_index, Some(3));
        assert_eq!(matches[1].original_index, Some(1));
    }

    #[test]
    fn document_keeps_only_high_confidence_titles() {
        let descriptor = gamelaucher_core::resource_search::sources::html_regex::GALGAMEX;
        let mut result = SourceSearchResult::ok(
            descriptor,
            vec![
                SearchItem::new("CLANNAD", "https://example.test/clannad"),
                SearchItem::new("METAL GEAR SOLID 4", "https://example.test/mgs4"),
            ],
            7,
        );
        result.outcome = SourceOutcome::Ok;
        let report = SearchReport {
            schema: RESOURCE_SEARCH_SCHEMA,
            query: "CLANNAD".into(),
            total: 1,
            completed: 1,
            elapsed_ms: 7,
            results: vec![result],
        };
        let document = build_document("CLANNAD".into(), &report, &SearchConfig::default());
        assert_eq!(document.matches.len(), 1);
        assert_eq!(document.matches[0].title, "CLANNAD");
        assert_eq!(document.matches[0].links.len(), 1);
    }

    #[test]
    fn source_labels_propagate_points_and_restricted_without_marking_all_login() {
        const XINHUAN: SourceDescriptor = SourceDescriptor {
            id: "duolan.xinhuan",
            upstream_id: "Nekostar/duolan",
            name: "芯幻",
            color: "lime",
            tags: &["多览", "Login", "DetailPage"],
            magic: false,
            kind: SourceKind::Remote,
            protocol: SourceProtocol::JsonApi,
            state: SourceState::Enabled,
            state_reason: None,
            home: "https://neohent.ai",
            requires_config: false,
            explicit_only: false,
        };
        let result = SourceSearchResult::ok(
            XINHUAN,
            vec![
                SearchItem::with_tags(
                    "测试游戏",
                    "https://neohent.ai/301",
                    vec!["需积分解锁".into()],
                ),
                SearchItem::with_tags(
                    "测试游戏",
                    "https://neohent.ai/302",
                    vec!["访问受限".into()],
                ),
                SearchItem::with_tags(
                    "测试游戏",
                    "https://neohent.ai/303",
                    vec!["需要登录解锁".into()],
                ),
                SearchItem::new("测试游戏", "https://neohent.ai/304"),
            ],
            3,
        );
        let report = SearchReport {
            schema: RESOURCE_SEARCH_SCHEMA,
            query: "测试游戏".into(),
            total: 1,
            completed: 1,
            elapsed_ms: 3,
            results: vec![result],
        };
        let document = build_document("测试游戏".into(), &report, &SearchConfig::default());
        let labels: Vec<_> = document.matches[0]
            .links
            .iter()
            .map(|link| link.source.as_str())
            .collect();

        assert_eq!(labels.len(), 4);
        assert!(labels.contains(&"芯幻（需积分解锁）"));
        assert!(labels.contains(&"芯幻（访问受限）"));
        assert!(labels.contains(&"芯幻（需登录）"));
        assert!(labels.contains(&"芯幻"));
        assert_eq!(
            labels
                .iter()
                .filter(|label| label.contains("需登录"))
                .count(),
            1
        );
    }

    #[test]
    fn game_titles_exclude_media_and_ip_tags_but_keep_editions() {
        let matcher = TitleMatcher::new(["Evergreen"]);
        for title in [
            "Evergreen",
            "【PC】Evergreen 汉化版",
            "Evergreen - After Story",
            "(Evergreen) 中文版",
            "别名 (Evergreen)",
            "Evergreen Episode 1",
        ] {
            assert!(
                is_game_title(
                    title,
                    "https://example.test/games/file.zip",
                    "Evergreen",
                    &matcher
                ),
                "{title}"
            );
        }
        for title in [
            "Other Work (Evergreen)",
            "Other Work - Evergreen",
            "Evergreen 漫画合集",
            "Evergreen Original Soundtrack",
        ] {
            assert!(
                !is_game_title(
                    title,
                    "https://example.test/%E6%BC%AB%E7%94%BB/file.zip",
                    "Evergreen",
                    &matcher
                ),
                "{title}"
            );
        }
    }

    #[test]
    fn explicit_doujinshi_parent_is_excluded_unless_requested() {
        let matcher = TitleMatcher::new(["Evergreen"]);
        assert!(!is_game_title(
            "Evergreen",
            "https://example.test/%E5%90%8C%E4%BA%BA%E8%AA%8C/Evergreen.zip",
            "Evergreen",
            &matcher,
        ));
        assert!(is_game_title(
            "Evergreen",
            "https://example.test/doujin-games/Evergreen.zip",
            "Evergreen",
            &matcher,
        ));
        assert!(is_game_title(
            "Evergreen doujinshi",
            "https://example.test/doujinshi/Evergreen.zip",
            "Evergreen doujinshi",
            &TitleMatcher::new(["Evergreen doujinshi"]),
        ));
    }

    #[test]
    fn old_cached_groups_receive_the_same_game_title_filter() {
        let mut document = SearchDocument {
            query: "Evergreen".into(),
            matches: ["Evergreen", "Other Work (Evergreen)"]
                .into_iter()
                .map(|title| TitleMatch {
                    title: title.into(),
                    links: vec![link(
                        if title == "Evergreen" {
                            "https://example.test/game.zip"
                        } else {
                            "https://example.test/manga/file.zip"
                        },
                        true,
                        false,
                    )],
                    original_index: None,
                })
                .collect(),
        };
        retain_game_titles(&mut document);
        assert_eq!(document.matches.len(), 1);
        assert_eq!(document.matches[0].title, "Evergreen");
    }

    #[test]
    fn direct_url_detection_uses_file_shape_not_network_probes() {
        assert!(looks_like_file_url("https://example.test/game.7z?token=x"));
        assert!(!looks_like_file_url("https://example.test/detail/123"));
        assert!(has_direct_tag(&["DetailPage".into(), "DirectLink".into()]));
    }

    #[test]
    fn openlist_file_adds_direct_link_and_keeps_page_fallback() {
        let page = "https://www.nullcloud.top/folder/CLANNAD.zip";
        let result = SourceSearchResult::ok(
            WEI_ZHI_YUNPAN,
            vec![SearchItem::new("CLANNAD", page).with_directory(false)],
            5,
        );
        let report = SearchReport {
            schema: RESOURCE_SEARCH_SCHEMA,
            query: "CLANNAD".into(),
            total: 1,
            completed: 1,
            elapsed_ms: 5,
            results: vec![result],
        };
        let document = build_document("CLANNAD".into(), &report, &SearchConfig::default());
        assert!(!document.matches[0].links[0].direct);
        assert!(document.matches[0].links[0].openlist);

        let transport = CannedTransport::new().with_response(
            "https://www.nullcloud.top/api/fs/get",
            HttpResponse {
                status: 200,
                final_url: "https://www.nullcloud.top/api/fs/get".into(),
                content_type: "application/json".into(),
                body: r#"{"code":200,"data":{"name":"CLANNAD.zip","is_dir":false,"size":17,"raw_url":"https://download.test/CLANNAD.zip?sign=test"}}"#.into(),
            },
        );
        let enriched = enrich_links(
            document.matches,
            &SearchConfig::default(),
            Box::leak(Box::new(transport)),
            RESOLVE_BUDGET,
        );
        let links = &enriched[0].links;
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].url, "https://download.test/CLANNAD.zip?sign=test");
        assert!(links[0].direct && links[0].openlist);
        assert_eq!(links[1].url, page);
        assert!(!links[1].direct && links[1].openlist);
    }

    #[test]
    fn openlist_direct_route_respects_the_site_mount_path() {
        let homes = HashMap::from([(
            "searchgal.test".to_string(),
            "https://openlist.test/openlist/".to_string(),
        )]);
        assert!(openlist_route_is_direct(
            "https://openlist.test/openlist/d/game.zip?sign=x",
            "searchgal.test",
            &homes,
        ));
        assert!(!openlist_route_is_direct(
            "https://openlist.test/openlist/folder/game.zip",
            "searchgal.test",
            &homes,
        ));
        assert!(!openlist_route_is_direct(
            "https://openlist.test/d/game.zip",
            "searchgal.test",
            &homes,
        ));
    }

    #[test]
    fn cached_shinnku_page_refreshes_to_the_public_file() {
        let original = "https://www.shinnku.com/files/shinnku/CLANNAD.rar";
        let file = "https://zd.shinnku.top/file/CLANNAD.rar";
        let config = SearchConfig::default();
        for was_direct in [false, true] {
            let mut candidate = link(original, was_direct, false);
            candidate.source_id = "searchgal.zhen-hong-xiaozhan".into();
            let mut matches = vec![TitleMatch {
                title: "CLANNAD".into(),
                links: vec![candidate],
                original_index: None,
            }];
            retain_stable_download_paths(&mut matches, &config);
            assert!(!matches[0].links[0].direct);
            assert!(matches[0].links[0].resolvable);
            let transport = CannedTransport::new().with_response(
                original,
                HttpResponse {
                    status: 200,
                    final_url: original.into(),
                    content_type: "text/html".into(),
                    body: format!("<a href='{file}'><span>点击此处下载</span></a>"),
                },
            );
            let resolved = enrich_links(
                matches,
                &config,
                Box::leak(Box::new(transport)),
                CACHED_RESOLVE_BUDGET,
            );
            assert_eq!(resolved[0].links.len(), 2);
            assert_eq!(resolved[0].links[0].url, file);
            assert!(resolved[0].links[0].direct && !resolved[0].links[0].openlist);
            assert_eq!(resolved[0].links[1].url, original);
            assert!(!resolved[0].links[1].direct);
        }
    }

    #[test]
    fn link_resolution_returns_at_job_deadline_even_if_transport_blocks() {
        struct SlowTransport(std::sync::atomic::AtomicBool);
        impl HttpTransport for SlowTransport {
            fn send(&self, _: &HttpRequest) -> Result<HttpResponse, TransportError> {
                self.0.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(400));
                Err(TransportError::new(TransportErrorCode::Timeout, "slow"))
            }
        }
        let jobs = vec![LinkResolutionJob {
            group_index: 0,
            source_id: "searchgal.wei-zhi-yunpan".into(),
            url: "https://www.nullcloud.top/folder/game.zip".into(),
            source: "source".into(),
            openlist: true,
        }];
        let started = Instant::now();
        let transport = Box::leak(Box::new(SlowTransport(std::sync::atomic::AtomicBool::new(
            false,
        ))));
        resolve_jobs(
            &jobs,
            &SearchConfig::default(),
            transport,
            Duration::from_millis(100),
        );
        assert!(transport.0.load(Ordering::SeqCst));
        assert!(started.elapsed() < Duration::from_millis(300));
    }
}
