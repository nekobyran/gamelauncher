//! Shared game-title normalisation, matching and result filtering.
//!
//! Titles arrive from search APIs, archive listings and OpenList directories.
//! They differ in casing, full-width characters, decoration and platform
//! suffixes. The same helper is used by the synchronous search API, progressive
//! jobs and the headless AstrBot command so those paths cannot disagree.

use crate::resource_search::types::{SearchItem, SourceOutcome, SourceSearchResult};
use regex::Regex;
use std::sync::OnceLock;

/// A conservative match classification. Lower classes sort first.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct MatchRank {
    pub class: u8,
    pub distance: usize,
}

impl MatchRank {
    const EXACT: u8 = 0;
    const PREFIX: u8 = 1;
    const CONTAINS: u8 = 2;

    fn new(class: u8, distance: usize) -> Self {
        Self { class, distance }
    }
}

#[derive(Clone, Debug)]
struct Query {
    key: String,
    tokens: Vec<String>,
    ascii_only: bool,
    media_oriented: bool,
}

#[derive(Clone, Debug, Default)]
struct NormalizedTitle {
    key: String,
    tokens: Vec<String>,
}

/// Preprocesses aliases once for matching many result titles.
#[derive(Clone, Debug, Default)]
pub struct TitleMatcher {
    queries: Vec<Query>,
}

impl TitleMatcher {
    pub fn new<'a>(queries: impl IntoIterator<Item = &'a str>) -> Self {
        let queries = queries
            .into_iter()
            .filter_map(|query| {
                let normalized = normalize_title(query.trim());
                if normalized.key.is_empty() {
                    return None;
                }
                Some(Query {
                    ascii_only: normalized
                        .key
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric()),
                    media_oriented: is_media_title(query),
                    key: normalized.key,
                    tokens: normalized.tokens,
                })
            })
            .collect();
        Self { queries }
    }

    pub fn matches_any(&self, title: &str) -> bool {
        self.best_rank(title).is_some()
    }

    pub fn best_rank(&self, title: &str) -> Option<MatchRank> {
        let normalized = normalize_title(title);
        if normalized.key.is_empty() {
            return None;
        }
        let exact = self
            .queries
            .iter()
            .any(|query| query.key == normalized.key);
        if !exact
            && self.queries.iter().all(|query| !query.media_oriented)
            && is_media_title(title)
        {
            return None;
        }
        self.queries
            .iter()
            .filter_map(|query| rank_query(query, &normalized))
            .min()
    }
}

/// Stable grouping key. Only platform-only bracket groups and archive extensions
/// are removed. Subtitles and edition labels such as `-My Dear Moments-`,
/// `汉化版`, `初回限定版` and `FD` remain identity-bearing, so titles from
/// different releases never collapse into one group.
pub fn title_key(title: &str) -> String {
    normalize_title(title).key
}

pub fn title_matches(title: &str, query: &str) -> bool {
    TitleMatcher::new([query]).matches_any(title)
}

/// Shared title-side media classification for every launcher search path.
///
/// A media marker is rejected only for an ordinary game query. The matcher
/// keeps the result when the query itself asks for media or when the complete
/// normalised title is the exact query, so legitimate game titles containing
/// those words remain reachable.
pub fn is_media_title(title: &str) -> bool {
    static MEDIA_TITLE: OnceLock<Regex> = OnceLock::new();
    let pattern = MEDIA_TITLE.get_or_init(|| {
        Regex::new(
            r"(?i)漫画|漫畫|同人志|同人誌|画集|畫集|插画|插畫|壁纸|壁紙|原声|原聲|音乐|音樂|专辑|專輯|歌曲|动画|動畫|动漫|動漫|剧场版|劇場版|コスプレ|\b(?:cosplayer|cosplay|coser|cos|comic|manga|artbook|illustrations?|soundtrack|ost|album|anime)\b",
        )
        .expect("media title pattern")
    });
    let folded: String = title
        .chars()
        .map(fold_width)
        .flat_map(char::to_lowercase)
        .collect();
    pattern.is_match(&folded)
}

/// Apply the shared matcher to one source answer without discarding diagnostics.
///
/// `elapsed_ms`, errors and machine error codes stay untouched. An `Ok` answer
/// whose items were all rejected becomes `Empty`, and every reported count is
/// the filtered item count.
pub fn filter_source_result(
    result: &SourceSearchResult,
    matcher: &TitleMatcher,
) -> SourceSearchResult {
    let items: Vec<SearchItem> = result
        .items
        .iter()
        .filter(|item| matcher.matches_any(&item.name))
        .cloned()
        .collect();
    let outcome = if items.is_empty() && result.outcome == SourceOutcome::Ok {
        SourceOutcome::Empty
    } else {
        result.outcome
    };
    SourceSearchResult {
        source_id: result.source_id.clone(),
        name: result.name.clone(),
        outcome,
        count: items.len(),
        items,
        error: result.error.clone(),
        error_code: result.error_code,
        elapsed_ms: result.elapsed_ms,
    }
}

