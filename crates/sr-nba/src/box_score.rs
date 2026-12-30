//! NBA box score Discord embed formatter matching `src/core/nbaBoxScoreFormatter.ts`.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use sr_core::embed::{EmbedBuilder, EmbedField};
use sr_core::league_branding::NBA_BRANDING;

use crate::summary::{NbaGameSummary, NbaPlayerBoxLine, NbaTeamSummary};

const MAX_FIELD_LEN: usize = 1024;
const NAME_COL_WIDTH: usize = 16;

static WORD_START_LOWER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([a-z])").expect("valid regex"));

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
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

fn pad_right(text: &str, width: usize) -> String {
    let len = utf16_len(text);
    if len >= width {
        slice_utf16(text, width).to_owned()
    } else {
        let mut out = String::with_capacity(text.len() + (width - len));
        out.push_str(text);
        for _ in 0..(width - len) {
            out.push(' ');
        }
        out
    }
}

fn pad_left(text: &str, width: usize) -> String {
    let len = utf16_len(text);
    if len >= width {
        slice_utf16(text, width).to_owned()
    } else {
        let mut out = String::with_capacity(text.len() + (width - len));
        for _ in 0..(width - len) {
            out.push(' ');
        }
        out.push_str(text);
        out
    }
}

fn fmt_pct(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn build_linescore_table(summary: &NbaGameSummary) -> String {
    let count = summary
        .home
        .linescores
        .len()
        .max(summary.away.linescores.len())
        .max(4);
    let mut headers = Vec::with_capacity(count + 2);
    headers.push("TEAM".to_owned());
    for i in 0..count {
        if i < 4 {
            headers.push(format!("Q{}", i + 1));
        } else {
            headers.push(format!("OT{}", i - 3));
        }
    }
    headers.push("TOT".to_owned());

    let header_rest = headers[1..]
        .iter()
        .map(|h| pad_left(h, 3))
        .collect::<Vec<_>>()
        .join(" ");
    let header_line = format!("{} {header_rest}", pad_right(&headers[0], 5));

    let format_row = |team: &NbaTeamSummary| {
        let mut vals = Vec::with_capacity(count + 1);
        for i in 0..count {
            let q = team.linescores.get(i).copied().unwrap_or(0);
            vals.push(pad_left(&q.to_string(), 3));
        }
        vals.push(pad_left(&team.score.to_string(), 3));
        format!("{} {}", pad_right(&team.abbreviation, 5), vals.join(" "))
    };

    format!(
        "```\n{header_line}\n{}\n{}\n```",
        format_row(&summary.away),
        format_row(&summary.home)
    )
}

fn format_dnp_reason(raw_reason: Option<&str>) -> String {
    let Some(raw_reason) = raw_reason else {
        return "DNP".to_owned();
    };
    let lower = raw_reason.trim().to_lowercase();
    let normalized =
        WORD_START_LOWER_RE.replace_all(&lower, |caps: &Captures<'_>| caps[1].to_ascii_uppercase());
    let full = format!("DNP - {normalized}");
    if utf16_len(&full) <= 33 {
        full
    } else {
        format!("{}...", slice_utf16(&full, 30))
    }
}

fn format_player_header_line() -> String {
    [
        pad_right("PLAYER", NAME_COL_WIDTH),
        pad_left("MIN", 3),
        pad_left("PTS", 3),
        pad_left("REB", 3),
        pad_left("AST", 3),
        pad_left("FG", 5),
        pad_left("3PT", 5),
        pad_left("+/-", 4),
    ]
    .join(" ")
}

fn format_player_stat_line(player: &NbaPlayerBoxLine) -> String {
    let display_name = if player.starter {
        format!("{}*", player.short_name)
    } else {
        player.short_name.clone()
    };
    let name_col = pad_right(&display_name, NAME_COL_WIDTH);

    if player.did_not_play {
        return format!(
            "{name_col} {}",
            format_dnp_reason(player.dnp_reason.as_deref())
        );
    }

    [
        name_col,
        pad_left(&player.minutes, 3),
        pad_left(&player.points.to_string(), 3),
        pad_left(&player.rebounds.to_string(), 3),
        pad_left(&player.assists.to_string(), 3),
        pad_left(&player.fg, 5),
        pad_left(&player.three_pt, 5),
        pad_left(&player.plus_minus, 4),
    ]
    .join(" ")
}

fn order_roster_players(players: &[NbaPlayerBoxLine]) -> Vec<&NbaPlayerBoxLine> {
    let by_points_desc = |a: &&NbaPlayerBoxLine, b: &&NbaPlayerBoxLine| {
        b.points
            .cmp(&a.points)
            .then_with(|| b.rebounds.cmp(&a.rebounds))
            .then_with(|| b.assists.cmp(&a.assists))
    };

    let mut starters: Vec<&NbaPlayerBoxLine> = players
        .iter()
        .filter(|p| !p.did_not_play && p.starter)
        .collect();
    let mut bench: Vec<&NbaPlayerBoxLine> = players
        .iter()
        .filter(|p| !p.did_not_play && !p.starter)
        .collect();
    let dnp: Vec<&NbaPlayerBoxLine> = players.iter().filter(|p| p.did_not_play).collect();

    starters.sort_by(by_points_desc);
    bench.sort_by(by_points_desc);

    starters.into_iter().chain(bench).chain(dnp).collect()
}

fn build_team_box_score_fields(team: &NbaTeamSummary) -> Vec<EmbedField> {
    if team.players.is_empty() {
        return vec![EmbedField::new(
            format!("{} Box Score", team.team_name),
            "_Player stats not yet available._",
        )];
    }

    let header = format_player_header_line();
    let rows: Vec<String> = order_roster_players(&team.players)
        .into_iter()
        .map(format_player_stat_line)
        .collect();

    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut current_rows: Vec<String> = Vec::new();

    for row in rows {
        let mut candidate_rows = current_rows.clone();
        candidate_rows.push(row.clone());
        let candidate = format!("```\n{header}\n{}\n```", candidate_rows.join("\n"));
        if utf16_len(&candidate) > MAX_FIELD_LEN && !current_rows.is_empty() {
            chunks.push(current_rows);
            current_rows = vec![row];
        } else {
            current_rows.push(row);
        }
    }
    if !current_rows.is_empty() {
        chunks.push(current_rows);
    }

    chunks
        .into_iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let name = if idx == 0 {
                format!("{} Box Score", team.team_name)
            } else {
                format!("{} Box Score (cont.)", team.team_name)
            };
            EmbedField::new(name, format!("```\n{header}\n{}\n```", chunk.join("\n")))
        })
        .collect()
}

