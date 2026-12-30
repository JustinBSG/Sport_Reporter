//! Spoiler-safe Discord embed formatters, living match/series cards, reveal button helpers,
//! and strict spoiler-leak verification matching `src/core/spoilerFormatter.ts`.

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use sr_core::domain::{
    CanonicalMatch, CanonicalResult, CanonicalRoster, LeagueCode, RosterQuality, TeamLineup,
    TrackedMatchRecord,
};
use sr_core::embed::{ActionRow, Button, Embed, EmbedBuilder, EmbedField};
use sr_core::league_branding::{
    get_league_branding, CS2_BRANDING, LOL_BRANDING, NBA_BRANDING, VALORANT_BRANDING,
};
use sr_core::xml::parse_date_ms;
use sr_cs2::series_summary::{Cs2SeriesSummary, TeamSide};
use sr_epl::summary::{EplEventKind, EplMatchSummary, EplTeamSummary};
use sr_lol::lol_series_summary::LolSeriesSummary;
use sr_nba::summary::{NbaGameSummary, NbaPlayerBoxLine};
use sr_valorant::series_summary::{ValorantSeriesSummary, ValorantTeamSide};

pub const NBA_REVEAL_BUTTON_PREFIX: &str = "nba_reveal:";
pub const EPL_REVEAL_BUTTON_PREFIX: &str = "epl_reveal:";
pub const LOL_REVEAL_BUTTON_PREFIX: &str = "lol_reveal:";
pub const VALORANT_REVEAL_BUTTON_PREFIX: &str = "valorant_reveal:";
pub const CS2_REVEAL_BUTTON_PREFIX: &str = "cs2_reveal:";

const DEFAULT_REVEAL_LABEL: &str = "Reveal Match Stats & Graphs";
const NBA_REVEAL_LABEL: &str = "Reveal Box Score & Graphs";

static SCORE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b\d+\s*[-–:]\s*\d+\b").expect("valid score regex"));
static OUTCOME_WORD_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(winner|won|beats?|defeats?|overtime|sweep|draw|upset)\b")
        .expect("valid outcome keyword regex")
});
static SPOILER_BLOCK_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\|\|.*?\|\|").expect("valid spoiler block regex"));
static NON_EMPTY_SPOILER_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\|\|[^|]+?\|\|").expect("valid non-empty spoiler regex"));

/// Minimal match metadata shared by pre-game, final result, and living card formatters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchMeta {
    pub tournament_name: String,
    pub home_name: String,
    pub away_name: String,
    pub scheduled_start_utc: String,
    pub league_code: Option<LeagueCode>,
}

impl MatchMeta {
    pub fn new(
        tournament_name: impl Into<String>,
        home_name: impl Into<String>,
        away_name: impl Into<String>,
        scheduled_start_utc: impl Into<String>,
        league_code: Option<LeagueCode>,
    ) -> Self {
        Self {
            tournament_name: tournament_name.into(),
            home_name: home_name.into(),
            away_name: away_name.into(),
            scheduled_start_utc: scheduled_start_utc.into(),
            league_code,
        }
    }

    pub fn from_canonical(m: &CanonicalMatch) -> Self {
        Self {
            tournament_name: m.tournament_name.clone(),
            home_name: m.home_name.clone(),
            away_name: m.away_name.clone(),
            scheduled_start_utc: m.scheduled_start_utc.clone(),
            league_code: Some(m.league_code),
        }
    }

    pub fn from_tracked(m: &TrackedMatchRecord) -> Self {
        Self {
            tournament_name: m.tournament_name.clone(),
            home_name: m.home_name.clone(),
            away_name: m.away_name.clone(),
            scheduled_start_utc: m.scheduled_start_utc.clone(),
            league_code: Some(m.league_code),
        }
    }
}

impl From<&CanonicalMatch> for MatchMeta {
    fn from(m: &CanonicalMatch) -> Self {
        Self::from_canonical(m)
    }
}

impl From<&TrackedMatchRecord> for MatchMeta {
    fn from(m: &TrackedMatchRecord) -> Self {
        Self::from_tracked(m)
    }
}

/// Error returned when `assert_no_spoiler_leak` detects an unspoilered score, keyword,
/// misplaced spoiler tag, or missing description spoiler block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpoilerLeakError(pub String);

