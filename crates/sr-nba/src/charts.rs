//! NBA shot chart, lead timeline, and quarter/team comparison SVG generators and PNG helpers
//! matching `src/core/nbaCharts.ts`.

use std::collections::HashMap;
use std::fmt::Write;

use sr_render::{escape_xml, svg_to_png_direct, RenderError};

use crate::espn_schemas::{js_round, parse_float_js};
use crate::summary::{
    summarize_shot_zones, NbaGameSummary, NbaShotEvent, NbaTeamSummary, ShotZone, ESPN_BASELINE_Y,
    ESPN_CORNER_BREAK_Y, ESPN_HALF_COURT_Y, ESPN_PAINT_TOP_Y, ESPN_RIM_X, ESPN_RIM_Y,
};

const FONT_STACK: &str = "DejaVu Sans, Arial, Helvetica, sans-serif";
const BG_COLOR: &str = "#1e2124";
const PANEL_BG: &str = "#282b30";
const LINE_COLOR: &str = "#4e545c";
const TEXT_PRIMARY: &str = "#f2f3f5";
const TEXT_MUTED: &str = "#b5bac1";
const MADE_COLOR: &str = "#22c55e";
const MISS_COLOR: &str = "#ef4444";

fn fmt1(v: f64) -> String {
    let s = format!("{v:.1}");
    if s == "-0.0" {
        "0.0".to_owned()
    } else {
        s
    }
}

fn fmt_num(v: f64) -> String {
    if v == 0.0 {
        "0".to_owned()
    } else {
        v.to_string()
    }
}

fn brighten_if_dark(hex: &str, fallback: &str) -> String {
    let clean = hex.replace('#', "");
    if clean.len() != 6 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return fallback.to_owned();
    }
    let Ok(r) = u8::from_str_radix(&clean[0..2], 16) else {
        return fallback.to_owned();
    };
    let Ok(g) = u8::from_str_radix(&clean[2..4], 16) else {
        return fallback.to_owned();
    };
    let Ok(b) = u8::from_str_radix(&clean[4..6], 16) else {
        return fallback.to_owned();
    };
    let lum = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
    if lum >= 88.0 {
        return format!("#{clean}");
    }
    let boost = |c: u8| -> u8 {
        let cf = c as f64;
        js_round(cf + (255.0 - cf) * 0.48).clamp(0, 255) as u8
    };
    format!("#{:02x}{:02x}{:02x}", boost(r), boost(g), boost(b))
}

fn jitter_shot_position(shot: &NbaShotEvent, occ_index: usize) -> (f64, f64) {
    if occ_index == 0 {
        return (shot.x, shot.y);
    }
    let angle = occ_index as f64 * 2.399963229728653;
    let radius = (0.34 + (occ_index - 1) as f64 * 0.08).min(0.65);
    let jx = (shot.x + angle.cos() * radius).clamp(0.3, 49.7);
    let jy = (shot.y + angle.sin() * radius).clamp(ESPN_BASELINE_Y + 0.3, ESPN_HALF_COURT_Y - 0.3);
    (jx, jy)
}

