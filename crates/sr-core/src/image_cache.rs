//! Shared bounded image data-URI cache with sliding TTL, negative caching, MIME sniffing,
//! and in-flight coalescing matching `src/providers/imageCache.ts`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::http::{ClockFn, ConcurrencyLimiter, HttpTransport, ReqwestTransport};
use crate::xml::current_time_ms;

pub const MAX_SHARED_IMAGE_CACHE_ENTRIES: usize = 180;
pub const MAX_SHARED_IMAGE_CACHE_BYTES: usize = 16 * 1024 * 1024;
pub const IMAGE_CACHE_TTL_MS: i64 = 20 * 60 * 1000;
pub const IMAGE_CACHE_SWEEP_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const DEFAULT_MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_millis(6000);
pub const DEFAULT_NEGATIVE_STATUSES: &[u16] = &[404];

pub type ImageTransformFn = Arc<dyn Fn(String) -> String + Send + Sync>;

#[derive(Clone)]
pub struct FetchImageDataUriOptions {
    pub user_agent: String,
    pub max_bytes: usize,
    pub timeout: Duration,
    pub allow_webp: bool,
    pub allow_svg: bool,
    pub allow_any_image_header: bool,
    pub negative_cache_statuses: Vec<u16>,
    pub decode_amp: bool,
    pub allow_non_http_url: bool,
    pub cache_key_suffix: Option<String>,
    pub transform: Option<ImageTransformFn>,
}

impl FetchImageDataUriOptions {
    pub fn new(user_agent: impl Into<String>) -> Self {
        Self {
            user_agent: user_agent.into(),
            max_bytes: DEFAULT_MAX_IMAGE_BYTES,
            timeout: DEFAULT_FETCH_TIMEOUT,
            allow_webp: true,
            allow_svg: false,
            allow_any_image_header: false,
            negative_cache_statuses: DEFAULT_NEGATIVE_STATUSES.to_vec(),
            decode_amp: false,
            allow_non_http_url: false,
            cache_key_suffix: None,
            transform: None,
        }
    }
}

pub fn normalize_image_asset_url(
    raw_url: Option<&str>,
    decode_amp: bool,
    allow_non_http_url: bool,
) -> Option<String> {
    let base = raw_url?.trim();
    let trimmed = if decode_amp && base.contains("&amp;") {
        base.replace("&amp;", "&")
    } else {
        base.to_owned()
    };
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("//") {
        return Some(format!("https:{trimmed}"));
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        return Some(format!("https://{rest}"));
    }
    if trimmed.starts_with("https://") {
        return Some(trimmed);
    }
    allow_non_http_url.then_some(trimmed)
}

pub fn detect_image_mime(
    buf: &[u8],
    header_content_type: Option<&str>,
    allow_webp: bool,
    allow_svg: bool,
    allow_any_image_header: bool,
) -> Option<String> {
    if buf.len() >= 4 && buf[0] == 0x89 && buf[1] == 0x50 && buf[2] == 0x4e && buf[3] == 0x47 {
        return Some("image/png".to_owned());
    }
    if buf.len() >= 3 && buf[0] == 0xff && buf[1] == 0xd8 && buf[2] == 0xff {
        return Some("image/jpeg".to_owned());
    }
    if buf.len() >= 12 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return allow_webp.then(|| "image/webp".to_owned());
    }
    if allow_svg {
        let prefix = &buf[..buf.len().min(256)];
        let head_text = String::from_utf8_lossy(prefix);
        let trimmed = head_text.trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
        {
            return Some("image/svg+xml".to_owned());
        }
    }
    let clean_header = header_content_type
        .and_then(|h| h.split(';').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    if clean_header == "image/png" || clean_header == "image/jpeg" {
        return Some(clean_header);
    }
    if allow_webp && clean_header == "image/webp" {
        return Some("image/webp".to_owned());
    }
    if allow_svg && clean_header == "image/svg+xml" {
        return Some("image/svg+xml".to_owned());
    }
    if allow_any_image_header && clean_header.starts_with("image/") {
        return Some(clean_header);
    }
    None
}

