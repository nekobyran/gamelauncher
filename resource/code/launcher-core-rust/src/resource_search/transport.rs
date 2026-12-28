//! HTTP transport abstraction for the resource search.
//!
//! The search adapters never talk to sockets directly. They build a
//! [`HttpRequest`] and hand it to an [`HttpTransport`], so the local search host
//! uses the bundled `ureq` client on desktop and mobile alike.

use std::collections::BTreeMap;
use std::fmt::{Display, Formatter};
use std::time::Duration;

/// Upstream `SearchGal` buffers the whole response with a 15 second budget.
pub const HTTP_TIMEOUT_SECONDS: u64 = 15;

// GGBases rejects the upstream's appended product comments with HTTP 403.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum HttpMethod {
    Get,
    Post,
    Head,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub accept: Option<&'static str>,
    pub json_body: Option<String>,
    /// Form body sent as `application/x-www-form-urlencoded`.
    pub form_body: Option<String>,
    pub referer: Option<String>,
    pub bearer: Option<String>,
    /// Session cookie injected from a real browser login (never persisted here).
    pub cookie: Option<String>,
    /// User agent of the WebView the session cookie came from. Anti-bot checks
    /// bind a session to the client that created it, so the request has to keep
    /// using it instead of the search default.
    pub user_agent: Option<String>,
    /// Extra headers required by a specific upstream site.
    pub headers: Vec<(&'static str, String)>,
    /// Source-declared body encoding used only when the HTTP response has no
    /// explicit `charset` parameter. Sites such as Vector serve EUC-JP HTML
    /// with only a `<meta charset>` tag.
    pub response_charset: Option<&'static str>,
    /// Per-request total timeout. `None` inherits the transport default.
    pub timeout: Option<Duration>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            accept: None,
            json_body: None,
            form_body: None,
            referer: None,
            bearer: None,
            cookie: None,
            user_agent: None,
            headers: Vec::new(),
            response_charset: None,
            timeout: None,
        }
    }

    pub fn post_json(url: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            accept: Some("application/json"),
            json_body: Some(body.into()),
            form_body: None,
            referer: None,
            bearer: None,
            cookie: None,
            user_agent: None,
            headers: Vec::new(),
            response_charset: None,
            timeout: None,
        }
    }

    pub fn post_form(url: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            accept: Some("text/event-stream, application/x-ndjson, application/json"),
            json_body: None,
            form_body: Some(body.into()),
            referer: None,
            bearer: None,
            cookie: None,
            user_agent: None,
            headers: Vec::new(),
            response_charset: None,
            timeout: None,
        }
    }

    pub fn with_accept(mut self, accept: &'static str) -> Self {
        self.accept = Some(accept);
        self
    }

    pub fn with_referer(mut self, referer: impl Into<String>) -> Self {
        self.referer = Some(referer.into());
        self
    }

    pub fn with_bearer(mut self, token: impl Into<String>) -> Self {
        self.bearer = Some(token.into());
        self
    }

    pub fn with_cookie(mut self, cookie: impl Into<String>) -> Self {
        self.cookie = Some(cookie.into());
        self
    }

    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    pub fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn with_response_charset(mut self, charset: &'static str) -> Self {
        self.response_charset = Some(charset);
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    /// Address after redirects; used to build site links.
    pub final_url: String,
    pub content_type: String,
    pub body: String,
}

impl HttpResponse {
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportErrorCode {
    Timeout,
    Network,
    Tls,
    Unsupported,
}

impl TransportErrorCode {
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::Timeout => crate::resource_search::types::codes::TIMEOUT,
            Self::Network => crate::resource_search::types::codes::NETWORK,
            Self::Tls => crate::resource_search::types::codes::TLS,
            Self::Unsupported => "transport_unsupported",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransportError {
    pub code: TransportErrorCode,
    pub message: String,
}

impl TransportError {
    pub fn new(code: TransportErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(TransportErrorCode::Unsupported, message)
    }
}

impl Display for TransportError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code.as_code(), self.message)
    }
}

pub trait HttpTransport: Send + Sync {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;

    /// Whether this transport can reach the network at all. Used to report a
    /// single clear reason instead of one failure per source.
    fn is_available(&self) -> bool {
        true
    }
}

