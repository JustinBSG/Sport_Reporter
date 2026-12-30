use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{TimeZone, Utc};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, LeagueCode, MatchStatus, TrackedMatchState,
};
use sr_core::embed::Embed;
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, NewsRepository,
    SettingsRepository, SubscriptionRepository,
};
use sr_lol::{
    apply_lol_news_spoiler_shield, build_lol_google_news_query, is_confirmed_lol_roster_move,
    parse_lol_rss_feed, run_lol_news_digest, run_lol_trade_watch, EmbedSender, LolNewsDigestDeps,
    LolNewsItem,
};

fn migrations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("migrations")
}

struct RecordingSender {
    expected_channel: String,
    embeds: Mutex<Vec<Embed>>,
}

impl EmbedSender for RecordingSender {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            assert_eq!(channel_id, self.expected_channel);
            self.embeds.lock().unwrap().push(embed);
            Ok(Some("msg-news-1".to_owned()))
        })
    }
}

#[test]
fn news_query_rss_atom_parsing_and_spoiler_shield() {
    let query = build_lol_google_news_query("T1");
    assert!(query.contains("\"T1\""));
    assert!(query.contains("LCK"));
    assert!(query.contains("Worlds"));

    let google_xml = r#"<?xml version="1.0"?>
      <rss><channel>
        <item>
          <title>BLG beats T1 3-1 to reach Worlds 2026 Finals</title>
          <link>https://example.com/blg-t1</link>
          <pubDate>Mon, 09 Nov 2026 02:00:00 GMT</pubDate>
          <guid>gn-1</guid>
        </item>
      </channel></rss>"#;
    let reddit_atom = r#"<?xml version="1.0"?>
      <feed>
        <entry>
          <id>t3_abc</id>
          <title>Worlds 2026 Semifinal Post-Match Discussion</title>
          <link href="https://reddit.com/r/leagueoflegends/comments/abc" />
          <updated>2026-11-09T03:00:00Z</updated>
        </entry>
      </feed>"#;

    let g_items = parse_lol_rss_feed(google_xml, 5);
    let r_items = parse_lol_rss_feed(reddit_atom, 5);
    assert_eq!(g_items.len(), 1);
    assert!(g_items[0].item_key.starts_with("lol_gnews:"));
    assert_eq!(g_items[0].source, "google_news");
    assert_eq!(r_items.len(), 1);
    assert!(r_items[0].item_key.starts_with("lol_gnews:"));
    assert_eq!(
        r_items[0].url.as_deref(),
        Some("https://reddit.com/r/leagueoflegends/comments/abc")
    );

    assert_eq!(
        apply_lol_news_spoiler_shield("BLG beats T1 3-1", false),
        "||BLG beats T1 3-1||"
    );
    assert_eq!(
        apply_lol_news_spoiler_shield("T1 Worlds Practice Interview", false),
        "T1 Worlds Practice Interview"
    );
    assert_eq!(
        apply_lol_news_spoiler_shield("T1 Worlds Practice Interview", true),
        "||T1 Worlds Practice Interview||"
    );

    assert!(is_confirmed_lol_roster_move("OFFICIAL: T1 signs Peyz"));
    assert!(!is_confirmed_lol_roster_move("Rumor: T1 could sign Peyz?"));
}

