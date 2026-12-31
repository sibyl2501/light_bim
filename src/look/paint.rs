//! 取り込んだ IFC の材料と、画面での仕上げの対応。
//!
//! IFC の色や材料の名前の1組を `Paint` 1つで表す。取り込んだ立体は頂点ごとに `Paint::slot` を持ち、
//! 普通の部材は符号の `Type::paint` で参照する。どちらも素材の表の同じ行を使うので、
//! 仕上げを選び直しても、立体を作り直さずに色だけが変わる。

use crate::doc::FINISHES;
use crate::geometry as g;
use crate::palette::{self, Look, Pattern};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// 立体の中で、ペイントを表す素材の番号の範囲。素材の表の行の番号と同じ。
pub const FIRST: u8 = 128;
/// これ以降は、葉や花に使う。輪郭線を描かず、レンダリングでは葉を1枚ずつ付ける。
pub const LEAVES: u8 = 224;
/// これ以降は、透けて見えるものに使う。画面では、ガラスを別にまとめて描くため。
pub const CLEAR: u8 = 240;

/// 選べる仕上げの番号：0 は無地、1〜41 は FINISHES、50 はコンクリート、100 以降は部品の素材
pub type Choice = u8;
/// 模様のない仕上げと、打放しのコンクリート
pub const PLAIN: Choice = 0;
pub const CONCRETE: Choice = 50;
/// 部品の素材の番号に足す値
const PART: Choice = 100;

/// FINISHES にはないが、取り込んだ材料には選べる仕上げ
const EXTRA: [(Choice, &str); 18] = [
    (PLAIN, "無地（塗装）"), (CONCRETE, "コンクリート"),
    (PART + g::GLASS, "透明ガラス"), (PART + g::FROST, "すりガラス"), (PART + g::TINT, "熱線反射ガラス"), (PART + g::LOWE, "Low-Eガラス"),
    (PART + g::CHROME, "磨いた金属"), (PART + g::MIRROR, "鏡"), (PART + g::CERAMIC, "陶器"), (PART + g::CLOTH, "布"),
    (PART + g::LEAF, "葉"), (PART + g::MAPLE, "紅葉"), (PART + g::BLOSSOM, "花"), (PART + g::PETAL, "花びら"), (PART + g::PLUME, "草の穂"), (PART + g::BARK, "樹皮"), (PART + g::LAMP, "光る面"), (PART + g::WINDOW, "街の窓"),
];

/// その仕上げで使える番号の範囲。描き方の違うものを、番号だけで見分けられるようにする。
pub fn range(c: Choice) -> std::ops::RangeInclusive<u8> {
    if is_glass(c) {
        CLEAR..=u8::MAX
    } else if c >= PART && g::is_leaf(c - PART) {
        LEAVES..=CLEAR - 1
    } else {
        FIRST..=LEAVES - 1
    }
}

/// 選べる仕上げの一覧：(番号, 名前)
pub fn choices() -> impl Iterator<Item = (Choice, &'static str)> {
    EXTRA.into_iter().chain(FINISHES.iter().enumerate().map(|(i, n)| (i as u8 + 1, *n)))
}

/// 取り込んだ材料の1つ
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    /// IFC での名前
    pub name: String,
    pub slot: u8,
    /// IFC に入っていた色
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgb: Option<[u8; 3]>,
    pub choice: Choice,
    /// 表示する色。None なら、仕上げの標準の色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    /// 粗さと金属らしさ。glTF の材料だけが持ち、無地のときに使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rough: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metal: Option<f32>,
    /// 貼る画像。無地のときに使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Images>,
}

/// 材料に貼る画像（asset.rs の Texture）の番号
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Images {
    /// 色と不透明度
    pub base: Option<crate::doc::Id>,
    /// 細かい凹凸
    pub normal: Option<crate::doc::Id>,
    /// 粗さ（緑）と金属らしさ（青）
    pub gloss: Option<crate::doc::Id>,
    /// 不透明度がこれより小さい所を抜く。0 なら抜かず、負なら不透明度の割合だけ見せる。
    pub cut: f32,
}