type SharedResponse = std::sync::Arc<std::sync::Mutex<Option<HttpResponse>>>;

/// One search job shares exact read requests across aliases. Distinct requests
/// hold separate locks, so an unrelated slow site never blocks another host.
/// The full request is the key, including browser session and timeout fields.
/// Responses live only as long as this job; transport and HTTP errors retry.
pub(super) struct SharedTransport<'a> {
    inner: &'a dyn HttpTransport,
    responses: std::sync::Mutex<BTreeMap<HttpRequest, SharedResponse>>,
}

impl<'a> SharedTransport<'a> {
    pub(super) fn new(inner: &'a dyn HttpTransport) -> Self {
        Self {
            inner,
            responses: std::sync::Mutex::new(BTreeMap::new()),
        }
    }
}

impl HttpTransport for SharedTransport<'_> {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        // Only replay read operations. Other POST endpoints can change remote
        // state even when their payload happens to be identical.
        if request.method == HttpMethod::Post && !request.url.ends_with("/api/fs/list") {
            return self.inner.send(request);
        }
        let response = self
            .responses
            .lock()
            .expect("shared search requests")
            .entry(request.clone())
            .or_default()
            .clone();
        let mut stored = response.lock().expect("shared search response");
        if let Some(response) = stored.as_ref() {
            return Ok(response.clone());
        }
        let response = self.inner.send(request)?;
        if response.is_ok() {
            *stored = Some(response.clone());
        }
        Ok(response)
    }

    fn is_available(&self) -> bool {
        self.inner.is_available()
    }
}

#[cfg(test)]
mod shared_request_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Barrier,
    };

    #[test]
    fn parallel_directory_rounds_reuse_their_existing_connections() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::{atomic::AtomicBool, Arc};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(AtomicUsize::new(0));
        let round = Arc::new(Barrier::new(64));
        let server_stop = Arc::clone(&stop);
        let server_connections = Arc::clone(&connections);
        let server = std::thread::spawn(move || {
            let mut workers = Vec::new();
            while !server_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        server_connections.fetch_add(1, Ordering::Relaxed);
                        let round = Arc::clone(&round);
                        workers.push(std::thread::spawn(move || {
                            stream.set_nonblocking(false).unwrap();
                            stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            for _ in 0..2 {
                                let mut line = String::new();
                                if reader.read_line(&mut line).unwrap_or(0) == 0 { break; }
                                loop {
                                    line.clear();
                                    reader.read_line(&mut line).unwrap();
                                    if line == "\r\n" { break; }
                                }
                                round.wait();
                                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: keep-alive\r\n\r\n[]").unwrap();
                            }
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("loopback listener: {error}"),
                }
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
        let transport = super::ureq_transport::UreqTransport::new_loopback();
        for _ in 0..2 {
            std::thread::scope(|scope| {
                for _ in 0..64 {
                    let transport = &transport;
                    scope.spawn(move || {
                        assert_eq!(
                            transport
                                .send(&HttpRequest::get(format!("http://{address}/index")))
                                .unwrap()
                                .body,
                            "[]"
                        );
                    });
                }
            });
        }
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();
        assert_eq!(
            connections.load(Ordering::Relaxed),
            64,
            "directory rounds must retain all 64 keep-alive connections"
        );
    }

    struct Counter(AtomicUsize);
    impl HttpTransport for Counter {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(HttpResponse {
                status: 200,
                final_url: request.url.clone(),
                content_type: "application/json".into(),
                body: "[]".into(),
            })
        }
    }

    #[test]
    fn concurrent_aliases_share_one_successful_index_request() {
        let backend = Counter(AtomicUsize::new(0));
        let shared = SharedTransport::new(&backend);
        let barrier = Barrier::new(12);
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| {
                    barrier.wait();
                    assert_eq!(
                        shared
                            .send(&HttpRequest::get("https://index.invalid/index.json"))
                            .unwrap()
                            .body,
                        "[]"
                    );
                });
            }
        });
        assert_eq!(backend.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn shared_requests_keep_all_session_and_payload_boundaries() {
        let backend = Counter(AtomicUsize::new(0));
        let shared = SharedTransport::new(&backend);
        let original =
            HttpRequest::post_json("https://index.invalid/api/fs/list", "{\"path\":\"/\"}");
        let variants = [
            original.clone(),
            original.clone().with_cookie("session=a"),
            original.clone().with_user_agent("browser"),
            original.clone().with_bearer("test-only"),
            original.clone().with_header("X-Test", "one"),
            original.clone().with_referer("https://origin.invalid"),
            original.clone().with_timeout(Duration::from_secs(3)),
            HttpRequest::post_json(original.url.clone(), "{\"path\":\"/Games\"}"),
        ];
        for request in &variants {
            shared.send(request).unwrap();
            shared.send(request).unwrap();
        }
        assert_eq!(backend.0.load(Ordering::Relaxed), variants.len());
        let separate_job = SharedTransport::new(&backend);
        separate_job.send(&original).unwrap();
        assert_eq!(backend.0.load(Ordering::Relaxed), variants.len() + 1);
    }

    #[test]
    fn transport_and_http_failures_are_not_replayed() {
        struct Retry(AtomicUsize);
        impl HttpTransport for Retry {
            fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
                match self.0.fetch_add(1, Ordering::Relaxed) {
                    0 => Err(TransportError::new(TransportErrorCode::Timeout, "fixture")),
                    attempt => Ok(HttpResponse {
                        status: if attempt == 1 { 503 } else { 200 },
                        final_url: request.url.clone(),
                        content_type: "text/plain".into(),
                        body: "ready".into(),
                    }),
                }
            }
        }
        let backend = Retry(AtomicUsize::new(0));
        let shared = SharedTransport::new(&backend);
        let request = HttpRequest::get("https://index.invalid/index.json");
        assert!(shared.send(&request).is_err());
        assert_eq!(shared.send(&request).unwrap().status, 503);
        assert_eq!(shared.send(&request).unwrap().status, 200);
        assert_eq!(shared.send(&request).unwrap().status, 200);
        assert_eq!(backend.0.load(Ordering::Relaxed), 3);
    }
}

