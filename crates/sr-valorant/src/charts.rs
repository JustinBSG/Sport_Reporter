//! Valorant VCT broadcast SVG chart builders and PNG render helpers matching
//! `src/core/valorantCharts.ts`.

use std::sync::LazyLock;

use regex::Regex;
use sr_render::{escape_xml, svg_to_png_direct, RenderError};

use crate::assets::{normalize_lookup, ValorantChartAssetBundle};
use crate::series_summary::{
    compute_valorant_map_mvp, ValorantMapSummary, ValorantPlayerMapStat, ValorantRoundMethod,
    ValorantSeriesSummary, ValorantTeamSide,
};

const FONT: &str = "DejaVu Sans, Arial, Helvetica, sans-serif";
const OUTER_BG: &str = "#0a0a09";
const HEADER_BG: &str = "#060606";
const SURFACE: &str = "#141414";
const ROW_DARK: &str = "#0b0b0b";
const ROW_CENTER: &str = "#171716";
const PURE_BLACK: &str = "#000000";
const GOLD: &str = "#c5b283";
const GOLD_DIM: &str = "#8a7a56";
const WHITE: &str = "#ffffff";
const MUTED: &str = "#9e9788";
const SUBTLE: &str = "#746d5f";
const RULE: &str = "#2b2924";
const HEADER_RULE: &str = "#4a4335";
const DIVIDER_BAR: &str = "#b7b1a4";

static TOURNEY_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s+[—-]\s+.*").expect("valid regex"));

