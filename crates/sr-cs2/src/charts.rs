//! PGL broadcast SVG chart & post-series MVP card generator for CS2
//! matching `src/core/cs2Charts.ts` 1:1.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use sr_render::{escape_xml, svg_to_png_direct, RenderError};

use crate::assets::{normalize_cs2_map_key, Cs2ChartAssetBundle};
use crate::series_summary::{
    Cs2MapSummary, Cs2MvpMapEntry, Cs2PlayerMapStat, Cs2RoundMethod, Cs2SeriesMapSlot,
    Cs2SeriesSummary, Cs2Side, TeamSide,
};

pub const CS2_CHART_WIDTH: u32 = 1200;
pub const CS2_CHART_HEIGHT: u32 = 675;
const WIDTH: i32 = 1200;
const HEIGHT: i32 = 675;
const FONT: &str = "DejaVu Sans, Arial, Helvetica, sans-serif";

const BG_OUTER: &str = "#070203";
const BG_MID: &str = "#1d0407";
const BG_GLOW: &str = "#4a080f";
const CRIMSON: &str = "#d61f26";
const CRIMSON_BRIGHT: &str = "#e6242b";
const CRIMSON_DEEP: &str = "#99151b";
const CRIMSON_DARK: &str = "#4d1115";
const CRIMSON_BORDER: &str = "#b91c22";
const CRIMSON_LINE: &str = "#7a1015";
const OBSIDIAN: &str = "#050505";
const ROW_DARK: &str = "#0f0c0f";
const ROW_ALT: &str = "#161114";
const WHITE: &str = "#ffffff";
const TEXT_DARK: &str = "#0a0a0a";
const TEXT_SOFT: &str = "#f3cfd1";
const TEXT_MUTED: &str = "#b8a3a5";
const CT_BLUE: &str = "#1877f2";
const T_GOLD: &str = "#f0b429";

struct PglBackdropStatic {
    corners: String,
    stage_grid_and_chrome: String,
    badge_footer: String,
}

static PGL_BACKDROP_STATIC_SVG: LazyLock<PglBackdropStatic> = LazyLock::new(|| {
    let mut corners = Vec::new();
    let tile_size = 36;
    for row in 0..5 {
        for col in 0..6 {
            if (row + col) % 2 != 0 {
                continue;
            }
            let op = (0.11_f64 - row as f64 * 0.018 - col as f64 * 0.012).max(0.02);
            corners.push(format!(
                r##"<rect x="{}" y="{}" width="{tile_size}" height="{tile_size}" fill="{CRIMSON}" fill-opacity="{op:.3}"/>"##,
                col * tile_size,
                row * tile_size
            ));
            corners.push(format!(
                r##"<rect x="{}" y="{}" width="{tile_size}" height="{tile_size}" fill="{CRIMSON}" fill-opacity="{op:.3}"/>"##,
                WIDTH - (col + 1) * tile_size,
                row * tile_size
            ));
        }
    }

    let mut chrome = Vec::new();
    for i in -6..=6 {
        let bx = 600 + i * 115;
        chrome.push(format!(
            r##"<line x1="{}" y1="510" x2="{bx}" y2="{HEIGHT}" stroke="{CRIMSON}" stroke-opacity="0.14" stroke-width="1"/>"##,
            600 + i * 32
        ));
    }
    for hy in [542, 578, 618, 654] {
        chrome.push(format!(
            r##"<line x1="0" y1="{hy}" x2="{WIDTH}" y2="{hy}" stroke="{CRIMSON}" stroke-opacity="0.11" stroke-width="1"/>"##
        ));
    }
    for (cx, cy) in [(22, 170), (1178, 170), (22, 520), (1178, 520)] {
        chrome.push(format!(
            r##"<line x1="{}" y1="{cy}" x2="{}" y2="{cy}" stroke="{WHITE}" stroke-opacity="0.72" stroke-width="1.5"/>"##,
            cx - 6,
            cx + 6
        ));
        chrome.push(format!(
            r##"<line x1="{cx}" y1="{}" x2="{cx}" y2="{}" stroke="{WHITE}" stroke-opacity="0.72" stroke-width="1.5"/>"##,
            cy - 6,
            cy + 6
        ));
    }
    chrome.push(format!(
        r##"<polyline points="22,26 22,14 34,14" fill="none" stroke="{WHITE}" stroke-opacity="0.45" stroke-width="1.5"/>"##
    ));
    chrome.push(format!(
        r##"<polyline points="1166,14 1178,14 1178,26" fill="none" stroke="{WHITE}" stroke-opacity="0.45" stroke-width="1.5"/>"##
    ));
    chrome.push(format!(
        r##"<polyline points="22,649 22,661 34,661" fill="none" stroke="{WHITE}" stroke-opacity="0.78" stroke-width="2"/>"##
    ));
    chrome.push(format!(
        r##"<polyline points="1166,661 1178,661 1178,649" fill="none" stroke="{WHITE}" stroke-opacity="0.78" stroke-width="2"/>"##
    ));

    for i in 0..11 {
        let tx = 536 + i * 12;
        let is_center = i == 5;
        chrome.push(format!(
            r##"<rect x="{tx}" y="{}" width="{}" height="{}" fill="{}" fill-opacity="{}"/>"##,
            if is_center { 658 } else { 659 },
            if is_center { 9 } else { 7 },
            if is_center { 4 } else { 3 },
            if is_center { CRIMSON_BRIGHT } else { WHITE },
            if is_center { "0.95" } else { "0.68" }
        ));
    }

    chrome.push(format!(
        r##"<rect x="1123" y="0" width="12" height="16" fill="{WHITE}" fill-opacity="0.78"/>"##
    ));
    chrome.push(format!(
        r##"<rect x="1100" y="14" width="58" height="60" rx="5" fill="{WHITE}" fill-opacity="0.96"/>"##
    ));
    chrome.push(format!(
        r##"<rect x="1100" y="14" width="58" height="16" rx="4" fill="{CRIMSON}"/>"##
    ));
    chrome.push(format!(
        r##"<rect x="1100" y="24" width="58" height="6" fill="{CRIMSON}"/>"##
    ));

    PglBackdropStatic {
        corners: corners.join("\n"),
        stage_grid_and_chrome: chrome.join("\n"),
        badge_footer: format!(
            r##"<rect x="1110" y="60" width="38" height="2.5" fill="{TEXT_DARK}" fill-opacity="0.65"/>
<rect x="1116" y="65" width="26" height="2" fill="{CRIMSON}" fill-opacity="0.8"/>"##
        ),
    }
});

fn get_map_fallback_gradient(map_name: &str) -> (&'static str, &'static str) {
    match normalize_cs2_map_key(map_name).as_str() {
        "dust2" => ("#6e5028", "#22160a"),
        "mirage" => ("#6b4c35", "#21150c"),
        "inferno" => ("#6e3426", "#210e0a"),
        "nuke" => ("#28526e", "#0c1a24"),
        "ancient" => ("#2f543b", "#0d1b12"),
        "anubis" => ("#69522e", "#1f170b"),
        "train" => ("#414d5c", "#13181f"),
        "overpass" => ("#385249", "#101a16"),
        "cache" => ("#355436", "#0e190f"),
        "vertigo" => ("#3d4f69", "#101721"),
        _ => ("#4d1419", "#170608"),
    }
}

fn truncate_text(raw: &str, max_len: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_len {
        return trimmed.to_owned();
    }
    let keep = max_len.saturating_sub(1).max(1);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{}…", prefix.trim_end())
}

fn format_num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{:.0}", if v == 0.0 { 0.0 } else { v })
    } else {
        format!("{v}")
    }
}

fn condensed_text_svg(
    text: &str,
    cx: f64,
    y: f64,
    font_size: i32,
    scale_x: f64,
    fill: &str,
    letter_spacing: f64,
) -> String {
    format!(
        r##"<g transform="translate({},{}) scale({},1)"><text x="0" y="0" text-anchor="middle" font-family="{FONT}" font-size="{font_size}" font-weight="700" fill="{fill}" letter-spacing="{}">{}</text></g>"##,
        format_num(cx),
        format_num(y),
        format_num(scale_x),
        format_num(letter_spacing),
        escape_xml(text)
    )
}

fn render_pgl_backdrop_svg(badge_top: &str, badge_bottom: &str, uid: &str) -> String {
    let stat = &*PGL_BACKDROP_STATIC_SVG;
    format!(
        r##"<defs>
  <radialGradient id="pgl-glow-{uid}" cx="50%" cy="62%" r="68%">
    <stop offset="0%" stop-color="{BG_GLOW}"/>
    <stop offset="48%" stop-color="{BG_MID}"/>
    <stop offset="100%" stop-color="{BG_OUTER}"/>
  </radialGradient>
  <linearGradient id="pgl-stage-{uid}" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stop-color="{CRIMSON}" stop-opacity="0"/>
    <stop offset="100%" stop-color="{CRIMSON}" stop-opacity="0.20"/>
  </linearGradient>
</defs>
<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#pgl-glow-{uid})"/>
{}
<rect x="0" y="510" width="{WIDTH}" height="165" fill="url(#pgl-stage-{uid})"/>
{}
<text x="1129" y="26" text-anchor="middle" font-family="{FONT}" font-size="8.5" font-weight="700" fill="{WHITE}" letter-spacing="0.8">{}</text>
<rect x="1108" y="36" width="42" height="18" rx="3" fill="{BG_MID}"/>
<text x="1129" y="48.5" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{WHITE}" letter-spacing="0.5">{}</text>
{}"##,
        stat.corners,
        stat.stage_grid_and_chrome,
        escape_xml(badge_top),
        escape_xml(badge_bottom),
        stat.badge_footer
    )
}