/// Deterministic transport used by unit tests and by hosts that page responses
/// in from their own HTTP stack.
#[derive(Default)]
pub struct CannedTransport {
    responses: BTreeMap<String, HttpResponse>,
    errors: BTreeMap<String, TransportError>,
    pub requests: std::sync::Mutex<Vec<HttpRequest>>,
}

impl CannedTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_response(mut self, url: impl Into<String>, response: HttpResponse) -> Self {
        self.responses.insert(url.into(), response);
        self
    }

    pub fn with_error(mut self, url: impl Into<String>, error: TransportError) -> Self {
        self.errors.insert(url.into(), error);
        self
    }
}

impl HttpTransport for CannedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.requests
            .lock()
            .expect("canned transport mutex")
            .push(request.clone());
        if let Some(error) = self.errors.get(&request.url) {
            return Err(error.clone());
        }
        self.responses.get(&request.url).cloned().ok_or_else(|| {
            TransportError::unsupported(format!("no canned response for {}", request.url))
        })
    }
}

/// Transport for hosts that have no network stack wired in yet.
pub struct UnavailableTransport {
    pub reason: &'static str,
}

impl HttpTransport for UnavailableTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError::unsupported(self.reason))
    }

    fn is_available(&self) -> bool {
        false
    }
}

/// Trust anchors for TLS verification: Mozilla and the platform trust store.
///
/// Rustls alone only knows `webpki-roots`. A site whose chain ends in a root that
/// the bundled set does not carry yet is rejected with `UnknownIssuer` even
/// though the operating system trusts it. Loading the platform store on top keeps
/// every host that Windows, Linux and Android accept working, and a platform
/// without a readable store simply keeps the bundled roots.
pub fn root_store() -> rustls::RootCertStore {
    let mut store = rustls::RootCertStore::empty();
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let native = rustls_native_certs::load_native_certs();
    for certificate in native.certs {
        let _ = store.add(certificate);
    }
    store
}

