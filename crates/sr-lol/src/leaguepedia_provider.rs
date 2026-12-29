//! Leaguepedia MediaWiki Cargo API provider matching `src/providers/lol/leaguepediaProvider.ts`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;
use sr_core::domain::{
    BoxError, BoxFuture, CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode,
    LeagueProvider, LineupPlayer, MatchStatus, RosterQuality, TeamLineup, TrackedMatchRecord,
};
use sr_core::xml::{current_time_ms, format_iso_ms, parse_date_ms};
use tokio::sync::{Mutex, RwLock};
use url::Url;

use crate::leaguepedia_schemas::{
    parse_leaguepedia_match_cargo_response, parse_leaguepedia_roster_cargo_response,
    parse_mediawiki_login_result_response, parse_mediawiki_login_token_response,
    LeaguepediaMatchRow, LeaguepediaRosterRow, StringOrNumber,
};
use crate::riot_provider::{default_json_fetcher, ClockFn, JsonFetcherFn};
use crate::team_mapper::{
    build_lol_dedup_key, get_leaguepedia_team_names, resolve_lol_team_id,
    ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES,
};

const LEAGUEPEDIA_API_URL: &str = "https://lol.fandom.com/api.php";
const DEFAULT_MIN_INTERVAL_MS: u64 = 1500;
const MAX_OVERVIEW_CACHE_ENTRIES: usize = 500;
const USER_AGENT: &str = "SportReporterBot/0.1 (+https://github.com/JustinBSG/Sport_Reporter)";
const MS_PER_HOUR: i64 = 60 * 60 * 1000;
const MS_PER_DAY: i64 = 24 * MS_PER_HOUR;

const PRIMARY_ROLES: [&str; 5] = ["TOP", "JUNGLE", "MID", "BOTTOM", "SUPPORT"];
const EXCLUDED_ROLE_KEYWORDS: [&str; 5] = ["coach", "analyst", "manager", "director", "staff"];

static CARGO_DATETIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$").expect("valid regex"));
static NON_ALNUM_RUN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^a-z0-9]+").expect("valid regex"));
static TRAILING_PARENS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\([^)]*\)\s*$").expect("valid regex"));
static BO_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\(BO\d+\)").expect("valid regex"));
static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(20\d{2})\b").expect("valid regex"));

#[derive(Debug, Clone)]
pub struct MediaWikiHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl MediaWikiHttpResponse {
    pub fn is_ok(&self) -> bool {
        (200..=299).contains(&self.status)
    }

    pub fn set_cookie_values(&self) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

pub trait MediaWikiTransport: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>>;

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>>;
}

#[derive(Clone)]
pub struct ReqwestMediaWikiTransport {
    client: reqwest::Client,
}

impl ReqwestMediaWikiTransport {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .build()
                .expect("failed to build reqwest client"),
        }
    }
}

impl Default for ReqwestMediaWikiTransport {
    fn default() -> Self {
        Self::new()
    }
}

fn to_header_map(headers: &[(String, String)]) -> Result<HeaderMap, BoxError> {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        let name = HeaderName::from_bytes(k.as_bytes())?;
        let val = HeaderValue::from_str(v)?;
        map.append(name, val);
    }
    Ok(map)
}

fn collect_response_headers(resp: &reqwest::Response) -> Vec<(String, String)> {
    resp.headers()
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|val| (k.as_str().to_owned(), val.to_owned()))
        })
        .collect()
}

impl MediaWikiTransport for ReqwestMediaWikiTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>> {
        Box::pin(async move {
            let resp = self
                .client
                .get(url)
                .headers(to_header_map(headers)?)
                .timeout(timeout)
                .send()
                .await?;
            let status = resp.status().as_u16();
            let resp_headers = collect_response_headers(&resp);
            let body = resp.text().await?;
            Ok(MediaWikiHttpResponse {
                status,
                headers: resp_headers,
                body,
            })
        })
    }

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<MediaWikiHttpResponse, BoxError>> {
        Box::pin(async move {
            let resp = self
                .client
                .post(url)
                .headers(to_header_map(headers)?)
                .timeout(timeout)
                .body(body.to_owned())
                .send()
                .await?;
            let status = resp.status().as_u16();
            let resp_headers = collect_response_headers(&resp);
            let text = resp.text().await?;
            Ok(MediaWikiHttpResponse {
                status,
                headers: resp_headers,
                body: text,
            })
        })
    }
}

