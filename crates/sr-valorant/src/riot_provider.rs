//! Official Riot Valorant Esports API provider matching
//! `src/providers/valorant/riotProvider.ts`.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{current_time_ms, parse_date_ms};
use tokio::sync::Mutex;

use crate::riot_schemas::{
    ValorantRiotLeague, ValorantRiotLeaguesResponse, ValorantRiotScheduleEvent,
    ValorantRiotScheduleResponse,
};
use crate::team_mapper::{build_valorant_dedup_key, canonicalize_valorant_team_id};

pub const RIOT_VAL_API_BASE: &str = "https://esports-api.service.valorantesports.com/persisted/val";
const LEAGUES_CACHE_TTL_MS: i64 = 6 * 60 * 60 * 1000;
const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

pub const OFFICIAL_VALORANT_LEAGUE_SLUGS: &[&str] = &[
    "vct_americas",
    "vct_emea",
    "vct_pacific",
    "vct_china",
    "vct_masters",
    "champions",
];

struct CachedLeagues {
    items: Vec<ValorantRiotLeague>,
    fetched_at_ms: i64,
}

static CACHED_LEAGUES: LazyLock<Mutex<Option<CachedLeagues>>> = LazyLock::new(|| Mutex::new(None));

fn encode_query_component(value: &str) -> String {
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}

pub async fn get_valorant_riot_leagues(
    api_key: &str,
    client: Option<&dyn HttpClient>,
) -> Result<Vec<ValorantRiotLeague>, BoxError> {
    let use_cache = client.is_none();
    if use_cache {
        let mut guard = CACHED_LEAGUES.lock().await;
        let now_ms = current_time_ms();
        if let Some(cached) = guard.as_ref() {
            if now_ms.saturating_sub(cached.fetched_at_ms) < LEAGUES_CACHE_TTL_MS {
                return Ok(cached.items.clone());
            }
        }
        // Hold the mutex across the network fetch so concurrent callers coalesce.
        let url = format!("{RIOT_VAL_API_BASE}/getLeagues?hl=en-US&sport=val");
        let raw = default_http_client()
            .fetch_json(
                &url,
                FetchOptions::default().with_header("x-api-key", api_key),
            )
            .await?;
        let parsed: ValorantRiotLeaguesResponse = serde_json::from_value(raw)?;
        let items = parsed.data.leagues;
        *guard = Some(CachedLeagues {
            items: items.clone(),
            fetched_at_ms: current_time_ms(),
        });
        return Ok(items);
    }

    let fetcher = client.expect("checked above");
    let url = format!("{RIOT_VAL_API_BASE}/getLeagues?hl=en-US&sport=val");
    let raw = fetcher
        .fetch_json(
            &url,
            FetchOptions::default().with_header("x-api-key", api_key),
        )
        .await?;
    let parsed: ValorantRiotLeaguesResponse = serde_json::from_value(raw)?;
    Ok(parsed.data.leagues)
}

fn is_tbd_team(name: &str, code: Option<&str>) -> bool {
    let clean_name = name.trim().to_ascii_uppercase();
    let clean_code = code.unwrap_or("").trim().to_ascii_uppercase();
    clean_name == "TBD" || clean_code == "TBD" || clean_name == "TO BE DETERMINED"
}

fn map_riot_state(state: &str) -> MatchStatus {
    match state.to_ascii_lowercase().as_str() {
        "completed" | "post" => MatchStatus::Final,
        "inprogress" | "in_progress" | "live" => MatchStatus::InProgress,
        "cancelled" | "canceled" => MatchStatus::Cancelled,
        _ => MatchStatus::Scheduled,
    }
}

