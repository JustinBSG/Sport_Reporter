//! CS2 Liquipedia map artwork, team logo, and player portrait asset loader
//! backed by `sr_core::image_cache`, matching `src/providers/cs2/cs2Assets.ts`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use serde_json::Value;
use tokio::sync::watch;

use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::image_cache::{fetch_cached_image_data_uri, FetchImageDataUriOptions, ImageCache};

use crate::series_summary::Cs2SeriesSummary;

const LIQUIPEDIA_API_URL: &str = "https://liquipedia.net/counterstrike/api.php";
const LIQUIPEDIA_USER_AGENT: &str =
    "SportReporterBot/2.4 (+https://github.com/JustinBSG/Sport_Reporter)";
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PORTRAIT_URL_CACHE: usize = 120;
const MAX_TEAM_LOGO_URL_CACHE: usize = 120;
const ASSET_FETCH_TIMEOUT: Duration = Duration::from_millis(6000);
const CS2_NEGATIVE_STATUSES: &[u16] = &[403, 404];

const JS_ENCODE_URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

static WIKITEXT_IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\|\s*image\s*=[ \t]*([^\n|{}<]+)").expect("regex"));
static WIKITEXT_IMAGEDARK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\|\s*imagedark\s*=[ \t]*([^\n|{}<]+)").expect("regex"));
static HTML_COMMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("regex"));
static FILE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:file|image)\s*:").expect("regex"));

pub const CS2_MAP_LIQUIPEDIA_FILES: &[(&str, &str)] = &[
    ("dust2", "File:CS2_Dust_2_A_Site.jpg"),
    ("mirage", "File:CS2_Mirage_A_site_behind_triple.jpg"),
    ("inferno", "File:De_infernoCS2BSite.jpeg"),
    ("nuke", "File:CS2_Nuke_Outside.jpeg"),
    ("anubis", "File:CS2AnubisWater.jpg"),
    ("ancient", "File:AncientASite.jpg"),
    ("overpass", "File:CS2OverpassConnector.jpg"),
    ("vertigo", "File:CS2VertigoASite.jpeg"),
    ("train", "File:CS2_de_train.png"),
    ("cache", "File:CS2_de_cache.png"),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cs2ChartAssetBundle {
    pub team_logos: HashMap<String, String>,
    pub map_images: HashMap<String, String>,
    pub mvp_portrait: Option<String>,
}

pub fn create_empty_cs2_chart_assets() -> Cs2ChartAssetBundle {
    Cs2ChartAssetBundle::default()
}

pub fn normalize_cs2_map_key(map_name: &str) -> String {
    let cleaned: String = map_name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if cleaned == "dustii" || cleaned == "dedust2" {
        return "dust2".to_owned();
    }
    if let Some(stripped) = cleaned.strip_prefix("de") {
        if !stripped.is_empty() && CS2_MAP_LIQUIPEDIA_FILES.iter().any(|(k, _)| *k == stripped) {
            return stripped.to_owned();
        }
    }
    cleaned
}

fn extract_wikitext_image_field(wikitext: &str, re: &Regex) -> Option<String> {
    let caps = re.captures(wikitext)?;
    let raw = caps.get(1)?.as_str();
    let without_comments = HTML_COMMENT_RE.replace_all(raw, "");
    let without_prefix = FILE_PREFIX_RE.replace(&without_comments, "");
    let cleaned = without_prefix.trim();
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    if lower.contains("placeholder")
        || lower.contains("noimage")
        || lower.contains("no_image")
        || lower.ends_with(".svg")
        || lower.ends_with(".webp")
    {
        return None;
    }
    Some(cleaned.to_owned())
}

pub fn parse_liquipedia_infobox_image(wikitext: &str) -> Option<String> {
    extract_wikitext_image_field(wikitext, &WIKITEXT_IMAGE_RE)
}

pub fn parse_liquipedia_team_logo(wikitext: &str) -> Option<String> {
    // Prefer imagedark for dark/crimson broadcast logo tiles, falling back to default image.
    extract_wikitext_image_field(wikitext, &WIKITEXT_IMAGEDARK_RE)
        .or_else(|| extract_wikitext_image_field(wikitext, &WIKITEXT_IMAGE_RE))
}

fn cs2_image_options() -> FetchImageDataUriOptions {
    let mut opts = FetchImageDataUriOptions::new(LIQUIPEDIA_USER_AGENT);
    opts.max_bytes = MAX_IMAGE_BYTES;
    opts.timeout = ASSET_FETCH_TIMEOUT;
    opts.allow_webp = false;
    opts.allow_svg = true;
    opts.decode_amp = true;
    opts.negative_cache_statuses = CS2_NEGATIVE_STATUSES.to_vec();
    opts
}

async fn fetch_image_data_uri(
    raw_url: Option<&str>,
    image_cache: Option<&ImageCache>,
) -> Option<String> {
    let opts = cs2_image_options();
    match image_cache {
        Some(cache) => cache.fetch_data_uri(raw_url, &opts).await,
        None => fetch_cached_image_data_uri(raw_url, &opts).await,
    }
}

struct BoundedUrlCache {
    max_entries: usize,
    entries: HashMap<String, Option<String>>,
    order: VecDeque<String>,
}

impl BoundedUrlCache {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get_and_touch(&mut self, key: &str) -> Option<Option<String>> {
        let val = self.entries.get(key)?.clone();
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_owned());
        Some(val)
    }

    fn set(&mut self, key: String, value: Option<String>) {
        if self.entries.contains_key(&key) {
            self.order.retain(|k| k != &key);
        }
        while self.entries.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }
}

