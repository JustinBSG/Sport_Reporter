//! VLR.gg HTML schedule/results/roster fallback provider matching
//! `src/providers/valorant/vlrProvider.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{current_time_ms, decode_xml_entities, format_iso_ms};
use tokio::sync::Mutex;

use crate::riot_provider::NowMsFn;
use crate::team_mapper::{
    build_valorant_dedup_key, canonicalize_valorant_team_id, get_vlr_team_id,
};

pub const VLR_BASE_URL: &str = "https://www.vlr.gg";
pub const VLR_USER_AGENT: &str =
    "SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)";

static HTML_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid regex"));
static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));
static ETA_DAYS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)\s*d").expect("valid regex"));
static ETA_HOURS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)\s*h").expect("valid regex"));
static ETA_MINS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)\s*m").expect("valid regex"));
static MATCH_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<a\s+href="/(\d+)/([^"?#]*)"\s+class="[^"]*\bmatch-item\b[^"]*"[^>]*>(.*?)</a>"#,
    )
    .expect("valid regex")
});
static TEAM_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="match-item-vs-team-name"[^>]*>(.*?)</div>"#)
        .expect("valid regex")
});
static TEAM_SCORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="match-item-vs-team-score[^"]*"[^>]*>(.*?)</div>"#)
        .expect("valid regex")
});
static ML_STATUS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="ml-status"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static ML_ETA_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="ml-eta"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static EVENT_SERIES_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="match-item-event-series[^"]*"[^>]*>(.*?)</div>"#)
        .expect("valid regex")
});
static ROSTER_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<div class="team-roster-item(?:\s+([^"]*))?"[^>]*>"#).expect("valid regex")
});
static ROSTER_ALIAS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div class="team-roster-item-name-alias"[^>]*>(.*?)</div>"#)
        .expect("valid regex")
});
static MOD_COACH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bmod-coach\b").expect("valid regex"));
static COACH_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)title="Coach"|head coach|assistant coach"#).expect("valid regex")
});

fn strip_tags(html: &str) -> String {
    let without_tags = if html.contains('<') {
        HTML_TAG_RE.replace_all(html, " ")
    } else {
        std::borrow::Cow::Borrowed(html)
    };
    let collapsed = WHITESPACE_RE.replace_all(&without_tags, " ");
    decode_xml_entities(collapsed.trim())
}

fn parse_eta_to_iso(eta_text: &str, now_ms: i64) -> String {
    let lower = eta_text.to_ascii_lowercase();
    if lower.contains("live") {
        return format_iso_ms(now_ms);
    }
    let days = ETA_DAYS_RE
        .captures(&lower)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .unwrap_or(0);
    let hours = ETA_HOURS_RE
        .captures(&lower)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .unwrap_or(0);
    let mins = ETA_MINS_RE
        .captures(&lower)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .unwrap_or(0);
    let offset_ms = days * 86_400_000 + hours * 3_600_000 + mins * 60_000;
    if offset_ms > 0 {
        format_iso_ms(now_ms + offset_ms)
    } else {
        format_iso_ms(now_ms)
    }
}

