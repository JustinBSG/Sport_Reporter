//! ESPN English Premier League & cup competitions provider matching
//! `src/providers/espn/espnProvider.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, Datelike, Duration, Utc};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{fetch_json, fetch_text, limit_concurrency, ConcurrencyLimiter, FetchOptions};
use sr_core::xml::{normalize_iso_timestamp, parse_date_ms};
use sr_db::DEFAULT_TEAM_CATALOG;
use tokio::task::JoinSet;

use crate::schemas::{
    EspnEvent, EspnHomeAway, EspnScoreboard, EspnStatusState, EspnSummary, StringOrNumber,
};

const ESPN_BASE_URL: &str = "https://site.api.espn.com/apis/site/v2/sports";
const ESPN_EPL_SOURCE: &str = "espn-epl";
const ESPN_EPL_SPORT_PATH: &str = "soccer/eng.1";
const ESPN_EPL_DEFAULT_TOURNAMENT: &str = "English Premier League";

static FETCH_SLOT: LazyLock<ConcurrencyLimiter> = LazyLock::new(|| limit_concurrency(8));

/// Matches JavaScript's `encodeURIComponent` unreserved set: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
const JS_ENCODE_URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CupCompetition {
    pub slug: &'static str,
    pub name: &'static str,
}

pub const EPL_CUP_COMPETITIONS: &[CupCompetition] = &[
    CupCompetition {
        slug: "uefa.champions",
        name: "UEFA Champions League",
    },
    CupCompetition {
        slug: "eng.fa",
        name: "FA Cup",
    },
    CupCompetition {
        slug: "eng.league_cup",
        name: "Carabao Cup",
    },
];

pub static EPL_CLUB_TEAM_IDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    DEFAULT_TEAM_CATALOG
        .iter()
        .filter(|team| team.league_code == LeagueCode::Epl)
        .map(|team| team.external_team_id)
        .collect()
});

pub type JsonFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Value, BoxError>> + Send + Sync>;

pub type TextFetcher =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<String, BoxError>> + Send + Sync>;

pub type NowProvider = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub fn default_json_fetcher() -> JsonFetcher {
    Arc::new(|url: String| {
        Box::pin(async move {
            fetch_json(&url, FetchOptions::default())
                .await
                .map_err(|err| Box::new(err) as BoxError)
        })
    })
}

pub fn default_text_fetcher() -> TextFetcher {
    Arc::new(|url: String| {
        Box::pin(async move {
            fetch_text(&url, FetchOptions::default())
                .await
                .map_err(|err| Box::new(err) as BoxError)
        })
    })
}

pub fn encode_uri_component(raw: &str) -> String {
    utf8_percent_encode(raw, JS_ENCODE_URI_COMPONENT_SET).to_string()
}

pub fn infer_epl_competition_slug(tournament_name: &str, explicit_slug: Option<&str>) -> String {
    if let Some(clean) = explicit_slug.map(str::trim).filter(|s| !s.is_empty()) {
        return clean.to_owned();
    }
    let lower = tournament_name.to_lowercase();
    if lower.contains("champions league") {
        return "uefa.champions".to_owned();
    }
    if lower.contains("fa cup") {
        return "eng.fa".to_owned();
    }
    if lower.contains("carabao cup") || lower.contains("efl cup") || lower.contains("league cup") {
        return "eng.league_cup".to_owned();
    }
    "eng.1".to_owned()
}

pub fn format_espn_date(date: DateTime<Utc>) -> String {
    format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
}

pub fn add_utc_days(base: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    base + Duration::days(days)
}

