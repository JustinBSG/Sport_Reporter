//! Data Dragon metadata and cached LoL image asset loader matching `src/providers/lol/lolAssets.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use serde::Deserialize;
use sr_core::image_cache::{
    fetch_cached_image_data_uri, normalize_image_asset_url, FetchImageDataUriOptions,
};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use crate::champion_names_zh_tw::{normalize_champion_lookup_key, register_champion_zh_tw};
use crate::lol_series_summary::LolSeriesSummary;
use crate::riot_provider::encode_uri_component;

const DDRAGON_VERSIONS_URL: &str = "https://ddragon.leagueoflegends.com/api/versions.json";
const FALLBACK_DDRAGON_VERSION: &str = "16.24.1";
const LOL_ASSET_USER_AGENT: &str =
    "SportReporterBot/0.2 (+https://github.com/JustinBSG/Sport_Reporter)";
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const ASSET_FETCH_TIMEOUT: Duration = Duration::from_millis(6000);

const MANUAL_CHAMPION_KEY_MAP: &[(&str, &str)] = &[
    ("wukong", "MonkeyKing"),
    ("renataglasc", "Renata"),
    ("nunuwillump", "Nunu"),
    ("drmundo", "DrMundo"),
    ("jarvaniv", "JarvanIV"),
    ("leesin", "LeeSin"),
    ("masteryi", "MasterYi"),
    ("missfortune", "MissFortune"),
    ("tahmkench", "TahmKench"),
    ("twistedfate", "TwistedFate"),
    ("xinzhao", "XinZhao"),
    ("aurelionsol", "AurelionSol"),
    ("ksante", "KSante"),
    ("kogmaw", "KogMaw"),
    ("reksai", "RekSai"),
    ("khazix", "Khazix"),
    ("velkoz", "Velkoz"),
    ("chogath", "Chogath"),
    ("kaisa", "Kaisa"),
    ("leblanc", "Leblanc"),
    ("belveth", "Belveth"),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LolChartAssetBundle {
    pub champion_icons: HashMap<String, String>,
    pub champion_splashes: HashMap<String, String>,
    pub team_logos: HashMap<String, String>,
    pub player_portrait_data_uri: Option<String>,
}

pub fn create_empty_lol_chart_assets() -> LolChartAssetBundle {
    LolChartAssetBundle::default()
}

pub fn normalize_asset_url(raw_url: Option<&str>) -> Option<String> {
    normalize_image_asset_url(raw_url, false, true)
}

#[derive(Clone)]
struct DdragonMeta {
    version: String,
    champion_key_by_norm: HashMap<String, String>,
}

static DDRAGON_META_CACHE: LazyLock<Mutex<Option<DdragonMeta>>> =
    LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Deserialize)]