#[derive(Clone)]
pub struct LolLeaguepediaProviderOptions {
    pub bot_user: Option<String>,
    pub bot_pass: Option<String>,
    pub min_interval_ms: u64,
    pub team_names: Option<Vec<String>>,
    pub fetcher: Option<JsonFetcherFn>,
    pub login_transport: Option<Arc<dyn MediaWikiTransport>>,
    pub now_provider: Option<ClockFn>,
}

impl Default for LolLeaguepediaProviderOptions {
    fn default() -> Self {
        Self {
            bot_user: None,
            bot_pass: None,
            min_interval_ms: DEFAULT_MIN_INTERVAL_MS,
            team_names: None,
            fetcher: None,
            login_transport: None,
            now_provider: None,
        }
    }
}

fn escape_sql_literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

fn format_sql_in_list(values: &[String]) -> String {
    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    for raw in values {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            parts.push(format!("'{}'", escape_sql_literal(trimmed)));
        }
    }
    parts.join(",")
}

fn format_utc_for_cargo(ms: i64) -> String {
    let iso = format_iso_ms(ms);
    iso[..19].replace('T', " ")
}

fn parse_leaguepedia_utc(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if CARGO_DATETIME_RE.is_match(trimmed) {
        format!("{}Z", trimmed.replace(' ', "T"))
    } else {
        trimmed.to_owned()
    };
    let ms = parse_date_ms(&normalized)?;
    Some(format_iso_ms(ms))
}

fn parse_optional_int(value: Option<&StringOrNumber>) -> Option<i64> {
    match value? {
        StringOrNumber::Int(n) => Some(*n),
        StringOrNumber::Float(f) => f.is_finite().then_some(*f as i64),
        StringOrNumber::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            // Match JS parseInt(trimmed, 10) prefix parsing for integer strings.
            let mut end = 0;
            let bytes = trimmed.as_bytes();
            if !bytes.is_empty() && (bytes[0] == b'-' || bytes[0] == b'+') {
                end = 1;
            }
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end == 0 || (end == 1 && (bytes[0] == b'-' || bytes[0] == b'+')) {
                return None;
            }
            trimmed[..end].parse::<i64>().ok()
        }
    }
}

fn is_tbd_team(name: Option<&str>) -> bool {
    let Some(raw) = name else {
        return true;
    };
    let upper = raw.trim().to_ascii_uppercase();
    upper.is_empty() || upper == "TBD" || upper == "TBA"
}

