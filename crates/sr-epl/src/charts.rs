//! Premier League dark-plum SVG & PNG chart builders matching `src/core/eplCharts.ts`.

use chrono::{DateTime, Datelike, Utc};
use sr_core::xml::parse_date_ms;
use sr_render::{escape_xml, svg_to_png_direct, RenderError};

use crate::schemas::js_round;
use crate::summary::{
    EplEventKind, EplKeyEvent, EplMatchSummary, EplMomentumPoint, EplTeamSummary,
};

const FONT_STACK: &str = "DejaVu Sans, Arial, Helvetica, sans-serif";
const PL_BG: &str = "#240033";
const PL_CARD: &str = "#37003c";
const PL_CARD_ALT: &str = "#3f0747";
const PL_DIVIDER: &str = "#592061";
const PL_TEXT: &str = "#ffffff";
const PL_MUTED: &str = "#c7a4d1";
const SHORT_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

struct ContrastPair {
    home: String,
    away: String,
}

fn hex_to_rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let clean = hex.trim_start_matches('#').trim();
    if clean.len() != 6 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()? as f64;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()? as f64;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()? as f64;
    Some((r, g, b))
}

fn color_distance(hex_a: &str, hex_b: &str) -> f64 {
    let (Some((ar, ag, ab)), Some((br, bg, bb))) = (hex_to_rgb(hex_a), hex_to_rgb(hex_b)) else {
        return 999.0;
    };
    let dr = ar - br;
    let dg = ag - bg;
    let db = ab - bb;
    (dr * dr + dg * dg + db * db).sqrt()
}

fn resolve_contrast_pair(home_color: &str, away_color: &str) -> ContrastPair {
    if color_distance(home_color, away_color) >= 95.0 {
        ContrastPair {
            home: home_color.to_owned(),
            away: away_color.to_owned(),
        }
    } else {
        // When both clubs wear red (e.g. Arsenal vs Bournemouth), keep bright crimson home and deeper maroon away
        ContrastPair {
            home: "#ef1c2e".to_owned(),
            away: "#9f1239".to_owned(),
        }
    }
}

fn format_scorer_summary(events: &[EplKeyEvent], team: &EplTeamSummary) -> Vec<String> {
    let team_name_lower = team.team_name.to_lowercase();
    let mut by_player: Vec<(String, Vec<String>)> = Vec::new();

    for g in events {
        if g.kind != EplEventKind::Goal {
            continue;
        }
        let is_team_goal = g.team_id.as_deref() == Some(team.team_id.as_str())
            || g.team_name
                .as_deref()
                .is_some_and(|n| team_name_lower.contains(&n.to_lowercase()));
        if !is_team_goal {
            continue;
        }
        let raw_name = g.player_name.as_deref().unwrap_or("Goal");
        let last_name = raw_name.split_whitespace().last().unwrap_or(raw_name);
        let min = if !g.clock_display.is_empty() {
            g.clock_display.clone()
        } else {
            format!("{}'", g.minute)
        };
        let suffix = if g.is_own_goal {
            " (OG)"
        } else if g.is_penalty {
            " (Pen)"
        } else {
            ""
        };
        let token = format!("{min}{suffix}");
        if let Some((_, mins)) = by_player.iter_mut().find(|(p, _)| p == last_name) {
            mins.push(token);
        } else {
            by_player.push((last_name.to_owned(), vec![token]));
        }
    }

    by_player
        .into_iter()
        .map(|(player, mins)| format!("{player} {}", mins.join(", ")))
        .collect()
}

fn format_short_match_date(iso_utc: &str) -> String {
    let Some(ms) = parse_date_ms(iso_utc) else {
        return iso_utc.chars().take(10).collect();
    };
    let Some(dt) = DateTime::<Utc>::from_timestamp_millis(ms) else {
        return iso_utc.chars().take(10).collect();
    };
    let day = SHORT_DAYS[dt.weekday().num_days_from_sunday() as usize];
    let month = SHORT_MONTHS[(dt.month() - 1) as usize];
    format!("{day} {} {month}", dt.day())
}