fn render_half_court_group(
    team: &NbaTeamSummary,
    shots: &[&NbaShotEvent],
    panel_x: f64,
    panel_y: f64,
    panel_w: f64,
    accent_color: &str,
    subtitle: Option<&str>,
) -> (String, f64) {
    let court_pad_x = 12.0;
    let court_header_h = 50.0;
    let court_pad_bottom = 12.0;
    let court_w = panel_w - court_pad_x * 2.0;
    let scale = court_w / 50.0;
    let court_range_y = ESPN_HALF_COURT_Y - ESPN_BASELINE_Y; // 47 ft regulation half-court
    let court_h = court_range_y * scale;
    let panel_h = court_header_h + court_h + court_pad_bottom;

    let court_x = panel_x + court_pad_x;
    let court_y = panel_y + court_header_h;

    let to_px_x = |x: f64| court_x + x * scale;
    let to_px_y = |y: f64| court_y + (y - ESPN_BASELINE_Y) * scale;

    let rim_x = to_px_x(ESPN_RIM_X);
    let rim_y = to_px_y(ESPN_RIM_Y);
    let backboard_y = to_px_y(-0.25);
    let paint_x = to_px_x(17.0);
    let paint_w = 16.0 * scale;
    let paint_top_y = to_px_y(ESPN_BASELINE_Y);
    let paint_bottom_y = to_px_y(ESPN_PAINT_TOP_Y);
    let paint_h = paint_bottom_y - paint_top_y;
    let ft_r = 6.0 * scale;
    let restricted_r = 4.0 * scale;
    let arc_corner_left_x = to_px_x(3.0);
    let arc_corner_right_x = to_px_x(47.0);
    let arc_corner_bottom_y = to_px_y(ESPN_CORNER_BREAK_Y);
    let three_r = 23.75 * scale;
    let half_court_y = to_px_y(ESPN_HALF_COURT_Y);

    let lane_hash_marks = [3.0, 4.0, 7.0, 10.0]
        .iter()
        .map(|y_ft| {
            let py = fmt1(to_px_y(*y_ft));
            let tick = 0.6 * scale;
            format!(
                "<line x1=\"{}\" y1=\"{py}\" x2=\"{}\" y2=\"{py}\" stroke=\"{LINE_COLOR}\" stroke-width=\"1.2\"/>\n      <line x1=\"{}\" y1=\"{py}\" x2=\"{}\" y2=\"{py}\" stroke=\"{LINE_COLOR}\" stroke-width=\"1.2\"/>",
                fmt1(paint_x - tick),
                fmt1(paint_x),
                fmt1(paint_x + paint_w),
                fmt1(paint_x + paint_w + tick)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let owned_shots: Vec<NbaShotEvent> = shots.iter().map(|s| (*s).clone()).collect();
    let zones = summarize_shot_zones(&owned_shots);
    let total_made = shots.iter().filter(|s| s.made).count();
    let total_pct_str = if !shots.is_empty() {
        fmt1((total_made as f64 / shots.len() as f64) * 100.0)
    } else {
        "0.0".to_owned()
    };

    let mut seen_counts: HashMap<String, usize> = HashMap::new();
    let shot_marks = shots
        .iter()
        .map(|shot| {
            let coord_key = format!("{}:{}", fmt_num(shot.x), fmt_num(shot.y));
            let occ = seen_counts.get(&coord_key).copied().unwrap_or(0);
            seen_counts.insert(coord_key, occ + 1);
            let (px, py) = jitter_shot_position(shot, occ);
            let cx = fmt1(to_px_x(px));
            let cy = fmt1(to_px_y(py));
            if shot.made {
                format!(
                    "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"3.9\" fill=\"{MADE_COLOR}\" fill-opacity=\"0.88\" stroke=\"#0f172a\" stroke-width=\"0.9\"/>"
                )
            } else {
                let n_cx = parse_float_js(Some(&cx), 0.0);
                let n_cy = parse_float_js(Some(&cy), 0.0);
                let d = 3.0;
                format!(
                    "<path d=\"M {} {} L {} {} M {} {} L {} {}\" stroke=\"{MISS_COLOR}\" stroke-width=\"1.6\" stroke-opacity=\"0.78\" stroke-linecap=\"round\"/>",
                    fmt1(n_cx - d),
                    fmt1(n_cy - d),
                    fmt1(n_cx + d),
                    fmt1(n_cy + d),
                    fmt1(n_cx + d),
                    fmt1(n_cy - d),
                    fmt1(n_cx - d),
                    fmt1(n_cy + d)
                )
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let zone_specs = [
        (ShotZone::Paint, to_px_x(25.0), to_px_y(11.2)),
        (ShotZone::Midrange, to_px_x(25.0), to_px_y(19.2)),
        (ShotZone::LeftCorner3, to_px_x(9.2), to_px_y(2.8)),
        (ShotZone::RightCorner3, to_px_x(40.8), to_px_y(2.8)),
        (ShotZone::AboveBreak3, to_px_x(25.0), to_px_y(32.5)),
    ];
    let zone_badges = zone_specs
        .iter()
        .filter_map(|(zone_key, x, y)| {
            let z = zones.get(*zone_key);
            if z.attempts == 0 {
                return None;
            }
            let text = format!("{}/{} ({}%)", z.made, z.attempts, z.pct);
            let bw = (text.encode_utf16().count() as f64 * 6.4 + 12.0).max(76.0);
            Some(format!(
                "<g>\n        <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"18\" rx=\"4\" fill=\"#111827\" fill-opacity=\"0.84\" stroke=\"{accent_color}\" stroke-width=\"1\"/>\n        <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"10.5\" font-weight=\"700\" fill=\"{TEXT_PRIMARY}\">{}</text>\n      </g>",
                fmt1(*x - bw / 2.0),
                fmt1(*y - 9.0),
                fmt1(bw),
                fmt1(*x),
                fmt1(*y + 3.0),
                escape_xml(&text)
            ))
        })
        .collect::<Vec<_>>()
        .join("\n");

    let header_title = format!("{} ({})", team.team_name, team.abbreviation);
    let owned_sub;
    let header_sub = match subtitle {
        Some(s) => s,
        None => {
            owned_sub = format!(
                "FG {total_made}/{} ({total_pct_str}%) • 3PT {}",
                shots.len(),
                team.stats.three_pt
            );
            &owned_sub
        }
    };

    let svg = format!(
        r##"
  <g>
    <rect x="{panel_x}" y="{panel_y}" width="{panel_w}" height="{panel_h_fmt}" rx="10" fill="{PANEL_BG}" stroke="#3a3f47" stroke-width="1"/>
    <text x="{title_x}" y="{title_y}" font-family="{FONT_STACK}" font-size="15" font-weight="700" fill="{accent_color}">{header_title_esc}</text>
    <text x="{title_x}" y="{sub_y}" font-family="{FONT_STACK}" font-size="11.5" fill="{TEXT_MUTED}">{header_sub_esc}</text>

    <rect x="{court_x}" y="{court_y}" width="{court_w}" height="{court_h_fmt}" fill="#22262b" stroke="{LINE_COLOR}" stroke-width="1.5"/>
    <rect x="{paint_x_fmt}" y="{paint_top_y_fmt}" width="{paint_w_fmt}" height="{paint_h_fmt}" fill="#2b3038" fill-opacity="0.55" stroke="{LINE_COLOR}" stroke-width="1.4"/>
    {lane_hash_marks}
    <path d="M {ft_l} {paint_bottom_y_fmt} A {ft_r_fmt} {ft_r_fmt} 0 0 0 {ft_r_x} {paint_bottom_y_fmt}" fill="none" stroke="{LINE_COLOR}" stroke-width="1.3"/>
    <path d="M {ft_l} {paint_bottom_y_fmt} A {ft_r_fmt} {ft_r_fmt} 0 0 1 {ft_r_x} {paint_bottom_y_fmt}" fill="none" stroke="{LINE_COLOR}" stroke-width="1.3" stroke-dasharray="4 4"/>
    <path d="M {rest_l} {rim_y_fmt} A {rest_r_fmt} {rest_r_fmt} 0 0 0 {rest_r_x} {rim_y_fmt}" fill="none" stroke="{LINE_COLOR}" stroke-width="1.3"/>
    <line x1="{arc_l}" y1="{paint_top_y_fmt}" x2="{arc_l}" y2="{arc_b}" stroke="{LINE_COLOR}" stroke-width="1.5"/>
    <line x1="{arc_r}" y1="{paint_top_y_fmt}" x2="{arc_r}" y2="{arc_b}" stroke="{LINE_COLOR}" stroke-width="1.5"/>
    <path d="M {arc_l} {arc_b} A {three_r_fmt} {three_r_fmt} 0 0 0 {arc_r} {arc_b}" fill="none" stroke="{LINE_COLOR}" stroke-width="1.5"/>
    <line x1="{x0}" y1="{y23}" x2="{x3}" y2="{y23}" stroke="{LINE_COLOR}" stroke-width="1.2"/>
    <line x1="{x47}" y1="{y23}" x2="{x50}" y2="{y23}" stroke="{LINE_COLOR}" stroke-width="1.2"/>
    <path d="M {ft_l} {hc_y} A {ft_r_fmt} {ft_r_fmt} 0 0 1 {ft_r_x} {hc_y}" fill="none" stroke="{LINE_COLOR}" stroke-width="1.3"/>
    <line x1="{bb_x1}" y1="{bb_y}" x2="{bb_x2}" y2="{bb_y}" stroke="{TEXT_MUTED}" stroke-width="2.2"/>
    <circle cx="{rim_x_fmt}" cy="{rim_y_fmt}" r="{rim_r}" fill="none" stroke="#f97316" stroke-width="2"/>

    {shot_marks}
    {zone_badges}
  </g>"##,
        panel_h_fmt = fmt1(panel_h),
        title_x = panel_x + 12.0,
        title_y = panel_y + 22.0,
        header_title_esc = escape_xml(&header_title),
        sub_y = panel_y + 38.0,
        header_sub_esc = escape_xml(header_sub),
        court_h_fmt = fmt1(court_h),
        paint_x_fmt = fmt1(paint_x),
        paint_top_y_fmt = fmt1(paint_top_y),
        paint_w_fmt = fmt1(paint_w),
        paint_h_fmt = fmt1(paint_h),
        ft_l = fmt1(rim_x - ft_r),
        ft_r_x = fmt1(rim_x + ft_r),
        paint_bottom_y_fmt = fmt1(paint_bottom_y),
        ft_r_fmt = fmt1(ft_r),
        rest_l = fmt1(rim_x - restricted_r),
        rest_r_x = fmt1(rim_x + restricted_r),
        rest_r_fmt = fmt1(restricted_r),
        rim_y_fmt = fmt1(rim_y),
        arc_l = fmt1(arc_corner_left_x),
        arc_r = fmt1(arc_corner_right_x),
        arc_b = fmt1(arc_corner_bottom_y),
        three_r_fmt = fmt1(three_r),
        x0 = fmt1(to_px_x(0.0)),
        x3 = fmt1(to_px_x(3.0)),
        x47 = fmt1(to_px_x(47.0)),
        x50 = fmt1(to_px_x(50.0)),
        y23 = fmt1(to_px_y(23.75)),
        hc_y = fmt1(half_court_y),
        bb_x1 = fmt1(to_px_x(22.0)),
        bb_x2 = fmt1(to_px_x(28.0)),
        bb_y = fmt1(backboard_y),
        rim_x_fmt = fmt1(rim_x),
        rim_r = fmt1(0.75 * scale),
    );

    (svg, panel_h)
}

pub fn build_nba_shot_chart_svg(summary: &NbaGameSummary, player_name: Option<&str>) -> String {
    let home_color = brighten_if_dark(&summary.home.color_hex, "#a78bfa");
    let away_color = brighten_if_dark(&summary.away.color_hex, "#60a5fa");
    let player_query = player_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    if let Some(ref query) = player_query {
        let matching_shots: Vec<&NbaShotEvent> = summary
            .shots
            .iter()
            .filter(|s| {
                s.player_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(query)
            })
            .collect();
        let matched_player_name = matching_shots
            .first()
            .and_then(|s| s.player_name.as_deref())
            .unwrap_or_else(|| player_name.unwrap_or("").trim());
        let matched_team_id = matching_shots
            .first()
            .map(|s| s.team_id.as_str())
            .unwrap_or(summary.home.team_id.as_str());
        let (team, accent) = if matched_team_id == summary.away.team_id {
            (&summary.away, away_color.as_str())
        } else {
            (&summary.home, home_color.as_str())
        };
        let made = matching_shots.iter().filter(|s| s.made).count();
        let pct_str = if !matching_shots.is_empty() {
            fmt1((made as f64 / matching_shots.len() as f64) * 100.0)
        } else {
            "0.0".to_owned()
        };
        let three_att = matching_shots
            .iter()
            .filter(|s| s.points_attempted == 3)
            .count();
        let three_made = matching_shots
            .iter()
            .filter(|s| s.points_attempted == 3 && s.made)
            .count();

        let width = 560;
        let panel_y = 50.0;
        let subtitle = format!(
            "{matched_player_name}: FG {made}/{} ({pct_str}%) • 3PT {three_made}/{three_att}",
            matching_shots.len()
        );
        let (court_svg, panel_h) = render_half_court_group(
            team,
            &matching_shots,
            36.0,
            panel_y,
            488.0,
            accent,
            Some(&subtitle),
        );
        let height = (panel_y + panel_h + 18.0).ceil() as u32;

        return format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
      <rect width="{width}" height="{height}" fill="{BG_COLOR}"/>
      <text x="24" y="30" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="{TEXT_PRIMARY}">NBA Shot Chart — {}</text>
      <circle cx="420" cy="24" r="4.5" fill="{MADE_COLOR}"/>
      <text x="430" y="28" font-family="{FONT_STACK}" font-size="11.5" fill="{TEXT_MUTED}">Made</text>
      <path d="M 480 20 L 487 27 M 487 20 L 480 27" stroke="{MISS_COLOR}" stroke-width="1.8"/>
      <text x="494" y="28" font-family="{FONT_STACK}" font-size="11.5" fill="{TEXT_MUTED}">Missed</text>
      {court_svg}
    </svg>"#,
            escape_xml(matched_player_name)
        );
    }

    let width = 960;
    let panel_y = 50.0;
    let panel_w = 450.0;
    let away_shots: Vec<&NbaShotEvent> = summary
        .shots
        .iter()
        .filter(|s| s.team_id == summary.away.team_id)
        .collect();
    let home_shots: Vec<&NbaShotEvent> = summary
        .shots
        .iter()
        .filter(|s| s.team_id == summary.home.team_id)
        .collect();

    let (left_court, panel_h) = render_half_court_group(
        &summary.away,
        &away_shots,
        20.0,
        panel_y,
        panel_w,
        &away_color,
        None,
    );
    let (right_court, _) = render_half_court_group(
        &summary.home,
        &home_shots,
        490.0,
        panel_y,
        panel_w,
        &home_color,
        None,
    );
    let height = (panel_y + panel_h + 18.0).ceil() as u32;

    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
    <rect width="{width}" height="{height}" fill="{BG_COLOR}"/>
    <text x="20" y="32" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="{TEXT_PRIMARY}">NBA Field Goal Shot Chart &amp; Zone FG%</text>
    <circle cx="775" cy="26" r="4.5" fill="{MADE_COLOR}"/>
    <text x="786" y="30" font-family="{FONT_STACK}" font-size="12" fill="{TEXT_MUTED}">Made</text>
    <path d="M 848 22 L 855 29 M 855 22 L 848 29" stroke="{MISS_COLOR}" stroke-width="1.8"/>
    <text x="862" y="30" font-family="{FONT_STACK}" font-size="12" fill="{TEXT_MUTED}">Missed</text>
    {left_court}
    {right_court}
  </svg>"#
    )
}

pub fn render_nba_shot_chart_png(
    summary: &NbaGameSummary,
    player_name: Option<&str>,
) -> Result<Vec<u8>, RenderError> {
    svg_to_png_direct(&build_nba_shot_chart_svg(summary, player_name))
}

pub fn build_nba_lead_chart_svg(summary: &NbaGameSummary) -> String {
    let width = 900.0;
    let height = 410.0;
    let pad_left = 64.0;
    let pad_right = 32.0;
    let pad_top = 76.0;
    let pad_bottom = 56.0;
    let plot_w = width - pad_left - pad_right;
    let plot_h = height - pad_top - pad_bottom;

    let home_color = brighten_if_dark(&summary.home.color_hex, "#a78bfa");
    let away_color = brighten_if_dark(&summary.away.color_hex, "#60a5fa");

    let total_sec = if summary.total_periods <= 4 {
        4.0 * 720.0
    } else {
        4.0 * 720.0 + (summary.total_periods - 4) as f64 * 300.0
    };
    let points = &summary.lead_timeline;
    let mut max_abs_diff = 10_i64
        .max(summary.home.stats.largest_lead)
        .max(summary.away.stats.largest_lead);
    for p in points {
        max_abs_diff = max_abs_diff.max(p.diff.abs());
    }
    let y_bound = ((max_abs_diff as f64) / 5.0).ceil() * 5.0;

    let to_x = |sec: f64| pad_left + (sec.clamp(0.0, total_sec) / total_sec) * plot_w;
    let to_y = |diff: f64| pad_top + ((y_bound - diff) / (2.0 * y_bound)) * plot_h;
    let zero_y = to_y(0.0);

    let mut path_coords = String::new();
    for (idx, p) in points.iter().enumerate() {
        if idx > 0 {
            path_coords.push(' ');
        }
        let cmd = if idx == 0 { 'M' } else { 'L' };
        let _ = write!(
            path_coords,
            "{cmd} {} {}",
            fmt1(to_x(p.elapsed_seconds)),
            fmt1(to_y(p.diff as f64))
        );
    }

    let area_coords = if let (Some(first), Some(last)) = (points.first(), points.last()) {
        format!(
            "{path_coords} L {} {} L {} {} Z",
            fmt1(to_x(last.elapsed_seconds)),
            fmt1(zero_y),
            fmt1(to_x(first.elapsed_seconds)),
            fmt1(zero_y)
        )
    } else {
        String::new()
    };

    let mut quarter_markers: Vec<(f64, String)> = vec![
        (0.0, "Q1".to_owned()),
        (720.0, "Q2".to_owned()),
        (1440.0, "Q3".to_owned()),
        (2160.0, "Q4".to_owned()),
        (
            2880.0,
            if summary.total_periods > 4 {
                "OT".to_owned()
            } else {
                "End".to_owned()
            },
        ),
    ];
    if summary.total_periods > 5 {
        for ot in 2..=(summary.total_periods - 4) {
            quarter_markers.push((2880.0 + (ot - 1) as f64 * 300.0, format!("OT{ot}")));
        }
    }

    let y_bound_i = y_bound as i64;
    let half_bound = js_round(y_bound / 2.0);
    let grid_lines = [-y_bound_i, -half_bound, 0, half_bound, y_bound_i]
        .iter()
        .map(|val| {
            let y = to_y(*val as f64);
            let label = if *val == 0 {
                "0".to_owned()
            } else if *val > 0 {
                format!("+{val}")
            } else {
                val.to_string()
            };
            let (stroke, sw) = if *val == 0 {
                ("#94a3b8", "1.5")
            } else {
                ("#333842", "1")
            };
            format!(
                "<line x1=\"{pad_left}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"/>\n        <text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-family=\"{FONT_STACK}\" font-size=\"11\" fill=\"{TEXT_MUTED}\">{label}</text>",
                fmt1(y),
                pad_left + plot_w,
                fmt1(y),
                pad_left - 10.0,
                fmt1(y + 4.0)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let quarter_lines = quarter_markers
        .iter()
        .map(|(sec, label)| {
            let x = to_x(*sec);
            format!(
                "<line x1=\"{}\" y1=\"{pad_top}\" x2=\"{}\" y2=\"{}\" stroke=\"#333842\" stroke-width=\"1\" stroke-dasharray=\"4 4\"/>\n        <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"11.5\" fill=\"{TEXT_MUTED}\">{label}</text>",
                fmt1(x),
                fmt1(x),
                pad_top + plot_h,
                fmt1(x),
                pad_top + plot_h + 22.0
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let lead_changes = summary
        .home
        .stats
        .lead_changes
        .max(summary.away.stats.lead_changes);
    let sub_text = format!(
        "{} Largest Lead: +{}  |  {} Largest Lead: +{}  |  Lead Changes: {lead_changes}",
        summary.home.abbreviation,
        summary.home.stats.largest_lead,
        summary.away.abbreviation,
        summary.away.stats.largest_lead
    );

    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
    <defs>
      <clipPath id="aboveZero"><rect x="{pad_left}" y="{pad_top}" width="{plot_w}" height="{above_h}"/></clipPath>
      <clipPath id="belowZero"><rect x="{pad_left}" y="{zero_y_fmt}" width="{plot_w}" height="{below_h}"/></clipPath>
    </defs>
    <rect width="{width}" height="{height}" fill="{BG_COLOR}"/>
    <rect x="{pad_left}" y="{pad_top}" width="{plot_w}" height="{plot_h}" fill="{PANEL_BG}" rx="6"/>
    <text x="24" y="30" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="{TEXT_PRIMARY}">Scoring Run &amp; Lead-Change Timeline</text>
    <text x="24" y="52" font-family="{FONT_STACK}" font-size="12" fill="{TEXT_MUTED}">{sub_text_esc}</text>

    <text x="{label_x}" y="{home_label_y}" font-family="{FONT_STACK}" font-size="12" font-weight="700" fill="{home_color}">▲ {home_name_esc} Leading</text>
    <text x="{label_x}" y="{away_label_y}" font-family="{FONT_STACK}" font-size="12" font-weight="700" fill="{away_color}">▼ {away_name_esc} Leading</text>

    {grid_lines}
    {quarter_lines}

    <path d="{area_coords}" fill="{home_color}" fill-opacity="0.28" clip-path="url(#aboveZero)"/>
    <path d="{area_coords}" fill="{away_color}" fill-opacity="0.28" clip-path="url(#belowZero)"/>
    <path d="{path_coords}" fill="none" stroke="{TEXT_PRIMARY}" stroke-width="2.2" stroke-linejoin="round"/>
  </svg>"#,
        above_h = fmt1(zero_y - pad_top),
        zero_y_fmt = fmt1(zero_y),
        below_h = fmt1(pad_top + plot_h - zero_y),
        sub_text_esc = escape_xml(&sub_text),
        label_x = pad_left + 10.0,
        home_label_y = pad_top + 18.0,
        away_label_y = pad_top + plot_h - 10.0,
        home_name_esc = escape_xml(&summary.home.team_name),
        away_name_esc = escape_xml(&summary.away.team_name),
    )
}

pub fn render_nba_lead_chart_png(summary: &NbaGameSummary) -> Result<Vec<u8>, RenderError> {
    svg_to_png_direct(&build_nba_lead_chart_svg(summary))
}

pub fn build_nba_comparison_chart_svg(summary: &NbaGameSummary) -> String {
    let width = 900.0;
    let height = 470.0;
    let home_color = brighten_if_dark(&summary.home.color_hex, "#a78bfa");
    let away_color = brighten_if_dark(&summary.away.color_hex, "#60a5fa");

    let quarters_count = summary
        .home
        .linescores
        .len()
        .max(summary.away.linescores.len())
        .max(4);
    let mut max_q = 25_i64;
    for &v in summary
        .home
        .linescores
        .iter()
        .chain(summary.away.linescores.iter())
    {
        max_q = max_q.max(v);
    }

    let q_top = 82.0;
    let q_height = 140.0;
    let q_left = 56.0;
    let q_width = 812.0;
    let group_w = q_width / quarters_count as f64;
    let bar_w = (group_w * 0.28).min(46.0);

    let quarter_bars = (0..quarters_count)
        .map(|idx| {
            let label = if idx < 4 {
                format!("Q{}", idx + 1)
            } else {
                format!("OT{}", idx - 3)
            };
            let h_val = summary.home.linescores.get(idx).copied().unwrap_or(0);
            let a_val = summary.away.linescores.get(idx).copied().unwrap_or(0);
            let cx = q_left + idx as f64 * group_w + group_w / 2.0;
            let h_bar_h = (h_val as f64 / max_q as f64) * (q_height - 24.0);
            let a_bar_h = (a_val as f64 / max_q as f64) * (q_height - 24.0);
            let h_y = q_top + q_height - h_bar_h;
            let a_y = q_top + q_height - a_bar_h;
            format!(
                "<g>\n      <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"{home_color}\"/>\n      <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"11.5\" font-weight=\"700\" fill=\"{TEXT_PRIMARY}\">{h_val}</text>\n      <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"{away_color}\"/>\n      <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"11.5\" font-weight=\"700\" fill=\"{TEXT_PRIMARY}\">{a_val}</text>\n      <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"12\" fill=\"{TEXT_MUTED}\">{label}</text>\n    </g>",
                fmt1(cx - bar_w - 4.0),
                fmt1(h_y),
                fmt1(bar_w),
                fmt1(h_bar_h),
                fmt1(cx - bar_w / 2.0 - 4.0),
                fmt1(h_y - 5.0),
                fmt1(cx + 4.0),
                fmt1(a_y),
                fmt1(bar_w),
                fmt1(a_bar_h),
                fmt1(cx + bar_w / 2.0 + 4.0),
                fmt1(a_y - 5.0),
                fmt1(cx),
                q_top + q_height + 18.0
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let h = &summary.home.stats;
    let a = &summary.away.stats;
    let metrics = [
        (
            "FG%",
            h.fg_pct,
            a.fg_pct,
            format!("{}% ({})", fmt_num(h.fg_pct), h.fg),
            format!("{}% ({})", fmt_num(a.fg_pct), a.fg),
            100.0,
        ),
        (
            "3P%",
            h.three_pt_pct,
            a.three_pt_pct,
            format!("{}% ({})", fmt_num(h.three_pt_pct), h.three_pt),
            format!("{}% ({})", fmt_num(a.three_pt_pct), a.three_pt),
            100.0,
        ),
        (
            "FT%",
            h.ft_pct,
            a.ft_pct,
            format!("{}% ({})", fmt_num(h.ft_pct), h.ft),
            format!("{}% ({})", fmt_num(a.ft_pct), a.ft),
            100.0,
        ),
        (
            "REB",
            h.rebounds as f64,
            a.rebounds as f64,
            h.rebounds.to_string(),
            a.rebounds.to_string(),
            50_i64.max(h.rebounds).max(a.rebounds) as f64,
        ),
        (
            "AST",
            h.assists as f64,
            a.assists as f64,
            h.assists.to_string(),
            a.assists.to_string(),
            35_i64.max(h.assists).max(a.assists) as f64,
        ),
        (
            "PAINT",
            h.points_in_paint as f64,
            a.points_in_paint as f64,
            h.points_in_paint.to_string(),
            a.points_in_paint.to_string(),
            60_i64.max(h.points_in_paint).max(a.points_in_paint) as f64,
        ),
    ];

    let center_x = width / 2.0;
    let max_half_bar = 240.0;
    let stat_start_y = 276.0;
    let row_step = 29.0;

    let stat_rows = metrics
        .iter()
        .enumerate()
        .map(|(idx, (label, h_val, a_val, h_text, a_text, max_val))| {
            let y = stat_start_y + idx as f64 * row_step;
            let denom = max_val.max(1.0);
            let h_len = ((h_val / denom) * max_half_bar).min(max_half_bar);
            let a_len = ((a_val / denom) * max_half_bar).min(max_half_bar);
            format!(
                "<g>\n        <text x=\"{center_x}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT_STACK}\" font-size=\"11.5\" font-weight=\"700\" fill=\"{TEXT_MUTED}\">{label}</text>\n        <rect x=\"{}\" y=\"{y}\" width=\"{}\" height=\"16\" rx=\"3\" fill=\"{home_color}\"/>\n        <text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-family=\"{FONT_STACK}\" font-size=\"11\" fill=\"{TEXT_PRIMARY}\">{}</text>\n        <rect x=\"{}\" y=\"{y}\" width=\"{}\" height=\"16\" rx=\"3\" fill=\"{away_color}\"/>\n        <text x=\"{}\" y=\"{}\" text-anchor=\"start\" font-family=\"{FONT_STACK}\" font-size=\"11\" fill=\"{TEXT_PRIMARY}\">{}</text>\n      </g>",
                y + 13.0,
                fmt1(center_x - 38.0 - h_len),
                fmt1(h_len),
                fmt1(center_x - 44.0 - h_len),
                y + 12.0,
                escape_xml(h_text),
                center_x + 38.0,
                fmt1(a_len),
                fmt1(center_x + 44.0 + a_len),
                y + 12.0,
                escape_xml(a_text)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
    <rect width="{width}" height="{height}" fill="{BG_COLOR}"/>
    <text x="24" y="30" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="{TEXT_PRIMARY}">Quarter Scoring &amp; Team Shooting Comparison</text>
    <rect x="24" y="44" width="12" height="12" rx="2" fill="{home_color}"/>
    <text x="42" y="54" font-family="{FONT_STACK}" font-size="12.5" font-weight="700" fill="{TEXT_PRIMARY}">{home_name_esc} ({home_score})</text>
    <rect x="330" y="44" width="12" height="12" rx="2" fill="{away_color}"/>
    <text x="348" y="54" font-family="{FONT_STACK}" font-size="12.5" font-weight="700" fill="{TEXT_PRIMARY}">{away_name_esc} ({away_score})</text>

    <rect x="24" y="{q_box_y}" width="852" height="{q_box_h}" rx="8" fill="{PANEL_BG}"/>
    <line x1="{q_left}" y1="{q_axis_y}" x2="{q_axis_x2}" y2="{q_axis_y}" stroke="{LINE_COLOR}" stroke-width="1"/>
    {quarter_bars}

    <rect x="24" y="262" width="852" height="192" rx="8" fill="{PANEL_BG}"/>
    {stat_rows}
  </svg>"#,
        home_name_esc = escape_xml(&summary.home.team_name),
        home_score = summary.home.score,
        away_name_esc = escape_xml(&summary.away.team_name),
        away_score = summary.away.score,
        q_box_y = q_top - 10.0,
        q_box_h = q_height + 36.0,
        q_axis_y = q_top + q_height,
        q_axis_x2 = q_left + q_width,
    )
}

pub fn render_nba_comparison_chart_png(summary: &NbaGameSummary) -> Result<Vec<u8>, RenderError> {
    svg_to_png_direct(&build_nba_comparison_chart_svg(summary))
}
