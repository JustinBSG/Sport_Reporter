//! Valorant chart asset bundle loader using `sr_core::image_cache` matching
//! `src/providers/valorant/valorantAssets.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use serde::Deserialize;
use sr_core::http::{default_http_client, FetchOptions, HttpClient};
use sr_core::image_cache::{fetch_cached_image_data_uri, FetchImageDataUriOptions};
use sr_render::svg_to_png_direct;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use crate::series_summary::{
    compute_valorant_map_mvp, fetch_vlr_player_portrait_url, ValorantPlayerMapStat,
    ValorantSeriesSummary,
};

const VALORANT_API_AGENTS_URL: &str = "https://valorant-api.com/v1/agents?isPlayableCharacter=true";
const VALORANT_API_MAPS_URL: &str = "https://valorant-api.com/v1/maps";
const VALORANT_ASSET_USER_AGENT: &str =
    "SportReporterBot/2.3 (+https://github.com/JustinBSG/Sport_Reporter)";
const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_MAP_SPLASH_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;
const ASSET_FETCH_TIMEOUT: Duration = Duration::from_millis(6000);

#[derive(Debug, Clone)]
struct ValorantApiMeta {
    agent_icons: HashMap<String, String>,
    agent_portraits: HashMap<String, String>,
    map_splashes: HashMap<String, String>,
}

static CACHED_META: LazyLock<Mutex<Option<ValorantApiMeta>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Debug, Clone, Default)]
pub struct ValorantChartAssetBundle {
    pub team_logos: HashMap<String, String>,
    pub agent_icons: HashMap<String, String>,
    pub agent_portraits: HashMap<String, String>,
    pub map_splashes: HashMap<String, String>,
    pub mvp_portrait: Option<String>,
    pub map_mvp_portraits: HashMap<u32, String>,
}

pub fn create_empty_valorant_chart_assets() -> ValorantChartAssetBundle {
    ValorantChartAssetBundle::default()
}

#[derive(Clone, Default)]
pub struct LoadValorantChartAssetsOptions {
    pub map_number: Option<u32>,
    pub include_mvp: bool,
    pub include_map_mvp: bool,
    pub vlr_client: Option<Arc<dyn HttpClient>>,
}

#[derive(Debug, Deserialize)]
struct AgentsApiResponse {
    #[serde(default)]
    data: Vec<AgentApiItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentApiItem {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    display_icon: Option<String>,
    #[serde(default)]
    display_icon_small: Option<String>,
    #[serde(default)]
    full_portrait: Option<String>,
    #[serde(default)]
    full_portrait_v2: Option<String>,
    #[serde(default)]
    bust_portrait: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MapsApiResponse {
    #[serde(default)]
    data: Vec<MapApiItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MapApiItem {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    splash: Option<String>,
    #[serde(default)]
    list_view_icon_tall: Option<String>,
    #[serde(default)]
    list_view_icon: Option<String>,
}

pub(crate) fn normalize_lookup(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn downscale_map_splash_png(raw_data_uri: &str) -> Option<Vec<u8>> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="650"><image href="{raw_data_uri}" x="0" y="0" width="256" height="650" preserveAspectRatio="xMidYMid slice"/></svg>"#
    );
    svg_to_png_direct(&svg).ok()
}

async fn fetch_image_data_uri(
    raw_url: Option<&str>,
    max_download_bytes: usize,
    vertical_map_crop: bool,
) -> Option<String> {
    let mut opts = FetchImageDataUriOptions::new(VALORANT_ASSET_USER_AGENT);
    opts.max_bytes = max_download_bytes;
    opts.timeout = ASSET_FETCH_TIMEOUT;
    opts.allow_webp = true;
    if vertical_map_crop {
        opts.cache_key_suffix = Some(":vmap".to_owned());
        opts.transform = Some(Arc::new(|raw_uri: String| {
            match downscale_map_splash_png(&raw_uri) {
                Some(png) => format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png)),
                None => raw_uri,
            }
        }));
    }
    fetch_cached_image_data_uri(raw_url, &opts).await
}

fn find_top_valorant_player(players: &[ValorantPlayerMapStat]) -> Option<&ValorantPlayerMapStat> {
    let mut best: Option<&ValorantPlayerMapStat> = None;
    for player in players {
        let replace = match best {
            None => true,
            Some(prev) => {
                player.acs > prev.acs
                    || (player.acs == prev.acs
                        && player.rating.unwrap_or(0.0) > prev.rating.unwrap_or(0.0))
                    || (player.acs == prev.acs
                        && player.rating.unwrap_or(0.0) == prev.rating.unwrap_or(0.0)
                        && player.kills > prev.kills)
            }
        };
        if replace {
            best = Some(player);
        }
    }
    best
}