impl SpoilerLeakError {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SpoilerLeakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SpoilerLeakError {}

pub fn reveal_button(custom_id: impl Into<String>, label: impl Into<String>) -> ActionRow {
    ActionRow::new(vec![Button::secondary(custom_id, label)])
}

pub fn build_nba_reveal_action_row(event_id: &str) -> ActionRow {
    reveal_button(
        format!("{NBA_REVEAL_BUTTON_PREFIX}{event_id}"),
        NBA_REVEAL_LABEL,
    )
}

pub fn build_epl_reveal_action_row(event_id: &str, competition_slug: Option<&str>) -> ActionRow {
    let slug = competition_slug.map(str::trim).filter(|s| !s.is_empty());
    let suffix = match slug {
        Some(s) if s != "eng.1" => format!("{s}:{event_id}"),
        _ => event_id.to_owned(),
    };
    reveal_button(
        format!("{EPL_REVEAL_BUTTON_PREFIX}{suffix}"),
        DEFAULT_REVEAL_LABEL,
    )
}

pub fn build_lol_reveal_action_row(match_id: &str) -> ActionRow {
    reveal_button(
        format!("{LOL_REVEAL_BUTTON_PREFIX}{match_id}"),
        DEFAULT_REVEAL_LABEL,
    )
}

pub fn build_valorant_reveal_action_row(match_id: &str) -> ActionRow {
    reveal_button(
        format!("{VALORANT_REVEAL_BUTTON_PREFIX}{match_id}"),
        DEFAULT_REVEAL_LABEL,
    )
}

pub fn build_cs2_reveal_action_row(match_id: &str) -> ActionRow {
    reveal_button(
        format!("{CS2_REVEAL_BUTTON_PREFIX}{match_id}"),
        DEFAULT_REVEAL_LABEL,
    )
}

/// Formats an ISO-8601 UTC timestamp as Discord `<t:unix:F>` (optionally followed by `(<t:unix:R>)`).
pub fn format_discord_timestamp(iso_utc: &str, relative: bool) -> String {
    let Some(ms) = parse_date_ms(iso_utc) else {
        return iso_utc.to_owned();
    };
    let unix = ms.div_euclid(1000);
    if relative {
        format!("<t:{unix}:F> (<t:{unix}:R>)")
    } else {
        format!("<t:{unix}:F>")
    }
}

fn pad_spoiler_content(text: &str, width: usize) -> String {
    // Match JavaScript `text.length` (UTF-16 code unit count) for exact padding parity.
    let utf16_len = text.encode_utf16().count();
    if utf16_len >= width {
        text.to_owned()
    } else {
        let mut out = String::with_capacity(text.len() + (width - utf16_len));
        out.push_str(text);
        for _ in 0..(width - utf16_len) {
            out.push(' ');
        }
        out
    }
}

fn slice_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0usize;
    let mut end_idx = 0usize;
    for (idx, ch) in text.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            return text[..end_idx].to_owned();
        }
        units += ch_units;
        end_idx = idx + ch.len_utf8();
    }
    text.to_owned()
}

fn format_js_number(value: f64) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    format!("{normalized}")
}

fn format_lol_gold_compact(gold: i64) -> String {
    if gold >= 1000 {
        format!("{:.1}K", gold as f64 / 1000.0)
    } else {
        format!("{}", (gold as f64).round() as i64)
    }
}

fn format_lineup_field(lineup: &TeamLineup) -> EmbedField {
    let title = match lineup.formation.as_deref().filter(|s| !s.is_empty()) {
        Some(formation) => format!("{} ({formation})", lineup.team_name),
        None => lineup.team_name.clone(),
    };
    if lineup.players.is_empty() {
        return EmbedField::inline(title, "_Roster details not published yet_");
    }

    let lines: Vec<String> = lineup
        .players
        .iter()
        .take(15)
        .map(
            |player| match player.position.as_deref().filter(|s| !s.is_empty()) {
                Some(pos) => format!("• {} ({pos})", player.name),
                None => format!("• {}", player.name),
            },
        )
        .collect();

    EmbedField::inline(title, slice_utf16(&lines.join("\n"), 1024))
}

