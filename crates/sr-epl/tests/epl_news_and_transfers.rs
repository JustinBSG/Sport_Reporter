use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde_json::json;
use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::Embed;
use sr_core::http::HttpFetchError;
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, NewsRepository,
    SettingsRepository, SubscriptionRepository,
};
use sr_epl::news_digest::{
    apply_epl_news_spoiler_shield, build_epl_news_digest_embeds, run_epl_news_digest,
    run_epl_transfer_watch, EmbedSender, EplNewsDigestDeps, EplNewsDigestPayload,
    EplNewsDigestTeamSection, EplTransferWatchDeps, GoogleNewsFetcher, HealthRecorder,
    TeamNewsFetcher, TransfersFetcher,
};
use sr_epl::news_provider::{
    build_epl_google_news_query, build_epl_league_transfer_news_query,
    is_confirmed_epl_transfer_headline, parse_epl_confirmed_transfers, parse_epl_rss_feed,
    EplNewsItem, EplNewsSource,
};

struct RecordingSender {
    sent: Mutex<Vec<(String, Embed)>>,
}

impl RecordingSender {
    fn new() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
        }
    }

    fn count(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

impl EmbedSender for RecordingSender {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>> {
        let mut guard = self.sent.lock().unwrap();
        let id = format!("m{}", guard.len() + 1);
        guard.push((channel_id.to_owned(), embed));
        Box::pin(async move { Ok(id) })
    }
}

struct RecordingWatchdog {
    successes: Mutex<Vec<String>>,
    failures: Mutex<Vec<(String, u16, String)>>,
}

impl RecordingWatchdog {
    fn new() -> Self {
        Self {
            successes: Mutex::new(Vec::new()),
            failures: Mutex::new(Vec::new()),
        }
    }
}

impl HealthRecorder for RecordingWatchdog {
    fn record_success(&self, provider_name: &str) {
        self.successes
            .lock()
            .unwrap()
            .push(provider_name.to_owned());
    }

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        err: &'a (dyn std::error::Error + Send + Sync + 'static),
    ) -> BoxFuture<'a, ()> {
        let status = err
            .downcast_ref::<HttpFetchError>()
            .map_or(0, |http| http.status);
        self.failures
            .lock()
            .unwrap()
            .push((provider_name.to_owned(), status, err.to_string()));
        Box::pin(async {})
    }
}

fn setup_db() -> (
    SettingsRepository,
    SubscriptionRepository,
    MatchRepository,
    NewsRepository,
) {
    let migrations_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let db = init_database(":memory:", &migrations_dir, None).expect("init in-memory db");
    let settings = SettingsRepository::new(db.clone());
    let subs = SubscriptionRepository::new(db.clone());
    let matches = MatchRepository::new(db.clone());
    let news = NewsRepository::new(db);
    subs.seed_team_catalog(&default_team_catalog())
        .expect("seed catalog");
    settings
        .set_news_channel("guild-1", Some("ch-news"), "Justin")
        .expect("set news channel");
    subs.add_subscription(&AddSubscriptionInput {
        guild_id: "guild-1".to_owned(),
        league_code: LeagueCode::Epl,
        external_team_id: "359".to_owned(),
        canonical_name: "Arsenal".to_owned(),
        added_by_id: "u1".to_owned(),
        added_by_name: "Justin".to_owned(),
    })
    .expect("add Arsenal sub");
    (settings, subs, matches, news)
}

fn dt(iso: &str) -> DateTime<Utc> {
    iso.parse().expect("valid ISO datetime")
}

