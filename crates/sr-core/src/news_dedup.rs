//! News URL/headline normalization, fingerprinting, report windows, and NBA transaction
//! deduplication matching `src/core/newsDedup.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use url::Url;

use crate::domain::LeagueCode;
use crate::xml::{hash_short, parse_date_ms};

pub const MAX_NEWS_AGE_DAYS: i64 = 7;
pub const SEEN_NEWS_RETENTION_DAYS: i64 = 30;
pub const DIGEST_WINDOW_HOURS: i64 = 12;
pub const DIGEST_JITTER_TOLERANCE_MINUTES: i64 = 15;
pub const HOURLY_WATCH_WINDOW_HOURS: i64 = 2;
pub const HOURLY_WATCH_JITTER_TOLERANCE_MINUTES: i64 = 5;
pub const NBA_TRANSACTION_WINDOW_HOURS: i64 = 24;

pub const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

const TRACKING_QUERY_PARAMS: &[&str] = &["oc", "ref", "fbclid", "gclid", "share_id", "s", "_ga"];

/// WHATWG `application/x-www-form-urlencoded` unreserved byte set (`A-Z a-z 0-9 * - . _`).
const FORM_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'*')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_');

static LEADING_EDITORIAL_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*(?:\[(?:official|rumor|rumours?|breaking|sources?|report|update)\]\s*:?\s*|(?:sources?|report|breaking|official|update)\s*:\s*)",
    )
    .expect("valid regex")
});
static TRAILING_PUBLISHER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*)\s+(?:-|—|\|)\s+[^-|—]+$").expect("valid regex"));
static NON_ALNUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^a-z0-9]+").expect("valid regex"));
static ESPN_KEY_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:news:\d+|shams|epl_news:\d+|epl_transfer):(\d+)$").expect("valid regex")
});
static ESPN_URL_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)espn\.com/[^\s?#]*/id/(\d+)\b").expect("valid regex"));
static ESPN_URL_GAME_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)espn\.com/[^\s?#]*[?&]gameId=(\d+)\b").expect("valid regex"));
static TX_CLAUSE_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\.\s+|\s*;\s*").expect("valid regex"));
static TX_TRAILING_PUNCT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[.!?;,:\s]+$").expect("valid regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewsReportWindow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub used_last_report: bool,
}

pub fn resolve_news_report_window(
    now_ms: i64,
    last_reported_at: Option<&str>,
    default_window_ms: i64,
    max_lookback_ms: Option<i64>,
) -> NewsReportWindow {
    let end_ms = now_ms;
    let default_start_ms = end_ms - default_window_ms;
    let min_allowed_start_ms = end_ms - max_lookback_ms.unwrap_or(default_window_ms);

    if let Some(raw_last) = last_reported_at {
        if let Some(last_ms) = parse_date_ms(raw_last) {
            if last_ms > 0 && last_ms <= end_ms && last_ms >= min_allowed_start_ms {
                return NewsReportWindow {
                    start_ms: last_ms,
                    end_ms,
                    used_last_report: true,
                };
            }
        }
    }

    NewsReportWindow {
        start_ms: default_start_ms,
        end_ms,
        used_last_report: false,
    }
}

pub fn is_within_report_window(published_at: &str, window: &NewsReportWindow) -> bool {
    let Some(published_ms) = parse_date_ms(published_at) else {
        return false;
    };
    published_ms > 0 && published_ms > window.start_ms && published_ms <= window.end_ms
}

pub fn is_within_freshness_window(published_at: &str, now_ms: i64, max_age_days: i64) -> bool {
    let Some(published_ms) = parse_date_ms(published_at) else {
        return false;
    };
    if published_ms <= 0 {
        return false;
    }
    let max_age_ms = max_age_days * MS_PER_DAY;
    published_ms <= now_ms && now_ms - published_ms <= max_age_ms
}

fn encode_form_component(value: &str) -> String {
    let encoded = utf8_percent_encode(value, FORM_ENCODE_SET).to_string();
    encoded.replace("%20", "+")
}

pub fn normalize_news_url(raw_url: Option<&str>) -> Option<String> {
    let trimmed = raw_url?.trim();
    if trimmed.is_empty() {
        return None;
    }

    let parsed = Url::parse(trimmed).ok()?;
    let host_raw = parsed.host_str()?.to_ascii_lowercase();
    let hostname = host_raw.strip_prefix("www.").unwrap_or(&host_raw);
    if hostname.is_empty() {
        return None;
    }

    let pathname = parsed.path().trim_end_matches('/');
    let mut kept_params: Vec<(String, String)> = Vec::new();
    for (key, value) in parsed.query_pairs() {
        let lower_key = key.to_ascii_lowercase();
        if lower_key.starts_with("utm_") || TRACKING_QUERY_PARAMS.contains(&lower_key.as_str()) {
            continue;
        }
        kept_params.push((key.into_owned(), value.into_owned()));
    }
    kept_params.sort_by(|(a_key, a_val), (b_key, b_val)| {
        if a_key == b_key {
            a_val.cmp(b_val)
        } else {
            a_key.cmp(b_key)
        }
    });

    if kept_params.is_empty() {
        Some(format!("{hostname}{pathname}"))
    } else {
        let query_string: String = kept_params
            .iter()
            .map(|(k, v)| format!("{}={}", encode_form_component(k), encode_form_component(v)))
            .collect::<Vec<_>>()
            .join("&");
        Some(format!("{hostname}{pathname}?{query_string}"))
    }
}