pub fn format_pre_game_embed(match_meta: &MatchMeta, roster: &CanonicalRoster) -> Embed {
    let branding = get_league_branding(match_meta.league_code, &match_meta.tournament_name);
    let quality_label = match roster.quality {
        RosterQuality::Confirmed => "Confirmed Starting Lineup",
        RosterQuality::Expected => "Expected / Active Roster",
        RosterQuality::Unavailable => "Match Reminder (Lineup Not Yet Published)",
    };

    let mut description_lines = vec![
        format!("**Status:** {quality_label}"),
        format!(
            "**Start:** {}",
            format_discord_timestamp(&match_meta.scheduled_start_utc, true)
        ),
    ];
    if let Some(note) = roster.note.as_deref().filter(|s| !s.is_empty()) {
        description_lines.push(format!("_{note}_"));
    }

    let mut builder = EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — Pre-Game",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(description_lines.join("\n"));

    if roster.quality != RosterQuality::Unavailable {
        builder = builder.fields([
            format_lineup_field(&roster.home),
            format_lineup_field(&roster.away),
        ]);
    }

    builder.build()
}

pub fn format_final_result_embed(match_meta: &MatchMeta, result: &CanonicalResult) -> Embed {
    let branding = get_league_branding(match_meta.league_code, &match_meta.tournament_name);
    let outcome_line = if result.is_draw {
        format!(
            "Draw — {} {} - {} {}",
            match_meta.home_name, result.home_score, result.away_score, match_meta.away_name
        )
    } else {
        let winner = result.winner_name.as_deref().unwrap_or("TBD");
        format!(
            "Winner: {winner} — {} {} - {} {}",
            match_meta.home_name, result.home_score, result.away_score, match_meta.away_name
        )
    };

    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — Final Result",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(format!(
            "**Match Time:** {start_text}\n**Result:** ||{outcome_line}||"
        ))
        .build()
}

fn format_living_top_players(summary: &NbaGameSummary) -> String {
    let format_side = |team_abbr: &str, players: &[NbaPlayerBoxLine]| {
        let mut eligible: Vec<&NbaPlayerBoxLine> =
            players.iter().filter(|p| !p.did_not_play).collect();
        eligible.sort_by(|a, b| {
            b.points
                .cmp(&a.points)
                .then(b.rebounds.cmp(&a.rebounds))
                .then(b.assists.cmp(&a.assists))
        });
        let top: Vec<String> = eligible
            .into_iter()
            .take(2)
            .map(|p| {
                format!(
                    "{} {}p/{}r/{}a",
                    p.short_name, p.points, p.rebounds, p.assists
                )
            })
            .collect();
        if top.is_empty() {
            format!("{team_abbr}: TBD")
        } else {
            format!("{team_abbr}: {}", top.join(", "))
        }
    };
    format!(
        "{}\n{}",
        format_side(&summary.away.abbreviation, &summary.away.players),
        format_side(&summary.home.abbreviation, &summary.home.players)
    )
}