fn build_tournament_name(ev: &ValorantRiotScheduleEvent) -> String {
    let split_name = ev
        .tournament
        .as_ref()
        .and_then(|t| t.split.as_ref())
        .and_then(|s| s.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let league_name = ev
        .league
        .as_ref()
        .map(|l| l.name.trim())
        .filter(|s| !s.is_empty());
    let base = split_name.or(league_name).unwrap_or("VCT");
    let block = ev
        .block_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let count = ev
        .match_info
        .as_ref()
        .and_then(|m| m.strategy.as_ref())
        .and_then(|s| s.count);
    let bo_label = match count {
        Some(n) if n > 1 => format!(" (BO{n})"),
        _ => String::new(),
    };

    match block {
        Some(blk) if !base.to_lowercase().contains(&blk.to_lowercase()) => {
            format!("{base} — {blk}{bo_label}")
        }
        _ => format!("{base}{bo_label}"),
    }
}

pub fn map_valorant_riot_event_to_match(ev: &ValorantRiotScheduleEvent) -> Option<CanonicalMatch> {
    if let Some(ref kind) = ev.event_type {
        if kind != "match" {
            return None;
        }
    }
    let match_info = ev.match_info.as_ref()?;
    if match_info.id.is_empty() {
        return None;
    }
    let team_a = match_info.teams.first()?;
    let team_b = match_info.teams.get(1)?;
    if is_tbd_team(&team_a.name, team_a.code.as_deref())
        || is_tbd_team(&team_b.name, team_b.code.as_deref())
    {
        return None;
    }

    let home_team_id =
        canonicalize_valorant_team_id(team_a.code.as_deref().unwrap_or(&team_a.name));
    let away_team_id =
        canonicalize_valorant_team_id(team_b.code.as_deref().unwrap_or(&team_b.name));
    let status = map_riot_state(&ev.state);
    let home_score = team_a
        .result
        .as_ref()
        .and_then(|r| r.game_wins)
        .unwrap_or(0);
    let away_score = team_b
        .result
        .as_ref()
        .and_then(|r| r.game_wins)
        .unwrap_or(0);

    let winner_team_id = if status == MatchStatus::Final {
        let a_win = team_a.result.as_ref().and_then(|r| r.outcome.as_deref()) == Some("win");
        let b_win = team_b.result.as_ref().and_then(|r| r.outcome.as_deref()) == Some("win");
        if a_win || home_score > away_score {
            Some(home_team_id.clone())
        } else if b_win || away_score > home_score {
            Some(away_team_id.clone())
        } else {
            None
        }
    } else {
        None
    };

    let result = if status == MatchStatus::Final {
        let winner_name = if winner_team_id.as_deref() == Some(home_team_id.as_str()) {
            Some(team_a.name.clone())
        } else if winner_team_id.as_deref() == Some(away_team_id.as_str()) {
            Some(team_b.name.clone())
        } else {
            None
        };
        let is_draw = winner_team_id.is_none();
        Some(CanonicalResult {
            home_score,
            away_score,
            winner_team_id,
            winner_name,
            is_draw,
        })
    } else {
        None
    };

    Some(CanonicalMatch {
        league_code: LeagueCode::Valorant,
        source: "valorant-riot".to_owned(),
        competition_slug: ev.league.as_ref().and_then(|l| l.slug.clone()),
        external_match_id: match_info.id.clone(),
        dedup_key: build_valorant_dedup_key(&home_team_id, &away_team_id, &ev.start_time),
        tournament_name: build_tournament_name(ev),
        home_team_id,
        away_team_id,
        home_name: team_a.name.clone(),
        away_name: team_b.name.clone(),
        scheduled_start_utc: ev.start_time.clone(),
        status,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result,
    })
}

pub async fn fetch_valorant_riot_league_matches(
    api_key: &str,
    league_slug: &str,
    client: Option<&dyn HttpClient>,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let leagues = get_valorant_riot_leagues(api_key, client).await?;
    let Some(league) = leagues.iter().find(|l| l.slug == league_slug) else {
        return Ok(Vec::new());
    };
    let url = format!(
        "{RIOT_VAL_API_BASE}/getSchedule?hl=en-US&sport=val&leagueId={}",
        encode_query_component(&league.id)
    );
    let opts = FetchOptions::default().with_header("x-api-key", api_key);
    let raw = match client {
        Some(fetcher) => fetcher.fetch_json(&url, opts).await?,
        None => default_http_client().fetch_json(&url, opts).await?,
    };
    let parsed: ValorantRiotScheduleResponse = serde_json::from_value(raw)?;
    Ok(parsed
        .data
        .schedule
        .events
        .iter()
        .filter_map(map_valorant_riot_event_to_match)
        .collect())
}

pub type NowMsFn = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Clone)]
pub struct ValorantRiotProviderOptions {
    pub api_key: String,
    pub client: Option<Arc<dyn HttpClient>>,
    pub league_slugs: Vec<String>,
    pub now_ms: NowMsFn,
}