/// The certificates a Let's Encrypt `YE`-generation chain needs to reach a trust
/// anchor that the bundled store already carries.
///
/// Let's Encrypt signs site certificates from `YE2`, whose path continues
/// `Root YE` → `ISRG Root X2` → `ISRG Root X1`. The missing chain certificates
/// are supplied as candidates, never as new trust anchors. `www.chgal.com` sends its leaf
/// without any intermediate at all, so a client that cannot fetch the missing
/// certificate from the leaf's `caIssuers` URL is left with an incomplete
/// chain — rustls reports `UnknownIssuer` while every browser accepts the site.
/// See `roots/README.md` for how each file is obtained and why the set has to be
/// refreshed when Let's Encrypt rotates.
fn chain_completion_certificates() -> Vec<rustls::pki_types::CertificateDer<'static>> {
    [
        &include_bytes!("roots/intermediate-ye2.der")[..],
        &include_bytes!("roots/root-ye-by-x2.der")[..],
        &include_bytes!("roots/root-x2-by-x1.der")[..],
    ]
    .into_iter()
    .map(|bytes| rustls::pki_types::CertificateDer::from(bytes.to_vec()))
    .collect()
}

/// Verified rustls client configuration for every HTTP client the crate builds.
///
/// The search transport and the browser download both talk to the same sites, so
/// they share this one anchor set instead of carrying two copies of the root
/// logic. The standard verifier checks the complete chain, including the
/// validity and constraints of the supplied intermediate certificates.
pub fn tls_config() -> rustls::ClientConfig {
    let verifier = rustls::client::WebPkiServerVerifier::builder(std::sync::Arc::new(root_store()))
        .build()
        .expect("Mozilla trust anchors");
    rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(std::sync::Arc::new(CompletingVerifier { verifier }))
        .with_no_client_auth()
}

#[derive(Debug)]
struct CompletingVerifier {
    verifier: std::sync::Arc<rustls::client::WebPkiServerVerifier>,
}

impl rustls::client::danger::ServerCertVerifier for CompletingVerifier {
    fn verify_server_cert(
        &self,
        certificate: &rustls::pki_types::CertificateDer<'_>,
        intermediates: &[rustls::pki_types::CertificateDer<'_>],
        server_name: &rustls::pki_types::ServerName<'_>,
        ocsp_response: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let mut chain = intermediates.to_vec();
        chain.extend(chain_completion_certificates());
        self.verifier
            .verify_server_cert(certificate, &chain, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.verifier
            .verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.verifier
            .verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.verifier.supported_verify_schemes()
    }
}

mod ureq_transport {
    use super::*;
    use std::io::Read;
    use std::sync::Arc;
    use ureq::Agent;

    const RESPONSE_BODY_LIMIT: usize = 10 * 1_024 * 1_024;

    fn response_body(
        response: ureq::Response,
        content_type_header: &str,
        fallback_charset: Option<&'static str>,
    ) -> std::io::Result<String> {
        let has_explicit_charset = content_type_header
            .to_ascii_lowercase()
            .contains("charset=");
        let Some(charset) = fallback_charset.filter(|_| !has_explicit_charset) else {
            return response.into_string();
        };
        let encoding = encoding_rs::Encoding::for_label(charset.as_bytes())
            .unwrap_or(encoding_rs::UTF_8);
        let mut body = Vec::new();
        response
            .into_reader()
            .take((RESPONSE_BODY_LIMIT + 1) as u64)
            .read_to_end(&mut body)?;
        if body.len() > RESPONSE_BODY_LIMIT {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "response too big for into_string",
            ));
        }
        let (text, _, _) = encoding.decode(&body);
        Ok(text.into_owned())
    }

    /// Real blocking HTTP transport backed by `ureq`.
    pub struct UreqTransport {
        agent: Agent,
    }

    impl UreqTransport {
        fn builder() -> ureq::AgentBuilder {
            ureq::AgentBuilder::new()
                // Keep a full directory wave per host and enough global capacity
                // for several directory sources plus ordinary API requests.
                .max_idle_connections_per_host(crate::resource_search::MAX_PARALLEL)
                .max_idle_connections(crate::resource_search::MAX_PARALLEL * 4)
                .timeout(Duration::from_secs(HTTP_TIMEOUT_SECONDS))
                .redirects(10)
                .user_agent(USER_AGENT)
                .tls_config(Arc::new(tls_config()))
        }

