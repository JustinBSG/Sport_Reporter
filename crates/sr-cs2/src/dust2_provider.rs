//! Dust2.us CS2 schedule, active-match, and lineup provider
//! matching `src/providers/cs2/dust2Provider.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use regex::Regex;
use tokio::sync::Mutex;

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{current_time_ms, decode_html_entities, format_iso_ms, parse_date_ms};

use crate::series_summary::{
    parse_dust2_match_html, safe_slice, Cs2MatchOverrides, DUST2_USER_AGENT,
};
use crate::team_mapper::{build_cs2_dedup_key, canonicalize_cs2_team_id, classify_cs2_circuit};

const DUST2_BASE: &str = "https://www.dust2.us";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

static LIST_HREF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"href="/matches/(\d+)/"#).expect("regex"));
static LIST_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-item-entry-time="(\d{10,13})""#).expect("regex"));
static LIST_TEAM_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-team-name[^"]*">([^<]+)<"#).expect("regex"));
static LIST_EVENT_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-event-name[^"]*">([^<]+)<"#).expect("regex"));
static LIST_EVENT_ALT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="match-event".*?<img[^>]+alt="([^"]+)""#).expect("regex")
});
static LIST_SCORE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-team match-result[^"]*">(\d+)<"#).expect("regex"));
static LIST_LIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\blive\b").expect("regex"));
static LIST_LIVE_CLASS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="match-live"#).expect("regex"));
static LINEUP_TEAM_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="lineup-team-name[^"]*">([^<]+)<"#).expect("regex"));
static LINEUP_PLAYER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="lineup-player-nickname[^"]*">(.*?)</div>"#).expect("regex")
});
static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("regex"));

pub type RosterFallbackFn =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<Vec<String>, BoxError>> + Send + Sync>;
pub type NowProviderFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dust2ListMode {
    Upcoming,
    Results,
}

#[derive(Default)]
pub struct Dust2ProviderOptions {
    pub client: Option<Arc<dyn HttpClient>>,
    pub now_provider: Option<NowProviderFn>,
    pub min_interval_ms: u64,
    pub roster_fallback: Option<RosterFallbackFn>,
}

fn is_tbd_team(name: &str) -> bool {
    let norm = name.trim().to_ascii_uppercase();
    norm.is_empty()
        || norm == "TBD"
        || norm == "TBA"
        || norm.starts_with("WINNER OF")
        || norm.starts_with("LOSER OF")
}

fn is_numeric_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

