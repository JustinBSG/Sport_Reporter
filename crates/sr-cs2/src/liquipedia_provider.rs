//! Liquipedia CS2 matches ticker parser and rate-limited provider
//! matching `src/providers/cs2/liquipediaProvider.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use regex::Regex;
use tokio::sync::Mutex;

use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::xml::{current_time_ms, format_iso_ms, parse_date_ms};

use crate::team_mapper::{build_cs2_dedup_key, canonicalize_cs2_team_id, classify_cs2_circuit};

const LIQUIPEDIA_MATCHES_URL: &str =
    "https://liquipedia.net/counterstrike/api.php?action=parse&page=Liquipedia:Matches&prop=text&format=json";
const LIQUIPEDIA_USER_AGENT: &str =
    "SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

static LP_TS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-match-timestamp="(\d{9,13})""#).expect("regex"));
static LP_HEADER_INFO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"match-ticker-card(?:__|&#95;&#95;)header-info">([^<]+)<"#).expect("regex")
});
static LP_OPPONENT_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<div class="match-ticker-card(?:__|&#95;&#95;)opponent(?:["\s])"#).expect("regex")
});
static LP_WINNER_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^[^">]*\bwinner\b"#).expect("regex"));
static LP_TEAM_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="team-name">([^<]+)<"#).expect("regex"));
static LP_TEAM_BRACKET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="team-bracketname">([^<]+)<"#).expect("regex"));
static LP_TEAM_SHORT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"class="team-shortname">([^<]+)<"#).expect("regex"));
static LP_OPP_SCORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"match-ticker-card(?:__|&#95;&#95;)opponent-score">(\d+)<"#).expect("regex")
});
static LP_TOURNEY_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"class="match-ticker-card-tournament-name"[^>]*>([^<]+)<"#).expect("regex")
});
static LP_TOURNEY_ICON_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)league-icon-small-image">.*?title="([^"]+)""#).expect("regex")
});
static LP_FINISHED_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-finished="finished""#).expect("regex"));
static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex"));

pub type NowProviderFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

pub struct LiquipediaCs2ProviderOptions {
    pub client: Option<Arc<dyn HttpClient>>,
    pub now_provider: Option<NowProviderFn>,
    pub min_interval_ms: u64,
}

impl Default for LiquipediaCs2ProviderOptions {
    fn default() -> Self {
        Self {
            client: None,
            now_provider: None,
            min_interval_ms: 2000,
        }
    }
}

fn decode_lp_html(raw: &str) -> String {
    let replaced = raw
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&#95;", "_")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    WHITESPACE_RE.replace_all(&replaced, " ").trim().to_owned()
}

fn is_tbd_team(name: &str) -> bool {
    let norm = name.trim().to_ascii_uppercase();
    norm.is_empty()
        || norm == "TBD"
        || norm == "TBA"
        || norm.starts_with("WINNER OF")
        || norm.starts_with("LOSER OF")
}

