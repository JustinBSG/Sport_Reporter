//! ESPN NBA provider implementing `sr_core::domain::LeagueProvider`
//! matching the NBA path of `src/providers/espn/espnProvider.ts`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{
    default_http_client, limit_concurrency, ConcurrencyLimiter, FetchOptions, HttpClient,
};
use sr_core::xml::{normalize_iso_timestamp, parse_date_ms};
use tokio::task::JoinSet;

use crate::espn_schemas::{
    encode_uri_component, parse_int_js, EspnEvent, EspnHomeAway, EspnScoreboard, EspnStatusState,
    EspnSummary, StringOrNumber,
};

pub const ESPN_BASE_URL: &str = "https://site.api.espn.com/apis/site/v2/sports";
pub const NBA_PROVIDER_NAME: &str = "espn-nba";
pub const NBA_SPORT_PATH: &str = "basketball/nba";
pub const NBA_DEFAULT_TOURNAMENT_NAME: &str = "NBA";

pub fn format_espn_date(date: DateTime<Utc>) -> String {
    date.format("%Y%m%d").to_string()
}

pub fn add_utc_days(base: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    base + Duration::days(days)
}

fn map_status(event: &EspnEvent) -> MatchStatus {
    let status_type = event.competitions[0]
        .status
        .as_ref()
        .map(|s| &s.status_type)
        .unwrap_or(&event.status.status_type);
    let name_upper = status_type.name.to_ascii_uppercase();

    if name_upper.contains("POSTPONED") {
        return MatchStatus::Postponed;
    }
    if name_upper.contains("CANCELED") || name_upper.contains("CANCELLED") {
        return MatchStatus::Cancelled;
    }
    if status_type.state == EspnStatusState::Post
        || status_type.completed == Some(true)
        || name_upper == "STATUS_FINAL"
        || name_upper == "STATUS_FULL_TIME"
    {
        return MatchStatus::Final;
    }
    if status_type.state == EspnStatusState::In {
        return MatchStatus::InProgress;
    }
    MatchStatus::Scheduled
}

fn parse_score(raw: Option<&StringOrNumber>) -> i64 {
    match raw {
        Some(StringOrNumber::Number(n)) if n.is_finite() => *n as i64,
        Some(StringOrNumber::String(s)) => parse_int_js(Some(s), 0),
        _ => 0,
    }
}

fn map_result(event: &EspnEvent, status: MatchStatus) -> Option<CanonicalResult> {
    if status != MatchStatus::Final {
        return None;
    }

    let competitors = &event.competitions[0].competitors;
    let home = competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Home)?;
    let away = competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Away)?;

    let home_score = parse_score(home.score.as_ref());
    let away_score = parse_score(away.score.as_ref());

    if home_score == away_score && home.winner != Some(true) && away.winner != Some(true) {
        return Some(CanonicalResult {
            home_score,
            away_score,
            winner_team_id: None,
            winner_name: None,
            is_draw: true,
        });
    }

    let winner = if home.winner == Some(true) {
        home
    } else if away.winner == Some(true) {
        away
    } else if home_score > away_score {
        home
    } else {
        away
    };

    Some(CanonicalResult {
        home_score,
        away_score,
        winner_team_id: Some(winner.team.id.clone()),
        winner_name: Some(winner.team.display_name.clone()),
        is_draw: false,
    })
}

fn extract_tournament_name(event: &EspnEvent, fallback: &str) -> String {
    if let Some(headline) = event.competitions[0]
        .notes
        .as_deref()
        .and_then(|notes| notes.first())
        .and_then(|note| note.headline.as_deref())
        .map(str::trim)
    {
        if !headline.is_empty() && headline.encode_utf16().count() <= 60 {
            return headline.to_owned();
        }
    }
    fallback.to_owned()
}

