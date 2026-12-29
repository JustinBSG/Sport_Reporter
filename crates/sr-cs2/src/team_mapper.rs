//! CS2 team catalog, alias resolution, circuit classification, and dedup keys
//! matching `src/providers/cs2/teamMapper.ts`.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use sr_core::xml::parse_date_ms;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cs2Region {
    Europe,
    Americas,
    Asia,
}

pub const CS2_MAJOR_CIRCUITS: [&str; 8] = [
    "major",
    "iem",
    "esl_pro_league",
    "blast",
    "pgl",
    "ewc",
    "starladder",
    "fissure",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cs2Circuit {
    Major,
    Iem,
    EslProLeague,
    Blast,
    Pgl,
    Ewc,
    Starladder,
    Fissure,
    Other,
}

impl Cs2Circuit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Major => "major",
            Self::Iem => "iem",
            Self::EslProLeague => "esl_pro_league",
            Self::Blast => "blast",
            Self::Pgl => "pgl",
            Self::Ewc => "ewc",
            Self::Starladder => "starladder",
            Self::Fissure => "fissure",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownCs2Team {
    pub canonical_id: &'static str,
    pub code: &'static str,
    pub display_name: &'static str,
    pub region: Cs2Region,
    pub aliases: &'static [&'static str],
}

