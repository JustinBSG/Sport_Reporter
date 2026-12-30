//! Canonical Valorant team alias map and symmetric dedup keys matching
//! `src/providers/valorant/teamMapper.ts`.

use std::collections::HashMap;
use std::sync::LazyLock;

use sr_core::xml::parse_date_ms;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValorantRegion {
    Americas,
    Emea,
    Pacific,
    Cn,
}

impl ValorantRegion {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Americas => "americas",
            Self::Emea => "emea",
            Self::Pacific => "pacific",
            Self::Cn => "cn",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValorantTeamAlias {
    pub canonical_id: &'static str,
    pub display_name: &'static str,
    pub code: &'static str,
    pub region: ValorantRegion,
    pub riot_team_id: &'static str,
    pub vlr_team_id: Option<u32>,
    pub aliases: &'static [&'static str],
}

pub const KNOWN_VALORANT_TEAMS: &[ValorantTeamAlias] = &[
    // VCT Americas (12)
    ValorantTeamAlias {
        canonical_id: "100t",
        display_name: "100 Thieves",
        code: "100T",
        region: ValorantRegion::Americas,
        riot_team_id: "105748037960121143",
        vlr_team_id: Some(120),
        aliases: &["100t", "100", "100 thieves", "thieves"],
    },
    ValorantTeamAlias {
        canonical_id: "sen",
        display_name: "Sentinels",
        code: "SEN",
        region: ValorantRegion::Americas,
        riot_team_id: "105665869861005803",
        vlr_team_id: Some(2),
        aliases: &["sen", "sentinels"],
    },
    ValorantTeamAlias {
        canonical_id: "nrg",
        display_name: "NRG",
        code: "NRG",
        region: ValorantRegion::Americas,
        riot_team_id: "105665339248060878",
        vlr_team_id: Some(1034),
        aliases: &["nrg", "nrg esports"],
    },
    ValorantTeamAlias {
        canonical_id: "g2",
        display_name: "G2 Esports",
        code: "G2",
        region: ValorantRegion::Americas,
        riot_team_id: "105680891295502820",
        vlr_team_id: Some(11058),
        aliases: &["g2", "g2 esports", "samurai"],
    },
    ValorantTeamAlias {
        canonical_id: "c9",
        display_name: "Cloud9",
        code: "C9",
        region: ValorantRegion::Americas,
        riot_team_id: "106013968992887532",
        vlr_team_id: Some(188),
        aliases: &["c9", "cloud9", "cloud 9"],
    },
    ValorantTeamAlias {
        canonical_id: "eg",
        display_name: "Evil Geniuses",
        code: "EG",
        region: ValorantRegion::Americas,
        riot_team_id: "107772960652844036",
        vlr_team_id: Some(5248),
        aliases: &["eg", "evil geniuses"],
    },
    ValorantTeamAlias {
        canonical_id: "loud",
        display_name: "LOUD",
        code: "LOUD",
        region: ValorantRegion::Americas,
        riot_team_id: "107745125595754895",
        vlr_team_id: Some(6961),
        aliases: &["loud"],
    },
    ValorantTeamAlias {
        canonical_id: "lev",
        display_name: "Leviatán Esports",
        code: "LEV",
        region: ValorantRegion::Americas,
        riot_team_id: "105788004225594471",
        vlr_team_id: Some(2359),
        aliases: &[
            "lev",
            "leviatan",
            "leviatán",
            "leviatan esports",
            "leviatán esports",
        ],
    },
    ValorantTeamAlias {
        canonical_id: "mibr",
        display_name: "MIBR",
        code: "MIBR",
        region: ValorantRegion::Americas,
        riot_team_id: "108058641500699213",
        vlr_team_id: Some(7386),
        aliases: &["mibr"],
    },
    ValorantTeamAlias {
        canonical_id: "kru",
        display_name: "KRÜ Visa",
        code: "KRU",
        region: ValorantRegion::Americas,
        riot_team_id: "105623681847525855",
        vlr_team_id: Some(2355),
        aliases: &["kru", "krü", "kru esports", "krü visa"],
    },
    ValorantTeamAlias {
        canonical_id: "fur",
        display_name: "FURIA",
        code: "FUR",
        region: ValorantRegion::Americas,
        riot_team_id: "105630080842965451",
        vlr_team_id: Some(2406),
        aliases: &["fur", "furia"],
    },
    ValorantTeamAlias {
        canonical_id: "2g",
        display_name: "2GAME Esports",
        code: "2G",
        region: ValorantRegion::Americas,
        riot_team_id: "113906317657184742",
        vlr_team_id: None,
        aliases: &["2g", "2game", "2game esports"],
    },
    // VCT EMEA (12)
    ValorantTeamAlias {
        canonical_id: "fnc",
        display_name: "FNATIC",
        code: "FNC",
        region: ValorantRegion::Emea,
        riot_team_id: "105680972836508184",
        vlr_team_id: Some(2593),
        aliases: &["fnc", "fnatic"],
    },
    ValorantTeamAlias {
        canonical_id: "th",
        display_name: "Team Heretics",
        code: "TH",
        region: ValorantRegion::Emea,
        riot_team_id: "105751765959424656",
        vlr_team_id: Some(1001),
        aliases: &["th", "heretics", "team heretics"],
    },
    ValorantTeamAlias {
        canonical_id: "tl",
        display_name: "Team Liquid",
        code: "TL",
        region: ValorantRegion::Emea,
        riot_team_id: "105680883461219195",
        vlr_team_id: Some(474),
        aliases: &["tl", "liquid", "team liquid"],
    },
    ValorantTeamAlias {
        canonical_id: "kc",
        display_name: "Karmine Corp",
        code: "KC",
        region: ValorantRegion::Emea,
        riot_team_id: "108241004210065453",
        vlr_team_id: Some(8877),
        aliases: &["kc", "karmine", "karmine corp"],
    },
    ValorantTeamAlias {
        canonical_id: "vit",
        display_name: "Team Vitality",
        code: "VIT",
        region: ValorantRegion::Emea,
        riot_team_id: "106013381894847385",
        vlr_team_id: Some(2059),
        aliases: &["vit", "vitality", "team vitality"],
    },
    ValorantTeamAlias {
        canonical_id: "navi",
        display_name: "NAVI",
        code: "NAVI",
        region: ValorantRegion::Emea,
        riot_team_id: "106652371451437497",
        vlr_team_id: Some(4915),
        aliases: &["navi", "natus vincere"],
    },
    ValorantTeamAlias {
        canonical_id: "fut",
        display_name: "FUT Esports",
        code: "FUT",
        region: ValorantRegion::Emea,
        riot_team_id: "105720659034682989",
        vlr_team_id: Some(1184),
        aliases: &["fut", "fut esports"],
    },
    ValorantTeamAlias {
        canonical_id: "bbl",
        display_name: "BBL Esports",
        code: "BBL",
        region: ValorantRegion::Emea,
        riot_team_id: "107735185441106189",
        vlr_team_id: Some(397),
        aliases: &["bbl", "bbl esports"],
    },
    ValorantTeamAlias {
        canonical_id: "gx",
        display_name: "GIANTX",
        code: "GX",
        region: ValorantRegion::Emea,
        riot_team_id: "105830904252954968",
        vlr_team_id: Some(14419),
        aliases: &["gx", "giantx"],
    },
    ValorantTeamAlias {
        canonical_id: "m8",
        display_name: "Gentle Mates",
        code: "M8",
        region: ValorantRegion::Emea,
        riot_team_id: "109636584963315880",
        vlr_team_id: Some(12694),
        aliases: &["m8", "gm8", "gentle mates"],
    },
    ValorantTeamAlias {
        canonical_id: "ff",
        display_name: "Fire Flux Esports",
        code: "FF",
        region: ValorantRegion::Emea,
        riot_team_id: "107763696840206065",
        vlr_team_id: None,
        aliases: &["ff", "fire flux", "fire flux esports"],
    },
    ValorantTeamAlias {
        canonical_id: "ef",
        display_name: "Eternal Fire",
        code: "EF",
        region: ValorantRegion::Emea,
        riot_team_id: "116283701037494813",
        vlr_team_id: None,
        aliases: &["ef", "eternal fire"],
    },
    // VCT Pacific (12)
    ValorantTeamAlias {
        canonical_id: "prx",
        display_name: "Paper Rex",
        code: "PRX",
        region: ValorantRegion::Pacific,
        riot_team_id: "105795137629057449",
        vlr_team_id: Some(624),
        aliases: &["prx", "paper rex"],
    },
    ValorantTeamAlias {
        canonical_id: "t1",
        display_name: "T1",
        code: "T1",
        region: ValorantRegion::Pacific,
        riot_team_id: "105827039633208481",
        vlr_team_id: Some(14),
        aliases: &["t1"],
    },
    ValorantTeamAlias {
        canonical_id: "geng",
        display_name: "Gen.G",
        code: "GEN",
        region: ValorantRegion::Pacific,
        riot_team_id: "105665378258561492",
        vlr_team_id: Some(17),
        aliases: &["gen", "geng", "gen.g", "gen.g esports"],
    },
    ValorantTeamAlias {
        canonical_id: "drx",
        display_name: "KIWOOM DRX",
        code: "KRX",
        region: ValorantRegion::Pacific,
        riot_team_id: "107795656627193642",
        vlr_team_id: Some(8185),
        aliases: &["drx", "krx", "kiwoom drx"],
    },
    ValorantTeamAlias {
        canonical_id: "zeta",
        display_name: "ZETA DIVISION",
        code: "ZETA",
        region: ValorantRegion::Pacific,
        riot_team_id: "105787560411852534",
        vlr_team_id: Some(5448),
        aliases: &["zeta", "zeta division"],
    },
    ValorantTeamAlias {
        canonical_id: "dfm",
        display_name: "DetonatioN FocusMe",
        code: "DFM",
        region: ValorantRegion::Pacific,
        riot_team_id: "105787569021644540",
        vlr_team_id: Some(278),
        aliases: &["dfm", "detonation focusme"],
    },
    ValorantTeamAlias {
        canonical_id: "rrq",
        display_name: "Rex Regum Qeon",
        code: "RRQ",
        region: ValorantRegion::Pacific,
        riot_team_id: "108276637165440022",
        vlr_team_id: Some(878),
        aliases: &["rrq", "rex regum qeon"],
    },
    ValorantTeamAlias {
        canonical_id: "ts",
        display_name: "Team Secret",
        code: "TS",
        region: ValorantRegion::Pacific,
        riot_team_id: "107254601668550883",
        vlr_team_id: Some(6199),
        aliases: &["ts", "secret", "team secret"],
    },
    ValorantTeamAlias {
        canonical_id: "ge",
        display_name: "GLOBAL ESPORTS",
        code: "GE",
        region: ValorantRegion::Pacific,
        riot_team_id: "107019798230895224",
        vlr_team_id: Some(918),
        aliases: &["ge", "global esports"],
    },
    ValorantTeamAlias {
        canonical_id: "ns",
        display_name: "Nongshim RedForce",
        code: "NS",
        region: ValorantRegion::Pacific,
        riot_team_id: "109716323902499442",
        vlr_team_id: Some(11060),
        aliases: &["ns", "nongshim", "nongshim redforce"],
    },
    ValorantTeamAlias {
        canonical_id: "vl",
        display_name: "VARREL",
        code: "VL",
        region: ValorantRegion::Pacific,
        riot_team_id: "111815591163369786",
        vlr_team_id: None,
        aliases: &["vl", "varrel"],
    },
    ValorantTeamAlias {
        canonical_id: "fs",
        display_name: "FULL SENSE",
        code: "FS",
        region: ValorantRegion::Pacific,
        riot_team_id: "105795264032421636",
        vlr_team_id: None,
        aliases: &["fs", "full sense"],
    },
    // VCT CN (12)
    ValorantTeamAlias {
        canonical_id: "edg",
        display_name: "EDWARD Gaming",
        code: "EDG",
        region: ValorantRegion::Cn,
        riot_team_id: "108696151689107350",
        vlr_team_id: Some(1120),
        aliases: &["edg", "edward gaming", "edward"],
    },
    ValorantTeamAlias {
        canonical_id: "blg",
        display_name: "Bilibili Gaming",
        code: "BLG",
        region: ValorantRegion::Cn,
        riot_team_id: "110773882819766782",
        vlr_team_id: Some(12010),
        aliases: &["blg", "bilibili", "bilibili gaming"],
    },
    ValorantTeamAlias {
        canonical_id: "fpx",
        display_name: "FunPlus Phoenix",
        code: "FPX",
        region: ValorantRegion::Cn,
        riot_team_id: "105680908693496715",
        vlr_team_id: Some(11328),
        aliases: &["fpx", "funplus", "funplus phoenix"],
    },
    ValorantTeamAlias {
        canonical_id: "te",
        display_name: "Trace Esports",
        code: "TE",
        region: ValorantRegion::Cn,
        riot_team_id: "111878280387028472",
        vlr_team_id: Some(12685),
        aliases: &["te", "trace", "trace esports"],
    },
    ValorantTeamAlias {
        canonical_id: "jdg",
        display_name: "JD GAMING",
        code: "JDG",
        region: ValorantRegion::Cn,
        riot_team_id: "111878266367184534",
        vlr_team_id: None,
        aliases: &["jdg", "jd gaming"],
    },
    ValorantTeamAlias {
        canonical_id: "nova",
        display_name: "NOVA ESPORTS",
        code: "NOVA",
        region: ValorantRegion::Cn,
        riot_team_id: "111878224318084053",
        vlr_team_id: None,
        aliases: &["nova", "nova esports"],
    },
    ValorantTeamAlias {
        canonical_id: "drg",
        display_name: "DRAGON RANGER GAMING",
        code: "DRG",
        region: ValorantRegion::Cn,
        riot_team_id: "111878219240115813",
        vlr_team_id: None,
        aliases: &["drg", "dragon ranger", "dragon ranger gaming"],
    },
    ValorantTeamAlias {
        canonical_id: "ag",
        display_name: "ALL GAMERS",
        code: "AG",
        region: ValorantRegion::Cn,
        riot_team_id: "111878262664138383",
        vlr_team_id: None,
        aliases: &["ag", "all gamers"],
    },
    ValorantTeamAlias {
        canonical_id: "tec",
        display_name: "TITAN ESPORTS CLUB",
        code: "TEC",
        region: ValorantRegion::Cn,
        riot_team_id: "111878284177290231",
        vlr_team_id: None,
        aliases: &["tec", "titan esports", "titan esports club"],
    },
    ValorantTeamAlias {
        canonical_id: "wol",
        display_name: "WOLVES ESPORTS",
        code: "WOL",
        region: ValorantRegion::Cn,
        riot_team_id: "111878273684158442",
        vlr_team_id: None,
        aliases: &["wol", "wolves", "wolves esports"],
    },
    ValorantTeamAlias {
        canonical_id: "tyl",
        display_name: "TYLOO GAMING",
        code: "TYL",
        region: ValorantRegion::Cn,
        riot_team_id: "111878200333186955",
        vlr_team_id: None,
        aliases: &["tyl", "tyloo", "tyloo gaming"],
    },
    ValorantTeamAlias {
        canonical_id: "xlg",
        display_name: "Xi Lai Gaming",
        code: "XLG",
        region: ValorantRegion::Cn,
        riot_team_id: "113765304407017666",
        vlr_team_id: None,
        aliases: &["xlg", "xi lai", "xi lai gaming"],
    },
];