fn map_status(event: &EspnEvent) -> MatchStatus {
    let status_type = event.competitions[0]
        .status
        .as_ref()
        .map_or(&event.status.status_type, |s| &s.status_type);
    let name_upper = status_type.name.to_uppercase();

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
    raw.map_or(0, StringOrNumber::parse_score)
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
    let home_winner = home.winner.unwrap_or(false);
    let away_winner = away.winner.unwrap_or(false);

    if home_score == away_score && !home_winner && !away_winner {
        return Some(CanonicalResult {
            home_score,
            away_score,
            winner_team_id: None,
            winner_name: None,
            is_draw: true,
        });
    }

    let winner = if home_winner {
        home
    } else if away_winner {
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

fn normalize_event(event: &EspnEvent, cup: Option<CupCompetition>) -> Option<CanonicalMatch> {
    let comp = &event.competitions[0];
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
        league_code: LeagueCode::Epl,
        source: ESPN_EPL_SOURCE.to_owned(),
        competition_slug: cup.map(|c| c.slug.to_owned()),
        external_match_id: event.id.clone(),
        dedup_key: format!("epl:{}", event.id),
        tournament_name: cup.map_or_else(
            || extract_tournament_name(event, ESPN_EPL_DEFAULT_TOURNAMENT),
            |c| c.name.to_owned(),
        ),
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

fn extract_epl_roster(match_record: &TrackedMatchRecord, summary: &EspnSummary) -> CanonicalRoster {
    let rosters = summary.rosters.as_deref().unwrap_or(&[]);
    let build_team_lineup = |team_id: &str, team_name: &str| -> (TeamLineup, bool) {
        let entry = rosters.iter().find(|r| r.team.id == team_id);
        let players = entry.and_then(|r| r.roster.as_deref()).unwrap_or(&[]);
        let starters: Vec<LineupPlayer> = players
            .iter()
            .filter(|p| p.starter == Some(true))
            .map(|p| LineupPlayer {
                name: p.athlete.display_name.clone(),
                position: p.position.as_ref().and_then(|pos| pos.abbreviation.clone()),
            })
            .collect();

        let has_confirmed = !starters.is_empty();
        (
            TeamLineup {
                team_id: team_id.to_owned(),
                team_name: team_name.to_owned(),
                formation: entry.and_then(|r| r.formation.clone()),
                players: starters,
            },
            has_confirmed,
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

    CanonicalRoster {
        quality: RosterQuality::Unavailable,
        home,
        away,
        note: Some("Starting XI not published on ESPN yet.".to_owned()),
    }
}

fn tracked_competition(match_record: &TrackedMatchRecord) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(&match_record.last_payload_json) {
        if let Some(slug) = value.get("competitionSlug").and_then(Value::as_str) {
            return infer_epl_competition_slug(&match_record.tournament_name, Some(slug));
        }
    }
    infer_epl_competition_slug(&match_record.tournament_name, None)
}

async fn fetch_scoreboard(
    date_key: String,
    fetcher: JsonFetcher,
    cup: Option<CupCompetition>,
    wanted: Option<Arc<HashSet<String>>>,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let path = match cup {
        Some(c) => format!("soccer/{}", c.slug),
        None => ESPN_EPL_SPORT_PATH.to_owned(),
    };
    let url = format!("{ESPN_BASE_URL}/{path}/scoreboard?dates={date_key}");
    let raw = fetcher(url).await?;
    let parsed: EspnScoreboard = serde_json::from_value(raw)?;
    parsed.validate()?;

    let mut results = Vec::new();
    for event in &parsed.events {
        if let Some(ref set) = wanted {
            if !set.contains(&event.id) {
                continue;
            }
        }
        let Some(matched) = normalize_event(event, cup) else {
            continue;
        };
        if cup.is_some()
            && !EPL_CLUB_TEAM_IDS.contains(matched.home_team_id.as_str())
            && !EPL_CLUB_TEAM_IDS.contains(matched.away_team_id.as_str())
        {
            continue;
        }
        results.push(matched);
    }
    Ok(results)
}

pub async fn fetch_espn_epl_scoreboard_by_date(
    date_key: &str,
    fetcher: Option<JsonFetcher>,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let f = fetcher.unwrap_or_else(default_json_fetcher);
    fetch_scoreboard(date_key.to_owned(), f, None, None).await
}

#[derive(Clone)]
pub struct EspnEplProvider {
    fetcher: JsonFetcher,
    now_provider: NowProvider,
}

impl EspnEplProvider {
    pub fn new(fetcher: JsonFetcher, now_provider: NowProvider) -> Self {
        Self {
            fetcher,
            now_provider,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(default_json_fetcher(), Arc::new(Utc::now))
    }

    async fn fetch_scoreboards(
        &self,
        dates: &[String],
        active: Option<&[TrackedMatchRecord]>,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let wanted: Option<Arc<HashSet<String>>> =
            active.map(|list| Arc::new(list.iter().map(|m| m.external_match_id.clone()).collect()));
        let slugs: Option<HashSet<String>> =
            active.map(|list| list.iter().map(tracked_competition).collect());

        let mut tasks: Vec<(bool, String, Option<CupCompetition>)> = Vec::new();
        if slugs.as_ref().is_none_or(|s| s.contains("eng.1")) {
            for date in dates {
                tasks.push((true, date.clone(), None));
            }
        }
        let primary_count = tasks.len();

        for cup in EPL_CUP_COMPETITIONS {
            if slugs.as_ref().is_some_and(|s| !s.contains(cup.slug)) {
                continue;
            }
            for date in dates {
                tasks.push((false, date.clone(), Some(*cup)));
            }
        }

        let mut join_set = JoinSet::new();
        for (idx, (is_primary, date, cup)) in tasks.into_iter().enumerate() {
            let fetcher = Arc::clone(&self.fetcher);
            let wanted = wanted.clone();
            let slot = FETCH_SLOT.clone();
            join_set.spawn(async move {
                let res = slot
                    .run(|| fetch_scoreboard(date, fetcher, cup, wanted))
                    .await;
                if is_primary {
                    (idx, res)
                } else {
                    (idx, Ok(res.unwrap_or_default()))
                }
            });
        }

        let mut batches: Vec<(usize, Result<Vec<CanonicalMatch>, BoxError>)> = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            let pair = joined.map_err(|err| Box::new(err) as BoxError)?;
            batches.push(pair);
        }
        batches.sort_by_key(|(idx, _)| *idx);

        // Preserve JS Map insertion order across primary then cup batches.
        let mut deduped: Vec<CanonicalMatch> = Vec::new();
        let mut index_by_key: HashMap<String, usize> = HashMap::new();
        for (i, batch_res) in batches {
            let batch = batch_res?;
            for m in batch {
                if let Some(&existing_idx) = index_by_key.get(&m.dedup_key) {
                    if i < primary_count {
                        deduped[existing_idx] = m;
                    }
                } else {
                    let pos = deduped.len();
                    index_by_key.insert(m.dedup_key.clone(), pos);
                    deduped.push(m);
                }
            }
        }

        Ok(deduped)
    }
}

impl Default for EspnEplProvider {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl LeagueProvider for EspnEplProvider {
    fn name(&self) -> &str {
        ESPN_EPL_SOURCE
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Epl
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
            self.fetch_scoreboards(&date_keys, None).await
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
            let mut seen = HashSet::new();
            let mut date_keys = Vec::new();
            let mut push_unique = |k: String| {
                if seen.insert(k.clone()) {
                    date_keys.push(k);
                }
            };

            push_unique(format_espn_date(add_utc_days(base, -1)));
            push_unique(format_espn_date(base));
            for m in matches {
                if let Some(ms) = parse_date_ms(&m.scheduled_start_utc) {
                    if let Some(dt) = DateTime::<Utc>::from_timestamp_millis(ms) {
                        push_unique(format_espn_date(dt));
                    }
                }
            }

            self.fetch_scoreboards(&date_keys, Some(matches)).await
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let slug = tracked_competition(match_record);
            let url = format!(
                "{ESPN_BASE_URL}/soccer/{slug}/summary?event={}",
                encode_uri_component(&match_record.external_match_id)
            );
            let raw = (self.fetcher)(url).await?;
            let parsed: EspnSummary = serde_json::from_value(raw)?;
            Ok(extract_epl_roster(match_record, &parsed))
        })
    }
}