fn normalize_event(event: &EspnEvent) -> Option<CanonicalMatch> {
    let comp = event.competitions.first()?;
    let home = comp
        .competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Home)?;
    let away = comp
        .competitors
        .iter()
        .find(|c| c.home_away == EspnHomeAway::Away)?;

    let status = map_status(event);
    let status_obj = comp.status.as_ref().unwrap_or(&event.status);

    Some(CanonicalMatch {
        league_code: LeagueCode::Nba,
        source: NBA_PROVIDER_NAME.to_owned(),
        competition_slug: None,
        external_match_id: event.id.clone(),
        dedup_key: format!("nba:{}", event.id),
        tournament_name: extract_tournament_name(event, NBA_DEFAULT_TOURNAMENT_NAME),
        home_team_id: home.team.id.clone(),
        away_team_id: away.team.id.clone(),
        home_name: home.team.display_name.clone(),
        away_name: away.team.display_name.clone(),
        scheduled_start_utc: normalize_iso_timestamp(Some(&event.date)),
        status,
        period: status_obj.period.map(|p| p as i64),
        display_clock: status_obj.display_clock.clone(),
        status_detail_name: Some(status_obj.status_type.name.clone()),
        result: map_result(event, status),
    })
}

fn extract_nba_roster(match_record: &TrackedMatchRecord, summary: &EspnSummary) -> CanonicalRoster {
    let team_blocks = summary
        .boxscore
        .as_ref()
        .and_then(|b| b.players.as_deref())
        .unwrap_or(&[]);

    let build_team_lineup = |team_id: &str, team_name: &str| -> (TeamLineup, bool) {
        let block = team_blocks.iter().find(|entry| entry.team.id == team_id);
        let athletes: Vec<_> = block
            .map(|b| {
                b.statistics
                    .iter()
                    .flat_map(|s| s.athletes.iter())
                    .collect()
            })
            .unwrap_or_default();
        let starters: Vec<_> = athletes
            .iter()
            .copied()
            .filter(|a| a.starter == Some(true))
            .collect();

        if !starters.is_empty() {
            let players = starters
                .into_iter()
                .map(|a| LineupPlayer {
                    name: a.athlete.display_name.clone(),
                    position: a
                        .athlete
                        .position
                        .as_ref()
                        .and_then(|p| p.abbreviation.clone()),
                })
                .collect();
            return (
                TeamLineup {
                    team_id: team_id.to_owned(),
                    team_name: team_name.to_owned(),
                    formation: None,
                    players,
                },
                true,
            );
        }

        let players = athletes
            .into_iter()
            .take(8)
            .map(|a| LineupPlayer {
                name: a.athlete.display_name.clone(),
                position: a
                    .athlete
                    .position
                    .as_ref()
                    .and_then(|p| p.abbreviation.clone()),
            })
            .collect();
        (
            TeamLineup {
                team_id: team_id.to_owned(),
                team_name: team_name.to_owned(),
                formation: None,
                players,
            },
            false,
        )
    };

    let (home, home_confirmed) =
        build_team_lineup(&match_record.home_team_id, &match_record.home_name);
    let (away, away_confirmed) =
        build_team_lineup(&match_record.away_team_id, &match_record.away_name);

    if home_confirmed && away_confirmed {
        return CanonicalRoster {
            quality: RosterQuality::Confirmed,
            home,
            away,
            note: None,
        };
    }

    if !home.players.is_empty() || !away.players.is_empty() {
        return CanonicalRoster {
            quality: RosterQuality::Expected,
            home,
            away,
            note: Some("Confirmed starters were not finalized on ESPN yet.".to_owned()),
        };
    }

    CanonicalRoster {
        quality: RosterQuality::Unavailable,
        home,
        away,
        note: Some("Starting 5 not published on ESPN yet.".to_owned()),
    }
}

pub fn parse_espn_nba_scoreboard(
    raw: &Value,
    wanted: Option<&HashSet<String>>,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let scoreboard: EspnScoreboard = serde_json::from_value(raw.clone())?;
    scoreboard.validate()?;

    let mut results = Vec::new();
    for event in &scoreboard.events {
        if let Some(filter) = wanted {
            if !filter.contains(&event.id) {
                continue;
            }
        }
        if let Some(match_record) = normalize_event(event) {
            results.push(match_record);
        }
    }
    Ok(results)
}

pub fn parse_espn_nba_roster(
    match_record: &TrackedMatchRecord,
    raw: &Value,
) -> Result<CanonicalRoster, BoxError> {
    let summary: EspnSummary = serde_json::from_value(raw.clone())?;
    Ok(extract_nba_roster(match_record, &summary))
}

pub async fn fetch_espn_nba_scoreboard_by_date(
    date_key: &str,
    http: &dyn HttpClient,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let url = format!("{ESPN_BASE_URL}/{NBA_SPORT_PATH}/scoreboard?dates={date_key}");
    let raw = http.fetch_json(&url, FetchOptions::default()).await?;
    parse_espn_nba_scoreboard(&raw, None)
}

