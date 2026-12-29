//! Retry-aware HTTP client with Tier 1 conditional GET (`ETag` / `Last-Modified` -> `304`)
//! LRU caching and concurrency limiting, matching `src/providers/http.ts`.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;

use crate::domain::BoxFuture;
use crate::xml::{collapse_whitespace_trim, current_time_ms};

pub const DEFAULT_USER_AGENT: &str =
    "SportReporterBot/0.1 (+https://github.com/JustinBSG/Sport_Reporter)";
pub const HTTP_CACHE_MAX_ENTRIES: usize = 200;
pub const HTTP_CACHE_MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
pub const HTTP_CACHE_MAX_ENTRY_BYTES: usize = 512 * 1024;
pub const HTTP_CACHE_TTL_MS: i64 = 30 * 60 * 1000;
pub const HTTP_CACHE_SWEEP_INTERVAL: Duration = Duration::from_secs(5 * 60);

const JSON_ACCEPT: &str = "application/json";
const TEXT_ACCEPT: &str = "application/rss+xml, application/xml, text/xml;q=0.9, */*;q=0.8";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpFetchError {
    pub message: String,
    pub status: u16,
    pub url: String,
    pub snippet: String,
}

impl HttpFetchError {
    pub fn new(
        message: impl Into<String>,
        status: u16,
        url: impl Into<String>,
        snippet: impl Into<String>,
    ) -> Self {
        Self {
            message: message.into(),
            status,
            url: url.into(),
            snippet: snippet.into(),
        }
    }
}

impl fmt::Display for HttpFetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpFetchError {}

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub timeout: Duration,
    pub max_retries: usize,
    pub headers: Vec<(String, String)>,
    pub base_delay: Duration,
    pub skip_conditional_cache: bool,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            max_retries: 3,
            headers: Vec::new(),
            base_delay: Duration::from_millis(500),
            skip_conditional_cache: false,
        }
    }
}

impl FetchOptions {
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_max_retries(mut self, max_retries: usize) -> Self {
        self.max_retries = max_retries;
        self
    }

    pub fn with_base_delay(mut self, base_delay: Duration) -> Self {
        self.base_delay = base_delay;
        self
    }

    pub fn with_header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }

    pub fn with_skip_conditional_cache(mut self, skip: bool) -> Self {
        self.skip_conditional_cache = skip;
        self
    }
}

#[derive(Debug, Clone)]
pub struct RawHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl RawHttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn is_success(&self) -> bool {
        (200..=299).contains(&self.status)
    }

    pub fn text_lossy(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Low-level HTTP transport abstraction for deterministic unit testing.
pub trait HttpTransport: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<RawHttpResponse, String>>;
}

/// High-level JSON/text fetcher interface so league providers are cleanly mockable.
pub trait HttpClient: Send + Sync {
    fn fetch_json<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, Result<Value, HttpFetchError>>;

    fn fetch_text<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>>;
}

#[derive(Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .build()
            .expect("failed to build reqwest client");
        Self { client }
    }

    pub fn from_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl Default for ReqwestTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpTransport for ReqwestTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<RawHttpResponse, String>> {
        Box::pin(async move {
            let mut header_map = HeaderMap::new();
            for (k, v) in headers {
                let name = HeaderName::from_bytes(k.as_bytes())
                    .map_err(|e| format!("Invalid header name '{k}': {e}"))?;
                let value = HeaderValue::from_str(v)
                    .map_err(|e| format!("Invalid header value for '{k}': {e}"))?;
                header_map.insert(name, value);
            }

            let response = self
                .client
                .get(url)
                .headers(header_map)
                .timeout(timeout)
                .send()
                .await
                .map_err(|e| e.to_string())?;

            let status = response.status().as_u16();
            let resp_headers = response
                .headers()
                .iter()
                .filter_map(|(k, v)| {
                    v.to_str()
                        .ok()
                        .map(|val| (k.as_str().to_owned(), val.to_owned()))
                })
                .collect();

            // Never buffer the body on 304 Not Modified responses.
            if status == 304 {
                drop(response);
                return Ok(RawHttpResponse {
                    status,
                    headers: resp_headers,
                    body: Vec::new(),
                });
            }

            let body = response.bytes().await.map_err(|e| e.to_string())?.to_vec();

            Ok(RawHttpResponse {
                status,
                headers: resp_headers,
                body,
            })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HttpCacheKind {
    Json,
    Text,
}

impl HttpCacheKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "text",
        }
    }
}