fn slugify_id_part(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    let replaced = NON_ALNUM_RUN_RE.replace_all(&lower, "-");
    let trimmed = replaced.trim_matches('-');
    if trimmed.is_empty() {
        "tournament".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn format_tournament_name(
    shown_name: Option<&str>,
    overview_page: Option<&str>,
    tab: Option<&str>,
    best_of: Option<i64>,
) -> String {
    let shown = shown_name.map(str::trim).filter(|s| !s.is_empty());
    let fallback_overview = overview_page
        .map(|s| s.replace('_', " "))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let base = shown
        .map(ToOwned::to_owned)
        .or(fallback_overview)
        .unwrap_or_else(|| "LoL Tournament".to_owned());

    let stage = tab.map(str::trim).filter(|s| !s.is_empty());
    let with_stage = match stage {
        Some(s) if !s.eq_ignore_ascii_case(&base) => format!("{base} — {s}"),
        _ => base,
    };

    if let Some(bo) = best_of {
        if bo > 1 {
            return format!("{with_stage} (BO{bo})");
        }
    }
    with_stage
}

fn resolve_match_status_and_result(
    home_team_id: &str,
    away_team_id: &str,
    home_name: &str,
    away_name: &str,
    row: &LeaguepediaMatchRow,
    start_iso: &str,
    now_ms: i64,
) -> (MatchStatus, Option<CanonicalResult>) {
    let home_score_raw = parse_optional_int(row.team1_score.as_ref());
    let away_score_raw = parse_optional_int(row.team2_score.as_ref());
    let winner_raw = row
        .winner
        .as_ref()
        .map(StringOrNumber::as_trimmed_string)
        .unwrap_or_default();

    if winner_raw == "1" || winner_raw == "2" || winner_raw == "0" {
        let home_score = home_score_raw.unwrap_or(if winner_raw == "1" { 1 } else { 0 });
        let away_score = away_score_raw.unwrap_or(if winner_raw == "2" { 1 } else { 0 });

        if winner_raw == "0" {
            return (
                MatchStatus::Final,
                Some(CanonicalResult {
                    home_score,
                    away_score,
                    winner_team_id: None,
                    winner_name: None,
                    is_draw: true,
                }),
            );
        }

        let home_won = winner_raw == "1";
        return (
            MatchStatus::Final,
            Some(CanonicalResult {
                home_score,
                away_score,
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
            }),
        );
    }

    if home_score_raw.unwrap_or(0) > 0 || away_score_raw.unwrap_or(0) > 0 {
        return (MatchStatus::InProgress, None);
    }

    if let Some(start_ms) = parse_date_ms(start_iso) {
        if now_ms >= start_ms && now_ms <= start_ms + 6 * MS_PER_HOUR {
            return (MatchStatus::InProgress, None);
        }
    }

    (MatchStatus::Scheduled, None)
}

fn clean_wiki_player_name(raw: &str) -> String {
    let trimmed = raw
        .strip_prefix("[[")
        .unwrap_or(raw)
        .strip_suffix("]]")
        .unwrap_or_else(|| raw.strip_prefix("[[").unwrap_or(raw));
    let before_pipe = trimmed.split('|').next().unwrap_or("");
    TRAILING_PARENS_RE
        .replace(before_pipe, "")
        .trim()
        .to_owned()
}

fn normalize_player_role(raw_role: Option<&str>) -> (Option<&'static str>, bool) {
    let lower = raw_role.unwrap_or("").trim().to_ascii_lowercase();
    if lower.is_empty() {
        return (None, false);
    }
    if EXCLUDED_ROLE_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return (None, true);
    }
    let primary = match lower.as_str() {
        "top" => Some("TOP"),
        "jungle" | "jng" => Some("JUNGLE"),
        "mid" | "middle" => Some("MID"),
        "bot" | "bottom" | "adc" | "ad carry" => Some("BOTTOM"),
        "support" | "sup" => Some("SUPPORT"),
        _ => None,
    };
    (primary, false)
}

pub fn parse_leaguepedia_roster_row(
    row: &LeaguepediaRosterRow,
    canonical_team_id: &str,
    fallback_team_name: &str,
) -> TeamLineup {
    let raw_names: Vec<String> = row
        .roster_links
        .as_deref()
        .unwrap_or("")
        .split(";;")
        .map(clean_wiki_player_name)
        .collect();
    let raw_roles: Vec<&str> = row
        .roles
        .as_deref()
        .unwrap_or("")
        .split(";;")
        .map(str::trim)
        .collect();

    let mut by_primary: HashMap<&'static str, LineupPlayer> = HashMap::new();
    let mut extra_players: Vec<LineupPlayer> = Vec::new();

    for (i, name) in raw_names.into_iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        let raw_role = raw_roles.get(i).copied();
        let (primary, excluded) = normalize_player_role(raw_role);
        if excluded {
            continue;
        }
        if let Some(role) = primary {
            by_primary.entry(role).or_insert_with(|| LineupPlayer {
                name,
                position: Some(role.to_owned()),
            });
        } else {
            extra_players.push(LineupPlayer {
                name,
                position: raw_role
                    .filter(|r| !r.is_empty())
                    .map(|r| r.to_ascii_uppercase()),
            });
        }
    }

    let mut ordered: Vec<LineupPlayer> = PRIMARY_ROLES
        .iter()
        .filter_map(|role| by_primary.remove(role))
        .collect();
    for extra in extra_players {
        if ordered.len() >= 5 {
            break;
        }
        ordered.push(extra);
    }

    let team_name = row
        .team
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_team_name)
        .to_owned();

    TeamLineup {
        team_id: canonical_team_id.to_owned(),
        team_name,
        formation: None,
        players: ordered,
    }
}

fn extract_cookie_pairs(headers: &MediaWikiHttpResponse) -> Vec<String> {
    headers
        .set_cookie_values()
        .into_iter()
        .map(|line| line.split(';').next().unwrap_or("").trim().to_owned())
        .filter(|pair| pair.contains('='))
        .collect()
}

