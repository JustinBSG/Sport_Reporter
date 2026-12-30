use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sr_core::domain::BoxFuture;
use sr_core::http::{
    DefaultHttpClient, FetchOptions, HttpClient, HttpTransport, RawHttpResponse,
    HTTP_CACHE_MAX_ENTRY_BYTES, HTTP_CACHE_SWEEP_INTERVAL, HTTP_CACHE_TTL_MS,
};

struct RecordedRequest {
    url: String,
    headers: Vec<(String, String)>,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

type HandlerFn =
    Box<dyn Fn(&str, &[(String, String)]) -> Result<RawHttpResponse, String> + Send + Sync>;

struct MockTransport {
    responses: Mutex<VecDeque<Result<RawHttpResponse, String>>>,
    fallback: Option<HandlerFn>,
    requests: Mutex<Vec<RecordedRequest>>,
}

impl MockTransport {
    fn from_responses(items: Vec<Result<RawHttpResponse, String>>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(VecDeque::from(items)),
            fallback: None,
            requests: Mutex::new(Vec::new()),
        })
    }

    fn with_handler(handler: HandlerFn) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(VecDeque::new()),
            fallback: Some(handler),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn push(&self, resp: Result<RawHttpResponse, String>) {
        self.responses.lock().unwrap().push_back(resp);
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| RecordedRequest {
                url: r.url.clone(),
                headers: r.headers.clone(),
            })
            .collect()
    }
}

impl HttpTransport for MockTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<RawHttpResponse, String>> {
        self.requests.lock().unwrap().push(RecordedRequest {
            url: url.to_owned(),
            headers: headers.to_vec(),
        });
        let next = self.responses.lock().unwrap().pop_front();
        let res = match next {
            Some(item) => item,
            None => match &self.fallback {
                Some(handler) => handler(url, headers),
                None => Err("no mock response queued".to_owned()),
            },
        };
        Box::pin(async move { res })
    }
}

fn resp(status: u16, body: &str, headers: &[(&str, &str)]) -> Result<RawHttpResponse, String> {
    Ok(RawHttpResponse {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.as_bytes().to_vec(),
    })
}

fn make_client(transport: Arc<MockTransport>, now: Arc<AtomicI64>) -> DefaultHttpClient {
    DefaultHttpClient::with_transport_and_clock(
        transport,
        Arc::new(move || now.load(Ordering::SeqCst)),
    )
}

