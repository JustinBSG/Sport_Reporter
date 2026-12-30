//! LCK-style LoL game data chart and series MVP card SVG builders and PNG renderers
//! matching `src/core/lolCharts.ts`.

use chrono::{DateTime, Datelike, Utc};
use sr_core::xml::parse_date_ms;
use sr_render::{escape_xml, svg_to_png_direct, RenderError};

use crate::lol_assets::LolChartAssetBundle;
use crate::lol_series_summary::{
    LolDragonType, LolGameSummary, LolPlayerGameStats, LolSeriesSummary,
};

const WIDTH: i64 = 1200;
const HEIGHT: i64 = 675;
const FONT_STACK: &str = "DejaVu Sans, Arial, Helvetica, sans-serif";
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const BLUE_ACCENT: &str = "#5b7cff";
const BLUE_FILL: &str = "rgba(84, 114, 245, 0.42)";
const RED_ACCENT: &str = "#ef6a63";
const RED_FILL: &str = "rgba(229, 98, 92, 0.40)";

fn dragon_color(dragon: LolDragonType) -> &'static str {
    match dragon {
        LolDragonType::Infernal => "#ef4444",
        LolDragonType::Mountain => "#d97706",
        LolDragonType::Ocean => "#38bdf8",
        LolDragonType::Cloud => "#cbd5e1",
        LolDragonType::Hextech => "#22d3ee",
        LolDragonType::Chemtech => "#84cc16",
        LolDragonType::Elder => "#facc15",
        LolDragonType::Unknown => "#5eead4",
    }
}

