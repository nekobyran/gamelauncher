//! Address bar input and navigation-target routing of the built-in browser.
//!
//! The rules are a Rust port of `WebNavigationPolicy` from lanzouplus
//! (AGPL-3.0-only, `cc.nkbr.lanzouplus`), which splits every navigation into
//! three routes: the WebView renders it, an installed application owns it, or
//! nothing owns it. Attribution lives in
//! `project/gamelaucher_flutter/lib/pages/browser/README.md`.
//!
//! Nothing here touches the engine, the store or the network: typed input and a
//! candidate target go in, a route comes out. That is what lets the address bar
//! keep working when the download engine or the storage root is unavailable.

use super::{BrowserStateError, Params, Result};
use serde_json::{json, Value};

/// Page loaded for empty address bar input.
pub const HOME_URL: &str = "https://www.bing.com/";

/// Result page used for free-text address bar input.
pub const SEARCH_URL: &str = "https://www.bing.com/search?q=";

/// Which component owns one target.
pub mod route {
    /// The embedded engine renders the target itself.
    pub const WEB_VIEW: &str = "webView";
    /// An installed application owns the target.
    pub const EXTERNAL_APP: &str = "externalApp";
    /// The target has no owner.
    pub const BLOCKED: &str = "blocked";
}

/// Why a target got its route. Dart branches on these values.
pub mod reason {
    /// A scheme-less or http(s) target the engine resolves itself.
    pub const WEB_DOCUMENT: &str = "web_document";
    /// A document scheme such as `about:`, `data:` or `javascript:`.
    pub const BROWSER_DOCUMENT_SCHEME: &str = "browser_document_scheme";
    /// An `intent://` application link.
    pub const APP_LINK_INTENT: &str = "app_link_intent";
    /// Any other scheme an application owns, such as `market://`.
    pub const EXTERNAL_APP_SCHEME: &str = "external_app_scheme";
    /// The target could not be resolved to anything.
    pub const UNRESOLVED_TARGET: &str = "unresolved_target";
}

/// Answers one `browser.navigation.resolve` call.
pub fn dispatch(params: &Params<'_>) -> Result<Value> {
    match params.required_string("operation")?.as_str() {
        "resolveInput" => Ok(resolve_input(&params.required_string("input")?)),
        "decideRoute" => Ok(decide_route(&params.required_string("url")?)),
        other => Err(BrowserStateError::invalid_request(format!(
            "arguments.operation must be resolveInput or decideRoute, got {other:?}"
        ))),
    }
}

/// Turns address bar text into the target the engine should load.
fn resolve_input(raw: &str) -> Value {
    let value = clean_input(raw);
    if value.is_empty() {
        return web(HOME_URL);
    }
    if let Some((scheme, _)) = split_scheme(&value) {
        if is_http_scheme(scheme) {
            return web(&value);
        }
    }
    if !value.contains(' ') && is_host_like(&value) {
        return web(&format!("https://{value}"));
    }
    web(&format!("{SEARCH_URL}{}", form_encode(&value)))
}

/// Assigns one absolute target to its owner.
fn decide_route(raw: &str) -> Value {
    let value = raw.trim();
    let Some((scheme, _)) = split_scheme(value) else {
        if value.is_empty() {
            return blocked(value, reason::UNRESOLVED_TARGET);
        }
        // A relative target: the engine resolves it against the current page.
        return web(value);
    };
    if is_http_scheme(scheme) || is_document_scheme(scheme) {
        return web(value);
    }
    let reason = if scheme.eq_ignore_ascii_case("intent") {
        reason::APP_LINK_INTENT
    } else {
        reason::EXTERNAL_APP_SCHEME
    };
    let fallback = fallback_url(value);
    let launchable = launchable_url(value).or_else(|| fallback.clone());
    if launchable.is_none() && fallback.is_none() {
        return blocked(value, reason);
    }
    external(value, reason, launchable, fallback)
}

/// The displayed address of a page or a link label: scheme plus host only, so a
/// record never carries a query string or a share password.
pub fn display_host(url: &str) -> String {
    host_of(url).unwrap_or_else(|| "local".to_string())
}

fn web(url: &str) -> Value {
    json!({
        "route": route::WEB_VIEW,
        "url": url,
        "reason": if split_scheme(url).is_some_and(|(scheme, _)| is_document_scheme(scheme)) {
            reason::BROWSER_DOCUMENT_SCHEME
        } else {
            reason::WEB_DOCUMENT
        },
        "displayHost": display_host(url),
    })
}

fn external(
    url: &str,
    reason: &str,
    launchable: Option<String>,
    fallback: Option<String>,
) -> Value {
    json!({
        "route": route::EXTERNAL_APP,
        "url": url,
        "reason": reason,
        "launchableUrl": launchable,
        "fallbackUrl": fallback,
        "displayHost": display_host(url),
    })
}

fn blocked(url: &str, reason: &str) -> Value {
    json!({
        "route": route::BLOCKED,
        "url": url,
        "reason": reason,
        "displayHost": display_host(url),
    })
}