        pub fn new() -> Self {
            Self {
                agent: Self::builder().build(),
            }
        }

        #[cfg(test)]
        pub(super) fn new_loopback() -> Self {
            // Verify the HTTP pool directly, independent of a host proxy which
            // may open a separate origin connection for every forwarded call.
            Self {
                agent: Self::builder().try_proxy_from_env(false).build(),
            }
        }
    }

    impl Default for UreqTransport {
        fn default() -> Self {
            Self::new()
        }
    }

    impl HttpTransport for UreqTransport {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
            let mut builder = match request.method {
                HttpMethod::Get => self.agent.get(&request.url),
                HttpMethod::Post => self.agent.post(&request.url),
                HttpMethod::Head => self.agent.head(&request.url),
            };
            if let Some(timeout) = request.timeout {
                builder = builder.timeout(timeout);
            }
            if let Some(accept) = request.accept {
                builder = builder.set("Accept", accept);
            }
            if let Some(referer) = &request.referer {
                builder = builder.set("Referer", referer);
            }
            if let Some(bearer) = &request.bearer {
                builder = builder.set("Authorization", &format!("Bearer {bearer}"));
            }
            if let Some(cookie) = &request.cookie {
                builder = builder.set("Cookie", cookie);
            }
            if let Some(user_agent) = &request.user_agent {
                builder = builder.set("User-Agent", user_agent);
            }
            for (name, value) in &request.headers {
                builder = builder.set(name, value);
            }

            let outcome = if let Some(body) = &request.form_body {
                builder
                    .set("Content-Type", "application/x-www-form-urlencoded")
                    .send_string(body)
            } else if let Some(body) = &request.json_body {
                builder
                    .set("Content-Type", "application/json")
                    .send_string(body)
            } else {
                builder.call()
            };

            let response = match outcome {
                Ok(response) => response,
                Err(ureq::Error::Status(_, response)) => response,
                Err(ureq::Error::Transport(transport)) => {
                    return Err(classify_transport_error(&transport));
                }
            };

            let status = response.status();
            let final_url = response.get_url().to_string();
            let content_type_header = response
                .header("content-type")
                .unwrap_or_default()
                .to_string();
            let content_type = response.content_type().to_string();
            let body = if request.method == HttpMethod::Head {
                String::new()
            } else {
                response_body(response, &content_type_header, request.response_charset).map_err(
                    |error| TransportError::new(TransportErrorCode::Network, error.to_string()),
                )?
            };
            Ok(HttpResponse {
                status,
                final_url,
                content_type,
                body,
            })
        }
    }

    fn classify_transport_error(error: &ureq::Transport) -> TransportError {
        let message = error.to_string();
        let lowered = message.to_ascii_lowercase();
        let code = if lowered.contains("timed out") || lowered.contains("timeout") {
            TransportErrorCode::Timeout
        } else if lowered.contains("certificate")
            || lowered.contains("tls")
            || lowered.contains("ssl")
        {
            TransportErrorCode::Tls
        } else {
            TransportErrorCode::Network
        };
        TransportError::new(code, message)
    }
}

pub use ureq_transport::UreqTransport;

/// The transport the production search path uses. `UreqTransport` is always
/// compiled in, so every ABI this crate is built for searches over real HTTP
/// through Rust.
pub fn default_transport() -> &'static dyn HttpTransport {
    static TRANSPORT: std::sync::OnceLock<UreqTransport> = std::sync::OnceLock::new();
    TRANSPORT.get_or_init(UreqTransport::new)
}

#[cfg(test)]
mod tls_tests {
    use super::*;

    #[test]
    fn chain_completion_does_not_promote_an_intermediate_to_a_trust_anchor() {
        let mut intermediate = rustls::RootCertStore::empty();
        intermediate
            .add(chain_completion_certificates().remove(0))
            .unwrap();
        let intermediate = &intermediate.roots[0];
        assert!(!root_store()
            .roots
            .iter()
            .any(|root| root.subject == intermediate.subject
                && root.subject_public_key_info == intermediate.subject_public_key_info));
    }
}
