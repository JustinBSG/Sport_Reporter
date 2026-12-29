//! English Premier League ESPN provider, rich match summaries, standings,
//! news digests, transfer watch, embed formatter, and Premier League PNG charts.

pub mod charts;
pub mod formatter;
pub mod news_digest;
pub mod news_provider;
pub mod provider;
pub mod schemas;
pub mod standings;
pub mod summary;

pub use charts::{
    build_epl_match_overview_svg, build_epl_match_stats_svg, render_epl_match_overview_png,
    render_epl_match_overview_png_async, render_epl_match_stats_png,
    render_epl_match_stats_png_async,
};
pub use formatter::format_epl_match_stats_embed;
pub use news_digest::{
    apply_epl_news_spoiler_shield, build_epl_news_digest_embeds, build_epl_transfer_watch_embeds,
    format_hkt_timestamp_label, run_epl_news_digest, run_epl_transfer_watch, EmbedSender,
    EplNewsDigestDeps, EplNewsDigestPayload, EplNewsDigestRunResult, EplNewsDigestTeamSection,
    EplTransferWatchDeps, EplTransferWatchPayload, HealthRecorder,
};
pub use news_provider::{
    build_epl_google_news_query, build_epl_league_transfer_news_query,
    fetch_epl_confirmed_transfers, fetch_epl_google_news_rss, fetch_epl_league_transfer_news_rss,
    fetch_epl_team_news, is_confirmed_epl_transfer_headline, parse_epl_confirmed_transfers,
    parse_epl_rss_feed, parse_epl_team_news, EplNewsItem, EplNewsSource,
};
pub use provider::{
    add_utc_days, default_json_fetcher, default_text_fetcher, encode_uri_component,
    fetch_espn_epl_scoreboard_by_date, format_espn_date, infer_epl_competition_slug,
    EspnEplProvider, JsonFetcher, TextFetcher, EPL_CLUB_TEAM_IDS, EPL_CUP_COMPETITIONS,
};
pub use standings::{fetch_epl_standings, parse_epl_standings, EplStandingRow, EplStandingsResult};
pub use summary::{
    fetch_epl_match_summary, parse_epl_match_summary, parse_soccer_clock_minute, EplEventKind,
    EplKeyEvent, EplMatchSummary, EplMomentumPoint, EplRosterPlayer, EplTeamStats, EplTeamSummary,
};