impl Paint {
    /// 透けて見えるものとして取り込んだか
    pub fn clear(&self) -> bool {
        self.slot >= CLEAR
    }

    /// 画面とレンダリングでの見た目。仕上げを選んでいれば、その質感に色だけを重ねる。
    pub fn look(&self) -> Look {
        let row = match self.choice {
            PLAIN => return Look { rgb: tone(self.tint.or(self.rgb).unwrap_or([170, 170, 168])), rough: self.rough.unwrap_or(0.6), metal: self.metal.unwrap_or(0.0), pattern: Pattern::Plain, joint: [0.0; 2], relief: 0.0 },
            CONCRETE => 17,
            c if c >= PART => palette::of_material(c - PART),
            c => palette::of_finish(c),
        };
        let look = palette::LOOKS[row as usize % palette::LOOKS.len()];
        Look { rgb: self.tint.map_or(look.rgb, tone), ..look }
    }

    /// レンダリングでのガラスの種類：0 透明、1 熱線反射、2 Low-E
    pub fn glass(&self) -> u32 {
        match self.choice.checked_sub(PART) {
            Some(g::TINT) => 1,
            Some(g::LOWE) => 2,
            _ => 0,
        }
    }

    /// ほかの建物にも使う対応を引くときの名前
    fn key(&self) -> String {
        self.name.trim().to_lowercase()
    }
}

fn tone(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| v as f32 / 255.0)
}

/// 仕上げの名前から番号を引く
fn finish(name: &str) -> Choice {
    FINISHES.iter().position(|f| *f == name).map_or(PLAIN, |i| i as u8 + 1)
}