fn fold_latin_diacritic(ch: char) -> char {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Normalizes a team identifier analogously to JS `normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^a-z0-9]/g, '')`.
fn normalize_key(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ('\u{0300}'..='\u{036f}').contains(&ch) {
            continue;
        }
        for lower in ch.to_lowercase() {
            let folded = fold_latin_diacritic(lower);
            if folded.is_ascii_alphanumeric() {
                out.push(folded);
            }
        }
    }
    out
}

struct TeamLookupIndex {
    by_canonical_id: HashMap<&'static str, &'static ValorantTeamAlias>,
    by_riot_id: HashMap<&'static str, &'static ValorantTeamAlias>,
    by_normalized_alias: HashMap<String, &'static ValorantTeamAlias>,
}

static TEAM_INDEX: LazyLock<TeamLookupIndex> = LazyLock::new(|| {
    let mut by_canonical_id = HashMap::with_capacity(KNOWN_VALORANT_TEAMS.len());
    let mut by_riot_id = HashMap::with_capacity(KNOWN_VALORANT_TEAMS.len());
    let mut by_normalized_alias = HashMap::with_capacity(KNOWN_VALORANT_TEAMS.len() * 4);

    for team in KNOWN_VALORANT_TEAMS {
        by_canonical_id.insert(team.canonical_id, team);
        by_riot_id.insert(team.riot_team_id, team);
        let candidates = [team.canonical_id, team.code, team.display_name]
            .into_iter()
            .chain(team.aliases.iter().copied());
        for key in candidates {
            let norm = normalize_key(key);
            if !norm.is_empty() {
                by_normalized_alias.entry(norm).or_insert(team);
            }
        }
    }

    TeamLookupIndex {
        by_canonical_id,
        by_riot_id,
        by_normalized_alias,
    }
});