fn render_cs2_side_icon_svg(side: Cs2Side, cx: f64, cy: f64, scale: f64, color: &str) -> String {
    match side {
        Cs2Side::Ct => format!(
            r##"<g transform="translate({cx:.1},{cy:.1}) scale({scale:.2})"><path d="M0 -7.2 L5.8 -4.4 L5.0 1.8 C4.2 5.0 2.0 6.8 0 7.6 C-2.0 6.8 -4.2 5.0 -5.0 1.8 L-5.8 -4.4 Z" fill="{color}"/><line x1="0" y1="-3.4" x2="0" y2="3.8" stroke="#081a33" stroke-width="1.5"/><line x1="-3.1" y1="-0.2" x2="3.1" y2="-0.2" stroke="#081a33" stroke-width="1.5"/></g>"##
        ),
        Cs2Side::T => format!(
            r##"<g transform="translate({cx:.1},{cy:.1}) scale({scale:.2})"><circle cx="0" cy="0" r="6.8" fill="{color}"/><polygon points="0,-4.7 1.25,-1.5 4.6,-1.5 1.9,0.55 2.9,3.9 0,1.9 -2.9,3.9 -1.9,0.55 -4.6,-1.5 -1.25,-1.5" fill="#2c1d02"/></g>"##
        ),
    }
}

fn render_cs2_method_icon_svg(
    method: Cs2RoundMethod,
    cx: f64,
    cy: f64,
    scale: f64,
    color: &str,
    cutout_color: &str,
) -> String {
    let inner = match method {
        Cs2RoundMethod::Elim => format!(
            r##"<path d="M0 -6.4 C3.8 -6.4 6.2 -3.8 6.2 -0.3 C6.2 1.8 5.0 3.3 3.6 4.1 L3.6 6.0 L1.7 6.0 L1.7 4.6 L0.6 4.6 L0.6 6.0 L-0.6 6.0 L-0.6 4.6 L-1.7 4.6 L-1.7 6.0 L-3.6 6.0 L-3.6 4.1 C-5.0 3.3 -6.2 1.8 -6.2 -0.3 C-6.2 -3.8 -3.8 -6.4 0 -6.4 Z" fill="{color}"/><circle cx="-2.2" cy="-0.6" r="1.45" fill="{cutout_color}"/><circle cx="2.2" cy="-0.6" r="1.45" fill="{cutout_color}"/><path d="M0 1.0 L0.9 2.7 L-0.9 2.7 Z" fill="{cutout_color}"/>"##
        ),
        Cs2RoundMethod::Defuse => format!(
            r##"<path d="M-2.2 -6.0 C-4.8 -4.0 -4.8 -0.8 -1.6 0.6 L-4.8 5.6 L-2.6 6.2 L0 1.8 L2.6 6.2 L4.8 5.6 L1.6 0.6 C4.8 -0.8 4.8 -4.0 2.2 -6.0 L1.2 -4.6 C2.7 -3.4 2.5 -1.4 0 -0.8 C-2.5 -1.4 -2.7 -3.4 -1.2 -4.6 Z" fill="{color}"/><circle cx="0" cy="0.3" r="1.05" fill="{cutout_color}"/>"##
        ),
        Cs2RoundMethod::Bomb => format!(
            r##"<polygon points="0,-6.8 1.7,-2.2 6.4,-3.6 2.9,-0.2 6.7,2.2 1.9,2.2 2.4,6.4 0,3.0 -2.4,6.4 -1.9,2.2 -6.7,2.2 -2.9,-0.2 -6.4,-3.6 -1.7,-2.2" fill="{color}"/><circle cx="0" cy="0.1" r="1.45" fill="{cutout_color}"/>"##
        ),
        Cs2RoundMethod::Time => format!(
            r##"<rect x="-1.8" y="-6.6" width="3.6" height="1.4" rx="0.6" fill="{color}"/><circle cx="0" cy="0.8" r="5.1" fill="none" stroke="{color}" stroke-width="1.7"/><polyline points="0,-2.2 0,0.9 2.6,2.1" fill="none" stroke="{color}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"##
        ),
        Cs2RoundMethod::Unknown => {
            return format!(
                r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="{color}"/>"##,
                3.2 * scale
            );
        }
    };
    format!(r##"<g transform="translate({cx:.1},{cy:.1}) scale({scale:.2})">{inner}</g>"##)
}

fn render_team_logo_in_crimson_tile(
    x: i32,
    y: i32,
    size: i32,
    code: &str,
    logo_uri: Option<&str>,
) -> String {
    let pad = if size <= 24 {
        3
    } else {
        (size as f64 * 0.1).round().max(4.0) as i32
    };
    let inner_size = size - pad * 2;
    let backing_pad = if size <= 24 {
        2
    } else {
        (size as f64 * 0.06).round().max(3.0) as i32
    };
    let backing_size = size - backing_pad * 2;
    let rx = (size as f64 * 0.06).round().max(2.0) as i32;

    let mut out = format!(
        r##"<rect x="{x}" y="{y}" width="{size}" height="{size}" fill="{CRIMSON}"/>
<rect x="{}" y="{}" width="{backing_size}" height="{backing_size}" rx="{rx}" fill="#180406" fill-opacity="0.28"/>"##,
        x + backing_pad,
        y + backing_pad
    );
    if let Some(uri) = logo_uri {
        let _ = write!(
            out,
            "\n<image href=\"{uri}\" x=\"{}\" y=\"{}\" width=\"{inner_size}\" height=\"{inner_size}\" preserveAspectRatio=\"xMidYMid meet\"/>",
            x + pad,
            y + pad
        );
    } else {
        let label: String = code.chars().take(4).collect::<String>().to_uppercase();
        let factor = if label.chars().count() >= 4 {
            0.24
        } else {
            0.30
        };
        let font_size = (size as f64 * factor).round().max(8.0) as i32;
        let _ = write!(
            out,
            "\n<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{FONT}\" font-size=\"{font_size}\" font-weight=\"700\" fill=\"{WHITE}\">{}</text>",
            format_num(x as f64 + size as f64 / 2.0),
            format_num(y as f64 + size as f64 / 2.0 + font_size as f64 * 0.35),
            escape_xml(&label)
        );
    }
    out
}

fn sort_players_for_board(players: &[Cs2PlayerMapStat]) -> Vec<&Cs2PlayerMapStat> {
    let mut sorted: Vec<&Cs2PlayerMapStat> = players.iter().collect();
    sorted.sort_by(|a, b| {
        b.rating
            .unwrap_or(0.0)
            .total_cmp(&a.rating.unwrap_or(0.0))
            .then_with(|| b.adr.total_cmp(&a.adr))
            .then_with(|| b.kd_diff.cmp(&a.kd_diff))
    });
    sorted
}

fn resolve_series_map_slots(series: &Cs2SeriesSummary) -> Vec<Cs2SeriesMapSlot> {
    if let Some(ref slots) = series.series_maps {
        if !slots.is_empty() {
            return slots.iter().take(5).cloned().collect();
        }
    }
    series
        .maps
        .iter()
        .take(5)
        .map(|m| Cs2SeriesMapSlot {
            map_number: m.map_number,
            map_name: m.map_name.clone(),
            picked_by_side: m.picked_by_side,
            picked_by_name: m.picked_by.clone(),
            team_a_score: Some(m.team_a_score),
            team_b_score: Some(m.team_b_score),
            winner_side: m.winner_side,
            played: true,
        })
        .collect()
}

fn lookup_team_logo<'a>(assets: &'a Cs2ChartAssetBundle, id: &str, code: &str) -> Option<&'a str> {
    assets
        .team_logos
        .get(id)
        .or_else(|| assets.team_logos.get(code))
        .map(String::as_str)
}

