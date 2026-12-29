//! EPL news, confirmed transfers, and Google News RSS provider matching
//! `src/providers/epl/newsProvider.ts`.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sr_core::domain::BoxError;
use sr_core::news_batch::HasPublishedAt;
use sr_core::xml::{
    build_google_news_rss_url, hash_short, normalize_iso_timestamp, parse_rss_or_atom_entries,
};

use crate::provider::{
    default_json_fetcher, default_text_fetcher, encode_uri_component, JsonFetcher, TextFetcher,
};

const EPL_NEWS_URL: &str = "https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/news";

static EPL_RUMOR_OR_NON_FACT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\?|(\b(rumors?|rumours?|gossip|transfer\s+talk|linked\s+with|interested\s+in|monitoring|exploring|targeting|eyeing|considering|could|might|may|would|reportedly\s+in\s+talks|power\s+rankings)\b)",
    )
    .expect("valid regex")
});

static EPL_CONFIRMED_TRANSFER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(official|officially|signs?|signed|signing|re-signs?|re-signed|joins?|joined|completes?\s+(?:move|signing|transfer|loan)|loan\s+deal|contract\s+extension|extends?|extended|agrees?\s+to|agreed\s+to|appointed|named\s+manager|sacked|departs?|released|unveiled|welcome)\b",
    )
    .expect("valid regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EplNewsSource {
    Espn,
    EspnTransfer,
    GoogleNews,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EplNewsItem {
    pub item_key: String,
    pub source: EplNewsSource,
    pub headline: String,
    pub url: Option<String>,
    pub published_at: String,
}

impl HasPublishedAt for EplNewsItem {
    fn published_at(&self) -> &str {
        &self.published_at
    }
}

fn read_espn_articles(raw: &Value) -> Result<&[Value], BoxError> {
    let Some(obj) = raw.as_object() else {
        return Err(
            "Invalid ESPN EPL payload: expected object containing \"articles\""
                .to_owned()
                .into(),
        );
    };
    match obj.get("articles") {
        None => Ok(&[]),
        Some(Value::Array(list)) => Ok(list.as_slice()),
        Some(_) => Err(
            "Invalid ESPN EPL payload: expected \"articles\" to be an array"
                .to_owned()
                .into(),
        ),
    }
}

fn read_web_href(article: &Map<String, Value>) -> Option<String> {
    article
        .get("links")
        .and_then(Value::as_object)
        .and_then(|links| links.get("web"))
        .and_then(Value::as_object)
        .and_then(|web| web.get("href"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn read_stable_id(article: &Map<String, Value>, fallback_text: &str) -> String {
    if let Some(id_val) = article.get("id") {
        if let Some(s) = id_val.as_str() {
            return s.to_owned();
        }
        if let Some(n) = id_val.as_i64() {
            return n.to_string();
        }
        if let Some(n) = id_val.as_u64() {
            return n.to_string();
        }
        if let Some(n) = id_val.as_f64() {
            return crate::schemas::format_js_number(n);
        }
    }
    if let Some(dsi) = article.get("dataSourceIdentifier").and_then(Value::as_str) {
        return dsi.to_owned();
    }
    hash_short(fallback_text)
}

pub fn is_confirmed_epl_transfer_headline(headline: &str) -> bool {
    let clean = headline.trim();
    if clean.is_empty() || EPL_RUMOR_OR_NON_FACT_RE.is_match(clean) {
        return false;
    }
    EPL_CONFIRMED_TRANSFER_RE.is_match(clean)
}

pub fn parse_epl_team_news(team_id: &str, raw: &Value) -> Result<Vec<EplNewsItem>, BoxError> {
    let articles = read_espn_articles(raw)?;
    let mut items = Vec::with_capacity(articles.len());
    for entry in articles {
        let Some(article) = entry.as_object() else {
            return Err("Invalid ESPN EPL article entry".to_owned().into());
        };
        let (Some(headline), Some(published)) = (
            article.get("headline").and_then(Value::as_str),
            article.get("published").and_then(Value::as_str),
        ) else {
            return Err("Invalid ESPN EPL article entry".to_owned().into());
        };
        let stable_id = read_stable_id(article, headline);
        items.push(EplNewsItem {
            item_key: format!("epl_news:{team_id}:{stable_id}"),
            source: EplNewsSource::Espn,
            headline: headline.trim().to_owned(),
            url: read_web_href(article),
            published_at: normalize_iso_timestamp(Some(published)),
        });
    }
    Ok(items)
}

pub async fn fetch_epl_team_news(
    team_id: &str,
    limit: usize,
    fetcher: Option<JsonFetcher>,
) -> Result<Vec<EplNewsItem>, BoxError> {
    let f = fetcher.unwrap_or_else(default_json_fetcher);
    let url = format!(
        "{EPL_NEWS_URL}?team={}&limit={limit}",
        encode_uri_component(team_id)
    );
    let raw = f(url).await?;
    parse_epl_team_news(team_id, &raw)
}

pub fn parse_epl_confirmed_transfers(raw: &Value) -> Result<Vec<EplNewsItem>, BoxError> {
    let articles = read_espn_articles(raw)?;
    let mut items = Vec::new();
    for entry in articles {
        let Some(article) = entry.as_object() else {
            return Err("Invalid ESPN EPL article entry".to_owned().into());
        };
        let (Some(raw_headline), Some(published)) = (
            article.get("headline").and_then(Value::as_str),
            article.get("published").and_then(Value::as_str),
        ) else {
            return Err("Invalid ESPN EPL article entry".to_owned().into());
        };
        let article_type = article
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if !article_type.is_empty() && article_type != "HeadlineNews" && article_type != "Story" {
            continue;
        }
        let headline = raw_headline.trim();
        if !is_confirmed_epl_transfer_headline(headline) {
            continue;
        }
        let stable_id = read_stable_id(article, headline);
        items.push(EplNewsItem {
            item_key: format!("epl_transfer:{stable_id}"),
            source: EplNewsSource::EspnTransfer,
            headline: headline.to_owned(),
            url: read_web_href(article),
            published_at: normalize_iso_timestamp(Some(published)),
        });
    }
    Ok(items)
}

pub async fn fetch_epl_confirmed_transfers(
    limit: usize,
    fetcher: Option<JsonFetcher>,
) -> Result<Vec<EplNewsItem>, BoxError> {
    let f = fetcher.unwrap_or_else(default_json_fetcher);
    let url = format!("{EPL_NEWS_URL}?limit={limit}");
    let raw = f(url).await?;
    parse_epl_confirmed_transfers(&raw)
}

pub fn parse_epl_rss_feed(xml: &str, limit: usize) -> Vec<EplNewsItem> {
    parse_rss_or_atom_entries(xml, limit)
        .into_iter()
        .map(|entry| EplNewsItem {
            item_key: format!("epl_gnews:{}", hash_short(&entry.id)),
            source: EplNewsSource::GoogleNews,
            headline: entry.title,
            url: entry.url,
            published_at: normalize_iso_timestamp(entry.published_raw.as_deref()),
        })
        .collect()
}

pub fn build_epl_google_news_query(team_name: &str) -> String {
    let clean = team_name.replace('"', "");
    let clean = clean.trim();
    format!(
        "\"{clean}\" (\"Premier League\" OR \"Champions League\" OR \"FA Cup\" OR \"Carabao Cup\")"
    )
}

pub fn build_epl_league_transfer_news_query() -> &'static str {
    "\"Premier League\" (transfer OR signing OR signed OR \"signs\" OR \"joins\" OR \"loan deal\" OR \"contract extension\" OR \"official\")"
}

pub async fn fetch_epl_google_news_rss(
    team_name: &str,
    limit: usize,
    fetcher: Option<TextFetcher>,
) -> Result<Vec<EplNewsItem>, BoxError> {
    let f = fetcher.unwrap_or_else(default_text_fetcher);
    let url = build_google_news_rss_url(&build_epl_google_news_query(team_name));
    let xml = f(url).await?;
    Ok(parse_epl_rss_feed(&xml, limit))
}

pub async fn fetch_epl_league_transfer_news_rss(
    limit: usize,
    fetcher: Option<TextFetcher>,
) -> Result<Vec<EplNewsItem>, BoxError> {
    let f = fetcher.unwrap_or_else(default_text_fetcher);
    let url = build_google_news_rss_url(build_epl_league_transfer_news_query());
    let xml = f(url).await?;
    Ok(parse_epl_rss_feed(&xml, limit))
}