#[tokio::test]
async fn caches_etag_sends_if_none_match_and_isolates_json_mutations() {
    let now = Arc::new(AtomicI64::new(1_000_000));
    let transport = MockTransport::from_responses(vec![
        resp(
            200,
            r#"{"score":1,"nested":{"team":"LAL"}}"#,
            &[("ETag", "\"v1\"")],
        ),
        resp(304, "", &[]),
        resp(304, "", &[]),
    ]);
    let client = make_client(Arc::clone(&transport), now);
    let url = "https://api.example.com/game/1";

    let mut first = client
        .fetch_json(url, FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(first["score"], 1);
    assert_eq!(first["nested"]["team"], "LAL");
    assert!(transport.requests()[0].header("If-None-Match").is_none());

    first["score"] = serde_json::json!(999);
    first["nested"]["team"] = serde_json::json!("MUTATED");

    let mut second = client
        .fetch_json(url, FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(
        transport.requests()[1].header("If-None-Match"),
        Some("\"v1\"")
    );
    assert_eq!(second["score"], 1);
    assert_eq!(second["nested"]["team"], "LAL");

    second["nested"]["team"] = serde_json::json!("ALSO_MUTATED");
    let third = client
        .fetch_json(url, FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(third["nested"]["team"], "LAL");
    client.clear_cache();
}

#[tokio::test]
async fn caches_last_modified_for_text_without_colliding_with_json() {
    let last_modified = "Wed, 01 Jan 2026 00:00:00 GMT";
    let now = Arc::new(AtomicI64::new(1_000_000));
    let transport = MockTransport::from_responses(vec![
        resp(200, "<rss>feed</rss>", &[("Last-Modified", last_modified)]),
        resp(200, r#"{"kind":"json"}"#, &[("ETag", "\"json-1\"")]),
        resp(304, "", &[]),
        resp(304, "", &[]),
    ]);
    let client = make_client(Arc::clone(&transport), now);
    let url = "https://api.example.com/dual";

    assert_eq!(
        client
            .fetch_text(url, FetchOptions::default())
            .await
            .unwrap(),
        "<rss>feed</rss>"
    );
    assert_eq!(
        client
            .fetch_json(url, FetchOptions::default())
            .await
            .unwrap()["kind"],
        "json"
    );

    assert_eq!(
        client
            .fetch_text(url, FetchOptions::default())
            .await
            .unwrap(),
        "<rss>feed</rss>"
    );
    assert_eq!(
        transport.requests()[2].header("If-Modified-Since"),
        Some(last_modified)
    );
    assert!(transport.requests()[2].header("If-None-Match").is_none());

    assert_eq!(
        client
            .fetch_json(url, FetchOptions::default())
            .await
            .unwrap()["kind"],
        "json"
    );
    assert_eq!(
        transport.requests()[3].header("If-None-Match"),
        Some("\"json-1\"")
    );
    assert!(transport.requests()[3]
        .header("If-Modified-Since")
        .is_none());
    client.clear_cache();
}

#[tokio::test]
async fn clears_stale_entry_on_validatorless_200_and_enforces_512kb_utf8_cap() {
    let now = Arc::new(AtomicI64::new(1_000_000));
    let exact_body = "a".repeat(HTTP_CACHE_MAX_ENTRY_BYTES);
    let too_large = "中".repeat(200_000); // 600,000 UTF-8 bytes
    assert!(too_large.chars().count() < HTTP_CACHE_MAX_ENTRY_BYTES);
    assert!(too_large.len() > HTTP_CACHE_MAX_ENTRY_BYTES);

    let transport = MockTransport::from_responses(vec![
        resp(200, "v1", &[("ETag", "\"v1\"")]),
        resp(200, "v2-no-validator", &[]),
        resp(200, "v3", &[]),
        resp(200, &exact_body, &[("ETag", "\"exact\"")]),
        resp(304, "", &[]),
        resp(200, &too_large, &[("ETag", "\"too-big\"")]),
        resp(200, "fresh", &[]),
    ]);
    let client = make_client(Arc::clone(&transport), now);

    let no_val = "https://api.example.com/no-validator";
    assert_eq!(
        client
            .fetch_text(no_val, FetchOptions::default())
            .await
            .unwrap(),
        "v1"
    );
    assert_eq!(
        client
            .fetch_text(no_val, FetchOptions::default())
            .await
            .unwrap(),
        "v2-no-validator"
    );
    assert_eq!(
        transport.requests()[1].header("If-None-Match"),
        Some("\"v1\"")
    );
    assert_eq!(
        client
            .fetch_text(no_val, FetchOptions::default())
            .await
            .unwrap(),
        "v3"
    );
    assert!(transport.requests()[2].header("If-None-Match").is_none());
    assert!(!client.has_active_sweep_timer());

    let sized = "https://api.example.com/sized";
    assert_eq!(
        client
            .fetch_text(sized, FetchOptions::default())
            .await
            .unwrap(),
        exact_body
    );
    assert_eq!(
        client
            .fetch_text(sized, FetchOptions::default())
            .await
            .unwrap(),
        exact_body
    );
    assert_eq!(
        transport.requests()[4].header("If-None-Match"),
        Some("\"exact\"")
    );
    assert_eq!(
        client
            .fetch_text(sized, FetchOptions::default())
            .await
            .unwrap(),
        too_large
    );
    assert_eq!(
        client
            .fetch_text(sized, FetchOptions::default())
            .await
            .unwrap(),
        "fresh"
    );
    assert!(transport.requests()[6].header("If-None-Match").is_none());
    assert!(!client.has_active_sweep_timer());
}

#[tokio::test]
async fn evicts_lru_at_200_entry_cap_and_8mb_byte_budget() {
    let now = Arc::new(AtomicI64::new(1_000_000));
    let transport = MockTransport::with_handler(Box::new(|url, _| {
        resp(
            200,
            &format!("body-{url}"),
            &[("ETag", &format!("\"{url}\""))],
        )
    }));
    let client = make_client(Arc::clone(&transport), Arc::clone(&now));

    for i in 0..200 {
        let url = format!("https://api.example.com/item/{i}");
        client
            .fetch_text(&url, FetchOptions::default())
            .await
            .unwrap();
    }
    // Touch item/0 via 304 so item/1 becomes the LRU victim.
    transport.push(resp(304, "", &[]));
    client
        .fetch_text("https://api.example.com/item/0", FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(
        transport.requests()[200].header("If-None-Match"),
        Some("\"https://api.example.com/item/0\"")
    );

    client
        .fetch_text("https://api.example.com/item/200", FetchOptions::default())
        .await
        .unwrap();
    client
        .fetch_text("https://api.example.com/item/1", FetchOptions::default())
        .await
        .unwrap();
    assert!(transport.requests()[202].header("If-None-Match").is_none());
    client
        .fetch_text("https://api.example.com/item/0", FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(
        transport.requests()[203].header("If-None-Match"),
        Some("\"https://api.example.com/item/0\"")
    );

    client.clear_cache();
    let chunk = "x".repeat(HTTP_CACHE_MAX_ENTRY_BYTES);
    let big_transport = MockTransport::with_handler(Box::new(move |url, _| {
        resp(200, &chunk, &[("ETag", &format!("\"{url}\""))])
    }));
    let big_client = make_client(Arc::clone(&big_transport), now);
    for i in 0..17 {
        let url = format!("https://api.example.com/big/{i}");
        big_client
            .fetch_text(&url, FetchOptions::default())
            .await
            .unwrap();
    }
    big_client
        .fetch_text("https://api.example.com/big/0", FetchOptions::default())
        .await
        .unwrap();
    assert!(big_transport.requests()[17]
        .header("If-None-Match")
        .is_none());
    big_client
        .fetch_text("https://api.example.com/big/16", FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(
        big_transport.requests()[18].header("If-None-Match"),
        Some("\"https://api.example.com/big/16\"")
    );
    big_client.clear_cache();
}

#[tokio::test(start_paused = true)]
async fn expires_entries_with_sliding_ttl_and_stops_sweep_timer() {
    let start = 1_000_000i64;
    let now = Arc::new(AtomicI64::new(start));
    let transport = MockTransport::from_responses(vec![
        resp(200, "cached", &[("ETag", "\"t1\"")]),
        resp(304, "", &[]),
        resp(200, "refreshed", &[("ETag", "\"t2\"")]),
    ]);
    let client = make_client(Arc::clone(&transport), Arc::clone(&now));
    let url = "https://api.example.com/ttl";

    client
        .fetch_text(url, FetchOptions::default())
        .await
        .unwrap();
    assert!(client.has_active_sweep_timer());

    now.store(start + 20 * 60 * 1000, Ordering::SeqCst);
    assert_eq!(
        client
            .fetch_text(url, FetchOptions::default())
            .await
            .unwrap(),
        "cached"
    );
    assert_eq!(client.sweep_cache(start + HTTP_CACHE_TTL_MS), 0);

    now.store(start + 20 * 60 * 1000 + HTTP_CACHE_TTL_MS, Ordering::SeqCst);
    // Let the spawned sweep task register its interval timer, then advance past one sweep interval.
    tokio::task::yield_now().await;
    tokio::time::advance(HTTP_CACHE_SWEEP_INTERVAL).await;
    tokio::task::yield_now().await;
    assert!(!client.has_active_sweep_timer());
    assert_eq!(client.cache_stats(), (0, 0));

    assert_eq!(
        client
            .fetch_text(url, FetchOptions::default())
            .await
            .unwrap(),
        "refreshed"
    );
    assert!(transport.requests()[2].header("If-None-Match").is_none());
    client.clear_cache();
}

#[tokio::test]
async fn bypasses_cache_and_preserves_http_fetch_error_semantics() {
    let now = Arc::new(AtomicI64::new(1_000_000));
    let transport = MockTransport::from_responses(vec![
        resp(200, "cached", &[("ETag", "\"e1\"")]),
        resp(200, "skipped", &[("ETag", "\"e2\"")]),
        resp(304, "", &[]),
        resp(404, "not found", &[]),
        resp(500, "boom", &[]),
        resp(500, "boom again", &[]),
        resp(304, "", &[]),
        resp(200, "{bad json", &[("ETag", "\"bad\"")]),
        resp(200, r#"{"ok":true}"#, &[]),
    ]);
    let client = make_client(Arc::clone(&transport), now);
    let bypass_url = "https://api.example.com/bypass";

    client
        .fetch_text(bypass_url, FetchOptions::default())
        .await
        .unwrap();
    assert_eq!(
        client
            .fetch_text(
                bypass_url,
                FetchOptions::default().with_skip_conditional_cache(true),
            )
            .await
            .unwrap(),
        "skipped"
    );
    assert!(transport.requests()[1].header("If-None-Match").is_none());

    let err_304 = client
        .fetch_text(
            bypass_url,
            FetchOptions::default()
                .with_header("if-none-match", "\"custom\"")
                .with_max_retries(1),
        )
        .await
        .unwrap_err();
    assert_eq!(err_304.status, 304);
    assert_eq!(
        transport.requests()[2].header("if-none-match"),
        Some("\"custom\"")
    );

    let err_404 = client
        .fetch_json("https://api.example.com/404", FetchOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err_404.status, 404);

    let err_500 = client
        .fetch_text(
            "https://api.example.com/500",
            FetchOptions::default()
                .with_max_retries(2)
                .with_base_delay(Duration::from_millis(1)),
        )
        .await
        .unwrap_err();
    assert_eq!(err_500.status, 500);

    let uncached_304 = client
        .fetch_text("https://api.example.com/304", FetchOptions::default())
        .await
        .unwrap_err();
    assert_eq!(uncached_304.status, 304);

    let bad_json = client
        .fetch_json(
            "https://api.example.com/bad-json",
            FetchOptions::default().with_max_retries(1),
        )
        .await
        .unwrap_err();
    assert_eq!(bad_json.status, 0);

    let ok_json = client
        .fetch_json(
            "https://api.example.com/bad-json",
            FetchOptions::default().with_max_retries(1),
        )
        .await
        .unwrap();
    assert_eq!(ok_json["ok"], true);
    assert!(transport.requests()[8].header("If-None-Match").is_none());
    client.clear_cache();
}