fn merge_cookies(existing: &mut HashMap<String, String>, pairs: &[String]) -> Option<String> {
    for pair in pairs {
        if let Some(eq_idx) = pair.find('=') {
            if eq_idx > 0 {
                let name = pair[..eq_idx].trim().to_owned();
                let value = pair[eq_idx + 1..].trim().to_owned();
                existing.insert(name, value);
            }
        }
    }
    if existing.is_empty() {
        return None;
    }
    Some(
        existing
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

fn expand_tournament_keywords(tournament_name: &str) -> Vec<String> {
    let base_raw = tournament_name.split('—').next().unwrap_or("");
    let base = BO_TAG_RE.replace_all(base_raw, "").trim().to_lowercase();

    let mut keywords = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |kw: &str| {
        if !kw.is_empty() && seen.insert(kw.to_owned()) {
            keywords.push(kw.to_owned());
        }
    };

    push(&base);
    if base.contains("worlds") || base.contains("world championship") {
        push("world championship");
        push("worlds");
    }
    if base.contains("msi") || base.contains("mid-season invitational") {
        push("mid-season invitational");
        push("msi");
    }
    if base.contains("first stand") {
        push("first stand");
    }
    if base.contains("ewc") || base.contains("esports world cup") {
        push("esports world cup");
    }
    if base.contains("lck") {
        push("lck");
    }
    keywords
}

fn select_best_roster_row<'a>(
    rows: &'a [LeaguepediaRosterRow],
    canonical_team_id: &str,
    preferred_overview_page: Option<&str>,
    tournament_name: &str,
    match_year: Option<&str>,
) -> Option<&'a LeaguepediaRosterRow> {
    let matching: Vec<&LeaguepediaRosterRow> = rows
        .iter()
        .filter(|row| {
            let team = row.team.as_deref().map(str::trim).unwrap_or("");
            !team.is_empty() && resolve_lol_team_id("", team) == canonical_team_id
        })
        .collect();

    if matching.is_empty() {
        return None;
    }

    if let Some(preferred) = preferred_overview_page {
        let normalized_preferred = preferred.replace('_', " ").trim().to_lowercase();
        if let Some(exact) = matching.iter().copied().find(|row| {
            let page = row.overview_page.as_deref().map(str::trim).unwrap_or("");
            page == preferred
                || page.replace('_', " ").trim().to_lowercase() == normalized_preferred
        }) {
            return Some(exact);
        }
    }

    let keywords = expand_tournament_keywords(tournament_name);
    let mut best_row = matching[0];
    let mut best_score = i64::MIN;

    for row in matching {
        let page = row
            .overview_page
            .as_deref()
            .unwrap_or("")
            .replace('_', " ")
            .trim()
            .to_lowercase();
        let mut score: i64 = 0;
        let mut matched_keyword = false;

        for kw in &keywords {
            if page.contains(kw.as_str()) {
                matched_keyword = true;
                score += 100 + kw.len() as i64;
            }
        }

        if let Some(year) = match_year {
            if page.contains(year) {
                score += 50;
            } else if YEAR_RE.is_match(&page) {
                score -= 60;
            }
        }

        if matched_keyword {
            if page.contains("main event") || !page.contains('/') {
                score += 20;
            }
            if page.contains("qualifier")
                || page.contains("play-in")
                || page.contains("regional finals")
            {
                score -= 40;
            }
        }

        if score > best_score {
            best_score = score;
            best_row = row;
        }
    }

    Some(best_row)
}

#[derive(Default)]
struct OverviewCache {
    map: HashMap<String, String>,
    order: VecDeque<String>,
}

impl OverviewCache {
    fn remember(&mut self, dedup_key: String, overview_page: String) {
        if self.map.contains_key(&dedup_key) {
            self.order.retain(|k| k != &dedup_key);
        } else if self.map.len() >= MAX_OVERVIEW_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(dedup_key.clone());
        self.map.insert(dedup_key, overview_page);
    }

    fn get(&self, dedup_key: &str) -> Option<String> {
        self.map.get(dedup_key).cloned()
    }
}

#[derive(Default)]
struct AuthState {
    initialized: bool,
    cookie_header: Option<String>,
}

pub struct LolLeaguepediaProvider {
    bot_user: Option<String>,
    bot_pass: Option<String>,
    min_interval_ms: u64,
    tracked_team_names: Vec<String>,
    fetcher: JsonFetcherFn,
    login_transport: Arc<dyn MediaWikiTransport>,
    now_provider: ClockFn,
    overview_cache: RwLock<OverviewCache>,
    serial_last_request_at: Mutex<i64>,
    auth_state: Mutex<AuthState>,
}