impl ValorantRiotProviderOptions {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            client: None,
            league_slugs: OFFICIAL_VALORANT_LEAGUE_SLUGS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            now_ms: Arc::new(current_time_ms),
        }
    }
}

pub struct ValorantRiotProvider {
    api_key: String,
    client: Option<Arc<dyn HttpClient>>,
    league_slugs: Vec<String>,
    now_ms: NowMsFn,
}

impl ValorantRiotProvider {
    pub fn new(options: ValorantRiotProviderOptions) -> Self {
        Self {
            api_key: options.api_key,
            client: options.client,
            league_slugs: options.league_slugs,
            now_ms: options.now_ms,
        }
    }

    async fn fetch_all(&self, days_ahead: Option<u32>) -> Result<Vec<CanonicalMatch>, BoxError> {
        let mut set = tokio::task::JoinSet::new();
        for slug in &self.league_slugs {
            let api_key = self.api_key.clone();
            let slug = slug.clone();
            let client = self.client.clone();
            set.spawn(async move {
                fetch_valorant_riot_league_matches(&api_key, &slug, client.as_deref()).await
            });
        }

        let mut all = Vec::new();
        while let Some(joined) = set.join_next().await {
            let mut items = joined??;
            all.append(&mut items);
        }

        let Some(days_ahead) = days_ahead else {
            return Ok(all);
        };
        let now_ms = (self.now_ms)();
        let min_ms = now_ms - MS_PER_DAY;
        let max_ms = now_ms + i64::from(days_ahead) * MS_PER_DAY;
        let mut filtered: Vec<CanonicalMatch> = all
            .into_iter()
            .filter(|m| {
                parse_date_ms(&m.scheduled_start_utc).is_some_and(|ms| ms >= min_ms && ms <= max_ms)
            })
            .collect();
        filtered.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
        Ok(filtered)
    }
}

impl LeagueProvider for ValorantRiotProvider {
    fn name(&self) -> &str {
        "valorant-riot"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Valorant
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move { self.fetch_all(Some(days_ahead)).await })
    }

    fn fetch_active_matches<'a>(
        &'a self,
        matches: &'a [TrackedMatchRecord],
    ) -> BoxFuture<'a, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            if matches.is_empty() {
                return Ok(Vec::new());
            }
            let wanted: HashSet<&str> = matches.iter().map(|m| m.dedup_key.as_str()).collect();
            let all = self.fetch_all(None).await?;
            Ok(all
                .into_iter()
                .filter(|m| wanted.contains(m.dedup_key.as_str()))
                .collect())
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            Ok(CanonicalRoster {
                quality: RosterQuality::Unavailable,
                home: TeamLineup {
                    team_id: match_record.home_team_id.clone(),
                    team_name: match_record.home_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
                away: TeamLineup {
                    team_id: match_record.away_team_id.clone(),
                    team_name: match_record.away_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
                note: Some(
                    "Riot Valorant API does not expose pre-game player lineups; deferring to VLR."
                        .to_owned(),
                ),
            })
        })
    }
}
