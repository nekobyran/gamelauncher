//! Data model for the local Rust resource catalogue.
//!
//! The catalogue is a *remote* index: VNDB answers from its public Kana API and
//! DLsite answers from the search endpoint its own web front end uses. Nothing
//! here bundles or imitates a product list, and an entry only exists when the
//! upstream site returned it in the response that produced the page.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CATALOG_SCHEMA: &str = "gamelaucher.resource-catalog/v0.1";

/// Largest page the catalogue turns into one request.
///
/// VNDB caps `results` at 100. DLsite's AJAX endpoint answers `per_page/100`.
pub const MAX_PAGE_LIMIT: u32 = 100;
pub const DEFAULT_PAGE_LIMIT: u32 = 30;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogProvider {
    /// Visual Novel Database, `https://api.vndb.org/kana/vn`.
    Vndb,
    /// DLsite product search, `/{site}/fsr/ajax/=`.
    Dlsite,
    Nextmoe,
}

impl CatalogProvider {
    pub const ALL: [CatalogProvider; 3] = [
        CatalogProvider::Vndb,
        CatalogProvider::Dlsite,
        CatalogProvider::Nextmoe,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            CatalogProvider::Vndb => "vndb",
            CatalogProvider::Dlsite => "dlsite",
            CatalogProvider::Nextmoe => "nextmoe",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            CatalogProvider::Vndb => "VNDB",
            CatalogProvider::Dlsite => "DLsite",
            CatalogProvider::Nextmoe => "NextMoe",
        }
    }

    /// Home page a record of this provider links back to.
    pub const fn home(self) -> &'static str {
        match self {
            CatalogProvider::Vndb => "https://vndb.org/",
            CatalogProvider::Dlsite => "https://www.dlsite.com/",
            CatalogProvider::Nextmoe => "https://www.kungal.com/",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "vndb" => Some(CatalogProvider::Vndb),
            "dlsite" | "dl" => Some(CatalogProvider::Dlsite),
            "nextmoe" => Some(CatalogProvider::Nextmoe),
            _ => None,
        }
    }
}

/// One catalogue entry, in the shape the launcher UI consumes.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRecord {
    /// Provider-local id: `v1234` for VNDB, `RJ01234567` for DLsite.
    pub id: String,
    pub provider: String,
    pub title: String,
    /// Every other name the source lists for the entry (kana, English, series).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub cover_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub source_url: String,
    /// Site/catalogue the provider answered from, when it has more than one
    /// (DLsite `maniax`/`pro`/`home`/...). `None` for single-site providers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tag_ids: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<CatalogLink>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogLink {
    pub label: String,
    pub url: String,
}

impl CatalogRecord {
    pub fn new(
        provider: CatalogProvider,
        id: impl Into<String>,
        title: impl Into<String>,
        source_url: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            provider: provider.id().to_string(),
            title: title.into(),
            source_url: source_url.into(),
            ..Self::default()
        }
    }

    /// Append one non-empty alias, skipping values already present.
    pub fn push_alias(&mut self, value: &str) {
        let value = value.trim();
        if value.is_empty() || value == self.title {
            return;
        }
        if !self.aliases.iter().any(|existing| existing == value) {
            self.aliases.push(value.to_string());
        }
    }

    pub fn push_tag(&mut self, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        if !self.tags.iter().any(|existing| existing == value) {
            self.tags.push(value.to_string());
        }
    }
}

/// One page of remote catalogue results.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    pub schema: &'static str,
    pub provider: String,
    pub query: String,
    pub page: u32,
    pub limit: u32,
    /// Upstream total when the provider reports one, `None` when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Cursor the provider returned for the next page, when it uses one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub has_more: bool,
    pub items: Vec<CatalogRecord>,
    pub elapsed_ms: u64,
}

impl CatalogPage {
    pub fn new(
        provider: CatalogProvider,
        query: String,
        page: u32,
        limit: u32,
        elapsed_ms: u64,
    ) -> Self {
        Self {
            schema: CATALOG_SCHEMA,
            provider: provider.id().to_string(),
            query,
            page,
            limit,
            total: None,
            next_cursor: None,
            has_more: false,
            items: Vec::new(),
            elapsed_ms,
        }
    }
}

/// Machine readable failure of one catalogue request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogError {
    pub code: &'static str,
    pub message: String,
}

impl CatalogError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

/// Shared error codes of the catalogue endpoints.
pub mod codes {
    pub const UNKNOWN_PROVIDER: &str = "unknown_provider";
    pub const INVALID_ARGUMENT: &str = "invalid_argument";
    pub const NOT_FOUND: &str = "not_found";
    pub const TIMEOUT: &str = "transport_timeout";
    pub const NETWORK: &str = "transport_network";
    pub const TLS: &str = "transport_tls";
    pub const UNSUPPORTED: &str = "transport_unsupported";
    pub const BAD_STATUS: &str = "upstream_status";
    pub const PARSE: &str = "parse_failed";
    pub const SHAPE: &str = "unexpected_payload";
}

pub type CatalogResult<T> = Result<T, CatalogError>;

/// Clamp a requested page size to what both providers accept.
pub fn normalize_limit(limit: Option<u32>) -> u32 {
    limit.unwrap_or(DEFAULT_PAGE_LIMIT).clamp(1, MAX_PAGE_LIMIT)
}

/// Providers page from 1; anything below is the first page.
pub fn normalize_page(page: Option<u32>) -> u32 {
    page.unwrap_or(1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_round_trip() {
        for provider in CatalogProvider::ALL {
            assert_eq!(CatalogProvider::from_id(provider.id()), Some(provider));
        }
        assert_eq!(
            CatalogProvider::from_id("DL"),
            Some(CatalogProvider::Dlsite)
        );
        assert_eq!(CatalogProvider::from_id("imdb"), None);
    }

    #[test]
    fn aliases_skip_the_title_and_duplicates() {
        let mut record = CatalogRecord::new(CatalogProvider::Vndb, "v11", "Fate/stay night", "u");
        record.push_alias("Fate/stay night");
        record.push_alias("fsn");
        record.push_alias("fsn");
        record.push_alias("  ");
        assert_eq!(record.aliases, vec!["fsn".to_string()]);
    }

    #[test]
    fn paging_arguments_are_clamped() {
        assert_eq!(normalize_limit(None), DEFAULT_PAGE_LIMIT);
        assert_eq!(normalize_limit(Some(0)), 1);
        assert_eq!(normalize_limit(Some(5000)), MAX_PAGE_LIMIT);
        assert_eq!(normalize_page(None), 1);
        assert_eq!(normalize_page(Some(0)), 1);
        assert_eq!(normalize_page(Some(7)), 7);
    }
}