impl LolLeaguepediaProvider {
    pub fn new(options: LolLeaguepediaProviderOptions) -> Self {
        let tracked_team_names = options.team_names.unwrap_or_else(|| {
            ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        });
        Self {
            bot_user: options.bot_user,
            bot_pass: options.bot_pass,
            min_interval_ms: options.min_interval_ms,
            tracked_team_names,
            fetcher: options.fetcher.unwrap_or_else(default_json_fetcher),
            login_transport: options
                .login_transport
                .unwrap_or_else(|| Arc::new(ReqwestMediaWikiTransport::new())),
            now_provider: options
                .now_provider
                .unwrap_or_else(|| Arc::new(current_time_ms)),
            overview_cache: RwLock::new(OverviewCache::default()),
            serial_last_request_at: Mutex::new(0),
            auth_state: Mutex::new(AuthState::default()),
        }
    }

    async fn run_serial<T, F>(&self, task: F) -> Result<T, BoxError>
    where
        F: std::future::Future<Output = Result<T, BoxError>>,
    {
        let mut last_at = self.serial_last_request_at.lock().await;
        if self.min_interval_ms > 0 && *last_at > 0 {
            let elapsed = (self.now_provider)() - *last_at;
            if elapsed < self.min_interval_ms as i64 {
                let wait_ms = (self.min_interval_ms as i64 - elapsed) as u64;
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
            }
        }
        let result = task.await;
        *last_at = (self.now_provider)();
        result
    }

    async fn ensure_bot_session(&self) -> Option<String> {
        let bot_user = self
            .bot_user
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let bot_pass = self
            .bot_pass
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;

        let mut auth = self.auth_state.lock().await;
        if auth.initialized {
            return auth.cookie_header.clone();
        }

        let attempt: Result<Option<String>, BoxError> = async {
            let mut jar = HashMap::new();
            let mut token_url = Url::parse(LEAGUEPEDIA_API_URL)?;
            token_url
                .query_pairs_mut()
                .append_pair("action", "query")
                .append_pair("meta", "tokens")
                .append_pair("type", "login")
                .append_pair("format", "json");

            let token_headers = vec![
                ("User-Agent".to_owned(), USER_AGENT.to_owned()),
                ("Accept".to_owned(), "application/json".to_owned()),
            ];
            let token_res = self
                .run_serial(self.login_transport.get(
                    token_url.as_str(),
                    &token_headers,
                    Duration::from_secs(10),
                ))
                .await?;
            if !token_res.is_ok() {
                return Err(
                    format!("HTTP {} requesting MediaWiki login token", token_res.status).into(),
                );
            }

            let step1_cookie = merge_cookies(&mut jar, &extract_cookie_pairs(&token_res));
            let token_json: Value = serde_json::from_str(&token_res.body)?;
            let token_payload = parse_mediawiki_login_token_response(&token_json)
                .map_err(|e| -> BoxError { e.into() })?;
            let login_token = token_payload
                .query
                .and_then(|q| q.tokens)
                .and_then(|t| t.logintoken)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| -> BoxError { "Missing MediaWiki logintoken in response".into() })?;

            let form_body = {
                let mut form_serializer = url::form_urlencoded::Serializer::new(String::new());
                form_serializer
                    .append_pair("action", "login")
                    .append_pair("format", "json")
                    .append_pair("lgname", bot_user)
                    .append_pair("lgpassword", bot_pass)
                    .append_pair("lgtoken", &login_token);
                form_serializer.finish()
            };

            let mut login_headers = vec![
                ("User-Agent".to_owned(), USER_AGENT.to_owned()),
                ("Accept".to_owned(), "application/json".to_owned()),
                (
                    "Content-Type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ),
            ];
            if let Some(cookie) = step1_cookie {
                login_headers.push(("Cookie".to_owned(), cookie));
            }

            let login_res = self
                .run_serial(self.login_transport.post_form(
                    LEAGUEPEDIA_API_URL,
                    &login_headers,
                    &form_body,
                    Duration::from_secs(10),
                ))
                .await?;
            if !login_res.is_ok() {
                return Err(
                    format!("HTTP {} posting MediaWiki bot login", login_res.status).into(),
                );
            }

            let final_cookie = merge_cookies(&mut jar, &extract_cookie_pairs(&login_res));
            let login_json: Value = serde_json::from_str(&login_res.body)?;
            let login_payload = parse_mediawiki_login_result_response(&login_json)
                .map_err(|e| -> BoxError { e.into() })?;
            let login = login_payload.login;
            if login.as_ref().map(|l| l.result.as_str()) != Some("Success") {
                let reason = login
                    .as_ref()
                    .and_then(|l| l.reason.as_deref().or(Some(l.result.as_str())))
                    .unwrap_or("unknown");
                return Err(format!("MediaWiki login rejected: {reason}").into());
            }

            tracing::info!(
                botUser = bot_user,
                "Authenticated Leaguepedia MediaWiki bot session"
            );
            Ok(final_cookie)
        }
        .await;

        auth.initialized = true;
        match attempt {
            Ok(cookie) => {
                auth.cookie_header = cookie.clone();
                cookie
            }
            Err(err) => {
                tracing::warn!(
                    err = %err,
                    "Leaguepedia bot login failed; continuing unauthenticated"
                );
                auth.cookie_header = None;
                None
            }
        }
    }