/// Address bar text without the share note a pasted link often carries.
///
/// Upstream cuts a known share URL out of the pasted line; the generic rule
/// keeps the same effect for any http(s) target: the target ends at the first
/// whitespace and the note behind it is dropped.
fn clean_input(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return trimmed.to_string();
    }
    match trimmed.find(char::is_whitespace) {
        Some(index) => trimmed[..index].to_string(),
        None => trimmed.to_string(),
    }
}

/// Splits `scheme:rest` when `value` carries a real scheme.
fn split_scheme(value: &str) -> Option<(&str, &str)> {
    let colon = value.find(':')?;
    let scheme = &value[..colon];
    if scheme.is_empty() {
        return None;
    }
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.'))
    {
        return None;
    }
    Some((scheme, &value[colon + 1..]))
}

fn is_http_scheme(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// Document schemes the engine renders itself.
///
/// Routing these to an application cancelled the navigation and left the page
/// stalled, which is the bug upstream recorded against `about:`/`data:` links.
fn is_document_scheme(scheme: &str) -> bool {
    ["about", "data", "blob", "javascript"]
        .iter()
        .any(|candidate| scheme.eq_ignore_ascii_case(candidate))
}

/// Whether the whole value is a bare host, optionally followed by `:` or `/`.
///
/// This is upstream's `HOST_PATTERN` under Java `Matcher.matches`, which requires
/// the entire value to match instead of any part of it.
fn is_host_like(value: &str) -> bool {
    let head = value.split([':', '/']).next().unwrap_or("");
    if head.is_empty() {
        return false;
    }
    if head.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let mut labels: Vec<&str> = head.split('.').collect();
    let Some(top) = labels.pop() else {
        return false;
    };
    if labels.is_empty()
        || top.len() < 2
        || !top.chars().all(|character| character.is_ascii_alphabetic())
    {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && label
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
    })
}

/// Scheme plus host of one target, lowercased, without userinfo or port.
fn host_of(value: &str) -> Option<String> {
    let (_, rest) = split_scheme(value.trim())?;
    let after = rest.strip_prefix("//").unwrap_or(rest);
    let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..authority_end];
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host_port.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host_port.split(':').next().unwrap_or(""),
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

/// The URI a platform opener can start for an application owned target.
///
/// A plain scheme target is already launchable. An `intent://` link is not: an
/// Android intent carries its target in the `#Intent;...;end` extras, so the port
/// rebuilds `<scheme>://<body>` from the declared `scheme` extra. Extras other
/// than the target are dropped, which the README states as the platform limit.
fn launchable_url(value: &str) -> Option<String> {
    let (scheme, rest) = split_scheme(value.trim())?;
    if !scheme.eq_ignore_ascii_case("intent") {
        return Some(value.trim().to_string());
    }
    let body = rest.strip_prefix("//").unwrap_or(rest);
    let body = body.split('#').next().unwrap_or(body);
    let target = intent_extra(value, "scheme").or_else(|| intent_extra(value, "package"))?;
    if body.is_empty() {
        return None;
    }
    Some(format!("{target}://{body}"))
}

/// The http(s) page an application link declares as its in-engine fallback.
fn fallback_url(value: &str) -> Option<String> {
    let (_, rest) = split_scheme(value.trim())?;
    let without_fragment = rest.split('#').next().unwrap_or(rest);
    if let Some(query) = without_fragment.split('?').nth(1) {
        for pair in query.split('&') {
            let mut parts = pair.splitn(2, '=');
            let _name = parts.next();
            if let Some(candidate) = parts.next() {
                if let Some(url) = http_value(candidate) {
                    return Some(url);
                }
            }
        }
    }
    for pair in value.split(';') {
        let entry = pair.trim();
        for key in ["S.browser_fallback_url=", "browser_fallback_url="] {
            if let Some(candidate) = entry.strip_prefix(key) {
                if let Some(url) = http_value(candidate) {
                    return Some(url);
                }
            }
        }
    }
    None
}

