use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use sr_core::domain::BoxFuture;
use sr_core::http::{HttpTransport, RawHttpResponse};
use sr_core::image_cache::{
    detect_image_mime, normalize_image_asset_url, FetchImageDataUriOptions, ImageCache,
    IMAGE_CACHE_SWEEP_INTERVAL, IMAGE_CACHE_TTL_MS,
};

const PNG_HEADER: &[u8] = &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

fn make_png(total_bytes: usize, marker: u8) -> Vec<u8> {
    let mut buf = vec![marker; total_bytes];
    let n = PNG_HEADER.len().min(total_bytes);
    buf[..n].copy_from_slice(&PNG_HEADER[..n]);
    buf
}

type MockImageHandler = Box<dyn Fn(&str) -> Result<RawHttpResponse, String> + Send + Sync>;

struct CountingImageTransport {
    calls: AtomicUsize,
    handler: MockImageHandler,
    delay: Duration,
}

impl CountingImageTransport {
    fn new(delay: Duration, handler: MockImageHandler) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            handler,
            delay,
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl HttpTransport for CountingImageTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        _headers: &'a [(String, String)],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<RawHttpResponse, String>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let res = (self.handler)(url);
        let delay = self.delay;
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            res
        })
    }
}

fn png_response(buf: Vec<u8>) -> Result<RawHttpResponse, String> {
    Ok(RawHttpResponse {
        status: 200,
        headers: vec![("content-type".to_owned(), "image/png".to_owned())],
        body: buf,
    })
}

fn opts() -> FetchImageDataUriOptions {
    FetchImageDataUriOptions::new("SportReporterTest/1.0")
}

#[test]
fn normalizes_image_urls_and_sniffs_magic_bytes() {
    assert_eq!(
        normalize_image_asset_url(Some("//cdn.example.com/a.png"), false, false),
        Some("https://cdn.example.com/a.png".to_owned())
    );
    assert_eq!(
        normalize_image_asset_url(
            Some("http://cdn.example.com/a.png?x=1&amp;y=2"),
            true,
            false
        ),
        Some("https://cdn.example.com/a.png?x=1&y=2".to_owned())
    );
    assert_eq!(
        normalize_image_asset_url(Some("data:image/png;base64,AA=="), false, false),
        None
    );
    assert_eq!(
        normalize_image_asset_url(Some("data:image/png;base64,AA=="), false, true),
        Some("data:image/png;base64,AA==".to_owned())
    );

    assert_eq!(
        detect_image_mime(&make_png(16, 1), None, true, false, false).as_deref(),
        Some("image/png")
    );
    assert_eq!(
        detect_image_mime(&[0xff, 0xd8, 0xff, 0xe0], None, true, false, false).as_deref(),
        Some("image/jpeg")
    );
    assert_eq!(
        detect_image_mime(b"RIFF0000WEBP", None, true, false, false).as_deref(),
        Some("image/webp")
    );
    assert_eq!(
        detect_image_mime(b"RIFF0000WEBP", None, false, false, false),
        None
    );
    assert_eq!(
        detect_image_mime(b"  <svg viewBox='0 0 1 1'></svg>", None, true, true, false).as_deref(),
        Some("image/svg+xml")
    );
    assert_eq!(
        detect_image_mime(
            b"not-magic",
            Some("image/gif; charset=utf-8"),
            true,
            false,
            true
        )
        .as_deref(),
        Some("image/gif")
    );
}

