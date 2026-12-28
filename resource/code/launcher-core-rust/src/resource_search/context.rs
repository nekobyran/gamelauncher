//! Per-search configuration and the execution context handed to each adapter.

use crate::resource_search::html::host_of;
use crate::resource_search::transport::{HttpRequest, HttpTransport};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Host supplied configuration.
///
/// Sources that need a user provided site address or token report
/// `needs_config` instead of a fake link when the value is missing, matching
/// upstream's behaviour of quietly skipping unconfigured optional sources.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchConfig {
    /// `tgal_live_...` token from developer.touchgal.com.
    pub touchgal_api_token: Option<String>,
    /// Self hosted Charlotte site root.
    pub charlotte_base_url: Option<String>,
    /// Charlotte integration search key.
    pub charlotte_api_key: Option<String>,
    /// JiuLiACG self hosted site root.
    pub jiuliacg_base_url: Option<String>,
    /// JiuLiACG integration search key.
    pub jiuliacg_api_key: Option<String>,
    /// Directories scanned for local multi-view JSON indexes.
    pub local_index_dirs: Vec<PathBuf>,
    /// Live browser session cookies per site host, supplied by the app after the
    /// user logs in. The value is the raw `Cookie` header for that host.
    pub session_cookies: BTreeMap<String, String>,
    /// Exact `User-Agent` of the WebView session per site host. A site that binds
    /// its anti-bot cookie to the client that created it rejects the request when
    /// the user agent changes, so the session value travels with the cookie.
    pub session_user_agents: BTreeMap<String, String>,
    /// Bumped by the host whenever the session material changes (login, logout,
    /// cookie refresh). Cached answers are keyed by it so a search that ran
    /// before the login is never replayed after it.
    pub session_generation: u64,
    /// Directory where public OpenList directory listings may persist between
    /// runs. Without it every search keeps its directory pages in memory only.
    pub openlist_cache_directory: Option<PathBuf>,
    pub max_parallel: usize,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            touchgal_api_token: None,
            charlotte_base_url: None,
            charlotte_api_key: None,
            jiuliacg_base_url: None,
            jiuliacg_api_key: None,
            local_index_dirs: Vec::new(),
            session_cookies: BTreeMap::new(),
            session_user_agents: BTreeMap::new(),
            session_generation: 0,
            openlist_cache_directory: None,
            max_parallel: crate::resource_search::DEFAULT_MAX_PARALLEL,
        }
    }
}

impl SearchConfig {
    pub fn with_touchgal_token(mut self, token: impl Into<String>) -> Self {
        self.touchgal_api_token = Some(token.into());
        self
    }

    pub fn with_charlotte(
        mut self,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        self.charlotte_base_url = Some(base_url.into());
        self.charlotte_api_key = Some(api_key.into());
        self
    }

    pub fn with_jiuliacg(
        mut self,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        self.jiuliacg_base_url = Some(base_url.into());
        self.jiuliacg_api_key = Some(api_key.into());
        self
    }

    pub fn with_local_index_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.local_index_dirs.push(directory.into());
        self
    }

    pub fn with_openlist_cache_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.openlist_cache_directory = Some(directory.into());
        self
    }

    /// Attach the session cookie for the request's host when one is available.
    pub fn with_session_cookie(
        mut self,
        host: impl Into<String>,
        cookie: impl Into<String>,
    ) -> Self {
        self.session_cookies.insert(host.into(), cookie.into());
        self
    }
}

/// Everything an adapter needs: the HTTP transport plus host configuration.
pub struct SearchContext<'a> {
    pub transport: &'a dyn HttpTransport,
    pub config: &'a SearchConfig,
    /// Aliases sharing one local directory walk. Remote search APIs still
    /// receive their individual keyword through the adapter argument.
    pub queries: &'a [String],
    cancelled: Option<&'a AtomicBool>,
}

impl<'a> SearchContext<'a> {
    pub fn new(transport: &'a dyn HttpTransport, config: &'a SearchConfig) -> Self {
        Self {
            transport,
            config,
            queries: &[],
            cancelled: None,
        }
    }

    pub fn with_cancellation(mut self, cancelled: &'a AtomicBool) -> Self {
        self.cancelled = Some(cancelled);
        self
    }

    pub fn with_queries(mut self, queries: &'a [String]) -> Self {
        self.queries = queries;
        self
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
            .is_some_and(|value| value.load(Ordering::Relaxed))
    }

    /// Same request, with the browser session material of its host when the app
    /// has one: the cookie the WebView holds plus the user agent that created it.
    /// Sites that need a login keep working without turning the Rust host into a
    /// second credential store, and nothing here is written anywhere.
    pub fn with_session(&self, request: HttpRequest) -> HttpRequest {
        let Some(host) = host_of(&request.url) else {
            return request;
        };
        let mut request = request;
        if request.cookie.is_none() {
            if let Some(cookie) = self.config.session_cookies.get(&host) {
                request = request.with_cookie(cookie.clone());
            }
        }
        if let Some(user_agent) = self.config.session_user_agents.get(&host) {
            request = request.with_user_agent(user_agent.clone());
        }
        request
    }
}
