//! League of Legends Esports hybrid provider, series summary parser, embed formatter,
//! news digests, and LCK-style chart/MVP card renderers.

pub mod champion_names_zh_tw;
pub mod leaguepedia_provider;
pub mod leaguepedia_schemas;
pub mod lol_assets;
pub mod lol_charts;
pub mod lol_hybrid_provider;
pub mod lol_news_digest;
pub mod lol_series_formatter;
pub mod lol_series_summary;
pub mod lol_standings;
pub mod news_provider;
pub mod riot_provider;
pub mod riot_schemas;
pub mod team_mapper;

pub use champion_names_zh_tw::{
    format_lol_champion_with_zh_tw, get_champion_zh_tw_name, normalize_champion_lookup_key,
    register_champion_zh_tw,
};
pub use leaguepedia_provider::{
    fetch_leaguepedia_tournament_matches, parse_leaguepedia_roster_row, LolLeaguepediaProvider,
    LolLeaguepediaProviderOptions, MediaWikiHttpResponse, MediaWikiTransport,
    ReqwestMediaWikiTransport,
};
pub use leaguepedia_schemas::{
    parse_leaguepedia_match_cargo_response, parse_leaguepedia_roster_cargo_response,
    parse_mediawiki_login_result_response, parse_mediawiki_login_token_response,
    LeaguepediaApiError, LeaguepediaMatchCargoResponse, LeaguepediaMatchRow,
    LeaguepediaRosterCargoResponse, LeaguepediaRosterRow, MediaWikiLoginResultResponse,
    MediaWikiLoginTokenResponse, StringOrNumber,
};
pub use lol_assets::{
    create_empty_lol_chart_assets, load_lol_chart_assets, normalize_asset_url,
    resolve_ddragon_champion_key, LoadLolChartAssetsOptions, LolChartAssetBundle,
};
pub use lol_charts::{
    build_lol_game_data_chart_svg, build_lol_series_mvp_card_svg, render_lol_game_data_chart_png,
    render_lol_series_mvp_card_png,
};
pub use lol_hybrid_provider::{
    merge_lol_matches, LolHybridProvider, LolHybridProviderOptions, DEFAULT_FAILOVER_THRESHOLD,
    DEFAULT_LEAGUEPEDIA_ACTIVE_POLL_COOLDOWN_MS,
};
pub use lol_news_digest::{
    apply_lol_news_spoiler_shield, build_lol_news_digest_embed, build_lol_news_digest_embeds,
    build_lol_trade_watch_embeds, format_hkt_timestamp_label, run_lol_news_digest,
    run_lol_trade_watch, EmbedSender, FetchLeagueNewsFn, FetchTeamNewsFn, HealthRecorder,
    LolNewsDigestDeps, LolNewsDigestPayload, LolNewsDigestRunResult, LolNewsDigestTeamSection,
    UtcNowFn,
};
pub use lol_series_formatter::format_lol_series_stats_embed;
pub use lol_series_summary::{
    clean_leaguepedia_player_name, fetch_lol_series_summary, fetch_lol_series_summary_if_new,
    normalize_lol_role, parse_lol_series_from_sources, FetchLolSeriesOptions, LolDragonType,
    LolGameSummary, LolGoldTimelinePoint, LolMvpGameHighlight, LolObjectiveMarker,
    LolPlayerGameStats, LolRole, LolSeriesFixtureInput, LolSeriesMvpSummary, LolSeriesSummary,
    LolSeriesTeamHeader, LolTeamGameStats, RawLeaguepediaFixtureBundle, RawLeaguepediaGameRow,
    RawLeaguepediaMatchRow, RawLeaguepediaPlayerRow, RawRiotEventDetails, RawRiotTeamMeta,
    RawRiotTimelineSample, LOL_ROLE_ORDER,
};
pub use lol_standings::{
    fetch_lol_standings, format_win_pct, parse_lol_standings, FetchLolStandingsOptions,
    LolStandingRow, LolStandingsResult, LOL_STANDINGS_LEAGUES,
};
pub use news_provider::{
    build_lol_google_news_query, build_lol_league_roster_news_query, fetch_lol_google_news_rss,
    fetch_lol_league_roster_news_rss, is_confirmed_lol_roster_move, parse_lol_rss_feed,
    LolNewsItem,
};
pub use riot_provider::{
    fetch_riot_league_matches, get_riot_leagues, ClockFn, JsonFetcherFn, LolRiotProvider,
    LolRiotProviderOptions, RiotLeaguesOptions, OFFICIAL_RIOT_LEAGUE_SLUGS,
};
pub use riot_schemas::{
    parse_riot_leagues_response, parse_riot_schedule_response, parse_riot_teams_response,
    RiotLeague, RiotLeaguesResponse, RiotPlayer, RiotScheduleEvent, RiotScheduleEventState,
    RiotScheduleResponse, RiotTeam, RiotTeamsResponse,
};
pub use team_mapper::{
    build_lol_dedup_key, get_leaguepedia_team_names, get_riot_team_slug, resolve_lol_team_id,
    ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES, LCK_LEAGUEPEDIA_TEAM_NAMES,
};
