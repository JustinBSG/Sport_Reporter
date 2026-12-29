//! Riot LoL Esports API provider matching `src/providers/lol/riotProvider.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use sr_core::config::DEFAULT_LOL_ESPORTS_API_KEY;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{fetch_json, FetchOptions};
use sr_core::xml::{current_time_ms, format_iso_ms, parse_date_ms};
use tokio::sync::{Mutex, RwLock};

use crate::riot_schemas::{
    parse_riot_leagues_response, parse_riot_schedule_response, parse_riot_teams_response,
    RiotLeague, RiotPlayer, RiotScheduleEvent, RiotScheduleEventState,
};
use crate::team_mapper::{build_lol_dedup_key, get_riot_team_slug, resolve_lol_team_id};

pub(crate) const RIOT_ESPORTS_BASE_URL: &str = "https://esports-api.lolesports.com/persisted/gw";
const RIOT_LEAGUES_TTL_MS: i64 = 6 * 60 * 60 * 1000;
const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

pub const OFFICIAL_RIOT_LEAGUE_SLUGS: [&str; 8] = [
    "lck",
    "lpl",
    "lec",
    "lcs",
    "lta_n",
    "first_stand",
    "msi",
    "worlds",
];

const ROLE_ORDER: [&str; 5] = ["top", "jungle", "mid", "bottom", "support"];

/// Matches JavaScript's `encodeURIComponent` unreserved set: `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
pub(crate) const JS_ENCODE_URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub(crate) fn encode_uri_component(raw: &str) -> String {
    utf8_percent_encode(raw, JS_ENCODE_URI_COMPONENT_SET).to_string()
}

pub type JsonFetcherFn = Arc<
    dyn Fn(String, Vec<(String, String)>) -> BoxFuture<'static, Result<Value, BoxError>>
        + Send
        + Sync,
>;

pub type ClockFn = Arc<dyn Fn() -> i64 + Send + Sync>;

pub(crate) fn default_json_fetcher() -> JsonFetcherFn {
    Arc::new(|url, headers| {
        Box::pin(async move {
            let mut opts = FetchOptions::default();
            for (k, v) in headers {
                opts = opts.with_header(k, v);
            }
            fetch_json(&url, opts)
                .await
                .map_err(|e| Box::new(e) as BoxError)
        })
    })
}

struct CachedRiotLeagues {
    expires_at: i64,
    leagues: Vec<RiotLeague>,
}

static RIOT_LEAGUES_CACHE: LazyLock<Mutex<Option<CachedRiotLeagues>>> =
    LazyLock::new(|| Mutex::new(None));

#[derive(Clone, Default)]
pub struct RiotLeaguesOptions {
    pub api_key: Option<String>,
    pub fetcher: Option<JsonFetcherFn>,
    pub now_provider: Option<ClockFn>,
}

pub async fn get_riot_leagues(options: &RiotLeaguesOptions) -> Result<Vec<RiotLeague>, BoxError> {
    let api_key = options
        .api_key
        .clone()
        .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());
    let headers = vec![("x-api-key".to_owned(), api_key)];
    let url = format!("{RIOT_ESPORTS_BASE_URL}/getLeagues?hl=en-US");

    // Bypass module cache when an injected test/preview fetcher is supplied
    if let Some(ref fetcher) = options.fetcher {
        let raw = fetcher(url, headers).await?;
        let parsed = parse_riot_leagues_response(&raw).map_err(|e| -> BoxError { e.into() })?;
        return Ok(parsed.data.leagues);
    }

    let now_ms = options
        .now_provider
        .as_ref()
        .map_or_else(current_time_ms, |f| f());

    // Serialize cache lookup and network refresh so concurrent cold starts coalesce.
    let mut guard = RIOT_LEAGUES_CACHE.lock().await;
    if let Some(ref cached) = *guard {
        if cached.expires_at > now_ms {
            return Ok(cached.leagues.clone());
        }
    }

    let fetcher = default_json_fetcher();
    let raw = fetcher(url, headers).await?;
    let parsed = parse_riot_leagues_response(&raw).map_err(|e| -> BoxError { e.into() })?;
    let leagues = parsed.data.leagues;
    let refreshed_now = options
        .now_provider
        .as_ref()
        .map_or_else(current_time_ms, |f| f());
    *guard = Some(CachedRiotLeagues {
        expires_at: refreshed_now + RIOT_LEAGUES_TTL_MS,
        leagues: leagues.clone(),
    });
    Ok(leagues)
}

