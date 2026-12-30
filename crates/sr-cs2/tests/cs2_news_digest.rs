use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use sr_core::domain::{BoxError, BoxFuture, LeagueCode};
use sr_core::embed::Embed;
use sr_core::http::HttpFetchError;
use sr_cs2::{
    apply_cs2_news_spoiler_shield, build_cs2_google_news_query, build_cs2_news_digest_embeds,
    filter_cs2_news_for_team, is_confirmed_cs2_roster_move, parse_cs2_rss_feed,
    run_cs2_news_digest, run_cs2_roster_watch, Cs2HealthWatchdog, Cs2NewsDigestDeps,
    Cs2NewsDigestPayload, Cs2NewsDigestTeamSection, Cs2NewsItem, Cs2NewsSource, EmbedDispatcher,
};
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, NewsRepository,
    SettingsRepository, SubscriptionRepository,
};

fn parse_utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .expect("valid rfc3339")
        .with_timezone(&Utc)
}

struct RecordingDispatcher {
    sent: Mutex<Vec<(String, Embed)>>,
}

impl RecordingDispatcher {
    fn new() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
        }
    }

    fn news_embeds(&self, news_channel: &str) -> Vec<Embed> {
        self.sent
            .lock()
            .expect("lock")
            .iter()
            .filter(|(ch, _)| ch == news_channel)
            .map(|(_, e)| e.clone())
            .collect()
    }
}

impl EmbedDispatcher for RecordingDispatcher {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<String, BoxError>> {
        self.sent
            .lock()
            .expect("lock")
            .push((channel_id.to_owned(), embed));
        Box::pin(async { Ok("m1".to_owned()) })
    }
}

struct RecordingWatchdog {
    failures: Mutex<HashMap<String, usize>>,
    alerted: Mutex<Vec<String>>,
}

impl RecordingWatchdog {
    fn new() -> Self {
        Self {
            failures: Mutex::new(HashMap::new()),
            alerted: Mutex::new(Vec::new()),
        }
    }

    fn alerts(&self) -> Vec<String> {
        self.alerted.lock().expect("lock").clone()
    }
}

impl Cs2HealthWatchdog for RecordingWatchdog {
    fn record_success(&self, provider_name: &str) {
        self.failures
            .lock()
            .expect("lock")
            .insert(provider_name.to_owned(), 0);
    }

    fn record_failure<'a>(
        &'a self,
        provider_name: &'a str,
        _err: &'a HttpFetchError,
    ) -> BoxFuture<'a, ()> {
        let mut counts = self.failures.lock().expect("lock");
        let count = counts.entry(provider_name.to_owned()).or_insert(0);
        *count += 1;
        if *count == 3 {
            self.alerted
                .lock()
                .expect("lock")
                .push(provider_name.to_owned());
        }
        Box::pin(async {})
    }
}

