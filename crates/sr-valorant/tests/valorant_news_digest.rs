use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::Embed;
use sr_core::http::HttpFetchError;
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, NewsRepository,
    SettingsRepository, SubscriptionRepository,
};
use sr_valorant::{
    apply_valorant_news_spoiler_shield, build_valorant_google_news_query,
    build_valorant_news_digest_embeds, is_confirmed_valorant_roster_move, parse_valorant_rss_feed,
    run_valorant_news_digest, run_valorant_roster_watch, HealthReporter, NewsEmbedDispatcher,
    ValorantNewsDigestDeps, ValorantNewsDigestPayload, ValorantNewsDigestTeamSection,
    ValorantNewsItem,
};

fn migrations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}

struct RecordingDispatcher {
    sent: Arc<Mutex<Vec<(String, Embed)>>>,
}

impl NewsEmbedDispatcher for RecordingDispatcher {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        let ch = channel_id.to_owned();
        let sent = Arc::clone(&self.sent);
        Box::pin(async move {
            sent.lock().expect("lock").push((ch, embed));
            Ok(Some("m1".to_owned()))
        })
    }
}

type RecordedFailure = (String, String, Option<u16>);

struct RecordingHealth {
    failures: Arc<Mutex<Vec<RecordedFailure>>>,
}

impl HealthReporter for RecordingHealth {
    fn record_success(&self, _provider_name: &str) {}

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        error_message: &'a str,
        http_status: Option<u16>,
    ) -> BoxFuture<'a, ()> {
        let p = provider_name.to_owned();
        let msg = error_message.to_owned();
        let failures = Arc::clone(&self.failures);
        Box::pin(async move {
            failures.lock().expect("lock").push((p, msg, http_status));
        })
    }
}

fn parse_utc(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .expect("valid rfc3339")
        .with_timezone(&Utc)
}

#[test]
fn query_rss_parse_confirmed_move_and_spoiler_shield() {
    let query = build_valorant_google_news_query("Paper Rex");
    assert!(query.contains("\"Paper Rex\""));
    assert!(query.contains("VALORANT"));
    assert!(query.contains("VCT"));

    let rss = r#"<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>Paper Rex beats Leviatan 2-1 at Masters</title>
          <link>https://example.com/prx-lev</link>
          <pubDate>Sun, 20 Dec 2026 02:00:00 GMT</pubDate>
          <guid>val-1</guid>
        </item>
      </channel></rss>"#;
    let items = parse_valorant_rss_feed(rss, 5);
    assert_eq!(items.len(), 1);
    assert!(items[0].item_key.starts_with("val_gnews:"));
    assert_eq!(items[0].source, "google_news");

    assert!(is_confirmed_valorant_roster_move(
        "Official: Sentinels signs new controller for VCT 2027"
    ));
    assert!(!is_confirmed_valorant_roster_move(
        "Rumor: FNATIC exploring tryouts with EMEA duelist?"
    ));

    assert_eq!(
        apply_valorant_news_spoiler_shield("PRX beats LEV 2-1", false),
        "||PRX beats LEV 2-1||"
    );
    assert_eq!(
        apply_valorant_news_spoiler_shield("PRX bootcamps in Tokyo", false),
        "PRX bootcamps in Tokyo"
    );
    assert_eq!(
        apply_valorant_news_spoiler_shield("PRX bootcamps in Tokyo", true),
        "||PRX bootcamps in Tokyo||"
    );
}