#[derive(Clone, Default)]
pub struct LolRiotProviderOptions {
    pub api_key: Option<String>,
    pub fetcher: Option<JsonFetcherFn>,
    pub now_provider: Option<ClockFn>,
}

fn map_riot_state(state: RiotScheduleEventState) -> MatchStatus {
    match state {
        RiotScheduleEventState::InProgress => MatchStatus::InProgress,
        RiotScheduleEventState::Completed => MatchStatus::Final,
        RiotScheduleEventState::Unstarted => MatchStatus::Scheduled,
    }
}

fn is_tbd_team(code: &str, name: &str) -> bool {
    code.trim().eq_ignore_ascii_case("TBD") || name.trim().eq_ignore_ascii_case("TBD")
}

fn format_tournament_label(
    league_name: &str,
    block_name: Option<&str>,
    best_of_count: Option<u64>,
) -> String {
    let stage = block_name.map(str::trim).unwrap_or("");
    let base = if !stage.is_empty() && !stage.eq_ignore_ascii_case(league_name.trim()) {
        format!("{league_name} — {stage}")
    } else {
        league_name.to_owned()
    };

    if let Some(count) = best_of_count {
        if count > 1 {
            return format!("{base} (BO{count})");
        }
    }
    base
}

#[allow(clippy::too_many_arguments)]
fn map_riot_result(
    home_team_id: &str,
    away_team_id: &str,
    home_name: &str,
    away_name: &str,
    home_wins: i64,
    away_wins: i64,
    home_outcome: Option<&str>,
    away_outcome: Option<&str>,
) -> CanonicalResult {
    let home_won =
        home_outcome == Some("win") || (away_outcome != Some("win") && home_wins > away_wins);
    let away_won =
        away_outcome == Some("win") || (home_outcome != Some("win") && away_wins > home_wins);

    if !home_won && !away_won {
        return CanonicalResult {
            home_score: home_wins,
            away_score: away_wins,
            winner_team_id: None,
            winner_name: None,
            is_draw: true,
        };
    }

    CanonicalResult {
        home_score: home_wins,
        away_score: away_wins,
        winner_team_id: Some(if home_won {
            home_team_id.to_owned()
        } else {
            away_team_id.to_owned()
        }),
        winner_name: Some(if home_won {
            home_name.to_owned()
        } else {
            away_name.to_owned()
        }),
        is_draw: false,
    }
}