fn render_series_map_strip_svg(
    series: &Cs2SeriesSummary,
    active_map_number: u32,
    assets: &Cs2ChartAssetBundle,
) -> String {
    let slots = resolve_series_map_slots(series);
    if slots.is_empty() {
        return String::new();
    }

    let count = slots.len() as i32;
    let card_w = if count <= 3 {
        196
    } else if count == 4 {
        180
    } else {
        168
    };
    let gap = if count == 5 { 10 } else { 12 };
    let card_h = 100;
    let card_y = 162;
    let total_w = count * card_w + (count - 1) * gap;
    let start_x = ((WIDTH - total_w) as f64 / 2.0).round() as i32;

    let logo_a = lookup_team_logo(assets, &series.team_a.id, &series.team_a.code);
    let logo_b = lookup_team_logo(assets, &series.team_b.id, &series.team_b.code);

    let map_by_number: HashMap<u32, &Cs2MapSummary> =
        series.maps.iter().map(|m| (m.map_number, m)).collect();
    let mut nodes = Vec::new();

    for (idx, slot) in slots.iter().enumerate() {
        let cx = start_x + idx as i32 * (card_w + gap);
        let is_active = slot.map_number == active_map_number;
        let map_key = normalize_cs2_map_key(&slot.map_name);
        let map_img = assets.map_images.get(&map_key).map(String::as_str);
        let (fb_top, fb_bot) = get_map_fallback_gradient(&slot.map_name);
        let matching_map = map_by_number.get(&slot.map_number).copied();
        let header_fill = if is_active {
            CRIMSON_BRIGHT
        } else if slot.played {
            CRIMSON_DEEP
        } else {
            CRIMSON_DARK
        };
        let border_color = if is_active {
            WHITE
        } else if slot.played {
            CRIMSON_LINE
        } else {
            "#4a1317"
        };
        let border_w = if is_active { 2 } else { 1 };
        let clip_id = format!("cs2-map-card-{idx}");

        nodes.push(format!(
            r##"<defs>
  <linearGradient id="cs2-map-fb-{idx}" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="{fb_top}"/><stop offset="100%" stop-color="{fb_bot}"/></linearGradient>
  <clipPath id="{clip_id}"><rect x="{cx}" y="{}" width="{card_w}" height="53"/></clipPath>
</defs>
<rect x="{cx}" y="{card_y}" width="{card_w}" height="{card_h}" fill="#120608"/>
<rect x="{cx}" y="{card_y}" width="{card_w}" height="23" fill="{header_fill}"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{}" letter-spacing="1">{}</text>
<rect x="{cx}" y="{}" width="{card_w}" height="53" fill="url(#cs2-map-fb-{idx})"/>"##,
            card_y + 23,
            format_num(cx as f64 + card_w as f64 / 2.0),
            format_num(card_y as f64 + 15.5),
            if slot.played || is_active {
                WHITE
            } else {
                TEXT_MUTED
            },
            escape_xml(&slot.map_name.to_uppercase()),
            card_y + 23
        ));

        if let Some(img) = map_img {
            nodes.push(format!(
                r##"<image href="{img}" x="{cx}" y="{}" width="{card_w}" height="53" preserveAspectRatio="xMidYMid slice" clip-path="url(#{clip_id})"/>"##,
                card_y + 23
            ));
        }

        let scrim_opacity = if is_active {
            "0.36"
        } else if slot.played {
            "0.56"
        } else {
            "0.72"
        };
        let score_text = match (slot.played, slot.team_a_score, slot.team_b_score) {
            (true, Some(a), Some(b)) => format!("{a} - {b}"),
            _ => "—".to_owned(),
        };
        nodes.push(format!(
            r##"<rect x="{cx}" y="{}" width="{card_w}" height="53" fill="#090405" fill-opacity="{scrim_opacity}"/>"##,
            card_y + 23
        ));
        nodes.push(condensed_text_svg(
            &score_text,
            cx as f64 + card_w as f64 / 2.0,
            (card_y + 60) as f64,
            if slot.played { 30 } else { 24 },
            0.9,
            if slot.played { WHITE } else { TEXT_MUTED },
            1.0,
        ));

        let foot_y = card_y + 76;
        nodes.push(format!(
            r##"<rect x="{cx}" y="{foot_y}" width="{card_w}" height="24" fill="#120608"/>"##
        ));

        match slot.picked_by_side {
            Some(TeamSide::A) => nodes.push(render_team_logo_in_crimson_tile(
                cx,
                foot_y,
                24,
                &series.team_a.code,
                logo_a,
            )),
            Some(TeamSide::B) => nodes.push(render_team_logo_in_crimson_tile(
                cx,
                foot_y,
                24,
                &series.team_b.code,
                logo_b,
            )),
            None => nodes.push(format!(
                r##"<rect x="{cx}" y="{foot_y}" width="26" height="24" fill="#2e0d11"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="7.5" font-weight="700" fill="{TEXT_SOFT}">DEC</text>"##,
                cx + 13,
                format_num(foot_y as f64 + 15.5)
            )),
        }

        let action_label = if slot.picked_by_side.is_some() {
            "PICKED"
        } else {
            "DECIDER"
        };
        let first_half_side = matching_map.and_then(|m| m.first_half_team_a_side);
        let label_center_x = if first_half_side.is_some() {
            cx as f64 + card_w as f64 / 2.0 - 11.0
        } else {
            cx as f64 + card_w as f64 / 2.0
        };
        nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{}" letter-spacing="0.8">{action_label}</text>"##,
            format_num(label_center_x),
            format_num(foot_y as f64 + 15.5),
            if slot.played { WHITE } else { TEXT_MUTED }
        ));

        if let Some(side_team_a) = first_half_side {
            let shown_side = if slot.picked_by_side == Some(TeamSide::B) {
                side_team_a.opposite()
            } else {
                side_team_a
            };
            let div_x = cx + card_w - 50;
            nodes.push(format!(
                r##"<line x1="{div_x}" y1="{}" x2="{div_x}" y2="{}" stroke="{CRIMSON_LINE}" stroke-width="1"/>"##,
                foot_y + 4,
                foot_y + 20
            ));
            nodes.push(render_cs2_side_icon_svg(
                shown_side,
                (div_x + 13) as f64,
                (foot_y + 12) as f64,
                0.92,
                match shown_side {
                    Cs2Side::Ct => CT_BLUE,
                    Cs2Side::T => T_GOLD,
                },
            ));
        }

        match (slot.played, slot.winner_side) {
            (true, Some(TeamSide::A)) => nodes.push(render_team_logo_in_crimson_tile(
                cx + card_w - 24,
                foot_y,
                24,
                &series.team_a.code,
                logo_a,
            )),
            (true, Some(TeamSide::B)) => nodes.push(render_team_logo_in_crimson_tile(
                cx + card_w - 24,
                foot_y,
                24,
                &series.team_b.code,
                logo_b,
            )),
            _ => nodes.push(format!(
                r##"<rect x="{}" y="{foot_y}" width="24" height="24" fill="#1d0b0e"/>"##,
                cx + card_w - 24
            )),
        }

        nodes.push(format!(
            r##"<rect x="{cx}" y="{card_y}" width="{card_w}" height="{card_h}" fill="none" stroke="{border_color}" stroke-width="{border_w}"/>"##
        ));
    }

    nodes.join("\n")
}

fn render_scoreboard_player_row_svg(
    player: Option<&Cs2PlayerMapStat>,
    side: TeamSide,
    is_top: bool,
    ry: i32,
) -> String {
    let Some(player) = player else {
        return String::new();
    };
    let ign_upper = truncate_text(&player.ign.to_uppercase(), 14);
    let ign_len = ign_upper.chars().count();
    let ign_size = if ign_len > 12 {
        "13.5"
    } else if ign_len > 10 {
        "15.5"
    } else {
        "17.5"
    };
    let rating_text = player
        .rating
        .map(|r| format!("{r:.2}"))
        .unwrap_or_else(|| "—".to_owned());
    let kd_text = format!("{}-{}", player.kills, player.deaths);
    let adr_text = format!("{:.1}", player.adr);
    let kast_text = player
        .kast_pct
        .map(|k| format!("{k:.1}%"))
        .unwrap_or_else(|| "—".to_owned());
    let row_h = if is_top { 44 } else { 42 };
    let stat_y = ry as f64 + row_h as f64 / 2.0 + 7.0;
    let row_fill = if is_top { WHITE } else { ROW_DARK };
    let num_fill = if is_top { TEXT_DARK } else { WHITE };
    let num_size = if is_top { "19.5" } else { "18.5" };
    let small_num_size = if is_top { 17 } else { 16 };
    let ign_y = format_num(ry as f64 + row_h as f64 / 2.0 + 6.0);
    let stat_y_s = format_num(stat_y);

    let mut nodes = Vec::new();
    match side {
        TeamSide::A => {
            if is_top {
                nodes.push(format!(
                    r##"<rect x="46" y="{ry}" width="494" height="{row_h}" fill="{WHITE}"/>"##
                ));
                nodes.push(format!(
                    r##"<text x="58" y="{ign_y}" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{TEXT_DARK}">{}</text>"##,
                    escape_xml(&ign_upper)
                ));
            } else {
                nodes.push(format!(
                    r##"<rect x="196" y="{ry}" width="344" height="{row_h}" fill="{row_fill}" stroke="#3a1216" stroke-width="1"/>"##
                ));
                nodes.push(format!(
                    r##"<rect x="46" y="{ry}" width="146" height="{row_h}" fill="{CRIMSON}"/>"##
                ));
                nodes.push(format!(
                    r##"<text x="58" y="{ign_y}" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{WHITE}">{}</text>"##,
                    escape_xml(&ign_upper)
                ));
            }
            nodes.push(format!(
                r##"<text x="244" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&rating_text)
            ));
            nodes.push(format!(
                r##"<text x="334" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{small_num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&kd_text)
            ));
            nodes.push(format!(
                r##"<text x="416" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&adr_text)
            ));
            nodes.push(format!(
                r##"<text x="499" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{small_num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&kast_text)
            ));
        }
        TeamSide::B => {
            if is_top {
                nodes.push(format!(
                    r##"<rect x="660" y="{ry}" width="494" height="{row_h}" fill="{WHITE}"/>"##
                ));
                nodes.push(format!(
                    r##"<text x="1142" y="{ign_y}" text-anchor="end" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{TEXT_DARK}">{}</text>"##,
                    escape_xml(&ign_upper)
                ));
            } else {
                nodes.push(format!(
                    r##"<rect x="660" y="{ry}" width="344" height="{row_h}" fill="{row_fill}" stroke="#3a1216" stroke-width="1"/>"##
                ));
                nodes.push(format!(
                    r##"<rect x="1008" y="{ry}" width="146" height="{row_h}" fill="{CRIMSON}"/>"##
                ));
                nodes.push(format!(
                    r##"<text x="1142" y="{ign_y}" text-anchor="end" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{WHITE}">{}</text>"##,
                    escape_xml(&ign_upper)
                ));
            }
            nodes.push(format!(
                r##"<text x="706" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&rating_text)
            ));
            nodes.push(format!(
                r##"<text x="796" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{small_num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&kd_text)
            ));
            nodes.push(format!(
                r##"<text x="878" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&adr_text)
            ));
            nodes.push(format!(
                r##"<text x="961" y="{stat_y_s}" text-anchor="middle" font-family="{FONT}" font-size="{small_num_size}" font-weight="700" fill="{num_fill}">{}</text>"##,
                escape_xml(&kast_text)
            ));
        }
    }
    nodes.join("\n")
}