#[derive(Debug, Clone)]
struct CachedHttpEntry {
    body: String,
    bytes: usize,
    etag: Option<String>,
    last_modified: Option<String>,
    last_accessed_at: i64,
}

struct ConditionalCacheState {
    entries: HashMap<String, CachedHttpEntry>,
    order: VecDeque<String>,
    total_bytes: usize,
    sweep_handle: Option<AbortHandle>,
}

impl ConditionalCacheState {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
            sweep_handle: None,
        }
    }

    fn remove_key(&mut self, key: &str) -> Option<CachedHttpEntry> {
        let removed = self.entries.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        self.order.retain(|k| k != key);
        Some(removed)
    }

    fn stop_sweep_if_empty(&mut self) {
        if self.entries.is_empty() {
            if let Some(handle) = self.sweep_handle.take() {
                handle.abort();
            }
        }
    }

    fn get_valid(&mut self, key: &str, now_ms: i64) -> Option<CachedHttpEntry> {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|e| now_ms.saturating_sub(e.last_accessed_at) >= HTTP_CACHE_TTL_MS);
        if expired {
            self.remove_key(key);
            self.stop_sweep_if_empty();
            return None;
        }
        self.entries.get(key).cloned()
    }

    fn touch_if_matching(
        &mut self,
        key: &str,
        expected_etag: &Option<String>,
        expected_last_modified: &Option<String>,
        now_ms: i64,
    ) {
        let matches = self.entries.get(key).is_some_and(|entry| {
            entry.etag == *expected_etag && entry.last_modified == *expected_last_modified
        });
        if matches {
            if let Some(entry) = self.entries.get_mut(key) {
                entry.last_accessed_at = now_ms;
            }
            self.order.retain(|k| k != key);
            self.order.push_back(key.to_owned());
        }
    }

    fn insert(
        &mut self,
        key: String,
        body: String,
        etag: Option<String>,
        last_modified: Option<String>,
        now_ms: i64,
    ) {
        let bytes = body.len();
        self.remove_key(&key);
        while self.entries.len() >= HTTP_CACHE_MAX_ENTRIES
            || (!self.entries.is_empty() && self.total_bytes + bytes > HTTP_CACHE_MAX_TOTAL_BYTES)
        {
            let Some(oldest_key) = self.order.pop_front() else {
                break;
            };
            if let Some(oldest) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(oldest.bytes);
            }
        }
        self.order.push_back(key.clone());
        self.total_bytes += bytes;
        self.entries.insert(
            key,
            CachedHttpEntry {
                body,
                bytes,
                etag,
                last_modified,
                last_accessed_at: now_ms,
            },
        );
    }

    fn sweep(&mut self, now_ms: i64) -> usize {
        let expired_keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| now_ms.saturating_sub(entry.last_accessed_at) >= HTTP_CACHE_TTL_MS)
            .map(|(k, _)| k.clone())
            .collect();
        let evicted = expired_keys.len();
        for key in expired_keys {
            self.remove_key(&key);
        }
        self.stop_sweep_if_empty();
        evicted
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.total_bytes = 0;
        if let Some(handle) = self.sweep_handle.take() {
            handle.abort();
        }
    }
}

pub type ClockFn = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct DefaultHttpClient {
    transport: Arc<dyn HttpTransport>,
    cache: Arc<Mutex<ConditionalCacheState>>,
    clock: ClockFn,
}

impl DefaultHttpClient {
    pub fn new() -> Self {
        Self::with_transport_and_clock(Arc::new(ReqwestTransport::new()), Arc::new(current_time_ms))
    }

    pub fn with_transport(transport: Arc<dyn HttpTransport>) -> Self {
        Self::with_transport_and_clock(transport, Arc::new(current_time_ms))
    }

    pub fn with_transport_and_clock(transport: Arc<dyn HttpTransport>, clock: ClockFn) -> Self {
        Self {
            transport,
            cache: Arc::new(Mutex::new(ConditionalCacheState::new())),
            clock,
        }
    }

    pub fn sweep_cache(&self, now_ms: i64) -> usize {
        self.cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .sweep(now_ms)
    }

