//! Persisted browser state: history, bookmarks, data cache and private session
//! material.
//!
//! Everything lives under `<storageRoot>/browser/`:
//!
//! ```text
//! browser/state.json     history, bookmarks and the cache index
//! browser/session.json   private request material, never returned by any method
//! browser/cache/<id>/payload
//! ```
//!
//! Both documents are rewritten through a temporary file and a rename, so a
//! crash leaves either the previous or the next document and never a half
//! written one. Cache entries are addressed by an allocated integer id rather
//! than by a derived digest, so a key is stored verbatim and two different keys
//! can never collide on one file.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::now_ms;
use super::{BrowserStateError, Result};

/// Directory under the storage root that holds this module's files.
pub const BROWSER_DIRECTORY: &str = "browser";

/// File name of the history/bookmark/cache-index document.
pub const STATE_FILE: &str = "state.json";

/// File name of the private session document.
pub const SESSION_FILE: &str = "session.json";

/// Subdirectory of [`BROWSER_DIRECTORY`] holding cache payload bodies.
pub const CACHE_DIRECTORY: &str = "cache";

/// Total byte budget of the data cache.
pub const CACHE_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

/// Largest single cache payload.
pub const CACHE_ENTRY_LIMIT_BYTES: u64 = 16 * 1024 * 1024;

/// Newest history rows kept; the oldest rows are dropped past this.
pub const HISTORY_LIMIT: usize = 5000;

/// Newest bookmarks kept.
pub const BOOKMARK_LIMIT: usize = 5000;

/// Schema stamped into both documents.
pub const STORE_SCHEMA: &str = "gamelaucher.browser-state/v1";

/// One visited page.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub host: String,
    pub visits: u32,
    pub visited_at_ms: i64,
}

/// One bookmarked page.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub host: String,
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub added_at_ms: i64,
    pub updated_at_ms: i64,
}

/// One cached payload, without its body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheEntry {
    pub id: String,
    pub namespace: String,
    pub key: String,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    pub size_bytes: u64,
    pub created_at_ms: i64,
    pub last_access_ms: i64,
    #[serde(default)]
    pub ttl_ms: Option<i64>,
}

impl CacheEntry {
    /// Whether the entry's lifetime has run out at `now`.
    pub fn is_expired(&self, now: i64) -> bool {
        match self.ttl_ms {
            Some(ttl) if ttl > 0 => now.saturating_sub(self.created_at_ms) >= ttl,
            _ => false,
        }
    }

    /// Index row without the body.
    pub fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "namespace": self.namespace,
            "key": self.key,
            "contentType": self.content_type,
            "sourceUrl": self.source_url,
            "sizeBytes": self.size_bytes,
            "createdAtMs": self.created_at_ms,
            "lastAccessMs": self.last_access_ms,
            "ttlMs": self.ttl_ms,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StateDocument {
    schema: String,
    next_id: u64,
    #[serde(default)]
    history: Vec<HistoryEntry>,
    #[serde(default)]
    bookmarks: Vec<BookmarkEntry>,
    #[serde(default)]
    cache: Vec<CacheEntry>,
}

impl Default for StateDocument {
    fn default() -> Self {
        Self {
            schema: STORE_SCHEMA.to_string(),
            next_id: 1,
            history: Vec::new(),
            bookmarks: Vec::new(),
            cache: Vec::new(),
        }
    }
}

/// Private request material of one partition.
///
/// Nothing here is ever returned by a dispatch method: the value only comes back
/// out through [`SessionStore::material_for`], which the download engine uses to
/// build request headers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPartition {
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub updated_at_ms: i64,
}