fn take_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn fmt_num(value: f64) -> String {
    if value.fract() == 0.0 && value.is_finite() {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn sort_players_for_board(players: &[ValorantPlayerMapStat]) -> Vec<&ValorantPlayerMapStat> {
    let mut sorted: Vec<&ValorantPlayerMapStat> = players.iter().collect();
    sorted.sort_by(|a, b| {
        b.acs
            .cmp(&a.acs)
            .then_with(|| b.rating.unwrap_or(0.0).total_cmp(&a.rating.unwrap_or(0.0)))
            .then_with(|| b.kills.cmp(&a.kills))
    });
    sorted
}

fn format_number_or_dash(val: Option<i64>) -> String {
    match val {
        Some(v) => v.to_string(),
        None => "—".to_owned(),
    }
}

fn format_decimal_one_or_dash(val: Option<f64>) -> String {
    match val {
        Some(v) if v.is_finite() => format!("{v:.1}"),
        _ => "—".to_owned(),
    }
}

fn render_vct_spark_svg(cx: f64, cy: f64, scale: f64, color: &str) -> String {
    format!(
        r#"<g transform="translate({cx:.1},{cy:.1}) scale({scale:.2})"><polygon points="-32,-11 -24,-18 -6,0 -24,18 -32,11 -20,0" fill="{color}"/><polygon points="32,-11 24,-18 6,0 24,18 32,11 20,0" fill="{color}"/><polygon points="-16,-31 -7,-31 0,-11 -8,-6" fill="{color}"/><polygon points="16,-31 7,-31 0,-11 8,-6" fill="{color}"/><polygon points="-16,31 -7,31 0,11 -8,6" fill="{color}"/><polygon points="16,31 7,31 0,11 8,6" fill="{color}"/></g>"#
    )
}

fn render_team_logo_box(x: f64, y: f64, size: f64, code: &str, logo_uri: Option<&str>) -> String {
    if let Some(uri) = logo_uri {
        return format!(
            r#"<image href="{uri}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="xMidYMid meet"/>"#,
            fmt_num(x),
            fmt_num(y),
            fmt_num(size),
            fmt_num(size)
        );
    }
    let label = take_chars(code, 4).to_uppercase();
    let mult = if label.chars().count() >= 4 {
        0.25
    } else {
        0.31
    };
    let font_size = ((size * mult).round() as i64).max(10);
    format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" fill=\"{SURFACE}\" stroke=\"{GOLD_DIM}\" stroke-width=\"1.5\"/>\n<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT}\" font-size=\"{font_size}\" font-weight=\"700\" fill=\"{WHITE}\">{}</text>",
        fmt_num(x),
        fmt_num(y),
        fmt_num(size),
        fmt_num(size),
        fmt_num(x + size / 2.0),
        fmt_num(y + size / 2.0 + font_size as f64 * 0.35),
        escape_xml(&label)
    )
}

fn render_round_method_icon_svg(
    method: ValorantRoundMethod,
    cx: f64,
    cy: f64,
    scale: f64,
    color: &str,
    cutout_color: &str,
) -> String {
    let inner = match method {
        ValorantRoundMethod::Elim => format!(
            r#"<path d="M0 -6.2 C3.8 -6.2 6.2 -3.6 6.2 -0.3 C6.2 1.8 5.1 3.3 3.7 4.1 L3.7 6.0 L1.8 6.0 L1.8 4.6 L0.6 4.6 L0.6 6.0 L-0.6 6.0 L-0.6 4.6 L-1.8 4.6 L-1.8 6.0 L-3.7 6.0 L-3.7 4.1 C-5.1 3.3 -6.2 1.8 -6.2 -0.3 C-6.2 -3.6 -3.8 -6.2 0 -6.2 Z" fill="{color}"/><circle cx="-2.3" cy="-0.6" r="1.45" fill="{cutout_color}"/><circle cx="2.3" cy="-0.6" r="1.45" fill="{cutout_color}"/><path d="M0 1.0 L0.9 2.7 L-0.9 2.7 Z" fill="{cutout_color}"/>"#
        ),
        ValorantRoundMethod::Defuse => format!(
            r#"<path d="M-2.2 -6.0 C-4.8 -4.0 -4.8 -0.8 -1.6 0.6 L-4.8 5.6 L-2.6 6.2 L0 1.8 L2.6 6.2 L4.8 5.6 L1.6 0.6 C4.8 -0.8 4.8 -4.0 2.2 -6.0 L1.2 -4.6 C2.7 -3.4 2.5 -1.4 0 -0.8 C-2.5 -1.4 -2.7 -3.4 -1.2 -4.6 Z" fill="{color}"/><circle cx="0" cy="0.3" r="1.1" fill="{cutout_color}"/>"#
        ),
        ValorantRoundMethod::Boom => format!(
            r#"<polygon points="0,-6.6 1.7,-2.2 6.2,-3.6 2.8,-0.2 6.6,2.2 1.9,2.2 2.4,6.4 0,3.0 -2.4,6.4 -1.9,2.2 -6.6,2.2 -2.8,-0.2 -6.2,-3.6 -1.7,-2.2" fill="{color}"/><circle cx="0" cy="0.1" r="1.5" fill="{cutout_color}"/>"#
        ),
        ValorantRoundMethod::Time => format!(
            r#"<rect x="-1.8" y="-6.6" width="3.6" height="1.4" rx="0.6" fill="{color}"/><circle cx="0" cy="0.8" r="5.2" fill="none" stroke="{color}" stroke-width="1.7"/><polyline points="0,-2.2 0,0.9 2.6,2.1" fill="none" stroke="{color}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#
        ),
        ValorantRoundMethod::Unknown => {
            return format!(
                r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="{color}"/>"#,
                3.4 * scale
            );
        }
    };
    format!(r#"<g transform="translate({cx:.1},{cy:.1}) scale({scale:.2})">{inner}</g>"#)
}

#[derive(Clone, Copy)]
enum StatIconKind {
    FirstKills,
    Thrifties,
    PostPlants,
    Clutches,
}

fn render_vct_stat_icon_svg(kind: StatIconKind, cx: i64, cy: i64) -> String {
    match kind {
        StatIconKind::FirstKills => format!(
            r#"<g transform="translate({cx},{cy})"><path d="M0 -13 L11 -8 L10 3 L5.5 9.5 L3.5 13 L-3.5 13 L-5.5 9.5 L-10 3 L-11 -8 Z" fill="{GOLD}"/><polygon points="-6.5,-2 -2,-0.5 -2,3.5 -6.5,2.5" fill="{SURFACE}"/><polygon points="6.5,-2 2,-0.5 2,3.5 6.5,2.5" fill="{SURFACE}"/><polygon points="0,3.5 2,7.5 -2,7.5" fill="{SURFACE}"/><rect x="-2.2" y="9.8" width="1.2" height="3.2" fill="{SURFACE}"/><rect x="1.0" y="9.8" width="1.2" height="3.2" fill="{SURFACE}"/></g>"#
        ),
        StatIconKind::Thrifties => format!(
            r#"<g transform="translate({cx},{cy})"><circle cx="0" cy="0" r="8.2" fill="none" stroke="{GOLD}" stroke-width="3.6"/><line x1="-6.8" y1="-6.8" x2="-11.5" y2="-11.5" stroke="{GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="6.8" y1="-6.8" x2="11.5" y2="-11.5" stroke="{GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="-6.8" y1="6.8" x2="-11.5" y2="11.5" stroke="{GOLD}" stroke-width="3.0" stroke-linecap="square"/><line x1="6.8" y1="6.8" x2="11.5" y2="11.5" stroke="{GOLD}" stroke-width="3.0" stroke-linecap="square"/></g>"#
        ),
        StatIconKind::PostPlants => format!(
            r#"<g transform="translate({cx},{cy})"><polygon points="-13,-10 13,-10 0,13" fill="{GOLD}"/><circle cx="-4.2" cy="-3.8" r="2.6" fill="{SURFACE}"/><circle cx="4.2" cy="-3.8" r="2.6" fill="{SURFACE}"/><circle cx="0" cy="3.8" r="2.6" fill="{SURFACE}"/><line x1="-1.8" y1="-3.8" x2="1.8" y2="-3.8" stroke="{SURFACE}" stroke-width="1.2"/><line x1="-3.1" y1="-1.5" x2="-1.2" y2="1.7" stroke="{SURFACE}" stroke-width="1.2"/><line x1="3.1" y1="-1.5" x2="1.2" y2="1.7" stroke="{SURFACE}" stroke-width="1.2"/></g>"#
        ),
        StatIconKind::Clutches => format!(
            r#"<g transform="translate({cx},{cy})"><path d="M-12 -3 L-12 -12 L-3 -12" fill="none" stroke="{GOLD}" stroke-width="2.6"/><path d="M12 -3 L12 -12 L3 -12" fill="none" stroke="{GOLD}" stroke-width="2.6"/><path d="M-12 3 L-12 12 L-3 12" fill="none" stroke="{GOLD}" stroke-width="2.6"/><path d="M12 3 L12 12 L3 12" fill="none" stroke="{GOLD}" stroke-width="2.6"/><polygon points="0,-6 6,0 0,6 -6,0" fill="{GOLD}"/><circle cx="0" cy="0" r="2" fill="{SURFACE}"/></g>"#
        ),
    }
}

fn render_vct_header_svg(
    series: &ValorantSeriesSummary,
    map: &ValorantMapSummary,
    assets: &ValorantChartAssetBundle,
    height: i64,
) -> String {
    let logo_a = assets
        .team_logos
        .get(&series.team_a.id)
        .or_else(|| assets.team_logos.get(&series.team_a.code))
        .map(String::as_str);
    let logo_b = assets
        .team_logos
        .get(&series.team_b.id)
        .or_else(|| assets.team_logos.get(&series.team_b.code))
        .map(String::as_str);
    let logo_size = if height >= 136 { 64 } else { 58 };
    let logo_y = ((height - logo_size) as f64 / 2.0).round() as i64;
    let mid_y = (height as f64 / 2.0).round() as i64;

    let label_a = match map.winner_side {
        Some(ValorantTeamSide::A) => "WIN",
        Some(ValorantTeamSide::B) => "LOSS",
        None => "LIVE",
    };
    let label_b = match map.winner_side {
        Some(ValorantTeamSide::B) => "WIN",
        Some(ValorantTeamSide::A) => "LOSS",
        None => "LIVE",
    };
    let raw_tourney = TOURNEY_SUFFIX_RE
        .replace(&series.tournament_name, "")
        .trim()
        .to_owned();
    let tourney_short = if raw_tourney.encode_utf16().count() > 22 {
        format!("{}…", take_chars(&raw_tourney, 21).trim_end())
    } else {
        raw_tourney
    };
    let crumb = format!(
        "{} • M{} • BO{}",
        tourney_short.to_uppercase(),
        map.map_number,
        series.best_of
    );
    let spark_scale = if height >= 136 { 0.96 } else { 0.88 };
    let color_a = if map.winner_side == Some(ValorantTeamSide::A) {
        WHITE
    } else {
        MUTED
    };
    let color_b = if map.winner_side == Some(ValorantTeamSide::B) {
        WHITE
    } else {
        MUTED
    };

    [
        format!(r#"<rect x="0" y="0" width="1200" height="{height}" fill="{HEADER_BG}"/>"#),
        format!(r#"<rect x="510" y="0" width="180" height="{height}" fill="{SURFACE}"/>"#),
        format!(
            r#"<line x1="510" y1="{height}" x2="625" y2="0" stroke="{GOLD}" stroke-opacity="0.14" stroke-width="1.5"/>"#
        ),
        format!(
            r#"<line x1="585" y1="{height}" x2="690" y2="0" stroke="{GOLD}" stroke-opacity="0.10" stroke-width="1"/>"#
        ),
        format!(r#"<line x1="510" y1="0" x2="510" y2="{height}" stroke="{RULE}" stroke-width="1"/>"#),
        format!(r#"<line x1="690" y1="0" x2="690" y2="{height}" stroke="{RULE}" stroke-width="1"/>"#),
        format!(
            r#"<text x="600" y="18" text-anchor="middle" font-family="{FONT}" font-size="8.5" font-weight="600" fill="{SUBTLE}" letter-spacing="0.8">{}</text>"#,
            escape_xml(&crumb)
        ),
        render_vct_spark_svg(600.0, (mid_y + 9) as f64, spark_scale, WHITE),
        format!(
            r#"<line x1="360" y1="{height}" x2="480" y2="0" stroke="{GOLD}" stroke-opacity="0.10" stroke-width="1"/>"#
        ),
        format!(
            r#"<line x1="720" y1="{height}" x2="840" y2="0" stroke="{GOLD}" stroke-opacity="0.10" stroke-width="1"/>"#
        ),
        render_team_logo_box(
            36.0,
            logo_y as f64,
            logo_size as f64,
            &series.team_a.code,
            logo_a,
        ),
        format!(
            r#"<text x="118" y="{}" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}" letter-spacing="1">{}</text>"#,
            mid_y + 2,
            escape_xml(&series.team_a.code.to_uppercase())
        ),
        format!(
            r#"<text x="118" y="{}" font-family="{FONT}" font-size="13" font-weight="600" fill="{color_a}" letter-spacing="1.4">{label_a}</text>"#,
            mid_y + 24
        ),
        format!(
            r#"<text x="476" y="{}" text-anchor="end" font-family="{FONT}" font-size="62" font-weight="700" fill="{WHITE}">{}</text>"#,
            mid_y + 22,
            map.team_a_score
        ),
        format!(
            r#"<text x="724" y="{}" text-anchor="start" font-family="{FONT}" font-size="62" font-weight="700" fill="{WHITE}">{}</text>"#,
            mid_y + 22,
            map.team_b_score
        ),
        format!(
            r#"<text x="1082" y="{}" text-anchor="end" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}" letter-spacing="1">{}</text>"#,
            mid_y + 2,
            escape_xml(&series.team_b.code.to_uppercase())
        ),
        format!(
            r#"<text x="1082" y="{}" text-anchor="end" font-family="{FONT}" font-size="13" font-weight="600" fill="{color_b}" letter-spacing="1.4">{label_b}</text>"#,
            mid_y + 24
        ),
        render_team_logo_box(
            (1164 - logo_size) as f64,
            logo_y as f64,
            logo_size as f64,
            &series.team_b.code,
            logo_b,
        ),
        format!(r#"<rect x="0" y="{height}" width="1200" height="2" fill="{HEADER_RULE}"/>"#),
    ]
    .join("\n")
}

fn render_vertical_map_panel_svg(
    map_name: &str,
    map_splash_uri: Option<&str>,
    x: i64,
    y: i64,
    width: i64,
    height: i64,
) -> String {
    let clip_id = format!("map-panel-clip-{y}");
    let banner_h = 46;
    let img_h = height - banner_h;
    let mut nodes = vec![
        "<defs>".to_owned(),
        format!(
            r##"  <linearGradient id="map-fb-{y}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#27241d"/><stop offset="100%" stop-color="#111110"/></linearGradient>"##
        ),
        format!(
            r#"  <clipPath id="{clip_id}"><rect x="{x}" y="{y}" width="{width}" height="{img_h}"/></clipPath>"#
        ),
        "</defs>".to_owned(),
        format!(
            r#"<rect x="{x}" y="{y}" width="{width}" height="{img_h}" fill="url(#map-fb-{y})"/>"#
        ),
    ];

    if let Some(uri) = map_splash_uri {
        nodes.push(format!(
            r#"<image href="{uri}" x="{x}" y="{y}" width="{width}" height="{img_h}" preserveAspectRatio="xMidYMid slice" clip-path="url(#{clip_id})"/>"#
        ));
    } else {
        nodes.push(format!(
            r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{GOLD_DIM}" letter-spacing="2">MAP</text>"#,
            fmt_num(x as f64 + width as f64 / 2.0),
            fmt_num(y as f64 + img_h as f64 / 2.0)
        ));
    }

    let label = map_name.to_uppercase();
    let font_size = if label.encode_utf16().count() > 9 {
        14
    } else {
        17
    };
    nodes.push(format!(
        r#"<rect x="{x}" y="{}" width="{width}" height="{banner_h}" fill="{GOLD}"/>"#,
        y + img_h
    ));
    nodes.push(format!(
        r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="{font_size}" font-weight="700" fill="{WHITE}" letter-spacing="2.2">{}</text>"#,
        fmt_num(x as f64 + width as f64 / 2.0),
        y + img_h + 29,
        escape_xml(&label)
    ));
    nodes.push(format!(
        r#"<line x1="{}" y1="{y}" x2="{}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
        x + width,
        x + width,
        y + height
    ));
    nodes.join("\n")
}

fn render_right_vct_strip_svg(x: i64, y: i64, width: i64, height: i64, spark_scale: f64) -> String {
    [
        format!(r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" fill="{HEADER_BG}"/>"#),
        format!(
            r#"<line x1="{x}" y1="{y}" x2="{x}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
            y + height
        ),
        render_vct_spark_svg(
            x as f64 + width as f64 / 2.0,
            y as f64 + height as f64 / 2.0,
            spark_scale,
            WHITE,
        ),
    ]
    .join("\n")
}

fn render_horizontal_round_strip_svg(
    map: &ValorantMapSummary,
    series: &ValorantSeriesSummary,
    assets: &ValorantChartAssetBundle,
    x: i64,
    y: i64,
    width: i64,
) -> String {
    let baseline_y = y + 20;
    let icon_y = y + 44;
    let mut nodes = vec![format!(
        r#"<line x1="{x}" y1="{baseline_y}" x2="{}" y2="{baseline_y}" stroke="{WHITE}" stroke-width="2" stroke-opacity="0.85"/>"#,
        x + width
    )];

    if map.rounds.is_empty() {
        nodes.push(format!(
            r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11.5" fill="{MUTED}">Round-by-round timeline unavailable</text>"#,
            fmt_num(x as f64 + width as f64 / 2.0),
            icon_y + 4
        ));
        return nodes.join("\n");
    }

    let shown = &map.rounds[..map.rounds.len().min(36)];
    let total_slots = shown.len() + 1;
    let slot_w = width as f64 / total_slots as f64;
    let icon_scale = if total_slots > 28 {
        0.85
    } else if total_slots > 24 {
        1.0
    } else {
        1.18
    };
    let num_font_size = if total_slots > 28 { 8 } else { 9 };

    for (idx, r) in shown.iter().enumerate() {
        let cx = x as f64 + slot_w * (idx as f64 + 0.5);
        if r.round_number == 13 || r.round_number == 25 {
            let sep_x = x as f64 + slot_w * idx as f64;
            nodes.push(format!(
                r#"<line x1="{sep_x:.1}" y1="{}" x2="{sep_x:.1}" y2="{}" stroke="{GOLD_DIM}" stroke-width="1.2" stroke-dasharray="2,2"/>"#,
                baseline_y - 12,
                icon_y + 12
            ));
        }

        let icon_color = if r.winner_side == ValorantTeamSide::A {
            WHITE
        } else {
            GOLD
        };
        nodes.push(format!(
            r#"<text x="{cx:.1}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="{num_font_size}" font-weight="600" fill="{icon_color}">{}</text>"#,
            baseline_y - 6,
            r.round_number
        ));
        nodes.push(render_round_method_icon_svg(
            r.method,
            cx,
            icon_y as f64,
            icon_scale,
            icon_color,
            SURFACE,
        ));
    }

    let win_cx = x as f64 + slot_w * (shown.len() as f64 + 0.5);
    nodes.push(format!(
        r#"<text x="{win_cx:.1}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="8.5" font-weight="700" fill="{GOLD}">WIN</text>"#,
        baseline_y - 6
    ));
    let win_team = match map.winner_side {
        Some(ValorantTeamSide::A) => Some(&series.team_a),
        Some(ValorantTeamSide::B) => Some(&series.team_b),
        None => None,
    };
    if let Some(win_team) = win_team {
        let win_logo = assets
            .team_logos
            .get(&win_team.id)
            .or_else(|| assets.team_logos.get(&win_team.code))
            .map(String::as_str);
        if let Some(uri) = win_logo {
            nodes.push(format!(
                r#"<image href="{uri}" x="{:.1}" y="{:.1}" width="22" height="22" preserveAspectRatio="xMidYMid meet"/>"#,
                win_cx - 11.0,
                icon_y as f64 - 11.0
            ));
        } else {
            let win_color = if map.winner_side == Some(ValorantTeamSide::A) {
                WHITE
            } else {
                GOLD
            };
            nodes.push(format!(
                r#"<text x="{win_cx:.1}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{win_color}">{}</text>"#,
                icon_y + 4,
                escape_xml(take_chars(&win_team.code, 4))
            ));
        }
    }

    nodes.join("\n")
}

/// Image #2 — Map Team Stats & Horizontal Round Timeline Card (1200x675).
pub fn build_valorant_map_stats_chart_svg(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Result<String, RenderError> {
    const WIDTH: i64 = 1200;
    const HEIGHT: i64 = 675;
    let map = series
        .maps
        .iter()
        .find(|m| m.map_number == map_number)
        .or_else(|| series.maps.first())
        .ok_or_else(|| {
            RenderError::InvalidSvg(format!(
                "Valorant map {map_number} not found in series {}",
                series.match_id
            ))
        })?;

    let header_h = 140;
    let body_y = header_h + 2;
    let body_h = HEIGHT - body_y;
    let left_w = 192;
    let right_w = 192;
    let center_x = left_w;
    let center_w = WIDTH - left_w - right_w;
    let map_splash = assets
        .map_splashes
        .get(&normalize_lookup(&map.map_name))
        .map(String::as_str);

    let ts = &map.team_stats;
    let post_plant_a = match (ts.team_a_post_plant_wins, ts.team_a_plants) {
        (Some(w), Some(p)) => format!("{w} / {p}"),
        _ => "—".to_owned(),
    };
    let post_plant_b = match (ts.team_b_post_plant_wins, ts.team_b_plants) {
        (Some(w), Some(p)) => format!("{w} / {p}"),
        _ => "—".to_owned(),
    };

    let rows = [
        (
            StatIconKind::FirstKills,
            "FIRST KILLS",
            ts.team_a_first_kills.to_string(),
            ts.team_b_first_kills.to_string(),
        ),
        (
            StatIconKind::Thrifties,
            "THRIFTIES",
            format_number_or_dash(ts.team_a_thrifties),
            format_number_or_dash(ts.team_b_thrifties),
        ),
        (
            StatIconKind::PostPlants,
            "POST PLANTS",
            post_plant_a,
            post_plant_b,
        ),
        (
            StatIconKind::Clutches,
            "CLUTCHES",
            format_number_or_dash(ts.team_a_clutches),
            format_number_or_dash(ts.team_b_clutches),
        ),
    ];

    let mut nodes = vec![
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"#),
        format!(r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="{OUTER_BG}"/>"#),
        render_vct_header_svg(series, map, assets, header_h),
        format!(
            r#"<rect x="{center_x}" y="{body_y}" width="{center_w}" height="{body_h}" fill="{SURFACE}"/>"#
        ),
        format!(
            r#"<line x1="{}" y1="{HEIGHT}" x2="{}" y2="{body_y}" stroke="{GOLD}" stroke-opacity="0.09" stroke-width="1.5"/>"#,
            center_x + 40,
            center_x + 240
        ),
        format!(
            r#"<line x1="{}" y1="{HEIGHT}" x2="{}" y2="{body_y}" stroke="{GOLD}" stroke-opacity="0.09" stroke-width="1.5"/>"#,
            center_x + 540,
            center_x + 770
        ),
        format!(
            r#"<line x1="{}" y1="{HEIGHT}" x2="{}" y2="{}" stroke="{GOLD}" stroke-opacity="0.06" stroke-width="1"/>"#,
            center_x + 610,
            center_x + 816,
            body_y + 120
        ),
        render_vertical_map_panel_svg(&map.map_name, map_splash, 0, body_y, left_w, body_h),
        render_right_vct_strip_svg(WIDTH - right_w, body_y, right_w, body_h, 1.85),
    ];

    let row_ys = [228, 324, 420, 516];
    for ((kind, label, val_a, val_b), ry) in rows.iter().zip(row_ys) {
        let num_font_size = if val_a.contains('/') || val_b.contains('/') {
            44
        } else {
            50
        };
        nodes.push(format!(
            r#"<text x="492" y="{}" text-anchor="end" font-family="{FONT}" font-size="{num_font_size}" font-weight="700" fill="{WHITE}">{}</text>"#,
            ry + 12,
            escape_xml(val_a)
        ));
        nodes.push(render_vct_stat_icon_svg(*kind, 600, ry - 14));
        nodes.push(format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="13.5" font-weight="700" fill="{WHITE}" letter-spacing="1.2">{}</text>"#,
            ry + 22,
            escape_xml(label)
        ));
        nodes.push(format!(
            r#"<text x="708" y="{}" text-anchor="start" font-family="{FONT}" font-size="{num_font_size}" font-weight="700" fill="{GOLD}">{}</text>"#,
            ry + 12,
            escape_xml(val_b)
        ));
    }

    nodes.push(render_horizontal_round_strip_svg(
        map,
        series,
        assets,
        center_x + 18,
        594,
        center_w - 36,
    ));
    nodes.push("</svg>".to_owned());
    Ok(nodes.join("\n"))
}

pub fn render_valorant_map_stats_chart_png(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_valorant_map_stats_chart_svg(series, map_number, assets)?;
    svg_to_png_direct(&svg)
}

/// Image #3 — Map Player Scoreboard Comparison Card (1200x675).
pub fn build_valorant_map_data_chart_svg(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Result<String, RenderError> {
    const WIDTH: i64 = 1200;
    const HEIGHT: i64 = 675;
    let map = series
        .maps
        .iter()
        .find(|m| m.map_number == map_number)
        .or_else(|| series.maps.first())
        .ok_or_else(|| {
            RenderError::InvalidSvg(format!(
                "Valorant map {map_number} not found in series {}",
                series.match_id
            ))
        })?;

    let header_h = 126;
    let mvp_y = header_h + 2;
    let mvp_h = 190;
    let lower_y = mvp_y + mvp_h + 2;
    let lower_h = HEIGHT - lower_y;
    let left_w = 192;
    let right_w = 192;
    let center_band_x = 510;
    let center_band_w = 180;

    let sorted_a = sort_players_for_board(&map.team_a_players);
    let sorted_b = sort_players_for_board(&map.team_b_players);
    let mvp_a = sorted_a.first().copied();
    let mvp_b = sorted_b.first().copied();
    let rest_a = sorted_a.get(1..sorted_a.len().min(5)).unwrap_or(&[]);
    let rest_b = sorted_b.get(1..sorted_b.len().min(5)).unwrap_or(&[]);
    let map_splash = assets
        .map_splashes
        .get(&normalize_lookup(&map.map_name))
        .map(String::as_str);

    let mut nodes = vec![
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"#),
        "<defs>".to_owned(),
        r##"  <linearGradient id="hero-scrim-l" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#000000" stop-opacity="0"/><stop offset="60%" stop-color="#000000" stop-opacity="0.18"/><stop offset="100%" stop-color="#000000" stop-opacity="0.82"/></linearGradient>"##.to_owned(),
        format!(
            r#"  <clipPath id="hero-clip-l"><rect x="0" y="{mvp_y}" width="510" height="{mvp_h}"/></clipPath>"#
        ),
        format!(
            r#"  <clipPath id="hero-clip-r"><rect x="690" y="{mvp_y}" width="510" height="{mvp_h}"/></clipPath>"#
        ),
        "</defs>".to_owned(),
        format!(r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="{OUTER_BG}"/>"#),
        render_vct_header_svg(series, map, assets, header_h),
        format!(r#"<rect x="0" y="{mvp_y}" width="510" height="{mvp_h}" fill="{ROW_DARK}"/>"#),
        format!(
            r#"<rect x="{center_band_x}" y="{mvp_y}" width="{center_band_w}" height="{mvp_h}" fill="{SURFACE}"/>"#
        ),
        format!(r#"<rect x="690" y="{mvp_y}" width="510" height="{mvp_h}" fill="{ROW_DARK}"/>"#),
        format!(
            r#"<line x1="{center_band_x}" y1="{mvp_y}" x2="{center_band_x}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
            mvp_y + mvp_h
        ),
        format!(
            r#"<line x1="{}" y1="{mvp_y}" x2="{}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
            center_band_x + center_band_w,
            center_band_x + center_band_w,
            mvp_y + mvp_h
        ),
        format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{MUTED}" letter-spacing="1.2">KD</text>"#,
            mvp_y + 56
        ),
        format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{MUTED}" letter-spacing="1.2">ACS</text>"#,
            mvp_y + 106
        ),
        format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{MUTED}" letter-spacing="1.2">FIRST KILLS</text>"#,
            mvp_y + 156
        ),
    ];

    if let Some(mvp_a) = mvp_a {
        let key = normalize_lookup(&mvp_a.agent);
        if let Some(full_a) = assets.agent_portraits.get(&key) {
            nodes.push(format!(
                r#"<image href="{full_a}" x="18" y="{}" width="460" height="420" preserveAspectRatio="xMidYMin meet" clip-path="url(#hero-clip-l)"/>"#,
                mvp_y - 12
            ));
            nodes.push(format!(
                r#"<rect x="0" y="{mvp_y}" width="420" height="{mvp_h}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-l)"/>"#
            ));
        } else if let Some(icon_a) = assets.agent_icons.get(&key) {
            nodes.push(format!(
                r#"<image href="{icon_a}" x="148" y="{mvp_y}" width="190" height="190" preserveAspectRatio="xMidYMid meet" clip-path="url(#hero-clip-l)"/>"#
            ));
            nodes.push(format!(
                r#"<rect x="0" y="{mvp_y}" width="380" height="{mvp_h}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-l)"/>"#
            ));
        }
        let ign_size = if mvp_a.ign.encode_utf16().count() > 10 {
            22
        } else {
            28
        };
        nodes.push(format!(
            r#"<rect x="0" y="{}" width="82" height="28" fill="{GOLD}"/>"#,
            mvp_y + 10
        ));
        nodes.push(format!(
            r#"<text x="41" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{WHITE}" letter-spacing="1.2">MVP</text>"#,
            mvp_y + 29
        ));
        nodes.push(format!(
            r#"<text x="26" y="{}" font-family="{FONT}" font-size="12.5" font-weight="600" fill="{GOLD}" letter-spacing="1.2">{}</text>"#,
            mvp_y + 144,
            escape_xml(&mvp_a.agent.to_uppercase())
        ));
        nodes.push(format!(
            r#"<text x="26" y="{}" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 174,
            escape_xml(&take_chars(&mvp_a.ign, 14).to_uppercase())
        ));
        nodes.push(format!(
            r#"<text x="488" y="{}" text-anchor="end" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}/{}</text>"#,
            mvp_y + 60,
            mvp_a.kills,
            mvp_a.deaths
        ));
        nodes.push(format!(
            r#"<text x="488" y="{}" text-anchor="end" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 110,
            mvp_a.acs
        ));
        nodes.push(format!(
            r#"<text x="488" y="{}" text-anchor="end" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 160,
            mvp_a.first_kills
        ));
    }

    if let Some(mvp_b) = mvp_b {
        let key = normalize_lookup(&mvp_b.agent);
        if let Some(full_b) = assets.agent_portraits.get(&key) {
            nodes.push(format!(
                r#"<image href="{full_b}" x="722" y="{}" width="460" height="420" preserveAspectRatio="xMidYMin meet" clip-path="url(#hero-clip-r)"/>"#,
                mvp_y - 12
            ));
            nodes.push(format!(
                r#"<rect x="780" y="{mvp_y}" width="420" height="{mvp_h}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-r)"/>"#
            ));
        } else if let Some(icon_b) = assets.agent_icons.get(&key) {
            nodes.push(format!(
                r#"<image href="{icon_b}" x="862" y="{mvp_y}" width="190" height="190" preserveAspectRatio="xMidYMid meet" clip-path="url(#hero-clip-r)"/>"#
            ));
            nodes.push(format!(
                r#"<rect x="820" y="{mvp_y}" width="380" height="{mvp_h}" fill="url(#hero-scrim-l)" clip-path="url(#hero-clip-r)"/>"#
            ));
        }
        let ign_size = if mvp_b.ign.encode_utf16().count() > 10 {
            22
        } else {
            28
        };
        nodes.push(format!(
            r#"<rect x="1118" y="{}" width="82" height="28" fill="{GOLD}"/>"#,
            mvp_y + 10
        ));
        nodes.push(format!(
            r#"<text x="1159" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{WHITE}" letter-spacing="1.2">MVP</text>"#,
            mvp_y + 29
        ));
        nodes.push(format!(
            r#"<text x="1174" y="{}" text-anchor="end" font-family="{FONT}" font-size="12.5" font-weight="600" fill="{GOLD}" letter-spacing="1.2">{}</text>"#,
            mvp_y + 144,
            escape_xml(&mvp_b.agent.to_uppercase())
        ));
        nodes.push(format!(
            r#"<text x="1174" y="{}" text-anchor="end" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 174,
            escape_xml(&take_chars(&mvp_b.ign, 14).to_uppercase())
        ));
        nodes.push(format!(
            r#"<text x="712" y="{}" text-anchor="start" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}/{}</text>"#,
            mvp_y + 60,
            mvp_b.kills,
            mvp_b.deaths
        ));
        nodes.push(format!(
            r#"<text x="712" y="{}" text-anchor="start" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 110,
            mvp_b.acs
        ));
        nodes.push(format!(
            r#"<text x="712" y="{}" text-anchor="start" font-family="{FONT}" font-size="30" font-weight="700" fill="{WHITE}">{}</text>"#,
            mvp_y + 160,
            mvp_b.first_kills
        ));
    }

    nodes.push(format!(
        r#"<rect x="0" y="{}" width="1200" height="2" fill="{HEADER_RULE}"/>"#,
        lower_y - 2
    ));
    nodes.push(format!(
        r#"<rect x="{left_w}" y="{lower_y}" width="{}" height="{lower_h}" fill="{ROW_DARK}"/>"#,
        WIDTH - left_w - right_w
    ));
    nodes.push(format!(
        r#"<rect x="{center_band_x}" y="{lower_y}" width="{center_band_w}" height="{lower_h}" fill="{SURFACE}"/>"#
    ));
    nodes.push(format!(
        r#"<line x1="{center_band_x}" y1="{lower_y}" x2="{center_band_x}" y2="{HEIGHT}" stroke="{RULE}" stroke-width="1"/>"#
    ));
    nodes.push(format!(
        r#"<line x1="{}" y1="{lower_y}" x2="{}" y2="{HEIGHT}" stroke="{RULE}" stroke-width="1"/>"#,
        center_band_x + center_band_w,
        center_band_x + center_band_w
    ));
    nodes.push(render_vertical_map_panel_svg(
        &map.map_name,
        map_splash,
        0,
        lower_y,
        left_w,
        lower_h,
    ));
    nodes.push(render_right_vct_strip_svg(
        WIDTH - right_w,
        lower_y,
        right_w,
        lower_h,
        1.85,
    ));

    let row_h = lower_h as f64 / 4.0;
    let icon_size = row_h.floor() as i64 - 4;
    for i in 0..4 {
        let ry = lower_y as f64 + i as f64 * row_h;
        let p_a = rest_a.get(i).copied();
        let p_b = rest_b.get(i).copied();

        if i > 0 {
            nodes.push(format!(
                r#"<line x1="{left_w}" y1="{}" x2="{}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
                fmt_num(ry),
                WIDTH - right_w,
                fmt_num(ry)
            ));
        }

        nodes.push(format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{MUTED}" letter-spacing="1.2">KD</text>"#,
            fmt_num(ry + 34.0)
        ));
        nodes.push(format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{MUTED}" letter-spacing="1.2">ACS</text>"#,
            fmt_num(ry + 66.0)
        ));

        if let Some(p_a) = p_a {
            let icon_a = assets.agent_icons.get(&normalize_lookup(&p_a.agent));
            let icon_y = fmt_num(ry + 2.0);
            nodes.push(format!(
                r##"<rect x="{}" y="{icon_y}" width="{icon_size}" height="{icon_size}" fill="#1a1917"/>"##,
                left_w + 2
            ));
            if let Some(uri) = icon_a {
                nodes.push(format!(
                    r#"<image href="{uri}" x="{}" y="{icon_y}" width="{icon_size}" height="{icon_size}" preserveAspectRatio="xMidYMid slice"/>"#,
                    left_w + 2
                ));
            } else {
                nodes.push(format!(
                    r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{GOLD}">{}</text>"#,
                    fmt_num(left_w as f64 + row_h / 2.0),
                    fmt_num(ry + row_h / 2.0 + 5.0),
                    escape_xml(&take_chars(&p_a.agent, 3).to_uppercase())
                ));
            }
            let text_x = fmt_num(left_w as f64 + row_h + 10.0);
            nodes.push(format!(
                r#"<text x="{text_x}" y="{}" font-family="{FONT}" font-size="11" font-weight="600" fill="{GOLD}" letter-spacing="0.8">{}</text>"#,
                fmt_num(ry + 35.0),
                escape_xml(&p_a.agent.to_uppercase())
            ));
            nodes.push(format!(
                r#"<text x="{text_x}" y="{}" font-family="{FONT}" font-size="16" font-weight="700" fill="{WHITE}">{}</text>"#,
                fmt_num(ry + 57.0),
                escape_xml(&take_chars(&p_a.ign, 13).to_uppercase())
            ));
            nodes.push(format!(
                r#"<text x="492" y="{}" text-anchor="end" font-family="{FONT}" font-size="21" font-weight="700" fill="{WHITE}">{}/{}</text>"#,
                fmt_num(ry + 37.0),
                p_a.kills,
                p_a.deaths
            ));
            nodes.push(format!(
                r#"<text x="492" y="{}" text-anchor="end" font-family="{FONT}" font-size="21" font-weight="700" fill="{WHITE}">{}</text>"#,
                fmt_num(ry + 69.0),
                p_a.acs
            ));
        }

        if let Some(p_b) = p_b {
            let right_edge = WIDTH - right_w;
            let icon_b = assets.agent_icons.get(&normalize_lookup(&p_b.agent));
            let icon_x = right_edge - icon_size - 2;
            let icon_y = fmt_num(ry + 2.0);
            nodes.push(format!(
                r##"<rect x="{icon_x}" y="{icon_y}" width="{icon_size}" height="{icon_size}" fill="#1a1917"/>"##
            ));
            if let Some(uri) = icon_b {
                nodes.push(format!(
                    r#"<image href="{uri}" x="{icon_x}" y="{icon_y}" width="{icon_size}" height="{icon_size}" preserveAspectRatio="xMidYMid slice"/>"#
                ));
            } else {
                nodes.push(format!(
                    r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{GOLD}">{}</text>"#,
                    fmt_num(icon_x as f64 + icon_size as f64 / 2.0),
                    fmt_num(ry + row_h / 2.0 + 5.0),
                    escape_xml(&take_chars(&p_b.agent, 3).to_uppercase())
                ));
            }
            nodes.push(format!(
                r#"<text x="708" y="{}" text-anchor="start" font-family="{FONT}" font-size="21" font-weight="700" fill="{WHITE}">{}/{}</text>"#,
                fmt_num(ry + 37.0),
                p_b.kills,
                p_b.deaths
            ));
            nodes.push(format!(
                r#"<text x="708" y="{}" text-anchor="start" font-family="{FONT}" font-size="21" font-weight="700" fill="{WHITE}">{}</text>"#,
                fmt_num(ry + 69.0),
                p_b.acs
            ));
            nodes.push(format!(
                r#"<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="11" font-weight="600" fill="{GOLD}" letter-spacing="0.8">{}</text>"#,
                icon_x - 10,
                fmt_num(ry + 35.0),
                escape_xml(&p_b.agent.to_uppercase())
            ));
            nodes.push(format!(
                r#"<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="16" font-weight="700" fill="{WHITE}">{}</text>"#,
                icon_x - 10,
                fmt_num(ry + 57.0),
                escape_xml(&take_chars(&p_b.ign, 13).to_uppercase())
            ));
        }
    }

    if map.team_a_players.is_empty() && map.team_b_players.is_empty() {
        nodes.push(format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" fill="{MUTED}">Player stats unavailable</text>"#,
            fmt_num(lower_y as f64 + lower_h as f64 / 2.0)
        ));
    }

    nodes.push("</svg>".to_owned());
    Ok(nodes.join("\n"))
}

pub fn render_valorant_map_data_chart_png(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_valorant_map_data_chart_svg(series, map_number, assets)?;
    svg_to_png_direct(&svg)
}

struct VctMvpCardData {
    ign: String,
    team_id: String,
    team_name: String,
    team_code: String,
    agent: String,
    subtitle: String,
    portrait_uri: Option<String>,
    stats: [(&'static str, String); 6],
}

fn build_vct_mvp_card_svg(data: &VctMvpCardData, assets: &ValorantChartAssetBundle) -> String {
    const WIDTH: i64 = 1200;
    const HEIGHT: i64 = 675;
    let card_x = 76;
    let card_y = 62;
    let card_w = 1048;
    let card_h = 551;
    let left_w = 316;
    let right_x = card_x + left_w;
    let right_w = card_w - left_w;
    let header_h = 162;
    let div_bar_h = 5;
    let table_y = card_y + header_h + div_bar_h;
    let table_h = card_h - header_h - div_bar_h;
    let row_h = table_h as f64 / 6.0;

    let team_logo = assets
        .team_logos
        .get(&data.team_id)
        .or_else(|| assets.team_logos.get(&data.team_code))
        .map(String::as_str);
    let agent_key = normalize_lookup(&data.agent);
    let agent_full = assets.agent_portraits.get(&agent_key).map(String::as_str);
    let agent_icon = assets.agent_icons.get(&agent_key).map(String::as_str);
    let ign_upper = take_chars(&data.ign, 16).to_uppercase();
    let ign_font_size = if ign_upper.encode_utf16().count() > 10 {
        40
    } else {
        52
    };

    let mut nodes = vec![
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"#),
        "<defs>".to_owned(),
        r##"  <linearGradient id="studio-bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#3a3322"/><stop offset="28%" stop-color="#141310"/><stop offset="68%" stop-color="#221e14"/><stop offset="100%" stop-color="#5c5033"/></linearGradient>"##.to_owned(),
        r##"  <linearGradient id="studio-beam-l" x1="0" y1="0" x2="1" y2="0.6"><stop offset="0%" stop-color="#c5b283" stop-opacity="0.28"/><stop offset="55%" stop-color="#c5b283" stop-opacity="0"/></linearGradient>"##.to_owned(),
        r##"  <linearGradient id="studio-beam-r" x1="1" y1="1" x2="0" y2="0.3"><stop offset="0%" stop-color="#c5b283" stop-opacity="0.34"/><stop offset="55%" stop-color="#c5b283" stop-opacity="0"/></linearGradient>"##.to_owned(),
        r##"  <linearGradient id="mvp-hdr-grad" x1="0" y1="0" x2="1" y2="0"><stop offset="0%" stop-color="#1b1b19"/><stop offset="70%" stop-color="#26241f"/><stop offset="100%" stop-color="#332f26"/></linearGradient>"##.to_owned(),
        r##"  <linearGradient id="mvp-left-grad" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#1b1915"/><stop offset="100%" stop-color="#10100f"/></linearGradient>"##.to_owned(),
        format!(
            r#"  <clipPath id="mvp-portrait-clip"><rect x="{card_x}" y="{card_y}" width="{left_w}" height="{card_h}"/></clipPath>"#
        ),
        format!(
            r#"  <clipPath id="mvp-agent-clip"><rect x="{right_x}" y="{card_y}" width="{right_w}" height="{header_h}"/></clipPath>"#
        ),
        "</defs>".to_owned(),
        format!(r#"<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#studio-bg)"/>"#),
        format!(r#"<polygon points="0,0 560,0 180,{HEIGHT} 0,{HEIGHT}" fill="url(#studio-beam-l)"/>"#),
        format!(r#"<polygon points="620,{HEIGHT} {WIDTH},160 {WIDTH},{HEIGHT}" fill="url(#studio-beam-r)"/>"#),
        format!(
            r##"<rect x="{}" y="{}" width="{card_w}" height="{card_h}" rx="4" fill="#000000" fill-opacity="0.48"/>"##,
            card_x + 6,
            card_y + 10
        ),
        format!(
            r##"<rect x="{card_x}" y="{card_y}" width="{card_w}" height="{card_h}" fill="{SURFACE}" stroke="#353027" stroke-width="1"/>"##
        ),
        format!(
            r#"<rect x="{card_x}" y="{card_y}" width="{left_w}" height="{card_h}" fill="url(#mvp-left-grad)"/>"#
        ),
        format!(
            r#"<line x1="{card_x}" y1="{}" x2="{}" y2="{}" stroke="{GOLD}" stroke-opacity="0.12" stroke-width="1.5"/>"#,
            card_y + 140,
            card_x + left_w,
            card_y + 20
        ),
    ];

    if data.portrait_uri.is_none() {
        if let Some(logo) = team_logo {
            nodes.push(format!(
                r#"<image href="{logo}" x="{}" y="{}" width="200" height="200" preserveAspectRatio="xMidYMid meet" opacity="0.08" clip-path="url(#mvp-portrait-clip)"/>"#,
                card_x + ((left_w - 200) as f64 / 2.0).round() as i64,
                card_y + 46
            ));
        }
    }

    if let Some(portrait_uri) = data.portrait_uri.as_deref() {
        nodes.push(format!(
            r#"<image href="{portrait_uri}" x="{card_x}" y="{}" width="{left_w}" height="{}" preserveAspectRatio="xMidYMax slice" clip-path="url(#mvp-portrait-clip)"/>"#,
            card_y + 12,
            card_h - 12
        ));
    } else if let Some(fallback_left) = agent_full.or(agent_icon) {
        nodes.push(format!(
            r#"<image href="{fallback_left}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="xMidYMax slice" clip-path="url(#mvp-portrait-clip)"/>"#,
            card_x - 24,
            card_y + 34,
            left_w + 48,
            card_h - 34
        ));
    } else {
        nodes.push(format!(
            r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="84" font-weight="700" fill="{GOLD}" fill-opacity="0.82">{}</text>"#,
            fmt_num(card_x as f64 + left_w as f64 / 2.0),
            fmt_num(card_y as f64 + card_h as f64 / 2.0 + 16.0),
            escape_xml(&take_chars(&data.ign, 2).to_uppercase())
        ));
        nodes.push(format!(
            r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{MUTED}" letter-spacing="2">{}</text>"#,
            fmt_num(card_x as f64 + left_w as f64 / 2.0),
            fmt_num(card_y as f64 + card_h as f64 / 2.0 + 56.0),
            escape_xml(&data.team_code.to_uppercase())
        ));
    }

    nodes.push(format!(
        r#"<rect x="{right_x}" y="{card_y}" width="{right_w}" height="{header_h}" fill="url(#mvp-hdr-grad)"/>"#
    ));
    if let Some(full) = agent_full {
        nodes.push(format!(
            r#"<image href="{full}" x="{}" y="{}" width="372" height="340" preserveAspectRatio="xMidYMin meet" clip-path="url(#mvp-agent-clip)"/>"#,
            right_x + right_w - 310,
            card_y - 10
        ));
    } else if let Some(icon) = agent_icon {
        nodes.push(format!(
            r#"<image href="{icon}" x="{}" y="{card_y}" width="162" height="162" preserveAspectRatio="xMidYMid meet" clip-path="url(#mvp-agent-clip)"/>"#,
            right_x + right_w - 170
        ));
    }

    nodes.push(render_team_logo_box(
        (right_x + 32) as f64,
        (card_y + 22) as f64,
        28.0,
        &data.team_code,
        team_logo,
    ));
    nodes.push(format!(
        r#"<text x="{}" y="{}" font-family="{FONT}" font-size="15.5" font-weight="700" fill="{WHITE}" letter-spacing="1.2">{}</text>"#,
        right_x + 72,
        card_y + 42,
        escape_xml(&data.team_name.to_uppercase())
    ));
    nodes.push(format!(
        r#"<text x="{}" y="{}" font-family="{FONT}" font-size="{ign_font_size}" font-weight="700" fill="{WHITE}" letter-spacing="1">{}</text>"#,
        right_x + 32,
        card_y + 106,
        escape_xml(&ign_upper)
    ));
    nodes.push(format!(
        r##"<text x="{}" y="{}" font-family="{FONT}" font-size="14.5" font-weight="600" fill="#d8d2c5" letter-spacing="1.4">{}</text>"##,
        right_x + 32,
        card_y + 138,
        escape_xml(&data.subtitle)
    ));
    nodes.push(format!(
        r#"<rect x="{right_x}" y="{}" width="{right_w}" height="{div_bar_h}" fill="{DIVIDER_BAR}"/>"#,
        card_y + header_h
    ));
    nodes.push(format!(
        r#"<line x1="{right_x}" y1="{card_y}" x2="{right_x}" y2="{}" stroke="{RULE}" stroke-width="1"/>"#,
        card_y + card_h
    ));

    let half_w = right_w as f64 / 2.0;
    for (idx, (label, value)) in data.stats.iter().enumerate() {
        let ry = table_y as f64 + idx as f64 * row_h;
        nodes.push(format!(
            r#"<rect x="{right_x}" y="{}" width="{}" height="{}" fill="{ROW_CENTER}"/>"#,
            fmt_num(ry),
            fmt_num(half_w),
            fmt_num(row_h)
        ));
        nodes.push(format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{PURE_BLACK}"/>"#,
            fmt_num(right_x as f64 + half_w),
            fmt_num(ry),
            fmt_num(half_w),
            fmt_num(row_h)
        ));
        nodes.push(format!(
            r##"<text x="{}" y="{}" font-family="{FONT}" font-size="18.5" font-weight="700" fill="#f0ede6" letter-spacing="1">{}</text>"##,
            right_x + 32,
            fmt_num(ry + row_h / 2.0 + 7.0),
            escape_xml(label)
        ));
        nodes.push(format!(
            r#"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="31" font-weight="700" fill="{WHITE}">{}</text>"#,
            fmt_num(right_x as f64 + half_w + half_w / 2.0),
            fmt_num(ry + row_h / 2.0 + 11.0),
            escape_xml(value)
        ));
        if idx > 0 {
            nodes.push(format!(
                r##"<line x1="{right_x}" y1="{}" x2="{}" y2="{}" stroke="#292825" stroke-width="1"/>"##,
                fmt_num(ry),
                right_x + right_w,
                fmt_num(ry)
            ));
        }
    }

    nodes.push("</svg>".to_owned());
    nodes.join("\n")
}

fn build_valorant_series_mvp_card_data(
    series: &ValorantSeriesSummary,
    assets: &ValorantChartAssetBundle,
) -> Option<VctMvpCardData> {
    if !series.completed {
        return None;
    }
    let mvp = series.mvp.as_ref()?;
    Some(VctMvpCardData {
        ign: mvp.ign.clone(),
        team_id: mvp.team_id.clone(),
        team_name: mvp.team_name.clone(),
        team_code: mvp.team_code.clone(),
        agent: mvp.primary_agent.clone(),
        subtitle: format!(
            "MVP OF THE SERIES  •  {} {}-{} {}",
            series.team_a.code.to_uppercase(),
            series.team_a.map_wins,
            series.team_b.map_wins,
            series.team_b.code.to_uppercase()
        ),
        portrait_uri: assets.mvp_portrait.clone(),
        stats: [
            ("ACS", mvp.avg_acs.to_string()),
            ("KILLS", mvp.total_kills.to_string()),
            ("DEATHS", mvp.total_deaths.to_string()),
            ("HS%", format_decimal_one_or_dash(mvp.avg_hs_pct)),
            ("DMG/RND", mvp.avg_adr.to_string()),
            ("KAST %", format_decimal_one_or_dash(mvp.avg_kast_pct)),
        ],
    })
}

fn build_valorant_map_mvp_card_data(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Option<VctMvpCardData> {
    let map = series.maps.iter().find(|m| m.map_number == map_number)?;
    let map_mvp = compute_valorant_map_mvp(map, &series.team_a, &series.team_b, None)?;
    let fallback_series_portrait = series.mvp.as_ref().and_then(|mvp| {
        mvp.ign
            .eq_ignore_ascii_case(&map_mvp.ign)
            .then(|| assets.mvp_portrait.clone())
            .flatten()
    });
    Some(VctMvpCardData {
        ign: map_mvp.ign,
        team_id: map_mvp.team_id,
        team_name: map_mvp.team_name,
        team_code: map_mvp.team_code,
        agent: map_mvp.agent,
        subtitle: format!("MVP OF THE MAP  •  {}", map.map_name.to_uppercase()),
        portrait_uri: assets
            .map_mvp_portraits
            .get(&map_number)
            .cloned()
            .or(fallback_series_portrait),
        stats: [
            ("ACS", map_mvp.acs.to_string()),
            ("KILLS", map_mvp.kills.to_string()),
            ("DEATHS", map_mvp.deaths.to_string()),
            ("HS%", format_decimal_one_or_dash(map_mvp.hs_pct)),
            ("DMG/RND", map_mvp.adr.to_string()),
            ("KAST %", format_decimal_one_or_dash(map_mvp.kast_pct)),
        ],
    })
}

/// Image #1 — Post-Series MVP Card (1200x675).
/// Strict rule: ONLY generated after the entire BO3/BO5 series completes.
pub fn build_valorant_series_mvp_card_svg(
    series: &ValorantSeriesSummary,
    assets: &ValorantChartAssetBundle,
) -> Option<String> {
    let data = build_valorant_series_mvp_card_data(series, assets)?;
    Some(build_vct_mvp_card_svg(&data, assets))
}

pub fn render_valorant_series_mvp_card_png(
    series: &ValorantSeriesSummary,
    assets: &ValorantChartAssetBundle,
) -> Result<Option<Vec<u8>>, RenderError> {
    let Some(svg) = build_valorant_series_mvp_card_svg(series, assets) else {
        return Ok(None);
    };
    svg_to_png_direct(&svg).map(Some)
}

/// Image #1 — Per-Map MVP Card (1200x675).
pub fn build_valorant_map_mvp_card_svg(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Option<String> {
    let data = build_valorant_map_mvp_card_data(series, map_number, assets)?;
    Some(build_vct_mvp_card_svg(&data, assets))
}

pub fn render_valorant_map_mvp_card_png(
    series: &ValorantSeriesSummary,
    map_number: u32,
    assets: &ValorantChartAssetBundle,
) -> Result<Option<Vec<u8>>, RenderError> {
    let Some(svg) = build_valorant_map_mvp_card_svg(series, map_number, assets) else {
        return Ok(None);
    };
    svg_to_png_direct(&svg).map(Some)
}