fn normalize_riot_event(event: &RiotScheduleEvent, league: &RiotLeague) -> Option<CanonicalMatch> {
    if event.event_type != "match" {
        return None;
    }
    let match_data = event.match_data.as_ref()?;
    if match_data.teams.len() < 2 {
        return None;
    }

    let team_a = &match_data.teams[0];
    let team_b = &match_data.teams[1];
    if is_tbd_team(&team_a.code, &team_a.name) || is_tbd_team(&team_b.code, &team_b.name) {
        return None;
    }

    let home_team_id = resolve_lol_team_id(&team_a.code, &team_a.name);
    let away_team_id = resolve_lol_team_id(&team_b.code, &team_b.name);
    let start_ms = parse_date_ms(&event.start_time)?;
    let start_iso = format_iso_ms(start_ms);
    let status = map_riot_state(event.state);
    let league_name = event
        .league
        .as_ref()
        .map_or(league.name.as_str(), |l| l.name.as_str());

    let result = if status == MatchStatus::Final {
        let home_res = team_a.result.as_ref();
        let away_res = team_b.result.as_ref();
        Some(map_riot_result(
            &home_team_id,
            &away_team_id,
            &team_a.name,
            &team_b.name,
            home_res.and_then(|r| r.game_wins).unwrap_or(0) as i64,
            away_res.and_then(|r| r.game_wins).unwrap_or(0) as i64,
            home_res.and_then(|r| r.outcome.as_deref()),
            away_res.and_then(|r| r.outcome.as_deref()),
        ))
    } else {
        None
    };

    Some(CanonicalMatch {
        league_code: LeagueCode::Lol,
        source: "lol-riot".to_owned(),
        competition_slug: None,
        external_match_id: match_data.id.clone(),
        dedup_key: build_lol_dedup_key(&home_team_id, &away_team_id, &start_iso),
        tournament_name: format_tournament_label(
            league_name,
            event.block_name.as_deref(),
            match_data.strategy.as_ref().and_then(|s| s.count),
        ),
        home_team_id,
        away_team_id,
        home_name: team_a.name.clone(),
        away_name: team_b.name.clone(),
        scheduled_start_utc: start_iso,
        status,
        period: None,
        display_clock: None,
        status_detail_name: None,
        result,
    })
}

fn select_primary_five_players(raw_players: &[RiotPlayer]) -> Vec<LineupPlayer> {
    let mut by_role: HashMap<&'static str, LineupPlayer> = HashMap::new();
    for player in raw_players {
        if let Some(ref raw_role) = player.role {
            let role_key = raw_role.trim().to_ascii_lowercase();
            if let Some(&canonical_role) = ROLE_ORDER.iter().find(|&&r| r == role_key.as_str()) {
                by_role
                    .entry(canonical_role)
                    .or_insert_with(|| LineupPlayer {
                        name: player.summoner_name.clone(),
                        position: Some(canonical_role.to_ascii_uppercase()),
                    });
            }
        }
    }

    let ordered: Vec<LineupPlayer> = ROLE_ORDER
        .iter()
        .filter_map(|role| by_role.remove(role))
        .collect();
    if !ordered.is_empty() {
        return ordered;
    }

    raw_players
        .iter()
        .take(5)
        .map(|player| LineupPlayer {
            name: player.summoner_name.clone(),
            position: player
                .role
                .as_ref()
                .filter(|r| !r.is_empty())
                .map(|r| r.to_ascii_uppercase()),
        })
        .collect()
}

async fn fetch_league_schedule(
    league: &RiotLeague,
    fetcher: &JsonFetcherFn,
    api_key: &str,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let url = format!(
        "{RIOT_ESPORTS_BASE_URL}/getSchedule?hl=en-US&leagueId={}",
        encode_uri_component(&league.id)
    );
    let raw = fetcher(url, vec![("x-api-key".to_owned(), api_key.to_owned())]).await?;
    let parsed = parse_riot_schedule_response(&raw).map_err(|e| -> BoxError { e.into() })?;
    let mut matches = Vec::new();
    for event in &parsed.data.schedule.events {
        if let Some(m) = normalize_riot_event(event, league) {
            matches.push(m);
        }
    }
    Ok(matches)
}

fn sorted_matches(matches: HashMap<String, CanonicalMatch>) -> Vec<CanonicalMatch> {
    let mut out: Vec<CanonicalMatch> = matches.into_values().collect();
    out.sort_by(|a, b| a.scheduled_start_utc.cmp(&b.scheduled_start_utc));
    out
}

pub struct LolRiotProvider {
    api_key: String,
    fetcher: JsonFetcherFn,
    injected_fetcher: Option<JsonFetcherFn>,
    now_provider: ClockFn,
    cached_leagues: Mutex<Option<Vec<RiotLeague>>>,
    league_by_match: RwLock<HashMap<String, RiotLeague>>,
}