async fn load_valorant_api_meta() -> Option<ValorantApiMeta> {
    let mut guard = CACHED_META.lock().await;
    if let Some(ref cached) = *guard {
        return Some(cached.clone());
    }

    let client = default_http_client();
    let agents_opts = FetchOptions::default().with_timeout(ASSET_FETCH_TIMEOUT);
    let maps_opts = FetchOptions::default().with_timeout(ASSET_FETCH_TIMEOUT);
    let (agents_res, maps_res) = tokio::join!(
        client.fetch_json(VALORANT_API_AGENTS_URL, agents_opts),
        client.fetch_json(VALORANT_API_MAPS_URL, maps_opts)
    );

    let mut agent_icons = HashMap::new();
    let mut agent_portraits = HashMap::new();
    let mut map_splashes = HashMap::new();

    if let Ok(raw) = agents_res {
        if let Ok(parsed) = serde_json::from_value::<AgentsApiResponse>(raw) {
            for agent in parsed.data {
                let Some(display_name) = agent.display_name else {
                    continue;
                };
                let key = normalize_lookup(&display_name);
                if let Some(icon) = agent.display_icon.or(agent.display_icon_small) {
                    agent_icons.insert(key.clone(), icon);
                }
                if let Some(portrait) = agent
                    .full_portrait
                    .or(agent.full_portrait_v2)
                    .or(agent.bust_portrait)
                {
                    agent_portraits.insert(key, portrait);
                }
            }
        }
    }

    if let Ok(raw) = maps_res {
        if let Ok(parsed) = serde_json::from_value::<MapsApiResponse>(raw) {
            for map in parsed.data {
                let img = map
                    .splash
                    .or(map.list_view_icon_tall)
                    .or(map.list_view_icon);
                if let (Some(display_name), Some(img)) = (map.display_name, img) {
                    map_splashes.insert(normalize_lookup(&display_name), img);
                }
            }
        }
    }

    if agent_icons.is_empty() && map_splashes.is_empty() {
        return None;
    }

    let meta = ValorantApiMeta {
        agent_icons,
        agent_portraits,
        map_splashes,
    };
    *guard = Some(meta.clone());
    Some(meta)
}

enum AssetJobResult {
    TeamLogo {
        id: String,
        code: String,
        uri: String,
    },
    AgentIcon {
        key: String,
        uri: String,
    },
    AgentPortrait {
        key: String,
        uri: String,
    },
    MapSplash {
        key: String,
        uri: String,
    },
    MvpPortrait {
        uri: String,
    },
    MapMvpPortrait {
        map_number: u32,
        uri: String,
    },
}