fn format_living_linescores(summary: &NbaGameSummary) -> String {
    let periods = summary
        .home
        .linescores
        .len()
        .max(summary.away.linescores.len())
        .max(4);
    let labels = (0..periods)
        .map(|i| {
            if i < 4 {
                format!("Q{}", i + 1)
            } else {
                format!("OT{}", i - 3)
            }
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let away_q = (0..periods)
        .map(|i| {
            summary
                .away
                .linescores
                .get(i)
                .copied()
                .unwrap_or(0)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let home_q = (0..periods)
        .map(|i| {
            summary
                .home
                .linescores
                .get(i)
                .copied()
                .unwrap_or(0)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        "{labels}\n{}: {away_q} (Total {})\n{}: {home_q} (Total {})",
        summary.away.abbreviation,
        summary.away.score,
        summary.home.abbreviation,
        summary.home.score
    )
}

pub fn format_nba_living_card_embed(
    match_meta: &MatchMeta,
    summary: &NbaGameSummary,
    stage_label: &str,
) -> Embed {
    let branding = &NBA_BRANDING;
    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    let title_suffix = if summary.completed {
        "Final Result"
    } else {
        "Live Updates"
    };
    let score_line = if summary.completed {
        let winner = if summary.home.winner {
            &summary.home.team_name
        } else {
            &summary.away.team_name
        };
        format!(
            "{winner} wins — {} {} - {} {}",
            summary.away.team_name, summary.away.score, summary.home.score, summary.home.team_name
        )
    } else {
        format!(
            "{stage_label}: {} {} - {} {}",
            summary.away.team_name, summary.away.score, summary.home.score, summary.home.team_name
        )
    };

    let team_splits = [
        format!(
            "{}: FG {} ({}%), 3PT {}, REB {}, AST {}",
            summary.away.abbreviation,
            summary.away.stats.fg,
            format_js_number(summary.away.stats.fg_pct),
            summary.away.stats.three_pt,
            summary.away.stats.rebounds,
            summary.away.stats.assists
        ),
        format!(
            "{}: FG {} ({}%), 3PT {}, REB {}, AST {}",
            summary.home.abbreviation,
            summary.home.stats.fg,
            format_js_number(summary.home.stats.fg_pct),
            summary.home.stats.three_pt,
            summary.home.stats.rebounds,
            summary.home.stats.assists
        ),
    ]
    .join("\n");

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — {title_suffix}",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(
            [
                format!("**Match Time:** {start_text}"),
                format!("**Progress:** {stage_label}"),
                format!("**Score:** ||{score_line}||"),
            ]
            .join("\n"),
        )
        .fields([
            EmbedField::new(
                "Quarter Linescore",
                format!("||{}||", format_living_linescores(summary)),
            ),
            EmbedField::new("Team Stats", format!("||{team_splits}||")),
            EmbedField::new(
                "Top Performers",
                format!("||{}||", format_living_top_players(summary)),
            ),
        ])
        .footer("Tap spoiler bars to reveal scores, or click below for box score & charts.")
        .build()
}

pub fn format_lol_living_card_embed(
    match_meta: &MatchMeta,
    series: &LolSeriesSummary,
    stage_label: &str,
) -> Embed {
    let branding = &LOL_BRANDING;
    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    let title_suffix = if series.completed {
        "Final Result"
    } else {
        "Live Series"
    };
    let winner_team = match series.winner_team_id.as_deref() {
        Some(id) if id == series.team_a.team_id => Some(&series.team_a),
        Some(id) if id == series.team_b.team_id => Some(&series.team_b),
        _ => None,
    };

    let series_score_text = match (series.completed, winner_team) {
        (true, Some(winner)) => format!(
            "{} wins — {} {} - {} {}",
            winner.name,
            series.team_a.code,
            series.team_a.score,
            series.team_b.score,
            series.team_b.code
        ),
        _ => format!(
            "{stage_label}: {} {} - {} {}",
            series.team_a.code, series.team_a.score, series.team_b.score, series.team_b.code
        ),
    };

    let raw_slots = if series.best_of > 0 {
        series.best_of as usize
    } else if !series.games.is_empty() {
        series.games.len()
    } else {
        3
    };
    let total_slots = raw_slots.clamp(1, 5);
    let mut map_lines = Vec::with_capacity(total_slots);
    for slot in 1..=total_slots {
        if let Some(game) = series.games.iter().find(|g| g.game_number == slot as i64) {
            let winner_code = if game.blue_team.won {
                &game.blue_team.code
            } else {
                &game.red_team.code
            };
            let summary = format!(
                "{winner_code} win ({}) | {} {}-{} {}",
                game.duration_text,
                game.blue_team.code,
                game.blue_team.kills,
                game.red_team.kills,
                game.red_team.code
            );
            map_lines.push(format!(
                "Game {slot}: ||{}||",
                pad_spoiler_content(&summary, 46)
            ));
        } else if series.completed {
            map_lines.push(format!(
                "Game {slot}: ||{}||",
                pad_spoiler_content("Not played (series concluded)", 46)
            ));
        } else {
            map_lines.push(format!(
                "Game {slot}: ||{}||",
                pad_spoiler_content("Pending / Not yet completed", 46)
            ));
        }
    }

    let latest_summary = match series.games.last() {
        Some(latest) => format!(
            "Map {}: {} (Blue) {}/{}/{}, {}, {}T/{}D/{}B\nvs {} (Red) {}/{}/{}, {}, {}T/{}D/{}B",
            latest.game_number,
            latest.blue_team.code,
            latest.blue_team.kills,
            latest.blue_team.deaths,
            latest.blue_team.assists,
            format_lol_gold_compact(latest.blue_team.gold),
            latest.blue_team.towers,
            latest.blue_team.dragons,
            latest.blue_team.barons,
            latest.red_team.code,
            latest.red_team.kills,
            latest.red_team.deaths,
            latest.red_team.assists,
            format_lol_gold_compact(latest.red_team.gold),
            latest.red_team.towers,
            latest.red_team.dragons,
            latest.red_team.barons,
        ),
        None => "Awaiting first completed map stats.".to_owned(),
    };

    let mvp_line = if series.completed {
        series
            .mvp
            .as_ref()
            .map(|mvp| {
                format!(
                    "\n**MVP:** ||{} ({}, {}/{}/{})||",
                    mvp.player_name,
                    mvp.team_code,
                    mvp.series_kills,
                    mvp.series_deaths,
                    mvp.series_assists
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — {title_suffix}",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(
            [
                format!("**Match Time:** {start_text}"),
                format!("**Progress:** {stage_label}"),
                format!(
                    "**Series Score:** ||{}||{mvp_line}",
                    pad_spoiler_content(&series_score_text, 40)
                ),
            ]
            .join("\n"),
        )
        .fields([
            EmbedField::new("Series Maps", slice_utf16(&map_lines.join("\n"), 1024)),
            EmbedField::new(
                "Latest Map Summary",
                format!("||{}||", pad_spoiler_content(&latest_summary, 46)),
            ),
        ])
        .footer(
            "Tap spoiler bars to reveal scores, or click below for game graphs & post-series MVP.",
        )
        .build()
}

pub fn format_valorant_living_card_embed(
    match_meta: &MatchMeta,
    series: &ValorantSeriesSummary,
    stage_label: &str,
) -> Embed {
    let branding = &VALORANT_BRANDING;
    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    let title_suffix = if series.completed {
        "Final Result"
    } else {
        "Live Series"
    };
    let winner_team = if series.team_a.winner {
        Some(&series.team_a)
    } else if series.team_b.winner {
        Some(&series.team_b)
    } else {
        None
    };

    let series_score_text = match (series.completed, winner_team) {
        (true, Some(winner)) => format!(
            "{} wins — {} {} - {} {}",
            winner.name,
            series.team_a.code,
            series.team_a.map_wins,
            series.team_b.map_wins,
            series.team_b.code
        ),
        _ => format!(
            "{stage_label}: {} {} - {} {}",
            series.team_a.code, series.team_a.map_wins, series.team_b.map_wins, series.team_b.code
        ),
    };

    let raw_slots = if series.best_of > 0 {
        series.best_of as usize
    } else if !series.maps.is_empty() {
        series.maps.len()
    } else {
        3
    };
    let total_slots = raw_slots.clamp(1, 5);
    let mut map_lines = Vec::with_capacity(total_slots);
    for slot in 1..=total_slots {
        if let Some(map) = series.maps.iter().find(|m| m.map_number == slot as u32) {
            let winner_code = match map.winner_side {
                Some(ValorantTeamSide::A) => series.team_a.code.as_str(),
                Some(ValorantTeamSide::B) => series.team_b.code.as_str(),
                None => "TBD",
            };
            let halves = match (map.team_a_attack, map.team_a_defense) {
                (Some(atk), Some(def)) => format!(" | {atk}/{def}"),
                _ => String::new(),
            };
            let summary = format!(
                "{}: {winner_code} win ({} {}-{} {}{halves})",
                map.map_name,
                series.team_a.code,
                map.team_a_score,
                map.team_b_score,
                series.team_b.code
            );
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content(&summary, 52)
            ));
        } else if series.completed {
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content("Not played (series concluded)", 52)
            ));
        } else {
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content("Pending / Not yet completed", 52)
            ));
        }
    }

    let latest_summary = match series.maps.last() {
        Some(latest) => {
            let tail = match latest.duration.as_deref().filter(|s| !s.is_empty()) {
                Some(duration) => format!("Duration: {duration}"),
                None => "Completed".to_owned(),
            };
            format!(
                "Map {} ({}): {} {}-{} {} | {tail}",
                latest.map_number,
                latest.map_name,
                series.team_a.code,
                latest.team_a_score,
                latest.team_b_score,
                series.team_b.code
            )
        }
        None => "Awaiting first completed map stats.".to_owned(),
    };

    let mvp_line = if series.completed {
        series
            .mvp
            .as_ref()
            .map(|mvp| {
                format!(
                    "\n**MVP:** ||{} ({}, {} ACS, {}/{}/{})||",
                    mvp.ign,
                    mvp.team_code,
                    mvp.avg_acs,
                    mvp.total_kills,
                    mvp.total_deaths,
                    mvp.total_assists
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — {title_suffix}",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(
            [
                format!("**Match Time:** {start_text}"),
                format!("**Progress:** {stage_label}"),
                format!(
                    "**Series Score:** ||{}||{mvp_line}",
                    pad_spoiler_content(&series_score_text, 44)
                ),
            ]
            .join("\n"),
        )
        .fields([
            EmbedField::new("Series Maps", slice_utf16(&map_lines.join("\n"), 1024)),
            EmbedField::new(
                "Latest Map Summary",
                format!("||{}||", pad_spoiler_content(&latest_summary, 52)),
            ),
        ])
        .footer(
            "Tap spoiler bars to reveal scores, or click below for map graphs & post-series MVP.",
        )
        .build()
}

pub fn format_cs2_living_card_embed(
    match_meta: &MatchMeta,
    series: &Cs2SeriesSummary,
    stage_label: &str,
) -> Embed {
    let branding = &CS2_BRANDING;
    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    let title_suffix = if series.completed {
        "Final Result"
    } else {
        "Live Series"
    };
    let winner_team = if series.team_a.winner {
        Some(&series.team_a)
    } else if series.team_b.winner {
        Some(&series.team_b)
    } else {
        None
    };

    let series_score_text = match (series.completed, winner_team) {
        (true, Some(winner)) => format!(
            "{} wins — {} {} - {} {}",
            winner.name,
            series.team_a.code,
            series.team_a.map_wins,
            series.team_b.map_wins,
            series.team_b.code
        ),
        _ => format!(
            "{stage_label}: {} {} - {} {}",
            series.team_a.code, series.team_a.map_wins, series.team_b.map_wins, series.team_b.code
        ),
    };

    let raw_slots = if series.best_of > 0 {
        series.best_of as usize
    } else if !series.maps.is_empty() {
        series.maps.len()
    } else {
        3
    };
    let total_slots = raw_slots.clamp(1, 5);
    let mut map_lines = Vec::with_capacity(total_slots);
    for slot in 1..=total_slots {
        if let Some(map) = series.maps.iter().find(|m| m.map_number == slot as u32) {
            let winner_code = match map.winner_side {
                Some(TeamSide::A) => series.team_a.code.as_str(),
                Some(TeamSide::B) => series.team_b.code.as_str(),
                None => "TBD",
            };
            let halves = match (map.team_a_ct, map.team_a_t) {
                (Some(ct), Some(t)) => format!(" | CT {ct}/T {t}"),
                _ => String::new(),
            };
            let summary = format!(
                "{}: {winner_code} win ({} {}-{} {}{halves})",
                map.map_name,
                series.team_a.code,
                map.team_a_score,
                map.team_b_score,
                series.team_b.code
            );
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content(&summary, 54)
            ));
        } else if series.completed {
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content("Not played (series concluded)", 54)
            ));
        } else {
            map_lines.push(format!(
                "Map {slot}: ||{}||",
                pad_spoiler_content("Pending / Not yet completed", 54)
            ));
        }
    }

    let latest_summary = match series.maps.last() {
        Some(latest) => {
            let tail = match (latest.team_a_ct, latest.team_a_t) {
                (Some(a_ct), Some(a_t)) => format!(
                    "CT {a_ct}/T {a_t} vs CT {}/T {}",
                    latest.team_b_ct.unwrap_or(0),
                    latest.team_b_t.unwrap_or(0)
                ),
                _ => "Completed".to_owned(),
            };
            format!(
                "Map {} ({}): {} {}-{} {} | {tail}",
                latest.map_number,
                latest.map_name,
                series.team_a.code,
                latest.team_a_score,
                latest.team_b_score,
                series.team_b.code
            )
        }
        None => "Awaiting first completed map stats.".to_owned(),
    };

    let mvp_line = if series.completed {
        series
            .mvp
            .as_ref()
            .map(|mvp| {
                let rating = mvp
                    .avg_rating
                    .map(|r| format!(", R3.0 {r:.2}"))
                    .unwrap_or_default();
                format!(
                    "\n**MVP:** ||{} ({}, {:.1} ADR, {}-{}{rating})||",
                    mvp.ign, mvp.team_code, mvp.avg_adr, mvp.total_kills, mvp.total_deaths
                )
            })
            .unwrap_or_default()
    } else {
        String::new()
    };

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — {title_suffix}",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(
            [
                format!("**Match Time:** {start_text}"),
                format!("**Progress:** {stage_label}"),
                format!(
                    "**Series Score:** ||{}||{mvp_line}",
                    pad_spoiler_content(&series_score_text, 44)
                ),
            ]
            .join("\n"),
        )
        .fields([
            EmbedField::new("Series Maps", slice_utf16(&map_lines.join("\n"), 1024)),
            EmbedField::new(
                "Latest Map Summary",
                format!("||{}||", pad_spoiler_content(&latest_summary, 54)),
            ),
        ])
        .footer(
            "Tap spoiler bars to reveal scores, or click below for map graphs & post-series MVP.",
        )
        .build()
}

