//! Valorant series breakdown Discord embed formatter matching
//! `src/core/valorantSeriesFormatter.ts`.

use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::league_branding::VALORANT_BRANDING;
use sr_core::xml::{format_iso_ms, parse_date_ms};

use crate::series_summary::{ValorantMapSummary, ValorantSeriesSummary};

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

fn format_map_line(map: &ValorantMapSummary, code_a: &str, code_b: &str) -> String {
    let halves = match (
        map.team_a_attack,
        map.team_a_defense,
        map.team_b_defense,
        map.team_b_attack,
    ) {
        (Some(aa), Some(ad), Some(bd), Some(ba)) => {
            format!(" ({code_a} {aa}/{ad} • {code_b} {bd}/{ba})")
        }
        _ => String::new(),
    };
    let duration = map
        .duration
        .as_deref()
        .map(|d| format!(" • {d}"))
        .unwrap_or_default();
    format!(
        "**Map {} ({}):** {code_a} **{}–{}** {code_b}{halves}{duration}",
        map.map_number, map.map_name, map.team_a_score, map.team_b_score
    )
}

fn format_top_performers(map: &ValorantMapSummary) -> String {
    let mut combined: Vec<_> = map
        .team_a_players
        .iter()
        .chain(map.team_b_players.iter())
        .collect();
    if combined.is_empty() {
        return "_Player stats unavailable_".to_owned();
    }
    combined.sort_by(|a, b| {
        b.rating
            .unwrap_or(0.0)
            .total_cmp(&a.rating.unwrap_or(0.0))
            .then_with(|| b.acs.cmp(&a.acs))
    });
    combined
        .into_iter()
        .take(3)
        .map(|p| {
            format!(
                "• **{}** ({}, {}) — {} ACS | {}/{}/{} | {} ADR",
                p.ign, p.team_tag, p.agent, p.acs, p.kills, p.deaths, p.assists, p.adr
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Formats a Valorant series summary (or a single map when `map_number` is `Some`)
/// into a provider-agnostic `sr_core::embed::Embed`.
pub fn format_valorant_series_stats_embed(
    series: &ValorantSeriesSummary,
    map_number: Option<u32>,
) -> Embed {
    let branding = &VALORANT_BRANDING;
    let status_label = if series.completed {
        "Final"
    } else {
        "Live / In Progress"
    };
    let mut desc_lines = vec![
        format!("**Status:** {status_label} (BO{})", series.best_of),
        format!(
            "**Series Score:** {} **{} – {}** {}",
            series.team_a.name, series.team_a.map_wins, series.team_b.map_wins, series.team_b.name
        ),
    ];
    if let Some(ref veto) = series.veto {
        desc_lines.push(format!("**Veto:** {}", slice_utf16(veto, 220)));
    }

    let mut builder = EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — Series Breakdown",
            branding.emoji, series.tournament_name, series.team_a.name, series.team_b.name
        ))
        .description(desc_lines.join("\n"))
        .footer(format!(
            "Valorant Esports • Source: {}",
            series.source.as_str().to_uppercase()
        ));

    let target_maps: Vec<&ValorantMapSummary> = match map_number {
        Some(num) => series.maps.iter().filter(|m| m.map_number == num).collect(),
        None => series.maps.iter().collect(),
    };

    if !target_maps.is_empty() {
        let map_lines: Vec<String> = target_maps
            .iter()
            .map(|m| format_map_line(m, &series.team_a.code, &series.team_b.code))
            .collect();
        let field_name = match map_number {
            Some(num) => format!("Map {num} Summary"),
            None => "Maps".to_owned(),
        };
        let joined = map_lines.join("\n");
        builder.add_field(EmbedField::new(field_name, slice_utf16(&joined, 1024)));

        if let Some(featured) = target_maps.last() {
            let performers = format_top_performers(featured);
            builder.add_field(EmbedField::new(
                format!(
                    "Top Performers — Map {} ({})",
                    featured.map_number, featured.map_name
                ),
                slice_utf16(&performers, 1024),
            ));
        }
    } else {
        builder.add_field(EmbedField::new(
            "Maps",
            "_Detailed per-map stats have not been published yet._",
        ));
    }

    if series.completed && map_number.is_none() {
        if let Some(ref mvp) = series.mvp {
            let rating_part = mvp
                .avg_rating
                .map(|r| format!(" • Rating {r:.2}"))
                .unwrap_or_default();
            builder.add_field(EmbedField::new(
                "Player of the Match (Series MVP)",
                format!(
                    "**{}** ({}) — {} ACS • {} ADR • {}/{}/{}{rating_part}",
                    mvp.ign,
                    mvp.team_code,
                    mvp.avg_acs,
                    mvp.avg_adr,
                    mvp.total_kills,
                    mvp.total_deaths,
                    mvp.total_assists
                ),
            ));
        }
    }

    if let Some(ts_ms) = parse_date_ms(&series.scheduled_start_utc).filter(|&ms| ms > 0) {
        builder = builder.timestamp(format_iso_ms(ts_ms));
    }

    builder.build()
}
