//! EPL match stats Discord embed formatter matching `src/core/eplMatchFormatter.ts`.

use sr_core::embed::{Embed, EmbedBuilder};
use sr_core::league_branding::EPL_BRANDING;
use sr_core::xml::normalize_iso_timestamp;

use crate::schemas::{format_with_commas, slice_utf16};
use crate::summary::{EplEventKind, EplKeyEvent, EplMatchSummary, EplTeamSummary};

fn format_team_scorers(events: &[EplKeyEvent], team: &EplTeamSummary) -> String {
    let team_name_lower = team.team_name.to_lowercase();
    let goals: Vec<&EplKeyEvent> = events
        .iter()
        .filter(|e| {
            e.kind == EplEventKind::Goal
                && (e.team_id.as_deref() == Some(team.team_id.as_str())
                    || e.team_name
                        .as_deref()
                        .is_some_and(|n| team_name_lower.contains(&n.to_lowercase())))
        })
        .collect();
    if goals.is_empty() {
        return "_No goals_".to_owned();
    }
    goals
        .into_iter()
        .map(|g| {
            let player = g.player_name.as_deref().unwrap_or("Goal");
            let min = if !g.clock_display.is_empty() {
                g.clock_display.clone()
            } else {
                format!("{}'", g.minute)
            };
            let tag = if g.is_own_goal {
                " (OG)"
            } else if g.is_penalty {
                " (Pen)"
            } else {
                ""
            };
            let assist = g
                .assist_name
                .as_deref()
                .map(|a| format!(" *(ast: {a})*"))
                .unwrap_or_default();
            format!("• **{player}** {min}{tag}{assist}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_lineup_summary(team: &EplTeamSummary) -> String {
    let formation = team
        .formation
        .as_deref()
        .map(|f| format!("**Formation:** {f}\n"))
        .unwrap_or_default();
    let starters = if !team.starters.is_empty() {
        team.starters
            .iter()
            .take(11)
            .map(|p| {
                if p.position.is_empty() {
                    p.name.clone()
                } else {
                    format!("{} ({})", p.name, p.position)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        "_Starters unavailable_".to_owned()
    };
    let line = format!("{formation}{starters}");
    if line.encode_utf16().count() <= 1024 {
        line
    } else {
        format!("{}...", slice_utf16(&line, 1021))
    }
}

pub fn format_epl_match_stats_embed(summary: &EplMatchSummary) -> Embed {
    let branding = EPL_BRANDING;
    let ht = match (summary.home.half_time_score, summary.away.half_time_score) {
        (Some(h), Some(a)) => format!(" (HT {h} - {a})"),
        _ => String::new(),
    };
    let status_label = if summary.completed {
        "Full Time"
    } else if !summary.status_detail.is_empty() {
        &summary.status_detail
    } else {
        "Live"
    };

    let key_stat_lines = [
        format!(
            "**Possession:** {:.1}% vs {:.1}%",
            summary.home.stats.possession_pct, summary.away.stats.possession_pct
        ),
        format!(
            "**Shots (On Target):** {} ({}) vs {} ({})",
            summary.home.stats.total_shots,
            summary.home.stats.shots_on_target,
            summary.away.stats.total_shots,
            summary.away.stats.shots_on_target
        ),
        format!(
            "**Pass Accuracy:** {}/{} ({}%) vs {}/{} ({}%)",
            summary.home.stats.accurate_passes,
            summary.home.stats.total_passes,
            summary.home.stats.pass_pct,
            summary.away.stats.accurate_passes,
            summary.away.stats.total_passes,
            summary.away.stats.pass_pct
        ),
        format!(
            "**Corners / Fouls / Cards:** {} COR · {} FLS · {}Y/{}R vs {} COR · {} FLS · {}Y/{}R",
            summary.home.stats.won_corners,
            summary.home.stats.fouls_committed,
            summary.home.stats.yellow_cards,
            summary.home.stats.red_cards,
            summary.away.stats.won_corners,
            summary.away.stats.fouls_committed,
            summary.away.stats.yellow_cards,
            summary.away.stats.red_cards
        ),
    ];

    let mut meta_parts = Vec::new();
    if let Some(ref venue) = summary.venue {
        if !venue.is_empty() {
            meta_parts.push(venue.clone());
        }
    }
    if let Some(attendance) = summary.attendance {
        if attendance != 0 {
            meta_parts.push(format!("Attendance: {}", format_with_commas(attendance)));
        }
    }
    if let Some(ref referee) = summary.referee {
        if !referee.is_empty() {
            meta_parts.push(format!("Ref: {referee}"));
        }
    }

    let footer_text = if !meta_parts.is_empty() {
        meta_parts.join(" • ")
    } else {
        format!("{} • ESPN Match Stats", summary.competition_name)
    };

    let home_goals = slice_utf16(
        &format_team_scorers(&summary.key_events, &summary.home),
        1024,
    )
    .to_owned();
    let away_goals = slice_utf16(
        &format_team_scorers(&summary.key_events, &summary.away),
        1024,
    )
    .to_owned();

    EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} {} - {} {}",
            branding.emoji,
            summary.competition_name,
            summary.home.team_name,
            summary.home.score,
            summary.away.score,
            summary.away.team_name
        ))
        .description(format!(
            "**Status:** {status_label}{ht}\n{}",
            key_stat_lines.join("\n")
        ))
        .field(
            format!("{} Goals", summary.home.team_name),
            home_goals,
            true,
        )
        .field(
            format!("{} Goals", summary.away.team_name),
            away_goals,
            true,
        )
        .field(
            format!("{} Starting XI", summary.home.abbreviation),
            format_lineup_summary(&summary.home),
            false,
        )
        .field(
            format!("{} Starting XI", summary.away.abbreviation),
            format_lineup_summary(&summary.away),
            false,
        )
        .footer(footer_text)
        .timestamp(normalize_iso_timestamp(Some(&summary.scheduled_start_utc)))
        .build()
}
