//! CS2 Esports providers (Dust2.us, Liquipedia, hybrid failover, Valve VRS standings, RSS news),
//! series summary parser, embed formatter, news/roster digest runner, and PGL broadcast charts.

pub mod assets;
pub mod charts;
pub mod dust2_provider;
pub mod hybrid_provider;
pub mod liquipedia_provider;
pub mod news_digest;
pub mod news_provider;
pub mod series_formatter;
pub mod series_summary;
pub mod standings;
pub mod team_mapper;

pub use assets::{
    create_empty_cs2_chart_assets, fetch_liquipedia_cs2_player_portrait_url,
    fetch_liquipedia_cs2_team_logo_url, load_cs2_chart_assets, load_cs2_chart_assets_with,
    normalize_cs2_map_key, parse_liquipedia_infobox_image, parse_liquipedia_team_logo,
    Cs2ChartAssetBundle, CS2_MAP_LIQUIPEDIA_FILES,
};
pub use charts::{
    build_cs2_map_data_chart_svg, build_cs2_series_mvp_card_svg, render_cs2_map_data_chart_png,
    render_cs2_series_mvp_card_png, CS2_CHART_HEIGHT, CS2_CHART_WIDTH,
};
pub use dust2_provider::{
    parse_dust2_lineup_html, parse_dust2_match_list_html, Dust2ListMode, Dust2Provider,
    Dust2ProviderOptions, RosterFallbackFn,
};
pub use hybrid_provider::{merge_cs2_matches, Cs2HybridProvider, Cs2HybridProviderOptions};
pub use liquipedia_provider::{
    parse_liquipedia_matches_html, LiquipediaCs2Provider, LiquipediaCs2ProviderOptions,
};
pub use news_digest::{
    apply_cs2_news_spoiler_shield, build_cs2_news_digest_embeds, build_cs2_roster_watch_embeds,
    format_hkt_timestamp_label, run_cs2_news_digest, run_cs2_roster_watch, Cs2HealthWatchdog,
    Cs2NewsDigestDeps, Cs2NewsDigestPayload, Cs2NewsDigestRunResult, Cs2NewsDigestTeamSection,
    EmbedDispatcher, FetchGoogleNewsFn, FetchHltvFn, FetchLeagueRosterNewsFn, NowProviderFn,
};
pub use news_provider::{
    build_cs2_google_news_query, build_cs2_league_roster_news_query, fetch_cs2_google_news_rss,
    fetch_cs2_google_news_rss_with, fetch_cs2_hltv_rss, fetch_cs2_hltv_rss_with,
    fetch_cs2_league_roster_news_rss, fetch_cs2_league_roster_news_rss_with,
    filter_cs2_news_for_team, is_confirmed_cs2_roster_move, parse_cs2_rss_feed, Cs2NewsItem,
    Cs2NewsSource, HLTV_RSS_URL,
};
pub use series_formatter::format_cs2_series_stats_embed;
pub use series_summary::{
    fetch_cs2_series_summary, parse_dust2_match_html, Cs2MapSummary, Cs2MatchOverrides,
    Cs2MvpMapEntry, Cs2PlayerMapStat, Cs2RoundMethod, Cs2RoundOutcome, Cs2SeriesMapSlot,
    Cs2SeriesMvp, Cs2SeriesSource, Cs2SeriesSummary, Cs2Side, Cs2TeamSeriesInfo,
    FetchCs2SeriesOptions, TeamSide,
};
pub use standings::{
    fetch_cs2_standings, fetch_valve_vrs_roster_for_team, parse_valve_vrs_markdown,
    Cs2StandingsRegion, Cs2StandingsResult, Cs2StandingsRow, FetchCs2StandingsOptions,
    CS2_STANDINGS_REGIONS,
};
pub use team_mapper::{
    build_cs2_dedup_key, canonicalize_cs2_team_id, classify_cs2_circuit, get_cs2_team_code,
    resolve_cs2_team, Cs2Circuit, Cs2Region, KnownCs2Team, CS2_MAJOR_CIRCUITS, KNOWN_CS2_TEAMS,
};
