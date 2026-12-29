//! Canonical LoL Esports team identifier, Riot slug, Leaguepedia name, and dedup key mapping
//! matching `src/providers/lol/teamMapper.ts`.

use std::sync::LazyLock;

use regex::Regex;
use sr_core::xml::parse_date_ms;

static NON_ALNUM_RUN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^a-z0-9]+").expect("valid regex"));

const CODE_TO_CANONICAL_ID: &[(&str, &str)] = &[
    // LCK
    ("T1", "t1"),
    ("GEN", "geng"),
    ("HLE", "hle"),
    ("DK", "dk"),
    ("KT", "kt"),
    ("BFX", "bfx"),
    ("FOX", "bfx"),
    ("NS", "ns"),
    ("KRX", "drx"),
    ("DRX", "drx"),
    ("DNS", "dnf"),
    ("DNF", "dnf"),
    ("KDF", "dnf"),
    ("BRO", "bro"),
    // LPL
    ("BLG", "blg"),
    ("TES", "tes"),
    ("JDG", "jdg"),
    ("WBG", "wbg"),
    ("LNG", "lng"),
    ("AL", "al"),
    ("IG", "ig"),
    ("EDG", "edg"),
    ("NIP", "nip"),
    ("FPX", "fpx"),
    // LEC
    ("G2", "g2"),
    ("FNC", "fnc"),
    ("MKOI", "mkoi"),
    ("MAD", "mkoi"),
    ("MDK", "mkoi"),
    ("KOI", "mkoi"),
    ("KC", "kc"),
    ("BDS", "bds"),
    ("GX", "gx"),
    ("VIT", "vit"),
    ("SK", "sk"),
    ("RGE", "rge"),
    ("TH", "th"),
    // LCS / LTA
    ("TL", "tl"),
    ("C9", "c9"),
    ("FLY", "fly"),
    ("100", "100t"),
    ("100T", "100t"),
    ("SR", "sr"),
    ("DIG", "dig"),
    ("LYON", "lyon"),
    ("DSG", "dsg"),
];

const NAME_TO_CANONICAL_ID: &[(&str, &str)] = &[
    ("t1", "t1"),
    ("sk telecom t1", "t1"),
    ("gen.g", "geng"),
    ("gen.g esports", "geng"),
    ("geng", "geng"),
    ("hanwha life esports", "hle"),
    ("dplus kia", "dk"),
    ("dwg kia", "dk"),
    ("kt rolster", "kt"),
    ("bnk fearx", "bfx"),
    ("fearx", "bfx"),
    ("nongshim redforce", "ns"),
    ("drx", "drx"),
    ("kiwoom drx", "drx"),
    ("dn soopers", "dnf"),
    ("dn freecs", "dnf"),
    ("kwangdong freecs", "dnf"),
    ("hanjin brion", "bro"),
    ("oksavingsbank brion", "bro"),
    ("brion", "bro"),
    ("bilibili gaming", "blg"),
    ("blg", "blg"),
    ("top esports", "tes"),
    ("jd gaming", "jdg"),
    ("weibo gaming", "wbg"),
    ("lng esports", "lng"),
    ("anyone's legend", "al"),
    ("anyones legend", "al"),
    ("invictus gaming", "ig"),
    ("edward gaming", "edg"),
    ("ninjas in pyjamas", "nip"),
    ("funplus phoenix", "fpx"),
    ("g2 esports", "g2"),
    ("g2", "g2"),
    ("fnatic", "fnc"),
    ("movistar koi", "mkoi"),
    ("mad lions koi", "mkoi"),
    ("karmine corp", "kc"),
    ("team bds", "bds"),
    ("giantx", "gx"),
    ("team vitality", "vit"),
    ("sk gaming", "sk"),
    ("rogue", "rge"),
    ("team heretics", "th"),
    ("team liquid", "tl"),
    ("team liquid honda", "tl"),
    ("cloud9", "c9"),
    ("flyquest", "fly"),
    ("100 thieves", "100t"),
    ("shopify rebellion", "sr"),
    ("dignitas", "dig"),
    ("lyon", "lyon"),
    ("disguised", "dsg"),
];

const CANONICAL_TO_RIOT_SLUG: &[(&str, &str)] = &[
    ("t1", "t1"),
    ("geng", "gen-g"),
    ("hle", "hanwha-life-esports"),
    ("dk", "dplus-kia"),
    ("kt", "kt-rolster"),
    ("bfx", "bnk-fearx"),
    ("ns", "nongshim-redforce"),
    ("drx", "drx"),
    ("dnf", "dn-soopers"),
    ("bro", "brion"),
    ("blg", "bilibili-gaming"),
    ("tes", "top-esports"),
    ("jdg", "jd-gaming"),
    ("wbg", "weibo-gaming"),
    ("lng", "lng-esports"),
    ("al", "anyones-legend"),
    ("ig", "invictus-gaming"),
    ("edg", "edward-gaming"),
    ("nip", "ninjas-in-pyjamas"),
    ("fpx", "funplus-phoenix"),
    ("g2", "g2-esports"),
    ("fnc", "fnatic"),
    ("mkoi", "mad-lions-koi"),
    ("kc", "karmine-corp"),
    ("bds", "team-bds"),
    ("gx", "giantx"),
    ("vit", "team-vitality"),
    ("sk", "sk-gaming"),
    ("rge", "rogue"),
    ("th", "team-heretics"),
    ("tl", "team-liquid"),
    ("c9", "cloud9"),
    ("fly", "flyquest"),
    ("100t", "100-thieves"),
    ("sr", "shopify-rebellion"),
    ("dig", "dignitas"),
    ("lyon", "lyon"),
    ("dsg", "disguised"),
];

