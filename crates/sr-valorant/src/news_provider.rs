//! Valorant Google News RSS provider matching
//! `src/providers/valorant/newsProvider.ts`.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use sr_core::domain::BoxError;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::news_batch::HasPublishedAt;
use sr_core::xml::{
    build_google_news_rss_url, hash_short, normalize_iso_timestamp, parse_rss_or_atom_entries,
};

static VALORANT_RUMOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\?|(\b(rumors?|rumours?|sources\s+say|in\s+talks|exploring|considering|could|might|tryout|leak|leaked|predicted)\b)",
    )
    .expect("valid regex")
});

static VALORANT_CONFIRMED_MOVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(official|officially|welcome|thank\s+you|signs?|signed|re-signs?|re-signed|joins?|joined|parts?\s+ways|departs?|leaves?|left|promoted|extends?|extended|contract|roster|transfer|acquired|benched|released)\b",
    )
    .expect("valid regex")
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValorantNewsItem {
    pub item_key: String,
    pub source: String,
    pub headline: String,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for ValorantNewsItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

pub fn build_valorant_google_news_query(team_name: &str) -> String {
    let clean = team_name.replace('"', "");
    let clean = clean.trim();
    format!("\"{clean}\" (\"VALORANT\" OR VCT OR \"Masters\" OR \"Champions\")")
}

pub fn build_valorant_league_roster_news_query() -> &'static str {
    r#"(VALORANT OR VCT) (official OR signs OR signed OR "re-signs" OR "re-signed" OR joins OR joined OR "parts ways" OR benched OR released OR "roster move" OR transfer)"#
}

pub fn parse_valorant_rss_feed(xml: &str, limit: usize) -> Vec<ValorantNewsItem> {
    parse_rss_or_atom_entries(xml, limit)
        .into_iter()
        .map(|entry| ValorantNewsItem {
            item_key: format!("val_gnews:{}", hash_short(&entry.id)),
            source: "google_news".to_owned(),
            headline: entry.title,
            url: entry.url,
            published_at: normalize_iso_timestamp(entry.published_raw.as_deref()),
        })
        .collect()
}

pub async fn fetch_valorant_google_news_rss(
    team_name: &str,
    limit: usize,
    client: Option<&dyn HttpClient>,
) -> Result<Vec<ValorantNewsItem>, BoxError> {
    let url = build_google_news_rss_url(&build_valorant_google_news_query(team_name));
    let xml = match client {
        Some(fetcher) => fetcher.fetch_text(&url, FetchOptions::default()).await?,
        None => {
            default_http_client()
                .fetch_text(&url, FetchOptions::default())
                .await?
        }
    };
    Ok(parse_valorant_rss_feed(&xml, limit))
}

pub async fn fetch_valorant_league_roster_news_rss(
    limit: usize,
    client: Option<&dyn HttpClient>,
) -> Result<Vec<ValorantNewsItem>, BoxError> {
    let url = build_google_news_rss_url(build_valorant_league_roster_news_query());
    let xml = match client {
        Some(fetcher) => fetcher.fetch_text(&url, FetchOptions::default()).await?,
        None => {
            default_http_client()
                .fetch_text(&url, FetchOptions::default())
                .await?
        }
    };
    Ok(parse_valorant_rss_feed(&xml, limit))
}

pub fn is_confirmed_valorant_roster_move(headline: &str) -> bool {
    let clean = headline.trim();
    if clean.is_empty() || VALORANT_RUMOR_RE.is_match(clean) {
        return false;
    }
    VALORANT_CONFIRMED_MOVE_RE.is_match(clean)
}