struct StatRowSpec {
    label: &'static str,
    home_display: String,
    away_display: String,
    home_compare: f64,
    away_compare: f64,
    lower_is_better: bool,
}

fn render_stat_rows_svg(
    rows: &[StatRowSpec],
    start_x: i64,
    start_y: i64,
    card_w: i64,
    row_h: i64,
    colors: &ContrastPair,
) -> String {
    let mut nodes = Vec::new();
    let center_x = start_x + card_w / 2;
    let left_val_x = start_x + 22;
    let right_val_x = start_x + card_w - 22;

    for (idx, row) in rows.iter().enumerate() {
        let y = start_y + (idx as i64) * row_h;
        if idx > 0 {
            nodes.push(format!(
                r#"<line x1="{}" y1="{y}" x2="{}" y2="{y}" stroke="{PL_DIVIDER}" stroke-width="1"/>"#,
                start_x + 18,
                start_x + card_w - 18
            ));
        }

        let winner = if row.home_compare != row.away_compare {
            let home_wins = if row.lower_is_better {
                row.home_compare < row.away_compare
            } else {
                row.home_compare > row.away_compare
            };
            Some(if home_wins { "home" } else { "away" })
        } else {
            None
        };

        if winner == Some("home") {
            nodes.push(format!(
                r#"<rect x="{start_x}" y="{}" width="5" height="{}" rx="2.5" fill="{}"/>"#,
                y + 7,
                row_h - 14,
                colors.home
            ));
        } else if winner == Some("away") {
            nodes.push(format!(
                r#"<rect x="{}" y="{}" width="5" height="{}" rx="2.5" fill="{}"/>"#,
                start_x + card_w - 5,
                y + 7,
                row_h - 14,
                colors.away
            ));
        }

        let text_y = y + js_round(row_h as f64 / 2.0) as i64 + 5;
        let home_weight = if winner == Some("home") { "700" } else { "400" };
        let away_weight = if winner == Some("away") { "700" } else { "400" };
        nodes.push(format!(
            r#"<text x="{left_val_x}" y="{text_y}" font-family="{FONT_STACK}" font-size="14" font-weight="{home_weight}" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&row.home_display)
        ));
        nodes.push(format!(
            r#"<text x="{center_x}" y="{text_y}" text-anchor="middle" font-family="{FONT_STACK}" font-size="13.5" font-weight="600" fill="{PL_MUTED}">{}</text>"#,
            escape_xml(row.label)
        ));
        nodes.push(format!(
            r#"<text x="{right_val_x}" y="{text_y}" text-anchor="end" font-family="{FONT_STACK}" font-size="14" font-weight="{away_weight}" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&row.away_display)
        ));
    }

    nodes.join("\n")
}

fn render_team_monogram_svg(cx: i64, cy: i64, r: i64, abbr: &str, color: &str) -> String {
    let abbr4: String = abbr.chars().take(4).collect();
    let font_size = js_round(r as f64 * 0.56) as i64;
    [
        format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{PL_CARD_ALT}" stroke="{color}" stroke-width="3"/>"#
        ),
        format!(
            r#"<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="{font_size}" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            cy + 5,
            escape_xml(&abbr4)
        ),
    ]
    .join("\n")
}