fn rank_query(query: &Query, title: &NormalizedTitle) -> Option<MatchRank> {
    if query.key == title.key {
        return Some(MatchRank::new(MatchRank::EXACT, 0));
    }
    if query.key.chars().count() == 1 {
        return None;
    }

    if query.ascii_only {
        let start = contiguous_tokens(&title.tokens, &query.tokens)?;
        let distance = title
            .key
            .chars()
            .count()
            .saturating_sub(query.key.chars().count());
        if start == 0 {
            return Some(MatchRank::new(MatchRank::PREFIX, distance));
        }
        return Some(MatchRank::new(MatchRank::CONTAINS, start + distance));
    }

    let query_len = query.key.chars().count();
    let distance = title
        .key
        .chars()
        .count()
        .saturating_sub(query.key.chars().count());
    if title.key.starts_with(&query.key) {
        return Some(MatchRank::new(MatchRank::PREFIX, distance));
    }
    if query_len >= 3 && title.key.contains(&query.key) {
        return Some(MatchRank::new(MatchRank::CONTAINS, distance));
    }
    None
}

/// Position of a complete query token sequence inside a title. Requiring every
/// ASCII token avoids matching a short acronym inside an unrelated word.
fn contiguous_tokens(title: &[String], query: &[String]) -> Option<usize> {
    if query.is_empty() || query.len() > title.len() {
        return None;
    }
    title
        .windows(query.len())
        .position(|window| window == query)
}