fn render_scoreboard_center_pedestal_svg(
    series: &Cs2SeriesSummary,
    map: &Cs2MapSummary,
    assets: &Cs2ChartAssetBundle,
) -> String {
    let x = 550;
    let y = 278;
    let w = 100;
    let h = 284;
    let cx = 600;
    let win_team = match map.winner_side {
        Some(TeamSide::A) => Some(&series.team_a),
        Some(TeamSide::B) => Some(&series.team_b),
        None => None,
    };
    let map_upper = map.map_name.to_uppercase();
    let map_font_size = if map_upper.chars().count() > 7 {
        "12.5"
    } else {
        "14.5"
    };

    let mut nodes = vec![
        format!(
            r##"<defs>
  <linearGradient id="cs2-pedestal" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stop-color="#2b070b"/>
    <stop offset="55%" stop-color="#120406"/>
    <stop offset="100%" stop-color="#33080d"/>
  </linearGradient>
</defs>
<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="url(#cs2-pedestal)" stroke="{CRIMSON_LINE}" stroke-width="1.2"/>
<rect x="{}" y="{}" width="{}" height="22" fill="{CRIMSON}"/>
<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{WHITE}" letter-spacing="1">MAP {}</text>
<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="{map_font_size}" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="0.8">{}</text>"##,
            x + 12,
            y + 12,
            w - 24,
            y + 27,
            map.map_number,
            y + 60,
            escape_xml(&map_upper)
        ),
        condensed_text_svg(
            &format!("{} - {}", map.team_a_score, map.team_b_score),
            cx as f64,
            (y + 102) as f64,
            32,
            0.88,
            WHITE,
            0.5,
        ),
        format!(
            r##"<rect x="{}" y="{}" width="48" height="3" fill="{CRIMSON}"/>
<rect x="{}" y="{}" width="68" height="68" rx="6" fill="#0b0405" stroke="{CRIMSON_BORDER}" stroke-width="1.5"/>"##,
            cx - 24,
            y + 114,
            cx - 34,
            y + 136
        ),
    ];

    if let Some(wt) = win_team {
        if let Some(win_logo) = lookup_team_logo(assets, &wt.id, &wt.code) {
            nodes.push(format!(
                r##"<image href="{win_logo}" x="{}" y="{}" width="52" height="52" preserveAspectRatio="xMidYMid meet"/>"##,
                cx - 26,
                y + 144
            ));
        } else {
            let code4: String = wt.code.chars().take(4).collect::<String>().to_uppercase();
            nodes.push(format!(
                r##"<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="16" font-weight="700" fill="{WHITE}">{}</text>"##,
                y + 176,
                escape_xml(&code4)
            ));
        }
        let code5: String = wt.code.chars().take(5).collect::<String>().to_uppercase();
        nodes.push(format!(
            r##"<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="1.1">MAP WIN</text>
<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="14" font-weight="700" fill="{WHITE}" letter-spacing="0.6">{}</text>"##,
            y + 228,
            y + 250,
            escape_xml(&code5)
        ));
    } else {
        nodes.push(format!(
            r##"<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="13" font-weight="700" fill="{TEXT_MUTED}">LIVE</text>
<text x="{cx}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{TEXT_MUTED}" letter-spacing="1">TIED</text>"##,
            y + 176,
            y + 230
        ));
    }

    nodes.join("\n")
}

fn render_compact_map_timeline_svg(map: &Cs2MapSummary, code_a: &str, code_b: &str) -> String {
    let x = 46;
    let y = 582;
    let w = 1108;
    let h = 62;
    let code_a5: String = code_a.chars().take(5).collect::<String>().to_uppercase();
    let code_b5: String = code_b.chars().take(5).collect::<String>().to_uppercase();

    let mut nodes = vec![format!(
        r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="5" fill="#0d0708" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="{}" y="{}" font-family="{FONT}" font-size="9" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="1">ROUND TIMELINE</text>
<rect x="{}" y="{}" width="8" height="8" rx="1.5" fill="{CT_BLUE}"/>
<text x="{}" y="{}" font-family="{FONT}" font-size="8.5" font-weight="600" fill="{TEXT_MUTED}">CT</text>
<rect x="{}" y="{}" width="8" height="8" rx="1.5" fill="{T_GOLD}"/>
<text x="{}" y="{}" font-family="{FONT}" font-size="8.5" font-weight="600" fill="{TEXT_MUTED}">T</text>
<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="8.5" font-weight="600" fill="{TEXT_MUTED}">•  HT = Halftime  •  Skull / Pliers / Bomb / Clock</text>
<text x="{}" y="{}" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}">{}</text>
<text x="{}" y="{}" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}">{}</text>"##,
        x + 14,
        y + 15,
        x + w - 294,
        y + 7,
        x + w - 282,
        format_num(y as f64 + 14.5),
        x + w - 262,
        y + 7,
        x + w - 250,
        format_num(y as f64 + 14.5),
        x + w - 14,
        format_num(y as f64 + 14.5),
        x + 14,
        y + 34,
        escape_xml(&code_a5),
        x + 14,
        y + 53,
        escape_xml(&code_b5)
    )];

    if map.rounds.is_empty() {
        nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="11.5" fill="{TEXT_MUTED}">Round-by-round timeline unavailable</text>"##,
            format_num(x as f64 + w as f64 / 2.0 + 20.0),
            y + 42
        ));
        return nodes.join("\n");
    }

    let start_x = x + 68;
    let avail_w = w - 82;
    let count = map.rounds.len().min(36) as i32;
    let gap = if count > 26 { 2 } else { 3 };
    let divider_w = if count > 12 { 14 } else { 0 } + if count > 24 { 14 } else { 0 };
    let raw_cell_w =
        ((avail_w - (count - 1) * gap - divider_w) as f64 / count as f64).floor() as i32;
    let cell_w = raw_cell_w.clamp(16, 48);
    let cell_h = 16;
    let total_w = count * cell_w + (count - 1) * gap + divider_w;
    let mut cursor_x = start_x + (avail_w - total_w).max(0) / 2;

    for r in map.rounds.iter().take(count as usize) {
        if r.round_number == 13 || r.round_number == 25 {
            let div_label = if r.round_number == 13 { "HT" } else { "OT" };
            nodes.push(format!(
                r##"<rect x="{}" y="{}" width="10" height="35" rx="1.5" fill="{CRIMSON}"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="6.5" font-weight="700" fill="{WHITE}">{div_label}</text>"##,
                cursor_x + 1,
                y + 22,
                cursor_x + 6,
                y + 42
            ));
            cursor_x += 14;
        }

        let win_y = match r.winner_side {
            TeamSide::A => y + 22,
            TeamSide::B => y + 41,
        };
        let (fill, icon_color) = match r.team_side {
            Cs2Side::Ct => (CT_BLUE, WHITE),
            Cs2Side::T => (T_GOLD, "#241602"),
        };

        nodes.push(format!(
            r##"<rect x="{cursor_x}" y="{}" width="{cell_w}" height="{cell_h}" rx="2.5" fill="#171012"/>
<rect x="{cursor_x}" y="{}" width="{cell_w}" height="{cell_h}" rx="2.5" fill="#171012"/>
<rect x="{cursor_x}" y="{win_y}" width="{cell_w}" height="{cell_h}" rx="2.5" fill="{fill}"/>"##,
            y + 22,
            y + 41
        ));
        nodes.push(render_cs2_method_icon_svg(
            r.method,
            cursor_x as f64 + cell_w as f64 / 2.0,
            win_y as f64 + cell_h as f64 / 2.0,
            0.85,
            icon_color,
            fill,
        ));

        cursor_x += cell_w + gap;
    }

    nodes.join("\n")
}