impl SessionPartition {
    /// Metadata only: presence, size and freshness.
    pub fn summary(&self, partition: &str) -> Value {
        json!({
            "partition": partition,
            "hasUserAgent": self.user_agent.as_deref().is_some_and(|value| !value.is_empty()),
            "hasCookie": self.cookie.as_deref().is_some_and(|value| !value.is_empty()),
            "hasReferrer": self.referrer.as_deref().is_some_and(|value| !value.is_empty()),
            "cookieBytes": self.cookie.as_deref().map(|value| value.len() as u64).unwrap_or(0),
            "headerCount": self.headers.len(),
            "updatedAtMs": self.updated_at_ms,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.user_agent.as_deref().is_none_or(str::is_empty)
            && self.cookie.as_deref().is_none_or(str::is_empty)
            && self.referrer.as_deref().is_none_or(str::is_empty)
            && self.headers.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionDocument {
    schema: String,
    #[serde(default)]
    partitions: BTreeMap<String, SessionPartition>,
}

impl Default for SessionDocument {
    fn default() -> Self {
        Self {
            schema: STORE_SCHEMA.to_string(),
            partitions: BTreeMap::new(),
        }
    }
}

/// Request material resolved for one transfer.
#[derive(Clone, Debug, Default)]
pub struct SessionMaterial {
    pub user_agent: Option<String>,
    pub cookie: Option<String>,
    pub referrer: Option<String>,
    pub headers: Vec<(String, String)>,
}

impl SessionMaterial {
    pub fn has_referrer(&self) -> bool {
        self.referrer
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    }
}

/// History, bookmarks, cache index and private session store of one storage root.
pub struct StateStore {
    browser_dir: PathBuf,
    cache_dir: PathBuf,
    state_path: PathBuf,
    session_path: PathBuf,
    cache_limit: u64,
    document: StateDocument,
    session: SessionDocument,
}

impl StateStore {
    /// Opens or creates the store under `storage_root`.
    pub fn open(storage_root: &Path) -> Result<Self> {
        let browser_dir = storage_root.join(BROWSER_DIRECTORY);
        let cache_dir = browser_dir.join(CACHE_DIRECTORY);
        fs::create_dir_all(&cache_dir).map_err(|error| {
            BrowserStateError::io(format!(
                "browser storage {} could not be created: {error}",
                cache_dir.display()
            ))
        })?;
        let state_path = browser_dir.join(STATE_FILE);
        let session_path = browser_dir.join(SESSION_FILE);
        let document: StateDocument = read_document(&state_path)?;
        let session: SessionDocument = read_document(&session_path)?;
        Ok(Self {
            browser_dir,
            cache_dir,
            state_path,
            session_path,
            cache_limit: CACHE_LIMIT_BYTES,
            document,
            session,
        })
    }

    /// Total byte budget of the cache.
    pub fn cache_limit(&self) -> u64 {
        self.cache_limit
    }

    /// Changes the cache budget and evicts down to it straight away.
    pub fn set_cache_limit(&mut self, bytes: u64) -> Result<()> {
        // A cache with no room at all would drop every entry the moment it is
        // written, so the budget has a small floor.
        self.cache_limit = bytes.max(4096);
        self.evict(None, now_ms())?;
        self.flush()
    }

    /// Rewrites both documents. Called after every mutation and on shutdown.
    pub fn flush(&self) -> Result<()> {
        write_document(&self.state_path, &self.document)?;
        write_document(&self.session_path, &self.session)
    }

    pub fn browser_dir(&self) -> &Path {
        &self.browser_dir
    }

    fn allocate_id(&mut self, prefix: char) -> String {
        let id = format!("{prefix}{}", self.document.next_id);
        self.document.next_id += 1;
        id
    }

    // ----------------------------------------------------------------- history

    /// Records one visit, folding a repeat visit into the existing row.
    pub fn upsert_history(
        &mut self,
        url: &str,
        title: Option<&str>,
        visited_at_ms: Option<i64>,
    ) -> Result<HistoryEntry> {
        let url = url.trim();
        if url.is_empty() {
            return Err(BrowserStateError::invalid_request(
                "history.upsert needs a non-empty url",
            ));
        }
        let identity = url_identity(url);
        let at = visited_at_ms.unwrap_or_else(now_ms);
        let title = title.unwrap_or("").trim();
        let existing = self
            .document
            .history
            .iter()
            .position(|entry| url_identity(&entry.url) == identity);
        let entry = match existing {
            Some(index) => {
                let entry = &mut self.document.history[index];
                if !title.is_empty() {
                    entry.title = title.to_string();
                }
                entry.visits = entry.visits.saturating_add(1);
                entry.visited_at_ms = at;
                entry.clone()
            }
            None => {
                let id = self.allocate_id('h');
                let entry = HistoryEntry {
                    id,
                    url: url.to_string(),
                    title: title.to_string(),
                    host: super::transport::url_host(url),
                    visits: 1,
                    visited_at_ms: at,
                };
                self.document.history.push(entry.clone());
                entry
            }
        };
        trim_history(&mut self.document.history);
        self.flush()?;
        Ok(entry)
    }

    /// History page, newest first.
    pub fn list_history(
        &self,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> (usize, Vec<HistoryEntry>) {
        let needle = query.map(|value| value.trim().to_ascii_lowercase());
        let mut rows: Vec<&HistoryEntry> = self
            .document
            .history
            .iter()
            .filter(|entry| match &needle {
                Some(needle) if !needle.is_empty() => {
                    entry.url.to_ascii_lowercase().contains(needle.as_str())
                        || entry.title.to_ascii_lowercase().contains(needle.as_str())
                        || entry.host.contains(needle.as_str())
                }
                _ => true,
            })
            .collect();
        rows.sort_by_key(|row| Reverse(row.visited_at_ms));
        let total = rows.len();
        let page = rows.into_iter().skip(offset).take(limit).cloned().collect();
        (total, page)
    }

    pub fn remove_history(&mut self, ids: &[String]) -> Result<usize> {
        let before = self.document.history.len();
        self.document
            .history
            .retain(|entry| !ids.iter().any(|id| id == &entry.id));
        let removed = before - self.document.history.len();
        if removed > 0 {
            self.flush()?;
        }
        Ok(removed)
    }

    pub fn clear_history(&mut self) -> Result<usize> {
        let removed = self.document.history.len();
        if removed > 0 {
            self.document.history.clear();
            self.flush()?;
        }
        Ok(removed)
    }

    // --------------------------------------------------------------- bookmarks

    /// Adds or updates one bookmark, folding on the URL identity.
    pub fn upsert_bookmark(
        &mut self,
        url: &str,
        title: Option<&str>,
        folder: Option<&str>,
        tags: Option<Vec<String>>,
    ) -> Result<BookmarkEntry> {
        let url = url.trim();
        if url.is_empty() {
            return Err(BrowserStateError::invalid_request(
                "bookmark.upsert needs a non-empty url",
            ));
        }
        let identity = url_identity(url);
        let now = now_ms();
        let title = title.unwrap_or("").trim();
        let folder = folder.map(str::trim).filter(|value| !value.is_empty());
        let existing = self
            .document
            .bookmarks
            .iter()
            .position(|entry| url_identity(&entry.url) == identity);
        let entry = match existing {
            Some(index) => {
                let entry = &mut self.document.bookmarks[index];
                if !title.is_empty() {
                    entry.title = title.to_string();
                }
                if let Some(folder) = folder {
                    entry.folder = folder.to_string();
                }
                if let Some(tags) = &tags {
                    entry.tags = normalize_tags(tags.clone());
                }
                entry.updated_at_ms = now;
                entry.clone()
            }
            None => {
                let id = self.allocate_id('b');
                let entry = BookmarkEntry {
                    id,
                    url: url.to_string(),
                    title: title.to_string(),
                    host: super::transport::url_host(url),
                    folder: folder.unwrap_or("").to_string(),
                    tags: normalize_tags(tags.unwrap_or_default()),
                    added_at_ms: now,
                    updated_at_ms: now,
                };
                self.document.bookmarks.push(entry.clone());
                entry
            }
        };
        if self.document.bookmarks.len() > BOOKMARK_LIMIT {
            self.document
                .bookmarks
                .sort_by_key(|row| Reverse(row.updated_at_ms));
            self.document.bookmarks.truncate(BOOKMARK_LIMIT);
        }
        self.flush()?;
        Ok(entry)
    }

    /// Bookmarks page plus the folder names currently in use.
    pub fn list_bookmarks(
        &self,
        query: Option<&str>,
        folder: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> (usize, Vec<BookmarkEntry>, Vec<String>) {
        let needle = query.map(|value| value.trim().to_ascii_lowercase());
        let folder = folder.map(str::trim).filter(|value| !value.is_empty());
        let mut rows: Vec<&BookmarkEntry> = self
            .document
            .bookmarks
            .iter()
            .filter(|entry| match folder {
                Some(folder) => entry.folder.eq_ignore_ascii_case(folder),
                None => true,
            })
            .filter(|entry| match &needle {
                Some(needle) if !needle.is_empty() => {
                    entry.url.to_ascii_lowercase().contains(needle.as_str())
                        || entry.title.to_ascii_lowercase().contains(needle.as_str())
                        || entry.host.contains(needle.as_str())
                        || entry.tags.iter().any(|tag| tag.contains(needle.as_str()))
                }
                _ => true,
            })
            .collect();
        rows.sort_by_key(|row| Reverse(row.updated_at_ms));
        let total = rows.len();
        let page = rows.into_iter().skip(offset).take(limit).cloned().collect();
        (total, page, self.bookmark_folders())
    }

    fn bookmark_folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self
            .document
            .bookmarks
            .iter()
            .map(|entry| entry.folder.trim())
            .filter(|folder| !folder.is_empty())
            .map(str::to_string)
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }

    pub fn remove_bookmarks(&mut self, ids: &[String]) -> Result<usize> {
        let before = self.document.bookmarks.len();
        self.document
            .bookmarks
            .retain(|entry| !ids.iter().any(|id| id == &entry.id));
        let removed = before - self.document.bookmarks.len();
        if removed > 0 {
            self.flush()?;
        }
        Ok(removed)
    }

    /// Moves the named bookmarks into one folder.
    pub fn move_bookmarks(&mut self, ids: &[String], folder: &str) -> Result<usize> {
        let folder = folder.trim();
        let now = now_ms();
        let mut updated = 0usize;
        for entry in &mut self.document.bookmarks {
            if ids.iter().any(|id| id == &entry.id) {
                entry.folder = folder.to_string();
                entry.updated_at_ms = now;
                updated += 1;
            }
        }
        if updated > 0 {
            self.flush()?;
        }
        Ok(updated)
    }

    // ------------------------------------------------------------------- cache

    /// Stores one payload and returns its index row plus the new total size.
    ///
    /// `text` and `bytes` are mutually exclusive; the caller passes exactly one.
    #[allow(
        clippy::too_many_arguments,
        reason = "Fields map directly to the browser.cache.put protocol; this is its single storage boundary"
    )]
    pub fn cache_put(
        &mut self,
        namespace: &str,
        key: &str,
        text: Option<&str>,
        bytes: Option<&[u8]>,
        content_type: Option<&str>,
        ttl_ms: Option<i64>,
        source_url: Option<&str>,
    ) -> Result<(CacheEntry, u64)> {
        let namespace = namespace.trim();
        let key = key.trim();
        if namespace.is_empty() || key.is_empty() {
            return Err(BrowserStateError::invalid_request(
                "cache.put needs a non-empty namespace and key",
            ));
        }
        if text.is_some() && bytes.is_some() {
            return Err(BrowserStateError::invalid_request(
                "cache.put accepts either text or bytesBase64, not both",
            ));
        }
        let body: Vec<u8> = match (text, bytes) {
            (Some(text), None) => text.as_bytes().to_vec(),
            (None, Some(bytes)) => bytes.to_vec(),
            (None, None) => Vec::new(),
            (Some(_), Some(_)) => unreachable!("both payload forms were rejected above"),
        };
        if body.len() as u64 > CACHE_ENTRY_LIMIT_BYTES {
            return Err(BrowserStateError::new(
                "cache_entry_too_large",
                format!(
                    "the payload is {} bytes and the per-entry limit is {CACHE_ENTRY_LIMIT_BYTES}",
                    body.len()
                ),
            ));
        }
        let now = now_ms();
        let existing = self
            .document
            .cache
            .iter()
            .position(|entry| entry.namespace == namespace && entry.key == key);
        let id = match existing {
            Some(index) => {
                let entry = &mut self.document.cache[index];
                entry.size_bytes = body.len() as u64;
                entry.content_type = content_type.map(str::to_string);
                entry.source_url = source_url.map(str::to_string);
                entry.created_at_ms = now;
                entry.last_access_ms = now;
                entry.ttl_ms = ttl_ms;
                entry.id.clone()
            }
            None => {
                let id = self.allocate_id('c');
                self.document.cache.push(CacheEntry {
                    id: id.clone(),
                    namespace: namespace.to_string(),
                    key: key.to_string(),
                    content_type: content_type.map(str::to_string),
                    source_url: source_url.map(str::to_string),
                    size_bytes: body.len() as u64,
                    created_at_ms: now,
                    last_access_ms: now,
                    ttl_ms,
                });
                id
            }
        };
        let payload_path = self.payload_path(&id);
        write_bytes(&payload_path, &body)?;
        self.evict(Some(&id), now)?;
        self.flush()?;
        let entry = self
            .document
            .cache
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
            .ok_or_else(|| {
                BrowserStateError::failed("the cache entry disappeared after writing it")
            })?;
        Ok((entry, self.cache_total_bytes()))
    }

    /// Reads one payload, reporting a miss for an expired or absent entry.
    pub fn cache_get(
        &mut self,
        namespace: &str,
        key: &str,
    ) -> Result<(Option<CacheEntry>, Option<Vec<u8>>)> {
        let namespace = namespace.trim();
        let key = key.trim();
        let now = now_ms();
        let found = self
            .document
            .cache
            .iter()
            .position(|entry| entry.namespace == namespace && entry.key == key);
        let Some(index) = found else {
            return Ok((None, None));
        };
        if self.document.cache[index].is_expired(now) {
            let id = self.document.cache[index].id.clone();
            self.document.cache.remove(index);
            remove_cache_body(&self.cache_dir.join(&id));
            self.flush()?;
            return Ok((None, None));
        }
        let id = self.document.cache[index].id.clone();
        let payload_path = self.payload_path(&id);
        let body = match fs::read(&payload_path) {
            Ok(body) => body,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // The index row outlived its body, so the row is the stale part.
                self.document.cache.retain(|entry| entry.id != id);
                self.flush()?;
                return Ok((None, None));
            }
            Err(error) => {
                return Err(BrowserStateError::io(format!(
                    "cached payload {} could not be read: {error}",
                    payload_path.display()
                )));
            }
        };
        let entry = &mut self.document.cache[index];
        entry.last_access_ms = now;
        entry.size_bytes = body.len() as u64;
        let entry = entry.clone();
        self.flush()?;
        Ok((Some(entry), Some(body)))
    }

    /// Cache index rows, optionally of one namespace.
    pub fn cache_list(&self, namespace: Option<&str>) -> Vec<CacheEntry> {
        let namespace = namespace.map(str::trim).filter(|value| !value.is_empty());
        let mut rows: Vec<CacheEntry> = self
            .document
            .cache
            .iter()
            .filter(|entry| match namespace {
                Some(namespace) => entry.namespace == namespace,
                None => true,
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| Reverse(row.last_access_ms));
        rows
    }

    /// Drops one entry, one namespace or everything; returns rows and bytes freed.
    pub fn cache_evict(
        &mut self,
        namespace: Option<&str>,
        key: Option<&str>,
    ) -> Result<(usize, u64)> {
        let namespace = namespace.map(str::trim).filter(|value| !value.is_empty());
        let key = key.map(str::trim).filter(|value| !value.is_empty());
        let doomed: Vec<(String, u64)> = self
            .document
            .cache
            .iter()
            .filter(|entry| match (namespace, key) {
                (Some(namespace), Some(key)) => entry.namespace == namespace && entry.key == key,
                (Some(namespace), None) => entry.namespace == namespace,
                (None, Some(key)) => entry.key == key,
                (None, None) => true,
            })
            .map(|entry| (entry.id.clone(), entry.size_bytes))
            .collect();
        if doomed.is_empty() {
            return Ok((0, 0));
        }
        let victim_ids: Vec<String> = doomed.iter().map(|(id, _)| id.clone()).collect();
        let freed: u64 = doomed.iter().map(|(_, size)| *size).sum();
        self.document
            .cache
            .retain(|entry| !victim_ids.contains(&entry.id));
        for id in &victim_ids {
            remove_cache_body(&self.cache_dir.join(id));
        }
        self.flush()?;
        Ok((victim_ids.len(), freed))
    }

    /// Cache size report, including the per-namespace split used by the page.
    pub fn cache_stats(&self) -> Value {
        let mut by_namespace: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for entry in &self.document.cache {
            let slot = by_namespace
                .entry(entry.namespace.as_str())
                .or_insert((0, 0));
            slot.0 += 1;
            slot.1 += entry.size_bytes;
        }
        let namespaces: Vec<Value> = by_namespace
            .into_iter()
            .map(|(namespace, (entries, bytes))| {
                json!({
                    "namespace": namespace,
                    "entries": entries,
                    "bytes": bytes,
                })
            })
            .collect();
        json!({
            "entries": self.document.cache.len(),
            "totalBytes": self.cache_total_bytes(),
            "limitBytes": self.cache_limit,
            "entryLimitBytes": CACHE_ENTRY_LIMIT_BYTES,
            "byNamespace": namespaces,
        })
    }

    fn cache_total_bytes(&self) -> u64 {
        self.document
            .cache
            .iter()
            .map(|entry| entry.size_bytes)
            .sum()
    }

    fn payload_path(&self, id: &str) -> PathBuf {
        self.cache_dir.join(id).join("payload")
    }

    /// Drops expired rows, then least recently used rows, until the budget holds.
    ///
    /// `keep` is never evicted, because it is the entry that was just written.
    fn evict(&mut self, keep: Option<&str>, now: i64) -> Result<u64> {
        let mut freed = 0u64;
        let expired: Vec<(String, u64)> = self
            .document
            .cache
            .iter()
            .filter(|entry| entry.is_expired(now) && Some(entry.id.as_str()) != keep)
            .map(|entry| (entry.id.clone(), entry.size_bytes))
            .collect();
        for (id, size) in expired {
            self.document.cache.retain(|entry| entry.id != id);
            remove_cache_body(&self.cache_dir.join(&id));
            freed += size;
        }
        while self.cache_total_bytes() > self.cache_limit {
            let victim = self
                .document
                .cache
                .iter()
                .filter(|entry| Some(entry.id.as_str()) != keep)
                .min_by_key(|entry| entry.last_access_ms)
                .map(|entry| (entry.id.clone(), entry.size_bytes));
            let Some((id, size)) = victim else {
                break;
            };
            self.document.cache.retain(|entry| entry.id != id);
            remove_cache_body(&self.cache_dir.join(&id));
            freed += size;
        }
        Ok(freed)
    }

    // ----------------------------------------------------------------- session

    /// Writes private request material for one partition.
    ///
    /// A field the caller omits keeps its stored value, so the browser page can
    /// push a cookie without clearing the user agent it pushed earlier.
    pub fn session_update(
        &mut self,
        partition: &str,
        user_agent: Option<&str>,
        cookie: Option<&str>,
        referrer: Option<&str>,
        headers: Option<Vec<(String, String)>>,
        replace: bool,
    ) -> Result<SessionPartition> {
        let partition = partition.trim();
        if partition.is_empty() {
            return Err(BrowserStateError::invalid_request(
                "session.update needs a non-empty partition name",
            ));
        }
        let now = now_ms();
        let slot = self
            .session
            .partitions
            .entry(partition.to_string())
            .or_insert_with(|| SessionPartition {
                updated_at_ms: now,
                ..SessionPartition::default()
            });
        if replace {
            *slot = SessionPartition {
                updated_at_ms: now,
                ..SessionPartition::default()
            };
        }
        if let Some(user_agent) = user_agent {
            slot.user_agent = non_empty(user_agent);
        }
        if let Some(cookie) = cookie {
            slot.cookie = non_empty(cookie);
        }
        if let Some(referrer) = referrer {
            slot.referrer = non_empty(referrer);
        }
        if let Some(headers) = headers {
            slot.headers = headers
                .into_iter()
                .filter(|(name, value)| !name.trim().is_empty() && !value.trim().is_empty())
                .map(|(name, value)| (name.trim().to_string(), value))
                .collect();
        }
        slot.updated_at_ms = now;
        let summary = slot.clone();
        if summary.is_empty() {
            self.session.partitions.remove(partition);
        }
        self.flush()?;
        Ok(summary)
    }

    /// Presence, size and freshness of every partition. Never a value.
    pub fn session_status(&self) -> Vec<Value> {
        self.session
            .partitions
            .iter()
            .map(|(partition, material)| material.summary(partition))
            .collect()
    }

    pub fn session_clear(&mut self, partition: Option<&str>) -> Result<usize> {
        let cleared = match partition.map(str::trim).filter(|value| !value.is_empty()) {
            Some(partition) => usize::from(self.session.partitions.remove(partition).is_some()),
            None => {
                let count = self.session.partitions.len();
                self.session.partitions.clear();
                count
            }
        };
        if cleared > 0 {
            self.flush()?;
        }
        Ok(cleared)
    }

    /// Request material of one partition, for the download engine only.
    pub fn material_for(&self, partition: Option<&str>) -> SessionMaterial {
        let Some(partition) = partition.map(str::trim).filter(|value| !value.is_empty()) else {
            return SessionMaterial::default();
        };
        let Some(stored) = self.session.partitions.get(partition) else {
            return SessionMaterial::default();
        };
        SessionMaterial {
            user_agent: stored.user_agent.clone(),
            cookie: stored.cookie.clone(),
            referrer: stored.referrer.clone(),
            headers: stored
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        }
    }

    /// Whether a partition exists, used to report a mistyped partition name.
    pub fn has_partition(&self, partition: &str) -> bool {
        self.session.partitions.contains_key(partition.trim())
    }

    /// Request material of every partition that holds any, keyed by partition.
    ///
    /// This is the reader a Rust consumer outside the download engine uses: the
    /// resource search transport looks a request host up with the same partition
    /// string the browser page pushed.
    pub fn session_materials(&self) -> BTreeMap<String, SessionMaterial> {
        self.session
            .partitions
            .iter()
            .filter(|(_, stored)| !stored.is_empty())
            .map(|(partition, _)| (partition.clone(), self.material_for(Some(partition))))
            .collect()
    }
}

/// Same-page identity: scheme and host case-folded, fragment dropped.
pub fn url_identity(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    match without_fragment.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, tail) = match rest.find(['/', '?']) {
                Some(index) => rest.split_at(index),
                None => (rest, ""),
            };
            format!(
                "{}://{}{}",
                scheme.to_ascii_lowercase(),
                authority.to_ascii_lowercase(),
                tail
            )
        }
        None => without_fragment.to_ascii_lowercase(),
    }
}