    async fn cargo_query(&self, params: &[(&str, &str)]) -> Result<Value, BoxError> {
        let active_cookie = self.ensure_bot_session().await;
        let mut url = Url::parse(LEAGUEPEDIA_API_URL)?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("action", "cargoquery");
            pairs.append_pair("format", "json");
            pairs.append_pair("limit", "500");
            for (k, v) in params {
                pairs.append_pair(k, v);
            }
        }

        let mut headers = vec![("User-Agent".to_owned(), USER_AGENT.to_owned())];
        if let Some(cookie) = active_cookie {
            headers.push(("Cookie".to_owned(), cookie));
        }

        let url_str = url.to_string();
        self.run_serial((self.fetcher)(url_str, headers)).await
    }

    async fn map_match_row(
        &self,
        row: &LeaguepediaMatchRow,
        now_ms: i64,
    ) -> Option<CanonicalMatch> {
        if is_tbd_team(row.team1.as_deref()) || is_tbd_team(row.team2.as_deref()) {
            return None;
        }
        let team1 = row.team1.as_deref()?.trim();
        let team2 = row.team2.as_deref()?.trim();
        let start_iso = parse_leaguepedia_utc(row.date_time_utc.as_deref())?;

        let home_team_id = resolve_lol_team_id("", team1);
        let away_team_id = resolve_lol_team_id("", team2);
        let dedup_key = build_lol_dedup_key(&home_team_id, &away_team_id, &start_iso);
        let overview_page = row
            .overview_page
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(page) = overview_page {
            self.overview_cache
                .write()
                .await
                .remember(dedup_key.clone(), page.to_owned());
        }

        let best_of = parse_optional_int(row.best_of.as_ref());
        let (status, result) = resolve_match_status_and_result(
            &home_team_id,
            &away_team_id,
            team1,
            team2,
            row,
            &start_iso,
            now_ms,
        );

        let id_source = overview_page.or(row.shown_name.as_deref()).unwrap_or("lol");
        let external_match_id = format!(
            "lp:{}:{}_vs_{}:{}",
            slugify_id_part(id_source),
            home_team_id,
            away_team_id,
            &start_iso[..13]
        );

        Some(CanonicalMatch {
            league_code: LeagueCode::Lol,
            source: "lol-leaguepedia".to_owned(),
            competition_slug: None,
            external_match_id,
            dedup_key,
            tournament_name: format_tournament_name(
                row.shown_name.as_deref(),
                overview_page,
                row.tab.as_deref(),
                best_of,
            ),
            home_team_id,
            away_team_id,
            home_name: team1.to_owned(),
            away_name: team2.to_owned(),
            scheduled_start_utc: start_iso,
            status,
            period: None,
            display_clock: None,
            status_detail_name: None,
            result,
        })
    }

    async fn query_matches_by_where<F>(
        &self,
        where_clause: &str,
        row_filter: Option<F>,
    ) -> Result<Vec<CanonicalMatch>, BoxError>
    where
        F: Fn(&LeaguepediaMatchRow) -> bool,
    {
        let raw = self
            .cargo_query(&[
                ("tables", "MatchSchedule=MS"),
                (
                    "fields",
                    "MS.Team1,MS.Team2,MS.DateTime_UTC,MS.Team1Score,MS.Team2Score,MS.Winner,MS.BestOf,MS.ShownName,MS.Tab,MS.OverviewPage",
                ),
                ("where", where_clause),
                ("order_by", "MS.DateTime_UTC ASC"),
            ])
            .await?;

        let parsed =
            parse_leaguepedia_match_cargo_response(&raw).map_err(|e| -> BoxError { e.into() })?;
        if let Some(err) = parsed.error {
            return Err(format!("Leaguepedia Cargo error ({}): {}", err.code, err.info).into());
        }

        let now_ms = (self.now_provider)();
        let mut out = Vec::new();
        for entry in parsed.cargoquery {
            if let Some(ref filter) = row_filter {
                if !filter(&entry.title) {
                    continue;
                }
            }
            if let Some(m) = self.map_match_row(&entry.title, now_ms).await {
                out.push(m);
            }
        }
        Ok(out)
    }

    async fn query_matches_window(
        &self,
        start_ms: i64,
        end_ms: i64,
        team_names: &[String],
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let team_sql_list = format_sql_in_list(team_names);
        if team_sql_list.is_empty() {
            return Ok(Vec::new());
        }
        let where_clause = format!(
            "(MS.Team1 IN ({team_sql_list}) OR MS.Team2 IN ({team_sql_list})) AND MS.DateTime_UTC >= '{}' AND MS.DateTime_UTC <= '{}'",
            format_utc_for_cargo(start_ms),
            format_utc_for_cargo(end_ms),
        );
        self.query_matches_by_where(&where_clause, None::<fn(&LeaguepediaMatchRow) -> bool>)
            .await
    }

    pub async fn query_tournament_matches(
        &self,
        overview_keyword: &str,
    ) -> Result<Vec<CanonicalMatch>, BoxError> {
        let team_sql_list = format_sql_in_list(&self.tracked_team_names);
        if team_sql_list.is_empty() {
            return Ok(Vec::new());
        }
        let clean_keyword = overview_keyword.replace('_', " ");
        let clean_trimmed = clean_keyword.trim();
        let normalized_lower = clean_trimmed.to_lowercase();
        let where_clause = format!(
            "MS.OverviewPage LIKE '%{}%' AND (MS.Team1 IN ({team_sql_list}) OR MS.Team2 IN ({team_sql_list}))",
            escape_sql_literal(clean_trimmed)
        );
        self.query_matches_by_where(
            &where_clause,
            Some(|row: &LeaguepediaMatchRow| {
                let overview = row
                    .overview_page
                    .as_deref()
                    .unwrap_or("")
                    .replace('_', " ")
                    .to_lowercase();
                let shown = row
                    .shown_name
                    .as_deref()
                    .unwrap_or("")
                    .replace('_', " ")
                    .to_lowercase();
                overview.contains(&normalized_lower) || shown.contains(&normalized_lower)
            }),
        )
        .await
    }

    async fn query_roster_rows(
        &self,
        where_clause: &str,
    ) -> Result<Vec<LeaguepediaRosterRow>, BoxError> {
        let raw = self
            .cargo_query(&[
                ("tables", "TournamentRosters=TR"),
                ("fields", "TR.Team,TR.OverviewPage,TR.RosterLinks,TR.Roles"),
                ("where", where_clause),
                ("order_by", "TR.OverviewPage DESC"),
            ])
            .await?;

        let parsed =
            parse_leaguepedia_roster_cargo_response(&raw).map_err(|e| -> BoxError { e.into() })?;
        if let Some(err) = parsed.error {
            return Err(format!("Leaguepedia Cargo error ({}): {}", err.code, err.info).into());
        }
        Ok(parsed.cargoquery.into_iter().map(|e| e.title).collect())
    }
}