/// Page 1 — PGL Broadcast Per-Map Scoreboard Card (1200x675).
pub fn build_cs2_map_data_chart_svg(
    series: &Cs2SeriesSummary,
    map_number: u32,
    assets: &Cs2ChartAssetBundle,
) -> Result<String, String> {
    let map = series
        .maps
        .iter()
        .find(|m| m.map_number == map_number)
        .or_else(|| series.maps.first())
        .ok_or_else(|| {
            format!(
                "CS2 map {map_number} not found in series {}",
                series.match_id
            )
        })?;

    let logo_a = lookup_team_logo(assets, &series.team_a.id, &series.team_a.code);
    let logo_b = lookup_team_logo(assets, &series.team_b.id, &series.team_b.code);

    let half_a_text = match (map.team_a_ct, map.team_a_t) {
        (Some(ct), Some(t)) => format!("MAP {} HALF SPLIT: CT {ct} / T {t}", map.map_number),
        _ => format!("MAP {} SCORE: {}", map.map_number, map.team_a_score),
    };
    let half_b_text = match (map.team_b_ct, map.team_b_t) {
        (Some(ct), Some(t)) => format!("MAP {} HALF SPLIT: CT {ct} / T {t}", map.map_number),
        _ => format!("MAP {} SCORE: {}", map.map_number, map.team_b_score),
    };

    let name_a = truncate_text(&series.team_a.name.to_uppercase(), 20);
    let name_b = truncate_text(&series.team_b.name.to_uppercase(), 20);
    let name_size_a = if name_a.chars().count() > 17 {
        19
    } else if name_a.chars().count() > 13 {
        23
    } else {
        27
    };
    let name_size_b = if name_b.chars().count() > 17 {
        19
    } else if name_b.chars().count() > 13 {
        23
    } else {
        27
    };

    let center_score = if series.best_of == 1 {
        format!("{} - {}", map.team_a_score, map.team_b_score)
    } else {
        format!("{} - {}", series.team_a.map_wins, series.team_b.map_wins)
    };

    let tourney_short = truncate_text(&series.tournament_name.to_uppercase(), 44);
    let crumb = format!(
        "{tourney_short}  •  MAP {}: {}",
        map.map_number,
        map.map_name.to_uppercase()
    );

    let sorted_a = sort_players_for_board(&map.team_a_players);
    let sorted_b = sort_players_for_board(&map.team_b_players);

    let mut parts = vec![
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">"##),
        render_pgl_backdrop_svg("CS2", &format!("BO{}", series.best_of), "sb"),
        format!(
            r##"<text x="600" y="21" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="1.5">{}</text>"##,
            escape_xml(&crumb)
        ),
        condensed_text_svg("SCOREBOARD", 600.0, 66.0, 52, 0.86, CRIMSON, 1.5),
        render_team_logo_in_crimson_tile(46, 76, 72, &series.team_a.code, logo_a),
        format!(
            r##"<rect x="118" y="76" width="388" height="72" fill="{WHITE}"/>
<text x="136" y="110" font-family="{FONT}" font-size="{name_size_a}" font-weight="700" fill="{TEXT_DARK}">{}</text>
<text x="136" y="133" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{CRIMSON}" letter-spacing="0.5">{}</text>
<rect x="522" y="76" width="156" height="72" fill="{CRIMSON}" stroke="#ef4444" stroke-opacity="0.45" stroke-width="1"/>"##,
            escape_xml(&name_a),
            escape_xml(&half_a_text)
        ),
        condensed_text_svg(&center_score, 600.0, 127.0, 44, 0.88, WHITE, 1.0),
        format!(
            r##"<rect x="694" y="76" width="388" height="72" fill="{WHITE}"/>
<text x="1064" y="110" text-anchor="end" font-family="{FONT}" font-size="{name_size_b}" font-weight="700" fill="{TEXT_DARK}">{}</text>
<text x="1064" y="133" text-anchor="end" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{CRIMSON}" letter-spacing="0.5">{}</text>"##,
            escape_xml(&name_b),
            escape_xml(&half_b_text)
        ),
        render_team_logo_in_crimson_tile(1082, 76, 72, &series.team_b.code, logo_b),
        render_series_map_strip_svg(series, map.map_number, assets),
        format!(
            r##"<rect x="198" y="278" width="92" height="26" fill="{CRIMSON}"/>
<text x="244" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">RATING 3.0</text>
<rect x="294" y="278" width="80" height="26" fill="{CRIMSON}"/>
<text x="334" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">K - D</text>
<rect x="378" y="278" width="76" height="26" fill="{CRIMSON}"/>
<text x="416" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">ADR</text>
<rect x="458" y="278" width="82" height="26" fill="{CRIMSON}"/>
<text x="499" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">KAST</text>
<rect x="660" y="278" width="92" height="26" fill="{CRIMSON}"/>
<text x="706" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">RATING 3.0</text>
<rect x="756" y="278" width="80" height="26" fill="{CRIMSON}"/>
<text x="796" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">K - D</text>
<rect x="840" y="278" width="76" height="26" fill="{CRIMSON}"/>
<text x="878" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">ADR</text>
<rect x="920" y="278" width="82" height="26" fill="{CRIMSON}"/>
<text x="961" y="295" text-anchor="middle" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">KAST</text>"##
        ),
        render_scoreboard_center_pedestal_svg(series, map, assets),
    ];

    for i in 0..5 {
        let ry = 310 + i as i32 * 52;
        parts.push(render_scoreboard_player_row_svg(
            sorted_a.get(i).copied(),
            TeamSide::A,
            i == 0,
            ry,
        ));
        parts.push(render_scoreboard_player_row_svg(
            sorted_b.get(i).copied(),
            TeamSide::B,
            i == 0,
            ry,
        ));
    }

    if sorted_a.is_empty() {
        parts.push(format!(
            r##"<rect x="46" y="310" width="494" height="252" fill="{ROW_DARK}" stroke="#3a1216" stroke-width="1"/>
<text x="293" y="440" text-anchor="middle" font-family="{FONT}" font-size="13" fill="{TEXT_MUTED}">Player stats unavailable</text>"##
        ));
    }
    if sorted_b.is_empty() {
        parts.push(format!(
            r##"<rect x="660" y="310" width="494" height="252" fill="{ROW_DARK}" stroke="#3a1216" stroke-width="1"/>
<text x="907" y="440" text-anchor="middle" font-family="{FONT}" font-size="13" fill="{TEXT_MUTED}">Player stats unavailable</text>"##
        ));
    }

    parts.push(render_compact_map_timeline_svg(
        map,
        &series.team_a.code,
        &series.team_b.code,
    ));
    parts.push("</svg>".to_owned());
    Ok(parts.join("\n"))
}

pub fn render_cs2_map_data_chart_png(
    series: &Cs2SeriesSummary,
    map_number: u32,
    assets: &Cs2ChartAssetBundle,
) -> Result<Vec<u8>, RenderError> {
    let svg = build_cs2_map_data_chart_svg(series, map_number, assets)
        .map_err(RenderError::InvalidSvg)?;
    svg_to_png_direct(&svg)
}

fn select_standout_map_for_mvp(
    series: &Cs2SeriesSummary,
) -> (Option<&Cs2MapSummary>, Option<&Cs2MvpMapEntry>) {
    let Some(ref mvp) = series.mvp else {
        let fallback = series
            .maps
            .iter()
            .find(|m| !m.rounds.is_empty())
            .or_else(|| series.maps.first());
        return (fallback, None);
    };
    if mvp.maps.is_empty() {
        let fallback = series
            .maps
            .iter()
            .find(|m| !m.rounds.is_empty())
            .or_else(|| series.maps.first());
        return (fallback, None);
    }

    let map_by_number: HashMap<u32, &Cs2MapSummary> =
        series.maps.iter().map(|m| (m.map_number, m)).collect();
    let mut ranked: Vec<(&Cs2MvpMapEntry, &Cs2MapSummary)> = mvp
        .maps
        .iter()
        .filter_map(|entry| map_by_number.get(&entry.map_number).map(|m| (entry, *m)))
        .collect();

    if ranked.is_empty() {
        let fallback = series
            .maps
            .iter()
            .find(|m| !m.rounds.is_empty())
            .or_else(|| series.maps.first());
        return (fallback, mvp.maps.first());
    }

    ranked.sort_by(|(ex, mx), (ey, my)| {
        let hx = i32::from(!mx.rounds.is_empty());
        let hy = i32::from(!my.rounds.is_empty());
        hy.cmp(&hx)
            .then_with(|| {
                ey.rating
                    .unwrap_or(-1.0)
                    .total_cmp(&ex.rating.unwrap_or(-1.0))
            })
            .then_with(|| ey.adr.unwrap_or(0.0).total_cmp(&ex.adr.unwrap_or(0.0)))
            .then_with(|| ey.won.cmp(&ex.won))
            .then_with(|| (ey.kills - ey.deaths).cmp(&(ex.kills - ex.deaths)))
    });

    let (best_entry, best_map) = ranked[0];
    (Some(best_map), Some(best_entry))
}