impl LolRiotProvider {
    pub fn new(options: LolRiotProviderOptions) -> Self {
        let api_key = options
            .api_key
            .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());
        let injected_fetcher = options.fetcher.clone();
        let fetcher = options.fetcher.unwrap_or_else(default_json_fetcher);
        let now_provider = options
            .now_provider
            .unwrap_or_else(|| Arc::new(current_time_ms));
        Self {
            api_key,
            fetcher,
            injected_fetcher,
            now_provider,
            cached_leagues: Mutex::new(None),
            league_by_match: RwLock::new(HashMap::new()),
        }
    }

    async fn get_tracked_leagues(&self) -> Result<Vec<RiotLeague>, BoxError> {
        let mut guard = self.cached_leagues.lock().await;
        if let Some(ref leagues) = *guard {
            return Ok(leagues.clone());
        }
        let all_leagues = get_riot_leagues(&RiotLeaguesOptions {
            api_key: Some(self.api_key.clone()),
            fetcher: self.injected_fetcher.clone(),
            now_provider: Some(Arc::clone(&self.now_provider)),
        })
        .await?;
        let tracked: Vec<RiotLeague> = all_leagues
            .into_iter()
            .filter(|league| OFFICIAL_RIOT_LEAGUE_SLUGS.contains(&league.slug.as_str()))
            .collect();
        *guard = Some(tracked.clone());
        Ok(tracked)
    }

    async fn read_leagues(
        &self,
        leagues: &[RiotLeague],
        wanted: Option<&HashSet<String>>,
    ) -> Result<HashMap<String, CanonicalMatch>, BoxError> {
        let mut join_set = tokio::task::JoinSet::new();
        for (idx, league) in leagues.iter().cloned().enumerate() {
            let fetcher = Arc::clone(&self.fetcher);
            let api_key = self.api_key.clone();
            join_set.spawn(async move {
                let batch = fetch_league_schedule(&league, &fetcher, &api_key).await?;
                Ok::<_, BoxError>((idx, batch))
            });
        }

        let mut indexed: Vec<(usize, Vec<CanonicalMatch>)> = Vec::with_capacity(leagues.len());
        while let Some(res) = join_set.join_next().await {
            let pair = res.map_err(|e| Box::new(e) as BoxError)??;
            indexed.push(pair);
        }
        indexed.sort_by_key(|(idx, _)| *idx);

        let mut routing = self.league_by_match.write().await;
        if wanted.is_none() {
            routing.clear();
        }
        let mut found = HashMap::new();
        for (idx, batch) in indexed {
            let league = &leagues[idx];
            for m in batch {
                if let Some(wanted_set) = wanted {
                    if !wanted_set.contains(&m.dedup_key) {
                        continue;
                    }
                }
                routing.insert(m.dedup_key.clone(), league.clone());
                found.insert(m.dedup_key.clone(), m);
            }
        }
        Ok(found)
    }

    async fn fetch_team_roster(&self, canonical_team_id: &str, team_name: &str) -> TeamLineup {
        let slug = get_riot_team_slug(canonical_team_id);
        let url = format!(
            "{RIOT_ESPORTS_BASE_URL}/getTeams?hl=en-US&id={}",
            encode_uri_component(&slug)
        );
        let headers = vec![("x-api-key".to_owned(), self.api_key.clone())];

        let parsed = match (self.fetcher)(url, headers).await {
            Ok(raw) => match parse_riot_teams_response(&raw) {
                Ok(p) => p,
                Err(_) => {
                    return TeamLineup {
                        team_id: canonical_team_id.to_owned(),
                        team_name: team_name.to_owned(),
                        formation: None,
                        players: Vec::new(),
                    };
                }
            },
            Err(_) => {
                return TeamLineup {
                    team_id: canonical_team_id.to_owned(),
                    team_name: team_name.to_owned(),
                    formation: None,
                    players: Vec::new(),
                };
            }
        };

        let Some(team) = parsed.data.teams.first() else {
            return TeamLineup {
                team_id: canonical_team_id.to_owned(),
                team_name: team_name.to_owned(),
                formation: None,
                players: Vec::new(),
            };
        };

        TeamLineup {
            team_id: canonical_team_id.to_owned(),
            team_name: team_name.to_owned(),
            formation: None,
            players: select_primary_five_players(&team.players),
        }
    }
}

