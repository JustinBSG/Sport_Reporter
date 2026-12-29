//! CS2 HLTV & Google News RSS provider, boundary-safe team matcher, and roster-move classifier
//! matching `src/providers/cs2/newsProvider.ts`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::http::{default_http_client, FetchOptions, HttpClient, HttpFetchError};
use sr_core::news_batch::HasPublishedAt;
use sr_core::xml::{
    build_google_news_rss_url, hash_short, normalize_iso_timestamp, parse_rss_or_atom_entries,
};

use crate::team_mapper::resolve_cs2_team;

pub const HLTV_RSS_URL: &str = "https://www.hltv.org/rss/news";

const MAX_TEAM_PATTERN_CACHE: usize = 120;

const GENERIC_ALIASES: &[&str] = &[
    "cs2",
    "csgo",
    "counter-strike",
    "eu",
    "europe",
    "na",
    "americas",
    "asia",
    "oceania",
    "major",
    "iem",
    "blast",
    "pgl",
    "esl",
    "samurai",
];

const CASE_SENSITIVE_AMBIGUOUS_TOKENS: &[(&str, &str)] = &[
    ("big", "BIG"),
    ("saw", "SAW"),
    ("fut", "FUT"),
    ("b8", "B8"),
    ("g2", "G2"),
    ("9z", "9z"),
    ("1win", "1win"),
    ("ts", "TS"),
    ("tl", "TL"),
    ("vp", "VP"),
    ("gl", "GL"),
    ("col", "COL"),
    ("fq", "FQ"),
    ("bb", "BB"),
    ("ef", "EF"),
    ("pv", "PV"),
    ("lvg", "LVG"),
    ("vit", "VIT"),
    ("ast", "AST"),
    ("fur", "FUR"),
    ("flc", "FLC"),
    ("m80", "M80"),
    ("cw", "CW"),
    ("imp", "IMP"),
    ("wc", "WC"),
    ("lgc", "LGC"),
    ("nem", "NEM"),
    ("aur", "AUR"),
    ("fnc", "FNC"),
];

static CS2_RUMOR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\?|(\b(rumors?|rumours?|reportedly|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted|report:|uncertain|future\s+of|eyeing|linked\s+with|expected\s+to|speculat\w*)\b)",
    )
    .expect("regex")
});
static CS2_CONFIRMED_MOVE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|benched|bench|promoted|extends?|extended|transfer|acquired|released|stand-in|unveils?|adds?|drops?)\b",
    )
    .expect("regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cs2NewsSource {
    HltvRss,
    GoogleNews,
}

impl Cs2NewsSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HltvRss => "hltv_rss",
            Self::GoogleNews => "google_news",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2NewsItem {
    pub item_key: String,
    pub source: Cs2NewsSource,
    pub headline: String,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for Cs2NewsItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

#[derive(Clone)]
struct TeamTokenMatcher {
    needle: String,
    case_sensitive: bool,
}

impl TeamTokenMatcher {
    fn matches(&self, haystack: &str) -> bool {
        if self.needle.is_empty() {
            return false;
        }
        let target_bytes = self.needle.as_bytes();
        let hay_bytes = haystack.as_bytes();
        if target_bytes.len() > hay_bytes.len() {
            return false;
        }

        let needle_lower = if self.case_sensitive {
            None
        } else {
            Some(self.needle.to_lowercase())
        };
        let hay_lower = if needle_lower.is_some() {
            Some(haystack.to_lowercase())
        } else {
            None
        };

        let (search_hay, search_needle) = match (&hay_lower, &needle_lower) {
            (Some(hl), Some(nl)) => (hl.as_str(), nl.as_str()),
            _ => (haystack, self.needle.as_str()),
        };

        let mut offset = 0usize;
        while let Some(rel) = search_hay[offset..].find(search_needle) {
            let start = offset + rel;
            let end = start + search_needle.len();
            let before_ok = start == 0 || !search_hay.as_bytes()[start - 1].is_ascii_alphanumeric();
            let after_ok =
                end == search_hay.len() || !search_hay.as_bytes()[end].is_ascii_alphanumeric();
            if before_ok && after_ok {
                return true;
            }
            // Advance by one UTF-8 character safely
            if let Some(ch) = search_hay[start..].chars().next() {
                offset = start + ch.len_utf8();
            } else {
                break;
            }
        }
        false
    }
}

struct TeamPatternCache {
    map: HashMap<String, Vec<TeamTokenMatcher>>,
    order: VecDeque<String>,
}

static TEAM_PATTERN_CACHE: LazyLock<Mutex<TeamPatternCache>> = LazyLock::new(|| {
    Mutex::new(TeamPatternCache {
        map: HashMap::new(),
        order: VecDeque::new(),
    })
});

pub fn build_cs2_google_news_query(team_name: &str) -> String {
    let clean = team_name.replace('"', "").trim().to_owned();
    format!("\"{clean}\" (\"CS2\" OR \"Counter-Strike 2\" OR \"Counter-Strike\" OR HLTV)")
}

pub fn build_cs2_league_roster_news_query() -> &'static str {
    r#"(CS2 OR "Counter-Strike 2" OR HLTV) (official OR signs OR signed OR "re-signs" OR "re-signed" OR joins OR joined OR "parts ways" OR bench OR benched OR released OR "roster move" OR transfer)"#
}