pub fn normalize_news_headline(raw_title: &str) -> String {
    let mut text = raw_title.to_owned();
    if text.contains("||") {
        text = text.replace("||", "");
    }
    if text.contains('\u{2018}') || text.contains('\u{2019}') {
        text = text.replace(['\u{2018}', '\u{2019}'], "'");
    }
    if text.contains('\u{201C}') || text.contains('\u{201D}') {
        text = text.replace(['\u{201C}', '\u{201D}'], "\"");
    }
    text = text.trim().to_owned();

    if text.starts_with('[') || text.contains(':') {
        while LEADING_EDITORIAL_PREFIX_RE.is_match(&text) {
            text = LEADING_EDITORIAL_PREFIX_RE
                .replace(&text, "")
                .trim()
                .to_owned();
        }
    }

    if text.encode_utf16().count() >= 23 {
        if let Some(caps) = TRAILING_PUBLISHER_RE.captures(&text) {
            if let Some(prefix) = caps.get(1) {
                let candidate = prefix.as_str().trim();
                if candidate.encode_utf16().count() >= 20 {
                    text = candidate.to_owned();
                }
            }
        }
    }

    let lower = text.to_lowercase();
    let no_apostrophes = if lower.contains('\'') {
        lower.replace('\'', "")
    } else {
        lower
    };
    NON_ALNUM_RE
        .replace_all(&no_apostrophes, " ")
        .trim()
        .to_owned()
}

pub fn extract_espn_article_id(item_key: &str, url: Option<&str>) -> Option<String> {
    if let Some(caps) = ESPN_KEY_ID_RE.captures(item_key.trim()) {
        return caps.get(1).map(|m| m.as_str().to_owned());
    }

    if let Some(url) = url {
        if let Some(caps) = ESPN_URL_ID_RE.captures(url) {
            return caps.get(1).map(|m| m.as_str().to_owned());
        }
        if let Some(caps) = ESPN_URL_GAME_ID_RE.captures(url) {
            return caps.get(1).map(|m| m.as_str().to_owned());
        }
    }

    None
}

pub fn build_news_fingerprint_keys(
    league: LeagueCode,
    item_key: &str,
    url: Option<&str>,
    headline: &str,
) -> Vec<String> {
    let mut keys = Vec::with_capacity(4);
    let mut seen = HashSet::with_capacity(4);
    let mut push_unique = |key: String| {
        if seen.insert(key.clone()) {
            keys.push(key);
        }
    };

    push_unique(item_key.to_owned());

    if matches!(league, LeagueCode::Nba | LeagueCode::Epl) {
        if let Some(espn_id) = extract_espn_article_id(item_key, url) {
            push_unique(format!("fp:espn:{espn_id}"));
        }
    }

    if let Some(norm_url) = normalize_news_url(url) {
        push_unique(format!("fp:url:{}", hash_short(&norm_url)));
    }

    let norm_title = normalize_news_headline(headline);
    if norm_title.encode_utf16().count() >= 12 {
        push_unique(format!(
            "fp:title:{}:{}",
            league.as_str(),
            hash_short(&norm_title)
        ));
    }

    keys
}

pub fn extract_transaction_clauses(description: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    for part in TX_CLAUSE_SPLIT_RE.split(description) {
        let stripped = TX_TRAILING_PUNCT_RE.replace(part, "");
        let lower = stripped.to_lowercase();
        let normalized = NON_ALNUM_RE.replace_all(&lower, " ").trim().to_owned();
        if normalized.encode_utf16().count() >= 4 {
            clauses.push(normalized);
        }
    }
    clauses
}

pub fn build_transaction_clause_keys(team_id: Option<&str>, description: &str) -> Vec<String> {
    let team_scope = team_id.unwrap_or("nba");
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for clause in extract_transaction_clauses(description) {
        if seen.insert(clause.clone()) {
            unique.push(format!("fp:tx_clause:{team_scope}:{}", hash_short(&clause)));
        }
    }
    unique
}

pub trait TransactionLike {
    fn team_id(&self) -> Option<&str>;
    fn description(&self) -> &str;
    fn published_at(&self) -> &str;
}

pub fn deduplicate_nba_transactions<T>(transactions: &[T], window_days: i64) -> Vec<T>
where
    T: TransactionLike + Clone,
{
    if transactions.is_empty() {
        return Vec::new();
    }
    if transactions.len() == 1 {
        return vec![transactions[0].clone()];
    }

    let window_ms = (window_days.max(0) as u64).saturating_mul(MS_PER_DAY as u64);
    let mut indexed: Vec<(usize, i64)> = transactions
        .iter()
        .enumerate()
        .map(|(index, tx)| {
            let ts_ms = parse_date_ms(tx.published_at()).unwrap_or(0);
            (index, ts_ms)
        })
        .collect();

    indexed.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut kept_by_team: HashMap<String, HashMap<String, i64>> = HashMap::new();
    let mut kept = Vec::new();

    for (index, ts_ms) in indexed {
        let tx = &transactions[index];
        let team_scope = tx.team_id().unwrap_or("nba");
        let team_clauses = kept_by_team.entry(team_scope.to_owned()).or_default();

        let clauses = extract_transaction_clauses(tx.description());
        if !clauses.is_empty() {
            let all_covered = clauses.iter().all(|clause| {
                team_clauses
                    .get(clause)
                    .is_some_and(|covered_ts| covered_ts.abs_diff(ts_ms) <= window_ms)
            });
            if all_covered {
                continue;
            }
            for clause in clauses {
                team_clauses
                    .entry(clause)
                    .and_modify(|prev| {
                        if ts_ms > *prev {
                            *prev = ts_ms;
                        }
                    })
                    .or_insert(ts_ms);
            }
        }

        kept.push(tx.clone());
    }

    kept
}