pub fn format_nba_box_score_embed(
    summary: &NbaGameSummary,
    player_filter: Option<&str>,
) -> EmbedBuilder {
    let status_tag = if summary.completed {
        "Final".to_owned()
    } else if !summary.short_detail.is_empty() {
        summary.short_detail.clone()
    } else {
        format!("Q{} {}", summary.period, summary.display_clock)
    };

    let h = &summary.home;
    let a = &summary.away;

    let team_comparison = [
        format!(
            "**FG:** {} {} ({}%) vs {} {} ({}%)",
            a.abbreviation,
            a.stats.fg,
            fmt_pct(a.stats.fg_pct),
            h.abbreviation,
            h.stats.fg,
            fmt_pct(h.stats.fg_pct)
        ),
        format!(
            "**3PT:** {} {} ({}%) vs {} {} ({}%)",
            a.abbreviation,
            a.stats.three_pt,
            fmt_pct(a.stats.three_pt_pct),
            h.abbreviation,
            h.stats.three_pt,
            fmt_pct(h.stats.three_pt_pct)
        ),
        format!(
            "**FT:** {} {} ({}%) vs {} {} ({}%)",
            a.abbreviation,
            a.stats.ft,
            fmt_pct(a.stats.ft_pct),
            h.abbreviation,
            h.stats.ft,
            fmt_pct(h.stats.ft_pct)
        ),
        format!(
            "**REB / AST / TO:** {} {}/{}/{} vs {} {}/{}/{}",
            a.abbreviation,
            a.stats.rebounds,
            a.stats.assists,
            a.stats.turnovers,
            h.abbreviation,
            h.stats.rebounds,
            h.stats.assists,
            h.stats.turnovers
        ),
        format!(
            "**Paint / Fast Break:** {} {}/{} vs {} {}/{}",
            a.abbreviation,
            a.stats.points_in_paint,
            a.stats.fast_break_points,
            h.abbreviation,
            h.stats.points_in_paint,
            h.stats.fast_break_points
        ),
    ]
    .join("\n");

    let mut embed = EmbedBuilder::new()
        .color(NBA_BRANDING.color)
        .author(NBA_BRANDING.author_text)
        .title(format!(
            "{} [NBA Box Score — {status_tag}] {} {} - {} {}",
            NBA_BRANDING.emoji, a.team_name, a.score, h.score, h.team_name
        ))
        .description(build_linescore_table(summary))
        .field("Team Stats", team_comparison, false)
        .fields(build_team_box_score_fields(a))
        .fields(build_team_box_score_fields(h));

    if !summary.officials.is_empty() {
        embed.add_field(EmbedField::new(
            "Game Officials",
            summary.officials.join(", "),
        ));
    }

    let footer_note = match player_filter {
        Some(filter) if !filter.is_empty() => {
            format!("* Starter  •  Shot chart filtered for: {filter}")
        }
        _ => "* Starter".to_owned(),
    };
    embed.footer(footer_note)
}