#[tokio::test]
async fn refreshes_sliding_ttl_and_releases_bytes_on_sweep_and_lookup() {
    let base = 1_000_000i64;
    let now = Arc::new(AtomicI64::new(base));
    let counter = Arc::new(AtomicUsize::new(0));
    let c2 = Arc::clone(&counter);
    let transport = CountingImageTransport::new(
        Duration::ZERO,
        Box::new(move |_| {
            let n = c2.fetch_add(1, Ordering::SeqCst) as u8;
            png_response(make_png(1_500_000, n))
        }),
    );
    let cache = ImageCache::with_transport_and_clock(
        transport.clone(),
        Arc::new({
            let now = Arc::clone(&now);
            move || now.load(Ordering::SeqCst)
        }),
    );

    // Insert 4 entries (~8 MB) at t=0
    for i in 0..4 {
        let res = cache
            .fetch_data_uri(Some(&format!("https://example.com/a-{i}.png")), &opts())
            .await;
        assert!(res.unwrap().starts_with("data:image/png;base64,"));
    }
    // Insert 4 entries (~8 MB) at t=15m (total ~16 MB)
    now.store(base + 15 * 60 * 1000, Ordering::SeqCst);
    for i in 0..4 {
        cache
            .fetch_data_uri(Some(&format!("https://example.com/b-{i}.png")), &opts())
            .await
            .unwrap();
    }
    assert_eq!(transport.calls(), 8);

    // At t=19m nothing expired; at t=20m sweep removes all 4 a-* entries
    assert_eq!(cache.sweep_expired(base + 19 * 60 * 1000), 0);
    assert_eq!(cache.sweep_expired(base + IMAGE_CACHE_TTL_MS), 4);

    // Inserting 4 c-* entries must keep all b-* entries cached because a-* bytes were freed
    now.store(base + IMAGE_CACHE_TTL_MS, Ordering::SeqCst);
    for i in 0..4 {
        cache
            .fetch_data_uri(Some(&format!("https://example.com/c-{i}.png")), &opts())
            .await
            .unwrap();
    }
    assert_eq!(transport.calls(), 12);
    for i in 0..4 {
        cache
            .fetch_data_uri(Some(&format!("https://example.com/b-{i}.png")), &opts())
            .await
            .unwrap();
    }
    assert_eq!(transport.calls(), 12);

    // Lookup-time expiration also frees bytes
    cache.clear();
    let t0 = base + 100_000_000;
    now.store(t0, Ordering::SeqCst);
    cache
        .fetch_data_uri(Some("https://example.com/expired.png"), &opts())
        .await
        .unwrap();
    now.store(t0 + 15 * 60 * 1000, Ordering::SeqCst);
    for i in 0..7 {
        cache
            .fetch_data_uri(Some(&format!("https://example.com/keep-{i}.png")), &opts())
            .await
            .unwrap();
    }
    assert_eq!(transport.calls(), 20);
    now.store(t0 + IMAGE_CACHE_TTL_MS + 1000, Ordering::SeqCst);
    cache
        .fetch_data_uri(Some("https://example.com/expired.png"), &opts())
        .await
        .unwrap();
    assert_eq!(transport.calls(), 21);
    for i in 0..7 {
        cache
            .fetch_data_uri(Some(&format!("https://example.com/keep-{i}.png")), &opts())
            .await
            .unwrap();
    }
    assert_eq!(transport.calls(), 21);
    cache.clear();
}

#[tokio::test(start_paused = true)]
async fn negative_caches_404_coalesces_inflight_and_stops_sweep_timer() {
    let base = 1_000_000i64;
    let now = Arc::new(AtomicI64::new(base));
    let transport = CountingImageTransport::new(
        Duration::from_millis(20),
        Box::new(|url| {
            if url.contains("missing") {
                Ok(RawHttpResponse {
                    status: 404,
                    headers: Vec::new(),
                    body: b"missing".to_vec(),
                })
            } else {
                png_response(make_png(32, 9))
            }
        }),
    );
    let cache = Arc::new(ImageCache::with_transport_and_clock(
        transport.clone(),
        Arc::new({
            let now = Arc::clone(&now);
            move || now.load(Ordering::SeqCst)
        }),
    ));

    // Coalesce 4 concurrent requests for the same URL
    let mut handles = Vec::new();
    for _ in 0..4 {
        let c = Arc::clone(&cache);
        handles.push(tokio::spawn(async move {
            c.fetch_data_uri(Some("https://example.com/shared.png"), &opts())
                .await
        }));
    }
    tokio::time::advance(Duration::from_millis(25)).await;
    for h in handles {
        assert!(h
            .await
            .unwrap()
            .unwrap()
            .starts_with("data:image/png;base64,"));
    }
    assert_eq!(transport.calls(), 1);
    assert!(cache.has_active_sweep_timer());

    // Negative cache 404 (auto-advances paused Tokio clock for the 20ms mock delay)
    assert!(cache
        .fetch_data_uri(Some("https://example.com/missing.png"), &opts())
        .await
        .is_none());
    assert_eq!(transport.calls(), 2);
    assert!(cache
        .fetch_data_uri(Some("https://example.com/missing.png"), &opts())
        .await
        .is_none());
    assert_eq!(transport.calls(), 2);

    // Advance past TTL -> periodic sweep clears entries and stops timer
    now.store(base + IMAGE_CACHE_TTL_MS + 1000, Ordering::SeqCst);
    tokio::task::yield_now().await;
    tokio::time::advance(IMAGE_CACHE_SWEEP_INTERVAL).await;
    tokio::task::yield_now().await;
    assert!(!cache.has_active_sweep_timer());
    assert_eq!(cache.stats(), (0, 0));
}