fn parse_section_cards(section_html: &str, is_recent: bool) -> Vec<CanonicalMatch> {
    let mut results = Vec::new();

    for card in section_html
        .split(r#"<div class="match-ticker-card""#)
        .skip(1)
    {
        let Some(ts_digits) = LP_TS_RE
            .captures(card)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        else {
            continue;
        };
        let Ok(raw_ts) = ts_digits.parse::<i64>() else {
            continue;
        };
        let ms = if ts_digits.len() <= 10 {
            raw_ts.saturating_mul(1000)
        } else {
            raw_ts
        };
        if ms <= 0 {
            continue;
        }
        let scheduled_start_utc = format_iso_ms(ms);

        let header_info = LP_HEADER_INFO_RE
            .captures(card)
            .and_then(|c| c.get(1))
            .map(|m| decode_lp_html(m.as_str()))
            .unwrap_or_default();

        let opp_blocks: Vec<&str> = LP_OPPONENT_SPLIT_RE.split(card).skip(1).take(2).collect();
        if opp_blocks.len() < 2 {
            continue;
        }

        struct Opp {
            name: String,
            score: Option<i64>,
            winner: bool,
        }
        let opponents: Vec<Opp> = opp_blocks
            .into_iter()
            .map(|block| {
                let winner = LP_WINNER_PREFIX_RE.is_match(block);
                let name = LP_TEAM_NAME_RE
                    .captures(block)
                    .or_else(|| LP_TEAM_BRACKET_RE.captures(block))
                    .or_else(|| LP_TEAM_SHORT_RE.captures(block))
                    .and_then(|c| c.get(1))
                    .map(|m| decode_lp_html(m.as_str()))
                    .unwrap_or_default();
                let score = LP_OPP_SCORE_RE
                    .captures(block)
                    .and_then(|c| c.get(1))
                    .and_then(|m| m.as_str().parse::<i64>().ok());
                Opp {
                    name,
                    score,
                    winner,
                }
            })
            .collect();

        let home = &opponents[0];
        let away = &opponents[1];
        if is_tbd_team(&home.name) || is_tbd_team(&away.name) {
            continue;
        }

        let raw_tourney = LP_TOURNEY_NAME_RE
            .captures(card)
            .or_else(|| LP_TOURNEY_ICON_RE.captures(card))
            .and_then(|c| c.get(1))
            .map(|m| {
                let decoded = decode_lp_html(m.as_str());
                let no_hash = decoded.split('#').next().unwrap_or("");
                no_hash.replace('/', " ").trim().to_owned()
            })
            .unwrap_or_else(|| "CS2 Esports".to_owned());

        let tournament_name = if header_info.is_empty() {
            raw_tourney
        } else {
            format!("{raw_tourney} ({header_info})")
        };

        let home_team_id = canonicalize_cs2_team_id(&home.name);
        let away_team_id = canonicalize_cs2_team_id(&away.name);
        let dedup_key = build_cs2_dedup_key(&home_team_id, &away_team_id, &scheduled_start_utc);

        let has_scores = home.score.is_some() && away.score.is_some();
        let is_finished = is_recent || LP_FINISHED_RE.is_match(card) || home.winner || away.winner;
        let status = if is_finished {
            MatchStatus::Final
        } else if has_scores && (home.score.unwrap_or(0) > 0 || away.score.unwrap_or(0) > 0) {
            MatchStatus::InProgress
        } else {
            MatchStatus::Scheduled
        };

        let result = if status == MatchStatus::Final && has_scores {
            let hs = home.score.unwrap_or(0);
            let as_ = away.score.unwrap_or(0);
            let winner_team_id = if home.winner || hs > as_ {
                Some(home_team_id.clone())
            } else if away.winner || as_ > hs {
                Some(away_team_id.clone())
            } else {
                None
            };
            let winner_name = match winner_team_id.as_deref() {
                Some(id) if id == home_team_id => Some(home.name.clone()),
                Some(id) if id == away_team_id => Some(away.name.clone()),
                _ => None,
            };
            let is_draw = winner_team_id.is_none();
            Some(CanonicalResult {
                home_score: hs,
                away_score: as_,
                winner_team_id,
                winner_name,
                is_draw,
            })
        } else {
            None
        };

        results.push(CanonicalMatch {
            league_code: LeagueCode::Cs2,
            source: "cs2-liquipedia".to_owned(),
            competition_slug: Some(classify_cs2_circuit(&tournament_name).as_str().to_owned()),
            external_match_id: format!("lp:{dedup_key}"),
            dedup_key,
            tournament_name,
            home_team_id,
            away_team_id,
            home_name: home.name.clone(),
            away_name: away.name.clone(),
            scheduled_start_utc,
            status,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result,
        });
    }

    results
}

pub fn parse_liquipedia_matches_html(html: &str) -> Vec<CanonicalMatch> {
    let (upcoming_chunk, recent_chunk) = match html.find(r#"data-match-ticker-type="recent""#) {
        Some(idx) => (&html[..idx], &html[idx..]),
        None => (html, ""),
    };

    let mut by_dedup: HashMap<String, CanonicalMatch> = HashMap::new();
    for m in parse_section_cards(recent_chunk, true)
        .into_iter()
        .chain(parse_section_cards(upcoming_chunk, false))
    {
        let replace = match by_dedup.get(&m.dedup_key) {
            None => true,
            Some(_) => m.status == MatchStatus::Final,
        };
        if replace {
            by_dedup.insert(m.dedup_key.clone(), m);
        }
    }

    let mut out: Vec<CanonicalMatch> = by_dedup.into_values().collect();
    out.sort_by_key(|m| parse_date_ms(&m.scheduled_start_utc).unwrap_or(0));
    out
}

pub struct LiquipediaCs2Provider {
    client: Option<Arc<dyn HttpClient>>,
    now_provider: NowProviderFn,
    min_interval_ms: u64,
    // Serializes requests and tracks last request epoch ms.
    last_request_ms: Mutex<i64>,
}

impl LiquipediaCs2Provider {
    pub fn new(options: LiquipediaCs2ProviderOptions) -> Self {
        Self {
            client: options.client,
            now_provider: options.now_provider.unwrap_or_else(|| Arc::new(Utc::now)),
            min_interval_ms: options.min_interval_ms,
            last_request_ms: Mutex::new(0),
        }
    }

    async fn fetch_matches_page(&self) -> Result<Vec<CanonicalMatch>, BoxError> {
        let mut last = self.last_request_ms.lock().await;
        if self.min_interval_ms > 0 {
            let now = current_time_ms();
            let wait_ms = (self.min_interval_ms as i64) - now.saturating_sub(*last);
            if wait_ms > 0 {
                tokio::time::sleep(Duration::from_millis(wait_ms as u64)).await;
            }
        }
        *last = current_time_ms();

        let client: &dyn HttpClient = match &self.client {
            Some(c) => c.as_ref(),
            None => default_http_client(),
        };
        let json = client
            .fetch_json(
                LIQUIPEDIA_MATCHES_URL,
                FetchOptions::default()
                    .with_header("User-Agent", LIQUIPEDIA_USER_AGENT)
                    .with_header("Accept-Encoding", "gzip"),
            )
            .await?;
        let html = json
            .get("parse")
            .and_then(|p| p.get("text"))
            .and_then(|t| t.get("*"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        Ok(parse_liquipedia_matches_html(html))
    }
}

impl Default for LiquipediaCs2Provider {
    fn default() -> Self {
        Self::new(LiquipediaCs2ProviderOptions::default())
    }
}

impl LeagueProvider for LiquipediaCs2Provider {
    fn name(&self) -> &str {
        "cs2-liquipedia"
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
            let all = self.fetch_matches_page().await?;
            let now_ms = (self.now_provider)().timestamp_millis();
            let min_ms = now_ms - DAY_MS;
            let max_ms = now_ms + i64::from(days_ahead.max(1)) * DAY_MS;
            Ok(all
                .into_iter()
                .filter(|m| {
                    parse_date_ms(&m.scheduled_start_utc)
                        .is_some_and(|ms| ms >= min_ms && ms <= max_ms)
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
            let wanted: HashSet<&str> = matches.iter().map(|m| m.dedup_key.as_str()).collect();
            let all = self.fetch_matches_page().await?;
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
                note: Some("Liquipedia ticker does not expose pre-game lineups.".to_owned()),
            })
        })
    }
}