    pub fn clear_cache(&self) {
        self.cache.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    pub fn cache_stats(&self) -> (usize, usize) {
        let state = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        (state.entries.len(), state.total_bytes)
    }

    pub fn has_active_sweep_timer(&self) -> bool {
        self.cache
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .sweep_handle
            .is_some()
    }

    fn ensure_sweep_timer(&self) {
        let mut state = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if state.sweep_handle.is_some() || state.entries.is_empty() {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let cache = Arc::clone(&self.cache);
        let clock = Arc::clone(&self.clock);
        let join = handle.spawn(async move {
            let mut interval = tokio::time::interval(HTTP_CACHE_SWEEP_INTERVAL);
            interval.tick().await;
            loop {
                interval.tick().await;
                let now_ms = clock();
                let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
                guard.sweep(now_ms);
                if guard.entries.is_empty() {
                    guard.sweep_handle = None;
                    break;
                }
            }
        });
        state.sweep_handle = Some(join.abort_handle());
    }

    async fn fetch_with_retry<T, F>(
        &self,
        kind: HttpCacheKind,
        url: &str,
        options: FetchOptions,
        default_accept: &str,
        parse_text: F,
    ) -> Result<T, HttpFetchError>
    where
        F: Fn(&str) -> Result<T, String>,
    {
        let base_headers = build_base_headers(default_accept, &options.headers);
        let use_conditional_cache =
            !options.skip_conditional_cache && !has_conditional_request_header(&base_headers);
        let cache_key = format!("{}:{}", kind.as_str(), url);
        let attempts = options.max_retries.max(1);
        let mut last_error: Option<HttpFetchError> = None;

        for attempt in 1..=attempts {
            let now_ms = (self.clock)();
            let cached_entry = if use_conditional_cache {
                self.cache
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get_valid(&cache_key, now_ms)
            } else {
                None
            };

            let mut request_headers = base_headers.clone();
            if let Some(ref cached) = cached_entry {
                if let Some(ref etag) = cached.etag {
                    upsert_header(&mut request_headers, "If-None-Match", etag);
                }
                if let Some(ref last_mod) = cached.last_modified {
                    upsert_header(&mut request_headers, "If-Modified-Since", last_mod);
                }
            }

            let response = match self
                .transport
                .get(url, &request_headers, options.timeout)
                .await
            {
                Ok(resp) => resp,
                Err(message) => {
                    let snippet = truncate_chars(&message, 300);
                    let err = HttpFetchError::new(
                        format!("Network error fetching {url}: {message}"),
                        0,
                        url,
                        snippet,
                    );
                    last_error = Some(err);
                    if attempt < attempts {
                        tokio::time::sleep(backoff_delay(options.base_delay, attempt)).await;
                        continue;
                    }
                    return Err(last_error.expect("error set above"));
                }
            };

            if response.status == 304 && use_conditional_cache {
                if let Some(cached) = cached_entry {
                    let touch_now = (self.clock)();
                    self.cache
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .touch_if_matching(
                            &cache_key,
                            &cached.etag,
                            &cached.last_modified,
                            touch_now,
                        );
                    return parse_text(&cached.body).map_err(|msg| {
                        HttpFetchError::new(
                            format!("Network error fetching {url}: {msg}"),
                            0,
                            url,
                            truncate_chars(&msg, 300),
                        )
                    });
                }
            }

            if !response.is_success() {
                let raw_text = response.text_lossy();
                let snippet = truncate_chars(&collapse_whitespace_trim(&raw_text), 300);
                let err = HttpFetchError::new(
                    format!("HTTP {} fetching {url}", response.status),
                    response.status,
                    url,
                    snippet,
                );
                if is_retryable_status(response.status) && attempt < attempts {
                    last_error = Some(err);
                    tokio::time::sleep(backoff_delay(options.base_delay, attempt)).await;
                    continue;
                }
                return Err(err);
            }

            let raw_text = response.text_lossy();
            let parsed = match parse_text(&raw_text) {
                Ok(val) => val,
                Err(message) => {
                    let err = HttpFetchError::new(
                        format!("Network error fetching {url}: {message}"),
                        0,
                        url,
                        truncate_chars(&message, 300),
                    );
                    last_error = Some(err);
                    if attempt < attempts {
                        tokio::time::sleep(backoff_delay(options.base_delay, attempt)).await;
                        continue;
                    }
                    return Err(last_error.expect("error set above"));
                }
            };

            if use_conditional_cache && response.status == 200 {
                let etag = response
                    .header("etag")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let last_modified = response
                    .header("last-modified")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let byte_length = raw_text.len();

                if (etag.is_some() || last_modified.is_some())
                    && byte_length <= HTTP_CACHE_MAX_ENTRY_BYTES
                {
                    let store_now = (self.clock)();
                    {
                        let mut guard = self.cache.lock().unwrap_or_else(|p| p.into_inner());
                        guard.insert(cache_key.clone(), raw_text, etag, last_modified, store_now);
                    }
                    self.ensure_sweep_timer();
                } else {
                    let mut guard = self.cache.lock().unwrap_or_else(|p| p.into_inner());
                    guard.remove_key(&cache_key);
                    guard.stop_sweep_if_empty();
                }
            }

            return Ok(parsed);
        }

        Err(last_error
            .unwrap_or_else(|| HttpFetchError::new(format!("Failed fetching {url}"), 0, url, "")))
    }
}

impl Default for DefaultHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient for DefaultHttpClient {
    fn fetch_json<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, Result<Value, HttpFetchError>> {
        Box::pin(async move {
            self.fetch_with_retry(HttpCacheKind::Json, url, options, JSON_ACCEPT, |raw| {
                serde_json::from_str::<Value>(raw).map_err(|e| e.to_string())
            })
            .await
        })
    }

    fn fetch_text<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
        Box::pin(async move {
            self.fetch_with_retry(HttpCacheKind::Text, url, options, TEXT_ACCEPT, |raw| {
                Ok(raw.to_owned())
            })
            .await
        })
    }
}

fn build_base_headers(
    default_accept: &str,
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let mut headers = vec![
        ("User-Agent".to_owned(), DEFAULT_USER_AGENT.to_owned()),
        ("Accept".to_owned(), default_accept.to_owned()),
    ];
    for (k, v) in overrides {
        upsert_header(&mut headers, k, v);
    }
    headers
}

fn upsert_header(headers: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some((_, existing)) = headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
    {
        existing.clear();
        existing.push_str(value);
    } else {
        headers.push((key.to_owned(), value.to_owned()));
    }
}

fn has_conditional_request_header(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, _)| {
        k.eq_ignore_ascii_case("if-none-match") || k.eq_ignore_ascii_case("if-modified-since")
    })
}