pub async fn load_valorant_chart_assets(
    series: &ValorantSeriesSummary,
    options: &LoadValorantChartAssetsOptions,
) -> ValorantChartAssetBundle {
    let mut bundle = create_empty_valorant_chart_assets();
    let meta = load_valorant_api_meta().await;
    let mut jobs: JoinSet<Option<AssetJobResult>> = JoinSet::new();

    for team in [&series.team_a, &series.team_b] {
        if let Some(logo_url) = team.logo_url.clone() {
            let id = team.id.clone();
            let code = team.code.clone();
            jobs.spawn(async move {
                fetch_image_data_uri(Some(&logo_url), MAX_IMAGE_BYTES, false)
                    .await
                    .map(|uri| AssetJobResult::TeamLogo { id, code, uri })
            });
        }
    }

    let mut seen_agents = HashSet::new();
    let mut seen_agent_portraits = HashSet::new();
    let mut seen_maps = HashSet::new();

    let queue_agent_portrait = |jobs: &mut JoinSet<Option<AssetJobResult>>,
                                seen: &mut HashSet<String>,
                                meta: Option<&ValorantApiMeta>,
                                agent_name: &str| {
        let key = normalize_lookup(agent_name);
        if key.is_empty() || !seen.insert(key.clone()) {
            return;
        }
        if let Some(url) = meta.and_then(|m| m.agent_portraits.get(&key)).cloned() {
            jobs.spawn(async move {
                fetch_image_data_uri(Some(&url), MAX_IMAGE_BYTES, false)
                    .await
                    .map(|uri| AssetJobResult::AgentPortrait { key, uri })
            });
        }
    };

    let queue_agent_icon = |jobs: &mut JoinSet<Option<AssetJobResult>>,
                            seen: &mut HashSet<String>,
                            meta: Option<&ValorantApiMeta>,
                            agent_name: &str| {
        let key = normalize_lookup(agent_name);
        if key.is_empty() || !seen.insert(key.clone()) {
            return;
        }
        if let Some(url) = meta.and_then(|m| m.agent_icons.get(&key)).cloned() {
            jobs.spawn(async move {
                fetch_image_data_uri(Some(&url), MAX_IMAGE_BYTES, false)
                    .await
                    .map(|uri| AssetJobResult::AgentIcon { key, uri })
            });
        }
    };

    for map in series
        .maps
        .iter()
        .filter(|m| options.map_number.is_none_or(|num| m.map_number == num))
    {
        let map_key = normalize_lookup(&map.map_name);
        if !map_key.is_empty() && seen_maps.insert(map_key.clone()) {
            if let Some(url) = meta
                .as_ref()
                .and_then(|m| m.map_splashes.get(&map_key))
                .cloned()
            {
                jobs.spawn(async move {
                    fetch_image_data_uri(Some(&url), MAX_MAP_SPLASH_DOWNLOAD_BYTES, true)
                        .await
                        .map(|uri| AssetJobResult::MapSplash { key: map_key, uri })
                });
            }
        }

        if let Some(top_a) = find_top_valorant_player(&map.team_a_players) {
            queue_agent_portrait(
                &mut jobs,
                &mut seen_agent_portraits,
                meta.as_ref(),
                &top_a.agent,
            );
        }
        if let Some(top_b) = find_top_valorant_player(&map.team_b_players) {
            queue_agent_portrait(
                &mut jobs,
                &mut seen_agent_portraits,
                meta.as_ref(),
                &top_b.agent,
            );
        }
        for player in map.team_a_players.iter().chain(map.team_b_players.iter()) {
            queue_agent_icon(&mut jobs, &mut seen_agents, meta.as_ref(), &player.agent);
        }
    }

    if options.include_mvp && series.completed {
        if let Some(mvp) = series.mvp.as_ref() {
            queue_agent_portrait(
                &mut jobs,
                &mut seen_agent_portraits,
                meta.as_ref(),
                &mvp.primary_agent,
            );
            if let Some(portrait_url) = mvp.portrait_url.clone() {
                jobs.spawn(async move {
                    fetch_image_data_uri(Some(&portrait_url), MAX_IMAGE_BYTES, false)
                        .await
                        .map(|uri| AssetJobResult::MvpPortrait { uri })
                });
            }
        }
    }

    if options.include_map_mvp {
        if let Some(map_number) = options.map_number {
            if let Some(target_map) = series.maps.iter().find(|m| m.map_number == map_number) {
                if let Some(map_mvp) =
                    compute_valorant_map_mvp(target_map, &series.team_a, &series.team_b, None)
                {
                    queue_agent_portrait(
                        &mut jobs,
                        &mut seen_agent_portraits,
                        meta.as_ref(),
                        &map_mvp.agent,
                    );
                    let reused_portrait = series.mvp.as_ref().and_then(|mvp| {
                        mvp.ign
                            .eq_ignore_ascii_case(&map_mvp.ign)
                            .then(|| mvp.portrait_url.clone())
                            .flatten()
                    });
                    let profile_path = map_mvp.vlr_profile_path.clone();
                    let vlr_client = options.vlr_client.clone();
                    let num = target_map.map_number;
                    jobs.spawn(async move {
                        let url = match reused_portrait {
                            Some(url) => Some(url),
                            None => {
                                fetch_vlr_player_portrait_url(
                                    profile_path.as_deref(),
                                    vlr_client.as_deref(),
                                )
                                .await
                            }
                        };
                        fetch_image_data_uri(url.as_deref(), MAX_IMAGE_BYTES, false)
                            .await
                            .map(|uri| AssetJobResult::MapMvpPortrait {
                                map_number: num,
                                uri,
                            })
                    });
                }
            }
        }
    }

    while let Some(joined) = jobs.join_next().await {
        if let Ok(Some(result)) = joined {
            match result {
                AssetJobResult::TeamLogo { id, code, uri } => {
                    bundle.team_logos.insert(id, uri.clone());
                    bundle.team_logos.insert(code, uri);
                }
                AssetJobResult::AgentIcon { key, uri } => {
                    bundle.agent_icons.insert(key, uri);
                }
                AssetJobResult::AgentPortrait { key, uri } => {
                    bundle.agent_portraits.insert(key, uri);
                }
                AssetJobResult::MapSplash { key, uri } => {
                    bundle.map_splashes.insert(key, uri);
                }
                AssetJobResult::MvpPortrait { uri } => {
                    bundle.mvp_portrait = Some(uri);
                }
                AssetJobResult::MapMvpPortrait { map_number, uri } => {
                    bundle.map_mvp_portraits.insert(map_number, uri);
                }
            }
        }
    }

    bundle
}