impl LeagueProvider for LolLeaguepediaProvider {
    fn name(&self) -> &str {
        "lol-leaguepedia"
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
            let now_ms = (self.now_provider)();
            let lookback_ms = MS_PER_DAY;
            let horizon_ms = i64::from(days_ahead.max(1)) * MS_PER_DAY;
            let window_start = now_ms - lookback_ms;
            let window_end = now_ms + horizon_ms;

            let matches = self
                .query_matches_window(window_start, window_end, &self.tracked_team_names)
                .await?;
            Ok(matches
                .into_iter()
                .filter(|m| {
                    parse_date_ms(&m.scheduled_start_utc)
                        .is_some_and(|start_ms| start_ms >= window_start && start_ms <= window_end)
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

            let timestamps: Vec<i64> = matches
                .iter()
                .filter_map(|m| parse_date_ms(&m.scheduled_start_utc))
                .collect();
            let now_ms = (self.now_provider)();
            let min_start = timestamps.iter().copied().min().unwrap_or(now_ms);
            let max_start = timestamps.iter().copied().max().unwrap_or(now_ms);
            let window_start = min_start - 6 * MS_PER_HOUR;
            let window_end = max_start + MS_PER_DAY;

            let mut dynamic_teams = Vec::new();
            for m in matches {
                dynamic_teams.extend(get_leaguepedia_team_names(&m.home_team_id));
                dynamic_teams.extend(get_leaguepedia_team_names(&m.away_team_id));
                dynamic_teams.push(m.home_name.clone());
                dynamic_teams.push(m.away_name.clone());
            }

            let wanted_keys: HashSet<String> =
                matches.iter().map(|m| m.dedup_key.clone()).collect();
            let fetched = self
                .query_matches_window(window_start, window_end, &dynamic_teams)
                .await?;
            Ok(fetched
                .into_iter()
                .filter(|m| wanted_keys.contains(&m.dedup_key))
                .collect())
        })
    }

    fn fetch_pre_game_roster<'a>(
        &'a self,
        match_record: &'a TrackedMatchRecord,
    ) -> BoxFuture<'a, Result<CanonicalRoster, BoxError>> {
        Box::pin(async move {
            let mut team_query_names = get_leaguepedia_team_names(&match_record.home_team_id);
            team_query_names.extend(get_leaguepedia_team_names(&match_record.away_team_id));
            team_query_names.push(match_record.home_name.clone());
            team_query_names.push(match_record.away_name.clone());
            let team_sql_list = format_sql_in_list(&team_query_names);

            let preferred_overview_page = self
                .overview_cache
                .read()
                .await
                .get(&match_record.dedup_key);
            let match_year = YEAR_RE
                .captures(&match_record.scheduled_start_utc)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_owned());

            let rows_result = if let Some(ref preferred) = preferred_overview_page {
                self.query_roster_rows(&format!(
                    "TR.OverviewPage = '{}' AND TR.Team IN ({team_sql_list})",
                    escape_sql_literal(preferred)
                ))
                .await
            } else if let Some(ref year) = match_year {
                match self
                    .query_roster_rows(&format!(
                        "TR.Team IN ({team_sql_list}) AND TR.OverviewPage LIKE '%{}%'",
                        escape_sql_literal(year)
                    ))
                    .await
                {
                    Ok(rows) if !rows.is_empty() => Ok(rows),
                    Ok(_) => {
                        self.query_roster_rows(&format!("TR.Team IN ({team_sql_list})"))
                            .await
                    }
                    Err(e) => Err(e),
                }
            } else {
                self.query_roster_rows(&format!("TR.Team IN ({team_sql_list})"))
                    .await
            };

            let rows = match rows_result {
                Ok(rows) => rows,
                Err(_) => {
                    return Ok(CanonicalRoster {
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
                            "Registered tournament roster unavailable on Leaguepedia.".to_owned(),
                        ),
                    });
                }
            };