#[derive(Debug, Clone)]
struct CachedImageEntry {
    data_uri: Option<String>,
    bytes: usize,
    last_accessed_at: i64,
}

struct ImageCacheState {
    entries: HashMap<String, CachedImageEntry>,
    order: VecDeque<String>,
    total_bytes: usize,
    sweep_handle: Option<AbortHandle>,
}

impl ImageCacheState {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
            sweep_handle: None,
        }
    }

    fn remove_key(&mut self, key: &str) -> Option<CachedImageEntry> {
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

    fn get_and_touch(&mut self, key: &str, now_ms: i64) -> Option<Option<String>> {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|e| now_ms.saturating_sub(e.last_accessed_at) >= IMAGE_CACHE_TTL_MS);
        if expired {
            self.remove_key(key);
            self.stop_sweep_if_empty();
            return None;
        }
        let val = {
            let entry = self.entries.get_mut(key)?;
            entry.last_accessed_at = now_ms;
            entry.data_uri.clone()
        };
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_owned());
        Some(val)
    }

    fn sweep(&mut self, now_ms: i64) -> usize {
        let expired_keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                now_ms.saturating_sub(entry.last_accessed_at) >= IMAGE_CACHE_TTL_MS
            })
            .map(|(k, _)| k.clone())
            .collect();
        let evicted = expired_keys.len();
        for key in expired_keys {
            self.remove_key(&key);
        }
        self.stop_sweep_if_empty();
        evicted
    }

    fn insert(&mut self, key: String, data_uri: Option<String>, now_ms: i64) {
        self.remove_key(&key);
        let entry_bytes = data_uri.as_deref().map_or(0, str::len);
        if self.entries.len() >= MAX_SHARED_IMAGE_CACHE_ENTRIES
            || (!self.entries.is_empty()
                && self.total_bytes + entry_bytes > MAX_SHARED_IMAGE_CACHE_BYTES)
        {
            self.sweep(now_ms);
        }
        while self.entries.len() >= MAX_SHARED_IMAGE_CACHE_ENTRIES
            || (!self.entries.is_empty()
                && self.total_bytes + entry_bytes > MAX_SHARED_IMAGE_CACHE_BYTES)
        {
            let Some(oldest_key) = self.order.pop_front() else {
                break;
            };
            if let Some(oldest) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(oldest.bytes);
            }
        }
        self.order.push_back(key.clone());
        self.total_bytes += entry_bytes;
        self.entries.insert(
            key,
            CachedImageEntry {
                data_uri,
                bytes: entry_bytes,
                last_accessed_at: now_ms,
            },
        );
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

type InFlightReceiver = watch::Receiver<Option<Option<String>>>;

pub struct ImageCache {
    transport: Arc<dyn HttpTransport>,
    clock: ClockFn,
    limiter: ConcurrencyLimiter,
    state: Arc<Mutex<ImageCacheState>>,
    in_flight: Mutex<HashMap<String, InFlightReceiver>>,
}

impl ImageCache {
    pub fn new() -> Self {
        Self::with_transport_and_clock(Arc::new(ReqwestTransport::new()), Arc::new(current_time_ms))
    }

