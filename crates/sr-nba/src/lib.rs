//! NBA provider, summaries, standings, box score formatter, news digest, and charts.

pub mod box_score;
pub mod charts;
pub mod espn_provider;
pub mod espn_schemas;
pub mod news_digest;
pub mod news_provider;
pub mod standings;
pub mod summary;

pub use box_score::format_nba_box_score_embed;
pub use charts::{
    build_nba_comparison_chart_svg, build_nba_lead_chart_svg, build_nba_shot_chart_svg,
    render_nba_comparison_chart_png, render_nba_lead_chart_png, render_nba_shot_chart_png,
};
pub use espn_provider::{
    add_utc_days, fetch_espn_nba_scoreboard_by_date, format_espn_date, parse_espn_nba_roster,
    parse_espn_nba_scoreboard, EspnNbaProvider, NBA_DEFAULT_TOURNAMENT_NAME, NBA_PROVIDER_NAME,
    NBA_SPORT_PATH,
};
pub use espn_schemas::{
    EspnBoxscore, EspnBoxscoreAthlete, EspnBoxscoreTeamPlayers, EspnCompetitor, EspnEvent,
    EspnEventStatus, EspnNote, EspnScoreboard, EspnSoccerRosterEntry, EspnSoccerTeamRoster,
    EspnStatusState, EspnStatusType, EspnSummary, StringOrNumber,
};
pub use news_digest::{
    apply_news_spoiler_shield, build_nba_news_digest_embed, build_nba_news_digest_embeds,
    build_nba_trade_watch_embeds, format_hkt_timestamp_label, run_nba_news_digest,
    run_nba_trade_watch, NbaNewsDigestDeps, NbaNewsDigestPayload, NbaNewsDigestRunResult,
    NbaNewsDigestTeamSection, NbaRefereeReportEntry, NbaTradeWatchDeps, NbaTradeWatchPayload,
    NbaTradeWatchTeamGroup, NewsDispatcher,
};
pub use news_provider::{
    fetch_nba_referee_rss, fetch_nba_shams_breaking_news, fetch_nba_team_news,
    fetch_nba_transactions, is_confirmed_nba_trade_or_signing_headline,
    parse_nba_shams_breaking_news, parse_nba_team_news, parse_nba_transactions, parse_rss_items,
    NbaRefereeRssItem, NbaShamsBreakingItem, NbaTeamNewsItem, NbaTransactionItem,
};
pub use standings::{fetch_nba_standings, parse_nba_standings, NbaStandingRow, NbaStandingsResult};
pub use summary::{
    classify_nba_shot_zone, fetch_nba_game_summary, parse_nba_game_summary, summarize_shot_zones,
    NbaGameSummary, NbaLeadPoint, NbaPlayerBoxLine, NbaShotEvent, NbaTeamBoxStats, NbaTeamSummary,
    ShotZone, ShotZoneSummaries, ShotZoneSummary, ESPN_BASELINE_Y, ESPN_CORNER_BREAK_Y,
    ESPN_HALF_COURT_Y, ESPN_PAINT_TOP_Y, ESPN_RIM_X, ESPN_RIM_Y,
};