impl LeagueProvider for LolRiotProvider {
    fn name(&self) -> &str {
        "lol-riot"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Lol
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let leagues = self.get_tracked_leagues().await?;
            let all_matches = sorted_matches(self.read_leagues(&leagues, None).await?);
            let now_ms = (self.now_provider)();
            let lookback_ms = MS_PER_DAY;
            let horizon_ms = i64::from(days_ahead.max(1)) * MS_PER_DAY;

            Ok(all_matches
                .into_iter()
                .filter(|m| {
                    parse_date_ms(&m.scheduled_start_utc).is_some_and(|start_ms| {
                        start_ms >= now_ms - lookback_ms && start_ms <= now_ms + horizon_ms
                    })
                })
                .collect())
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

            let wanted: HashSet<String> = matches.iter().map(|m| m.dedup_key.clone()).collect();
            let leagues = self.get_tracked_leagues().await?;

            let (has_missing, target_ids): (bool, HashSet<String>) = {
                let routing = self.league_by_match.read().await;
                let mut missing = false;
                let mut ids = HashSet::new();
                for m in matches {
                    match routing.get(&m.dedup_key) {
                        Some(league) => {
                            ids.insert(league.id.clone());
                        }
                        None => missing = true,
                    }
                }
                (missing, ids)
            };

            let selected: Vec<RiotLeague> = if has_missing {
                leagues.clone()
            } else {
                leagues
                    .iter()
                    .filter(|l| target_ids.contains(&l.id))
                    .cloned()
                    .collect()
            };

            let mut found = self.read_leagues(&selected, Some(&wanted)).await?;
            if found.len() < wanted.len() && selected.len() < leagues.len() {
                let others: Vec<RiotLeague> = leagues
                    .iter()
                    .filter(|l| !target_ids.contains(&l.id))
                    .cloned()
                    .collect();
                let fallback = self.read_leagues(&others, Some(&wanted)).await?;
                found.extend(fallback);
            }
            Ok(sorted_matches(found))
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let (home, away) = tokio::join!(
                self.fetch_team_roster(&match_record.home_team_id, &match_record.home_name),
                self.fetch_team_roster(&match_record.away_team_id, &match_record.away_name),
            );

            let has_any_players = !home.players.is_empty() || !away.players.is_empty();
            Ok(CanonicalRoster {
                quality: if has_any_players {
                    RosterQuality::Expected
                } else {
                    RosterQuality::Unavailable
                },
                home,
                away,
                note: Some(if has_any_players {
                    "Expected active squad (match-day draft and subs lock at game start)."
                        .to_owned()
                } else {
                    "Registered squad unavailable from Riot API.".to_owned()
                }),
            })
        })
    }
}

pub async fn fetch_riot_league_matches(
    league_slug: &str,
    options: &LolRiotProviderOptions,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let api_key = options
        .api_key
        .clone()
        .unwrap_or_else(|| DEFAULT_LOL_ESPORTS_API_KEY.to_owned());
    let fetcher = options.fetcher.clone().unwrap_or_else(default_json_fetcher);
    let leagues = get_riot_leagues(&RiotLeaguesOptions {
        api_key: Some(api_key.clone()),
        fetcher: options.fetcher.clone(),
        now_provider: options.now_provider.clone(),
    })
    .await?;
    let target_slug = league_slug.trim().to_ascii_lowercase();
    let Some(league) = leagues
        .into_iter()
        .find(|entry| entry.slug.eq_ignore_ascii_case(&target_slug))
    else {
        return Ok(Vec::new());
    };

    let matches = fetch_league_schedule(&league, &fetcher, &api_key).await?;
    let deduped: HashMap<String, CanonicalMatch> = matches
        .into_iter()
        .map(|m| (m.dedup_key.clone(), m))
        .collect();
    Ok(sorted_matches(deduped))
}