type StringInFlight = HashMap<String, watch::Receiver<Option<Option<String>>>>;
type MapUrlsInFlight = Option<watch::Receiver<Option<HashMap<String, String>>>>;

struct AssetCaches {
    map_image_urls: Option<HashMap<String, String>>,
    map_image_in_flight: MapUrlsInFlight,
    portraits: BoundedUrlCache,
    portraits_in_flight: StringInFlight,
    team_logos: BoundedUrlCache,
    team_logos_in_flight: StringInFlight,
}

static ASSET_CACHES: LazyLock<Mutex<AssetCaches>> = LazyLock::new(|| {
    Mutex::new(AssetCaches {
        map_image_urls: None,
        map_image_in_flight: None,
        portraits: BoundedUrlCache::new(MAX_PORTRAIT_URL_CACHE),
        portraits_in_flight: HashMap::new(),
        team_logos: BoundedUrlCache::new(MAX_TEAM_LOGO_URL_CACHE),
        team_logos_in_flight: HashMap::new(),
    })
});

fn is_supported_resvg_mime(mime: Option<&str>) -> bool {
    let Some(mime) = mime else {
        return true;
    };
    let clean = mime
        .split(';')
        .next()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    clean == "image/png" || clean == "image/jpeg"
}

fn encode_component(raw: &str) -> String {
    utf8_percent_encode(raw, JS_ENCODE_URI_COMPONENT_SET).to_string()
}

async fn fetch_liquipedia_json(url: &str, client: &dyn HttpClient) -> Option<Value> {
    client
        .fetch_json(
            url,
            FetchOptions::default()
                .with_timeout(ASSET_FETCH_TIMEOUT)
                .with_max_retries(1)
                .with_header("User-Agent", LIQUIPEDIA_USER_AGENT)
                .with_header("Accept-Encoding", "gzip"),
        )
        .await
        .ok()
}

