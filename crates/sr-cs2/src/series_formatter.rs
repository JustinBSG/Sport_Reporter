//! CS2 series breakdown Discord embed formatter
//! matching `src/core/cs2SeriesFormatter.ts`.

use sr_core::embed::{Embed, EmbedBuilder, EmbedField};
use sr_core::league_branding::CS2_BRANDING;
use sr_core::xml::{format_iso_ms, parse_date_ms};

use crate::series_summary::{Cs2MapSummary, Cs2PlayerMapStat, Cs2SeriesSummary};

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

fn format_map_line(map: &Cs2MapSummary, code_a: &str, code_b: &str) -> String {
    let halves = match (map.team_a_ct, map.team_a_t, map.team_b_ct, map.team_b_t) {
        (Some(a_ct), Some(a_t), Some(b_ct), Some(b_t)) => {
            format!(" (CT {a_ct}/T {a_t} • CT {b_ct}/T {b_t})")
        }
        _ => String::new(),
    };
    format!(
        "**Map {} ({}):** {code_a} **{}–{}** {code_b}{halves}",
        map.map_number, map.map_name, map.team_a_score, map.team_b_score
    )
}

fn format_top_performers(map: &Cs2MapSummary) -> String {
    let mut combined: Vec<&Cs2PlayerMapStat> = map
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
            .then_with(|| b.adr.total_cmp(&a.adr))
            .then_with(|| b.kd_diff.cmp(&a.kd_diff))
    });
    combined
        .into_iter()
        .take(3)
        .map(|p| {
            let rating = p
                .rating
                .map(|r| format!("{r:.2}"))
                .unwrap_or_else(|| "—".to_owned());
            let kast = p
                .kast_pct
                .map(|k| format!("{k:.1}%"))
                .unwrap_or_else(|| "—".to_owned());
            format!(
                "• **{}** ({}) — {rating} R3.0 | {:.1} ADR | {}-{} | {kast} KAST",
                p.ign, p.team_tag, p.adr, p.kills, p.deaths
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_cs2_series_stats_embed(series: &Cs2SeriesSummary, map_number: Option<u32>) -> Embed {
    let branding = &CS2_BRANDING;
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
        desc_lines.push(format!("**Veto:** {}", slice_utf16(veto, 240)));
    }

    let mut embed = EmbedBuilder::new()
        .color(branding.color)
        .author(branding.author_text)
        .title(format!(
            "{} [{}] {} vs {} — Series Breakdown",
            branding.emoji, series.tournament_name, series.team_a.name, series.team_b.name
        ))
        .description(desc_lines.join("\n"))
        .footer(format!(
            "CS2 Esports • Source: {}",
            series.source.as_str().to_ascii_uppercase()
        ));

    let target_maps: Vec<&Cs2MapSummary> = match map_number {
        Some(num) => series.maps.iter().filter(|m| m.map_number == num).collect(),
        None => series.maps.iter().collect(),
    };

    if !target_maps.is_empty() {
        let map_lines: Vec<String> = target_maps
            .iter()
            .map(|m| format_map_line(m, &series.team_a.code, &series.team_b.code))
            .collect();
        let joined = map_lines.join("\n");
        let field_name = match map_number {
            Some(num) => format!("Map {num} Summary"),
            None => "Maps".to_owned(),
        };
        embed.add_field(EmbedField::new(field_name, slice_utf16(&joined, 1024)));

        if let Some(featured) = target_maps.last() {
            let performers = format_top_performers(featured);
            embed.add_field(EmbedField::new(
                format!(
                    "Top Performers — Map {} ({})",
                    featured.map_number, featured.map_name
                ),
                slice_utf16(&performers, 1024),
            ));
        }
    } else {
        embed.add_field(EmbedField::new(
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
            let kast_part = mvp
                .avg_kast_pct
                .map(|k| format!(" • {k:.1}% KAST"))
                .unwrap_or_default();
            let diff_str = if mvp.kd_diff >= 0 {
                format!("+{}", mvp.kd_diff)
            } else {
                mvp.kd_diff.to_string()
            };
            embed.add_field(EmbedField::new(
                "Player of the Match (Series MVP)",
                format!(
                    "**{}** ({}) — {}-{} ({diff_str}) • {:.1} ADR{kast_part}{rating_part}",
                    mvp.ign, mvp.team_code, mvp.total_kills, mvp.total_deaths, mvp.avg_adr
                ),
            ));
        }
    }

    if let Some(ts_ms) = parse_date_ms(&series.scheduled_start_utc) {
        if ts_ms > 0 {
            embed = embed.timestamp(format_iso_ms(ts_ms));
        }
    }

    embed.build()
}