/// One named extra out of an `intent://` link's fragment.
fn intent_extra(value: &str, name: &str) -> Option<String> {
    let fragment = value.split('#').nth(1)?;
    for pair in fragment.split(';') {
        let entry = pair.trim();
        let entry = entry
            .strip_prefix("S.")
            .or_else(|| entry.strip_prefix("B."))
            .unwrap_or(entry);
        let Some((key, candidate)) = entry.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case(name) {
            let text = percent_decode(candidate).trim().to_string();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// Accepts a candidate only when it is an http(s) address.
fn http_value(candidate: &str) -> Option<String> {
    let text = percent_decode(candidate).trim().to_string();
    let (scheme, _) = split_scheme(&text)?;
    if is_http_scheme(scheme) {
        Some(text)
    } else {
        None
    }
}

/// `application/x-www-form-urlencoded` encoding, matching the upstream
/// `URLEncoder.encode` call that builds the search target.
fn form_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push(HEX[(other >> 4) as usize] as char);
                out.push(HEX[(other & 0x0f) as usize] as char);
            }
        }
    }
    out
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Percent decoding that leaves `+` alone, matching `Uri.decode` upstream.
pub(crate) fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_value(bytes[index + 1]);
            let low = hex_value(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn resolve(operation: &str, key: &str, value: &str) -> Value {
        super::super::dispatch_operation(
            "navigation.resolve",
            &json!({ "operation": operation, key: value }),
            None,
        )
        .expect("a navigation resolution needs no engine")
    }

    #[test]
    fn the_operation_is_declared_to_the_central_dispatch() {
        assert!(super::super::OPERATIONS.contains(&"navigation.resolve"));
    }

    #[test]
    fn empty_input_opens_the_home_page() {
        let value = resolve("resolveInput", "input", "   ");
        assert_eq!(value["route"], route::WEB_VIEW);
        assert_eq!(value["url"], HOME_URL);
    }

    #[test]
    fn a_bare_host_becomes_https() {
        let value = resolve("resolveInput", "input", "example.com/a?b=1");
        assert_eq!(value["url"], "https://example.com/a?b=1");
        assert_eq!(value["displayHost"], "example.com");
    }

    #[test]
    fn free_text_becomes_a_search() {
        let value = resolve("resolveInput", "input", "像素 游戏");
        assert_eq!(
            value["url"],
            format!("{SEARCH_URL}%E5%83%8F%E7%B4%A0+%E6%B8%B8%E6%88%8F")
        );
    }

    #[test]
    fn a_typed_https_target_is_kept_as_typed() {
        let value = resolve("resolveInput", "input", "  https://a.b/c?d=1  ");
        assert_eq!(value["url"], "https://a.b/c?d=1");
    }

    #[test]
    fn a_pasted_line_drops_the_note_behind_the_target() {
        let value = resolve("resolveInput", "input", "https://a.b/x 提取码:1234");
        assert_eq!(value["url"], "https://a.b/x");
    }

    #[test]
    fn http_and_relative_targets_stay_in_the_engine() {
        assert_eq!(
            resolve("decideRoute", "url", "https://a.b/c")["route"],
            route::WEB_VIEW
        );
        assert_eq!(
            resolve("decideRoute", "url", "/next")["route"],
            route::WEB_VIEW
        );
        assert_eq!(
            resolve("decideRoute", "url", "/next")["reason"],
            reason::WEB_DOCUMENT
        );
    }

    #[test]
    fn document_schemes_stay_in_the_engine() {
        let value = resolve("decideRoute", "url", "about:blank");
        assert_eq!(value["route"], route::WEB_VIEW);
        assert_eq!(value["reason"], reason::BROWSER_DOCUMENT_SCHEME);
    }

    #[test]
    fn an_intent_link_is_rebuilt_from_its_declared_scheme() {
        let value = resolve(
            "decideRoute",
            "url",
            "intent://scan/#Intent;scheme=zxing;package=com.example;end",
        );
        assert_eq!(value["route"], route::EXTERNAL_APP);
        assert_eq!(value["reason"], reason::APP_LINK_INTENT);
        assert_eq!(value["launchableUrl"], "zxing://scan/");
    }

    #[test]
    fn an_intent_link_without_a_target_falls_back_to_its_declared_page() {
        let value = resolve(
            "decideRoute",
            "url",
            "intent://x/#Intent;S.browser_fallback_url=https%3A%2F%2Fa.b%2F;end",
        );
        assert_eq!(value["route"], route::EXTERNAL_APP);
        assert_eq!(value["launchableUrl"], "https://a.b/");
        assert_eq!(value["fallbackUrl"], "https://a.b/");
    }

    #[test]
    fn an_app_scheme_is_handed_to_the_platform_opener() {
        let value = resolve("decideRoute", "url", "market://details?id=com.example");
        assert_eq!(value["route"], route::EXTERNAL_APP);
        assert_eq!(value["reason"], reason::EXTERNAL_APP_SCHEME);
        assert_eq!(value["launchableUrl"], "market://details?id=com.example");
    }

    #[test]
    fn a_target_with_no_owner_is_blocked() {
        let value = resolve("decideRoute", "url", "");
        assert_eq!(value["route"], route::BLOCKED);
        assert_eq!(value["reason"], reason::UNRESOLVED_TARGET);
        let value = resolve("decideRoute", "url", "intent://x/#Intent;end");
        assert_eq!(value["route"], route::BLOCKED);
        assert_eq!(value["reason"], reason::APP_LINK_INTENT);
    }

    #[test]
    fn an_unknown_operation_is_refused() {
        let error = super::super::dispatch_operation(
            "navigation.resolve",
            &json!({ "operation": "teleport", "input": "a.b" }),
            None,
        )
        .expect_err("only resolveInput and decideRoute exist");
        assert_eq!(error.code, super::super::error_codes::INVALID_REQUEST);
    }
}