/// 名前に含まれる言葉と、選ぶ仕上げ。上から順に調べ、初めに当てはまったものを使う。
/// 「石こう」と「石」のように、一方がもう一方を含む言葉は、長い方を先に置く。
const RULES: &[(&[&str], &str)] = &[
    (&["断熱", "グラスウール", "ロックウール", "insulation", "glass wool", "mineral wool", "rock wool", "eps", "xps", "urethane", "ウレタン"], "断熱材"),
    (&["防水", "waterproof", "membrane", "シーリング", "sealant"], "吹付け塗装"),
    (&["すりガラス", "型板", "frosted", "satin glass", "obscure"], "すりガラス"),
    (&["熱線", "tinted", "ミラーガラス", "reflective glass"], "熱線反射ガラス"),
    (&["low-e", "low e"], "Low-Eガラス"),
    (&["ガラス", "硝子", "glass", "glas", "glazing", "verre", "vidrio", "polycarbonate", "ポリカ", "acrylic"], "透明ガラス"),
    (&["焼杉", "焼き杉", "charred", "shou sugi"], "焼杉"),
    (&["タイルカーペット", "カーペット", "絨毯", "じゅうたん", "carpet", "rug"], "カーペット"),
    (&["畳", "tatami"], "畳"),
    (&["石こう", "石膏", "せっこう", "gypsum", "plasterboard", "drywall", "gipskarton", "gwb", "ceiling tile", "岩綿吸音", "吸音板", "acoustic"], "石こうボード"),
    (&["壁紙", "クロス", "wallpaper", "wallcovering", "ビニル"], "壁紙 白"),
    (&["ブロック舗装", "インターロッキング", "paver", "paving", "平板舗装"], "ブロック舗装"),
    (&["アスファルトシングル", "asphalt shingle", "スレート", "コロニアル", "slate", "shingle", "schiefer"], "スレート屋根"),
    (&["アスファルト", "asphalt", "bitumen", "tarmac"], "アスファルト"),
    (&["砂利", "砕石", "割栗", "gravel", "ballast", "kies", "crushed"], "砂利"),
    (&["れんが", "レンガ", "煉瓦", "brick", "ziegelmauer", "klinker", "masonry"], "れんが"),
    (&["洋瓦", "スペイン瓦", "terracotta", "clay tile", "spanish"], "洋瓦"),
    (&["瓦", "roof tile", "dachziegel"], "和瓦"),
    (&["芝", "緑化", "草地", "grass", "lawn", "turf", "green roof", "vegetation", "sod"], "緑化"),
    (&["紅葉"], "紅葉"),
    (&["樹皮", "bark"], "樹皮"),
    (&["葉", "植栽", "leaf", "leaves", "foliage", "plant"], "葉"),
    (&["水面", "水盤", "プール", "water", "pool"], "水面"),
    (&["立平", "縦ハゼ", "縦はぜ", "瓦棒", "standing seam", "ガルバリウム"], "立平葺き 濃灰"),
    (&["折板", "波板", "corrugated", "deck plate", "デッキプレート", "trapez"], "折板"),
    (&["金属サイディング", "metal panel", "metal siding", "金属パネル", "metal cladding"], "金属サイディング"),
    (&["サイディング", "siding", "cladding"], "サイディング"),
    (&["コルテン", "耐候性鋼", "corten", "cor-ten", "weathering"], "コルテン鋼"),
    (&["緑青", "patina", "銅板", "copper", "kupfer"], "緑青"),
    (&["ステンレス", "stainless", "sus", "edelstahl"], "ステンレス"),
    (&["クロム", "クローム", "chrome", "polished metal", "金物"], "磨いた金属"),
    (&["亜鉛", "めっき", "メッキ", "galvan", "zinc"], "亜鉛めっき"),
    (&["アルミ", "aluminium", "aluminum", "alu"], "アルミ"),
    (&["鏡", "ミラー", "mirror"], "鏡"),
    (&["陶器", "衛生陶器", "porcelain", "sanitary", "vitreous", "enamel"], "陶器"),
    (&["石灰岩", "ライムストーン", "トラバーチン", "limestone", "travertine", "sandstone", "砂岩"], "石灰岩"),
    (&["大理石", "marble", "marmor"], "大理石"),
    (&["御影", "花崗岩", "granite", "granit", "terrazzo", "テラゾ"], "御影石"),
    (&["石積", "rubble", "fieldstone", "乱積", "石垣", "擁壁石"], "石積み"),
    (&["タイル", "tile", "fliese", "ceramic", "モザイク", "mosaic"], "濃灰タイル"),
    (&["しっくい", "漆喰", "stucco", "plaster", "putz", "render", "珪藻土", "gips"], "しっくい"),
    (&["吹付", "吹き付け", "リシン", "spray"], "吹付け塗装"),
    (&["打放", "打ち放", "fair-faced", "exposed concrete", "sichtbeton", "architectural concrete"], "打放し"),
    (&["コンクリート", "concrete", "beton", "モルタル", "mortar", "cement", "セメント", "screed", "estrich", "rc", "src", "alc", "cmu"], "コンクリート"),
    (&["合板", "plywood", "osb", "mdf", "ベニヤ", "シナ", "ラワン", "particle"], "合板"),
    (&["フローリング", "縁甲板", "羽目板", "板張", "デッキ材", "ウッドデッキ", "flooring", "parquet", "parkett", "decking", "floorboard", "laminate"], "板張り 明"),
    (&["木", "wood", "timber", "lumber", "holz", "bois", "madera", "hardwood", "softwood", "oak", "pine", "cedar", "walnut", "maple", "birch", "beech", "teak", "spruce", "cherry", "larch",
        "杉", "桧", "檜", "ひのき", "ヒノキ", "オーク", "ナラ", "ウォルナット", "チーク", "メープル", "集成材", "製材", "lvl", "clt", "土台", "垂木", "根太"], "木板"),
    (&["布", "ファブリック", "カーテン", "fabric", "textile", "curtain", "cloth", "linen", "leather", "革"], "布"),
    (&["光る面", "発光", "emissive", "light source", "lamp", "bulb", "電球", "luminous"], "光る面"),
    (&["土", "地盤", "soil", "earth", "ground", "terrain", "topography", "sand"], "吹付け塗装"),
    (&["石", "stone", "stein"], "御影石"),
    (&["鉄", "鋼", "スチール", "steel", "stahl", "iron", "塗装", "ペンキ", "paint", "lacquer", "plastic", "樹脂", "pvc", "rubber", "ゴム"], "無地（塗装）"),
    (&["金属", "metal"], "アルミ"),
];

