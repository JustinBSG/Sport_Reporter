use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sr_core::domain::{
    BoxError, BoxFuture, LeagueCode, LeagueProvider, MatchStatus, RosterQuality,
    TrackedMatchRecord, TrackedMatchState,
};
use sr_core::embed::Embed;
use sr_core::http::{FetchOptions, HttpClient, HttpFetchError};
use sr_db::{
    default_team_catalog, init_database, AddSubscriptionInput, MatchRepository, NewsRepository,
    SettingsRepository, SubscriptionRepository,
};
use sr_nba::{
    apply_news_spoiler_shield, build_nba_comparison_chart_svg, build_nba_lead_chart_svg,
    build_nba_shot_chart_svg, format_nba_box_score_embed,
    is_confirmed_nba_trade_or_signing_headline, parse_nba_game_summary,
    parse_nba_shams_breaking_news, parse_nba_standings, parse_nba_team_news,
    parse_nba_transactions, parse_rss_items, render_nba_comparison_chart_png,
    render_nba_lead_chart_png, render_nba_shot_chart_png, run_nba_news_digest, run_nba_trade_watch,
    summarize_shot_zones, EspnNbaProvider, NbaGameSummary, NbaNewsDigestDeps, NbaRefereeRssItem,
    NbaShamsBreakingItem, NbaTeamNewsItem, NbaTradeWatchDeps, NbaTransactionItem, NewsDispatcher,
};
use sr_render::svg_to_png_direct;

const GOLDEN_PARITY_DIR: &str = r"C:\Users\Justi\AppData\Roaming\orca\agy-sessions\6d122765f1a383218c422b96d3c15f90\brain\2f2e3446-51c0-4240-a78f-7e2bcc9dab16\scratch\golden_parity";
const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json_file(path: &Path) -> Value {
    let content = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("failed parsing JSON {}: {e}", path.display()))
}

fn read_fixture(name: &str) -> Value {
    read_json_file(&repo_root().join("tests/fixtures").join(name))
}

fn parse_png_dimensions(png: &[u8]) -> (u32, u32) {
    assert!(png.len() >= 24, "PNG buffer too short: {} bytes", png.len());
    assert_eq!(&png[0..8], &PNG_MAGIC, "invalid PNG signature");
    assert_eq!(&png[12..16], b"IHDR", "missing IHDR chunk");
    let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    (width, height)
}

struct MockHttp {
    responses: Vec<Value>,
    calls: Mutex<Vec<String>>,
    idx: Mutex<usize>,
}

impl MockHttp {
    fn single(value: Value) -> Arc<Self> {
        Arc::new(Self {
            responses: vec![value],
            calls: Mutex::new(Vec::new()),
            idx: Mutex::new(0),
        })
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl HttpClient for MockHttp {
    fn fetch_json<'a>(
        &'a self,
        url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<Value, HttpFetchError>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(url.to_owned());
            let mut idx = self.idx.lock().unwrap();
            let pos = (*idx).min(self.responses.len() - 1);
            *idx += 1;
            Ok(self.responses[pos].clone())
        })
    }

    fn fetch_text<'a>(
        &'a self,
        url: &'a str,
        _options: FetchOptions,
    ) -> BoxFuture<'a, Result<String, HttpFetchError>> {
        Box::pin(async move {
            Err(HttpFetchError::new(
                format!("unexpected text fetch {url}"),
                500,
                url,
                "",
            ))
        })
    }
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

    fn sent_embeds(&self) -> Vec<(String, Embed)> {
        self.sent.lock().unwrap().clone()
    }
}