fn format_epl_goal_line_for_living_card(summary: &EplMatchSummary) -> String {
    let format_team = |team: &EplTeamSummary| {
        let team_name_lower = team.team_name.to_lowercase();
        let goals: Vec<_> = summary
            .key_events
            .iter()
            .filter(|e| {
                if e.kind != EplEventKind::Goal {
                    return false;
                }
                let id_match = e
                    .team_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|id| id == team.team_id);
                let name_match = e
                    .team_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|name| team_name_lower.contains(&name.to_lowercase()));
                id_match || name_match
            })
            .collect();
        if goals.is_empty() {
            return format!("{}: None", team.abbreviation);
        }
        let items: Vec<String> = goals
            .into_iter()
            .take(6)
            .map(|g| {
                let last = g
                    .player_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Goal")
                    .split_whitespace()
                    .last()
                    .unwrap_or("Goal");
                let min = if !g.clock_display.is_empty() {
                    g.clock_display.clone()
                } else {
                    format!("{}'", g.minute)
                };
                let tag = if g.is_own_goal {
                    " OG"
                } else if g.is_penalty {
                    " Pen"
                } else {
                    ""
                };
                format!("{last} {min}{tag}")
            })
            .collect();
        format!("{}: {}", team.abbreviation, items.join(", "))
    };
    format!(
        "{} | {}",
        format_team(&summary.home),
        format_team(&summary.away)
    )
}