pub fn parse_vlr_match_list_html(
    html: &str,
    is_results_page: bool,
    now_ms: i64,
) -> Vec<CanonicalMatch> {
    let mut matches = Vec::new();
    for caps in MATCH_ITEM_RE.captures_iter(html) {
        let Some(vlr_id) = caps.get(1).map(|m| m.as_str()) else {
            continue;
        };
        let body = caps.get(3).map_or("", |m| m.as_str());

        let team_names: Vec<String> = TEAM_NAME_RE
            .captures_iter(body)
            .filter_map(|c| c.get(1).map(|m| strip_tags(m.as_str())))
            .filter(|s| !s.is_empty())
            .collect();
        let (Some(home_name), Some(away_name)) = (team_names.first(), team_names.get(1)) else {
            continue;
        };
        if home_name.eq_ignore_ascii_case("TBD") || away_name.eq_ignore_ascii_case("TBD") {
            continue;
        }

        let raw_scores: Vec<String> = TEAM_SCORE_RE
            .captures_iter(body)
            .filter_map(|c| c.get(1).map(|m| strip_tags(m.as_str())))
            .collect();
        let status_text = ML_STATUS_RE
            .captures(body)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .unwrap_or_default();
        let eta_text = ML_ETA_RE
            .captures(body)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .unwrap_or_default();
        let event_name = EVENT_SERIES_RE
            .captures(body)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Valorant Esports".to_owned());

        let status_lower = status_text.to_ascii_lowercase();
        let status = if is_results_page || status_lower == "completed" || status_lower == "final" {
            MatchStatus::Final
        } else if status_lower == "live" {
            MatchStatus::InProgress
        } else {
            MatchStatus::Scheduled
        };

        let home_score = raw_scores
            .first()
            .and_then(|s| s.trim().parse::<i64>().ok());
        let away_score = raw_scores.get(1).and_then(|s| s.trim().parse::<i64>().ok());

        let home_team_id = canonicalize_valorant_team_id(home_name);
        let away_team_id = canonicalize_valorant_team_id(away_name);
        let scheduled_start_utc = if status == MatchStatus::Final {
            format_iso_ms(now_ms - 2 * 60 * 60 * 1000)
        } else {
            let source_text = if eta_text.is_empty() {
                status_text.as_str()
            } else {
                eta_text.as_str()
            };
            parse_eta_to_iso(source_text, now_ms)
        };

        let result = match (status, home_score, away_score) {
            (MatchStatus::Final, Some(hs), Some(aws)) => {
                let winner_team_id = if hs > aws {
                    Some(home_team_id.clone())
                } else if aws > hs {
                    Some(away_team_id.clone())
                } else {
                    None
                };
                let winner_name = if winner_team_id.as_deref() == Some(home_team_id.as_str()) {
                    Some(home_name.clone())
                } else if winner_team_id.as_deref() == Some(away_team_id.as_str()) {
                    Some(away_name.clone())
                } else {
                    None
                };
                let is_draw = winner_team_id.is_none();
                Some(CanonicalResult {
                    home_score: hs,
                    away_score: aws,
                    winner_team_id,
                    winner_name,
                    is_draw,
                })
            }
            _ => None,
        };

        matches.push(CanonicalMatch {
            league_code: LeagueCode::Valorant,
            source: "valorant-vlr".to_owned(),
            competition_slug: None,
            external_match_id: format!("vlr:{vlr_id}"),
            dedup_key: build_valorant_dedup_key(&home_team_id, &away_team_id, &scheduled_start_utc),
            tournament_name: event_name,
            home_team_id,
            away_team_id,
            home_name: home_name.clone(),
            away_name: away_name.clone(),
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

pub fn parse_vlr_team_roster_html(html: &str) -> Vec<LineupPlayer> {
    let items: Vec<(usize, String)> = ROSTER_ITEM_RE
        .captures_iter(html)
        .filter_map(|caps| {
            let start = caps.get(0)?.start();
            let classes = caps.get(1).map_or("", |m| m.as_str()).to_owned();
            Some((start, classes))
        })
        .collect();

    let mut players = Vec::new();
    for (i, (start, classes)) in items.iter().enumerate() {
        let next_start = items.get(i + 1).map_or(html.len(), |(s, _)| *s);
        let chunk = &html[*start..next_start];
        let name = ROSTER_ALIAS_RE
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| strip_tags(m.as_str()))
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let is_coach = MOD_COACH_RE.is_match(classes) || COACH_TEXT_RE.is_match(chunk);
        if is_coach {
            continue;
        }
        players.push(LineupPlayer {
            name,
            position: None,
        });
        if players.len() >= 6 {
            break;
        }
    }
    players
}

#[derive(Clone)]
pub struct VlrProviderOptions {
    pub client: Option<Arc<dyn HttpClient>>,
    pub min_interval_ms: u64,
    pub now_ms: NowMsFn,
}

impl Default for VlrProviderOptions {
    fn default() -> Self {
        Self {
            client: None,
            min_interval_ms: 1500,
            now_ms: Arc::new(current_time_ms),
        }
    }
}

pub struct VlrProvider {
    client: Option<Arc<dyn HttpClient>>,
    min_interval_ms: u64,
    now_ms: NowMsFn,
    last_request_ms: Mutex<i64>,
}

impl VlrProvider {
    pub fn new(options: VlrProviderOptions) -> Self {
        Self {
            client: options.client,
            min_interval_ms: options.min_interval_ms,
            now_ms: options.now_ms,
            last_request_ms: Mutex::new(0),
        }
    }

    async fn fetch_paced(&self, url: &str) -> Result<String, BoxError> {
        let mut last = self.last_request_ms.lock().await;
        let now = current_time_ms();
        let elapsed = now.saturating_sub(*last);
        let min_i64 = self.min_interval_ms as i64;
        if *last > 0 && elapsed < min_i64 {
            tokio::time::sleep(Duration::from_millis((min_i64 - elapsed) as u64)).await;
        }
        *last = current_time_ms();
        let opts = FetchOptions::default().with_header("User-Agent", VLR_USER_AGENT);
        let text = match self.client.as_deref() {
            Some(fetcher) => fetcher.fetch_text(url, opts).await?,
            None => default_http_client().fetch_text(url, opts).await?,
        };
        Ok(text)
    }

    async fn fetch_team_lineup(
        &self,
        team_id: &str,
        team_name: &str,
    ) -> Result<TeamLineup, BoxError> {
        let Some(vlr_id) = get_vlr_team_id(team_id).or_else(|| get_vlr_team_id(team_name)) else {
            return Ok(TeamLineup {
                team_id: team_id.to_owned(),
                team_name: team_name.to_owned(),
                formation: None,
                players: Vec::new(),
            });
        };
        let html = self
            .fetch_paced(&format!("{VLR_BASE_URL}/team/{vlr_id}"))
            .await?;
        Ok(TeamLineup {
            team_id: team_id.to_owned(),
            team_name: team_name.to_owned(),
            formation: None,
            players: parse_vlr_team_roster_html(&html),
        })
    }

    async fn fetch_combined(&self) -> Result<Vec<CanonicalMatch>, BoxError> {
        let now_ms = (self.now_ms)();
        let upcoming_html = self.fetch_paced(&format!("{VLR_BASE_URL}/matches")).await?;
        let results_html = self
            .fetch_paced(&format!("{VLR_BASE_URL}/matches/results"))
            .await?;
        let mut combined = parse_vlr_match_list_html(&upcoming_html, false, now_ms);
        combined.extend(parse_vlr_match_list_html(&results_html, true, now_ms));
        Ok(combined)
    }
}

impl LeagueProvider for VlrProvider {
    fn name(&self) -> &str {
        "valorant-vlr"
    }

    fn league_code(&self) -> LeagueCode {
        LeagueCode::Valorant
    }

    fn expected_rosters_only(&self) -> bool {
        true
    }

    fn fetch_schedule(
        &self,
        _days_ahead: u32,
    ) -> BoxFuture<'_, Result<Vec<CanonicalMatch>, BoxError>> {
        Box::pin(async move {
            let combined = self.fetch_combined().await?;
            let mut dedup: HashMap<String, CanonicalMatch> = HashMap::new();
            let mut order = Vec::new();
            for m in combined {
                if !dedup.contains_key(&m.dedup_key) {
                    order.push(m.dedup_key.clone());
                    dedup.insert(m.dedup_key.clone(), m);
                }
            }
            Ok(order
                .into_iter()
                .filter_map(|key| dedup.remove(&key))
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
            let wanted: HashSet<&str> = matches.iter().map(|m| m.dedup_key.as_str()).collect();
            let all = self.fetch_combined().await?;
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
            let home = self
                .fetch_team_lineup(&match_record.home_team_id, &match_record.home_name)
                .await?;
            let away = self
                .fetch_team_lineup(&match_record.away_team_id, &match_record.away_name)
                .await?;
            let has_any = !home.players.is_empty() || !away.players.is_empty();
            Ok(CanonicalRoster {
                quality: if has_any {
                    RosterQuality::Expected
                } else {
                    RosterQuality::Unavailable
                },
                home,
                away,
                note: Some(if has_any {
                    "Expected active roster from VLR.gg team page.".to_owned()
                } else {
                    "Roster unavailable on VLR.gg.".to_owned()
                }),
            })
        })
    }
}