/// 英数字の言葉は、単語の初めだけで比べる。「rc」が「arch」に当たるような間違いを防ぐため。
/// 3文字以下の言葉は、単語の終わりもそろっているときだけ当たりとする。
fn has(name: &str, key: &str) -> bool {
    if !key.is_ascii() {
        return name.contains(key);
    }
    name.match_indices(key).any(|(i, _)| {
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphabetic());
        !letter(name[..i].chars().next_back()) && (key.len() > 3 || !letter(name[i + key.len()..].chars().next()))
    })
}

/// 材料の名前から仕上げを推測する。手がかりのない名前では None。
pub fn guess(name: &str) -> Option<Choice> {
    let n = name.to_lowercase();
    let label = choices().find(|c| c.0 != PLAIN && n == c.1.to_lowercase()).map(|c| c.0);
    label.or_else(|| {
        let hit = RULES.iter().find(|r| r.0.iter().any(|k| has(&n, k)))?.1;
        Some(EXTRA.iter().find(|e| e.1 == hit).map_or_else(|| finish(hit), |e| e.0))
    })
}

/// 透けない仕上げを、透ける素材に選んだときなどに直す
pub fn is_glass(c: Choice) -> bool {
    [g::GLASS, g::TINT, g::LOWE].iter().any(|m| c == PART + m)
}

pub const GLASS: Choice = PART + g::GLASS;
pub const LAMP: Choice = PART + g::LAMP;

// ---- 選び直した対応の保存 ----

/// 1つの材料について、選び直した仕上げと色。色が None なら、仕上げの標準の色。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Rule {
    name: String,
    /// IFC に入っていた色。名前が同じで色の違う材料を見分ける。
    rgb: Option<[u8; 3]>,
    choice: Choice,
    tint: Option<[u8; 3]>,
}

/// ほかの建物の、同じ名前の材料にも使う対応
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Share {
    /// 仕上げだけ。色は、それぞれの IFC のものを使う。
    Finish(Choice),
    /// 仕上げと色
    Whole(Choice, Option<[u8; 3]>),
}

impl Share {
    fn of(p: &Paint, color: bool) -> Share {
        if color { Share::Whole(p.choice, p.tint) } else { Share::Finish(p.choice) }
    }
}

/// 選び直した対応の全体。同じ IFC を開き直したときと、ほかの建物を開いたときに使う。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// IFC のプロジェクトごとの対応。設計を変えて書き出し直した IFC にも引き継ぐ。
    #[serde(default)]
    projects: BTreeMap<String, Vec<Rule>>,
    /// 材料の名前ごとの、ほかの建物にも使う対応
    #[serde(default)]
    shared: BTreeMap<String, Share>,
}

impl Rules {
    /// 前に選んだ対応。ファイルがなければ空。
    pub fn load(file: Option<&Path>) -> Rules {
        file.and_then(|p| std::fs::read(p).ok()).and_then(|b| Self::parse(&b)).unwrap_or_default()
    }

    /// 保存したファイルの中身を読む。前のバージョンの書き方も読める。
    fn parse(b: &[u8]) -> Option<Rules> {
        if let Ok(r) = serde_json::from_slice(b) {
            return Some(r);
        }
        // 前のバージョンは、名前だけで引く対応の一覧を保存し、どの建物にも使っていた
        let old: BTreeMap<String, (Choice, Option<[u8; 3]>)> = serde_json::from_slice(b).ok()?;
        Some(Rules { shared: old.into_iter().map(|(n, (c, t))| (n, Share::Whole(c, t))).collect(), ..Default::default() })
    }

    /// 取り込む材料に当てはめる。この IFC のために選んだものを、ほかの建物から引き継ぐものより優先する。
    pub fn apply(&self, project: &str, p: &mut Paint) {
        let own = self.projects.get(project).and_then(|l| l.iter().find(|r| (&r.name, r.rgb) == (&p.name, p.rgb)));
        if let Some(r) = own {
            (p.choice, p.tint) = (r.choice, r.tint);
        } else if let Some(s) = self.shared.get(&p.key()) {
            match s {
                Share::Finish(c) => p.choice = *c,
                Share::Whole(c, t) => (p.choice, p.tint) = (*c, *t),
            }
        }
    }