pub fn build_epl_match_overview_svg(summary: &EplMatchSummary) -> String {
    const WIDTH: i64 = 1000;
    const HEIGHT: i64 = 720;
    let colors = resolve_contrast_pair(&summary.home.color, &summary.away.color);
    let ht_text = match (summary.home.half_time_score, summary.away.half_time_score) {
        (Some(h), Some(a)) => format!("HT {h} - {a}"),
        _ => {
            if !summary.status_detail.is_empty() {
                summary.status_detail.clone()
            } else {
                "FT".to_owned()
            }
        }
    };

    let home_scorers: Vec<String> = format_scorer_summary(&summary.key_events, &summary.home)
        .into_iter()
        .take(4)
        .collect();
    let away_scorers: Vec<String> = format_scorer_summary(&summary.key_events, &summary.away)
        .into_iter()
        .take(4)
        .collect();

    let mut meta_parts = vec![
        summary.competition_name.clone(),
        format_short_match_date(&summary.scheduled_start_utc),
    ];
    if let Some(ref venue) = summary.venue {
        if !venue.is_empty() {
            meta_parts.push(venue.clone());
        }
    }
    if let Some(ref referee) = summary.referee {
        if !referee.is_empty() {
            meta_parts.push(format!("Ref: {referee}"));
        }
    }

    let mut header_nodes = vec![
        format!(r#"<rect x="24" y="18" width="952" height="186" rx="14" fill="{PL_CARD}"/>"#),
        render_team_monogram_svg(160, 74, 28, &summary.home.abbreviation, &colors.home),
        format!(
            r#"<text x="160" y="122" text-anchor="middle" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&summary.home.team_name)
        ),
        render_team_monogram_svg(840, 74, 28, &summary.away.abbreviation, &colors.away),
        format!(
            r#"<text x="840" y="122" text-anchor="middle" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&summary.away.team_name)
        ),
        format!(
            r##"<rect x="438" y="40" width="124" height="60" rx="10" fill="#240033" stroke="{PL_DIVIDER}" stroke-width="1.5"/>"##
        ),
        format!(
            r#"<text x="500" y="74" text-anchor="middle" font-family="{FONT_STACK}" font-size="28" font-weight="700" fill="{PL_TEXT}">{} - {}</text>"#,
            summary.home.score, summary.away.score
        ),
        format!(
            r#"<text x="500" y="92" text-anchor="middle" font-family="{FONT_STACK}" font-size="11.5" font-weight="600" fill="{PL_MUTED}">{}</text>"#,
            escape_xml(&ht_text)
        ),
    ];

    for (idx, line) in home_scorers.iter().enumerate() {
        header_nodes.push(format!(
            r##"<text x="456" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="12" fill="#f3e8ff">{}</text>"##,
            124 + (idx as i64) * 16,
            escape_xml(line)
        ));
    }
    for (idx, line) in away_scorers.iter().enumerate() {
        header_nodes.push(format!(
            r##"<text x="544" y="{}" font-family="{FONT_STACK}" font-size="12" fill="#f3e8ff">{}</text>"##,
            124 + (idx as i64) * 16,
            escape_xml(line)
        ));
    }
    header_nodes.push(format!(
        r#"<circle cx="500" cy="122" r="5" fill="none" stroke="{PL_MUTED}" stroke-width="1.5"/>"#
    ));
    header_nodes.push(format!(
        r#"<text x="500" y="192" text-anchor="middle" font-family="{FONT_STACK}" font-size="12" fill="{PL_MUTED}">{}</text>"#,
        escape_xml(&meta_parts.join("  •  "))
    ));

    // Momentum card (y=218..410)
    const MOM_CARD_X: i64 = 24;
    const MOM_CARD_Y: i64 = 218;
    const MOM_CARD_W: i64 = 952;
    const MOM_CARD_H: i64 = 192;
    const PLOT_X: f64 = 56.0;
    const PLOT_W: f64 = 888.0;
    const MID_Y: f64 = (MOM_CARD_Y + 104) as f64;
    const MAX_AMP: f64 = 54.0;

    let default_mom = [
        EplMomentumPoint {
            minute: 0,
            value: 0,
        },
        EplMomentumPoint {
            minute: 90,
            value: 0,
        },
    ];
    let mom_pts: &[EplMomentumPoint] = if summary.momentum.len() > 1 {
        &summary.momentum
    } else {
        &default_mom
    };
    let min_max = 90.0_f64.max(mom_pts.last().map_or(90.0, |p| p.minute as f64));
    let to_plot_x = |min: f64| PLOT_X + (min.clamp(0.0, min_max) / min_max) * PLOT_W;

    let mut pos_coords = vec![format!("{PLOT_X:.1},{MID_Y}")];
    let mut neg_coords = vec![format!("{PLOT_X:.1},{MID_Y}")];
    for pt in mom_pts {
        let px = to_plot_x(pt.minute as f64);
        let pos_h = if pt.value > 0 {
            (pt.value as f64 / 100.0) * MAX_AMP
        } else {
            0.0
        };
        let neg_h = if pt.value < 0 {
            (pt.value.unsigned_abs() as f64 / 100.0) * MAX_AMP
        } else {
            0.0
        };
        pos_coords.push(format!("{px:.1},{:.1}", MID_Y - pos_h));
        neg_coords.push(format!("{px:.1},{:.1}", MID_Y + neg_h));
    }
    pos_coords.push(format!("{:.1},{MID_Y}", PLOT_X + PLOT_W));
    neg_coords.push(format!("{:.1},{MID_Y}", PLOT_X + PLOT_W));

    let home_name_lower = summary.home.team_name.to_lowercase();
    let mut goal_markers = Vec::new();
    for ev in &summary.key_events {
        if ev.kind != EplEventKind::Goal {
            continue;
        }
        let is_home = ev.team_id.as_deref() == Some(summary.home.team_id.as_str())
            || ev
                .team_name
                .as_deref()
                .is_some_and(|n| home_name_lower.contains(&n.to_lowercase()));
        let gx = to_plot_x(ev.minute as f64);
        let gy = if is_home {
            MID_Y - MAX_AMP - 12.0
        } else {
            MID_Y + MAX_AMP + 14.0
        };
        goal_markers.push(format!(
            r##"<circle cx="{gx:.1}" cy="{gy}" r="7.5" fill="#ffffff" stroke="#1e1b4b" stroke-width="1.5"/>"##
        ));
        goal_markers.push(format!(
            r##"<circle cx="{gx:.1}" cy="{gy}" r="3" fill="#1e1b4b"/>"##
        ));
    }

    let mut momentum_nodes = vec![
        format!(
            r#"<rect x="{MOM_CARD_X}" y="{MOM_CARD_Y}" width="{MOM_CARD_W}" height="{MOM_CARD_H}" rx="14" fill="{PL_CARD}"/>"#
        ),
        format!(
            r#"<text x="{}" y="{}" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="{PL_TEXT}">Momentum</text>"#,
            MOM_CARD_X + 22,
            MOM_CARD_Y + 28
        ),
        format!(
            r#"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="11.5" fill="{PL_MUTED}">Above: {}  |  Below: {}</text>"#,
            MOM_CARD_X + MOM_CARD_W - 22,
            MOM_CARD_Y + 28,
            escape_xml(&summary.home.abbreviation),
            escape_xml(&summary.away.abbreviation)
        ),
        format!(
            r#"<polygon points="{}" fill="{}" fill-opacity="0.90"/>"#,
            pos_coords.join(" "),
            colors.home
        ),
        format!(
            r#"<polygon points="{}" fill="{}" fill-opacity="0.88"/>"#,
            neg_coords.join(" "),
            colors.away
        ),
        format!(
            r##"<line x1="56" y1="{MID_Y}" x2="944" y2="{MID_Y}" stroke="#ffffff" stroke-width="1" stroke-opacity="0.45"/>"##
        ),
        format!(
            r#"<line x1="90" y1="{}" x2="478" y2="{}" stroke="{PL_MUTED}" stroke-width="1" stroke-dasharray="3,4"/>"#,
            MOM_CARD_Y + 174,
            MOM_CARD_Y + 174
        ),
        format!(
            r#"<line x1="522" y1="{}" x2="910" y2="{}" stroke="{PL_MUTED}" stroke-width="1" stroke-dasharray="3,4"/>"#,
            MOM_CARD_Y + 174,
            MOM_CARD_Y + 174
        ),
        format!(
            r#"<text x="56" y="{}" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="{PL_TEXT}">KO</text>"#,
            MOM_CARD_Y + 179
        ),
        format!(
            r#"<text x="500" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="{PL_TEXT}">HT</text>"#,
            MOM_CARD_Y + 179
        ),
        format!(
            r#"<text x="944" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="{PL_TEXT}">FT</text>"#,
            MOM_CARD_Y + 179
        ),
    ];
    momentum_nodes.extend(goal_markers);

    // Top Stats card (y=424..704)
    const TOP_Y: i64 = 424;
    const TOP_CARD_W: i64 = 952;
    let mut top_stats_rows = Vec::new();
    if summary.home.stats.xg.is_some() || summary.away.stats.xg.is_some() {
        let hx = summary.home.stats.xg.unwrap_or(0.0);
        let ax = summary.away.stats.xg.unwrap_or(0.0);
        top_stats_rows.push(StatRowSpec {
            label: "xG",
            home_display: format!("{hx:.2}"),
            away_display: format!("{ax:.2}"),
            home_compare: hx,
            away_compare: ax,
            lower_is_better: false,
        });
    }
    top_stats_rows.push(StatRowSpec {
        label: "Total Shots",
        home_display: summary.home.stats.total_shots.to_string(),
        away_display: summary.away.stats.total_shots.to_string(),
        home_compare: summary.home.stats.total_shots as f64,
        away_compare: summary.away.stats.total_shots as f64,
        lower_is_better: false,
    });
    top_stats_rows.push(StatRowSpec {
        label: "Shots On Target",
        home_display: summary.home.stats.shots_on_target.to_string(),
        away_display: summary.away.stats.shots_on_target.to_string(),
        home_compare: summary.home.stats.shots_on_target as f64,
        away_compare: summary.away.stats.shots_on_target as f64,
        lower_is_better: false,
    });
    top_stats_rows.push(StatRowSpec {
        label: "Corners",
        home_display: summary.home.stats.won_corners.to_string(),
        away_display: summary.away.stats.won_corners.to_string(),
        home_compare: summary.home.stats.won_corners as f64,
        away_compare: summary.away.stats.won_corners as f64,
        lower_is_better: false,
    });
    top_stats_rows.push(StatRowSpec {
        label: "Saves",
        home_display: summary.home.stats.saves.to_string(),
        away_display: summary.away.stats.saves.to_string(),
        home_compare: summary.home.stats.saves as f64,
        away_compare: summary.away.stats.saves as f64,
        lower_is_better: false,
    });
    top_stats_rows.push(StatRowSpec {
        label: "Pass Accuracy",
        home_display: format!(
            "{} ({}%)",
            summary.home.stats.accurate_passes, summary.home.stats.pass_pct
        ),
        away_display: format!(
            "{} ({}%)",
            summary.away.stats.accurate_passes, summary.away.stats.pass_pct
        ),
        home_compare: summary.home.stats.pass_pct as f64,
        away_compare: summary.away.stats.pass_pct as f64,
        lower_is_better: false,
    });
    if top_stats_rows.len() < 6 {
        top_stats_rows.push(StatRowSpec {
            label: "Tackles Won",
            home_display: format!(
                "{} ({}%)",
                summary.home.stats.effective_tackles, summary.home.stats.tackle_pct
            ),
            away_display: format!(
                "{} ({}%)",
                summary.away.stats.effective_tackles, summary.away.stats.tackle_pct
            ),
            home_compare: summary.home.stats.tackle_pct as f64,
            away_compare: summary.away.stats.tackle_pct as f64,
            lower_is_better: false,
        });
    }

    const BAR_X: i64 = 46;
    const BAR_Y: i64 = TOP_Y + 56;
    const BAR_W: i64 = 908;
    const BAR_H: i64 = 26;
    let home_poss = summary.home.stats.possession_pct.clamp(5.0, 95.0);
    let split_w = js_round((home_poss / 100.0) * BAR_W as f64) as i64;

    let top_stats_nodes = [
        format!(
            r#"<rect x="24" y="{TOP_Y}" width="{TOP_CARD_W}" height="{}" rx="14" fill="{PL_CARD}"/>"#,
            HEIGHT - TOP_Y - 16
        ),
        format!(
            r#"<text x="46" y="{}" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="{PL_TEXT}">Top Stats</text>"#,
            TOP_Y + 28
        ),
        format!(
            r#"<text x="500" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="13" font-weight="600" fill="{PL_MUTED}">Possession</text>"#,
            TOP_Y + 46
        ),
        format!(
            r#"<clipPath id="poss-clip"><rect x="{BAR_X}" y="{BAR_Y}" width="{BAR_W}" height="{BAR_H}" rx="7"/></clipPath>"#
        ),
        r#"<g clip-path="url(#poss-clip)">"#.to_owned(),
        format!(
            r#"  <rect x="{BAR_X}" y="{BAR_Y}" width="{split_w}" height="{BAR_H}" fill="{}"/>"#,
            colors.home
        ),
        format!(
            r#"  <rect x="{}" y="{BAR_Y}" width="{}" height="{BAR_H}" fill="{}"/>"#,
            BAR_X + split_w,
            BAR_W - split_w,
            colors.away
        ),
        "</g>".to_owned(),
        format!(
            r#"<text x="{}" y="{}" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="{PL_TEXT}">{:.1}%</text>"#,
            BAR_X + 12,
            BAR_Y + 18,
            summary.home.stats.possession_pct
        ),
        format!(
            r#"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="{PL_TEXT}">{:.1}%</text>"#,
            BAR_X + BAR_W - 12,
            BAR_Y + 18,
            summary.away.stats.possession_pct
        ),
        render_stat_rows_svg(
            &top_stats_rows[..top_stats_rows.len().min(6)],
            24,
            BAR_Y + BAR_H + 8,
            TOP_CARD_W,
            30,
            &colors,
        ),
    ];

    let mut parts =
        Vec::with_capacity(header_nodes.len() + momentum_nodes.len() + top_stats_nodes.len() + 3);
    parts.push(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"#
    ));
    parts.push(format!(
        r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="{PL_BG}"/>"#
    ));
    parts.extend(header_nodes);
    parts.extend(momentum_nodes);
    parts.extend(top_stats_nodes);
    parts.push("</svg>".to_owned());
    parts.join("\n")
}