fn render_mvp_map_log_panel_svg(
    series: &Cs2SeriesSummary,
    best_map_number: Option<u32>,
    assets: &Cs2ChartAssetBundle,
) -> String {
    let mvp = series.mvp.as_ref().expect("checked before call");
    let x = 52;
    let y = 338;
    let w = 404;
    let h = 188;
    let shown_maps: Vec<&Cs2MvpMapEntry> = mvp.maps.iter().take(5).collect();
    let body_y = y + 24;
    let body_h = h - 24;
    let plural = if mvp.maps_played == 1 { "" } else { "S" };

    let mut nodes = vec![format!(
        r##"<rect x="{x}" y="{y}" width="{w}" height="24" fill="{CRIMSON}"/>
<text x="{}" y="{}" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}" letter-spacing="1">SERIES MAP LOG  •  {} MAP{plural}</text>
<rect x="{x}" y="{body_y}" width="{w}" height="{body_h}" fill="#0c0607" stroke="{CRIMSON_LINE}" stroke-width="1"/>"##,
        x + 12,
        y + 16,
        mvp.maps_played
    )];

    if shown_maps.is_empty() {
        nodes.push(format!(
            r##"<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="12" fill="{TEXT_MUTED}">Per-map log unavailable</text>"##,
            format_num(x as f64 + w as f64 / 2.0),
            format_num(body_y as f64 + body_h as f64 / 2.0 + 4.0)
        ));
        return nodes.join("\n");
    }

    let row_h = ((body_h - 4) as f64 / shown_maps.len() as f64).floor() as i32;
    let compact = row_h < 36;

    for (idx, m) in shown_maps.iter().enumerate() {
        let ry = body_y + 2 + idx as i32 * row_h;
        let is_best = best_map_number == Some(m.map_number);
        let row_bg = if is_best {
            Some("#26070a")
        } else if idx % 2 == 1 {
            Some(ROW_ALT)
        } else {
            None
        };
        let map_key = normalize_cs2_map_key(&m.map_name);
        let map_img = assets.map_images.get(&map_key).map(String::as_str);
        let (fb_top, fb_bot) = get_map_fallback_gradient(&m.map_name);
        let thumb_x = x + 8;
        let thumb_y = ry + 3;
        let thumb_w = 54;
        let thumb_h = row_h - 6;
        let clip_id = format!("cs2-log-thumb-{idx}");
        let r_text = m
            .rating
            .map(|r| format!("R3.0 {r:.2}"))
            .unwrap_or_else(|| "R3.0 —".to_owned());
        let adr_part = m.adr.map(|a| format!("{a:.0} ADR")).unwrap_or_default();
        let (badge_fill, badge_label) = if m.won {
            ("#166534", "WIN")
        } else {
            ("#7f1d1d", "LOSS")
        };

        nodes.push(format!(
            r##"<defs>
  <linearGradient id="cs2-log-fb-{idx}" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="{fb_top}"/><stop offset="100%" stop-color="{fb_bot}"/></linearGradient>
  <clipPath id="{clip_id}"><rect x="{thumb_x}" y="{thumb_y}" width="{thumb_w}" height="{thumb_h}" rx="2"/></clipPath>
</defs>"##
        ));

        if let Some(bg) = row_bg {
            nodes.push(format!(
                r##"<rect x="{}" y="{ry}" width="{}" height="{row_h}" fill="{bg}"/>"##,
                x + 1,
                w - 2
            ));
        }
        if is_best {
            nodes.push(format!(
                r##"<rect x="{}" y="{ry}" width="4" height="{row_h}" fill="{CRIMSON_BRIGHT}"/>"##,
                x + 1
            ));
        }
        if idx > 0 {
            nodes.push(format!(
                r##"<line x1="{}" y1="{ry}" x2="{}" y2="{ry}" stroke="#2f1014" stroke-width="1"/>"##,
                x + 6,
                x + w - 6
            ));
        }

        nodes.push(format!(
            r##"<rect x="{thumb_x}" y="{thumb_y}" width="{thumb_w}" height="{thumb_h}" rx="2" fill="url(#cs2-log-fb-{idx})"/>"##
        ));
        if let Some(img) = map_img {
            nodes.push(format!(
                r##"<image href="{img}" x="{thumb_x}" y="{thumb_y}" width="{thumb_w}" height="{thumb_h}" preserveAspectRatio="xMidYMid slice" clip-path="url(#{clip_id})"/>"##
            ));
        }

        if compact {
            nodes.push(format!(
                r##"<text x="{}" y="{}" font-family="{FONT}" font-size="11" font-weight="700" fill="{WHITE}">{}</text>
<rect x="{}" y="{}" width="38" height="16" rx="2" fill="{badge_fill}"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="8.5" font-weight="700" fill="{WHITE}">{badge_label}</text>
<text x="{}" y="{}" font-family="{FONT}" font-size="11" font-weight="700" fill="{TEXT_SOFT}">{}</text>
<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{WHITE}">{}</text>"##,
                x + 70,
                format_num(ry as f64 + row_h as f64 / 2.0 + 4.0),
                escape_xml(&truncate_text(&m.map_name.to_uppercase(), 9)),
                x + 150,
                ry + ((row_h - 16) as f64 / 2.0).round() as i32,
                x + 169,
                format_num(ry as f64 + row_h as f64 / 2.0 + 3.5),
                x + 196,
                format_num(ry as f64 + row_h as f64 / 2.0 + 4.0),
                escape_xml(&m.score),
                x + w - 10,
                format_num(ry as f64 + row_h as f64 / 2.0 + 4.0),
                escape_xml(&format!("{r_text} • {}-{}", m.kills, m.deaths))
            ));
        } else {
            let bottom_right = if adr_part.is_empty() {
                format!("{}-{}", m.kills, m.deaths)
            } else {
                format!("{}-{}  •  {adr_part}", m.kills, m.deaths)
            };
            nodes.push(format!(
                r##"<text x="{}" y="{}" font-family="{FONT}" font-size="12" font-weight="700" fill="{WHITE}">{}</text>
<rect x="{}" y="{}" width="38" height="14" rx="2" fill="{badge_fill}"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="8" font-weight="700" fill="{WHITE}">{badge_label}</text>
<text x="{}" y="{}" font-family="{FONT}" font-size="10.5" font-weight="700" fill="{TEXT_SOFT}">{}</text>
<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="12" font-weight="700" fill="{}">{}</text>
<text x="{}" y="{}" text-anchor="end" font-family="{FONT}" font-size="10" fill="{TEXT_MUTED}">{}</text>"##,
                x + 70,
                ry + 16,
                escape_xml(&truncate_text(&m.map_name.to_uppercase(), 11)),
                x + 70,
                ry + 21,
                x + 89,
                format_num(ry as f64 + 31.5),
                x + 115,
                ry + 32,
                escape_xml(&m.score),
                x + w - 12,
                ry + 16,
                if is_best { "#ff6b70" } else { WHITE },
                escape_xml(&r_text),
                x + w - 12,
                ry + 32,
                escape_xml(&bottom_right)
            ));
        }
    }

    nodes.join("\n")
}