fn compact_lowercase(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

async fn load_map_image_urls(client: &dyn HttpClient) -> HashMap<String, String> {
    let (rx_opt, tx_opt) = {
        let mut guard = ASSET_CACHES.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(ref map) = guard.map_image_urls {
            return map.clone();
        }
        if let Some(ref rx) = guard.map_image_in_flight {
            (Some(rx.clone()), None)
        } else {
            let (tx, rx) = watch::channel(None);
            guard.map_image_in_flight = Some(rx);
            (None, Some(tx))
        }
    };

    if let Some(mut rx) = rx_opt {
        loop {
            if let Some(val) = rx.borrow().clone() {
                return val;
            }
            if rx.changed().await.is_err() {
                return HashMap::new();
            }
        }
    }

    let tx = tx_opt.expect("leader holds sender");
    let mut file_to_map_key = HashMap::new();
    let mut all_files = Vec::with_capacity(CS2_MAP_LIQUIPEDIA_FILES.len());
    for (map_key, file_title) in CS2_MAP_LIQUIPEDIA_FILES {
        all_files.push(*file_title);
        file_to_map_key.insert(compact_lowercase(file_title), (*map_key).to_owned());
    }

    let titles = encode_component(&all_files.join("|"));
    let url = format!(
        "{LIQUIPEDIA_API_URL}?action=query&titles={titles}&prop=imageinfo&iiprop=url|mime&iiurlwidth=360&format=json"
    );
    let mut resolved = HashMap::new();
    if let Some(json) = fetch_liquipedia_json(&url, client).await {
        if let Some(pages) = json
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(Value::as_object)
        {
            for page in pages.values() {
                let Some(title) = page.get("title").and_then(Value::as_str) else {
                    continue;
                };
                // Note: Liquipedia Commons shared files return missing: "" alongside valid imageinfo.
                let Some(map_key) = file_to_map_key.get(&compact_lowercase(title)) else {
                    continue;
                };
                let Some(info) = page
                    .get("imageinfo")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                else {
                    continue;
                };
                let img_url = info
                    .get("thumburl")
                    .or_else(|| info.get("url"))
                    .and_then(Value::as_str);
                let mime = info.get("mime").and_then(Value::as_str);
                if let Some(u) = img_url {
                    if is_supported_resvg_mime(mime) {
                        resolved.insert(map_key.clone(), u.to_owned());
                    }
                }
            }
        }
    }

    {
        let mut guard = ASSET_CACHES.lock().unwrap_or_else(|p| p.into_inner());
        if !resolved.is_empty() {
            guard.map_image_urls = Some(resolved.clone());
        }
        guard.map_image_in_flight = None;
    }
    let _ = tx.send(Some(resolved.clone()));
    resolved
}

async fn fetch_liquipedia_infobox_image_url(
    page_title: &str,
    is_team_logo: bool,
    extractor: fn(&str) -> Option<String>,
    thumb_width: u32,
    client: &dyn HttpClient,
) -> Option<String> {
    let trimmed = page_title.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cache_key = trimmed.to_lowercase();

    let (hit, rx_opt, tx_opt) = {
        let mut guard = ASSET_CACHES.lock().unwrap_or_else(|p| p.into_inner());
        let cached = if is_team_logo {
            guard.team_logos.get_and_touch(&cache_key)
        } else {
            guard.portraits.get_and_touch(&cache_key)
        };
        if let Some(val) = cached {
            (Some(val), None, None)
        } else {
            let in_flight = if is_team_logo {
                &mut guard.team_logos_in_flight
            } else {
                &mut guard.portraits_in_flight
            };
            if let Some(rx) = in_flight.get(&cache_key) {
                (None, Some(rx.clone()), None)
            } else {
                let (tx, rx) = watch::channel(None);
                in_flight.insert(cache_key.clone(), rx);
                (None, None, Some(tx))
            }
        }
    };

    if let Some(val) = hit {
        return val;
    }
    if let Some(mut rx) = rx_opt {
        loop {
            if let Some(val) = rx.borrow().clone() {
                return val;
            }
            if rx.changed().await.is_err() {
                return None;
            }
        }
    }

    let tx = tx_opt.expect("leader holds sender");
    let rev_url = format!(
        "{LIQUIPEDIA_API_URL}?action=query&redirects=1&titles={}&prop=revisions&rvprop=content&rvsection=0&format=json",
        encode_component(trimmed)
    );

    let result = async {
        let rev_json = fetch_liquipedia_json(&rev_url, client).await?;
        let wikitext = rev_json
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(Value::as_object)
            .and_then(|pages| pages.values().next())
            .and_then(|p| p.get("revisions"))
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|r| r.get("*"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(filename) = extractor(wikitext) else {
            return Some(None);
        };

        let file_url = format!(
            "{LIQUIPEDIA_API_URL}?action=query&titles={}&prop=imageinfo&iiprop=url|mime&iiurlwidth={thumb_width}&format=json",
            encode_component(&format!("File:{filename}"))
        );
        let file_json = fetch_liquipedia_json(&file_url, client).await?;
        let info = file_json
            .get("query")
            .and_then(|q| q.get("pages"))
            .and_then(Value::as_object)
            .and_then(|pages| pages.values().next())
            .and_then(|p| p.get("imageinfo"))
            .and_then(Value::as_array)
            .and_then(|arr| arr.first());
        let img_url = info
            .and_then(|i| i.get("thumburl").or_else(|| i.get("url")))
            .and_then(Value::as_str);
        let mime = info.and_then(|i| i.get("mime")).and_then(Value::as_str);
        if let Some(u) = img_url {
            if is_supported_resvg_mime(mime) {
                return Some(Some(u.to_owned()));
            }
        }
        Some(None)
    }
    .await;

    {
        let mut guard = ASSET_CACHES.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(ref resolved) = result {
            if is_team_logo {
                guard.team_logos.set(cache_key.clone(), resolved.clone());
            } else {
                guard.portraits.set(cache_key.clone(), resolved.clone());
            }
        }
        if is_team_logo {
            guard.team_logos_in_flight.remove(&cache_key);
        } else {
            guard.portraits_in_flight.remove(&cache_key);
        }
    }

    let final_val = result.flatten();
    let _ = tx.send(Some(final_val.clone()));
    final_val
}

pub async fn fetch_liquipedia_cs2_player_portrait_url(ign: &str) -> Option<String> {
    fetch_liquipedia_infobox_image_url(
        ign,
        false,
        parse_liquipedia_infobox_image,
        480,
        default_http_client(),
    )
    .await
}

pub async fn fetch_liquipedia_cs2_team_logo_url(team_name: &str) -> Option<String> {
    fetch_liquipedia_infobox_image_url(
        team_name,
        true,
        parse_liquipedia_team_logo,
        240,
        default_http_client(),
    )
    .await
}

pub async fn load_cs2_chart_assets(
    series: &Cs2SeriesSummary,
    include_mvp: bool,
) -> Cs2ChartAssetBundle {
    load_cs2_chart_assets_with(series, include_mvp, default_http_client(), None).await
}

pub async fn load_cs2_chart_assets_with(
    series: &Cs2SeriesSummary,
    include_mvp: bool,
    client: &dyn HttpClient,
    image_cache: Option<&ImageCache>,
) -> Cs2ChartAssetBundle {
    let mut bundle = create_empty_cs2_chart_assets();

    let team_a_fut = async {
        let mut uri = fetch_image_data_uri(series.team_a.logo_url.as_deref(), image_cache).await;
        if uri.is_none() {
            if let Some(lp_url) = fetch_liquipedia_infobox_image_url(
                &series.team_a.name,
                true,
                parse_liquipedia_team_logo,
                240,
                client,
            )
            .await
            {
                uri = fetch_image_data_uri(Some(&lp_url), image_cache).await;
            }
        }
        uri
    };

    let team_b_fut = async {
        let mut uri = fetch_image_data_uri(series.team_b.logo_url.as_deref(), image_cache).await;
        if uri.is_none() {
            if let Some(lp_url) = fetch_liquipedia_infobox_image_url(
                &series.team_b.name,
                true,
                parse_liquipedia_team_logo,
                240,
                client,
            )
            .await
            {
                uri = fetch_image_data_uri(Some(&lp_url), image_cache).await;
            }
        }
        uri
    };

    let mut seen_keys = HashSet::new();
    let raw_map_names: Vec<&str> = match series.series_maps.as_deref() {
        Some(slots) => slots.iter().map(|s| s.map_name.as_str()).collect(),
        None => series.maps.iter().map(|m| m.map_name.as_str()).collect(),
    };
    let unique_map_keys: Vec<String> = raw_map_names
        .into_iter()
        .map(normalize_cs2_map_key)
        .filter(|k| !k.is_empty() && seen_keys.insert(k.clone()))
        .collect();

    let maps_fut = async {
        let mut out = HashMap::new();
        if unique_map_keys.is_empty() {
            return out;
        }
        let url_map = load_map_image_urls(client).await;
        for key in unique_map_keys {
            if let Some(url) = url_map.get(&key) {
                if let Some(uri) = fetch_image_data_uri(Some(url), image_cache).await {
                    out.insert(key, uri);
                }
            }
        }
        out
    };

    let mvp_fut = async {
        if !include_mvp || !series.completed {
            return None;
        }
        let mvp = series.mvp.as_ref()?;
        let url = match mvp.portrait_url.as_deref() {
            Some(u) => Some(u.to_owned()),
            None => {
                fetch_liquipedia_infobox_image_url(
                    &mvp.ign,
                    false,
                    parse_liquipedia_infobox_image,
                    480,
                    client,
                )
                .await
            }
        };
        fetch_image_data_uri(url.as_deref(), image_cache).await
    };

    let (logo_a, logo_b, map_images, mvp_portrait) =
        tokio::join!(team_a_fut, team_b_fut, maps_fut, mvp_fut);

    if let Some(uri) = logo_a {
        bundle
            .team_logos
            .insert(series.team_a.id.clone(), uri.clone());
        bundle.team_logos.insert(series.team_a.code.clone(), uri);
    }
    if let Some(uri) = logo_b {
        bundle
            .team_logos
            .insert(series.team_b.id.clone(), uri.clone());
        bundle.team_logos.insert(series.team_b.code.clone(), uri);
    }
    bundle.map_images = map_images;
    bundle.mvp_portrait = mvp_portrait;
    bundle
}