fn js_round(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

fn format_k(value: f64) -> String {
    if value >= 1000.0 {
        format!("{:.1}K", value / 1000.0)
    } else {
        js_round(value).to_string()
    }
}

fn format_short_date(iso_utc: &str) -> String {
    if let Some(ms) = parse_date_ms(iso_utc) {
        if let Some(dt) = DateTime::<Utc>::from_timestamp_millis(ms) {
            let day = format!("{:02}", dt.day());
            let month = SHORT_MONTHS
                .get((dt.month().saturating_sub(1)) as usize)
                .copied()
                .unwrap_or("Jan");
            return format!("{day} {month}");
        }
    }
    iso_utc.chars().take(10).collect()
}

fn champ_short_code(champ: &str) -> String {
    let letters: String = champ
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let prefix: String = letters.chars().take(3).collect();
    if prefix.is_empty() {
        "CHM".to_owned()
    } else {
        prefix.to_ascii_uppercase()
    }
}

fn render_team_badge_svg(
    x: i64,
    y: i64,
    size: i64,
    code: &str,
    logo_uri: Option<&str>,
    tint: &str,
) -> String {
    if let Some(uri) = logo_uri {
        return format!(
            r##"<image x="{x}" y="{y}" width="{size}" height="{size}" href="{uri}" preserveAspectRatio="xMidYMid meet"/>"##
        );
    }
    let r = size / 2;
    let font_size = js_round(size as f64 * 0.34);
    let label: String = code.chars().take(4).collect();
    format!(
        r##"<circle cx="{}" cy="{}" r="{r}" fill="rgba(15,23,42,0.85)" stroke="{tint}" stroke-width="2"/><text x="{}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="{font_size}" font-weight="700" fill="#f8fafc">{}</text>"##,
        x + r,
        y + r,
        x + r,
        y + r + 5,
        escape_xml(&label),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_champion_square_svg(
    x: i64,
    y: i64,
    size: i64,
    champ_name: &str,
    icon_uri: Option<&str>,
    border_color: &str,
    clip_id: &str,
    dimmed: bool,
) -> String {
    let Some(uri) = icon_uri else {
        let half = size as f64 / 2.0;
        let cx = if size % 2 == 0 {
            (x + size / 2).to_string()
        } else {
            format!("{}", x as f64 + half)
        };
        let cy = if size % 2 == 0 {
            (y + size / 2 + 4).to_string()
        } else {
            format!("{}", y as f64 + half + 4.0)
        };
        return format!(
            r##"<rect x="{x}" y="{y}" width="{size}" height="{size}" rx="4" fill="#1b2342" stroke="{border_color}" stroke-width="1.2"/><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{FONT_STACK}" font-size="10" font-weight="700" fill="#cbd5e1">{}</text>"##,
            escape_xml(&champ_short_code(champ_name)),
        );
    };

    let opacity_attr = if dimmed { r##" opacity="0.72""## } else { "" };
    format!(
        r##"<defs><clipPath id="{clip_id}"><rect x="{x}" y="{y}" width="{size}" height="{size}" rx="4"/></clipPath></defs><image x="{x}" y="{y}" width="{size}" height="{size}" href="{uri}" clip-path="url(#{clip_id})" preserveAspectRatio="xMidYMid slice"{opacity_attr}/><rect x="{x}" y="{y}" width="{size}" height="{size}" rx="4" fill="none" stroke="{border_color}" stroke-width="1.4"/>"##
    )
}

#[derive(Clone, Copy)]
enum ObjShape {
    Grub,
    Herald,
    Baron,
    Drake,
}

fn render_objective_symbols(
    center_x: i64,
    y: i64,
    count: i64,
    is_left: bool,
    color: &str,
    shape: ObjShape,
    dragon_types: Option<&[LolDragonType]>,
) -> String {
    let capped = count.clamp(0, 6);
    if capped == 0 {
        let dash_x = if is_left {
            center_x - 95
        } else {
            center_x + 95
        };
        return format!(
            r##"<text x="{dash_x}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="14" fill="#64748b">—</text>"##,
            y + 4
        );
    }

    let step = 18;
    let mut items = Vec::with_capacity(capped as usize * 2);
    for i in 0..capped {
        let cx = if is_left {
            center_x - 74 - i * step
        } else {
            center_x + 74 + i * step
        };
        let item_color = match (shape, dragon_types.and_then(|dt| dt.get(i as usize))) {
            (ObjShape::Drake, Some(&dt)) => dragon_color(dt),
            _ => color,
        };
        match shape {
            ObjShape::Grub => {
                items.push(format!(
                    r##"<circle cx="{cx}" cy="{y}" r="5.5" fill="none" stroke="{item_color}" stroke-width="1.8"/>"##
                ));
                items.push(format!(
                    r##"<circle cx="{cx}" cy="{y}" r="2.2" fill="{item_color}"/>"##
                ));
            }
            ObjShape::Herald => {
                let top = y as f64 - 6.5;
                let bot = y as f64 + 6.5;
                items.push(format!(
                    r##"<polygon points="{cx},{top} {},{y} {cx},{bot} {},{y}" fill="none" stroke="{item_color}" stroke-width="1.7"/>"##,
                    cx as f64 + 5.5,
                    cx as f64 - 5.5,
                ));
                items.push(format!(
                    r##"<circle cx="{cx}" cy="{y}" r="2" fill="{item_color}"/>"##
                ));
            }
            ObjShape::Baron => {
                let top = y as f64 - 6.5;
                let upper = y - 1;
                let bot = y + 6;
                items.push(format!(
                    r##"<polygon points="{cx},{top} {},{upper} {},{bot} {},{bot} {},{upper}" fill="{item_color}" opacity="0.9"/>"##,
                    cx + 6,
                    cx as f64 + 3.5,
                    cx as f64 - 3.5,
                    cx - 6,
                ));
                items.push(format!(
                    r##"<circle cx="{cx}" cy="{upper}" r="1.6" fill="#0f172a"/>"##
                ));
            }
            ObjShape::Drake => {
                let top = y as f64 - 6.5;
                let bot = y as f64 + 6.5;
                items.push(format!(
                    r##"<polygon points="{cx},{top} {},{y} {cx},{bot} {},{y}" fill="{item_color}"/>"##,
                    cx as f64 + 5.5,
                    cx as f64 - 5.5,
                ));
            }
        }
    }
    items.join("")
}

fn render_game_stats_panel(game: &LolGameSummary, assets: &LolChartAssetBundle) -> String {
    let x0 = 40;
    let x1 = 486;
    let mid_x = (x0 + x1) / 2;
    let blue = &game.blue_team;
    let red = &game.red_team;

    let mut lines = vec![
        format!(
            r##"<text x="{mid_x}" y="116" text-anchor="middle" font-family="{FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">GAME STATS</text>"##
        ),
        format!(
            r##"<line x1="{x0}" y1="126" x2="{x1}" y2="126" stroke="rgba(148,163,184,0.22)" stroke-width="1"/>"##
        ),
    ];

    type StatRow<'a> = (&'a str, i64, Option<String>, Option<String>, Option<String>);
    let rows: [StatRow<'_>; 8] = [
        (
            "KDA",
            158,
            None,
            Some(format!("{}/{}/{}", blue.kills, blue.deaths, blue.assists)),
            Some(format!("{}/{}/{}", red.kills, red.deaths, red.assists)),
        ),
        (
            "GOLD",
            204,
            None,
            Some(format_k(blue.gold as f64)),
            Some(format_k(red.gold as f64)),
        ),
        (
            "TOWERS",
            250,
            None,
            Some(blue.towers.to_string()),
            Some(red.towers.to_string()),
        ),
        (
            "VOID GRUBS",
            296,
            Some(format!(
                "{}{}",
                render_objective_symbols(
                    mid_x,
                    292,
                    blue.void_grubs,
                    true,
                    "#a855f7",
                    ObjShape::Grub,
                    None
                ),
                render_objective_symbols(
                    mid_x,
                    292,
                    red.void_grubs,
                    false,
                    "#a855f7",
                    ObjShape::Grub,
                    None
                ),
            )),
            None,
            None,
        ),
        (
            "HERALDS",
            342,
            Some(format!(
                "{}{}",
                render_objective_symbols(
                    mid_x,
                    338,
                    blue.heralds,
                    true,
                    "#c084fc",
                    ObjShape::Herald,
                    None
                ),
                render_objective_symbols(
                    mid_x,
                    338,
                    red.heralds,
                    false,
                    "#c084fc",
                    ObjShape::Herald,
                    None
                ),
            )),
            None,
            None,
        ),
        (
            "DRAKES",
            388,
            Some(format!(
                "{}{}",
                render_objective_symbols(
                    mid_x,
                    384,
                    blue.dragons,
                    true,
                    "#38bdf8",
                    ObjShape::Drake,
                    Some(&blue.dragon_types),
                ),
                render_objective_symbols(
                    mid_x,
                    384,
                    red.dragons,
                    false,
                    "#38bdf8",
                    ObjShape::Drake,
                    Some(&red.dragon_types),
                ),
            )),
            None,
            None,
        ),
        (
            "ELDERS",
            434,
            Some(format!(
                "{}{}",
                render_objective_symbols(
                    mid_x,
                    430,
                    blue.elders,
                    true,
                    "#facc15",
                    ObjShape::Drake,
                    None
                ),
                render_objective_symbols(
                    mid_x,
                    430,
                    red.elders,
                    false,
                    "#facc15",
                    ObjShape::Drake,
                    None
                ),
            )),
            None,
            None,
        ),
        (
            "BARONS",
            480,
            Some(format!(
                "{}{}",
                render_objective_symbols(
                    mid_x,
                    476,
                    blue.barons,
                    true,
                    "#c084fc",
                    ObjShape::Baron,
                    None
                ),
                render_objective_symbols(
                    mid_x,
                    476,
                    red.barons,
                    false,
                    "#c084fc",
                    ObjShape::Baron,
                    None
                ),
            )),
            None,
            None,
        ),
    ];

    for (label, y, custom, left, right) in rows {
        if let Some(svg_fragment) = custom {
            lines.push(svg_fragment);
        } else {
            lines.push(format!(
                r##"<text x="{}" y="{y}" text-anchor="middle" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="#f8fafc">{}</text>"##,
                mid_x - 96,
                escape_xml(left.as_deref().unwrap_or("")),
            ));
            lines.push(format!(
                r##"<text x="{}" y="{y}" text-anchor="middle" font-family="{FONT_STACK}" font-size="18" font-weight="700" fill="#f8fafc">{}</text>"##,
                mid_x + 96,
                escape_xml(right.as_deref().unwrap_or("")),
            ));
        }
        lines.push(format!(
            r##"<text x="{mid_x}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="10.5" font-weight="700" fill="#94a3b8">{}</text>"##,
            y - 2,
            escape_xml(label),
        ));
        lines.push(format!(
            r##"<line x1="{x0}" y1="{}" x2="{x1}" y2="{}" stroke="rgba(148,163,184,0.16)" stroke-width="1"/>"##,
            y + 18,
            y + 18,
        ));
    }

    // BANS row
    let ban_y = 516;
    let ban_size = 31;
    let ban_gap = 4;
    lines.push(format!(
        r##"<text x="{mid_x}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="10.5" font-weight="700" fill="#94a3b8">BANS</text>"##,
        ban_y + 20,
    ));
    for i in 0..5usize {
        let bx = x0 + 6 + (i as i64) * (ban_size + ban_gap);
        if let Some(blue_ban) = blue.bans.get(i) {
            lines.push(render_champion_square_svg(
                bx,
                ban_y,
                ban_size,
                blue_ban,
                assets.champion_icons.get(blue_ban).map(String::as_str),
                "#475569",
                &format!("ban-b-{}-{i}", game.game_number),
                true,
            ));
        } else {
            lines.push(format!(
                r##"<rect x="{bx}" y="{ban_y}" width="{ban_size}" height="{ban_size}" rx="4" fill="rgba(15,23,42,0.5)" stroke="#334155"/>"##
            ));
        }

        let rx = mid_x + 38 + (i as i64) * (ban_size + ban_gap);
        if let Some(red_ban) = red.bans.get(i) {
            lines.push(render_champion_square_svg(
                rx,
                ban_y,
                ban_size,
                red_ban,
                assets.champion_icons.get(red_ban).map(String::as_str),
                "#475569",
                &format!("ban-r-{}-{i}", game.game_number),
                true,
            ));
        } else {
            lines.push(format!(
                r##"<rect x="{rx}" y="{ban_y}" width="{ban_size}" height="{ban_size}" rx="4" fill="rgba(15,23,42,0.5)" stroke="#334155"/>"##
            ));
        }
    }

    lines.join("\n")
}

fn render_total_damage_panel(game: &LolGameSummary, assets: &LolChartAssetBundle) -> String {
    let x0 = 528;
    let x1 = 1160;
    let mid_x = (x0 + x1) / 2;

    let mut lines = vec![
        format!(
            r##"<text x="{mid_x}" y="116" text-anchor="middle" font-family="{FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">TOTAL DAMAGE DEALT</text>"##
        ),
        format!(
            r##"<line x1="{x0}" y1="126" x2="{x1}" y2="126" stroke="rgba(148,163,184,0.22)" stroke-width="1"/>"##
        ),
    ];

    let max_damage = game
        .blue_team
        .players
        .iter()
        .chain(game.red_team.players.iter())
        .map(|p| p.damage_to_champions)
        .max()
        .unwrap_or(0)
        .max(1000) as f64;

    let row_start_y = 142;
    let row_step = 47;
    let icon_size = 36;
    let max_bar_w = 198;

    for i in 0..5usize {
        let bp: Option<&LolPlayerGameStats> = game.blue_team.players.get(i);
        let rp: Option<&LolPlayerGameStats> = game.red_team.players.get(i);
        let y = row_start_y + (i as i64) * row_step;

        if let Some(p) = bp {
            let bar_w =
                js_round((p.damage_to_champions as f64 / max_damage) * max_bar_w as f64).max(6);
            let bar_x = x0 + 48;
            lines.push(render_champion_square_svg(
                x0,
                y,
                icon_size,
                &p.champion,
                assets.champion_icons.get(&p.champion).map(String::as_str),
                BLUE_ACCENT,
                &format!("dmg-b-{}-{i}", game.game_number),
                false,
            ));
            lines.push(format!(
                r##"<text x="{bar_x}" y="{}" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="#f8fafc">{}</text>"##,
                y + 13,
                escape_xml(&p.name),
            ));
            lines.push(format!(
                r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="12.5" font-weight="700" fill="#cbd5e1">{}</text>"##,
                bar_x + 128,
                y + 13,
                escape_xml(&format_k(p.damage_to_champions as f64)),
            ));
            lines.push(format!(
                r##"<rect x="{bar_x}" y="{}" width="{max_bar_w}" height="12" rx="2" fill="rgba(255,255,255,0.06)"/>"##,
                y + 20,
            ));
            lines.push(format!(
                r##"<rect x="{bar_x}" y="{}" width="{bar_w}" height="12" rx="2" fill="{BLUE_ACCENT}"/>"##,
                y + 20,
            ));
        }

        if let Some(p) = rp {
            let bar_w =
                js_round((p.damage_to_champions as f64 / max_damage) * max_bar_w as f64).max(6);
            let bar_end = x1 - 48;
            let bar_start = bar_end - max_bar_w;
            lines.push(render_champion_square_svg(
                x1 - icon_size,
                y,
                icon_size,
                &p.champion,
                assets.champion_icons.get(&p.champion).map(String::as_str),
                RED_ACCENT,
                &format!("dmg-r-{}-{i}", game.game_number),
                false,
            ));
            lines.push(format!(
                r##"<text x="{bar_end}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="#f8fafc">{}</text>"##,
                y + 13,
                escape_xml(&p.name),
            ));
            lines.push(format!(
                r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="12.5" font-weight="700" fill="#cbd5e1">{}</text>"##,
                bar_end - 128,
                y + 13,
                escape_xml(&format_k(p.damage_to_champions as f64)),
            ));
            lines.push(format!(
                r##"<rect x="{bar_start}" y="{}" width="{max_bar_w}" height="12" rx="2" fill="rgba(255,255,255,0.06)"/>"##,
                y + 20,
            ));
            lines.push(format!(
                r##"<rect x="{}" y="{}" width="{bar_w}" height="12" rx="2" fill="{RED_ACCENT}"/>"##,
                bar_end - bar_w,
                y + 20,
            ));
        }
    }

    lines.join("\n")
}

fn render_gold_difference_panel(game: &LolGameSummary) -> String {
    let x0 = 528;
    let x1 = 1160;
    let mid_x = (x0 + x1) / 2;

    let mut lines = vec![format!(
        r##"<text x="{mid_x}" y="410" text-anchor="middle" font-family="{FONT_STACK}" font-size="11" font-weight="700" letter-spacing="1.2" fill="#94a3b8">GOLD DIFFERENCE</text>"##
    )];

    let chart_left = 580;
    let chart_right = 1144;
    let chart_top = 428;
    let chart_bottom = 562;
    let zero_y = js_round((chart_top + chart_bottom) as f64 / 2.0);

    if game.gold_timeline.len() < 2 {
        let blue_gold = game.blue_team.gold.max(1);
        let red_gold = game.red_team.gold.max(1);
        let total_gold = blue_gold + red_gold;
        let blue_pct = js_round((blue_gold as f64 / total_gold as f64) * 100.0);
        let red_pct = 100 - blue_pct;
        let diff = blue_gold - red_gold;
        let lead_text = if diff == 0 {
            "Even Gold".to_owned()
        } else {
            format!(
                "{} +{}",
                if diff > 0 {
                    &game.blue_team.code
                } else {
                    &game.red_team.code
                },
                format_k(diff.abs() as f64)
            )
        };
        let bar_w = chart_right - chart_left;
        let blue_w = js_round((blue_gold as f64 / total_gold as f64) * bar_w as f64);
        let red_w = (bar_w - blue_w - 4).max(4);
        lines.push(format!(
            r##"<text x="{mid_x}" y="454" text-anchor="middle" font-family="{FONT_STACK}" font-size="16" font-weight="700" fill="#f8fafc">{} ({} {}% vs {} {}%)</text>"##,
            escape_xml(&lead_text),
            escape_xml(&game.blue_team.code),
            blue_pct,
            escape_xml(&game.red_team.code),
            red_pct,
        ));
        lines.push(format!(
            r##"<rect x="{chart_left}" y="476" width="{blue_w}" height="24" rx="4" fill="{BLUE_ACCENT}"/>"##
        ));
        lines.push(format!(
            r##"<rect x="{}" y="476" width="{red_w}" height="24" rx="4" fill="{RED_ACCENT}"/>"##,
            chart_left + blue_w + 4,
        ));
        lines.push(format!(
            r##"<text x="{mid_x}" y="534" text-anchor="middle" font-family="{FONT_STACK}" font-size="11.5" fill="#94a3b8">Minute-by-minute gold timeline unavailable for this 3rd-party feed</text>"##
        ));
        return lines.join("\n");
    }

    let max_pos = game
        .gold_timeline
        .iter()
        .map(|p| p.gold_diff)
        .max()
        .unwrap_or(0)
        .max(1000);
    let max_neg = game
        .gold_timeline
        .iter()
        .map(|p| -p.gold_diff)
        .max()
        .unwrap_or(0)
        .max(1000);
    let abs_peak = max_pos.max(max_neg).max(2000) as f64;
    let max_min = game.gold_timeline.last().map_or(35, |p| p.minute).max(1) as f64;

    let to_x = |m: f64| chart_left as f64 + (m / max_min) * (chart_right - chart_left) as f64;
    let to_y =
        |diff: f64| zero_y as f64 - (diff / abs_peak) * ((chart_bottom - chart_top) as f64 / 2.0);

    lines.push(format!(
        r##"<line x1="{chart_left}" y1="{zero_y}" x2="{chart_right}" y2="{zero_y}" stroke="rgba(226,232,240,0.35)" stroke-width="1"/>"##
    ));
    lines.push(format!(
        r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="11.5" font-weight="700" fill="#cbd5e1">{}</text>"##,
        chart_left - 10,
        chart_top + 6,
        escape_xml(&format_k(abs_peak)),
    ));
    lines.push(format!(
        r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="11.5" font-weight="700" fill="#94a3b8">0</text>"##,
        chart_left - 10,
        zero_y + 4,
    ));
    lines.push(format!(
        r##"<text x="{}" y="{chart_bottom}" text-anchor="end" font-family="{FONT_STACK}" font-size="11.5" font-weight="700" fill="#cbd5e1">{}</text>"##,
        chart_left - 10,
        escape_xml(&format_k(abs_peak)),
    ));

    let tick_count = 5;
    for i in 1..=tick_count {
        let min_val = js_round((max_min * i as f64) / tick_count as f64);
        let tx = format!("{:.1}", to_x(min_val as f64));
        lines.push(format!(
            r##"<line x1="{tx}" y1="{chart_top}" x2="{tx}" y2="{chart_bottom}" stroke="rgba(148,163,184,0.16)" stroke-width="1"/>"##
        ));
        lines.push(format!(
            r##"<text x="{tx}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="11" fill="#94a3b8">{min_val}m</text>"##,
            chart_bottom + 16,
        ));
    }

    let pts: Vec<String> = game
        .gold_timeline
        .iter()
        .map(|p| {
            format!(
                "{:.1},{:.1}",
                to_x(p.minute as f64),
                to_y(p.gold_diff as f64)
            )
        })
        .collect();
    let start_x = format!("{:.1}", to_x(game.gold_timeline[0].minute as f64));
    let end_x = format!(
        "{:.1}",
        to_x(game.gold_timeline[game.gold_timeline.len() - 1].minute as f64)
    );
    let area_path = format!(
        "M {start_x},{zero_y} L {} L {end_x},{zero_y} Z",
        pts.join(" L ")
    );
    let line_path = format!("M {}", pts.join(" L "));
    let gid = format!("g{}", game.game_number);

    lines.push("<defs>".to_owned());
    lines.push(format!(
        r##"  <clipPath id="clip-pos-{gid}"><rect x="{chart_left}" y="{}" width="{}" height="{}"/></clipPath>"##,
        chart_top - 4,
        chart_right - chart_left,
        zero_y - chart_top + 4,
    ));
    lines.push(format!(
        r##"  <clipPath id="clip-neg-{gid}"><rect x="{chart_left}" y="{zero_y}" width="{}" height="{}"/></clipPath>"##,
        chart_right - chart_left,
        chart_bottom - zero_y + 4,
    ));
    lines.push("</defs>".to_owned());
    lines.push(format!(
        r##"<path d="{area_path}" fill="{BLUE_FILL}" clip-path="url(#clip-pos-{gid})"/>"##
    ));
    lines.push(format!(
        r##"<path d="{area_path}" fill="{RED_FILL}" clip-path="url(#clip-neg-{gid})"/>"##
    ));
    lines.push(format!(
        r##"<path d="{line_path}" fill="none" stroke="#93a8ff" stroke-width="2" clip-path="url(#clip-pos-{gid})"/>"##
    ));
    lines.push(format!(
        r##"<path d="{line_path}" fill="none" stroke="#f28b82" stroke-width="2" clip-path="url(#clip-neg-{gid})"/>"##
    ));

    for obj in &game.objective_markers {
        let ox = format!("{:.1}", to_x(obj.minute as f64));
        let oc = if obj.side == "blue" {
            BLUE_ACCENT
        } else {
            RED_ACCENT
        };
        let label = match obj.marker_type.as_str() {
            "baron" => "B",
            "elder" => "E",
            _ => "H",
        };
        lines.push(format!(
            r##"<circle cx="{ox}" cy="{}" r="6.5" fill="rgba(15,23,42,0.9)" stroke="{oc}" stroke-width="1.5"/>"##,
            chart_bottom + 31,
        ));
        lines.push(format!(
            r##"<text x="{ox}" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="8.5" font-weight="700" fill="{oc}">{label}</text>"##,
            chart_bottom as f64 + 34.5,
        ));
    }

    lines.join("\n")
}

pub fn build_lol_game_data_chart_svg(
    series: &LolSeriesSummary,
    game_number: i64,
    assets: &LolChartAssetBundle,
) -> Result<String, String> {
    let game = series
        .games
        .iter()
        .find(|g| g.game_number == game_number)
        .or_else(|| series.games.first())
        .ok_or_else(|| format!("No game data found for game {game_number}"))?;

    let blue = &game.blue_team;
    let red = &game.red_team;
    let blue_status = if blue.won { "WIN" } else { "LOSS" };
    let red_status = if red.won { "WIN" } else { "LOSS" };

    let parts = [
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"##),
        "<defs>".to_owned(),
        r##"  <linearGradient id="lck-bg" x1="0%" y1="0%" x2="100%" y2="100%">"##.to_owned(),
        r##"    <stop offset="0%" stop-color="#0b1026"/>"##.to_owned(),
        r##"    <stop offset="50%" stop-color="#17204d"/>"##.to_owned(),
        r##"    <stop offset="100%" stop-color="#090d1f"/>"##.to_owned(),
        "  </linearGradient>".to_owned(),
        r##"  <linearGradient id="hdr-grad" x1="0%" y1="0%" x2="100%" y2="0%">"##.to_owned(),
        r##"    <stop offset="0%" stop-color="#2c3e9e" stop-opacity="0.85"/>"##.to_owned(),
        r##"    <stop offset="50%" stop-color="#0b1026" stop-opacity="0.92"/>"##.to_owned(),
        r##"    <stop offset="100%" stop-color="#4e1d26" stop-opacity="0.80"/>"##.to_owned(),
        "  </linearGradient>".to_owned(),
        "</defs>".to_owned(),
        format!(r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#lck-bg)"/>"##),
        format!(
            r##"<rect x="24" y="18" width="{}" height="{}" rx="6" fill="rgba(7,10,24,0.68)" stroke="rgba(148,163,184,0.34)" stroke-width="1.2"/>"##,
            WIDTH - 48,
            HEIGHT - 64,
        ),
        format!(
            r##"<rect x="24" y="18" width="{}" height="68" rx="6" fill="url(#hdr-grad)"/>"##,
            WIDTH - 48,
        ),
        format!(
            r##"<line x1="24" y1="86" x2="{}" y2="86" stroke="rgba(226,232,240,0.28)" stroke-width="1.2"/>"##,
            WIDTH - 24,
        ),
        render_team_badge_svg(
            42,
            30,
            44,
            &blue.code,
            assets.team_logos.get(&blue.code).map(String::as_str),
            BLUE_ACCENT,
        ),
        format!(
            r##"<text x="100" y="61" font-family="{FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">{}</text>"##,
            escape_xml(&blue.code),
        ),
        format!(
            r##"<text x="274" y="62" text-anchor="middle" font-family="{FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">{}</text>"##,
            blue.series_score_after_game,
        ),
        format!(
            r##"<text x="415" y="60" text-anchor="middle" font-family="{FONT_STACK}" font-size="22" font-weight="700" fill="{}">{blue_status}</text>"##,
            if blue.won { "#f8fafc" } else { "#94a3b8" },
        ),
        r##"<rect x="520" y="20" width="160" height="64" fill="rgba(9,13,31,0.72)"/>"##.to_owned(),
        format!(
            r##"<text x="600" y="39" text-anchor="middle" font-family="{FONT_STACK}" font-size="9.5" font-weight="700" letter-spacing="1" fill="#94a3b8">GAME TIME</text>"##
        ),
        format!(
            r##"<text x="600" y="72" text-anchor="middle" font-family="{FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">{}</text>"##,
            escape_xml(&game.duration_text),
        ),
        format!(
            r##"<text x="785" y="60" text-anchor="middle" font-family="{FONT_STACK}" font-size="22" font-weight="700" fill="{}">{red_status}</text>"##,
            if red.won { "#f8fafc" } else { "#94a3b8" },
        ),
        format!(
            r##"<text x="926" y="62" text-anchor="middle" font-family="{FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">{}</text>"##,
            red.series_score_after_game,
        ),
        format!(
            r##"<text x="1100" y="61" text-anchor="end" font-family="{FONT_STACK}" font-size="30" font-weight="700" fill="#ffffff">{}</text>"##,
            escape_xml(&red.code),
        ),
        render_team_badge_svg(
            1114,
            30,
            44,
            &red.code,
            assets.team_logos.get(&red.code).map(String::as_str),
            RED_ACCENT,
        ),
        r##"<line x1="506" y1="100" x2="506" y2="612" stroke="rgba(148,163,184,0.18)" stroke-width="1"/>"##
            .to_owned(),
        render_game_stats_panel(game, assets),
        render_total_damage_panel(game, assets),
        render_gold_difference_panel(game),
        format!(
            r##"<text x="32" y="655" font-family="{FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">{}</text>"##,
            escape_xml(&series.tournament_name.to_uppercase()),
        ),
        format!(
            r##"<text x="600" y="655" text-anchor="middle" font-family="{FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">BO{}  |  GAME {}</text>"##,
            series.best_of, game.game_number,
        ),
        format!(
            r##"<text x="1168" y="655" text-anchor="end" font-family="{FONT_STACK}" font-size="12" font-weight="700" fill="#cbd5e1">{}</text>"##,
            escape_xml(&format_short_date(&series.date_utc)),
        ),
        "</svg>".to_owned(),
    ];

    Ok(parts.join("\n"))
}

pub fn render_lol_game_data_chart_png(
    series: &LolSeriesSummary,
    game_number: i64,
    assets: &LolChartAssetBundle,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_lol_game_data_chart_svg(series, game_number, assets)
        .map_err(RenderError::InvalidSvg)?;
    svg_to_png_direct(&svg)
}

/// Returns `None` strictly whenever `!series.completed` or `series.mvp.is_none()`.
pub fn build_lol_series_mvp_card_svg(
    series: &LolSeriesSummary,
    assets: &LolChartAssetBundle,
) -> Option<String> {
    if !series.completed {
        return None;
    }
    let mvp = series.mvp.as_ref()?;

    let header_sub = format!(
        "{}  |  {} {}-{} {}  |  {}",
        series.tournament_name.to_uppercase(),
        series.team_a.code,
        series.team_a.score,
        series.team_b.score,
        series.team_b.code,
        format_short_date(&series.date_utc),
    );
    let mvp_badge_label = if mvp.source == "official" {
        "OFFICIAL MVP"
    } else {
        "SERIES MVP"
    };

    let mut left_nodes = Vec::new();
    if let Some(ref portrait_uri) = assets.player_portrait_data_uri {
        left_nodes.push(
            r##"<defs><clipPath id="portrait-clip"><rect x="100" y="128" width="340" height="328" rx="6"/></clipPath></defs>"##
                .to_owned(),
        );
        left_nodes.push(format!(
            r##"<image x="100" y="128" width="340" height="328" href="{portrait_uri}" clip-path="url(#portrait-clip)" preserveAspectRatio="xMidYMax meet"/>"##
        ));
    } else {
        left_nodes.push(
            r##"<circle cx="270" cy="285" r="95" fill="rgba(59,130,246,0.16)" stroke="rgba(147,197,253,0.45)" stroke-width="2"/>"##
                .to_owned(),
        );
        left_nodes.push(format!(
            r##"<text x="270" y="298" text-anchor="middle" font-family="{FONT_STACK}" font-size="42" font-weight="700" fill="#e2e8f0">{}</text>"##,
            escape_xml(&mvp.player_name.to_uppercase()),
        ));
        left_nodes.push(format!(
            r##"<text x="270" y="330" text-anchor="middle" font-family="{FONT_STACK}" font-size="14" font-weight="700" fill="#93c5fd">{}</text>"##,
            escape_xml(mvp.role.as_str()),
        ));
    }

    let name_bar_y = 486;
    left_nodes.push(render_team_badge_svg(
        112,
        name_bar_y - 30,
        38,
        &mvp.team_code,
        assets.team_logos.get(&mvp.team_code).map(String::as_str),
        "#93c5fd",
    ));
    left_nodes.push(format!(
        r##"<text x="164" y="{name_bar_y}" font-family="{FONT_STACK}" font-size="34" font-weight="700" letter-spacing="1" fill="#ffffff">{}</text>"##,
        escape_xml(&mvp.player_name.to_uppercase()),
    ));
    left_nodes.push(format!(
        r##"<rect x="380" y="{}" width="76" height="24" rx="4" fill="rgba(59,130,246,0.28)" stroke="rgba(147,197,253,0.5)" stroke-width="1"/>"##,
        name_bar_y - 26,
    ));
    left_nodes.push(format!(
        r##"<text x="418" y="{}" text-anchor="middle" font-family="{FONT_STACK}" font-size="11.5" font-weight="700" fill="#dbeafe">{}</text>"##,
        name_bar_y - 10,
        escape_xml(mvp.role.as_str()),
    ));
    left_nodes.push(
        r##"<line x1="90" y1="510" x2="480" y2="510" stroke="rgba(226,232,240,0.55)" stroke-width="1.2"/>"##
            .to_owned(),
    );
    left_nodes
        .push(r##"<polygon points="90,506 94,510 90,514 86,510" fill="#e2e8f0"/>"##.to_owned());
    left_nodes
        .push(r##"<polygon points="480,506 484,510 480,514 476,510" fill="#e2e8f0"/>"##.to_owned());
    left_nodes.push(format!(
        r##"<text x="112" y="544" font-family="{FONT_STACK}" font-size="13" font-weight="700" fill="#93c5fd">{}</text>"##,
        escape_xml(mvp_badge_label),
    ));
    left_nodes.push(format!(
        r##"<text x="112" y="576" font-family="{FONT_STACK}" font-size="26" font-weight="700" fill="#ffffff">{}/{}/{} KDA</text>"##,
        mvp.series_kills, mvp.series_deaths, mvp.series_assists,
    ));
    left_nodes.push(format!(
        r##"<text x="112" y="604" font-family="{FONT_STACK}" font-size="13.5" font-weight="700" fill="#cbd5e1">KP {}%   •   AVG DMG {}</text>"##,
        mvp.kill_participation_pct,
        escape_xml(&format_k(mvp.avg_damage_to_champions as f64)),
    ));

    let game_count = mvp.games.len();
    let area_top = 148;
    let area_h = 468;
    let label_h = 22;
    let gap = 14;
    let banner_h = ((area_h - (game_count as i64) * (label_h + gap)) / (game_count.max(1) as i64))
        .clamp(66, 126);
    let banner_x = 560;
    let banner_w = 556;

    let mut game_nodes = Vec::new();
    for (i, g) in mvp.games.iter().enumerate() {
        let block_y = area_top + (i as i64) * (label_h + banner_h + gap);
        let banner_y = block_y + label_h;
        let outcome_text = if g.won { "W" } else { "L" };
        let outcome_color = if g.won { "#f8fafc" } else { "#94a3b8" };
        let splash_uri = assets.champion_splashes.get(&g.champion);
        let icon_uri = assets.champion_icons.get(&g.champion);
        let cid = format!("mvp-g-{}", g.game_number);

        game_nodes.push(format!(
            r##"<text x="{banner_x}" y="{}" font-family="{FONT_STACK}" font-size="13" font-weight="700" letter-spacing="0.8" fill="{outcome_color}">GAME {} - {outcome_text}</text>"##,
            block_y + 14,
            g.game_number,
        ));
        game_nodes.push(format!(
            r##"<defs><clipPath id="{cid}"><rect x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" rx="4"/></clipPath></defs>"##
        ));

        if let Some(uri) = splash_uri {
            game_nodes.push(format!(
                r##"<image x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" href="{uri}" clip-path="url(#{cid})" preserveAspectRatio="xMidYMin slice"/>"##
            ));
            game_nodes.push(format!(
                r##"<rect x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" rx="4" fill="url(#banner-scrim)"/>"##
            ));
        } else if let Some(uri) = icon_uri {
            game_nodes.push(format!(
                r##"<rect x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" rx="4" fill="#172452"/>"##
            ));
            game_nodes.push(format!(
                r##"<image x="{}" y="{}" width="{}" height="{}" href="{uri}" preserveAspectRatio="xMidYMid slice"/>"##,
                banner_x + 12,
                banner_y + 8,
                banner_h - 16,
                banner_h - 16,
            ));
        } else {
            game_nodes.push(format!(
                r##"<rect x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" rx="4" fill="#172452"/>"##
            ));
        }

        let kda_font = if banner_h >= 96 { 30 } else { 24 };
        game_nodes.push(format!(
            r##"<rect x="{banner_x}" y="{banner_y}" width="{banner_w}" height="{banner_h}" rx="4" fill="none" stroke="rgba(148,163,184,0.38)" stroke-width="1.2"/>"##
        ));
        game_nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="14" font-weight="700" fill="#e2e8f0">{}</text>"##,
            banner_x + banner_w - 18,
            banner_y + js_round(banner_h as f64 * 0.34),
            escape_xml(&g.champion),
        ));
        game_nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="10.5" font-weight="700" fill="#cbd5e1">K/D/A</text>"##,
            banner_x + banner_w - 18,
            banner_y + js_round(banner_h as f64 * 0.54),
        ));
        game_nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="end" font-family="{FONT_STACK}" font-size="{kda_font}" font-weight="700" fill="#ffffff">{}/{}/{}</text>"##,
            banner_x + banner_w - 18,
            banner_y + js_round(banner_h as f64 * 0.84),
            g.kills,
            g.deaths,
            g.assists,
        ));
    }

    let mut parts = vec![
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"##),
        "<defs>".to_owned(),
        r##"  <linearGradient id="mvp-bg" x1="0%" y1="0%" x2="100%" y2="100%">"##.to_owned(),
        r##"    <stop offset="0%" stop-color="#0b1236"/>"##.to_owned(),
        r##"    <stop offset="55%" stop-color="#192a6b"/>"##.to_owned(),
        r##"    <stop offset="100%" stop-color="#0b102b"/>"##.to_owned(),
        "  </linearGradient>".to_owned(),
        r##"  <linearGradient id="banner-scrim" x1="0%" y1="0%" x2="100%" y2="0%">"##.to_owned(),
        r##"    <stop offset="0%" stop-color="#090d24" stop-opacity="0.10"/>"##.to_owned(),
        r##"    <stop offset="52%" stop-color="#090d24" stop-opacity="0.45"/>"##.to_owned(),
        r##"    <stop offset="100%" stop-color="#090d24" stop-opacity="0.88"/>"##.to_owned(),
        "  </linearGradient>".to_owned(),
        "</defs>".to_owned(),
        format!(r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#mvp-bg)"/>"##),
        format!(
            r##"<rect x="26" y="22" width="{}" height="{}" rx="4" fill="none" stroke="rgba(226,232,240,0.42)" stroke-width="1.2"/>"##,
            WIDTH - 52,
            HEIGHT - 44,
        ),
        format!(
            r##"<text x="64" y="82" font-family="{FONT_STACK}" font-size="38" font-weight="700" letter-spacing="1.5" fill="#ffffff">PLAYER OF THE MATCH</text>"##
        ),
        format!(
            r##"<text x="66" y="106" font-family="{FONT_STACK}" font-size="13.5" font-weight="700" fill="#cbd5e1">{}</text>"##,
            escape_xml(&header_sub),
        ),
        format!(
            r##"<text x="1136" y="74" text-anchor="end" font-family="{FONT_STACK}" font-size="18" font-weight="700" letter-spacing="1" fill="#93c5fd">BO{}</text>"##,
            series.best_of,
        ),
    ];
    parts.extend(left_nodes);
    parts.extend(game_nodes);
    parts.push("</svg>".to_owned());

    Some(parts.join("\n"))
}

pub fn render_lol_series_mvp_card_png(
    series: &LolSeriesSummary,
    assets: &LolChartAssetBundle,
) -> Result<Option<Vec<u8>>, RenderError> {
    let Some(svg) = build_lol_series_mvp_card_svg(series, assets) else {
        return Ok(None);
    };
    svg_to_png_direct(&svg).map(Some)
}
