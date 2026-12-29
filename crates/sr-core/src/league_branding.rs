//! League branding metadata matching `src/core/leagueBranding.ts`.

use std::sync::LazyLock;

use regex::Regex;

use crate::domain::LeagueCode;
use crate::embed::NEUTRAL_EMBED_COLOR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeagueBranding {
    pub league_code: Option<LeagueCode>,
    pub emoji: &'static str,
    pub sport_label: &'static str,
    pub league_label: &'static str,
    pub color: u32,
    pub author_text: &'static str,
    pub news_author_text: &'static str,
}

pub const NBA_BRANDING: LeagueBranding = LeagueBranding {
    league_code: Some(LeagueCode::Nba),
    emoji: "🏀",
    sport_label: "Basketball",
    league_label: "NBA",
    color: 0xe85d04,
    author_text: "🏀 NBA • Basketball",
    news_author_text: "🏀 NBA NEWS • Basketball",
};

pub const EPL_BRANDING: LeagueBranding = LeagueBranding {
    league_code: Some(LeagueCode::Epl),
    emoji: "⚽",
    sport_label: "Football",
    league_label: "English Premier League",
    color: 0x7c3aed,
    author_text: "⚽ English Premier League • Football",
    news_author_text: "⚽ EPL NEWS • Football",
};

pub const LOL_BRANDING: LeagueBranding = LeagueBranding {
    league_code: Some(LeagueCode::Lol),
    emoji: "🎮",
    sport_label: "Esports",
    league_label: "LoL Esports",
    color: 0x0ea5e9,
    author_text: "🎮 LoL Esports • Esports",
    news_author_text: "🎮 LOL ESPORTS NEWS • Esports",
};

pub const VALORANT_BRANDING: LeagueBranding = LeagueBranding {
    league_code: Some(LeagueCode::Valorant),
    emoji: "🎯",
    sport_label: "Esports",
    league_label: "Valorant Esports",
    color: 0xff4655,
    author_text: "🎯 Valorant Esports • Esports",
    news_author_text: "🎯 VALORANT ESPORTS NEWS • Esports",
};

pub const CS2_BRANDING: LeagueBranding = LeagueBranding {
    league_code: Some(LeagueCode::Cs2),
    emoji: "💥",
    sport_label: "Esports",
    league_label: "CS2 Esports",
    color: 0xde9b35,
    author_text: "💥 CS2 Esports • Esports",
    news_author_text: "💥 CS2 ESPORTS NEWS • Esports",
};

pub const FALLBACK_BRANDING: LeagueBranding = LeagueBranding {
    league_code: None,
    emoji: "🏅",
    sport_label: "Sports",
    league_label: "Sports",
    color: NEUTRAL_EMBED_COLOR,
    author_text: "🏅 Sport Reporter",
    news_author_text: "📰 SPORTS NEWS",
};

static EPL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bepl\b").expect("valid regex"));
static CS2_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:cs2|csgo|counter-strike|pgl major|pgl|iem|intel extreme masters|esl pro league|blast|starladder|fissure|thunderpick|yalla compass)\b")
        .expect("valid regex")
});
static VALORANT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:vct|valorant|masters|champions|lock//in|sen city)\b").expect("valid regex")
});
static LOL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:lck|worlds|msi|first stand|ewc|esports world cup|kespa|lol)\b")
        .expect("valid regex")
});

pub const fn league_branding(code: LeagueCode) -> &'static LeagueBranding {
    match code {
        LeagueCode::Nba => &NBA_BRANDING,
        LeagueCode::Epl => &EPL_BRANDING,
        LeagueCode::Lol => &LOL_BRANDING,
        LeagueCode::Valorant => &VALORANT_BRANDING,
        LeagueCode::Cs2 => &CS2_BRANDING,
    }
}

pub fn infer_league_code(
    league_code: Option<LeagueCode>,
    tournament_name: &str,
) -> Option<LeagueCode> {
    if league_code.is_some() {
        return league_code;
    }
    let lower = tournament_name.to_lowercase();
    if lower.contains("nba") {
        return Some(LeagueCode::Nba);
    }
    if lower.contains("premier league")
        || lower.contains("champions league")
        || lower.contains("fa cup")
        || lower.contains("carabao cup")
        || lower.contains("efl cup")
        || EPL_RE.is_match(&lower)
    {
        return Some(LeagueCode::Epl);
    }
    if CS2_RE.is_match(&lower) {
        return Some(LeagueCode::Cs2);
    }
    if VALORANT_RE.is_match(&lower) {
        return Some(LeagueCode::Valorant);
    }
    if LOL_RE.is_match(&lower) {
        return Some(LeagueCode::Lol);
    }
    None
}

pub fn get_league_branding(
    league_code: Option<LeagueCode>,
    tournament_name: &str,
) -> &'static LeagueBranding {
    match infer_league_code(league_code, tournament_name) {
        Some(code) => league_branding(code),
        None => &FALLBACK_BRANDING,
    }
}