    /// 今の仕上げを、ほかの建物にも使うか。使うなら、色も含めるかを返す。
    pub fn shares(&self, p: &Paint) -> Option<bool> {
        let s = self.shared.get(&p.key())?;
        [true, false].into_iter().find(|color| *s == Share::of(p, *color))
    }

    /// 同じプロジェクトの IFC を開き直したときのために、対応を1つ書き加える
    pub fn remember(&mut self, project: &str, p: &Paint) {
        if project.is_empty() {
            return;
        }
        let list = self.projects.entry(project.to_owned()).or_default();
        list.retain(|r| (&r.name, r.rgb) != (&p.name, p.rgb));
        list.push(Rule { name: p.name.clone(), rgb: p.rgb, choice: p.choice, tint: p.tint });
    }

    /// ほかの建物にも使うか（色も含めるか）を決める。None なら使わない。
    pub fn share(&mut self, p: &Paint, color: Option<bool>) {
        match color {
            Some(c) => drop(self.shared.insert(p.key(), Share::of(p, c))),
            None => drop(self.shared.remove(&p.key())),
        }
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(file, serde_json::to_vec_pretty(self)?)
    }
}

// ---- 取り込むときの番号の割り当て ----

/// 色と材料の組に、番号を割り当てる
pub struct Table<'a> {
    rules: &'a Rules,
    /// 取り込む IFC のプロジェクト
    project: &'a str,
    pub list: Vec<Paint>,
    known: HashMap<(String, Option<[u8; 3]>, Choice), usize>,
}

impl<'a> Table<'a> {
    pub fn new(rules: &'a Rules, project: &'a str) -> Self {
        Table { rules, project, list: vec![], known: HashMap::new() }
    }