/// Keeps the newest [`HISTORY_LIMIT`] rows and drops the oldest beyond it.
fn trim_history(history: &mut Vec<HistoryEntry>) {
    if history.len() <= HISTORY_LIMIT {
        return;
    }
    history.sort_by_key(|row| Reverse(row.visited_at_ms));
    history.truncate(HISTORY_LIMIT);
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut normalized: Vec<String> = tags
        .into_iter()
        .map(|tag| tag.trim().to_string())
        .filter(|tag| !tag.is_empty())
        .collect();
    normalized.sort();
    normalized.dedup();
    normalized.truncate(32);
    normalized
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_document<T: Default + serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<T>(&text) {
            Ok(document) => Ok(document),
            // A document this build cannot read is kept beside the new one
            // instead of being deleted, so nothing is silently destroyed.
            Err(error) => {
                let rescue = path.with_extension("unreadable.json");
                let _ = fs::rename(path, &rescue);
                Err(BrowserStateError::new(
                    "state_unreadable",
                    format!(
                        "{} is not a readable browser state document ({error}); it was kept as {}",
                        path.display(),
                        rescue.display()
                    ),
                ))
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(BrowserStateError::io(format!(
            "{} could not be read: {error}",
            path.display()
        ))),
    }
}

fn write_document<T: Serialize>(path: &Path, document: &T) -> Result<()> {
    let text = serde_json::to_string(document).map_err(|error| {
        BrowserStateError::io(format!("browser state could not be encoded: {error}"))
    })?;
    write_bytes(path, text.as_bytes())
}

/// Writes through a sibling temporary file and renames it into place.
fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            BrowserStateError::io(format!(
                "{} could not be created: {error}",
                parent.display()
            ))
        })?;
    }
    let temporary = path.with_extension("writing");
    fs::write(&temporary, bytes).map_err(|error| {
        BrowserStateError::io(format!(
            "{} could not be written: {error}",
            temporary.display()
        ))
    })?;
    fs::rename(&temporary, path).map_err(|error| {
        BrowserStateError::io(format!("{} could not be replaced: {error}", path.display()))
    })
}

fn remove_cache_body(directory: &Path) {
    let _ = fs::remove_dir_all(directory);
}