            let home_row = select_best_roster_row(
                &rows,
                &match_record.home_team_id,
                preferred_overview_page.as_deref(),
                &match_record.tournament_name,
                match_year.as_deref(),
            );
            let away_row = select_best_roster_row(
                &rows,
                &match_record.away_team_id,
                preferred_overview_page.as_deref(),
                &match_record.tournament_name,
                match_year.as_deref(),
            );

            let home = match home_row {
                Some(row) => parse_leaguepedia_roster_row(
                    row,
                    &match_record.home_team_id,
                    &match_record.home_name,
                ),
                None => TeamLineup {
                    team_id: match_record.home_team_id.clone(),
                    team_name: match_record.home_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
            };
            let away = match away_row {
                Some(row) => parse_leaguepedia_roster_row(
                    row,
                    &match_record.away_team_id,
                    &match_record.away_name,
                ),
                None => TeamLineup {
                    team_id: match_record.away_team_id.clone(),
                    team_name: match_record.away_name.clone(),
                    formation: None,
                    players: Vec::new(),
                },
            };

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
                    "Registered tournament roster via Leaguepedia (match-day draft locks at game start)."
                        .to_owned()
                } else {
                    "Registered tournament roster unavailable on Leaguepedia.".to_owned()
                }),
            })
        })
    }
}

pub async fn fetch_leaguepedia_tournament_matches(
    overview_keyword: &str,
    options: LolLeaguepediaProviderOptions,
) -> Result<Vec<CanonicalMatch>, BoxError> {
    let provider = LolLeaguepediaProvider::new(options);
    provider.query_tournament_matches(overview_keyword).await
}