    /// 一覧での位置。番号が足りなくなったら、最も近い色のものにまとめる。
    pub fn add(&mut self, name: &str, rgb: Option<[u8; 3]>, choice: Choice) -> usize {
        let key = (name.to_owned(), rgb, choice);
        if let Some(i) = self.known.get(&key) {
            return *i;
        }
        // 前に選び直した対応を当てはめてから、番号の範囲を決める
        let mut p = Paint { name: name.into(), slot: 0, rgb, choice, tint: rgb, rough: None, metal: None, images: None };
        self.rules.apply(self.project, &mut p);
        let range = range(p.choice);
        let used = self.list.iter().filter(|p| range.contains(&p.slot)).count();
        let i = if used < range.clone().count() {
            p.slot = range.start() + used as u8;
            self.list.push(p);
            self.list.len() - 1
        } else {
            let far = |o: &Paint| {
                let (a, b) = (o.rgb.unwrap_or([170; 3]), rgb.unwrap_or([170; 3]));
                (0..3).map(|k| (a[k] as i32 - b[k] as i32).pow(2)).sum::<i32>() + if o.choice == p.choice { 0 } else { 20_000 }
            };
            let list = self.list.iter().enumerate().filter(|(_, p)| range.contains(&p.slot));
            list.min_by_key(|(_, p)| far(p)).map_or(0, |(i, _)| i)
        };
        self.known.insert(key, i);
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_matched_to_finishes() {
        let name = |s: &str| guess(s).and_then(|c| choices().find(|x| x.0 == c)).map(|c| c.1);
        for (n, want) in [
            ("面材（焼杉）", "焼杉"), ("Brick, Common", "れんが"), ("Glass Wool Insulation", "断熱材"), ("ガラス - 透明", "透明ガラス"), ("石こうボード 12.5", "石こうボード"),
            ("Concrete, Cast-in-Place gray", "コンクリート"), ("Paint - White", "無地（塗装）"), ("Oak Flooring", "板張り 明"), ("木質-構造材", "木板"), ("コンクリート", "コンクリート"),
            ("RC（ブロック舗装）", "ブロック舗装"), ("面材（緑化）", "緑化"), ("Plasterboard", "石こうボード"), ("Stainless Steel", "ステンレス"), ("鉄筋コンクリート", "コンクリート"), ("RC", "コンクリート"),
            ("大理石", "大理石"), ("Metal - Aluminum", "アルミ"), ("土台", "木板"),
        ] {
            assert_eq!(name(n), Some(want), "{n}");
        }
        // 手がかりのない名前と、別の単語の一部
        for n in ["面材 20", "Archway", "Default", "素材 17", ""] {
            assert_eq!(name(n), None, "{n}");
        }
        // 規則に書いた仕上げが、すべて一覧にある
        assert!(RULES.iter().all(|r| choices().any(|c| c.1 == r.1)));
    }

    #[test]
    fn slots_run_out_gracefully() {
        let r = Rules::default();
        let mut t = Table::new(&r, "");
        let at: Vec<usize> = (0..200u8).map(|i| t.add(&format!("色{i}"), Some([i, 0, 0]), PLAIN)).collect();
        assert_eq!((at[0], at[95], at[199]), (0, 95, 95));
        assert_eq!(t.list[95].slot, LEAVES - 1);
        let glass = t.add("ガラス", None, GLASS);
        assert_eq!((t.list[glass].slot, t.add("ガラス", None, GLASS)), (CLEAR, glass));
        assert_eq!(t.list[glass].look().pattern, Pattern::Glass);
        let leaf = t.add("葉", None, PART + g::LEAF);
        assert!(t.list[leaf].slot == LEAVES && g::is_leaf(LEAVES) && !g::is_leaf(CLEAR) && !t.list[leaf].clear());
        assert_eq!(t.list[5].look().rgb[0], 5.0 / 255.0);
    }

    /// 同じプロジェクトでは名前と元の色で引き継ぎ、ほかの建物には、選んだときだけ引き継ぐ
    #[test]
    fn finishes_are_carried_over_only_where_chosen() {
        let (dark, pale) = ([40, 40, 44], [200, 200, 196]);
        let read = |r: &Rules, project: &str, rgb: [u8; 3]| {
            let mut t = Table::new(r, project);
            let i = t.add("Default", Some(rgb), PLAIN);
            (t.list[i].choice, t.list[i].tint)
        };
        let mut r = Rules::default();
        let mut p = Paint { name: "Default".into(), slot: FIRST, rgb: Some(dark), choice: PLAIN, tint: Some(dark), rough: None, metal: None, images: None };
        (p.choice, p.tint) = (3, Some([1, 2, 3]));
        r.remember("A", &p);
        // 同じ名前でも、元の色が違う材料と、ほかの建物の材料は変わらない
        assert_eq!([read(&r, "A", dark), read(&r, "A", pale), read(&r, "B", dark)], [(3, Some([1, 2, 3])), (PLAIN, Some(pale)), (PLAIN, Some(dark))]);
        assert_eq!(r.shares(&p), None);
        // 仕上げだけを引き継ぐと、色はそれぞれの IFC のまま
        r.share(&p, Some(false));
        assert_eq!((r.shares(&p), read(&r, "B", dark), read(&r, "B", pale)), (Some(false), (3, Some(dark)), (3, Some(pale))));
        r.share(&p, Some(true));
        assert_eq!((r.shares(&p), read(&r, "B", pale)), (Some(true), (3, Some([1, 2, 3]))));
        // 選び直した建物では、引き継いだものより優先する
        r.remember("B", &Paint { choice: CONCRETE, tint: None, rgb: Some(pale), ..p.clone() });
        assert_eq!(read(&r, "B", pale), (CONCRETE, None));
        // 保存して読み直しても同じ。前のバージョンの一覧も読める。
        assert_eq!(Rules::parse(&serde_json::to_vec(&r).unwrap()), Some(r.clone()));
        r.share(&p, None);
        assert_eq!(read(&r, "C", dark), (PLAIN, Some(dark)));
        let old = Rules::parse("{\"default\":[3,null]}".as_bytes()).unwrap();
        assert_eq!(read(&old, "A", dark), (3, None));
        // プロジェクトの分からない建物の変更は、ほかの IFC に影響しない
        let mut none = Rules::default();
        none.remember("", &p);
        assert_eq!(none, Rules::default());
    }
}
