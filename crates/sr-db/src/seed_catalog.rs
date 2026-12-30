//! Static team catalog ported verbatim from `src/data/seedCatalog.ts` (176 teams).

use sr_core::domain::{LeagueCode, TeamCatalogEntry};

/// Zero-allocation static representation of a seeded team catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedTeamEntry {
    pub league_code: LeagueCode,
    pub external_team_id: &'static str,
    pub display_name: &'static str,
    pub aliases: &'static [&'static str],
}

impl From<&SeedTeamEntry> for TeamCatalogEntry {
    fn from(entry: &SeedTeamEntry) -> Self {
        Self {
            league_code: entry.league_code,
            external_team_id: entry.external_team_id.to_owned(),
            display_name: entry.display_name.to_owned(),
            aliases: entry
                .aliases
                .iter()
                .map(|alias| (*alias).to_owned())
                .collect(),
            updated_at: None,
        }
    }
}

const fn team(
    league_code: LeagueCode,
    external_team_id: &'static str,
    display_name: &'static str,
    aliases: &'static [&'static str],
) -> SeedTeamEntry {
    SeedTeamEntry {
        league_code,
        external_team_id,
        display_name,
        aliases,
    }
}

/// Complete default team catalog matching `src/data/seedCatalog.ts`.
pub const DEFAULT_TEAM_CATALOG: &[SeedTeamEntry] = &[
    // NBA (30 teams — ESPN team IDs)
    team(LeagueCode::Nba, "1", "Atlanta Hawks", &["ATL", "Hawks"]),
    team(LeagueCode::Nba, "2", "Boston Celtics", &["BOS", "Celtics"]),
    team(LeagueCode::Nba, "17", "Brooklyn Nets", &["BKN", "Nets"]),
    team(
        LeagueCode::Nba,
        "30",
        "Charlotte Hornets",
        &["CHA", "Hornets"],
    ),
    team(LeagueCode::Nba, "4", "Chicago Bulls", &["CHI", "Bulls"]),
    team(
        LeagueCode::Nba,
        "5",
        "Cleveland Cavaliers",
        &["CLE", "Cavaliers", "Cavs"],
    ),
    team(
        LeagueCode::Nba,
        "6",
        "Dallas Mavericks",
        &["DAL", "Mavericks", "Mavs"],
    ),
    team(LeagueCode::Nba, "7", "Denver Nuggets", &["DEN", "Nuggets"]),
    team(LeagueCode::Nba, "8", "Detroit Pistons", &["DET", "Pistons"]),
    team(
        LeagueCode::Nba,
        "9",
        "Golden State Warriors",
        &["GS", "GSW", "Warriors"],
    ),
    team(
        LeagueCode::Nba,
        "10",
        "Houston Rockets",
        &["HOU", "Rockets"],
    ),
    team(LeagueCode::Nba, "11", "Indiana Pacers", &["IND", "Pacers"]),
    team(
        LeagueCode::Nba,
        "12",
        "LA Clippers",
        &["LAC", "Clippers", "Los Angeles Clippers"],
    ),
    team(
        LeagueCode::Nba,
        "13",
        "Los Angeles Lakers",
        &["LAL", "Lakers"],
    ),
    team(
        LeagueCode::Nba,
        "29",
        "Memphis Grizzlies",
        &["MEM", "Grizzlies"],
    ),
    team(LeagueCode::Nba, "14", "Miami Heat", &["MIA", "Heat"]),
    team(LeagueCode::Nba, "15", "Milwaukee Bucks", &["MIL", "Bucks"]),
    team(
        LeagueCode::Nba,
        "16",
        "Minnesota Timberwolves",
        &["MIN", "Timberwolves", "Wolves"],
    ),
    team(
        LeagueCode::Nba,
        "3",
        "New Orleans Pelicans",
        &["NO", "NOP", "Pelicans"],
    ),
    team(
        LeagueCode::Nba,
        "18",
        "New York Knicks",
        &["NY", "NYK", "Knicks"],
    ),
    team(
        LeagueCode::Nba,
        "25",
        "Oklahoma City Thunder",
        &["OKC", "Thunder"],
    ),
    team(LeagueCode::Nba, "19", "Orlando Magic", &["ORL", "Magic"]),
    team(
        LeagueCode::Nba,
        "20",
        "Philadelphia 76ers",
        &["PHI", "76ers", "Sixers"],
    ),
    team(LeagueCode::Nba, "21", "Phoenix Suns", &["PHX", "Suns"]),
    team(
        LeagueCode::Nba,
        "22",
        "Portland Trail Blazers",
        &["POR", "Trail Blazers", "Blazers"],
    ),
    team(LeagueCode::Nba, "23", "Sacramento Kings", &["SAC", "Kings"]),
    team(
        LeagueCode::Nba,
        "24",
        "San Antonio Spurs",
        &["SA", "SAS", "Spurs"],
    ),
    team(
        LeagueCode::Nba,
        "28",
        "Toronto Raptors",
        &["TOR", "Raptors"],
    ),
    team(LeagueCode::Nba, "26", "Utah Jazz", &["UTAH", "UTA", "Jazz"]),
    team(
        LeagueCode::Nba,
        "27",
        "Washington Wizards",
        &["WSH", "WAS", "Wizards"],
    ),
    // English Premier League (20 clubs — ESPN team IDs)
    team(
        LeagueCode::Epl,
        "349",
        "AFC Bournemouth",
        &["BOU", "Bournemouth"],
    ),
    team(LeagueCode::Epl, "359", "Arsenal", &["ARS", "Gunners"]),
    team(LeagueCode::Epl, "362", "Aston Villa", &["AVL", "Villa"]),
    team(LeagueCode::Epl, "337", "Brentford", &["BRE", "Bees"]),
    team(
        LeagueCode::Epl,
        "331",
        "Brighton & Hove Albion",
        &["BHA", "Brighton"],
    ),
    team(LeagueCode::Epl, "363", "Chelsea", &["CHE", "Blues"]),
    team(
        LeagueCode::Epl,
        "388",
        "Coventry City",
        &["COV", "Coventry"],
    ),
    team(
        LeagueCode::Epl,
        "384",
        "Crystal Palace",
        &["CRY", "C Palace", "Palace"],
    ),
    team(LeagueCode::Epl, "368", "Everton", &["EVE", "Toffees"]),
    team(LeagueCode::Epl, "370", "Fulham", &["FUL"]),
    team(LeagueCode::Epl, "306", "Hull City", &["HUL", "Hull"]),
    team(LeagueCode::Epl, "373", "Ipswich Town", &["IPS", "Ipswich"]),
    team(LeagueCode::Epl, "357", "Leeds United", &["LEE", "Leeds"]),
    team(LeagueCode::Epl, "364", "Liverpool", &["LIV", "Reds"]),
    team(
        LeagueCode::Epl,
        "382",
        "Manchester City",
        &["MNC", "MCI", "Man City"],
    ),
    team(
        LeagueCode::Epl,
        "360",
        "Manchester United",
        &["MAN", "MUN", "Man Utd", "Man United"],
    ),
    team(
        LeagueCode::Epl,
        "361",
        "Newcastle United",
        &["NEW", "Newcastle"],
    ),
    team(
        LeagueCode::Epl,
        "393",
        "Nottingham Forest",
        &["NFO", "Nottm Forest", "Forest"],
    ),
    team(LeagueCode::Epl, "366", "Sunderland", &["SUN"]),
    team(
        LeagueCode::Epl,
        "367",
        "Tottenham Hotspur",
        &["TOT", "Spurs", "Tottenham"],
    ),
    // LCK (Korea — 10 active teams)
    team(
        LeagueCode::Lol,
        "t1",
        "T1",
        &["T1", "SKT", "SK Telecom T1", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "geng",
        "Gen.G",
        &["GEN", "Gen.G Esports", "GenG", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "hle",
        "Hanwha Life Esports",
        &["HLE", "Hanwha Life", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "dk",
        "Dplus KIA",
        &["DK", "DWG KIA", "DAMWON", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "kt",
        "KT Rolster",
        &["KT", "kt Rolster", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "bfx",
        "BNK FEARX",
        &["BFX", "FOX", "FEARX", "Liiv SANDBOX", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "ns",
        "Nongshim RedForce",
        &["NS", "NONGSHIM RED FORCE", "Nongshim", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "drx",
        "KIWOOM DRX",
        &["KRX", "KIWOOM DRX", "DRX", "LCK"],
    ),
    team(
        LeagueCode::Lol,
        "dnf",
        "DN SOOPers",
        &[
            "DNS",
            "DN SOOPers",
            "DNF",
            "DN Freecs",
            "KDF",
            "Kwangdong Freecs",
            "LCK",
        ],
    ),
    team(
        LeagueCode::Lol,
        "bro",
        "HANJIN BRION",
        &["BRO", "HANJIN BRION", "BRION", "OKSavingsBank BRION", "LCK"],
    ),
    // LPL (China — 10 major teams)
    team(
        LeagueCode::Lol,
        "blg",
        "Bilibili Gaming",
        &["BLG", "Bilibili", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "tes",
        "Top Esports",
        &["TES", "TopEsports", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "jdg",
        "JD Gaming",
        &["JDG", "JDGaming", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "wbg",
        "Weibo Gaming",
        &["WBG", "Weibo", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "lng",
        "LNG Esports",
        &["LNG", "LNG Ninebot", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "al",
        "Anyone's Legend",
        &["AL", "Anyones Legend", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "ig",
        "Invictus Gaming",
        &["IG", "iG", "Invictus", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "edg",
        "EDward Gaming",
        &["EDG", "EDward", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "nip",
        "Ninjas in Pyjamas",
        &["NIP", "V5", "LPL"],
    ),
    team(
        LeagueCode::Lol,
        "fpx",
        "FunPlus Phoenix",
        &["FPX", "FunPlus", "LPL"],
    ),
    // LEC (EMEA — 10 teams)
    team(
        LeagueCode::Lol,
        "g2",
        "G2 Esports",
        &["G2", "Samurai", "LEC"],
    ),
    team(LeagueCode::Lol, "fnc", "Fnatic", &["FNC", "LEC"]),
    team(
        LeagueCode::Lol,
        "mkoi",
        "Movistar KOI",
        &["MKOI", "KOI", "MAD", "MAD Lions KOI", "LEC"],
    ),
    team(
        LeagueCode::Lol,
        "kc",
        "Karmine Corp",
        &["KC", "Karmine", "LEC"],
    ),
    team(LeagueCode::Lol, "bds", "Team BDS", &["BDS", "LEC"]),
    team(
        LeagueCode::Lol,
        "gx",
        "GIANTX",
        &["GX", "GiantX", "Excel", "Giants", "LEC"],
    ),
    team(
        LeagueCode::Lol,
        "vit",
        "Team Vitality",
        &["VIT", "Vitality", "LEC"],
    ),
    team(LeagueCode::Lol, "sk", "SK Gaming", &["SK", "SKG", "LEC"]),
    team(LeagueCode::Lol, "rge", "Rogue", &["RGE", "NAVI", "LEC"]),
    team(
        LeagueCode::Lol,
        "th",
        "Team Heretics",
        &["TH", "Heretics", "LEC"],
    ),
    // LCS / LTA North (North America — 8 teams)
    team(
        LeagueCode::Lol,
        "tl",
        "Team Liquid",
        &["TL", "Liquid", "LCS", "LTA"],
    ),
    team(
        LeagueCode::Lol,
        "c9",
        "Cloud9",
        &["C9", "Cloud 9", "LCS", "LTA"],
    ),
    team(
        LeagueCode::Lol,
        "fly",
        "FlyQuest",
        &["FLY", "FlyQuest", "LCS", "LTA"],
    ),
    team(
        LeagueCode::Lol,
        "100t",
        "100 Thieves",
        &["100", "100T", "Thieves", "LCS", "LTA"],
    ),
    team(
        LeagueCode::Lol,
        "sr",
        "Shopify Rebellion",
        &["SR", "Shopify", "LCS", "LTA"],
    ),
    team(LeagueCode::Lol, "dig", "Dignitas", &["DIG", "LCS", "LTA"]),
    team(
        LeagueCode::Lol,
        "lyon",
        "LYON",
        &["LYON", "Lyon Gaming", "LCS", "LTA"],
    ),
    team(
        LeagueCode::Lol,
        "dsg",
        "Disguised",
        &["DSG", "Toast", "LCS", "LTA"],
    ),
    // Valorant VCT — Americas (12 teams)
    team(
        LeagueCode::Valorant,
        "100t",
        "100 Thieves",
        &["100T", "100", "Thieves", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "sen",
        "Sentinels",
        &["SEN", "Sentinels", "VCT Americas"],
    ),
    team(LeagueCode::Valorant, "nrg", "NRG", &["NRG", "VCT Americas"]),
    team(
        LeagueCode::Valorant,
        "g2",
        "G2 Esports",
        &["G2", "Samurai", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "c9",
        "Cloud9",
        &["C9", "Cloud 9", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "eg",
        "Evil Geniuses",
        &["EG", "Evil Geniuses", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "loud",
        "LOUD",
        &["LOUD", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "lev",
        "Leviatán Esports",
        &["LEV", "Leviatan", "Leviatán", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "mibr",
        "MIBR",
        &["MIBR", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "kru",
        "KRÜ Visa",
        &["KRU", "KRÜ", "KRU Esports", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "fur",
        "FURIA",
        &["FUR", "FURIA", "VCT Americas"],
    ),
    team(
        LeagueCode::Valorant,
        "2g",
        "2GAME Esports",
        &["2G", "2GAME", "VCT Americas"],
    ),
    // Valorant VCT — EMEA (12 teams)
    team(
        LeagueCode::Valorant,
        "fnc",
        "FNATIC",
        &["FNC", "Fnatic", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "th",
        "Team Heretics",
        &["TH", "Heretics", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "tl",
        "Team Liquid",
        &["TL", "Liquid", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "kc",
        "Karmine Corp",
        &["KC", "Karmine", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "vit",
        "Team Vitality",
        &["VIT", "Vitality", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "navi",
        "NAVI",
        &["NAVI", "Natus Vincere", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "fut",
        "FUT Esports",
        &["FUT", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "bbl",
        "BBL Esports",
        &["BBL", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "gx",
        "GIANTX",
        &["GX", "GiantX", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "m8",
        "Gentle Mates",
        &["M8", "GM8", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "ff",
        "Fire Flux Esports",
        &["FF", "Fire Flux", "VCT EMEA"],
    ),
    team(
        LeagueCode::Valorant,
        "ef",
        "Eternal Fire",
        &["EF", "VCT EMEA"],
    ),
    // Valorant VCT — Pacific (12 teams)
    team(
        LeagueCode::Valorant,
        "prx",
        "Paper Rex",
        &["PRX", "Paper Rex", "VCT Pacific"],
    ),
    team(LeagueCode::Valorant, "t1", "T1", &["T1", "VCT Pacific"]),
    team(
        LeagueCode::Valorant,
        "geng",
        "Gen.G",
        &["GEN", "GenG", "Gen.G Esports", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "drx",
        "KIWOOM DRX",
        &["KRX", "DRX", "KIWOOM DRX", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "zeta",
        "ZETA DIVISION",
        &["ZETA", "Zeta", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "dfm",
        "DetonatioN FocusMe",
        &["DFM", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "rrq",
        "Rex Regum Qeon",
        &["RRQ", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "ts",
        "Team Secret",
        &["TS", "Secret", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "ge",
        "GLOBAL ESPORTS",
        &["GE", "Global Esports", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "ns",
        "Nongshim RedForce",
        &["NS", "Nongshim", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "vl",
        "VARREL",
        &["VL", "VARREL", "VCT Pacific"],
    ),
    team(
        LeagueCode::Valorant,
        "fs",
        "FULL SENSE",
        &["FS", "Full Sense", "VCT Pacific"],
    ),
    // Valorant VCT — CN (12 teams)
    team(
        LeagueCode::Valorant,
        "edg",
        "EDWARD Gaming",
        &["EDG", "EDward Gaming", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "blg",
        "Bilibili Gaming",
        &["BLG", "Bilibili", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "fpx",
        "FunPlus Phoenix",
        &["FPX", "FunPlus", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "te",
        "Trace Esports",
        &["TE", "Trace", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "jdg",
        "JD GAMING",
        &["JDG", "JD Gaming", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "nova",
        "NOVA ESPORTS",
        &["NOVA", "Nova", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "drg",
        "DRAGON RANGER GAMING",
        &["DRG", "Dragon Ranger", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "ag",
        "ALL GAMERS",
        &["AG", "All Gamers", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "tec",
        "TITAN ESPORTS CLUB",
        &["TEC", "Titan Esports", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "wol",
        "WOLVES ESPORTS",
        &["WOL", "Wolves", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "tyl",
        "TYLOO GAMING",
        &["TYL", "TYLOO", "VCT CN"],
    ),
    team(
        LeagueCode::Valorant,
        "xlg",
        "Xi Lai Gaming",
        &["XLG", "Xi Lai", "VCT CN"],
    ),
    // CS2 Esports — Europe (24 teams)
    team(
        LeagueCode::Cs2,
        "mouz",
        "MOUZ",
        &["MOUZ", "mousesports", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "vitality",
        "Vitality",
        &["VIT", "Team Vitality", "Vitality", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "spirit",
        "Spirit",
        &["TS", "Team Spirit", "Spirit", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "navi",
        "Natus Vincere",
        &["NAVI", "NaVi", "Natus Vincere", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "falcons",
        "Falcons",
        &["FLC", "Team Falcons", "Falcons", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "aurora",
        "Aurora",
        &["AUR", "Aurora Gaming", "Aurora", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "betboom",
        "BETBOOM",
        &["BB", "BetBoom", "BETBOOM Team", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "fut",
        "FUT",
        &["FUT", "FUT Esports", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "g2",
        "G2",
        &["G2", "G2 Esports", "Samurai", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "nemiga",
        "Nemiga",
        &["NEM", "Nemiga Gaming", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "1win",
        "1win",
        &["1win", "1W", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "nip",
        "Ninjas in Pyjamas",
        &["NiP", "NIP", "Ninjas in Pyjamas", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "parivision",
        "PARIVISION",
        &["PV", "PARIVISION", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "astralis",
        "Astralis",
        &["AST", "Astralis", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "100t",
        "100 Thieves",
        &["100T", "100 Thieves", "Thieves", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "big",
        "BIG",
        &["BIG", "BIG Clan", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "fnatic",
        "fnatic",
        &["FNC", "Fnatic", "fnatic", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "b8",
        "B8",
        &["B8", "B8 Esports", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "heroic",
        "HEROIC",
        &["HERO", "HEROIC", "Heroic", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "ef",
        "Eternal Fire",
        &["EF", "Eternal Fire", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "faze",
        "FaZe",
        &["FaZe", "FaZe Clan", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "vp",
        "Virtus.pro",
        &["VP", "Virtus.pro", "Virtus Pro", "EU", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "gamerlegion",
        "GamerLegion",
        &["GL", "GamerLegion", "Gamer Legion", "EU", "CS2"],
    ),
    team(LeagueCode::Cs2, "saw", "SAW", &["SAW", "EU", "CS2"]),
    // CS2 Esports — Americas (10 teams)
    team(
        LeagueCode::Cs2,
        "furia",
        "FURIA",
        &["FUR", "FURIA", "FURIA Esports", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "legacy",
        "Legacy",
        &["LGC", "Legacy", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "liquid",
        "Liquid",
        &["TL", "Team Liquid", "Liquid", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "mibr",
        "MIBR",
        &["MIBR", "Americas", "CS2"],
    ),
    team(LeagueCode::Cs2, "m80", "M80", &["M80", "Americas", "CS2"]),
    team(
        LeagueCode::Cs2,
        "imperial",
        "Imperial",
        &["IMP", "Imperial", "Imperial Esports", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "wildcard",
        "Wildcard",
        &["WC", "Wildcard", "Wildcard Gaming", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "9z",
        "9z",
        &["9z", "9Z", "9z Team", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "complexity",
        "Complexity",
        &["COL", "Complexity", "Complexity Gaming", "Americas", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "pain",
        "paiN",
        &["PAIN", "paiN", "paiN Gaming", "Americas", "CS2"],
    ),
    // CS2 Esports — Asia / Oceania (6 teams)
    team(
        LeagueCode::Cs2,
        "mongolz",
        "The MongolZ",
        &["MGLZ", "MongolZ", "The MongolZ", "Asia", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "flyquest",
        "FlyQuest",
        &["FQ", "FlyQuest", "Fly Quest", "Oceania", "Asia", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "lynnvision",
        "Lynn Vision",
        &["LVG", "Lynn Vision", "Lynn Vision Gaming", "Asia", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "bcgame",
        "BC.Game",
        &["BCG", "BC.Game", "BC Game", "Asia", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "tyloo",
        "TYLOO",
        &["TYL", "TYLOO", "TYLOO Gaming", "Asia", "CS2"],
    ),
    team(
        LeagueCode::Cs2,
        "chinggis",
        "Chinggis Warriors",
        &["CW", "Chinggis", "Chinggis Warriors", "Asia", "CS2"],
    ),
];

/// Materializes `DEFAULT_TEAM_CATALOG` as owned `TeamCatalogEntry` values.
pub fn default_team_catalog() -> Vec<TeamCatalogEntry> {
    DEFAULT_TEAM_CATALOG
        .iter()
        .map(TeamCatalogEntry::from)
        .collect()
}
