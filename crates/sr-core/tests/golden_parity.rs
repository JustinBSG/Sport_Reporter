use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sr_core::domain::{LeagueCode, NewsStreamKey, TeamSubscription};
use sr_core::news_batch::{
    fetch_team_batch, get_news_report_window, sort_by_published_at_desc, HasPublishedAt,
    NewsFilter, NewsReportMode, NewsStore,
};
use sr_core::news_dedup::{
    build_news_fingerprint_keys, build_transaction_clause_keys, deduplicate_nba_transactions,
    extract_espn_article_id, extract_transaction_clauses, is_within_freshness_window,
    is_within_report_window, normalize_news_headline, normalize_news_url, TransactionLike,
    DIGEST_WINDOW_HOURS, HOURLY_WATCH_WINDOW_HOURS, MAX_NEWS_AGE_DAYS,
    NBA_TRANSACTION_WINDOW_HOURS, SEEN_NEWS_RETENTION_DAYS,
};
use sr_core::xml::{
    build_google_news_rss_url, decode_html_entities, hash_short, normalize_iso_timestamp,
    parse_date_ms, parse_rss_or_atom_entries, ParsedFeedEntry,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenFixture {
    news_cases: Vec<NewsCase>,
    transaction_cases: Vec<TransactionCase>,
    deduplicated_transactions: Vec<TxInput>,
    xml_input: String,
    xml_parsed: Vec<ParsedFeedEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsCase {
    input: NewsInput,
    normalized_url: Option<String>,
    normalized_headline: String,
    espn_article_id: Option<String>,
    fingerprint_keys: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewsInput {
    league: LeagueCode,
    item_key: String,
    url: Option<String>,
    headline: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TransactionCase {
    input: TxInput,
    clauses: Vec<String>,
    clause_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TxInput {
    team_id: Option<String>,
    description: String,
    published_at: String,
}

impl TransactionLike for TxInput {
    fn team_id(&self) -> Option<&str> {
        self.team_id.as_deref()
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn published_at(&self) -> &str {
        &self.published_at
    }
}

#[test]
fn matches_golden_news_dedup_and_xml_parity_fixture() {
    let raw = include_str!("fixtures/news_dedup_keys.json");
    let fixture: GoldenFixture = serde_json::from_str(raw).expect("valid golden fixture JSON");

    for case in &fixture.news_cases {
        assert_eq!(
            normalize_news_url(case.input.url.as_deref()),
            case.normalized_url,
            "normalizedUrl mismatch for {}",
            case.input.item_key
        );
        assert_eq!(
            normalize_news_headline(&case.input.headline),
            case.normalized_headline,
            "normalizedHeadline mismatch for {}",
            case.input.item_key
        );
        assert_eq!(
            extract_espn_article_id(&case.input.item_key, case.input.url.as_deref()),
            case.espn_article_id,
            "espnArticleId mismatch for {}",
            case.input.item_key
        );
        assert_eq!(
            build_news_fingerprint_keys(
                case.input.league,
                &case.input.item_key,
                case.input.url.as_deref(),
                &case.input.headline,
            ),
            case.fingerprint_keys,
            "fingerprintKeys mismatch for {}",
            case.input.item_key
        );
    }

    let tx_inputs: Vec<TxInput> = fixture
        .transaction_cases
        .iter()
        .map(|c| c.input.clone())
        .collect();
    for case in &fixture.transaction_cases {
        assert_eq!(
            extract_transaction_clauses(&case.input.description),
            case.clauses
        );
        assert_eq!(
            build_transaction_clause_keys(case.input.team_id.as_deref(), &case.input.description),
            case.clause_keys
        );
    }

    assert_eq!(
        deduplicate_nba_transactions(&tx_inputs, MAX_NEWS_AGE_DAYS),
        fixture.deduplicated_transactions
    );

    assert_eq!(
        parse_rss_or_atom_entries(&fixture.xml_input, 10),
        fixture.xml_parsed
    );
}

#[test]
fn sha256_hash_short_matches_standard_vectors() {
    assert_eq!(hash_short(""), "e3b0c44298fc1c14");
    assert_eq!(hash_short("abc"), "ba7816bf8f01cfea");
}

#[test]
fn sorts_unordered_rss_newest_first_and_parses_atom_and_entities() {
    let unordered_xml = r#"<?xml version="1.0"?>
      <rss><channel>
        <item><title>Old 1</title><link>https://example.com/1</link><pubDate>Mon, 09 Nov 2026 08:00:00 GMT</pubDate><guid>1</guid></item>
        <item><title>Old 2</title><link>https://example.com/2</link><pubDate>Tue, 10 Nov 2026 08:00:00 GMT</pubDate><guid>2</guid></item>
        <item><title>No Date</title><link>https://example.com/nd</link><guid>nd</guid></item>
        <item><title>Newest Buried</title><link>https://example.com/new</link><pubDate>Mon, 21 Dec 2026 11:00:00 GMT</pubDate><guid>new</guid></item>
        <item><title>Second Newest</title><link>https://example.com/new2</link><pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate><guid>new2</guid></item>
      </channel></rss>"#;

    let entries = parse_rss_or_atom_entries(unordered_xml, 2);
    assert_eq!(
        entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
        vec!["Newest Buried", "Second Newest"]
    );
    assert!(parse_rss_or_atom_entries(unordered_xml, 0).is_empty());

    let atom_xml = r#"<feed xmlns="http://www.w3.org/2005/Atom">
      <entry><title>First</title><link href="https://example.com/a1?x=1&amp;y=2" /><updated>2026-12-10T01:00:00Z</updated><id>a1</id></entry>
      <entry><title>Second</title><link href="https://example.com/a2" /><published>2026-12-12T01:00:00Z</published></entry>
    </feed>"#;
    let atom = parse_rss_or_atom_entries(atom_xml, 5);
    assert_eq!(atom.len(), 2);
    assert_eq!(atom[0].title, "Second");
    assert_eq!(atom[0].url.as_deref(), Some("https://example.com/a2"));
    assert_eq!(
        atom[1].url.as_deref(),
        Some("https://example.com/a1?x=1&y=2")
    );

    assert_eq!(
        decode_html_entities("  A &amp; B &#39;C&#39; &quot;D&quot; &lt;E&gt;&nbsp;&nbsp;"),
        "A & B 'C' \"D\" <E>"
    );
    assert_eq!(
        build_google_news_rss_url("Lakers trade (NBA)!"),
        "https://news.google.com/rss/search?q=Lakers%20trade%20(NBA)!&hl=en-US&gl=US&ceid=US:en"
    );
    assert_eq!(
        normalize_iso_timestamp(Some("2026-11-11T08:00Z")),
        "2026-11-11T08:00:00.000Z"
    );
    assert_eq!(
        normalize_iso_timestamp(Some("not-a-date")),
        "1970-01-01T00:00:00.000Z"
    );
}

struct MemoryNewsStore {
    seen: HashSet<String>,
    last_reported: Option<String>,
}

impl NewsStore for MemoryNewsStore {
    fn get_last_reported_at(&self, _guild_id: &str, _stream_key: NewsStreamKey) -> Option<String> {
        self.last_reported.clone()
    }

    fn has_seen(&self, item_key: &str) -> bool {
        self.seen.contains(item_key)
    }
}

#[derive(Clone)]
struct DatedItem {
    id: &'static str,
    published_at: &'static str,
}

impl HasPublishedAt for DatedItem {
    fn published_at(&self) -> &str {
        self.published_at
    }
}

#[test]
fn validates_dedup_constants_windows_and_news_filter() {
    assert_eq!(SEEN_NEWS_RETENTION_DAYS, 30);
    assert_eq!(MAX_NEWS_AGE_DAYS, 7);
    assert_eq!(DIGEST_WINDOW_HOURS, 12);
    assert_eq!(HOURLY_WATCH_WINDOW_HOURS, 2);
    assert_eq!(NBA_TRANSACTION_WINDOW_HOURS, 24);

    let now_ms = parse_date_ms("2026-12-21T13:00:00Z").unwrap();
    let default_win = get_news_report_window(NewsReportMode::Digest, now_ms, None);
    assert!(!default_win.used_last_report);
    assert_eq!(
        default_win.start_ms,
        parse_date_ms("2026-12-21T01:00:00Z").unwrap()
    );
    assert!(!is_within_report_window(
        "2026-12-21T01:00:00Z",
        &default_win
    ));
    assert!(is_within_report_window(
        "2026-12-21T01:00:01Z",
        &default_win
    ));
    assert!(is_within_report_window(
        "2026-12-21T13:00:00Z",
        &default_win
    ));
    assert!(!is_within_report_window(
        "2026-12-21T13:00:01Z",
        &default_win
    ));

    let jitter_win =
        get_news_report_window(NewsReportMode::Digest, now_ms, Some("2026-12-21T00:50:00Z"));
    assert!(jitter_win.used_last_report);
    assert!(is_within_freshness_window(
        "2026-12-15T13:00:00Z",
        now_ms,
        MAX_NEWS_AGE_DAYS
    ));
    assert!(!is_within_freshness_window(
        "2026-12-01T13:00:00Z",
        now_ms,
        MAX_NEWS_AGE_DAYS
    ));

    let mut seen_db = HashSet::new();
    seen_db.insert("fp:espn:50805584".to_owned());
    let store = MemoryNewsStore {
        seen: seen_db,
        last_reported: None,
    };
    let mut filter = NewsFilter::new(LeagueCode::Nba, &store, default_win);
    assert!(filter
        .filter_item(
            "news:13:50805584",
            Some("http://espn.com/nba/story/_/id/50805584/test?utm_source=x"),
            "2026-12-21T07:00:00Z",
            "Trade news headline"
        )
        .is_none());

    let kept = filter
        .filter_item(
            "news:13:99999",
            Some("https://www.espn.com/nba/story/_/id/99999/fresh"),
            "2026-12-21T08:00:00Z",
            "Fresh Lakers injury update headline",
        )
        .expect("fresh unique item kept");
    assert!(kept.contains(&"fp:espn:99999".to_owned()));
    // Duplicate within the same run via headline fingerprint must be dropped.
    assert!(filter
        .filter_item(
            "other:id",
            Some("https://example.com/mirror"),
            "2026-12-21T09:00:00Z",
            "Fresh Lakers injury update headline - Yahoo Sports",
        )
        .is_none());

    let sorted = sort_by_published_at_desc(&[
        DatedItem {
            id: "old",
            published_at: "2026-12-20T00:00:00Z",
        },
        DatedItem {
            id: "new",
            published_at: "2026-12-21T12:00:00Z",
        },
    ]);
    assert_eq!(sorted[0].id, "new");
    assert_eq!(sorted[1].id, "old");

    let distant = deduplicate_nba_transactions(
        &[
            TxInput {
                team_id: Some("13".to_owned()),
                description: "Waived C Lawson Lovering.".to_owned(),
                published_at: "2026-12-01T08:00:00Z".to_owned(),
            },
            TxInput {
                team_id: Some("13".to_owned()),
                description: "Waived C Lawson Lovering.".to_owned(),
                published_at: "2026-10-01T08:00:00Z".to_owned(),
            },
        ],
        MAX_NEWS_AGE_DAYS,
    );
    assert_eq!(distant.len(), 2);
}

#[tokio::test]
async fn fetch_team_batch_preserves_order_and_bounds_concurrency() {
    let subs: Vec<TeamSubscription> = (0..12)
        .map(|i| TeamSubscription {
            id: i,
            guild_id: "g1".to_owned(),
            league_code: LeagueCode::Nba,
            external_team_id: i.to_string(),
            canonical_name: format!("Team {i}"),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
            created_at: "2026-12-01T00:00:00.000Z".to_owned(),
        })
        .collect();

    let active = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));

    let results = fetch_team_batch(&subs, |sub, idx| {
        let active = Arc::clone(&active);
        let max_seen = Arc::clone(&max_seen);
        async move {
            let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(now_active, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            active.fetch_sub(1, Ordering::SeqCst);
            format!("{idx}:{}", sub.external_team_id)
        }
    })
    .await;

    assert!(max_seen.load(Ordering::SeqCst) <= 8);
    assert_eq!(
        results,
        (0..12).map(|i| format!("{i}:{i}")).collect::<Vec<_>>()
    );
}