struct DdragonChampionEntry {
    id: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DdragonChampionFile {
    data: Option<HashMap<String, DdragonChampionEntry>>,
}

fn lol_image_options() -> FetchImageDataUriOptions {
    let mut opts = FetchImageDataUriOptions::new(LOL_ASSET_USER_AGENT);
    opts.max_bytes = MAX_IMAGE_BYTES;
    opts.timeout = ASSET_FETCH_TIMEOUT;
    opts.allow_webp = true;
    opts.allow_any_image_header = true;
    opts.allow_non_http_url = true;
    opts
}

async fn fetch_image_data_uri(raw_url: &str) -> Option<String> {
    let opts = lol_image_options();
    fetch_cached_image_data_uri(Some(raw_url), &opts).await
}

async fn get_ddragon_metadata() -> DdragonMeta {
    let mut guard = DDRAGON_META_CACHE.lock().await;
    if let Some(ref meta) = *guard {
        return meta.clone();
    }

    let mut version = FALLBACK_DDRAGON_VERSION.to_owned();
    let mut champion_key_by_norm = HashMap::new();

    if let Ok(client) = reqwest::Client::builder()
        .timeout(ASSET_FETCH_TIMEOUT)
        .user_agent(LOL_ASSET_USER_AGENT)
        .build()
    {
        if let Ok(ver_res) = client.get(DDRAGON_VERSIONS_URL).send().await {
            if ver_res.status().is_success() {
                if let Ok(versions) = ver_res.json::<Vec<String>>().await {
                    if let Some(first) = versions.first() {
                        version = first.clone();
                    }
                }
            }
        }

        let en_url =
            format!("https://ddragon.leagueoflegends.com/cdn/{version}/data/en_US/champion.json");
        let tw_url =
            format!("https://ddragon.leagueoflegends.com/cdn/{version}/data/zh_TW/champion.json");
        let (en_res, tw_res) = tokio::join!(client.get(&en_url).send(), client.get(&tw_url).send());

        let mut tw_data: HashMap<String, DdragonChampionEntry> = HashMap::new();
        if let Ok(resp) = tw_res {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<DdragonChampionFile>().await {
                    tw_data = parsed.data.unwrap_or_default();
                }
            }
        }

        if let Ok(resp) = en_res {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<DdragonChampionFile>().await {
                    for entry in parsed.data.unwrap_or_default().into_values() {
                        if let Some(id) = entry.id {
                            champion_key_by_norm
                                .insert(normalize_champion_lookup_key(&id), id.clone());
                            if let Some(ref name) = entry.name {
                                champion_key_by_norm
                                    .insert(normalize_champion_lookup_key(name), id.clone());
                            }
                            if let Some(tw_name) = tw_data.get(&id).and_then(|e| e.name.as_deref())
                            {
                                register_champion_zh_tw(&id, tw_name);
                                if let Some(ref name) = entry.name {
                                    register_champion_zh_tw(name, tw_name);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let meta = DdragonMeta {
        version,
        champion_key_by_norm,
    };
    *guard = Some(meta.clone());
    meta
}

pub fn resolve_ddragon_champion_key(
    champion_name: &str,
    champion_key_by_norm: Option<&HashMap<String, String>>,
) -> String {
    let norm = normalize_champion_lookup_key(champion_name);
    if let Some(map) = champion_key_by_norm {
        if let Some(from_ddragon) = map.get(&norm) {
            return from_ddragon.clone();
        }
    }
    if let Some((_, from_manual)) = MANUAL_CHAMPION_KEY_MAP.iter().find(|(k, _)| *k == norm) {
        return (*from_manual).to_owned();
    }

    champion_name
        .trim()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct LoadLolChartAssetsOptions {
    pub game_number: Option<i64>,
    pub include_mvp: bool,
    pub offline: bool,
}

enum AssetTaskResult {
    Icon(String, String),
    Splash(String, String),
    Logo(String, String),
    Portrait(String),
}

pub async fn load_lol_chart_assets(
    series: &LolSeriesSummary,
    options: &LoadLolChartAssetsOptions,
) -> LolChartAssetBundle {
    let mut bundle = create_empty_lol_chart_assets();
    if options.offline {
        return bundle;
    }

    let meta = get_ddragon_metadata().await;
    let target_games: Vec<_> = match options.game_number {
        Some(num) => series
            .games
            .iter()
            .filter(|g| g.game_number == num)
            .collect(),
        None => series.games.iter().collect(),
    };

    let mut icon_champions = HashSet::new();
    let mut splash_champions = HashSet::new();
    let mut team_logo_jobs: HashMap<String, String> = HashMap::new();

    if let Some(ref logo_url) = series.team_a.logo_url {
        team_logo_jobs.insert(series.team_a.code.clone(), logo_url.clone());
    }
    if let Some(ref logo_url) = series.team_b.logo_url {
        team_logo_jobs.insert(series.team_b.code.clone(), logo_url.clone());
    }

    for game in target_games {
        for champ in &game.blue_team.bans {
            if !champ.is_empty() {
                icon_champions.insert(champ.clone());
            }
        }
        for champ in &game.red_team.bans {
            if !champ.is_empty() {
                icon_champions.insert(champ.clone());
            }
        }
        for player in &game.blue_team.players {
            if !player.champion.is_empty() {
                icon_champions.insert(player.champion.clone());
            }
        }
        for player in &game.red_team.players {
            if !player.champion.is_empty() {
                icon_champions.insert(player.champion.clone());
            }
        }
        if let Some(ref logo_url) = game.blue_team.logo_url {
            team_logo_jobs.insert(game.blue_team.code.clone(), logo_url.clone());
        }
        if let Some(ref logo_url) = game.red_team.logo_url {
            team_logo_jobs.insert(game.red_team.code.clone(), logo_url.clone());
        }
    }

    if options.include_mvp {
        if let Some(ref mvp) = series.mvp {
            for highlight in &mvp.games {
                if !highlight.champion.is_empty() {
                    splash_champions.insert(highlight.champion.clone());
                }
            }
        }
    }

    let mut tasks = JoinSet::new();

    for champ in icon_champions {
        let key = resolve_ddragon_champion_key(&champ, Some(&meta.champion_key_by_norm));
        let url = format!(
            "https://ddragon.leagueoflegends.com/cdn/{}/img/champion/{}.png",
            meta.version,
            encode_uri_component(&key)
        );
        tasks.spawn(async move {
            fetch_image_data_uri(&url)
                .await
                .map(|uri| AssetTaskResult::Icon(champ, uri))
        });
    }

    for champ in splash_champions {
        let key = resolve_ddragon_champion_key(&champ, Some(&meta.champion_key_by_norm));
        let url = format!(
            "https://ddragon.leagueoflegends.com/cdn/img/champion/splash/{}_0.jpg",
            encode_uri_component(&key)
        );
        tasks.spawn(async move {
            fetch_image_data_uri(&url)
                .await
                .map(|uri| AssetTaskResult::Splash(champ, uri))
        });
    }

    for (code, url) in team_logo_jobs {
        tasks.spawn(async move {
            fetch_image_data_uri(&url)
                .await
                .map(|uri| AssetTaskResult::Logo(code, uri))
        });
    }

    if options.include_mvp {
        if let Some(portrait_url) = series.mvp.as_ref().and_then(|m| m.player_image_url.clone()) {
            tasks.spawn(async move {
                fetch_image_data_uri(&portrait_url)
                    .await
                    .map(AssetTaskResult::Portrait)
            });
        }
    }

    while let Some(res) = tasks.join_next().await {
        if let Ok(Some(item)) = res {
            match item {
                AssetTaskResult::Icon(champ, uri) => {
                    bundle.champion_icons.insert(champ, uri);
                }
                AssetTaskResult::Splash(champ, uri) => {
                    bundle.champion_splashes.insert(champ, uri);
                }
                AssetTaskResult::Logo(code, uri) => {
                    bundle.team_logos.insert(code, uri);
                }
                AssetTaskResult::Portrait(uri) => {
                    bundle.player_portrait_data_uri = Some(uri);
                }
            }
        }
    }

    bundle
}