pub fn format_epl_living_card_embed(
    match_meta: &MatchMeta,
    summary: &EplMatchSummary,
    stage_label: &str,
) -> Embed {
    let branding = get_league_branding(
        match_meta.league_code.or(Some(LeagueCode::Epl)),
        &match_meta.tournament_name,
    );
    let start_text = format_discord_timestamp(&match_meta.scheduled_start_utc, false);

    let title_suffix = if summary.completed {
        "Final Result"
    } else {
        "Live Updates"
    };
    let ht = match (summary.home.half_time_score, summary.away.half_time_score) {
        (Some(h), Some(a)) => format!(" (HT {h}-{a})"),
        _ => String::new(),
    };
    let outcome_text = if summary.completed {
        if summary.home.score == summary.away.score && !summary.home.winner && !summary.away.winner
        {
            format!(
                "Draw — {} {} - {} {}{ht}",
                summary.home.team_name,
                summary.home.score,
                summary.away.score,
                summary.away.team_name
            )
        } else {
            let winner_name = if summary.home.winner || summary.home.score > summary.away.score {
                &summary.home.team_name
            } else {
                &summary.away.team_name
            };
            format!(
                "{winner_name} win — {} {} - {} {}{ht}",
                summary.home.team_name,
                summary.home.score,
                summary.away.score,
                summary.away.team_name
            )
        }
    } else {
        format!(
            "{stage_label}: {} {} - {} {}",
            summary.home.team_name, summary.home.score, summary.away.score, summary.away.team_name
        )
    };

    let stat_lines = [
        format!(
            "{}: Poss {:.1}%, Shots {} ({} OT), Pass {}%, COR {}",
            summary.home.abbreviation,
            summary.home.stats.possession_pct,
            summary.home.stats.total_shots,
            summary.home.stats.shots_on_target,
            summary.home.stats.pass_pct,
            summary.home.stats.won_corners
        ),
        format!(
            "{}: Poss {:.1}%, Shots {} ({} OT), Pass {}%, COR {}",
            summary.away.abbreviation,
            summary.away.stats.possession_pct,
            summary.away.stats.total_shots,
            summary.away.stats.shots_on_target,
            summary.away.stats.pass_pct,
            summary.away.stats.won_corners
        ),
    ]
    .join("\n");

    let formation_line = format!(
        "{} ({}) vs {} ({})",
        summary.home.abbreviation,
        summary.home.formation.as_deref().unwrap_or("TBD"),
        summary.away.abbreviation,
        summary.away.formation.as_deref().unwrap_or("TBD")
    );

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — {title_suffix}",
            branding.emoji, match_meta.tournament_name, match_meta.home_name, match_meta.away_name
        ))
        .description(
            [
                format!("**Match Time:** {start_text}"),
                format!("**Progress:** {stage_label}"),
                format!("**Score:** ||{}||", pad_spoiler_content(&outcome_text, 48)),
            ]
            .join("\n"),
        )
        .fields([
            EmbedField::new(
                "Goalscorers",
                slice_utf16(
                    &format!(
                        "||{}||",
                        pad_spoiler_content(&format_epl_goal_line_for_living_card(summary), 48)
                    ),
                    1024,
                ),
            ),
            EmbedField::new(
                "Team Stats",
                slice_utf16(
                    &format!("||{}||", pad_spoiler_content(&stat_lines, 48)),
                    1024,
                ),
            ),
            EmbedField::new(
                "Formations",
                format!("||{}||", pad_spoiler_content(&formation_line, 48)),
            ),
        ])
        .footer("Tap spoiler bars to reveal scores, or click below for stats & graphs.")
        .build()
}