const CANONICAL_TO_LEAGUEPEDIA_NAMES: &[(&str, &[&str])] = &[
    ("t1", &["T1"]),
    ("geng", &["Gen.G", "Gen.G Esports"]),
    ("hle", &["Hanwha Life Esports"]),
    ("dk", &["Dplus KIA"]),
    ("kt", &["KT Rolster"]),
    ("bfx", &["BNK FEARX", "FEARX"]),
    ("ns", &["Nongshim RedForce"]),
    ("drx", &["DRX"]),
    ("dnf", &["DN SOOPers", "DN Freecs", "Kwangdong Freecs"]),
    ("bro", &["BRION", "OKSavingsBank BRION", "Hanjin BRION"]),
    ("blg", &["Bilibili Gaming"]),
    ("tes", &["Top Esports"]),
    ("jdg", &["JD Gaming"]),
    ("wbg", &["Weibo Gaming"]),
    ("lng", &["LNG Esports"]),
    ("al", &["Anyone's Legend"]),
    ("ig", &["Invictus Gaming"]),
    ("edg", &["EDward Gaming"]),
    ("nip", &["Ninjas in Pyjamas"]),
    ("fpx", &["FunPlus Phoenix"]),
    ("g2", &["G2 Esports"]),
    ("fnc", &["Fnatic"]),
    ("mkoi", &["Movistar KOI", "MAD Lions KOI"]),
    ("kc", &["Karmine Corp"]),
    ("bds", &["Team BDS"]),
    ("gx", &["GIANTX"]),
    ("vit", &["Team Vitality"]),
    ("sk", &["SK Gaming"]),
    ("rge", &["Rogue (European Team)", "Rogue"]),
    ("th", &["Team Heretics"]),
    ("tl", &["Team Liquid"]),
    ("c9", &["Cloud9"]),
    ("fly", &["FlyQuest"]),
    ("100t", &["100 Thieves"]),
    ("sr", &["Shopify Rebellion"]),
    ("dig", &["Dignitas"]),
    ("lyon", &["LYON"]),
    ("dsg", &["Disguised"]),
];

const LCK_CANONICAL_IDS: &[&str] = &[
    "t1", "geng", "hle", "dk", "kt", "bfx", "ns", "drx", "dnf", "bro",
];

fn lookup_lp_names(canonical_id: &str) -> Option<&'static [&'static str]> {
    CANONICAL_TO_LEAGUEPEDIA_NAMES
        .iter()
        .find(|(id, _)| *id == canonical_id)
        .map(|(_, names)| *names)
}

pub static LCK_LEAGUEPEDIA_TEAM_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    LCK_CANONICAL_IDS
        .iter()
        .flat_map(|id| lookup_lp_names(id).unwrap_or(&[]).iter().copied())
        .collect()
});

pub static ALL_TRACKED_LEAGUEPEDIA_TEAM_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    CANONICAL_TO_LEAGUEPEDIA_NAMES
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .collect()
});

pub fn resolve_lol_team_id(code: &str, name: &str) -> String {
    let code_key = code.trim().to_ascii_uppercase();
    if !code_key.is_empty() {
        if let Some((_, canonical)) = CODE_TO_CANONICAL_ID
            .iter()
            .find(|(k, _)| *k == code_key.as_str())
        {
            return (*canonical).to_owned();
        }
    }

    let name_key = name.trim().to_lowercase();
    if !name_key.is_empty() {
        if let Some((_, canonical)) = NAME_TO_CANONICAL_ID
            .iter()
            .find(|(k, _)| *k == name_key.as_str())
        {
            return (*canonical).to_owned();
        }
    }

    if !code_key.is_empty() {
        return code_key.to_ascii_lowercase();
    }

    let slug = NON_ALNUM_RUN_RE.replace_all(&name_key, "-");
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "unknown".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn get_riot_team_slug(canonical_team_id: &str) -> String {
    let key = canonical_team_id.trim().to_lowercase();
    CANONICAL_TO_RIOT_SLUG
        .iter()
        .find(|(k, _)| *k == key.as_str())
        .map(|(_, slug)| (*slug).to_owned())
        .unwrap_or(key)
}

pub fn get_leaguepedia_team_names(canonical_team_id: &str) -> Vec<String> {
    let key = canonical_team_id.trim().to_lowercase();
    match lookup_lp_names(&key) {
        Some(names) => names.iter().map(|s| (*s).to_owned()).collect(),
        None => vec![canonical_team_id.to_owned()],
    }
}

pub fn build_lol_dedup_key(
    home_team_id: &str,
    away_team_id: &str,
    scheduled_start_utc: &str,
) -> String {
    let (first, second) = if home_team_id <= away_team_id {
        (home_team_id, away_team_id)
    } else {
        (away_team_id, home_team_id)
    };
    let bucket = match parse_date_ms(scheduled_start_utc) {
        Some(ms) => ms.div_euclid(6 * 60 * 60 * 1000).to_string(),
        None => "0".to_owned(),
    };
    format!("lol:{first}_vs_{second}:{bucket}")
}