#[tokio::test]
async fn filters_confirmed_transfers_stays_silent_when_empty_and_dedups_cross_stream() {
    let parsed = parse_epl_confirmed_transfers(&json!({
        "articles": [
            {
                "id": 901,
                "type": "HeadlineNews",
                "headline": "Declan Rice signs new five-year Arsenal contract extension",
                "published": "2026-12-17T22:30:00Z",
                "links": { "web": { "href": "https://www.espn.com/soccer/story/_/id/901" } }
            },
            {
                "id": 902,
                "type": "Story",
                "headline": "Transfer talk: Could Arsenal sign a new striker in January?",
                "published": "2026-12-17T23:00:00Z"
            }
        ]
    }))
    .expect("parse transfers");

    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].item_key, "epl_transfer:901");
    assert!(is_confirmed_epl_transfer_headline(
        "Liverpool complete signing of defender on loan deal"
    ));
    assert!(!is_confirmed_epl_transfer_headline(
        "Chelsea reportedly monitoring Ligue 1 forward"
    ));

    let (settings, subs, matches, news) = setup_db();
    let sender = Arc::new(RecordingSender::new());
    let now_t0 = dt("2026-12-18T00:00:00Z");

    let empty_transfers: TransfersFetcher = Arc::new(|| Box::pin(async { Ok(Vec::new()) }));
    let empty_google: GoogleNewsFetcher = Arc::new(|_| Box::pin(async { Ok(Vec::new()) }));
    let empty_res = run_epl_transfer_watch(EplTransferWatchDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: subs.clone(),
        match_repo: None,
        settings_repo: settings.clone(),
        news_repo: news.clone(),
        dispatcher: sender.clone(),
        watchdog: None,
        fetch_confirmed_transfers: Some(empty_transfers),
        fetch_google_news: Some(empty_google.clone()),
        fetch_league_transfer_news: None,
        now_provider: Some(Arc::new(move || now_t0)),
    })
    .await
    .expect("empty transfer watch ok");
    assert!(!empty_res.sent);
    assert_eq!(sender.count(), 0);

    let parsed_c = parsed.clone();
    let some_transfers: TransfersFetcher = Arc::new(move || {
        let items = parsed_c.clone();
        Box::pin(async move { Ok(items) })
    });
    let first_res = run_epl_transfer_watch(EplTransferWatchDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: subs.clone(),
        match_repo: None,
        settings_repo: settings.clone(),
        news_repo: news.clone(),
        dispatcher: sender.clone(),
        watchdog: None,
        fetch_confirmed_transfers: Some(some_transfers),
        fetch_google_news: Some(empty_google.clone()),
        fetch_league_transfer_news: None,
        now_provider: Some(Arc::new(move || now_t0)),
    })
    .await
    .expect("first transfer watch ok");
    assert!(first_res.sent);
    assert_eq!(first_res.item_count, 1);

    // Cross-stream dedup: article 901 must NOT repeat in scheduled EPL news digest.
    let now_t1 = dt("2026-12-18T01:00:00Z");
    let team_news_fetcher: TeamNewsFetcher = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![EplNewsItem {
                item_key: "epl_news:359:901".to_owned(),
                source: EplNewsSource::Espn,
                headline: "Declan Rice signs new five-year Arsenal contract extension".to_owned(),
                url: Some("https://www.espn.com/soccer/story/_/id/901".to_owned()),
                published_at: "2026-12-17T22:30:00Z".to_owned(),
            }])
        })
    });
    let digest_res = run_epl_news_digest(EplNewsDigestDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: subs,
        match_repo: matches,
        settings_repo: settings,
        news_repo: news,
        dispatcher: sender.clone(),
        watchdog: None,
        fetch_team_news: Some(team_news_fetcher),
        fetch_confirmed_transfers: None,
        fetch_google_news: Some(empty_google),
        fetch_league_transfer_news: None,
        now_provider: Some(Arc::new(move || now_t1)),
    })
    .await
    .expect("digest ok");
    assert!(!digest_res.sent);
    assert_eq!(sender.count(), 1);
}