pub fn render_epl_match_overview_png(summary: &EplMatchSummary) -> Result<Vec<u8>, RenderError> {
    svg_to_png_direct(&build_epl_match_overview_svg(summary))
}

pub async fn render_epl_match_overview_png_async(
    summary: &EplMatchSummary,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_epl_match_overview_svg(summary);
    tokio::task::spawn_blocking(move || svg_to_png_direct(&svg))
        .await
        .map_err(|err| RenderError::Encode(err.to_string()))?
}

pub fn build_epl_match_stats_svg(summary: &EplMatchSummary) -> String {
    const WIDTH: i64 = 1000;
    const HEIGHT: i64 = 640;
    const CARD_W: i64 = 464;
    const CARD_H: i64 = 264;
    let colors = resolve_contrast_pair(&summary.home.color, &summary.away.color);

    let cards: [(&str, i64, i64, Vec<StatRowSpec>); 4] = [
        (
            "Attack",
            24,
            74,
            vec![
                StatRowSpec {
                    label: "Total Shots",
                    home_display: summary.home.stats.total_shots.to_string(),
                    away_display: summary.away.stats.total_shots.to_string(),
                    home_compare: summary.home.stats.total_shots as f64,
                    away_compare: summary.away.stats.total_shots as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Shots On Target",
                    home_display: summary.home.stats.shots_on_target.to_string(),
                    away_display: summary.away.stats.shots_on_target.to_string(),
                    home_compare: summary.home.stats.shots_on_target as f64,
                    away_compare: summary.away.stats.shots_on_target as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Blocked Shots",
                    home_display: summary.home.stats.blocked_shots.to_string(),
                    away_display: summary.away.stats.blocked_shots.to_string(),
                    home_compare: summary.home.stats.blocked_shots as f64,
                    away_compare: summary.away.stats.blocked_shots as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Total Crosses",
                    home_display: format!(
                        "{} ({}%)",
                        summary.home.stats.total_crosses, summary.home.stats.cross_pct
                    ),
                    away_display: format!(
                        "{} ({}%)",
                        summary.away.stats.total_crosses, summary.away.stats.cross_pct
                    ),
                    home_compare: summary.home.stats.total_crosses as f64,
                    away_compare: summary.away.stats.total_crosses as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Corners Won",
                    home_display: summary.home.stats.won_corners.to_string(),
                    away_display: summary.away.stats.won_corners.to_string(),
                    home_compare: summary.home.stats.won_corners as f64,
                    away_compare: summary.away.stats.won_corners as f64,
                    lower_is_better: false,
                },
            ],
        ),
        (
            "Possession & Passing",
            512,
            74,
            vec![
                StatRowSpec {
                    label: "Possession %",
                    home_display: format!("{:.1}%", summary.home.stats.possession_pct),
                    away_display: format!("{:.1}%", summary.away.stats.possession_pct),
                    home_compare: summary.home.stats.possession_pct,
                    away_compare: summary.away.stats.possession_pct,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Total Passes",
                    home_display: format!(
                        "{} ({}%)",
                        summary.home.stats.total_passes, summary.home.stats.pass_pct
                    ),
                    away_display: format!(
                        "{} ({}%)",
                        summary.away.stats.total_passes, summary.away.stats.pass_pct
                    ),
                    home_compare: summary.home.stats.total_passes as f64,
                    away_compare: summary.away.stats.total_passes as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Accurate Passes",
                    home_display: summary.home.stats.accurate_passes.to_string(),
                    away_display: summary.away.stats.accurate_passes.to_string(),
                    home_compare: summary.home.stats.accurate_passes as f64,
                    away_compare: summary.away.stats.accurate_passes as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Long Balls",
                    home_display: format!(
                        "{} ({}%)",
                        summary.home.stats.total_long_balls, summary.home.stats.longball_pct
                    ),
                    away_display: format!(
                        "{} ({}%)",
                        summary.away.stats.total_long_balls, summary.away.stats.longball_pct
                    ),
                    home_compare: summary.home.stats.longball_pct as f64,
                    away_compare: summary.away.stats.longball_pct as f64,
                    lower_is_better: false,
                },
            ],
        ),
        (
            "Defence",
            24,
            362,
            vec![
                StatRowSpec {
                    label: "Tackles Won",
                    home_display: format!(
                        "{} ({}%)",
                        summary.home.stats.effective_tackles, summary.home.stats.tackle_pct
                    ),
                    away_display: format!(
                        "{} ({}%)",
                        summary.away.stats.effective_tackles, summary.away.stats.tackle_pct
                    ),
                    home_compare: summary.home.stats.tackle_pct as f64,
                    away_compare: summary.away.stats.tackle_pct as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Interceptions",
                    home_display: summary.home.stats.interceptions.to_string(),
                    away_display: summary.away.stats.interceptions.to_string(),
                    home_compare: summary.home.stats.interceptions as f64,
                    away_compare: summary.away.stats.interceptions as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Clearances",
                    home_display: summary.home.stats.clearances.to_string(),
                    away_display: summary.away.stats.clearances.to_string(),
                    home_compare: summary.home.stats.clearances as f64,
                    away_compare: summary.away.stats.clearances as f64,
                    lower_is_better: false,
                },
                StatRowSpec {
                    label: "Saves",
                    home_display: summary.home.stats.saves.to_string(),
                    away_display: summary.away.stats.saves.to_string(),
                    home_compare: summary.home.stats.saves as f64,
                    away_compare: summary.away.stats.saves as f64,
                    lower_is_better: false,
                },
            ],
        ),
        (
            "Discipline",
            512,
            362,
            vec![
                StatRowSpec {
                    label: "Red Cards",
                    home_display: summary.home.stats.red_cards.to_string(),
                    away_display: summary.away.stats.red_cards.to_string(),
                    home_compare: summary.home.stats.red_cards as f64,
                    away_compare: summary.away.stats.red_cards as f64,
                    lower_is_better: true,
                },
                StatRowSpec {
                    label: "Yellow Cards",
                    home_display: summary.home.stats.yellow_cards.to_string(),
                    away_display: summary.away.stats.yellow_cards.to_string(),
                    home_compare: summary.home.stats.yellow_cards as f64,
                    away_compare: summary.away.stats.yellow_cards as f64,
                    lower_is_better: true,
                },
                StatRowSpec {
                    label: "Fouls",
                    home_display: summary.home.stats.fouls_committed.to_string(),
                    away_display: summary.away.stats.fouls_committed.to_string(),
                    home_compare: summary.home.stats.fouls_committed as f64,
                    away_compare: summary.away.stats.fouls_committed as f64,
                    lower_is_better: true,
                },
                StatRowSpec {
                    label: "Offsides",
                    home_display: summary.home.stats.offsides.to_string(),
                    away_display: summary.away.stats.offsides.to_string(),
                    home_compare: summary.home.stats.offsides as f64,
                    away_compare: summary.away.stats.offsides as f64,
                    lower_is_better: true,
                },
            ],
        ),
    ];

    let mut parts = vec![
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"#),
        format!(r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="{PL_BG}"/>"#),
        format!(r#"<rect x="24" y="16" width="952" height="44" rx="10" fill="{PL_CARD}"/>"#),
        format!(r#"<circle cx="46" cy="38" r="8" fill="{}"/>"#, colors.home),
        format!(
            r#"<text x="64" y="43" font-family="{FONT_STACK}" font-size="15" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&summary.home.team_name)
        ),
        format!(
            r#"<text x="500" y="43" text-anchor="middle" font-family="{FONT_STACK}" font-size="15" font-weight="700" fill="{PL_MUTED}">{} - {}  •  MATCH STATS</text>"#,
            summary.home.score, summary.away.score
        ),
        format!(
            r#"<text x="936" y="43" text-anchor="end" font-family="{FONT_STACK}" font-size="15" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            escape_xml(&summary.away.team_name)
        ),
        format!(r#"<circle cx="954" cy="38" r="8" fill="{}"/>"#, colors.away),
    ];

    for (title, x, y, rows) in &cards {
        parts.push(format!(
            r#"<rect x="{x}" y="{y}" width="{CARD_W}" height="{CARD_H}" rx="14" fill="{PL_CARD}"/>"#
        ));
        parts.push(format!(
            r#"<text x="{}" y="{}" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="{PL_TEXT}">{}</text>"#,
            x + 22,
            y + 30,
            escape_xml(title)
        ));
        parts.push(render_stat_rows_svg(rows, *x, y + 42, CARD_W, 42, &colors));
    }

    parts.push("</svg>".to_owned());
    parts.join("\n")
}

pub fn render_epl_match_stats_png(summary: &EplMatchSummary) -> Result<Vec<u8>, RenderError> {
    svg_to_png_direct(&build_epl_match_stats_svg(summary))
}

pub async fn render_epl_match_stats_png_async(
    summary: &EplMatchSummary,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_epl_match_stats_svg(summary);
    tokio::task::spawn_blocking(move || svg_to_png_direct(&svg))
        .await
        .map_err(|err| RenderError::Encode(err.to_string()))?
}