fn render_standout_round_timeline_svg(
    standout_map: Option<&Cs2MapSummary>,
    mvp_map_entry: Option<&Cs2MvpMapEntry>,
    mvp_side: TeamSide,
) -> String {
    let x = 492;
    let w = 656;
    let header_y = 432;

    let map_title = match standout_map {
        Some(m) => {
            let score_suffix = mvp_map_entry
                .map(|e| format!(" ({})", e.score))
                .unwrap_or_default();
            format!("STANDOUT MAP: {}{score_suffix}", m.map_name.to_uppercase())
        }
        None => "ROUND TIMELINE".to_owned(),
    };
    let right_stats = match mvp_map_entry {
        Some(e) => {
            let r = e
                .rating
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "—".to_owned());
            format!("R3.0 {r}  •  {}-{}", e.kills, e.deaths)
        }
        None => String::new(),
    };

    let mut nodes = vec![format!(
        r##"<line x1="{x}" y1="408" x2="{}" y2="408" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="{x}" y="{header_y}" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="1">{}</text>
<text x="{}" y="{header_y}" text-anchor="end" font-family="{FONT}" font-size="11.5" font-weight="700" fill="{WHITE}" letter-spacing="0.6">{}</text>"##,
        x + w,
        escape_xml(&map_title),
        x + w,
        escape_xml(&right_stats)
    )];

    let rounds = standout_map.map(|m| m.rounds.as_slice()).unwrap_or(&[]);
    if rounds.is_empty() {
        nodes.push(format!(
            r##"<rect x="{x}" y="448" width="{w}" height="122" rx="4" fill="#0d0708" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="{}" y="514" text-anchor="middle" font-family="{FONT}" font-size="13" fill="{TEXT_MUTED}">Round-by-round timeline unavailable</text>"##,
            format_num(x as f64 + w as f64 / 2.0)
        ));
        return nodes.join("\n");
    }

    let count = rounds.len().min(36) as i32;
    let gap = if count > 26 { 2 } else { 3 };
    let ht_w = if count > 12 { 22 } else { 0 };
    let ot_w = if count > 24 { 18 } else { 0 };
    let divider_total_w = if ht_w > 0 { ht_w + 4 } else { 0 } + if ot_w > 0 { ot_w + 4 } else { 0 };
    let raw_cell_w =
        ((w - (count - 1) * gap - divider_total_w) as f64 / count as f64).floor() as i32;
    let cell_w = raw_cell_w.clamp(11, 24);
    let total_rendered_w = count * cell_w + (count - 1) * gap + divider_total_w;
    let mut cursor_x = x + ((w - total_rendered_w) as f64 / 2.0).floor() as i32;

    let top_y = 456;
    let top_h = 32;
    let mid_y = 494;
    let mid_h = 28;
    let bot_y = 528;
    let bot_h = 30;
    let icon_scale = if cell_w < 15 {
        0.72
    } else if cell_w < 20 {
        0.88
    } else {
        1.05
    };

    for r in rounds.iter().take(count as usize) {
        if r.round_number == 13 && ht_w > 0 {
            nodes.push(format!(
                r##"<rect x="{}" y="{}" width="{ht_w}" height="106" rx="2" fill="{CRIMSON}"/>
<text transform="translate({},{}) rotate(-90)" text-anchor="middle" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{WHITE}" letter-spacing="1.2">HALF TIME</text>"##,
                cursor_x + 1,
                top_y - 2,
                format_num(cursor_x as f64 + 1.0 + ht_w as f64 / 2.0 + 3.5),
                top_y + 51
            ));
            cursor_x += ht_w + 4;
        } else if r.round_number == 25 && ot_w > 0 {
            nodes.push(format!(
                r##"<rect x="{}" y="{}" width="{ot_w}" height="106" rx="2" fill="{CRIMSON_DEEP}"/>
<text transform="translate({},{}) rotate(-90)" text-anchor="middle" font-family="{FONT}" font-size="9" font-weight="700" fill="{WHITE}" letter-spacing="1">OT</text>"##,
                cursor_x + 1,
                top_y - 2,
                format_num(cursor_x as f64 + 1.0 + ot_w as f64 / 2.0 + 3.5),
                top_y + 51
            ));
            cursor_x += ot_w + 4;
        }

        let mvp_won = r.winner_side == mvp_side;
        let mvp_side_in_round = if mvp_won {
            r.team_side
        } else {
            r.team_side.opposite()
        };
        let side_color = match mvp_side_in_round {
            Cs2Side::Ct => CT_BLUE,
            Cs2Side::T => T_GOLD,
        };
        let label_text = if cell_w >= 18 {
            format!("R{}", r.round_number)
        } else {
            r.round_number.to_string()
        };
        let label_font = if cell_w >= 22 {
            "8.5"
        } else if cell_w >= 18 {
            "7.2"
        } else {
            "6.8"
        };

        if mvp_won {
            nodes.push(format!(
                r##"<rect x="{cursor_x}" y="{top_y}" width="{cell_w}" height="{top_h}" rx="2" fill="{CRIMSON}"/>"##
            ));
            nodes.push(render_cs2_method_icon_svg(
                r.method,
                cursor_x as f64 + cell_w as f64 / 2.0,
                top_y as f64 + top_h as f64 / 2.0,
                icon_scale,
                WHITE,
                CRIMSON,
            ));
            let text_fill = match mvp_side_in_round {
                Cs2Side::Ct => WHITE,
                Cs2Side::T => "#1f1402",
            };
            nodes.push(format!(
                r##"<rect x="{cursor_x}" y="{mid_y}" width="{cell_w}" height="{mid_h}" rx="2" fill="{side_color}"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="{label_font}" font-weight="700" fill="{text_fill}">{label_text}</text>
<rect x="{cursor_x}" y="{bot_y}" width="{cell_w}" height="{bot_h}" rx="2" fill="#0d0708" stroke="#241013" stroke-width="1"/>"##,
                format_num(cursor_x as f64 + cell_w as f64 / 2.0),
                format_num(mid_y as f64 + mid_h as f64 / 2.0 + 3.0)
            ));
        } else {
            nodes.push(format!(
                r##"<rect x="{cursor_x}" y="{top_y}" width="{cell_w}" height="{top_h}" rx="2" fill="#13090b" stroke="#2d1316" stroke-width="1"/>
<rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="#0a0607" stroke="{side_color}" stroke-width="1.5"/>
<text x="{}" y="{}" text-anchor="middle" font-family="{FONT}" font-size="{label_font}" font-weight="700" fill="#e2d1d3">{label_text}</text>
<rect x="{cursor_x}" y="{bot_y}" width="{cell_w}" height="{bot_h}" rx="2" fill="#14080a" stroke="#591a20" stroke-width="1"/>"##,
                format_num(cursor_x as f64 + 0.75),
                format_num(mid_y as f64 + 0.75),
                format_num(cell_w as f64 - 1.5),
                format_num(mid_h as f64 - 1.5),
                format_num(cursor_x as f64 + cell_w as f64 / 2.0),
                format_num(mid_y as f64 + mid_h as f64 / 2.0 + 3.0)
            ));
            nodes.push(render_cs2_method_icon_svg(
                r.method,
                cursor_x as f64 + cell_w as f64 / 2.0,
                bot_y as f64 + bot_h as f64 / 2.0,
                icon_scale,
                "#e04f55",
                "#14080a",
            ));
        }

        cursor_x += cell_w + gap;
    }

    let leg_y = 588;
    nodes.push(format!(
        r##"<rect x="572" y="{leg_y}" width="16" height="16" rx="2" fill="{CRIMSON}"/>"##
    ));
    nodes.push(render_cs2_method_icon_svg(
        Cs2RoundMethod::Elim,
        580.0,
        (leg_y + 8) as f64,
        0.78,
        WHITE,
        CRIMSON,
    ));
    nodes.push(format!(
        r##"<text x="595" y="{}" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="0.6">WIN METHOD</text>
<rect x="698" y="{leg_y}" width="9" height="16" fill="{CT_BLUE}"/>
<rect x="707" y="{leg_y}" width="9" height="16" fill="{T_GOLD}"/>
<text x="723" y="{}" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="0.6">ROUND WON (CT / T)</text>
<rect x="880" y="{}" width="8" height="14" fill="#0a0607" stroke="{CT_BLUE}" stroke-width="1.5"/>
<rect x="891" y="{}" width="8" height="14" fill="#0a0607" stroke="{T_GOLD}" stroke-width="1.5"/>
<text x="907" y="{}" font-family="{FONT}" font-size="9.5" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="0.6">ROUND LOST</text>"##,
        leg_y + 12,
        leg_y + 12,
        leg_y + 1,
        leg_y + 1,
        leg_y + 12
    ));

    nodes.join("\n")
}

