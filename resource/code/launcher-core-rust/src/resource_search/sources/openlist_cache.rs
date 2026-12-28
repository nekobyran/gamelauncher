//! Disk cache of public OpenList directory listings.
//!
//! Only a listing the site answered with `code: 200` for a host that carries no
//! browser session is written, and only the name and directory flag of each
//! entry is kept. Passwords, user agents and cookies never reach this file.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How long a listing stays usable, both in memory and on disk.
pub(super) const TTL: Duration = Duration::from_secs(600);

const SCHEMA: &str = "gamelaucher.openlist-directory-cache/v0.1";

/// One directory entry as the walk sees it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub name: String,
    #[serde(default)]
    pub is_dir: bool,
}

/// One listing of one directory page. This is also the stored shape.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CachedPage {
    pub path: String,
    pub page: u64,
    pub total: usize,
    /// When the request that produced this page was issued.
    pub read_at: SystemTime,
    pub entries: Vec<Entry>,
}

impl CachedPage {
    pub(super) fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.read_at)
            .unwrap_or(TTL)
    }
}

#[derive(Serialize, Deserialize)]
struct DiskFile {
    schema: String,
    base: String,
    pages: Vec<CachedPage>,
}

/// Two searches of the same source merge into one file, so the later write
/// keeps the pages the other one just read.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn cache_path(directory: &Path, source_id: &str) -> PathBuf {
    directory.join(format!("{source_id}.json"))
}

/// Reads the pages of `base` this source stored and drops the expired ones.
pub(super) fn load(directory: &Path, source_id: &str, base: &str) -> Vec<CachedPage> {
    let Ok(text) = fs::read_to_string(cache_path(directory, source_id)) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_str::<DiskFile>(&text) else {
        return Vec::new();
    };
    if file.schema != SCHEMA || file.base != base {
        return Vec::new();
    }
    file.pages
        .into_iter()
        // A read time in the future is not fresh: it is a clock that moved
        // backwards or a file that was edited, and the page is re-read.
        .filter(|page| {
            SystemTime::now()
                .duration_since(page.read_at)
                .ok()
                .is_some_and(|age| age < TTL)
        })
        .collect()
}

/// Merges the pages this search read into the stored ones and replaces the file
/// in one rename. A page already stored with a later read is kept.
pub(super) fn save(directory: &Path, source_id: &str, base: &str, fresh: &[CachedPage]) {
    if fresh.is_empty() {
        return;
    }
    let _guard = WRITE_LOCK.lock().expect("openlist cache write lock");
    let mut pages: BTreeMap<(String, u64), CachedPage> = BTreeMap::new();
    for page in load(directory, source_id, base) {
        pages.insert((page.path.clone(), page.page), page);
    }
    for page in fresh {
        let key = (page.path.clone(), page.page);
        match pages.get(&key) {
            Some(stored) if stored.read_at >= page.read_at => {}
            _ => {
                pages.insert(key, page.clone());
            }
        }
    }
    let document = DiskFile {
        schema: SCHEMA.to_string(),
        base: base.to_string(),
        pages: pages.into_values().collect(),
    };
    let Ok(text) = serde_json::to_string(&document) else {
        return;
    };
    if fs::create_dir_all(directory).is_err() {
        return;
    }
    let target = cache_path(directory, source_id);
    let temporary = directory.join(format!("{source_id}.json.tmp"));
    if fs::write(&temporary, text).is_err() {
        let _ = fs::remove_file(&temporary);
        return;
    }
    if fs::rename(&temporary, &target).is_err() {
        let _ = fs::remove_file(&temporary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::UNIX_EPOCH;

    fn scratch_directory(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        std::env::temp_dir().join(format!(
            "gamelaucher-openlist-cache-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn page(path: &str, total: usize) -> CachedPage {
        CachedPage {
            path: path.to_string(),
            page: 1,
            total,
            read_at: SystemTime::now(),
            entries: vec![Entry {
                name: format!("{path}.7z"),
                is_dir: false,
            }],
        }
    }

    #[test]
    fn a_later_save_keeps_the_pages_an_earlier_search_stored() {
        let directory = scratch_directory("merge");
        save(&directory, "source", "https://merge.test", &[page("/", 1)]);
        save(
            &directory,
            "source",
            "https://merge.test",
            &[page("/Other", 1)],
        );
        let mut paths: Vec<String> = load(&directory, "source", "https://merge.test")
            .into_iter()
            .map(|page| page.path)
            .collect();
        paths.sort();
        assert_eq!(paths, vec!["/".to_string(), "/Other".to_string()]);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn expired_or_foreign_pages_are_not_loaded() {
        let directory = scratch_directory("expired");
        let mut stale = page("/", 1);
        stale.read_at = SystemTime::now()
            .checked_sub(TTL + Duration::from_secs(60))
            .expect("a past instant");
        save(&directory, "source", "https://expired.test", &[stale]);
        assert!(load(&directory, "source", "https://expired.test").is_empty());
        assert!(load(&directory, "source", "https://other.test").is_empty());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_older_page_saved_later_keeps_the_newer_content() {
        let directory = scratch_directory("order");
        let base = "https://order.test";
        let now = SystemTime::now();
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .expect("after the epoch")
            .as_secs();
        // One second, two different nanoseconds, well inside the TTL.
        let second_start = UNIX_EPOCH + Duration::from_secs(seconds - 120);
        let newer = CachedPage {
            path: "/".into(),
            page: 1,
            total: 1,
            read_at: second_start + Duration::from_nanos(2),
            entries: vec![Entry {
                name: "New.7z".into(),
                is_dir: false,
            }],
        };
        let older = CachedPage {
            path: "/".into(),
            page: 1,
            total: 1,
            read_at: second_start + Duration::from_nanos(1),
            entries: vec![Entry {
                name: "Old.7z".into(),
                is_dir: false,
            }],
        };
        save(&directory, "source", base, &[newer]);
        // The request issued earlier answered later, so it is written second.
        save(&directory, "source", base, &[older]);
        let pages = load(&directory, "source", base);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].entries[0].name, "New.7z");
        assert_eq!(
            pages[0].read_at,
            second_start + Duration::from_nanos(2),
            "nanoseconds survive the round trip"
        );
        let _ = fs::remove_dir_all(&directory);
    }
}