fn normalize_title(title: &str) -> NormalizedTitle {
    let text = strip_archive_extension(&strip_platform_groups(title));
    let mut key = String::new();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut script = 0_u8;
    for character in text.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() {
            let next_script = if is_cjk_character(character) { 2 } else { 1 };
            if !token.is_empty() && next_script != script {
                tokens.push(std::mem::take(&mut token));
            }
            script = next_script;
            key.push(character);
            token.push(character);
        } else if !token.is_empty() {
            tokens.push(std::mem::take(&mut token));
            script = 0;
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    NormalizedTitle { key, tokens }
}

fn is_cjk_character(character: char) -> bool {
    matches!(
        character as u32,
        0x3040..=0x30ff | 0x31f0..=0x31ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff
            | 0xac00..=0xd7af | 0xf900..=0xfaff
    )
}

fn strip_archive_extension(text: &str) -> String {
    const SUFFIXES: &[&str] = &[
        ".tar.gz", ".tar.bz2", ".zip", ".7z", ".rar", ".tar", ".gz", ".exe", ".lzh", ".iso", ".apk",
    ];
    let lowered = text.to_lowercase();
    for suffix in SUFFIXES {
        if lowered.ends_with(suffix) {
            return text[..text.len() - suffix.len()].to_string();
        }
    }
    text.to_string()
}

/// Remove bracket groups that only name a platform (`【PC】`, `(Android)`,
/// `[Windows/PC]`). Every other group is kept so edition labels remain distinct.
fn strip_platform_groups(title: &str) -> String {
    let mut output = String::new();
    let mut platform_group: Option<(char, String)> = None;

    for character in title.chars().map(fold_width) {
        if let Some((closing, content)) = platform_group.as_mut() {
            if character == *closing {
                if !is_platform_label(content) {
                    output.push_str(content);
                }
                platform_group = None;
            } else {
                content.push(character);
            }
            continue;
        }
        if let Some(closing) = bracket_close(character) {
            platform_group = Some((closing, String::new()));
        } else {
            output.push(character);
        }
    }
    if let Some((_, content)) = platform_group {
        output.push_str(&content);
    }
    output
}

fn fold_width(character: char) -> char {
    match character {
        '\u{3000}' => ' ',
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(character as u32 - 0xfee0).unwrap_or(character),
        _ => character,
    }
}

fn bracket_close(opening: char) -> Option<char> {
    match opening {
        '[' => Some(']'),
        '(' => Some(')'),
        '<' => Some('>'),
        '【' => Some('】'),
        '（' => Some('）'),
        '〔' => Some('〕'),
        _ => None,
    }
}

fn is_platform_label(value: &str) -> bool {
    let mut labels = value
        .split(|character: char| !character.is_alphanumeric())
        .filter(|label| !label.is_empty());
    let Some(first) = labels.next() else {
        return false;
    };
    is_platform_name(first) && labels.all(is_platform_name)
}

fn is_platform_name(value: &str) -> bool {
    let value = value.to_lowercase();
    let value = value
        .strip_suffix("版")
        .or_else(|| value.strip_suffix("端"))
        .unwrap_or(&value);
    matches!(
        value,
        "pc" | "windows"
            | "win"
            | "win7"
            | "win10"
            | "win11"
            | "android"
            | "安卓"
            | "ios"
            | "mac"
            | "macos"
            | "linux"
            | "steam"
            | "switch"
            | "ns"
            | "ps4"
            | "ps5"
            | "psv"
            | "xbox"
            | "web"
            | "手机"
            | "电脑"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource_search::types::{SearchItem, SourceSearchResult};

    #[test]
    fn matching_is_conservative_across_decorations_and_scripts() {
        let matcher = TitleMatcher::new(["CLANNAD"]);
        assert!(matcher.matches_any("【PC】ＣＬＡＮＮＡＤ #1.zip"));
        assert!(matcher.matches_any("CLANNAD 汉化版"));
        assert!(!matcher.matches_any("METAL GEAR SOLID 4"));
        assert!(!matcher.matches_any("CLANNAD2"));
        assert!(!matcher.matches_any("MYCLANNAD"));
        assert!(matcher.matches_any("游戏CLANNAD汉化"));
        assert!(!matcher.matches_any("SuperClannadastic"));

        let chinese = TitleMatcher::new(["千恋万花"]);
        assert!(chinese.matches_any("千恋＊万花"));
        assert!(chinese.matches_any("汉化 千恋万花 完整版"));
        assert!(!chinese.matches_any("千恋"));

        assert!(TitleMatcher::new(["A"]).matches_any("A"));
        assert!(!TitleMatcher::new(["A"]).matches_any("A 汉化版"));
        assert!(!TitleMatcher::new(["恋"]).matches_any("千恋万花"));
        assert!(!TitleMatcher::new(["AI"]).matches_any("RAILWAYS"));
    }

    #[test]
    fn multi_word_titles_need_the_real_token_sequence() {
        let matcher = TitleMatcher::new(["Senren Banka"]);
        assert!(matcher.matches_any("Senren＊Banka 汉化版"));
        assert!(!matcher.matches_any("Banka Senren"));
        assert!(!matcher.matches_any("Senren Other Banka"));

        let longer = TitleMatcher::new(["METAL GEAR SOLID 4"]);
        assert!(longer.matches_any("METAL GEAR SOLID 4: Guns of the Patriots"));
    }

    #[test]
    fn media_markers_need_a_media_query_or_an_exact_title() {
        let matcher = TitleMatcher::new(["CLANNAD"]);
        assert!(matcher.matches_any("CLANNAD Collection"));
        assert!(!matcher.matches_any("CLANNAD Collection [COSPLAY]"));
        assert!(!matcher.matches_any("CLANNAD Collection [cos/合集]"));
        assert!(!matcher.matches_any(
            "CLANNAD Collection 团子大家族【466GB-BD-磁力链接】动漫-游戏"
        ));
        assert!(matcher.matches_any("CLANNAD Cosmic Collection"));
        assert!(matcher.matches_any("CLANNAD 含 CG 存档"));

        assert!(
            TitleMatcher::new(["CLANNAD 动画"]).matches_any("CLANNAD 动画合集")
        );
        let exact = "CLANNAD Collection 团子大家族【466GB-BD-磁力链接】动漫-游戏";
        assert!(TitleMatcher::new([exact]).matches_any(exact));
    }

    #[test]
    fn key_removes_platforms_and_extensions_but_preserves_editions() {
        assert_eq!(
            title_key("【PC】ＡＴＲＩ -My Dear Moments-.zip"),
            "atrimydearmoments"
        );
        assert_ne!(
            title_key("【PC】ＡＴＲＩ -My Dear Moments-.zip"),
            title_key("ATRI")
        );
        assert_eq!(title_key("CLANNAD [初回限定版].7z"), "clannad初回限定版");
        assert_ne!(title_key("CLANNAD 汉化版"), title_key("CLANNAD"));
        assert_ne!(title_key("CLANNAD -After Story-"), title_key("CLANNAD"));
    }

    #[test]
    fn filtering_updates_count_and_outcome_but_keeps_diagnostics() {
        let mut result = SourceSearchResult::ok(
            crate::resource_search::sources::html_regex::GALGAMEX,
            vec![
                SearchItem::new("CLANNAD", "https://example.test/clannad"),
                SearchItem::new("Unrelated", "https://example.test/other"),
            ],
            12,
        );
        result.error = Some("partial index".into());
        result.error_code = Some("index_incomplete");

        let filtered = filter_source_result(&result, &TitleMatcher::new(["CLANNAD"]));
        assert_eq!(filtered.count, 1);
        assert_eq!(filtered.outcome, SourceOutcome::Ok);
        assert_eq!(filtered.elapsed_ms, 12);
        assert_eq!(filtered.error.as_deref(), Some("partial index"));
        assert_eq!(filtered.error_code, Some("index_incomplete"));

        let empty = filter_source_result(
            &SourceSearchResult::ok(
                crate::resource_search::sources::html_regex::GALGAMEX,
                vec![SearchItem::new("Unrelated", "https://example.test/other")],
                3,
            ),
            &TitleMatcher::new(["CLANNAD"]),
        );
        assert_eq!(empty.count, 0);
        assert_eq!(empty.outcome, SourceOutcome::Empty);
    }
}