#[tokio::test]
async fn dispatches_google_news_records_watchdog_failures_and_chunks_long_digests() {
    let (settings, subs, _matches, news) = setup_db();
    let sender = Arc::new(RecordingSender::new());
    let watchdog = Arc::new(RecordingWatchdog::new());
    let t1 = dt("2026-12-18T00:00:00Z");

    let empty_transfers: TransfersFetcher = Arc::new(|| Box::pin(async { Ok(Vec::new()) }));
    let google_ok: GoogleNewsFetcher = Arc::new(|_| {
        Box::pin(async {
            Ok(vec![EplNewsItem {
                item_key: "epl_gnews:ars1".to_owned(),
                source: EplNewsSource::GoogleNews,
                headline: "Official: Arsenal complete signing of defender on five-year contract"
                    .to_owned(),
                url: Some("https://example.com/ars1".to_owned()),
                published_at: "2026-12-17T23:00:00Z".to_owned(),
            }])
        })
    });

    let res = run_epl_transfer_watch(EplTransferWatchDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: subs.clone(),
        match_repo: None,
        settings_repo: settings.clone(),
        news_repo: news.clone(),
        dispatcher: sender.clone(),
        watchdog: Some(watchdog.clone()),
        fetch_confirmed_transfers: Some(empty_transfers),
        fetch_google_news: Some(google_ok),
        fetch_league_transfer_news: None,
        now_provider: Some(Arc::new(move || t1)),
    })
    .await
    .expect("google news transfer watch ok");
    assert!(res.sent);
    assert_eq!(sender.count(), 1);
    assert!(watchdog.failures.lock().unwrap().is_empty());

    // Three consecutive HTTP 404 failures on Google News RSS while ESPN transfers succeed.
    let fetch_404: GoogleNewsFetcher = Arc::new(|_| {
        Box::pin(async {
            Err(Box::new(HttpFetchError::new(
                "HTTP 404 fetching https://news.google.com/rss/search?q=arsenal",
                404,
                "https://news.google.com/rss/search?q=arsenal",
                "Not Found",
            )) as BoxError)
        })
    });

    for i in 0..3 {
        let transfers_i: TransfersFetcher = Arc::new(move || {
            Box::pin(async move {
                Ok(vec![EplNewsItem {
                    item_key: format!("epl_transfer:ok-{i}"),
                    source: EplNewsSource::EspnTransfer,
                    headline: format!("Arsenal complete signing #{} on permanent deal", i + 1),
                    url: Some(format!("https://www.espn.com/soccer/story/_/id/80{i}")),
                    published_at: format!("2026-12-18T0{i}:30:00Z"),
                }])
            })
        });
        let now_i = dt(&format!("2026-12-18T0{}:00:00Z", i + 1));
        run_epl_transfer_watch(EplTransferWatchDeps {
            guild_id: "guild-1".to_owned(),
            sub_repo: subs.clone(),
            match_repo: None,
            settings_repo: settings.clone(),
            news_repo: news.clone(),
            dispatcher: sender.clone(),
            watchdog: Some(watchdog.clone()),
            fetch_confirmed_transfers: Some(transfers_i),
            fetch_google_news: Some(fetch_404.clone()),
            fetch_league_transfer_news: None,
            now_provider: Some(Arc::new(move || now_i)),
        })
        .await
        .expect("transfer watch with 404 google ok");
    }

    assert_eq!(sender.count(), 4);
    let failures = watchdog.failures.lock().unwrap();
    assert_eq!(failures.len(), 3);
    assert!(failures
        .iter()
        .all(|(name, status, _)| name == "epl-google-news-rss" && *status == 404));
    let successes = watchdog.successes.lock().unwrap();
    assert_eq!(
        successes.iter().filter(|n| *n == "espn-epl-news").count(),
        4
    );

    // Multi-team chunked digest splits long fields and paginates embeds.
    let long_sections: Vec<EplNewsDigestTeamSection> = (0..7)
        .map(|t_idx| EplNewsDigestTeamSection {
            team_id: (300 + t_idx).to_string(),
            team_name: format!("Premier League Club {}", t_idx + 1),
            spoiler_shield_active: false,
            items: (0..5)
                .map(|i_idx| EplNewsItem {
                    item_key: format!("epl_news:{t_idx}:{i_idx}"),
                    source: EplNewsSource::Espn,
                    headline: format!(
                        "Club {} extended tactical matchday review, injury update, and manager press conference story #{} ahead of weekend fixture",
                        t_idx + 1,
                        i_idx + 1
                    ),
                    url: Some(format!(
                        "https://www.espn.com/soccer/story/_/id/900{t_idx}{i_idx}/long-tactical-premier-league-matchday-press-conference-story-slug-here"
                    )),
                    published_at: "2026-12-17T22:00:00Z".to_owned(),
                })
                .collect(),
        })
        .collect();
    let chunked = build_epl_news_digest_embeds(&EplNewsDigestPayload {
        generated_at: t1,
        window_start: None,
        sections: long_sections,
    });
    assert!(chunked.len() >= 2);
    assert!(chunked
        .iter()
        .flat_map(|e| e.fields.iter())
        .any(|f| f.name.ends_with("(cont.)")));
}

#[test]
fn parses_rss_queries_and_spoiler_shield() {
    assert_eq!(
        build_epl_google_news_query("\"Arsenal\""),
        "\"Arsenal\" (\"Premier League\" OR \"Champions League\" OR \"FA Cup\" OR \"Carabao Cup\")"
    );
    assert!(build_epl_league_transfer_news_query().contains("Premier League"));
    assert_eq!(
        apply_epl_news_spoiler_shield("Arsenal 4-1 Bournemouth match report", false),
        "||Arsenal 4-1 Bournemouth match report||"
    );
    assert_eq!(
        apply_epl_news_spoiler_shield("Arsenal beat Bournemouth at home", false),
        "||Arsenal beat Bournemouth at home||"
    );
    assert_eq!(
        apply_epl_news_spoiler_shield("Arsenal announce squad update", true),
        "||Arsenal announce squad update||"
    );
    assert_eq!(
        apply_epl_news_spoiler_shield("Arsenal announce squad update", false),
        "Arsenal announce squad update"
    );

    let xml = r#"<rss><channel><item><title>Arsenal confirm signing</title><link>https://example.com/a</link><pubDate>Fri, 18 Dec 2026 00:00:00 GMT</pubDate><guid>g1</guid></item></channel></rss>"#;
    let items = parse_epl_rss_feed(xml, 5);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].source, EplNewsSource::GoogleNews);
    assert!(items[0].item_key.starts_with("epl_gnews:"));
}