pub const KNOWN_CS2_TEAMS: &[KnownCs2Team] = &[
    // Europe (24 teams)
    KnownCs2Team {
        canonical_id: "mouz",
        code: "MOUZ",
        display_name: "MOUZ",
        region: Cs2Region::Europe,
        aliases: &["mouz", "mousesports"],
    },
    KnownCs2Team {
        canonical_id: "vitality",
        code: "VIT",
        display_name: "Vitality",
        region: Cs2Region::Europe,
        aliases: &["vit", "vitality", "team vitality"],
    },
    KnownCs2Team {
        canonical_id: "spirit",
        code: "TS",
        display_name: "Spirit",
        region: Cs2Region::Europe,
        aliases: &["ts", "spirit", "team spirit"],
    },
    KnownCs2Team {
        canonical_id: "navi",
        code: "NAVI",
        display_name: "Natus Vincere",
        region: Cs2Region::Europe,
        aliases: &["navi", "na'vi", "natus vincere"],
    },
    KnownCs2Team {
        canonical_id: "falcons",
        code: "FLC",
        display_name: "Falcons",
        region: Cs2Region::Europe,
        aliases: &["flc", "falcons", "team falcons"],
    },
    KnownCs2Team {
        canonical_id: "aurora",
        code: "AUR",
        display_name: "Aurora",
        region: Cs2Region::Europe,
        aliases: &["aur", "aurora", "aurora gaming"],
    },
    KnownCs2Team {
        canonical_id: "betboom",
        code: "BB",
        display_name: "BETBOOM",
        region: Cs2Region::Europe,
        aliases: &["bb", "betboom", "betboom team"],
    },
    KnownCs2Team {
        canonical_id: "fut",
        code: "FUT",
        display_name: "FUT",
        region: Cs2Region::Europe,
        aliases: &["fut", "fut esports"],
    },
    KnownCs2Team {
        canonical_id: "g2",
        code: "G2",
        display_name: "G2",
        region: Cs2Region::Europe,
        aliases: &["g2", "g2 esports", "samurai"],
    },
    KnownCs2Team {
        canonical_id: "nemiga",
        code: "NEM",
        display_name: "Nemiga",
        region: Cs2Region::Europe,
        aliases: &["nem", "nemiga", "nemiga gaming"],
    },
    KnownCs2Team {
        canonical_id: "1win",
        code: "1WIN",
        display_name: "1win",
        region: Cs2Region::Europe,
        aliases: &["1win", "1w"],
    },
    KnownCs2Team {
        canonical_id: "nip",
        code: "NIP",
        display_name: "Ninjas in Pyjamas",
        region: Cs2Region::Europe,
        aliases: &["nip", "ninjas in pyjamas"],
    },
    KnownCs2Team {
        canonical_id: "parivision",
        code: "PV",
        display_name: "PARIVISION",
        region: Cs2Region::Europe,
        aliases: &["pv", "parivision"],
    },
    KnownCs2Team {
        canonical_id: "astralis",
        code: "AST",
        display_name: "Astralis",
        region: Cs2Region::Europe,
        aliases: &["ast", "astralis"],
    },
    KnownCs2Team {
        canonical_id: "100t",
        code: "100T",
        display_name: "100 Thieves",
        region: Cs2Region::Europe,
        aliases: &["100t", "100 thieves", "thieves"],
    },
    KnownCs2Team {
        canonical_id: "big",
        code: "BIG",
        display_name: "BIG",
        region: Cs2Region::Europe,
        aliases: &["big", "big clan"],
    },
    KnownCs2Team {
        canonical_id: "fnatic",
        code: "FNC",
        display_name: "fnatic",
        region: Cs2Region::Europe,
        aliases: &["fnc", "fnatic"],
    },
    KnownCs2Team {
        canonical_id: "b8",
        code: "B8",
        display_name: "B8",
        region: Cs2Region::Europe,
        aliases: &["b8", "b8 esports"],
    },
    KnownCs2Team {
        canonical_id: "heroic",
        code: "HERO",
        display_name: "HEROIC",
        region: Cs2Region::Europe,
        aliases: &["hero", "heroic"],
    },
    KnownCs2Team {
        canonical_id: "ef",
        code: "EF",
        display_name: "Eternal Fire",
        region: Cs2Region::Europe,
        aliases: &["ef", "eternal fire"],
    },
    KnownCs2Team {
        canonical_id: "faze",
        code: "FAZE",
        display_name: "FaZe",
        region: Cs2Region::Europe,
        aliases: &["faze", "faze clan"],
    },
    KnownCs2Team {
        canonical_id: "vp",
        code: "VP",
        display_name: "Virtus.pro",
        region: Cs2Region::Europe,
        aliases: &["vp", "virtus.pro", "virtus pro"],
    },
    KnownCs2Team {
        canonical_id: "gamerlegion",
        code: "GL",
        display_name: "GamerLegion",
        region: Cs2Region::Europe,
        aliases: &["gl", "gamerlegion", "gamer legion"],
    },
    KnownCs2Team {
        canonical_id: "saw",
        code: "SAW",
        display_name: "SAW",
        region: Cs2Region::Europe,
        aliases: &["saw"],
    },
    // Americas (10 teams)
    KnownCs2Team {
        canonical_id: "furia",
        code: "FUR",
        display_name: "FURIA",
        region: Cs2Region::Americas,
        aliases: &["fur", "furia", "furia esports"],
    },
    KnownCs2Team {
        canonical_id: "legacy",
        code: "LGC",
        display_name: "Legacy",
        region: Cs2Region::Americas,
        aliases: &["lgc", "legacy"],
    },
    KnownCs2Team {
        canonical_id: "liquid",
        code: "TL",
        display_name: "Liquid",
        region: Cs2Region::Americas,
        aliases: &["tl", "liquid", "team liquid"],
    },
    KnownCs2Team {
        canonical_id: "mibr",
        code: "MIBR",
        display_name: "MIBR",
        region: Cs2Region::Americas,
        aliases: &["mibr"],
    },
    KnownCs2Team {
        canonical_id: "m80",
        code: "M80",
        display_name: "M80",
        region: Cs2Region::Americas,
        aliases: &["m80"],
    },
    KnownCs2Team {
        canonical_id: "imperial",
        code: "IMP",
        display_name: "Imperial",
        region: Cs2Region::Americas,
        aliases: &["imp", "imperial", "imperial esports"],
    },
    KnownCs2Team {
        canonical_id: "wildcard",
        code: "WC",
        display_name: "Wildcard",
        region: Cs2Region::Americas,
        aliases: &["wc", "wildcard", "wildcard gaming"],
    },
    KnownCs2Team {
        canonical_id: "9z",
        code: "9Z",
        display_name: "9z",
        region: Cs2Region::Americas,
        aliases: &["9z", "9z team"],
    },
    KnownCs2Team {
        canonical_id: "complexity",
        code: "COL",
        display_name: "Complexity",
        region: Cs2Region::Americas,
        aliases: &["col", "complexity", "complexity gaming"],
    },
    KnownCs2Team {
        canonical_id: "pain",
        code: "PAIN",
        display_name: "paiN",
        region: Cs2Region::Americas,
        aliases: &["pain", "pain gaming"],
    },
    // Asia / Oceania (6 teams)
    KnownCs2Team {
        canonical_id: "mongolz",
        code: "MGLZ",
        display_name: "The MongolZ",
        region: Cs2Region::Asia,
        aliases: &["mglz", "the mongolz", "mongolz"],
    },
    KnownCs2Team {
        canonical_id: "flyquest",
        code: "FQ",
        display_name: "FlyQuest",
        region: Cs2Region::Asia,
        aliases: &["fq", "flyquest", "fly quest"],
    },
    KnownCs2Team {
        canonical_id: "lynnvision",
        code: "LVG",
        display_name: "Lynn Vision",
        region: Cs2Region::Asia,
        aliases: &["lvg", "lynn vision", "lynn vision gaming"],
    },
    KnownCs2Team {
        canonical_id: "bcgame",
        code: "BCG",
        display_name: "BC.Game",
        region: Cs2Region::Asia,
        aliases: &["bcg", "bc.game", "bc game", "bc.game esports"],
    },
    KnownCs2Team {
        canonical_id: "tyloo",
        code: "TYL",
        display_name: "TYLOO",
        region: Cs2Region::Asia,
        aliases: &["tyl", "tyloo", "tyloo gaming"],
    },
    KnownCs2Team {
        canonical_id: "chinggis",
        code: "CW",
        display_name: "Chinggis Warriors",
        region: Cs2Region::Asia,
        aliases: &["cw", "chinggis", "chinggis warriors"],
    },
];