fn check_text_for_leaks(label: &str, text: Option<&str>) -> Result<(), SpoilerLeakError> {
    let Some(text) = text.filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let stripped = SPOILER_BLOCK_PATTERN.replace_all(text, "");
    if SCORE_PATTERN.is_match(&stripped) {
        return Err(SpoilerLeakError(format!(
            "Spoiler leak detected in {label}: score pattern appeared outside ||...||"
        )));
    }
    if OUTCOME_WORD_PATTERN.is_match(&stripped) {
        return Err(SpoilerLeakError(format!(
            "Spoiler leak detected in {label}: outcome keyword appeared outside ||...||"
        )));
    }
    Ok(())
}

/// Validates that a final result or living card embed leaks no scores or outcome keywords
/// outside `||...||` spoiler blocks and places no spoiler tags in unsupported embed slots.
pub fn assert_no_spoiler_leak(embed: &Embed) -> Result<(), SpoilerLeakError> {
    if let Some(title) = embed.title.as_deref().filter(|s| !s.is_empty()) {
        if NON_EMPTY_SPOILER_PATTERN.is_match(title) {
            return Err(SpoilerLeakError(
                "Spoiler tags are not supported in Embed titles".to_owned(),
            ));
        }
    }
    if let Some(footer_text) = embed
        .footer
        .as_ref()
        .map(|f| f.text.as_str())
        .filter(|s| !s.is_empty())
    {
        if NON_EMPTY_SPOILER_PATTERN.is_match(footer_text) {
            return Err(SpoilerLeakError(
                "Spoiler tags are not supported in Embed footers".to_owned(),
            ));
        }
    }
    if let Some(author_name) = embed
        .author
        .as_ref()
        .map(|a| a.name.as_str())
        .filter(|s| !s.is_empty())
    {
        if NON_EMPTY_SPOILER_PATTERN.is_match(author_name) {
            return Err(SpoilerLeakError(
                "Spoiler tags are not supported in Embed authors".to_owned(),
            ));
        }
    }

    check_text_for_leaks("title", embed.title.as_deref())?;
    check_text_for_leaks("author", embed.author.as_ref().map(|a| a.name.as_str()))?;
    check_text_for_leaks("footer", embed.footer.as_ref().map(|f| f.text.as_str()))?;

    let description = embed
        .description
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            SpoilerLeakError(
                "Final result embed description must contain a non-empty ||...|| spoiler block"
                    .to_owned(),
            )
        })?;
    if !NON_EMPTY_SPOILER_PATTERN.is_match(description) {
        return Err(SpoilerLeakError(
            "Final result embed description must contain a non-empty ||...|| spoiler block"
                .to_owned(),
        ));
    }
    check_text_for_leaks("description", Some(description))?;

    for field in &embed.fields {
        if NON_EMPTY_SPOILER_PATTERN.is_match(&field.name) {
            return Err(SpoilerLeakError(
                "Spoiler tags are not supported in Embed field names".to_owned(),
            ));
        }
        check_text_for_leaks(&format!("field.name({})", field.name), Some(&field.name))?;
        check_text_for_leaks(&format!("field.value({})", field.name), Some(&field.value))?;
    }

    Ok(())
}