impl NewsDispatcher for RecordingDispatcher {
    fn send_embed<'a>(
        &'a self,
        channel_id: &'a str,
        embed: Embed,
    ) -> BoxFuture<'a, Result<Option<String>, BoxError>> {
        Box::pin(async move {
            let mut guard = self.sent.lock().unwrap();
            let msg_id = format!("msg-{}", guard.len() + 1);
            guard.push((channel_id.to_owned(), embed));
            Ok(Some(msg_id))
        })
    }
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[tokio::test]
async fn espn_nba_provider_parses_scoreboard_and_rosters() {
    let scoreboard = read_fixture("espn-nba-scoreboard.json");
    let http = MockHttp::single(scoreboard);
    let fixed_now = utc("2026-12-15T00:00:00Z");
    let provider = EspnNbaProvider::with_now_provider(http.clone(), Arc::new(move || fixed_now));

    let matches = provider.fetch_schedule(1).await.unwrap();
    assert_eq!(http.call_count(), 1);
    assert_eq!(matches.len(), 2);

    let upcoming = matches
        .iter()
        .find(|m| m.external_match_id == "401910104")
        .unwrap();
    assert_eq!(upcoming.tournament_name, "NBA Cup");
    assert_eq!(upcoming.status, MatchStatus::Scheduled);
    assert_eq!(upcoming.home_team_id, "13");
    assert_eq!(upcoming.away_team_id, "2");
    assert_eq!(upcoming.scheduled_start_utc, "2026-12-15T03:00:00.000Z");

    let final_game = matches
        .iter()
        .find(|m| m.external_match_id == "401910098")
        .unwrap();
    assert_eq!(final_game.status, MatchStatus::Final);
    let result = final_game.result.as_ref().unwrap();
    assert_eq!(result.home_score, 118);
    assert_eq!(result.away_score, 111);
    assert_eq!(result.winner_team_id.as_deref(), Some("14"));
    assert_eq!(result.winner_name.as_deref(), Some("Miami Heat"));
    assert!(!result.is_draw);

    let tracked = TrackedMatchRecord {
        id: 1,
        league_code: LeagueCode::Nba,
        source: "espn-nba".to_owned(),
        external_match_id: "401910104".to_owned(),
        dedup_key: "nba:401910104".to_owned(),
        tournament_name: "NBA Cup".to_owned(),
        home_team_id: "13".to_owned(),
        away_team_id: "2".to_owned(),
        home_name: "Los Angeles Lakers".to_owned(),
        away_name: "Boston Celtics".to_owned(),
        scheduled_start_utc: "2026-12-15T03:00:00Z".to_owned(),
        status: TrackedMatchState::Scheduled,
        final_confirm_count: 0,
        last_payload_json: "{}".to_owned(),
        updated_at: "2026-12-15T00:00:00Z".to_owned(),
    };

    let summary_fixture = read_fixture("espn-nba-summary.json");
    let confirmed_provider = EspnNbaProvider::new(MockHttp::single(summary_fixture));
    let confirmed_roster = confirmed_provider
        .fetch_pre_game_roster(&tracked)
        .await
        .unwrap();
    assert_eq!(confirmed_roster.quality, RosterQuality::Confirmed);
    assert_eq!(confirmed_roster.home.players.len(), 5);
    assert_eq!(confirmed_roster.away.players.len(), 5);

    let unconfirmed_provider = EspnNbaProvider::new(MockHttp::single(json!({
        "boxscore": {
            "players": [
                {
                    "team": { "id": "13", "displayName": "Los Angeles Lakers" },
                    "statistics": [
                        {
                            "athletes": [
                                { "starter": false, "athlete": { "displayName": "LeBron James" } }
                            ]
                        }
                    ]
                }
            ]
        }
    })));
    let fallback_roster = unconfirmed_provider
        .fetch_pre_game_roster(&tracked)
        .await
        .unwrap();
    assert_eq!(fallback_roster.quality, RosterQuality::Expected);
    assert_eq!(fallback_roster.home.players[0].name, "LeBron James");

    let unavailable_provider = EspnNbaProvider::new(MockHttp::single(json!({})));
    let unavailable = unavailable_provider
        .fetch_pre_game_roster(&tracked)
        .await
        .unwrap();
    assert_eq!(unavailable.quality, RosterQuality::Unavailable);

    let malformed_provider = EspnNbaProvider::new(MockHttp::single(json!({
        "events": [{ "bad": true }]
    })));
    assert!(malformed_provider.fetch_schedule(1).await.is_err());
}