#[test]
fn queries_rss_parsing_boundary_matching_confirmed_moves_and_spoiler_shield() {
    let query = build_cs2_google_news_query("Natus Vincere");
    assert!(query.contains("\"Natus Vincere\""));
    assert!(query.contains("CS2"));
    assert!(query.contains("Counter-Strike"));
    assert!(query.contains("HLTV"));

    let rss = r#"<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>FURIA defeats Natus Vincere 3-1 to win PGL Major Singapore</title>
          <link>https://www.hltv.org/news/99999/furia-beats-navi</link>
          <pubDate>Sun, 20 Dec 2026 02:00:00 GMT</pubDate>
          <guid>hltvnews99999</guid>
        </item>
      </channel></rss>"#;
    let hltv_items = parse_cs2_rss_feed(rss, Cs2NewsSource::HltvRss, 5);
    assert_eq!(hltv_items.len(), 1);
    assert!(hltv_items[0].item_key.starts_with("cs2_hltv:"));
    assert_eq!(hltv_items[0].source, Cs2NewsSource::HltvRss);

    let gnews_items = parse_cs2_rss_feed(rss, Cs2NewsSource::GoogleNews, 5);
    assert!(gnews_items[0].item_key.starts_with("cs2_gnews:"));

    let sample_headlines = vec![
        Cs2NewsItem {
            item_key: "1".to_owned(),
            source: Cs2NewsSource::HltvRss,
            headline: "G2 unveil new rifleman ahead of IEM".to_owned(),
            url: None,
            published_at: "2026-12-20T02:00:00Z".to_owned(),
        },
        Cs2NewsItem {
            item_key: "2".to_owned(),
            source: Cs2NewsSource::HltvRss,
            headline: "A big win for regional CS2 qualifiers".to_owned(),
            url: None,
            published_at: "2026-12-20T02:00:00Z".to_owned(),
        },
        Cs2NewsItem {
            item_key: "3".to_owned(),
            source: Cs2NewsSource::HltvRss,
            headline: "PG20 tournament expands prize pool".to_owned(),
            url: None,
            published_at: "2026-12-20T02:00:00Z".to_owned(),
        },
        Cs2NewsItem {
            item_key: "4".to_owned(),
            source: Cs2NewsSource::HltvRss,
            headline: "BIG sign experienced IGL for 2027 season".to_owned(),
            url: None,
            published_at: "2026-12-20T02:00:00Z".to_owned(),
        },
    ];
    let g2_keys: Vec<_> = filter_cs2_news_for_team(&sample_headlines, "G2", &[])
        .into_iter()
        .map(|i| i.item_key)
        .collect();
    assert_eq!(g2_keys, vec!["1"]);
    let big_keys: Vec<_> = filter_cs2_news_for_team(&sample_headlines, "BIG", &[])
        .into_iter()
        .map(|i| i.item_key)
        .collect();
    assert_eq!(big_keys, vec!["4"]);

    assert!(is_confirmed_cs2_roster_move(
        "Official: FaZe signs star AWPer for 2027"
    ));
    assert!(is_confirmed_cs2_roster_move(
        "NAVI bench veteran support player ahead of Spring"
    ));
    assert!(!is_confirmed_cs2_roster_move(
        "Report: Vitality in talks with new rifler"
    ));
    assert!(!is_confirmed_cs2_roster_move(
        "Sources say MOUZ could explore tryouts?"
    ));
    assert!(!is_confirmed_cs2_roster_move(
        "Rumor: G2 reportedly eyeing academy promotion"
    ));
    assert!(!is_confirmed_cs2_roster_move(
        "Future of FaZe Lineup Uncertain After PGL Singapore Major 2026 Exit"
    ));

    assert_eq!(
        apply_cs2_news_spoiler_shield("FURIA defeats NAVI 3-1", false),
        "||FURIA defeats NAVI 3-1||"
    );
    assert_eq!(
        apply_cs2_news_spoiler_shield("NAVI bootcamp starts in Berlin", false),
        "NAVI bootcamp starts in Berlin"
    );
    assert_eq!(
        apply_cs2_news_spoiler_shield("NAVI bootcamp starts in Berlin", true),
        "||NAVI bootcamp starts in Berlin||"
    );
}