pub fn resolve_valorant_team(input: &str) -> Option<&'static ValorantTeamAlias> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let idx = &*TEAM_INDEX;
    if let Some(team) = idx.by_riot_id.get(trimmed) {
        return Some(*team);
    }
    let lower = trimmed.to_lowercase();
    if let Some(team) = idx.by_canonical_id.get(lower.as_str()) {
        return Some(*team);
    }
    idx.by_normalized_alias
        .get(&normalize_key(trimmed))
        .copied()
}

pub fn canonicalize_valorant_team_id(input: &str) -> String {
    if let Some(known) = resolve_valorant_team(input) {
        return known.canonical_id.to_owned();
    }
    let norm = normalize_key(input);
    if norm.is_empty() {
        input.to_lowercase().trim().to_owned()
    } else {
        norm
    }
}

pub fn get_vlr_team_id(input: &str) -> Option<u32> {
    resolve_valorant_team(input).and_then(|t| t.vlr_team_id)
}

pub fn is_known_valorant_team(input: &str) -> bool {
    resolve_valorant_team(input).is_some()
}

const SIX_HOURS_MS: i64 = 6 * 60 * 60 * 1000;

pub fn build_valorant_dedup_key(
    team_a_id: &str,
    team_b_id: &str,
    scheduled_start_utc: &str,
) -> String {
    let a = canonicalize_valorant_team_id(team_a_id);
    let b = canonicalize_valorant_team_id(team_b_id);
    let mut sorted = [a, b];
    sorted.sort();
    let bucket = match parse_date_ms(scheduled_start_utc) {
        Some(ms) => ms.div_euclid(SIX_HOURS_MS).to_string(),
        None => "unknown".to_owned(),
    };
    format!("valorant:{}_vs_{}:{}", sorted[0], sorted[1], bucket)
}