#[test]
fn nba_standings_sorts_by_seed() {
    let parsed = parse_nba_standings(&json!({
        "children": [
            {
                "name": "Eastern Conference",
                "standings": {
                    "entries": [
                        {
                            "team": { "id": "15", "displayName": "Milwaukee Bucks", "abbreviation": "MIL" },
                            "stats": [
                                { "name": "wins", "value": 5 },
                                { "name": "losses", "value": 22 },
                                { "name": "playoffSeed", "value": 15 },
                                { "name": "winPercent", "displayValue": ".185" },
                                { "name": "gamesBehind", "displayValue": "13.5" },
                                { "name": "streak", "displayValue": "L4" },
                                { "name": "Last Ten Games", "displayValue": "4-6" }
                            ]
                        },
                        {
                            "team": { "id": "2", "displayName": "Boston Celtics", "abbreviation": "BOS" },
                            "stats": [
                                { "name": "wins", "value": 20 },
                                { "name": "losses", "value": 6 },
                                { "name": "playoffSeed", "value": 1 },
                                { "name": "winPercent", "displayValue": ".769" },
                                { "name": "gamesBehind", "displayValue": "-" },
                                { "name": "streak", "displayValue": "W5" },
                                { "name": "Last Ten Games", "displayValue": "8-2" }
                            ]
                        }
                    ]
                }
            },
            {
                "name": "Western Conference",
                "standings": {
                    "entries": [
                        {
                            "team": { "id": "13", "displayName": "Los Angeles Lakers", "abbreviation": "LAL" },
                            "stats": [
                                { "name": "wins", "value": 19 },
                                { "name": "losses", "value": 7 },
                                { "name": "playoffSeed", "value": 2 },
                                { "name": "winPercent", "displayValue": ".731" },
                                { "name": "gamesBehind", "displayValue": "1.5" },
                                { "name": "streak", "displayValue": "W2" },
                                { "name": "Last Ten Games", "displayValue": "7-3" }
                            ]
                        }
                    ]
                }
            }
        ]
    }))
    .unwrap();

    assert_eq!(parsed.east[0].abbreviation, "BOS");
    assert_eq!(parsed.east[1].abbreviation, "MIL");
    assert_eq!(parsed.west[0].abbreviation, "LAL");
}