const SIX_HOURS_MS: i64 = 6 * 60 * 60 * 1000;

static BY_CANONICAL_ID: LazyLock<HashMap<&'static str, &'static KnownCs2Team>> =
    LazyLock::new(|| {
        let mut map = HashMap::with_capacity(KNOWN_CS2_TEAMS.len());
        for team in KNOWN_CS2_TEAMS {
            map.insert(team.canonical_id, team);
        }
        map
    });

static BY_NORMALIZED_ALIAS: LazyLock<HashMap<String, &'static KnownCs2Team>> =
    LazyLock::new(|| {
        let mut map = HashMap::new();
        for team in KNOWN_CS2_TEAMS {
            let candidates = [team.canonical_id, team.code, team.display_name]
                .into_iter()
                .chain(team.aliases.iter().copied());
            for key in candidates {
                let norm = normalize_alnum_key(key);
                if !norm.is_empty() {
                    map.entry(norm).or_insert(team);
                }
            }
        }
        map
    });

/// Zero-dependency equivalent of JS `value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^a-z0-9]/g, '')`.
pub(crate) fn normalize_alnum_key(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ('\u{0300}'..='\u{036f}').contains(&ch) {
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            continue;
        }
        if let Some(folded) = fold_latin_diacritic(ch) {
            out.push(folded);
        }
    }
    out
}