#[tokio::test]
async fn news_digest_shields_recent_matches_and_deduplicates_across_runs() {
    let db = init_database(":memory:", migrations_dir(), None).expect("init db");
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());
    let news_repo = NewsRepository::new(db);

    sub_repo
        .seed_team_catalog(&default_team_catalog())
        .expect("seed catalog");
    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: LeagueCode::Lol,
            external_team_id: "t1".to_owned(),
            canonical_name: "T1".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .expect("add sub");
    settings_repo
        .set_news_channel("guild-1", Some("chan-news"), "Justin")
        .expect("set news channel");

    let now = Utc.with_ymd_and_hms(2026, 11, 9, 13, 0, 0).unwrap();
    match_repo
        .upsert_scheduled_match(
            &CanonicalMatch {
                league_code: LeagueCode::Lol,
                source: "lol-riot".to_owned(),
                competition_slug: None,
                external_match_id: "115660540726095121".to_owned(),
                dedup_key: "lol:blg_vs_t1:83000".to_owned(),
                tournament_name: "Worlds — Semifinals (BO5)".to_owned(),
                home_team_id: "blg".to_owned(),
                away_team_id: "t1".to_owned(),
                home_name: "Bilibili Gaming".to_owned(),
                away_name: "T1".to_owned(),
                scheduled_start_utc: "2026-11-08T22:00:00Z".to_owned(),
                status: MatchStatus::Final,
                period: None,
                display_clock: None,
                status_detail_name: None,
                result: None,
            },
            TrackedMatchState::FinalSent,
        )
        .expect("insert match");

    let sender = RecordingSender {
        expected_channel: "chan-news".to_owned(),
        embeds: Mutex::new(Vec::new()),
    };

    let first_run = run_lol_news_digest(&LolNewsDigestDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &sender,
        watchdog: None,
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![
                    LolNewsItem {
                        item_key: "lol_gnews:1".to_owned(),
                        source: "google_news".to_owned(),
                        headline: "T1 reflects on Worlds Semifinals run".to_owned(),
                        url: Some("https://example.com/1".to_owned()),
                        published_at: "2026-11-09T04:00:00Z".to_owned(),
                    },
                    LolNewsItem {
                        item_key: "lol_gnews:2".to_owned(),
                        source: "google_news".to_owned(),
                        headline: "BLG defeats T1 3-1 post match thread".to_owned(),
                        url: Some("https://example.com/2".to_owned()),
                        published_at: "2026-11-09T03:00:00Z".to_owned(),
                    },
                ])
            })
        })),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("first digest run");

    assert!(first_run.sent);
    assert_eq!(first_run.item_count, 2);
    {
        let embeds = sender.embeds.lock().unwrap();
        assert_eq!(embeds.len(), 1);
        assert_eq!(
            embeds[0].author.as_ref().map(|a| a.name.as_str()),
            Some("🎮 LOL ESPORTS NEWS • Esports")
        );
        assert!(embeds[0].fields[0].name.contains("24h Spoiler Shield"));
        assert!(embeds[0].fields[0]
            .value
            .contains("||T1 reflects on Worlds Semifinals run||"));
        assert!(embeds[0].fields[0]
            .value
            .contains("||BLG defeats T1 3-1 post match thread||"));
    }

    // Second run deduplicates cleanly
    let second_run = run_lol_news_digest(&LolNewsDigestDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &sender,
        watchdog: None,
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![LolNewsItem {
                    item_key: "lol_gnews:1".to_owned(),
                    source: "google_news".to_owned(),
                    headline: "T1 reflects on Worlds Semifinals run".to_owned(),
                    url: Some("https://example.com/1".to_owned()),
                    published_at: "2026-11-09T04:00:00Z".to_owned(),
                }])
            })
        })),
        fetch_league_roster_news: None,
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("second digest run");
    assert!(!second_run.sent);

    // Hourly trade watch filters rumors and includes confirmed league-wide moves
    let trade_run = run_lol_trade_watch(&LolNewsDigestDeps {
        guild_id: "guild-1".to_owned(),
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &sender,
        watchdog: None,
        fetch_google_news: Some(Arc::new(|_| {
            Box::pin(async {
                Ok(vec![LolNewsItem {
                    item_key: "lol_gnews:rumor".to_owned(),
                    source: "google_news".to_owned(),
                    headline: "Sources say T1 could explore roster changes".to_owned(),
                    url: Some("https://example.com/rumor".to_owned()),
                    published_at: "2026-11-09T12:30:00Z".to_owned(),
                }])
            })
        })),
        fetch_league_roster_news: Some(Arc::new(|| {
            Box::pin(async {
                Ok(vec![LolNewsItem {
                    item_key: "lol_gnews:confirmed".to_owned(),
                    source: "google_news".to_owned(),
                    headline: "OFFICIAL: Gen.G re-signs Chovy through 2027".to_owned(),
                    url: Some("https://example.com/confirmed".to_owned()),
                    published_at: "2026-11-09T12:45:00Z".to_owned(),
                }])
            })
        })),
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .expect("trade watch run");
    assert!(trade_run.sent);
    assert_eq!(trade_run.item_count, 1);
    let embeds = sender.embeds.lock().unwrap();
    let trade_embed = embeds.last().unwrap();
    assert_eq!(trade_embed.fields[0].name, "LoL Esports — Confirmed Moves");
    assert!(trade_embed.fields[0]
        .value
        .contains("OFFICIAL: Gen.G re-signs Chovy through 2027"));
}