#[tokio::test]
async fn deduplicates_watch_to_digest_reports_404_failures_and_chunks_embeds() {
    let db = init_database(":memory:", migrations_dir(), None).expect("init db");
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());
    let news_repo = NewsRepository::new(db);

    sub_repo
        .seed_team_catalog(&default_team_catalog())
        .expect("seed");
    settings_repo
        .set_news_channel("g1", Some("ch-news"), "Justin")
        .expect("news channel");
    settings_repo
        .set_health_channel("g1", Some("ch-health"), "Justin")
        .expect("health channel");
    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "g1".to_owned(),
            league_code: LeagueCode::Valorant,
            external_team_id: "prx".to_owned(),
            canonical_name: "Paper Rex".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("add sub");

    let sent = Arc::new(Mutex::new(Vec::new()));
    let dispatcher = RecordingDispatcher {
        sent: Arc::clone(&sent),
    };
    let failures = Arc::new(Mutex::new(Vec::new()));
    let health = RecordingHealth {
        failures: Arc::clone(&failures),
    };

    let now = parse_utc("2026-12-21T01:00:00Z");

    // Silent when empty
    let empty = run_valorant_roster_watch(&ValorantNewsDigestDeps {
        guild_id: "g1",
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &dispatcher,
        watchdog: Some(&health),
        fetch_google_news: Some(Arc::new(|_| Box::pin(async { Ok(Vec::new()) }))),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("empty watch");
    assert!(!empty.sent);
    assert!(sent.lock().expect("lock").is_empty());

    // Watch sends confirmed move and suppresses rumor
    let watch = run_valorant_roster_watch(&ValorantNewsDigestDeps {
        guild_id: "g1",
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &dispatcher,
        watchdog: Some(&health),
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![
                    ValorantNewsItem {
                        item_key: "val_gnews:1".to_owned(),
                        source: "google_news".to_owned(),
                        headline: "Official: Paper Rex signs star duelist for VCT Pacific 2027"
                            .to_owned(),
                        url: Some("https://example.com/prx-sign".to_owned()),
                        published_at: "2026-12-21T00:15:00Z".to_owned(),
                    },
                    ValorantNewsItem {
                        item_key: "val_gnews:2".to_owned(),
                        source: "google_news".to_owned(),
                        headline: "Rumor: Paper Rex considering roster swap?".to_owned(),
                        url: Some("https://example.com/prx-rumor".to_owned()),
                        published_at: "2026-12-21T00:20:00Z".to_owned(),
                    },
                ])
            })
        })),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("watch");
    assert!(watch.sent);
    assert_eq!(watch.item_count, 1);

    // Digest suppresses same headline from another URL (cross-stream dedup)
    let digest_now = parse_utc("2026-12-21T02:00:00Z");
    let digest_dup = run_valorant_news_digest(&ValorantNewsDigestDeps {
        guild_id: "g1",
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &dispatcher,
        watchdog: Some(&health),
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![ValorantNewsItem {
                    item_key: "val_gnews:99".to_owned(),
                    source: "google_news".to_owned(),
                    headline: "Paper Rex signs star duelist for VCT Pacific 2027 - VLR.gg"
                        .to_owned(),
                    url: Some("https://news.google.com/rss/articles/CBMiVal2?oc=5".to_owned()),
                    published_at: "2026-12-21T00:30:00Z".to_owned(),
                }])
            })
        })),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || digest_now)),
    })
    .await
    .expect("digest dup");
    assert!(!digest_dup.sent);

    // 3 consecutive HTTP 404 failures report valorant-google-news-rss with status 404
    for i in 0..3 {
        let t = parse_utc(&format!("2026-12-21T0{}:00:00Z", 3 + i));
        run_valorant_roster_watch(&ValorantNewsDigestDeps {
            guild_id: "g1",
            sub_repo: &sub_repo,
            match_repo: &match_repo,
            settings_repo: &settings_repo,
            news_repo: &news_repo,
            dispatcher: &dispatcher,
            watchdog: Some(&health),
            fetch_google_news: Some(Arc::new(|_| {
                Box::pin(async {
                    Err(Box::new(HttpFetchError::new(
                        "HTTP 404 fetching https://news.google.com/rss/search?q=val",
                        404,
                        "https://news.google.com/rss/search?q=val",
                        "Not Found",
                    )) as BoxError)
                })
            })),
            fetch_league_roster_news: None,
            now_provider: Some(Arc::new(move || t)),
        })
        .await
        .expect("404 watch");
    }
    let recorded_failures = failures.lock().expect("lock");
    assert_eq!(recorded_failures.len(), 3);
    assert!(recorded_failures
        .iter()
        .all(|(p, _, status)| p == "valorant-google-news-rss" && *status == Some(404)));

    // Multi-team chunking produces (cont.) fields and paginates embeds
    let long_sections: Vec<ValorantNewsDigestTeamSection> = (0..7)
        .map(|t_idx| ValorantNewsDigestTeamSection {
            team_id: format!("t{t_idx}"),
            team_name: format!("Valorant Org {}", t_idx + 1),
            spoiler_shield_active: false,
            items: (0..5)
                .map(|i_idx| ValorantNewsItem {
                    item_key: format!("val_gnews:{t_idx}:{i_idx}"),
                    source: "google_news".to_owned(),
                    headline: format!(
                        "Valorant Org {} extended VCT 2027 roster preview, detailed tactical breakdown, coaching staff interview, and international bootcamp report #{} ahead of Kickoff",
                        t_idx + 1,
                        i_idx + 1
                    ),
                    url: Some(format!(
                        "https://news.google.com/rss/articles/CBMiValChunk{t_idx}_{i_idx}_extended_slug_placeholder_for_field_chunking_verification?oc=5"
                    )),
                    published_at: "2026-12-20T22:00:00Z".to_owned(),
                })
                .collect(),
        })
        .collect();
    let chunked = build_valorant_news_digest_embeds(&ValorantNewsDigestPayload {
        generated_at: now,
        window_start: None,
        sections: long_sections,
        league_items: Vec::new(),
    });
    assert!(chunked.len() >= 2);
    assert!(chunked
        .iter()
        .flat_map(|e| e.fields.iter())
        .any(|f| f.name.ends_with("(cont.)")));
}
