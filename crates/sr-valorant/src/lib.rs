//! Valorant Esports provider, series summary parsers, formatter, news digests,
//! standings, asset loader, and VCT broadcast SVG/PNG charts.

pub mod assets;
pub mod charts;
pub mod hybrid_provider;
pub mod news_digest;
pub mod news_provider;
pub mod riot_provider;
pub mod riot_schemas;
pub mod series_formatter;
pub mod series_summary;
pub mod standings;
pub mod team_mapper;
pub mod vlr_provider;

pub use assets::{
    create_empty_valorant_chart_assets, load_valorant_chart_assets, LoadValorantChartAssetsOptions,
    ValorantChartAssetBundle,
};
pub use charts::{
    build_valorant_map_data_chart_svg, build_valorant_map_mvp_card_svg,
    build_valorant_map_stats_chart_svg, build_valorant_series_mvp_card_svg,
    render_valorant_map_data_chart_png, render_valorant_map_mvp_card_png,
    render_valorant_map_stats_chart_png, render_valorant_series_mvp_card_png,
};
pub use hybrid_provider::{
    merge_valorant_matches, ValorantHybridProvider, ValorantHybridProviderOptions,
};
pub use news_digest::{
    apply_valorant_news_spoiler_shield, build_valorant_news_digest_embeds,
    build_valorant_roster_watch_embeds, format_hkt_timestamp_label, run_valorant_news_digest,
    run_valorant_roster_watch, HealthReporter, LeagueRosterNewsFetcherFn, NewsEmbedDispatcher,
    NowUtcFn, TeamNewsFetcherFn, ValorantNewsDigestDeps, ValorantNewsDigestPayload,
    ValorantNewsDigestRunResult, ValorantNewsDigestTeamSection,
};
pub use news_provider::{
    build_valorant_google_news_query, build_valorant_league_roster_news_query,
    fetch_valorant_google_news_rss, fetch_valorant_league_roster_news_rss,
    is_confirmed_valorant_roster_move, parse_valorant_rss_feed, ValorantNewsItem,
};
pub use riot_provider::{
    fetch_valorant_riot_league_matches, get_valorant_riot_leagues,
    map_valorant_riot_event_to_match, NowMsFn, ValorantRiotProvider, ValorantRiotProviderOptions,
    OFFICIAL_VALORANT_LEAGUE_SLUGS, RIOT_VAL_API_BASE,
};
pub use riot_schemas::{
    ValorantRiotEventLeague, ValorantRiotEventMatch, ValorantRiotEventTournament,
    ValorantRiotLeague, ValorantRiotLeaguesData, ValorantRiotLeaguesResponse,
    ValorantRiotMatchStrategy, ValorantRiotMatchTeam, ValorantRiotNamedRef, ValorantRiotSchedule,
    ValorantRiotScheduleData, ValorantRiotScheduleEvent, ValorantRiotScheduleResponse,
    ValorantRiotTeamResult,
};
pub use series_formatter::format_valorant_series_stats_embed;
pub use series_summary::{
    apply_vlr_advanced_stats, compute_valorant_map_mvp, compute_valorant_series_mvp,
    fetch_valorant_series_summary, fetch_vlr_player_portrait_url, parse_vlr_economy_html,
    parse_vlr_match_html, parse_vlr_performance_html, parse_vlr_player_portrait_url,
    FetchValorantSeriesOptions, ParseVlrMatchOptions, ValorantMapMvp, ValorantMapSummary,
    ValorantMapTeamStats, ValorantPickedBy, ValorantPlayerMapStat, ValorantRoundMethod,
    ValorantRoundOutcome, ValorantRoundTeamSide, ValorantSeriesMvp, ValorantSeriesMvpMapRow,
    ValorantSeriesSource, ValorantSeriesSummary, ValorantTeamSide, ValorantTeamSummaryInfo,
    VlrEconomyCounts, VlrPlayerPerfCounts,
};
pub use standings::{
    fetch_valorant_standings, FetchValorantStandingsOptions, ValorantStandingRow,
    ValorantStandingsLeagueSlug, ValorantStandingsResult,
};
pub use team_mapper::{
    build_valorant_dedup_key, canonicalize_valorant_team_id, get_vlr_team_id,
    is_known_valorant_team, resolve_valorant_team, ValorantRegion, ValorantTeamAlias,
    KNOWN_VALORANT_TEAMS,
};
pub use vlr_provider::{
    parse_vlr_match_list_html, parse_vlr_team_roster_html, VlrProvider, VlrProviderOptions,
    VLR_BASE_URL, VLR_USER_AGENT,
};