#[test]
fn nba_news_provider_parses_feeds_and_lookahead_rules() {
    let txs = parse_nba_transactions(&json!({
        "transactions": [
            {
                "date": "2026-12-11T08:00Z",
                "description": "Acquired F Michael Porter Jr., G Terance Mann and draft consideration from Brooklyn.",
                "team": { "id": "3", "displayName": "New Orleans Pelicans", "abbreviation": "NO" }
            }
        ]
    }))
    .unwrap();
    assert_eq!(txs.len(), 1);
    assert_eq!(txs[0].team_id.as_deref(), Some("3"));
    assert!(txs[0]
        .item_key
        .starts_with("tx:3:2026-12-11T08:00:00.000Z:"));

    let news = parse_nba_team_news(
        "13",
        &json!({
            "articles": [
                {
                    "id": 50789001,
                    "headline": "Austin Reaves scores 31, Lakers hold off Pelicans 111-103 without Luka Doncic",
                    "published": "2026-12-15T05:44:32Z",
                    "links": { "web": { "href": "https://www.espn.com/nba/recap/_/gameId/401910114" } }
                }
            ]
        }),
    )
    .unwrap();
    assert_eq!(news.len(), 1);
    assert_eq!(news[0].item_key, "news:13:50789001");

    let rss = parse_rss_items(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <item>
    <title><![CDATA[NBA's L2M Report Reveals Missed Call in Lakers&#39; Narrow Game - Bleacher Report]]></title>
    <link>https://news.google.com/rss/articles/l2m-123</link>
    <guid>guid-l2m-123</guid>
    <pubDate>Tue, 15 Dec 2026 17:09:56 GMT</pubDate>
    <source>Bleacher Report</source>
  </item>
</channel></rss>"#,
    );
    assert_eq!(rss.len(), 1);
    assert!(rss[0].title.contains("Lakers' Narrow Game"));
    assert_eq!(rss[0].source.as_deref(), Some("Bleacher Report"));
    assert_eq!(rss[0].published_at, "2026-12-15T17:09:56.000Z");

    // Lookahead-equivalent confirmed-move checks
    assert!(is_confirmed_nba_trade_or_signing_headline(
        "Sources: Lakers land Walker Kessler in deadline move"
    ));
    assert!(!is_confirmed_nba_trade_or_signing_headline(
        "Wembanyama lands awkwardly on ankle in Q3"
    ));
    assert!(!is_confirmed_nba_trade_or_signing_headline(
        "Celtics deal with injury bug ahead of playoffs"
    ));
    assert!(is_confirmed_nba_trade_or_signing_headline(
        "Bucks deal Jrue Holiday to Blazers"
    ));
    assert!(is_confirmed_nba_trade_or_signing_headline(
        "Heat send Jimmy Butler to Warriors in multi-team deal"
    ));
    assert!(!is_confirmed_nba_trade_or_signing_headline(
        "Steph Curry sends a message to locker room after loss"
    ));
    assert!(!is_confirmed_nba_trade_or_signing_headline(
        "Mock trade: could Lakers land Giannis?"
    ));

    let shams = parse_nba_shams_breaking_news(&json!({
        "articles": [
            {
                "id": 1001,
                "type": "HeadlineNews",
                "headline": "Lakers land guard in trade with Jazz",
                "byline": "Shams Charania",
                "published": "2026-12-15T12:00:00Z",
                "links": { "web": { "href": "https://www.espn.com/nba/story/_/id/1001" } }
            },
            {
                "id": 1002,
                "type": "Story",
                "headline": "Lakers sign veteran guard",
                "published": "2026-12-15T12:30:00Z"
            },
            {
                "id": 1003,
                "type": "HeadlineNews",
                "headline": "Forward lands hard on wrist in practice",
                "published": "2026-12-15T12:45:00Z"
            }
        ]
    }))
    .unwrap();
    assert_eq!(shams.len(), 1);
    assert_eq!(shams[0].item_key, "shams:1001");
}

#[tokio::test]
async fn nba_news_digest_and_trade_watch_spoiler_shield_and_dedup() {
    let migrations_dir = repo_root().join("migrations");
    let db = init_database(":memory:", &migrations_dir, None).unwrap();
    let settings_repo = SettingsRepository::new(db.clone());
    let sub_repo = SubscriptionRepository::new(db.clone());
    let match_repo = MatchRepository::new(db.clone());
    let news_repo = NewsRepository::new(db);
    sub_repo.seed_team_catalog(&default_team_catalog()).unwrap();

    settings_repo
        .set_news_channel("guild-1", Some("ch-news"), "Justin")
        .unwrap();
    sub_repo
        .add_subscription(&AddSubscriptionInput {
            guild_id: "guild-1".to_owned(),
            league_code: LeagueCode::Nba,
            external_team_id: "13".to_owned(),
            canonical_name: "Los Angeles Lakers".to_owned(),
            added_by_id: "u1".to_owned(),
            added_by_name: "Justin".to_owned(),
        })
        .unwrap();

    match_repo
        .upsert_scheduled_match(
            &sr_core::domain::CanonicalMatch {
                league_code: LeagueCode::Nba,
                source: "espn".to_owned(),
                competition_slug: None,
                external_match_id: "401910114".to_owned(),
                dedup_key: "nba:401910114".to_owned(),
                tournament_name: "NBA".to_owned(),
                home_team_id: "13".to_owned(),
                away_team_id: "3".to_owned(),
                home_name: "Los Angeles Lakers".to_owned(),
                away_name: "New Orleans Pelicans".to_owned(),
                scheduled_start_utc: "2026-12-15T03:00:00.000Z".to_owned(),
                status: MatchStatus::Final,
                period: None,
                display_clock: None,
                status_detail_name: None,
                result: None,
            },
            TrackedMatchState::FinalSent,
        )
        .unwrap();

    let spoiler_headline =
        "Austin Reaves scores 31, Lakers hold off Pelicans 111-103 without Luka Doncic";
    assert_eq!(
        apply_news_spoiler_shield(spoiler_headline, true),
        format!("||{spoiler_headline}||")
    );

    let dispatcher = RecordingDispatcher::new();
    let now = utc("2026-12-15T13:00:00Z");

    let news_fetcher = Arc::new(move |_team_id: String| {
        Box::pin(async move {
            Ok(vec![NbaTeamNewsItem {
                item_key: "news:13:401910114".to_owned(),
                team_id: "13".to_owned(),
                headline: spoiler_headline.to_owned(),
                description: None,
                url: Some("https://www.espn.com/nba/recap/_/gameId/401910114".to_owned()),
                published_at: "2026-12-15T05:44:32Z".to_owned(),
            }])
        }) as BoxFuture<'static, Result<Vec<NbaTeamNewsItem>, BoxError>>
    });
    let rss_fetcher = Arc::new(move || {
        Box::pin(async move {
            Ok(vec![NbaRefereeRssItem {
                item_key: "l2m:test-1".to_owned(),
                title: "NBA L2M Report finds missed call in Lakers vs Pelicans".to_owned(),
                source: Some("ESPN".to_owned()),
                url: Some("https://news.google.com/rss/articles/short-1".to_owned()),
                published_at: "2026-12-15T10:00:00Z".to_owned(),
            }])
        }) as BoxFuture<'static, Result<Vec<NbaRefereeRssItem>, BoxError>>
    });

    let first = run_nba_news_digest(NbaNewsDigestDeps {
        guild_id: "guild-1",
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &dispatcher,
        fetch_transactions: None,
        fetch_team_news: Some(news_fetcher.clone()),
        fetch_referee_rss: Some(rss_fetcher.clone()),
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .unwrap();

    assert!(first.sent);
    assert_eq!(first.channel_id.as_deref(), Some("ch-news"));
    assert_eq!(first.item_count, 2);
    let sent = dispatcher.sent_embeds();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.color, Some(0xe85d04));
    assert_eq!(
        sent[0].1.author.as_ref().map(|a| a.name.as_str()),
        Some("🏀 NBA NEWS • Basketball")
    );
    assert!(sent[0].1.title.as_deref().unwrap().contains("🏀 [NBA]"));
    assert!(sent[0].1.fields[0]
        .value
        .contains(&format!("||{spoiler_headline}||")));

    let second = run_nba_news_digest(NbaNewsDigestDeps {
        guild_id: "guild-1",
        sub_repo: &sub_repo,
        match_repo: &match_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &dispatcher,
        fetch_transactions: None,
        fetch_team_news: Some(news_fetcher),
        fetch_referee_rss: Some(rss_fetcher),
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .unwrap();
    assert!(!second.sent);
    assert_eq!(second.item_count, 0);
    assert_eq!(dispatcher.sent_embeds().len(), 1);

    // Trade watch: Shams breaking + tracked Lakers tx + league tx, deduplicated on rerun
    let trade_dispatcher = RecordingDispatcher::new();
    let shams_fetcher = Arc::new(move || {
        Box::pin(async move {
            Ok(vec![NbaShamsBreakingItem {
                item_key: "shams:9001".to_owned(),
                headline: "Lakers agree to trade for center".to_owned(),
                byline: "Shams Charania".to_owned(),
                url: Some("https://www.espn.com/nba/story/_/id/9001".to_owned()),
                published_at: "2026-12-15T12:15:00Z".to_owned(),
            }])
        }) as BoxFuture<'static, Result<Vec<NbaShamsBreakingItem>, BoxError>>
    });
    let tx_fetcher = Arc::new(move || {
        Box::pin(async move {
            Ok(vec![
                NbaTransactionItem {
                    item_key: "tx:13:2026-12-15T12:00:00.000Z:a".to_owned(),
                    team_id: Some("13".to_owned()),
                    team_name: "Los Angeles Lakers".to_owned(),
                    team_abbrev: "LAL".to_owned(),
                    description: "Signed G Test Player to a two-way contract.".to_owned(),
                    published_at: "2026-12-15T12:00:00.000Z".to_owned(),
                },
                NbaTransactionItem {
                    item_key: "tx:2:2026-12-15T11:30:00.000Z:b".to_owned(),
                    team_id: Some("2".to_owned()),
                    team_name: "Boston Celtics".to_owned(),
                    team_abbrev: "BOS".to_owned(),
                    description: "Recalled F Bench Player from Maine.".to_owned(),
                    published_at: "2026-12-15T11:30:00.000Z".to_owned(),
                },
            ])
        }) as BoxFuture<'static, Result<Vec<NbaTransactionItem>, BoxError>>
    });

    let tw_first = run_nba_trade_watch(NbaTradeWatchDeps {
        guild_id: "guild-1",
        sub_repo: &sub_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &trade_dispatcher,
        fetch_shams_breaking: Some(shams_fetcher.clone()),
        fetch_transactions: Some(tx_fetcher.clone()),
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .unwrap();
    assert!(tw_first.sent);
    assert_eq!(tw_first.item_count, 3);
    let tw_embeds = trade_dispatcher.sent_embeds();
    assert_eq!(tw_embeds.len(), 1);
    assert_eq!(tw_embeds[0].1.fields[0].name, "Shams Charania (ESPN)");
    assert_eq!(
        tw_embeds[0].1.fields[1].name,
        "Los Angeles Lakers — Official Transactions"
    );
    assert_eq!(
        tw_embeds[0].1.fields[2].name,
        "League — Official Transactions"
    );

    let tw_second = run_nba_trade_watch(NbaTradeWatchDeps {
        guild_id: "guild-1",
        sub_repo: &sub_repo,
        settings_repo: &settings_repo,
        news_repo: &news_repo,
        dispatcher: &trade_dispatcher,
        fetch_shams_breaking: Some(shams_fetcher),
        fetch_transactions: Some(tx_fetcher),
        now_provider: Some(Arc::new(move || now)),
    })
    .await
    .unwrap();
    assert!(!tw_second.sent);
    assert_eq!(tw_second.item_count, 0);
}

#[test]
fn nba_summary_parser_and_charts_fixture_parity() {
    let raw = read_fixture("espn-nba-lakers-pelicans-20261215.json");
    let summary = parse_nba_game_summary(&raw, "401910114", false).unwrap();
    let card = parse_nba_game_summary(&raw, "401910114", true).unwrap();

    assert_eq!(card.shots.len(), 0);
    assert_eq!(card.home.score, summary.home.score);
    assert_eq!(card.away.score, summary.away.score);
    assert_eq!(card.home.linescores, summary.home.linescores);

    assert_eq!(summary.event_id, "401910114");
    assert!(summary.completed);
    assert_eq!(summary.home.team_name, "Los Angeles Lakers");
    assert_eq!(summary.home.score, 111);
    assert_eq!(summary.home.linescores, vec![28, 29, 22, 32]);
    assert_eq!(summary.away.team_name, "New Orleans Pelicans");
    assert_eq!(summary.away.score, 103);
    assert_eq!(summary.away.linescores, vec![30, 25, 26, 22]);
    assert_eq!(
        summary.officials,
        vec!["Brett Nansel", "Ray Acosta", "John Butler"]
    );

    let lal_shots: Vec<_> = summary
        .shots
        .iter()
        .filter(|s| s.team_id == summary.home.team_id)
        .collect();
    let nop_shots: Vec<_> = summary
        .shots
        .iter()
        .filter(|s| s.team_id == summary.away.team_id)
        .collect();
    assert_eq!(lal_shots.len(), 84);
    assert_eq!(lal_shots.iter().filter(|s| s.made).count(), 43);
    assert_eq!(
        lal_shots.iter().filter(|s| s.points_attempted == 3).count(),
        38
    );
    assert_eq!(
        lal_shots
            .iter()
            .filter(|s| s.points_attempted == 3 && s.made)
            .count(),
        12
    );
    assert_eq!(nop_shots.len(), 87);
    assert_eq!(nop_shots.iter().filter(|s| s.made).count(), 39);
    assert_eq!(
        nop_shots.iter().filter(|s| s.points_attempted == 3).count(),
        27
    );
    assert_eq!(
        nop_shots
            .iter()
            .filter(|s| s.points_attempted == 3 && s.made)
            .count(),
        8
    );
    assert!(summary
        .shots
        .iter()
        .all(|s| s.points_attempted == 2 || s.points_attempted == 3));
    assert!(!summary
        .shots
        .iter()
        .any(|s| s.description.to_ascii_lowercase().contains("free throw")));

    let zones = summarize_shot_zones(&summary.shots);
    assert!(zones.paint.attempts > 0);
    assert!(zones.above_break_3.attempts > 0);
    assert_eq!(summary.lead_timeline.first().unwrap().diff, 0);
    assert_eq!(summary.lead_timeline.last().unwrap().diff, 8);

    assert_eq!(summary.home.players.len(), 14);
    assert_eq!(summary.away.players.len(), 12);

    let team_shot_png = render_nba_shot_chart_png(&summary, None).unwrap();
    let reaves_shot_png = render_nba_shot_chart_png(&summary, Some("Austin Reaves")).unwrap();
    let lead_png = render_nba_lead_chart_png(&summary).unwrap();
    let comp_png = render_nba_comparison_chart_png(&summary).unwrap();

    for buf in [&team_shot_png, &reaves_shot_png, &lead_png, &comp_png] {
        assert_eq!(&buf[0..8], &PNG_MAGIC);
        assert!(buf.len() > 15_000, "unexpectedly small PNG: {}", buf.len());
    }

    let embed = format_nba_box_score_embed(&summary, None).build();
    for field in &embed.fields {
        assert!(field.value.encode_utf16().count() <= 1024);
    }
    let field_map: HashMap<&str, &str> = embed
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(
        field_map.get("Game Officials").copied(),
        Some("Brett Nansel, Ray Acosta, John Butler")
    );
    let lal_box = field_map["Los Angeles Lakers Box Score"];
    let nop_box = field_map["New Orleans Pelicans Box Score"];
    assert!(lal_box.contains("K. Looney"));
    assert!(lal_box.contains("DNP"));
    assert!(nop_box.contains("D. Jordan"));
    assert!(nop_box.contains("T. Mann"));
    assert!(nop_box.contains("DNP"));
}

#[test]
fn golden_parity_embeds_and_chart_dimensions() {
    let golden_dir = Path::new(GOLDEN_PARITY_DIR);
    let input_summary_val = read_json_file(&golden_dir.join("input_nba_summary.json"));
    let summary_from_golden: NbaGameSummary =
        serde_json::from_value(input_summary_val.clone()).unwrap();

    // Also confirm our parser matches the golden summary parsed by Tier 1 TypeScript
    let raw_fixture = read_fixture("espn-nba-lakers-pelicans-20261215.json");
    let parsed_summary = parse_nba_game_summary(&raw_fixture, "401910114", false).unwrap();
    assert_eq!(parsed_summary, summary_from_golden);

    // 1. Box score embeds exact parity with summary_embeds.json
    let summary_embeds = read_json_file(&golden_dir.join("summary_embeds.json"));
    let actual_full =
        serde_json::to_value(format_nba_box_score_embed(&summary_from_golden, None).build())
            .unwrap();
    assert_eq!(actual_full, summary_embeds["nba_box_score_full"]);

    let actual_filtered = serde_json::to_value(
        format_nba_box_score_embed(&summary_from_golden, Some("Austin Reaves")).build(),
    )
    .unwrap();
    assert_eq!(actual_filtered, summary_embeds["nba_box_score_filtered"]);

    // 2. Charts render validly via sr_render::svg_to_png_direct with exact dimensions
    let manifest = read_json_file(&golden_dir.join("charts_manifest.json"));
    let entries = manifest.as_array().unwrap();
    let expected_dims: HashMap<&str, (u32, u32)> = entries
        .iter()
        .filter(|e| e["league"] == "nba")
        .map(|e| {
            (
                e["name"].as_str().unwrap(),
                (
                    e["pngWidth"].as_u64().unwrap() as u32,
                    e["pngHeight"].as_u64().unwrap() as u32,
                ),
            )
        })
        .collect();
    assert_eq!(expected_dims.len(), 3);

    for (name, svg) in [
        (
            "nba_shot_chart",
            build_nba_shot_chart_svg(&summary_from_golden, None),
        ),
        (
            "nba_lead_chart",
            build_nba_lead_chart_svg(&summary_from_golden),
        ),
        (
            "nba_comparison_chart",
            build_nba_comparison_chart_svg(&summary_from_golden),
        ),
    ] {
        let png = svg_to_png_direct(&svg).unwrap();
        let actual = parse_png_dimensions(&png);
        assert_eq!(actual, expected_dims[name], "dimension mismatch for {name}");
    }
}