#[tokio::test]
async fn dedups_across_hltv_and_gnews_stays_silent_when_empty_alerts_on_failures_and_chunks() {
    let migrations_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let db = init_database(":memory:", &migrations_dir, None).expect("init db");
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());
    let news_repo = NewsRepository::new(db.clone());
    sub_repo
        .seed_team_catalog(&default_team_catalog())
        .expect("seed");
    settings_repo
        .set_news_channel("g1", Some("ch-news"), "Justin")
        .expect("news ch");
    settings_repo
        .set_health_channel("g1", Some("ch-health"), "Justin")
        .expect("health ch");
    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "g1".to_owned(),
            league_code: LeagueCode::Cs2,
            external_team_id: "navi".to_owned(),
            canonical_name: "Natus Vincere".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("sub");

    let dispatcher = Arc::new(RecordingDispatcher::new());
    let watchdog = Arc::new(RecordingWatchdog::new());
    let now = parse_utc("2026-12-21T01:00:00Z");

    let empty = run_cs2_roster_watch(&Cs2NewsDigestDeps {
        guild_id: "g1".to_owned(),
        sub_repo: sub_repo.clone(),
        match_repo: match_repo.clone(),
        settings_repo: settings_repo.clone(),
        news_repo: news_repo.clone(),
        dispatcher: dispatcher.clone(),
        watchdog: Some(watchdog.clone()),
        fetch_hltv_rss: Some(Arc::new(|| Box::pin(async { Ok(Vec::new()) }))),
        fetch_google_news: Some(Arc::new(|_| Box::pin(async { Ok(Vec::new()) }))),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("empty watch");
    assert!(!empty.sent);
    assert!(dispatcher.news_embeds("ch-news").is_empty());

    let watch = run_cs2_roster_watch(&Cs2NewsDigestDeps {
        guild_id: "g1".to_owned(),
        sub_repo: sub_repo.clone(),
        match_repo: match_repo.clone(),
        settings_repo: settings_repo.clone(),
        news_repo: news_repo.clone(),
        dispatcher: dispatcher.clone(),
        watchdog: Some(watchdog.clone()),
        fetch_hltv_rss: Some(Arc::new(|| {
            Box::pin(async {
                Ok(vec![
                    Cs2NewsItem {
                        item_key: "cs2_hltv:1".to_owned(),
                        source: Cs2NewsSource::HltvRss,
                        headline: "Official: Natus Vincere signs new anchor for 2027 season"
                            .to_owned(),
                        url: Some("https://www.hltv.org/news/1/navi-signs-anchor".to_owned()),
                        published_at: "2026-12-21T00:15:00Z".to_owned(),
                    },
                    Cs2NewsItem {
                        item_key: "cs2_hltv:2".to_owned(),
                        source: Cs2NewsSource::HltvRss,
                        headline: "Rumor: Natus Vincere reportedly considering benching support?"
                            .to_owned(),
                        url: Some("https://www.hltv.org/news/2/navi-rumor".to_owned()),
                        published_at: "2026-12-21T00:20:00Z".to_owned(),
                    },
                ])
            })
        })),
        fetch_google_news: Some(Arc::new(|_| Box::pin(async { Ok(Vec::new()) }))),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("watch");
    assert!(watch.sent);
    assert_eq!(watch.item_count, 1);

    let t_dup = parse_utc("2026-12-21T02:00:00Z");
    let digest_dup = run_cs2_news_digest(&Cs2NewsDigestDeps {
        guild_id: "g1".to_owned(),
        sub_repo: sub_repo.clone(),
        match_repo: match_repo.clone(),
        settings_repo: settings_repo.clone(),
        news_repo: news_repo.clone(),
        dispatcher: dispatcher.clone(),
        watchdog: Some(watchdog.clone()),
        fetch_hltv_rss: Some(Arc::new(|| Box::pin(async { Ok(Vec::new()) }))),
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![Cs2NewsItem {
                    item_key: "cs2_gnews:99".to_owned(),
                    source: Cs2NewsSource::GoogleNews,
                    headline: "Natus Vincere signs new anchor for 2027 season - HLTV.org"
                        .to_owned(),
                    url: Some("https://news.google.com/rss/articles/CBMiCs2Dup?oc=5".to_owned()),
                    published_at: "2026-12-21T00:30:00Z".to_owned(),
                }])
            })
        })),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || t_dup)),
    })
    .await
    .expect("digest dup");
    assert!(!digest_dup.sent);

    for hour in 3..6 {
        let t = parse_utc(&format!("2026-12-21T0{hour}:00:00Z"));
        run_cs2_roster_watch(&Cs2NewsDigestDeps {
            guild_id: "g1".to_owned(),
            sub_repo: sub_repo.clone(),
            match_repo: match_repo.clone(),
            settings_repo: settings_repo.clone(),
            news_repo: news_repo.clone(),
            dispatcher: dispatcher.clone(),
            watchdog: Some(watchdog.clone()),
            fetch_hltv_rss: Some(Arc::new(|| {
                Box::pin(async {
                    Err(HttpFetchError::new(
                        "HTTP 503 fetching HLTV",
                        503,
                        "https://www.hltv.org/rss/news",
                        "Unavailable",
                    ))
                })
            })),
            fetch_google_news: Some(Arc::new(|_| {
                Box::pin(async {
                    Err(HttpFetchError::new(
                        "HTTP 404 fetching Google News",
                        404,
                        "https://news.google.com/rss/search?q=cs2",
                        "Not Found",
                    ))
                })
            })),
            fetch_league_roster_news: None,
            now_provider: Some(Arc::new(move || t)),
        })
        .await
        .expect("fail run");
    }
    let alerts = watchdog.alerts();
    assert!(alerts.iter().any(|p| p == "cs2-hltv-rss"));
    assert!(alerts.iter().any(|p| p == "cs2-google-news-rss"));

    let long_sections: Vec<Cs2NewsDigestTeamSection> = (0..7)
        .map(|t_idx| Cs2NewsDigestTeamSection {
            team_id: format!("t{t_idx}"),
            team_name: format!("CS2 Org {}", t_idx + 1),
            spoiler_shield_active: false,
            items: (0..5)
                .map(|i_idx| Cs2NewsItem {
                    item_key: format!("cs2_hltv:{t_idx}:{i_idx}"),
                    source: Cs2NewsSource::HltvRss,
                    headline: format!(
                        "CS2 Org {} extended 2027 Major cycle preview, tactical veto analysis, coaching staff interview, and LAN bootcamp report #{} ahead of IEM",
                        t_idx + 1,
                        i_idx + 1
                    ),
                    url: Some(format!(
                        "https://www.hltv.org/news/{t_idx}{i_idx}/cs2-org-extended-preview-slug-for-chunking-verification"
                    )),
                    published_at: "2026-12-20T22:00:00Z".to_owned(),
                })
                .collect(),
        })
        .collect();
    let chunked = build_cs2_news_digest_embeds(&Cs2NewsDigestPayload {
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