pub fn parse_dust2_match_list_html(html: &str, mode: Dust2ListMode) -> Vec<CanonicalMatch> {
    let mut matches = Vec::new();
    let mut seen_ids = HashSet::new();

    for chunk in html.split(r#"<div class="match text-ellipsis"#).skip(1) {
        let search_from = chunk.find("match-event").unwrap_or(0);
        let card = match chunk[search_from..].find("</div> </div>") {
            Some(rel_end) => {
                let end_idx = search_from + rel_end;
                safe_slice(chunk, 0, end_idx.saturating_add(12))
            }
            None => safe_slice(chunk, 0, 3200),
        };
        let card_classes = match card.find('>') {
            Some(idx) => &card[..idx],
            None => "",
        };

        let Some(numeric_id) = LIST_HREF_RE
            .captures(card)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        else {
            continue;
        };
        if !seen_ids.insert(numeric_id.to_owned()) {
            continue;
        }

        let scheduled_start_utc = match LIST_TIME_RE.captures(card).and_then(|c| c.get(1)) {
            Some(ts_m) => {
                let digits = ts_m.as_str();
                let Ok(raw_ts) = digits.parse::<i64>() else {
                    continue;
                };
                let ms = if digits.len() <= 10 {
                    raw_ts.saturating_mul(1000)
                } else {
                    raw_ts
                };
                if ms <= 0 {
                    continue;
                }
                format_iso_ms(ms)
            }
            None => continue,
        };

        let team_names: Vec<String> = LIST_TEAM_NAME_RE
            .captures_iter(card)
            .filter_map(|c| c.get(1).map(|m| decode_html_entities(m.as_str())))
            .collect();
        let home_name = team_names.first().cloned().unwrap_or_default();
        let away_name = team_names.get(1).cloned().unwrap_or_default();
        if is_tbd_team(&home_name) || is_tbd_team(&away_name) {
            continue;
        }

        let tournament_name = LIST_EVENT_NAME_RE
            .captures(card)
            .or_else(|| LIST_EVENT_ALT_RE.captures(card))
            .and_then(|c| c.get(1))
            .map(|m| decode_html_entities(m.as_str()))
            .unwrap_or_else(|| "CS2 Esports".to_owned());

        let result_scores: Vec<i64> = LIST_SCORE_RE
            .captures_iter(card)
            .filter_map(|c| c.get(1).and_then(|m| m.as_str().parse::<i64>().ok()))
            .collect();
        let has_scores = result_scores.len() >= 2;
        let home_score = if has_scores { result_scores[0] } else { 0 };
        let away_score = if has_scores { result_scores[1] } else { 0 };

        let is_live = mode == Dust2ListMode::Upcoming
            && (LIST_LIVE_RE.is_match(card_classes) || LIST_LIVE_CLASS_RE.is_match(card));
        let status = if mode == Dust2ListMode::Results || has_scores {
            MatchStatus::Final
        } else if is_live {
            MatchStatus::InProgress
        } else {
            MatchStatus::Scheduled
        };

        let home_team_id = canonicalize_cs2_team_id(&home_name);
        let away_team_id = canonicalize_cs2_team_id(&away_name);
        let dedup_key = build_cs2_dedup_key(&home_team_id, &away_team_id, &scheduled_start_utc);

        let team1_won = card_classes.contains("team-1-won");
        let team2_won = card_classes.contains("team-2-won");

        let result = if status == MatchStatus::Final && has_scores {
            let winner_team_id = if team1_won || home_score > away_score {
                Some(home_team_id.clone())
            } else if team2_won || away_score > home_score {
                Some(away_team_id.clone())
            } else {
                None
            };
            let winner_name = match winner_team_id.as_deref() {
                Some(id) if id == home_team_id => Some(home_name.clone()),
                Some(id) if id == away_team_id => Some(away_name.clone()),
                _ => None,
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

        matches.push(CanonicalMatch {
            league_code: LeagueCode::Cs2,
            source: "cs2-dust2".to_owned(),
            competition_slug: Some(classify_cs2_circuit(&tournament_name).as_str().to_owned()),
            external_match_id: format!("dust2:{numeric_id}"),
            dedup_key,
            tournament_name,
            home_team_id,
            away_team_id,
            home_name,
            away_name,
            scheduled_start_utc,
            status,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result,
        });
    }

    matches
}

pub fn parse_dust2_lineup_html(
    html: &str,
    home_team_id: &str,
    home_name: &str,
    away_team_id: &str,
    away_name: &str,
) -> CanonicalRoster {
    let section = match html.find("lineup-lineups-container") {
        Some(start) => safe_slice(html, start, start.saturating_add(18_000)),
        None => "",
    };

    let parsed: Vec<Vec<LineupPlayer>> = section
        .split(r#"class="standard-box lineup-container"#)
        .skip(1)
        .take(2)
        .map(|block| {
            let _team_name = LINEUP_TEAM_NAME_RE
                .captures(block)
                .and_then(|c| c.get(1))
                .map(|m| decode_html_entities(m.as_str()));
            let mut players = Vec::new();
            for caps in LINEUP_PLAYER_RE.captures_iter(block) {
                let raw = caps.get(1).map_or("", |m| m.as_str());
                let stripped = HTML_TAG_RE.replace_all(raw, "");
                let name = decode_html_entities(&stripped);
                if name.is_empty() {
                    continue;
                }
                players.push(LineupPlayer {
                    name,
                    position: None,
                });
                if players.len() >= 5 {
                    break;
                }
            }
            players
        })
        .collect();

    let home_players = parsed.first().cloned().unwrap_or_default();
    let away_players = parsed.get(1).cloned().unwrap_or_default();

    if home_players.is_empty() && away_players.is_empty() {
        return CanonicalRoster {
            quality: RosterQuality::Unavailable,
            home: TeamLineup {
                team_id: home_team_id.to_owned(),
                team_name: home_name.to_owned(),
                formation: None,
                players: Vec::new(),
            },
            away: TeamLineup {
                team_id: away_team_id.to_owned(),
                team_name: away_name.to_owned(),
                formation: None,
                players: Vec::new(),
            },
            note: Some("No published lineup found on Dust2.us match page.".to_owned()),
        };
    }

    let confirmed = home_players.len() >= 5 && away_players.len() >= 5;
    CanonicalRoster {
        quality: if confirmed {
            RosterQuality::Confirmed
        } else {
            RosterQuality::Expected
        },
        home: TeamLineup {
            team_id: home_team_id.to_owned(),
            team_name: home_name.to_owned(),
            formation: None,
            players: home_players,
        },
        away: TeamLineup {
            team_id: away_team_id.to_owned(),
            team_name: away_name.to_owned(),
            formation: None,
            players: away_players,
        },
        note: Some(
            if confirmed {
                "Confirmed match lineup from Dust2.us (HLTV)."
            } else {
                "Expected lineup from Dust2.us (HLTV)."
            }
            .to_owned(),
        ),
    }
}

pub struct Dust2Provider {
    client: Option<Arc<dyn HttpClient>>,
    now_provider: NowProviderFn,
    min_interval_ms: u64,
    last_fetch_ms: Mutex<i64>,
    roster_fallback: Option<RosterFallbackFn>,
}

impl Dust2Provider {
    pub fn new(options: Dust2ProviderOptions) -> Self {
        Self {
            client: options.client,
            now_provider: options.now_provider.unwrap_or_else(|| Arc::new(Utc::now)),
            min_interval_ms: options.min_interval_ms,
            last_fetch_ms: Mutex::new(0),
            roster_fallback: options.roster_fallback,
        }
    }

    async fn polite_fetch(&self, url: &str) -> Result<String, BoxError> {
        if self.min_interval_ms > 0 {
            let mut last = self.last_fetch_ms.lock().await;
            let now = current_time_ms();
            let wait_ms = (self.min_interval_ms as i64) - now.saturating_sub(*last);
            if wait_ms > 0 {
                tokio::time::sleep(Duration::from_millis(wait_ms as u64)).await;
            }
            *last = current_time_ms();
        }
        let client: &dyn HttpClient = match &self.client {
            Some(c) => c.as_ref(),
            None => default_http_client(),
        };
        Ok(client
            .fetch_text(
                url,
                FetchOptions::default()
                    .with_header("User-Agent", DUST2_USER_AGENT)
                    .with_header("Accept", "text/html,application/xhtml+xml"),
            )
            .await?)
    }
}

impl Default for Dust2Provider {
    fn default() -> Self {
        Self::new(Dust2ProviderOptions::default())
    }
}

impl LeagueProvider for Dust2Provider {
    fn name(&self) -> &str {
        "cs2-dust2"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Cs2
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let upcoming_url = format!("{DUST2_BASE}/matches?filter=all");
            let results_url = format!("{DUST2_BASE}/results?filter=all");
            let (upcoming_res, results_res) = tokio::join!(
                self.polite_fetch(&upcoming_url),
                self.polite_fetch(&results_url)
            );
            let upcoming_html = upcoming_res?;
            let results_html = results_res?;

            let upcoming = parse_dust2_match_list_html(&upcoming_html, Dust2ListMode::Upcoming);
            let results = parse_dust2_match_list_html(&results_html, Dust2ListMode::Results);

            let now_ms = (self.now_provider)().timestamp_millis();
            let min_ms = now_ms - DAY_MS;
            let max_ms = now_ms + i64::from(days_ahead.max(1)) * DAY_MS;

            let mut by_dedup = HashMap::new();
            for m in results.into_iter().chain(upcoming) {
                if let Some(ms) = parse_date_ms(&m.scheduled_start_utc) {
                    if ms >= min_ms && ms <= max_ms {
                        by_dedup.insert(m.dedup_key.clone(), m);
                    }
                }
            }
            let mut out: Vec<CanonicalMatch> = by_dedup.into_values().collect();
            out.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
            Ok(out)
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
            let upcoming_url = format!("{DUST2_BASE}/matches?filter=all");
            let results_url = format!("{DUST2_BASE}/results?filter=all");
            let (upcoming_res, results_res) = tokio::join!(
                self.polite_fetch(&upcoming_url),
                self.polite_fetch(&results_url)
            );
            let upcoming_html = upcoming_res?;
            let results_html = results_res?;

            let mut by_dedup = HashMap::new();
            for m in parse_dust2_match_list_html(&upcoming_html, Dust2ListMode::Upcoming)
                .into_iter()
                .chain(parse_dust2_match_list_html(
                    &results_html,
                    Dust2ListMode::Results,
                ))
            {
                by_dedup.insert(m.dedup_key.clone(), m);
            }

            let mut resolved = Vec::new();
            for tracked in matches {
                if let Some(listed) = by_dedup.get(&tracked.dedup_key) {
                    resolved.push(listed.clone());
                    continue;
                }
                let numeric_id = tracked
                    .external_match_id
                    .strip_prefix("dust2:")
                    .unwrap_or(&tracked.external_match_id);
                if is_numeric_id(numeric_id) {
                    let page_url = format!("{DUST2_BASE}/matches/{numeric_id}/match");
                    if let Ok(page_html) = self.polite_fetch(&page_url).await {
                        let summary = parse_dust2_match_html(
                            &page_html,
                            &tracked.external_match_id,
                            &Cs2MatchOverrides {
                                team_a_id: Some(tracked.home_team_id.clone()),
                                team_b_id: Some(tracked.away_team_id.clone()),
                                team_a_name: Some(tracked.home_name.clone()),
                                team_b_name: Some(tracked.away_name.clone()),
                                tournament_name: Some(tracked.tournament_name.clone()),
                                scheduled_start_utc: Some(tracked.scheduled_start_utc.clone()),
                            },
                        );
                        let status = if summary.completed {
                            MatchStatus::Final
                        } else if !summary.maps.is_empty() {
                            MatchStatus::InProgress
                        } else {
                            MatchStatus::Scheduled
                        };
                        let result = (status == MatchStatus::Final).then(|| {
                            let winner_team_id = if summary.team_a.winner {
                                Some(tracked.home_team_id.clone())
                            } else if summary.team_b.winner {
                                Some(tracked.away_team_id.clone())
                            } else {
                                None
                            };
                            let winner_name = if summary.team_a.winner {
                                Some(tracked.home_name.clone())
                            } else if summary.team_b.winner {
                                Some(tracked.away_name.clone())
                            } else {
                                None
                            };
                            CanonicalResult {
                                home_score: i64::from(summary.team_a.map_wins),
                                away_score: i64::from(summary.team_b.map_wins),
                                winner_team_id,
                                winner_name,
                                is_draw: !summary.team_a.winner && !summary.team_b.winner,
                            }
                        });
                        resolved.push(CanonicalMatch {
                            league_code: LeagueCode::Cs2,
                            source: "cs2-dust2".to_owned(),
                            competition_slug: Some(
                                classify_cs2_circuit(&summary.tournament_name)
                                    .as_str()
                                    .to_owned(),
                            ),
                            external_match_id: tracked.external_match_id.clone(),
                            dedup_key: tracked.dedup_key.clone(),
                            tournament_name: summary.tournament_name,
                            home_team_id: tracked.home_team_id.clone(),
                            away_team_id: tracked.away_team_id.clone(),
                            home_name: tracked.home_name.clone(),
                            away_name: tracked.away_name.clone(),
                            scheduled_start_utc: summary.scheduled_start_utc,
                            status,
                            period: None,
                            display_clock: None,
                            status_detail_name: None,
                            result,
                        });
                    }
                }
            }
            Ok(resolved)
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let numeric_id = match_record
                .external_match_id
                .strip_prefix("dust2:")
                .unwrap_or(&match_record.external_match_id);
            if is_numeric_id(numeric_id) {
                let page_url = format!("{DUST2_BASE}/matches/{numeric_id}/match");
                if let Ok(html) = self.polite_fetch(&page_url).await {
                    let roster = parse_dust2_lineup_html(
                        &html,
                        &match_record.home_team_id,
                        &match_record.home_name,
                        &match_record.away_team_id,
                        &match_record.away_name,
                    );
                    if roster.quality != RosterQuality::Unavailable {
                        return Ok(roster);
                    }
                }
            }

            if let Some(ref fallback) = self.roster_fallback {
                let (home_res, away_res) = tokio::join!(
                    fallback(match_record.home_name.clone()),
                    fallback(match_record.away_name.clone())
                );
                let home_names = home_res.unwrap_or_default();
                let away_names = away_res.unwrap_or_default();
                if !home_names.is_empty() || !away_names.is_empty() {
                    return Ok(CanonicalRoster {
                        quality: RosterQuality::Expected,
                        home: TeamLineup {
                            team_id: match_record.home_team_id.clone(),
                            team_name: match_record.home_name.clone(),
                            formation: None,
                            players: home_names
                                .into_iter()
                                .take(5)
                                .map(|name| LineupPlayer {
                                    name,
                                    position: None,
                                })
                                .collect(),
                        },
                        away: TeamLineup {
                            team_id: match_record.away_team_id.clone(),
                            team_name: match_record.away_name.clone(),
                            formation: None,
                            players: away_names
                                .into_iter()
                                .take(5)
                                .map(|name| LineupPlayer {
                                    name,
                                    position: None,
                                })
                                .collect(),
                        },
                        note: Some(
                            "Expected active 5-player roster from Valve Regional Standings (VRS)."
                                .to_owned(),
                        ),
                    });
                }
            }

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
                note: Some("Pre-game roster unavailable from Dust2.us.".to_owned()),
            })
        })
    }
}
