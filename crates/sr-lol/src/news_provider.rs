//! Google News RSS parser and confirmed roster-move filter matching
//! `src/providers/lol/newsProvider.ts`.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::http::{fetch_text, FetchOptions, HttpFetchError};
use sr_core::news_batch::HasPublishedAt;
use sr_core::xml::{
    build_google_news_rss_url, hash_short, normalize_iso_timestamp, parse_rss_or_atom_entries,
};

static LOL_RUMOR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\?|(\b(rumors?|rumours?|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted)\b)",
    )
    .expect("valid regex")
});

static LOL_CONFIRMED_MOVE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|promoted|extends?|extended|contract|roster|transfer|acquired)\b",
    )
    .expect("valid regex")
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolNewsItem {
    pub item_key: String,
    pub source: String,
    pub headline: String,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for LolNewsItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

pub fn build_lol_google_news_query(team_name: &str) -> String {
    let clean = team_name.replace('"', "").trim().to_owned();
    format!("\"{clean}\" (\"League of Legends\" OR LCK OR LPL OR LEC OR LCS OR Worlds OR MSI)")
}

pub fn build_lol_league_roster_news_query() -> &'static str {
    "(\"League of Legends\" OR LCK OR LPL OR LEC OR LCS OR LTA OR LCP) (official OR signs OR signed OR \"re-signs\" OR \"re-signed\" OR joins OR joined OR \"parts ways\" OR \"contract extension\" OR \"roster move\" OR transfer)"
}

pub fn parse_lol_rss_feed(xml: &str, limit: usize) -> Vec<LolNewsItem> {
    parse_rss_or_atom_entries(xml, limit)
        .into_iter()
        .map(|entry| LolNewsItem {
            item_key: format!("lol_gnews:{}", hash_short(&entry.id)),
            source: "google_news".to_owned(),
            headline: entry.title,
            url: entry.url,
            published_at: normalize_iso_timestamp(entry.published_raw.as_deref()),
        })
        .collect()
}

pub async fn fetch_lol_google_news_rss(
    team_name: &str,
    limit: usize,
) -> Result<Vec<LolNewsItem>, HttpFetchError> {
    let url = build_google_news_rss_url(&build_lol_google_news_query(team_name));
    let xml = fetch_text(&url, FetchOptions::default()).await?;
    Ok(parse_lol_rss_feed(&xml, limit))
}

pub async fn fetch_lol_league_roster_news_rss(
    limit: usize,
) -> Result<Vec<LolNewsItem>, HttpFetchError> {
    let url = build_google_news_rss_url(build_lol_league_roster_news_query());
    let xml = fetch_text(&url, FetchOptions::default()).await?;
    Ok(parse_lol_rss_feed(&xml, limit))
}

pub fn is_confirmed_lol_roster_move(headline: &str) -> bool {
    let clean = headline.trim();
    if clean.is_empty() || LOL_RUMOR_PATTERN.is_match(clean) {
        return false;
    }
    LOL_CONFIRMED_MOVE_PATTERN.is_match(clean)
}