fn fold_latin_diacritic(ch: char) -> Option<char> {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å'
        | 'Ā' | 'Ă' | 'Ą' => Some('a'),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' | 'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => Some('c'),
        'ď' | 'Ď' => Some('d'),
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ'
        | 'Ė' | 'Ę' | 'Ě' => Some('e'),
        'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => Some('g'),
        'ĥ' | 'Ĥ' => Some('h'),
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ'
        | 'Į' => Some('i'),
        'ĵ' | 'Ĵ' => Some('j'),
        'ķ' | 'Ķ' => Some('k'),
        'ĺ' | 'ļ' | 'ľ' | 'Ĺ' | 'Ļ' | 'Ľ' => Some('l'),
        'ñ' | 'ń' | 'ņ' | 'ň' | 'Ñ' | 'Ń' | 'Ņ' | 'Ň' => Some('n'),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ō' | 'Ŏ'
        | 'Ő' => Some('o'),
        'ŕ' | 'ŗ' | 'ř' | 'Ŕ' | 'Ŗ' | 'Ř' => Some('r'),
        'ś' | 'ŝ' | 'ş' | 'š' | 'Ś' | 'Ŝ' | 'Ş' | 'Š' => Some('s'),
        'ţ' | 'ť' | 'Ţ' | 'Ť' => Some('t'),
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ'
        | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => Some('u'),
        'ŵ' | 'Ŵ' => Some('w'),
        'ý' | 'ÿ' | 'ŷ' | 'Ý' | 'Ÿ' | 'Ŷ' => Some('y'),
        'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => Some('z'),
        _ => None,
    }
}

pub fn classify_cs2_circuit(tournament_name: &str) -> Cs2Circuit {
    use regex::Regex;
    static MAJOR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bmajor\b").expect("regex"));
    static IEM_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(iem|intel extreme masters)\b").expect("regex"));
    static EPL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(esl pro league|\bepl\b)\b").expect("regex"));
    static BLAST_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bblast\b").expect("regex"));
    static PGL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bpgl\b").expect("regex"));
    static EWC_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(ewc|esports world cup)\b").expect("regex"));
    static STARLADDER_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(starladder|starseries)\b").expect("regex"));
    static FISSURE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bfissure\b").expect("regex"));

    let lower = tournament_name.to_lowercase();
    if MAJOR_RE.is_match(&lower) {
        return Cs2Circuit::Major;
    }
    if IEM_RE.is_match(&lower) {
        return Cs2Circuit::Iem;
    }
    if EPL_RE.is_match(&lower) {
        return Cs2Circuit::EslProLeague;
    }
    if BLAST_RE.is_match(&lower) {
        return Cs2Circuit::Blast;
    }
    if PGL_RE.is_match(&lower) {
        return Cs2Circuit::Pgl;
    }
    if EWC_RE.is_match(&lower) {
        return Cs2Circuit::Ewc;
    }
    if STARLADDER_RE.is_match(&lower) {
        return Cs2Circuit::Starladder;
    }
    if FISSURE_RE.is_match(&lower) {
        return Cs2Circuit::Fissure;
    }
    Cs2Circuit::Other
}

pub fn resolve_cs2_team(input: &str) -> Option<&'static KnownCs2Team> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if let Some(found) = BY_CANONICAL_ID.get(lower.as_str()) {
        return Some(*found);
    }
    BY_NORMALIZED_ALIAS
        .get(&normalize_alnum_key(trimmed))
        .copied()
}

pub fn canonicalize_cs2_team_id(input: &str) -> String {
    if let Some(known) = resolve_cs2_team(input) {
        return known.canonical_id.to_owned();
    }
    let norm = normalize_alnum_key(input);
    if norm.is_empty() {
        input.trim().to_lowercase()
    } else {
        norm
    }
}

pub fn get_cs2_team_code(input: &str) -> String {
    if let Some(known) = resolve_cs2_team(input) {
        return known.code.to_owned();
    }
    let cleaned: String = input
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .take(4)
        .collect();
    if cleaned.is_empty() {
        "TBD".to_owned()
    } else {
        cleaned
    }
}

pub fn build_cs2_dedup_key(team_a: &str, team_b: &str, scheduled_start_utc: &str) -> String {
    let a = canonicalize_cs2_team_id(team_a);
    let b = canonicalize_cs2_team_id(team_b);
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    let bucket = match parse_date_ms(scheduled_start_utc) {
        Some(ms) => ms.div_euclid(SIX_HOURS_MS).to_string(),
        None => "unknown".to_owned(),
    };
    format!("cs2:{first}_vs_{second}:{bucket}")
}
