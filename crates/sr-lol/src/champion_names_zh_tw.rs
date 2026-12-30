//! Traditional Chinese (zh-TW) LoL champion name dictionary matching
//! `src/providers/lol/championNamesZhTw.ts`.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

pub fn normalize_champion_lookup_key(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

const CHAMPION_ZH_TW_ENTRIES: &[(&str, &str)] = &[
    ("aatrox", "厄薩斯"),
    ("ahri", "阿璃"),
    ("akali", "阿卡莉"),
    ("akshan", "埃可尚"),
    ("alistar", "亞歷斯塔"),
    ("ambessa", "安比薩"),
    ("amumu", "阿姆姆"),
    ("anivia", "艾妮維亞"),
    ("annie", "安妮"),
    ("aphelios", "亞菲利歐"),
    ("ashe", "艾希"),
    ("aurelionsol", "翱銳龍獸"),
    ("aurora", "歐羅拉"),
    ("azir", "阿祈爾"),
    ("bard", "巴德"),
    ("belveth", "貝爾薇斯"),
    ("blitzcrank", "布里茨"),
    ("brand", "布蘭德"),
    ("braum", "布郎姆"),
    ("briar", "布蕾爾"),
    ("caitlyn", "凱特琳"),
    ("camille", "卡蜜兒"),
    ("cassiopeia", "卡莎碧雅"),
    ("chogath", "科加斯"),
    ("corki", "庫奇"),
    ("darius", "達瑞斯"),
    ("diana", "黛安娜"),
    ("draven", "達瑞文"),
    ("drmundo", "蒙多醫生"),
    ("ekko", "艾克"),
    ("elise", "伊莉絲"),
    ("evelynn", "伊芙琳"),
    ("ezreal", "伊澤瑞爾"),
    ("fiddlesticks", "費德提克"),
    ("fiora", "菲歐拉"),
    ("fizz", "飛斯"),
    ("galio", "加里歐"),
    ("gangplank", "剛普朗克"),
    ("garen", "蓋倫"),
    ("gnar", "吶兒"),
    ("gragas", "古拉格斯"),
    ("graves", "葛雷夫"),
    ("gwen", "關"),
    ("hecarim", "赫克林"),
    ("heimerdinger", "漢默丁格"),
    ("hwei", "赫威"),
    ("illaoi", "伊羅旖"),
    ("irelia", "伊瑞莉雅"),
    ("ivern", "埃爾文"),
    ("janna", "珍娜"),
    ("jarvaniv", "嘉文四世"),
    ("jax", "賈克斯"),
    ("jayce", "杰西"),
    ("jhin", "燼"),
    ("jinx", "吉茵珂絲"),
    ("kaisa", "凱莎"),
    ("kalista", "克黎思妲"),
    ("karma", "卡瑪"),
    ("karthus", "卡爾瑟斯"),
    ("kassadin", "卡薩丁"),
    ("katarina", "卡特蓮娜"),
    ("kayle", "凱爾"),
    ("kayn", "慨影"),
    ("kennen", "凱能"),
    ("khazix", "卡力斯"),
    ("kindred", "鏡爪"),
    ("kled", "克雷德"),
    ("kogmaw", "寇格魔"),
    ("ksante", "卡桑帝"),
    ("leblanc", "勒布朗"),
    ("leesin", "李星"),
    ("leona", "雷歐娜"),
    ("lillia", "莉莉亞"),
    ("lissandra", "麗珊卓"),
    ("locke", "洛克"),
    ("lucian", "路西恩"),
    ("lulu", "露璐"),
    ("lux", "拉克絲"),
    ("malphite", "墨菲特"),
    ("malzahar", "馬爾札哈"),
    ("maokai", "茂凱"),
    ("masteryi", "易大師"),
    ("mel", "梅爾"),
    ("milio", "米里歐"),
    ("missfortune", "好運姐"),
    ("monkeyking", "悟空"),
    ("mordekaiser", "魔鬥凱薩"),
    ("morgana", "魔甘娜"),
    ("naafiri", "娜菲芮"),
    ("nami", "娜米"),
    ("nasus", "納瑟斯"),
    ("nautilus", "納帝魯斯"),
    ("neeko", "妮可"),
    ("nidalee", "奈德麗"),
    ("nilah", "淣菈"),
    ("nocturne", "夜曲"),
    ("nunu", "努努和威朗普"),
    ("nunuwillump", "努努和威朗普"),
    ("olaf", "歐拉夫"),
    ("orianna", "奧莉安娜"),
    ("ornn", "鄂爾"),
    ("pantheon", "潘森"),
    ("poppy", "波比"),
    ("pyke", "派克"),
    ("qiyana", "姬亞娜"),
    ("quinn", "葵恩"),
    ("rakan", "銳空"),
    ("rammus", "拉姆斯"),
    ("reksai", "雷珂煞"),
    ("rell", "銳兒"),
    ("renata", "睿娜妲．格萊斯克"),
    ("renataglasc", "睿娜妲．格萊斯克"),
    ("renekton", "雷尼克頓"),
    ("rengar", "雷葛爾"),
    ("riven", "雷玟"),
    ("rumble", "藍寶"),
    ("ryze", "雷茲"),
    ("samira", "煞蜜拉"),
    ("sejuani", "史瓦妮"),
    ("senna", "姍娜"),
    ("seraphine", "瑟菈紛"),
    ("sett", "賽特"),
    ("shaco", "薩科"),
    ("shen", "慎"),
    ("shyvana", "希瓦娜"),
    ("singed", "辛吉德"),
    ("sion", "賽恩"),
    ("sivir", "希維爾"),
    ("skarner", "史加納"),
    ("smolder", "史矛德"),
    ("sona", "索娜"),
    ("soraka", "索拉卡"),
    ("swain", "斯溫"),
    ("sylas", "賽勒斯"),
    ("syndra", "星朵拉"),
    ("tahmkench", "貪啃奇"),
    ("taliyah", "塔莉雅"),
    ("talon", "塔隆"),
    ("taric", "塔里克"),
    ("teemo", "提摩"),
    ("thresh", "瑟雷西"),
    ("tristana", "崔絲塔娜"),
    ("trundle", "特朗德"),
    ("tryndamere", "泰達米爾"),
    ("twistedfate", "逆命"),
    ("twitch", "圖奇"),
    ("udyr", "烏迪爾"),
    ("urgot", "烏爾加特"),
    ("varus", "法洛士"),
    ("vayne", "汎"),
    ("veigar", "維迦"),
    ("velkoz", "威寇茲"),
    ("vex", "薇可絲"),
    ("vi", "菲艾"),
    ("viego", "維爾戈"),
    ("viktor", "維克特"),
    ("vladimir", "弗拉迪米爾"),
    ("volibear", "弗力貝爾"),
    ("warwick", "沃維克"),
    ("wukong", "悟空"),
    ("xayah", "剎雅"),
    ("xerath", "齊勒斯"),
    ("xinzhao", "趙信"),
    ("yasuo", "犽宿"),
    ("yone", "犽凝"),
    ("yorick", "約瑞科"),
    ("yunara", "尤娜拉"),
    ("yuumi", "悠咪"),
    ("zaahen", "薩亨"),
    ("zac", "札克"),
    ("zed", "劫"),
    ("zeri", "婕莉"),
    ("ziggs", "希格斯"),
    ("zilean", "極靈"),
    ("zoe", "柔依"),
    ("zyra", "枷蘿"),
];

static CHAMPION_ZH_TW_MAP: LazyLock<RwLock<HashMap<String, String>>> = LazyLock::new(|| {
    let mut map = HashMap::with_capacity(CHAMPION_ZH_TW_ENTRIES.len());
    for (k, v) in CHAMPION_ZH_TW_ENTRIES {
        map.insert((*k).to_owned(), (*v).to_owned());
    }
    RwLock::new(map)
});

pub fn register_champion_zh_tw(english_name: &str, zh_tw_name: &str) {
    let key = normalize_champion_lookup_key(english_name);
    let clean_zh = zh_tw_name.trim();
    if !key.is_empty() && !clean_zh.is_empty() {
        let mut guard = CHAMPION_ZH_TW_MAP
            .write()
            .unwrap_or_else(|p| p.into_inner());
        guard.insert(key, clean_zh.to_owned());
    }
}

pub fn get_champion_zh_tw_name(english_name: &str) -> Option<String> {
    let key = normalize_champion_lookup_key(english_name);
    if key.is_empty() {
        return None;
    }
    let guard = CHAMPION_ZH_TW_MAP.read().unwrap_or_else(|p| p.into_inner());
    guard.get(&key).cloned()
}

pub fn format_lol_champion_with_zh_tw(english_name: &str) -> String {
    let clean = english_name.trim();
    if clean.is_empty() {
        return String::new();
    }
    match get_champion_zh_tw_name(clean) {
        Some(zh) => format!("{clean} ({zh})"),
        None => clean.to_owned(),
    }
}