fn is_retryable_status(status: u16) -> bool {
    status == 429 || (500..=599).contains(&status)
}

fn backoff_delay(base: Duration, attempt: usize) -> Duration {
    let shift = (attempt.saturating_sub(1)).min(16) as u32;
    base.saturating_mul(1u32 << shift)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

static GLOBAL_HTTP_CLIENT: LazyLock<DefaultHttpClient> = LazyLock::new(DefaultHttpClient::new);

pub fn default_http_client() -> &'static DefaultHttpClient {
    &GLOBAL_HTTP_CLIENT
}

pub async fn fetch_json(url: &str, options: FetchOptions) -> Result<Value, HttpFetchError> {
    default_http_client().fetch_json(url, options).await
}

pub async fn fetch_text(url: &str, options: FetchOptions) -> Result<String, HttpFetchError> {
    default_http_client().fetch_text(url, options).await
}

pub fn sweep_http_conditional_cache(now_ms: i64) -> usize {
    default_http_client().sweep_cache(now_ms)
}

pub fn clear_http_conditional_cache() {
    default_http_client().clear_cache();
}

/// Async concurrency limiter backed by a Tokio semaphore.
#[derive(Clone)]
pub struct ConcurrencyLimiter {
    semaphore: Arc<Semaphore>,
}

impl ConcurrencyLimiter {
    pub fn new(max: usize) -> Self {
        assert!(max >= 1, "Expected a positive concurrency limit");
        Self {
            semaphore: Arc::new(Semaphore::new(max)),
        }
    }

    pub async fn run<F, Fut, T>(&self, task: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = T>,
    {
        let _permit = self
            .semaphore
            .acquire()
            .await
            .expect("concurrency semaphore closed");
        task().await
    }
}

pub fn limit_concurrency(max: usize) -> ConcurrencyLimiter {
    ConcurrencyLimiter::new(max)
}