pub fn parse_cs2_rss_feed(xml: &str, source: Cs2NewsSource, limit: usize) -> Vec<Cs2NewsItem> {
    let prefix = match source {
        Cs2NewsSource::HltvRss => "cs2_hltv",
        Cs2NewsSource::GoogleNews => "cs2_gnews",
    };
    parse_rss_or_atom_entries(xml, limit)
        .into_iter()
        .map(|entry| Cs2NewsItem {
            item_key: format!("{prefix}:{}", hash_short(&entry.id)),
            source,
            headline: entry.title,
            url: entry.url,
            published_at: normalize_iso_timestamp(entry.published_raw.as_deref()),
        })
        .collect()
}

pub async fn fetch_cs2_hltv_rss(limit: usize) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    fetch_cs2_hltv_rss_with(limit, default_http_client()).await
}

pub async fn fetch_cs2_hltv_rss_with(
    limit: usize,
    client: &dyn HttpClient,
) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    let xml = client
        .fetch_text(HLTV_RSS_URL, FetchOptions::default())
        .await?;
    Ok(parse_cs2_rss_feed(&xml, Cs2NewsSource::HltvRss, limit))
}

pub async fn fetch_cs2_google_news_rss(
    team_name: &str,
    limit: usize,
) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    fetch_cs2_google_news_rss_with(team_name, limit, default_http_client()).await
}

pub async fn fetch_cs2_google_news_rss_with(
    team_name: &str,
    limit: usize,
    client: &dyn HttpClient,
) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    let url = build_google_news_rss_url(&build_cs2_google_news_query(team_name));
    let xml = client.fetch_text(&url, FetchOptions::default()).await?;
    Ok(parse_cs2_rss_feed(&xml, Cs2NewsSource::GoogleNews, limit))
}

pub async fn fetch_cs2_league_roster_news_rss(
    limit: usize,
) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    fetch_cs2_league_roster_news_rss_with(limit, default_http_client()).await
}

pub async fn fetch_cs2_league_roster_news_rss_with(
    limit: usize,
    client: &dyn HttpClient,
) -> Result<Vec<Cs2NewsItem>, HttpFetchError> {
    let url = build_google_news_rss_url(build_cs2_league_roster_news_query());
    let xml = client.fetch_text(&url, FetchOptions::default()).await?;
    Ok(parse_cs2_rss_feed(&xml, Cs2NewsSource::GoogleNews, limit))
}

fn ambiguous_canonical(lower: &str) -> Option<&'static str> {
    CASE_SENSITIVE_AMBIGUOUS_TOKENS
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(_, v)| *v)
}

fn build_team_matchers(team_name: &str, extra_aliases: &[&str]) -> Vec<TeamTokenMatcher> {
    let mut candidates: Vec<&str> = vec![team_name];
    if let Some(known) = resolve_cs2_team(team_name) {
        candidates.push(known.display_name);
        candidates.push(known.code);
        candidates.extend_from_slice(known.aliases);
    }
    candidates.extend_from_slice(extra_aliases);

    let mut seen_needles = HashSet::new();
    let mut matchers = Vec::new();
    for raw in candidates {
        let clean = raw.trim();
        if clean.encode_utf16().count() < 2 {
            continue;
        }
        let clean_lower = clean.to_lowercase();
        if GENERIC_ALIASES.contains(&clean_lower.as_str()) {
            continue;
        }
        let canonical_ambiguous = ambiguous_canonical(&clean_lower);
        let needle = canonical_ambiguous.unwrap_or(clean);
        let dedup = needle.to_lowercase();
        if !seen_needles.insert(dedup) {
            continue;
        }
        let case_sensitive = canonical_ambiguous.is_some() || needle.encode_utf16().count() <= 3;
        matchers.push(TeamTokenMatcher {
            needle: needle.to_owned(),
            case_sensitive,
        });
    }
    matchers
}

pub fn filter_cs2_news_for_team(
    items: &[Cs2NewsItem],
    team_name: &str,
    extra_aliases: &[&str],
) -> Vec<Cs2NewsItem> {
    let matchers = if extra_aliases.is_empty() {
        let cache_key = team_name.trim().to_lowercase();
        let mut guard = TEAM_PATTERN_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cached) = guard.map.get(&cache_key).cloned() {
            guard.order.retain(|k| k != &cache_key);
            guard.order.push_back(cache_key);
            cached
        } else {
            let built = build_team_matchers(team_name, extra_aliases);
            while guard.map.len() >= MAX_TEAM_PATTERN_CACHE {
                if let Some(oldest) = guard.order.pop_front() {
                    guard.map.remove(&oldest);
                } else {
                    break;
                }
            }
            guard.order.push_back(cache_key.clone());
            guard.map.insert(cache_key, built.clone());
            built
        }
    } else {
        build_team_matchers(team_name, extra_aliases)
    };

    if matchers.is_empty() {
        return Vec::new();
    }

    items
        .iter()
        .filter(|item| matchers.iter().any(|m| m.matches(&item.headline)))
        .cloned()
        .collect()
}

pub fn is_confirmed_cs2_roster_move(headline: &str) -> bool {
    let clean = headline.trim();
    if clean.is_empty() || CS2_RUMOR_PATTERN.is_match(clean) {
        return false;
    }
    CS2_CONFIRMED_MOVE_PATTERN.is_match(clean)
}