    pub fn with_transport_and_clock(transport: Arc<dyn HttpTransport>, clock: ClockFn) -> Self {
        Self {
            transport,
            clock,
            limiter: ConcurrencyLimiter::new(8),
            state: Arc::new(Mutex::new(ImageCacheState::new())),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    pub fn sweep_expired(&self, now_ms: i64) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .sweep(now_ms)
    }

    pub fn clear(&self) {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    pub fn stats(&self) -> (usize, usize) {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        (guard.entries.len(), guard.total_bytes)
    }

    pub fn has_active_sweep_timer(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .sweep_handle
            .is_some()
    }

    fn ensure_sweep_timer(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if guard.sweep_handle.is_some() || guard.entries.is_empty() {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state = Arc::clone(&self.state);
        let clock = Arc::clone(&self.clock);
        let join = handle.spawn(async move {
            let mut interval = tokio::time::interval(IMAGE_CACHE_SWEEP_INTERVAL);
            interval.tick().await;
            loop {
                interval.tick().await;
                let now_ms = clock();
                let mut guard = state.lock().unwrap_or_else(|p| p.into_inner());
                guard.sweep(now_ms);
                if guard.entries.is_empty() {
                    guard.sweep_handle = None;
                    break;
                }
            }
        });
        guard.sweep_handle = Some(join.abort_handle());
    }

    fn store(&self, cache_key: String, data_uri: Option<String>) {
        let now_ms = (self.clock)();
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.insert(cache_key, data_uri, now_ms);
        }
        self.ensure_sweep_timer();
    }

    pub async fn fetch_data_uri(
        &self,
        raw_url: Option<&str>,
        options: &FetchImageDataUriOptions,
    ) -> Option<String> {
        let url =
            normalize_image_asset_url(raw_url, options.decode_amp, options.allow_non_http_url)?;
        let cache_key = match options.cache_key_suffix {
            Some(ref suffix) => format!("{url}{suffix}"),
            None => url.clone(),
        };

        let now_ms = (self.clock)();
        if let Some(hit) = self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_and_touch(&cache_key, now_ms)
        {
            return hit;
        }

        let (tx, mut rx, is_leader) = {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(existing_rx) = in_flight.get(&cache_key) {
                (None, existing_rx.clone(), false)
            } else {
                let (tx, rx) = watch::channel(None);
                in_flight.insert(cache_key.clone(), rx.clone());
                (Some(tx), rx, true)
            }
        };

        if !is_leader {
            loop {
                if let Some(result) = rx.borrow().clone() {
                    return result;
                }
                if rx.changed().await.is_err() {
                    return None;
                }
            }
        }

        let tx = tx.expect("leader owns sender");
        let headers = vec![("User-Agent".to_owned(), options.user_agent.clone())];
        let result = self
            .limiter
            .run(|| async {
                let response = match self.transport.get(&url, &headers, options.timeout).await {
                    Ok(resp) => resp,
                    Err(_) => return None,
                };

                let content_length_too_large = response
                    .header("content-length")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .is_some_and(|len| len > options.max_bytes);

                if !response.is_success() || content_length_too_large {
                    if response.is_success()
                        || options.negative_cache_statuses.contains(&response.status)
                    {
                        self.store(cache_key.clone(), None);
                    }
                    return None;
                }

                if response.body.is_empty() || response.body.len() > options.max_bytes {
                    self.store(cache_key.clone(), None);
                    return None;
                }

                let mime = detect_image_mime(
                    &response.body,
                    response.header("content-type"),
                    options.allow_webp,
                    options.allow_svg,
                    options.allow_any_image_header,
                );
                let Some(mime) = mime else {
                    self.store(cache_key.clone(), None);
                    return None;
                };

                let raw_data_uri = format!(
                    "data:{mime};base64,{}",
                    BASE64_STANDARD.encode(&response.body)
                );
                let data_uri = match options.transform {
                    Some(ref transform) => transform(raw_data_uri),
                    None => raw_data_uri,
                };
                self.store(cache_key.clone(), Some(data_uri.clone()));
                Some(data_uri)
            })
            .await;

        let _ = tx.send(Some(result.clone()));
        self.in_flight
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&cache_key);
        result
    }
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

static SHARED_IMAGE_CACHE: LazyLock<ImageCache> = LazyLock::new(ImageCache::new);

pub fn shared_image_cache() -> &'static ImageCache {
    &SHARED_IMAGE_CACHE
}

pub async fn fetch_cached_image_data_uri(
    raw_url: Option<&str>,
    options: &FetchImageDataUriOptions,
) -> Option<String> {
    shared_image_cache().fetch_data_uri(raw_url, options).await
}

pub fn sweep_expired_image_cache(now_ms: i64) -> usize {
    shared_image_cache().sweep_expired(now_ms)
}

pub fn clear_shared_image_cache() {
    shared_image_cache().clear();
}