/// Page 2 — PGL Broadcast Post-Series MVP / Standout Player Card (1200x675).
/// Strict rule: ONLY generated after the entire BO1/BO3/BO5 series completes.
pub fn build_cs2_series_mvp_card_svg(
    series: &Cs2SeriesSummary,
    assets: &Cs2ChartAssetBundle,
) -> Option<String> {
    if !series.completed {
        return None;
    }
    let mvp = series.mvp.as_ref()?;

    let team_logo = lookup_team_logo(assets, &mvp.team_id, &mvp.team_code);
    let mvp_side = mvp.team_side.unwrap_or(if mvp.team_id == series.team_a.id {
        TeamSide::A
    } else {
        TeamSide::B
    });

    let (standout_map, mvp_map_entry) = select_standout_map_for_mvp(series);
    let best_map_number = mvp_map_entry.map(|e| e.map_number);

    let rating_text = mvp
        .avg_rating
        .map(|r| format!("{r:.2}"))
        .unwrap_or_else(|| "—".to_owned());
    let (kpi3_label, kpi3_value) = match mvp.avg_kast_pct {
        Some(k) => ("KAST %", format!("{k:.1}%")),
        None => ("KILLS", mvp.total_kills.to_string()),
    };
    let diff_str = if mvp.kd_diff >= 0 {
        format!("+{}", mvp.kd_diff)
    } else {
        mvp.kd_diff.to_string()
    };
    let best_map_label = match mvp_map_entry {
        Some(e) => {
            let r = e
                .rating
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "—".to_owned());
            format!("{} ({r})", e.map_name.to_uppercase())
        }
        None => "—".to_owned(),
    };

    let ign_upper = truncate_text(&mvp.ign.to_uppercase(), 14);
    let ign_len = ign_upper.chars().count();
    let ign_size = if ign_len > 11 {
        24
    } else if ign_len > 8 {
        30
    } else {
        36
    };
    let team_name_upper = truncate_text(&mvp.team_name.to_uppercase(), 22);
    let tourney_upper = truncate_text(&series.tournament_name.to_uppercase(), 42);
    let score_pill = format!(
        "{} {} - {} {}  •  BO{}",
        series.team_a.code.to_uppercase(),
        series.team_a.map_wins,
        series.team_b.map_wins,
        series.team_b.code.to_uppercase(),
        series.best_of
    );

    let kpi_cards = [
        ("RATING 3.0", rating_text, 492),
        ("ADR", format!("{:.1}", mvp.avg_adr), 715),
        (kpi3_label, kpi3_value, 938),
    ];

    let mut nodes = vec![
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}">
<defs>
  <radialGradient id="cs2-mvp-backlight" cx="50%" cy="38%" r="58%">
    <stop offset="0%" stop-color="{CRIMSON}" stop-opacity="0.34"/>
    <stop offset="60%" stop-color="#220508" stop-opacity="0.92"/>
    <stop offset="100%" stop-color="#0b0506" stop-opacity="1"/>
  </radialGradient>
  <linearGradient id="cs2-portrait-scrim" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stop-color="#0b0506" stop-opacity="0"/>
    <stop offset="65%" stop-color="#0b0506" stop-opacity="0.12"/>
    <stop offset="100%" stop-color="#0b0506" stop-opacity="0.82"/>
  </linearGradient>
  <clipPath id="cs2-mvp-portrait-clip"><rect x="52" y="42" width="404" height="284"/></clipPath>
</defs>"##
        ),
        render_pgl_backdrop_svg("CS2", "MVP", "mvp"),
        format!(
            r##"<rect x="52" y="42" width="404" height="284" fill="url(#cs2-mvp-backlight)" stroke="{CRIMSON_BORDER}" stroke-width="1.5"/>"##
        ),
    ];

    if let (Some(logo), None) = (team_logo, assets.mvp_portrait.as_deref()) {
        nodes.push(format!(
            r##"<image href="{logo}" x="164" y="94" width="180" height="180" preserveAspectRatio="xMidYMid meet" opacity="0.12" clip-path="url(#cs2-mvp-portrait-clip)"/>"##
        ));
    }

    if let Some(portrait) = assets.mvp_portrait.as_deref() {
        nodes.push(format!(
            r##"<image href="{portrait}" x="52" y="42" width="404" height="284" preserveAspectRatio="xMidYMin slice" clip-path="url(#cs2-mvp-portrait-clip)"/>
<rect x="52" y="42" width="404" height="284" fill="url(#cs2-portrait-scrim)" clip-path="url(#cs2-mvp-portrait-clip)"/>"##
        ));
    } else if let Some(logo) = team_logo {
        nodes.push(format!(
            r##"<image href="{logo}" x="186" y="106" width="136" height="136" preserveAspectRatio="xMidYMid meet"/>
<rect x="194" y="256" width="120" height="26" rx="3" fill="{CRIMSON}"/>
<text x="254" y="273" text-anchor="middle" font-family="{FONT}" font-size="12" font-weight="700" fill="{WHITE}" letter-spacing="1.4">{} MVP</text>"##,
            escape_xml(&mvp.team_code.to_uppercase())
        ));
    } else {
        let initials: String = mvp.ign.chars().take(2).collect::<String>().to_uppercase();
        nodes.push(format!(
            r##"<text x="254" y="204" text-anchor="middle" font-family="{FONT}" font-size="88" font-weight="700" fill="{WHITE}" fill-opacity="0.9">{}</text>
<rect x="194" y="246" width="120" height="26" rx="3" fill="{CRIMSON}"/>
<text x="254" y="263" text-anchor="middle" font-family="{FONT}" font-size="12" font-weight="700" fill="{WHITE}" letter-spacing="1.4">{} MVP</text>"##,
            escape_xml(&initials),
            escape_xml(&mvp.team_code.to_uppercase())
        ));
    }

    nodes.push(format!(
        r##"<rect x="52" y="42" width="118" height="26" fill="{CRIMSON}"/>
<text x="111" y="59" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{WHITE}" letter-spacing="1.1">SERIES MVP</text>"##
    ));
    nodes.push(render_mvp_map_log_panel_svg(
        series,
        best_map_number,
        assets,
    ));
    nodes.push(render_team_logo_in_crimson_tile(
        52,
        540,
        84,
        &mvp.team_code,
        team_logo,
    ));
    nodes.push(format!(
        r##"<rect x="140" y="540" width="4" height="84" fill="{WHITE}"/>
<rect x="148" y="540" width="6" height="84" fill="{CRIMSON}"/>
<rect x="158" y="540" width="292" height="84" fill="{WHITE}"/>
<rect x="450" y="540" width="6" height="84" fill="{CRIMSON}"/>
<text x="174" y="584" font-family="{FONT}" font-size="{ign_size}" font-weight="700" fill="{TEXT_DARK}" letter-spacing="0.5">{}</text>
<text x="174" y="608" font-family="{FONT}" font-size="14" font-weight="700" fill="{CRIMSON}" letter-spacing="0.8">{}</text>
<text x="820" y="54" text-anchor="middle" font-family="{FONT}" font-size="12" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="1.5">{}</text>"##,
        escape_xml(&ign_upper),
        escape_xml(&team_name_upper),
        escape_xml(&tourney_upper)
    ));
    nodes.push(condensed_text_svg(
        "STANDOUT PLAYER",
        820.0,
        110.0,
        56,
        0.84,
        CRIMSON,
        1.2,
    ));
    nodes.push(format!(
        r##"<rect x="675" y="124" width="290" height="30" rx="3" fill="{WHITE}"/>
<text x="820" y="144" text-anchor="middle" font-family="{FONT}" font-size="13.5" font-weight="700" fill="{TEXT_DARK}" letter-spacing="1">{}</text>"##,
        escape_xml(&score_pill)
    ));

    for (label, value, card_x) in kpi_cards {
        let val_size = if value.chars().count() >= 5 { 50 } else { 58 };
        nodes.push(format!(
            r##"<rect x="{card_x}" y="172" width="210" height="34" fill="{CRIMSON}"/>
<text x="{}" y="195" text-anchor="middle" font-family="{FONT}" font-size="14.5" font-weight="700" fill="{WHITE}" letter-spacing="1">{}</text>
<rect x="{card_x}" y="206" width="210" height="136" fill="{OBSIDIAN}" stroke="{CRIMSON_BORDER}" stroke-width="1.5"/>"##,
            card_x + 105,
            escape_xml(label)
        ));
        nodes.push(condensed_text_svg(
            &value,
            (card_x + 105) as f64,
            294.0,
            val_size,
            0.84,
            WHITE,
            0.5,
        ));
    }

    let diff_color = if mvp.kd_diff >= 0 {
        "#4ade80"
    } else {
        "#f87171"
    };
    nodes.push(format!(
        r##"<rect x="492" y="354" width="656" height="36" rx="3" fill="#120709" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="562" y="376" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{WHITE}" letter-spacing="0.6">{}</text>
<line x1="636" y1="362" x2="636" y2="382" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="700" y="376" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{diff_color}" letter-spacing="0.6">{}</text>
<line x1="764" y1="362" x2="764" y2="382" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="822" y="376" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{TEXT_SOFT}" letter-spacing="0.6">{}</text>
<line x1="880" y1="362" x2="880" y2="382" stroke="{CRIMSON_LINE}" stroke-width="1"/>
<text x="1014" y="376" text-anchor="middle" font-family="{FONT}" font-size="11" font-weight="700" fill="{WHITE}" letter-spacing="0.6">{}</text>"##,
        escape_xml(&format!("K-D: {}-{}", mvp.total_kills, mvp.total_deaths)),
        escape_xml(&format!("DIFF: {diff_str}")),
        escape_xml(&format!("MAPS: {}", mvp.maps_played)),
        escape_xml(&format!("BEST: {}", truncate_text(&best_map_label, 18)))
    ));

    nodes.push(render_standout_round_timeline_svg(
        standout_map,
        mvp_map_entry,
        mvp_side,
    ));
    nodes.push("</svg>".to_owned());
    Some(nodes.join("\n"))
}

pub fn render_cs2_series_mvp_card_png(
    series: &Cs2SeriesSummary,
    assets: &Cs2ChartAssetBundle,
) -> Option<Result<Vec<u8>, RenderError>> {
    build_cs2_series_mvp_card_svg(series, assets).map(|svg| svg_to_png_direct(&svg))
}
