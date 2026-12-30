//! Discord embed formatter for LoL BO3/BO5 series summaries matching
//! `src/core/lolSeriesFormatter.ts`.

use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::league_branding::LOL_BRANDING;

use crate::champion_names_zh_tw::format_lol_champion_with_zh_tw;
use crate::lol_series_summary::{LolGameSummary, LolSeriesSummary};

fn format_k(value: i64) -> String {
    if value >= 1000 {
        format!("{:.1}K", value as f64 / 1000.0)
    } else {
        value.to_string()
    }
}

fn format_ban_list(bans: &[String]) -> String {
    if bans.is_empty() {
        return "None".to_owned();
    }
    bans.iter()
        .map(|champ| format_lol_champion_with_zh_tw(champ))
        .collect::<Vec<_>>()
        .join(", ")
}

fn slice_utf16(s: &str, max_units: usize) -> &str {
    let mut units = 0usize;
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            return &s[..idx];
        }
        units += ch_units;
        end = idx + ch.len_utf8();
    }
    &s[..end]
}

fn summarize_game_line(game: &LolGameSummary) -> String {
    let b = &game.blue_team;
    let r = &game.red_team;
    let winner_code = if b.won { &b.code } else { &r.code };
    let joined = [
        format!("**Winner:** {winner_code} ({})", game.duration_text),
        format!(
            "**K/D/A:** {} {}/{}/{} vs {} {}/{}/{}",
            b.code, b.kills, b.deaths, b.assists, r.code, r.kills, r.deaths, r.assists
        ),
        format!(
            "**Gold:** {} {} vs {} {}",
            b.code,
            format_k(b.gold),
            r.code,
            format_k(r.gold)
        ),
        format!(
            "**Obj (T / D / B):** {} {}/{}/{} vs {} {}/{}/{}",
            b.code, b.towers, b.dragons, b.barons, r.code, r.towers, r.dragons, r.barons
        ),
        format!(
            "**Bans:** {} [{}] | {} [{}]",
            b.code,
            format_ban_list(&b.bans),
            r.code,
            format_ban_list(&r.bans)
        ),
    ]
    .join("\n");
    slice_utf16(&joined, 1024).to_owned()
}

pub fn format_lol_series_stats_embed(series: &LolSeriesSummary, game_number: Option<i64>) -> Embed {
    let branding = &LOL_BRANDING;
    let status_label = if series.completed {
        "Final Series"
    } else {
        "Live Series"
    };

    let target_games: Vec<&LolGameSummary> = match game_number {
        Some(num) => series
            .games
            .iter()
            .filter(|g| g.game_number == num)
            .collect(),
        None => series.games.iter().collect(),
    };

    let description = if let Some(num) = game_number {
        format!("Showing Game {num} stats and data graphic.")
    } else if series.completed {
        if let Some(ref mvp) = series.mvp {
            format!(
                "Series complete. **Player of the Match:** **{}** ({}, {}/{}/{} KDA, {}% KP).",
                mvp.player_name,
                mvp.team_code,
                mvp.series_kills,
                mvp.series_deaths,
                mvp.series_assists,
                mvp.kill_participation_pct
            )
        } else {
            format!(
                "Series in progress ({} completed map(s) shown; MVP card generates after the full BO{} ends).",
                series.games.len(),
                series.best_of
            )
        }
    } else {
        format!(
            "Series in progress ({} completed map(s) shown; MVP card generates after the full BO{} ends).",
            series.games.len(),
            series.best_of
        )
    };

    let mut builder = EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} {} - {} {} — {}",
            branding.emoji,
            series.tournament_name,
            series.team_a.code,
            series.team_a.score,
            series.team_b.score,
            series.team_b.code,
            status_label
        ))
        .description(description);

    for game in target_games.into_iter().take(5) {
        builder.add_field(EmbedField::new(
            format!(
                "Game {} — {} (Blue) vs {} (Red)",
                game.game_number, game.blue_team.code, game.red_team.code
            ),
            summarize_game_line(game),
        ));
    }

    builder.build()
}