pub type NowProvider = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Clone)]
pub struct EspnNbaProvider {
    http: Arc<dyn HttpClient>,
    now_provider: NowProvider,
    slot: ConcurrencyLimiter,
}

impl EspnNbaProvider {
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self::with_now_provider(http, Arc::new(Utc::now))
    }

    pub fn with_now_provider(http: Arc<dyn HttpClient>, now_provider: NowProvider) -> Self {
        Self {
            http,
            now_provider,
            slot: limit_concurrency(8),
        }
    }

    async fn fetch_scoreboards(
        &self,
        dates: Vec<String>,
        wanted: Option<HashSet<String>>,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let mut set = JoinSet::new();
        for (idx, date_key) in dates.into_iter().enumerate() {
            let http = Arc::clone(&self.http);
            let slot = self.slot.clone();
            let wanted = wanted.clone();
            set.spawn(async move {
                let res = slot
                    .run(|| async move {
                        let url =
                            format!("{ESPN_BASE_URL}/{NBA_SPORT_PATH}/scoreboard?dates={date_key}");
                        let raw = http.fetch_json(&url, FetchOptions::default()).await?;
                        parse_espn_nba_scoreboard(&raw, wanted.as_ref())
                    })
                    .await;
                (idx, res)
            });
        }

        let mut batches = Vec::new();
        while let Some(joined) = set.join_next().await {
            let (idx, res) = joined?;
            batches.push((idx, res?));
        }
        batches.sort_by_key(|(idx, _)| *idx);

        let mut deduped: HashMap<String, CanonicalMatch> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for (_, batch) in batches {
            for m in batch {
                if !deduped.contains_key(&m.dedup_key) {
                    order.push(m.dedup_key.clone());
                }
                deduped.insert(m.dedup_key.clone(), m);
            }
        }

        Ok(order
            .into_iter()
            .filter_map(|k| deduped.remove(&k))
            .collect())
    }
}

impl Default for EspnNbaProvider {
    fn default() -> Self {
        struct GlobalHttpClient;
        impl HttpClient for GlobalHttpClient {
            fn fetch_json<'a>(
                &'a self,
                url: &'a str,
                options: FetchOptions,
            ) -> BoxFuture<'a, Result<Value, sr_core::http::HttpFetchError>> {
                default_http_client().fetch_json(url, options)
            }

            fn fetch_text<'a>(
                &'a self,
                url: &'a str,
                options: FetchOptions,
            ) -> BoxFuture<'a, Result<String, sr_core::http::HttpFetchError>> {
                default_http_client().fetch_text(url, options)
            }
        }
        Self::new(Arc::new(GlobalHttpClient))
    }
}

impl LeagueProvider for EspnNbaProvider {
    fn name(&self) -> &str {
        NBA_PROVIDER_NAME
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Nba
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let days = days_ahead.max(1) as i64;
            let base = (self.now_provider)();
            let date_keys: Vec<String> = (0..days)
                .map(|offset| format_espn_date(add_utc_days(base, offset)))
                .collect();
            self.fetch_scoreboards(date_keys, None).await
        })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            if matches.is_empty() {
                return Ok(Vec::new());
            }

            let base = (self.now_provider)();
            let mut date_keys = BTreeSet::new();
            date_keys.insert(format_espn_date(add_utc_days(base, -1)));
            date_keys.insert(format_espn_date(base));
            for m in matches {
                if let Some(ms) = parse_date_ms(&m.scheduled_start_utc) {
                    if let Some(dt) = DateTime::from_timestamp_millis(ms) {
                        date_keys.insert(format_espn_date(dt));
                    }
                }
            }

            let wanted: HashSet<String> = matches
                .iter()
                .map(|m| m.external_match_id.clone())
                .collect();
            self.fetch_scoreboards(date_keys.into_iter().collect(), Some(wanted))
                .await
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let url = format!(
                "{ESPN_BASE_URL}/{NBA_SPORT_PATH}/summary?event={}",
                encode_uri_component(&match_record.external_match_id)
            );
            let raw = self.http.fetch_json(&url, FetchOptions::default()).await?;
            parse_espn_nba_roster(match_record, &raw)
        })
    }
}
