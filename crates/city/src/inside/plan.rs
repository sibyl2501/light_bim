//! 階の用途と、柱で囲まれた1区画の中の設計（家具、間仕切り、照明、部屋）。長さは mm。
//!
//! 区画の中央を原点とし、+y が窓の側、-y が通路の側。区画の幅と奥行きに合わせて並べるので、
//! 同じ用途なら、どの建物のどの階にも同じ設計を使える。

use crate::street::pick;
use light_bim::geometry::{CERAMIC, CLOTH, DARK, DENIM, LINEN, RED, WHITE, WOOD};
use light_bim::parts::Part;
use glam::{DVec2, dvec2};

/// 階か、階の一部の用途
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Use {
    Office,
    /// 専門店の並ぶ商業施設
    Shop,
    /// 百貨店の平場
    Depart,
    /// 家電や雑貨の量販店
    Store,
    Food,
    Hotel,
    Lobby,
    Meeting,
    /// 宴会場と催し物の会場
    Hall,
    /// 映画館と劇場の客席
    Theater,
    Gym,
    School,
    Station,
    Arcade,
    Parking,
    /// 機械室
    Plant,
}

impl Use {
    /// 図面と部屋の名前に使う呼び方
    pub fn label(self) -> &'static str {
        match self {
            Use::Office => "事務室",
            Use::Shop => "店舗",
            Use::Depart => "百貨店 売場",
            Use::Store => "量販店 売場",
            Use::Food => "飲食店",
            Use::Hotel => "客室階",
            Use::Lobby => "ロビー",
            Use::Meeting => "会議室",
            Use::Hall => "ホール",
            Use::Theater => "客席",
            Use::Gym => "フィットネス",
            Use::School => "教室",
            Use::Station => "駅のコンコース",
            Use::Arcade => "アミューズメント",
            Use::Parking => "駐車場",
            Use::Plant => "機械室",
        }
    }

    /// 部屋に分けた残りの部分の名前
    pub fn rest(self) -> &'static str {
        match self {
            Use::Shop | Use::Food => "共用通路",
            Use::Hotel | Use::School => "廊下",
            _ => self.label(),
        }
    }

    /// 天井の高さ。階の高さが足りなければ、梁とダクトの分を引いた高さにする。天井を張らない用途では None。
    pub fn ceiling(self, storey: f64) -> Option<f64> {
        let want = match self {
            Use::Parking | Use::Plant => return None,
            Use::Office | Use::Meeting | Use::School => 2800.0,
            Use::Hotel => 2600.0,
            Use::Food => 3000.0,
            Use::Lobby | Use::Hall | Use::Theater => 5200.0,
            _ => 3400.0,
        };
        Some(f64::min(want, storey - 1250.0).max(2350.0))
    }

    /// 床の仕上げ：名前、仕上げの番号、色、目地
    pub fn floor(self) -> Option<(&'static str, u8, [u8; 3], [f64; 2])> {
        Some(match self {
            Use::Parking | Use::Plant => return None,
            Use::Office | Use::Meeting | Use::School => ("床 タイルカーペット 灰", 18, [122, 126, 132], [500.0, 500.0]),
            Use::Hotel => ("床 カーペット 茶", 18, [142, 122, 104], [0.0; 2]),
            Use::Theater | Use::Hall => ("床 カーペット えんじ", 18, [92, 56, 54], [0.0; 2]),
            Use::Food | Use::Gym => ("床 板張り", 19, [176, 140, 104], [0.0; 2]),
            Use::Lobby | Use::Depart => ("床 大理石 白", 30, [226, 220, 210], [900.0, 900.0]),
            Use::Arcade => ("床 カーペット 紺", 18, [58, 62, 92], [0.0; 2]),
            Use::Shop | Use::Store | Use::Station => ("床 磁器タイル", 31, [200, 196, 188], [600.0, 600.0]),
        })
    }

    /// 夜に照明のついている区画の割合。floor は、階ごとに決まる 0〜1 の値。
    pub fn lit(self, floor: f64) -> f64 {
        match self {
            Use::Office | Use::Meeting | Use::School => 0.18 + 0.62 * floor,
            Use::Hotel => 0.55,
            Use::Plant => 0.05,
            Use::Parking => 0.5,
            _ => 0.95,
        }
    }
}

/// 仕上表に書く、床、幅木、壁、天井の仕上げ
pub fn trim(name: &str) -> [String; 4] {
    let has = |list: &[&str]| list.iter().any(|n| name.starts_with(n));
    let list = if has(&["事務室", "会議室", "教室"]) {
        ["OAフロア タイルカーペット", "ビニル幅木 H60", "石こうボード EP", "岩綿吸音板"]
    } else if has(&["客室", "廊下"]) {
        ["カーペット", "木製幅木 H80", "ビニルクロス", "石こうボード EP"]
    } else if has(&["浴室", "女子便所", "男子便所"]) {
        ["磁器タイル", "－", "磁器タイル", "けい酸カルシウム板 VP"]
    } else if has(&["店舗", "共用通路", "量販店", "駅の"]) {
        ["磁器タイル 600角", "ステンレス H100", "石こうボード EP", "石こうボード EP"]
    } else if has(&["百貨店", "ロビー", "エレベーターホール"]) {
        ["大理石 本磨き", "大理石 H100", "大理石", "石こうボード EP"]
    } else if has(&["飲食店", "フィットネス"]) {
        ["複合フローリング", "木製幅木 H60", "石こうボード EP", "石こうボード EP"]
    } else if has(&["厨房", "リネン庫"]) {
        ["防滑塗床", "塗床立ち上げ H300", "ステンレス板", "けい酸カルシウム板 VP"]
    } else if has(&["ホール", "客席", "アミューズメント"]) {
        ["カーペット", "木製幅木 H100", "有孔板", "石こうボード EP"]
    } else {
        ["コンクリート金ごて 防じん塗料", "－", "コンクリート打放し", "直天井"]
    };
    list.map(String::from)
}

/// 置く物の種類。名前、部品、寸法（なければ標準）、棟ごとのファイルでの色、まとめて描くときの主な部分の素材。
pub struct Kind {
    pub name: &'static str,
    pub part: Part,
    pub size: Option<[f64; 3]>,
    pub tint: Option<[u8; 3]>,
    pub mat: u8,
}

/// 家具の一覧から、番号（K）と、部品・寸法・色の表（KINDS）を一緒に作る。別々に書くと、順番がずれるため。
// Rust の文法：マクロの読み方は、geometry.rs の materials! の説明を参照
macro_rules! kinds {
    ($($id:ident: $name:literal, $part:ident, $size:expr, $tint:expr, $mat:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum K { $($id),* }
        #[cfg(test)]
        pub const ALL: &[K] = &[$(K::$id),*];
        pub const KINDS: &[Kind] = &[$(Kind { name: $name, part: Part::$part, size: $size, tint: $tint, mat: $mat }),*];
    };
}

kinds! {
    Desk: "内装 事務机 幅1200", OaDesk, Some([1200.0, 700.0, 1180.0]), None, WHITE;
    OfficeChair: "内装 事務椅子", OfficeChair, None, Some([52, 56, 64]), DARK;
    MeetingTable: "内装 会議テーブル", MeetingTable, Some([3200.0, 1200.0, 720.0]), Some([196, 176, 150]), WOOD;
    Monitor: "内装 大型モニター", Monitor, None, None, DARK;
    Copier: "内装 複合機", Copier, None, None, WHITE;
    Plant: "内装 観葉植物", PotPlant, None, None, CERAMIC;
    CafeTable: "内装 丸テーブル", CafeTable, None, Some([206, 188, 160]), WOOD;
    RoundTable: "内装 宴会の丸テーブル", CafeTable, Some([1800.0, 1800.0, 720.0]), Some([240, 238, 232]), LINEN;
    Chair: "内装 椅子", DiningChair, None, Some([92, 72, 58]), DARK;
    Stool: "内装 スツール", Stool, None, Some([70, 72, 76]), DARK;
    Table: "内装 食卓 4人", Table, Some([1200.0, 750.0, 720.0]), Some([150, 108, 74]), WOOD;
    Dish: "内装 食卓の上の物", Dish, Some([900.0, 600.0, 320.0]), None, WHITE;
    Banquette: "内装 壁付けの長椅子", Banquette, None, Some([124, 62, 48]), CLOTH;
    Range: "内装 厨房の調理台", Range, None, None, WHITE;
    Fridge: "内装 冷蔵庫", Fridge, None, None, WHITE;
    Counter: "内装 カウンター", Counter, Some([2400.0, 700.0, 1050.0]), None, WOOD;
    Gondola: "内装 陳列棚 両面", Gondola, None, Some([232, 232, 228]), WHITE;
    WallShelf: "内装 陳列棚 壁付け", WallShelf, None, Some([232, 232, 228]), WHITE;
    Rack: "内装 ハンガーラック", Rack, None, None, WHITE;
    Showcase: "内装 ガラスの陳列ケース", Showcase, None, Some([238, 236, 230]), WHITE;
    DisplayTable: "内装 陳列台", DisplayTable, None, Some([178, 142, 104]), WOOD;
    Register: "内装 レジカウンター", Register, None, Some([196, 170, 138]), WOOD;
    Mannequin: "内装 マネキン", Mannequin, None, Some([172, 74, 66]), DENIM;
    Chilled: "内装 冷蔵ケース", Chilled, None, None, WHITE;
    TvTable: "内装 展示用のテレビ", TvBoard, Some([1600.0, 450.0, 1350.0]), Some([60, 60, 64]), DARK;
    Bed: "内装 ベッド 幅1200", Bed, Some([1200.0, 2050.0, 900.0]), Some([150, 132, 112]), CLOTH;
    NightTable: "内装 ナイトテーブル", NightTable, None, Some([112, 80, 56]), WOOD;
    WriteDesk: "内装 客室の机", Desk, Some([1300.0, 550.0, 720.0]), Some([126, 90, 62]), WOOD;
    Tv: "内装 客室のテレビ", TvBoard, Some([1300.0, 380.0, 1200.0]), Some([126, 90, 62]), WOOD;
    Armchair: "内装 ひとり掛け", Armchair, None, Some([118, 122, 116]), DENIM;
    Bath: "内装 浴槽", Bath, None, None, CERAMIC;
    Toilet: "内装 洋式便器", Toilet, None, None, CERAMIC;
    WashStand: "内装 洗面台", WashStand, None, None, WHITE;
    Curtain: "内装 カーテン", Curtain, Some([1500.0, 120.0, 2350.0]), Some([222, 216, 204]), LINEN;
    Sofa: "内装 ソファ", Sofa, None, Some([122, 112, 100]), CLOTH;
    LowTable: "内装 低い机", Table, Some([1100.0, 600.0, 400.0]), Some([112, 84, 60]), WOOD;
    Reception: "内装 受付カウンター", Counter, Some([4200.0, 800.0, 1050.0]), Some([150, 116, 84]), WOOD;
    Signage: "内装 案内板", Signage, None, None, DARK;
    Theater: "内装 劇場の椅子 5連", Theater, None, Some([104, 40, 44]), DENIM;
    Treadmill: "内装 ランニングマシン", Treadmill, None, None, DARK;
    Bench: "内装 ベンチ", Bench, None, None, WOOD;
    SchoolDesk: "内装 長机", Table, Some([1800.0, 450.0, 720.0]), Some([214, 200, 176]), WOOD;
    FareGate: "内装 自動改札機", FareGate, None, None, WHITE;
    TicketMachine: "内装 券売機", TicketMachine, None, None, WHITE;
    Waiting: "内装 待合の椅子", Waiting, None, Some([64, 92, 128]), DENIM;
    Vending: "内装 自動販売機", Vending, None, None, WHITE;
    Arcade: "内装 ゲーム機", Arcade, None, Some([198, 52, 88]), RED;
    Car: "内装 乗用車 白", Car, None, Some([232, 232, 230]), WHITE;
    Van: "内装 ワゴン車 黒", Van, None, Some([40, 42, 46]), DARK;
    Cubicle: "内装 キュービクル", Cubicle, None, None, WHITE;
    Tank: "内装 受水槽", Tank, None, None, WHITE;
    LiftDoor: "エレベーター 乗場の扉", LiftDoor, None, None, WHITE;
    Lift: "エレベーター かご", Elevator, Some([2000.0, 1700.0, 2400.0]), None, WHITE;
    ExitSign: "誘導灯", ExitSign, None, None, WHITE;
    Booth: "内装 トイレブース", Booth, None, None, WHITE;
    Urinal: "内装 小便器", Urinal, None, None, CERAMIC;
    WashCounter: "内装 洗面カウンター", WashCounter, Some([1800.0, 550.0, 850.0]), None, WHITE;
    Condenser: "内装 空調の室外機", Condenser, Some([1800.0, 900.0, 1700.0]), None, WHITE;
}

impl K {
    pub fn info(self) -> &'static Kind {
        &KINDS[self as usize]
    }
    pub fn size(self) -> [f64; 3] {
        self.info().size.unwrap_or(self.info().part.info().size)
    }
}

/// 照明の器具
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lamp {
    Line,
    Panel,
    Down,
    Spots,
    /// 食卓の上に下げるペンダント
    Pendant,
    Chandelier,
}

/// 間仕切り。door は、始点から扉の中心までの距離。
#[derive(Clone, Copy, Debug)]
pub struct Screenwall {
    pub a: DVec2,
    pub b: DVec2,
    pub glass: bool,
    pub door: Option<f64>,
}

/// 1区画の設計
#[derive(Default, Debug)]
pub struct Kit {
    /// 種類、位置、床からの高さ、角度（度）
    pub pieces: Vec<(K, DVec2, f64, f64)>,
    pub walls: Vec<Screenwall>,
    /// 器具、位置、角度、電球色か
    pub lamps: Vec<(Lamp, DVec2, f64, bool)>,
    /// 部屋の名前と範囲
    pub rooms: Vec<(&'static str, DVec2, DVec2)>,
    pub people: Vec<DVec2>,
}

/// 柱型を避けて、区画の縁から空ける幅
const GAP: f64 = 650.0;

impl Kit {
    fn put(&mut self, k: K, x: f64, y: f64, angle: f64) {
        self.pieces.push((k, dvec2(x, y), 0.0, angle));
    }
    fn wall(&mut self, a: (f64, f64), b: (f64, f64), glass: bool, door: Option<f64>) {
        self.walls.push(Screenwall { a: a.into(), b: b.into(), glass, door });
    }
    /// 間隔 gap 以下になるように、幅 w と奥行き d の範囲に照明を並べる
    fn grid(&mut self, l: Lamp, w: f64, d: f64, gap: (f64, f64), warm: bool) {
        for x in along(w, gap.0) {
            for y in along(d, gap.1) {
                self.lamps.push((l, dvec2(x, y), 0.0, warm));
            }
        }
    }
    /// 机と、それを囲む椅子
    fn dine(&mut self, x: f64, y: f64, k: K) {
        self.put(k, x, y, 0.0);
        match k {
            K::Table => {
                self.pieces.push((K::Dish, dvec2(x, y), 720.0, 0.0));
                for i in [-300.0, 300.0] {
                    self.put(K::Chair, x + i, y - 640.0, 180.0);
                    self.put(K::Chair, x + i, y + 640.0, 0.0);
                }
            }
            _ => {
                self.put(K::Chair, x - 640.0, y, 90.0);
                self.put(K::Chair, x + 640.0, y, -90.0);
            }
        }
    }
}

/// 長さ len を gap 以下の間隔に等分した、それぞれの中央の位置（中央が 0）
fn along(len: f64, gap: f64) -> Vec<f64> {
    let n = (len / gap).ceil().max(1.0);
    (0..n as usize).map(|i| ((i as f64 + 0.5) / n - 0.5) * len).collect()
}

/// 幅 size の物を、間に gap 以上空けて並べられるだけ並べた位置
fn rows(len: f64, size: f64, gap: f64) -> Vec<f64> {
    let n = ((len + gap) / (size + gap)).floor();
    let step = if n > 1.0 { (len - size) / (n - 1.0) } else { 0.0 };
    // 詰めすぎず、広く空きすぎもしないように、間隔に上限を付けて中央に寄せる
    let step = step.min(size + gap * 1.6);
    (0..n.max(0.0) as usize).map(|i| (i as f64 - (n - 1.0) / 2.0) * step).collect()
}

/// 用途 u の、幅 w、奥行き d の区画を設計する。out は窓に面しているか、core はエレベーターなどのコアに接しているか、
/// n は区画ごとに変わる番号。
pub fn design(u: Use, w: f64, d: f64, out: bool, core: bool, n: usize) -> Kit {
    let mut k = Kit::default();
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    if iw < 900.0 || id < 900.0 {
        return k;
    }
    let washed = !matches!(u, Use::Hotel | Use::Parking | Use::Plant | Use::Lobby);
    if core && washed && n % 6 == 2 && iw > 4600.0 && id > 3000.0 {
        toilets(&mut k, w, d);
        return k;
    }
    match u {
        Use::Office => office(&mut k, w, d, core, n),
        Use::Meeting => {
            meeting(&mut k, w, d);
            k.grid(Lamp::Line, iw, id, (2400.0, 2000.0), false);
        }
        Use::Shop | Use::Depart | Use::Store => shop(&mut k, u, w, d, out, n),
        Use::Food => food(&mut k, w, d, out, n),
        Use::Hotel => hotel(&mut k, w, d, out, n),
        Use::Lobby => lobby(&mut k, w, d, n),
        Use::Hall => hall(&mut k, w, d),
        Use::Theater => {
            // どの区画でも同じ向きに座れるように、呼び出す側で向きをそろえる
            for y in rows(d - 300.0, 750.0, 250.0) {
                for x in rows(iw + 400.0, 2600.0, 0.0) {
                    k.put(K::Theater, x, y, 180.0);
                }
            }
            k.grid(Lamp::Down, w, d, (3000.0, 3000.0), true);
        }
        Use::Gym => gym(&mut k, iw, id, n),
        Use::School => school(&mut k, w, d),
        Use::Station => station(&mut k, iw, id, n),
        Use::Arcade => {
            for y in rows(id, 1800.0, 1400.0) {
                for x in rows(iw, 700.0, 120.0) {
                    k.put(K::Arcade, x, y - 455.0, 0.0);
                    k.put(K::Arcade, x, y + 455.0, 180.0);
                }
            }
            k.people.push(dvec2(iw * 0.2, -id * 0.45));
            k.grid(Lamp::Down, w, d, (2400.0, 2400.0), false);
        }
        Use::Parking => {
            for (i, x) in rows(w - 700.0, 2300.0, 300.0).into_iter().enumerate() {
                if d > 5200.0 && pick(n * 7 + i, 203) < 0.7 {
                    k.put(if pick(n * 7 + i, 204) < 0.7 { K::Car } else { K::Van }, x, d / 2.0 - 2750.0, if i % 2 == 0 { 0.0 } else { 180.0 });
                }
            }
            k.grid(Lamp::Line, iw, id, (4800.0, 4800.0), false);
        }
        Use::Plant => {
            let kind = [K::Cubicle, K::Tank, K::Condenser][n % 3];
            let s = kind.size();
            for y in rows(id, s[1], 1300.0) {
                for x in rows(iw, s[0], 700.0) {
                    k.put(kind, x, y, 0.0);
                }
            }
            k.grid(Lamp::Line, iw, id, (4800.0, 4800.0), false);
        }
    }
    k
}

/// ロビー：受付、観葉植物、向かい合わせのソファのどれか
fn lobby(k: &mut Kit, w: f64, d: f64, n: usize) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    match n % 3 {
        0 if iw > 4300.0 => {
            k.put(K::Reception, 0.0, id * 0.18, 0.0);
            k.put(K::Plant, iw / 2.0 - 300.0, id / 2.0 - 300.0, 0.0);
            k.put(K::Signage, -iw / 2.0 + 400.0, -id / 2.0 + 300.0, 0.0);
        }
        1 => k.put(K::Plant, -iw / 2.0 + 300.0, id / 2.0 - 300.0, 0.0),
        _ => {
            for x in rows(iw, 2300.0, 900.0) {
                for y in rows(id, 2900.0, 900.0) {
                    k.put(K::Sofa, x, y + 1000.0, 0.0);
                    k.put(K::Sofa, x, y - 1000.0, 180.0);
                    k.put(K::LowTable, x, y, 0.0);
                }
            }
        }
    }
    k.people.extend([dvec2(iw * 0.3, -id * 0.42), dvec2(-iw * 0.2, -id * 0.46)]);
    k.grid(Lamp::Panel, w, d, (2800.0, 2800.0), true);
}

/// 宴会場：円卓と椅子、シャンデリア
fn hall(k: &mut Kit, w: f64, d: f64) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    for x in rows(iw, 2900.0, 500.0) {
        for y in rows(id, 2900.0, 500.0) {
            k.put(K::RoundTable, x, y, 0.0);
            for i in 0..8 {
                let a = i as f64 / 8.0 * std::f64::consts::TAU;
                k.put(K::Chair, x + a.cos() * 1200.0, y + a.sin() * 1200.0, a.to_degrees() - 90.0);
            }
        }
    }
    k.lamps.push((Lamp::Chandelier, DVec2::ZERO, 0.0, true));
    k.grid(Lamp::Down, w, d, (2400.0, 2400.0), true);
}

/// 運動施設：ベンチか、走る機械の列
fn gym(k: &mut Kit, iw: f64, id: f64, n: usize) {
    if n % 3 == 2 {
        for y in rows(id, 450.0, 1300.0) {
            for x in rows(iw, 1600.0, 900.0) {
                k.put(K::Bench, x, y, 0.0);
            }
        }
    } else {
        for y in rows(id, 2000.0, 1300.0) {
            for x in rows(iw, 850.0, 450.0) {
                k.put(K::Treadmill, x, y, 0.0);
            }
        }
    }
    k.grid(Lamp::Line, iw, id, (2400.0, 2400.0), false);
}

/// 教室：同じ向きの机と、廊下との間の壁
fn school(k: &mut Kit, w: f64, d: f64) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    for y in rows(id, 1100.0, 200.0) {
        for x in rows(iw, 1800.0, 700.0) {
            k.put(K::SchoolDesk, x, y + 300.0, 0.0);
            k.put(K::Chair, x - 420.0, y - 230.0, 180.0);
            k.put(K::Chair, x + 420.0, y - 230.0, 180.0);
        }
    }
    k.wall((-w / 2.0, -d / 2.0), (-w / 2.0, d / 2.0), false, None);
    k.wall((-w / 2.0, -d / 2.0), (w / 2.0, -d / 2.0), false, Some(1200.0));
    k.rooms.push(("教室", dvec2(-w / 2.0, -d / 2.0), dvec2(w / 2.0, d / 2.0)));
    k.grid(Lamp::Line, iw, id, (2400.0, 2200.0), false);
}

/// 駅：改札、券売機、待合の椅子のどれかと、行き交う人
fn station(k: &mut Kit, iw: f64, id: f64, n: usize) {
    if n % 4 == 0 {
        for x in rows(iw, 280.0, 620.0) {
            k.put(K::FareGate, x, 0.0, 0.0);
        }
    } else if n % 4 == 1 {
        for x in rows(iw, 900.0, 60.0) {
            k.put(K::TicketMachine, x, 350.0, 0.0);
            k.put(K::TicketMachine, x, 1080.0, 180.0);
        }
    } else {
        for x in rows(iw, 2200.0, 700.0) {
            k.put(K::Waiting, x, 320.0, 0.0);
            k.put(K::Waiting, x, -320.0, 180.0);
        }
        k.put(K::Signage, 0.0, id / 2.0 - 300.0, 0.0);
    }
    k.people.extend((0..5).map(|i| dvec2((pick(n + i, 201) - 0.5) * iw, (pick(n + i, 202) - 0.5) * 700.0 - id * 0.36)));
    k.grid(Lamp::Line, iw, id, (2600.0, 2600.0), false);
}

/// 事務室：向かい合わせの机の島。コアに接する区画は、会議室か共用の場所にする。
fn office(k: &mut Kit, w: f64, d: f64, core: bool, n: usize) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    if core && n % 3 == 0 && iw > 3300.0 && id > 2600.0 {
        meeting(k, w, d);
    } else if core && n % 3 == 1 {
        for x in rows(iw * 0.5, 700.0, 300.0) {
            k.put(K::Copier, x - iw * 0.25, id / 2.0 - 350.0, 0.0);
        }
        for x in rows(iw * 0.45, 1000.0, 20.0) {
            k.put(K::Vending, x + iw * 0.25, id / 2.0 - 400.0, 0.0);
        }
        for x in rows(iw, 2000.0, 600.0) {
            if id > 3600.0 {
                k.dine(x, -id * 0.2, K::CafeTable);
            }
        }
        k.put(K::Plant, -iw / 2.0 + 300.0, -id / 2.0 + 300.0, 0.0);
    } else {
        for y in rows(id, 3100.0, 500.0) {
            let list = rows(iw - 900.0, 1200.0, 0.0);
            for (i, x) in list.iter().enumerate() {
                k.put(K::Desk, *x, y - 350.0, 0.0);
                k.put(K::Desk, *x, y + 350.0, 180.0);
                // 椅子の向きを少しずつ変え、いくつかは引いた位置に置く
                let turn = |j: usize| ((pick(n * 53 + i * 7 + j, 211) - 0.5) * 6.0).round() * 12.0;
                let back = |j: usize| (pick(n * 53 + i * 7 + j, 212) * 3.0).floor() * 90.0;
                k.put(K::OfficeChair, *x, y - 1080.0 - back(0), 180.0 + turn(0));
                k.put(K::OfficeChair, *x, y + 1080.0 + back(1), turn(1));
            }
        }
    }
    k.grid(Lamp::Line, iw, id, (1800.0, 2300.0), false);
}

/// 男女に分かれたトイレ。奥にブースを並べる。
fn toilets(k: &mut Kit, w: f64, d: f64) {
    let (h, back) = (w / 2.0, d / 2.0 - 120.0);
    k.wall((-h, -d / 2.0 + 100.0), (h, -d / 2.0 + 100.0), false, Some(700.0));
    for x in [-h, 0.0, h] {
        k.wall((x, -d / 2.0 + 100.0), (x, d / 2.0), false, None);
    }
    k.wall((-h, d / 2.0), (h, d / 2.0), false, None);
    for x in rows(h - 300.0, 950.0, 0.0) {
        k.put(K::Booth, x - h / 2.0, back - 750.0, 0.0);
    }
    // 男性用は、半分を小便器にする
    let men = rows((h - 300.0) * 0.5, 950.0, 0.0);
    for x in &men {
        k.put(K::Booth, x + h * 0.27, back - 750.0, 0.0);
    }
    for x in rows((h - 300.0) * 0.42, 400.0, 250.0) {
        k.put(K::Urinal, x + h * 0.76, back - 200.0, 0.0);
    }
    for s in [-0.42, 0.62] {
        k.put(K::WashCounter, s * h, -d / 2.0 + 480.0, 180.0);
    }
    k.rooms.push(("女子便所", dvec2(-h, -d / 2.0 + 100.0), dvec2(0.0, d / 2.0)));
    k.rooms.push(("男子便所", dvec2(0.0, -d / 2.0 + 100.0), dvec2(h, d / 2.0)));
    k.grid(Lamp::Down, w - 600.0, d - 600.0, (1500.0, 1800.0), false);
}

/// ガラスで仕切った会議室
fn meeting(k: &mut Kit, w: f64, d: f64) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    for (i, x) in rows(iw, 3900.0, 500.0).into_iter().enumerate() {
        for y in rows(id, 3300.0, 700.0) {
            k.put(K::MeetingTable, x, y, 0.0);
            for j in [-1050.0, -350.0, 350.0, 1050.0] {
                k.put(K::OfficeChair, x + j, y - 960.0, 180.0);
                k.put(K::OfficeChair, x + j, y + 960.0, 0.0);
            }
        }
        if i > 0 {
            let e = x - 2200.0;
            k.wall((e, -d / 2.0), (e, d / 2.0), false, None);
        }
    }
    if id > 4200.0 {
        k.put(K::Monitor, 0.0, id / 2.0 - 100.0, 0.0);
    }
    k.wall((-w / 2.0, -d / 2.0 + 100.0), (w / 2.0, -d / 2.0 + 100.0), true, Some(w * 0.2));
    k.wall((-w / 2.0, -d / 2.0 + 100.0), (-w / 2.0, d / 2.0), false, None);
    k.wall((w / 2.0, -d / 2.0 + 100.0), (w / 2.0, d / 2.0), false, None);
    k.rooms.push(("会議室", dvec2(-w / 2.0, -d / 2.0 + 100.0), dvec2(w / 2.0, d / 2.0)));
}

/// 売場
fn shop(k: &mut Kit, u: Use, w: f64, d: f64, out: bool, n: usize) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    let islands = |k: &mut Kit, kind: K, deep: f64, id: f64, y0: f64| {
        let s = kind.size();
        for y in rows(id, s[1] * deep, 1200.0) {
            for x in rows(iw, s[0], if kind == K::Gondola { 0.0 } else { 700.0 }) {
                if deep > 1.0 {
                    k.put(kind, x, y + y0 - s[1] / 2.0, 0.0);
                    k.put(kind, x, y + y0 + s[1] / 2.0, 180.0);
                } else {
                    k.put(kind, x, y + y0, 0.0);
                }
            }
        }
    };
    let kind = n % 4;
    match u {
        Use::Store => match kind {
            0 => islands(k, K::TvTable, 2.0, id, 0.0),
            1 => islands(k, K::DisplayTable, 1.0, id, 0.0),
            2 => {
                islands(k, K::Gondola, 1.0, id * 0.6, -id * 0.2);
                for x in rows(iw, 2400.0, 0.0) {
                    k.put(K::Chilled, x, id / 2.0 - 450.0, 0.0);
                }
            }
            _ => islands(k, K::Gondola, 1.0, id, 0.0),
        },
        Use::Depart => match kind {
            0 | 1 => islands(k, K::Showcase, 2.0, id, 0.0),
            2 => {
                islands(k, K::Rack, 1.0, id * 0.6, -id * 0.2);
                islands(k, K::DisplayTable, 1.0, id * 0.35, id * 0.3);
            }
            _ => islands(k, K::DisplayTable, 1.0, id, 0.0),
        },
        _ => {
            // 専門店：奥（窓の側）に壁付けの棚とレジ、手前に陳列台とマネキン
            for x in rows(iw, 1800.0, 0.0) {
                k.put(if kind == 1 { K::Rack } else { K::WallShelf }, x, id / 2.0 - 230.0, 0.0);
            }
            if id > 3200.0 {
                k.put(K::Register, iw / 2.0 - 900.0, id / 2.0 - 1600.0, 0.0);
                let deep = id - 2600.0;
                islands(k, [K::Rack, K::DisplayTable, K::Gondola, K::Showcase][kind], 1.0, deep, -id / 2.0 + deep / 2.0 + 500.0);
                for i in 0..2 {
                    k.put(K::Mannequin, -iw / 2.0 + 300.0 + 600.0 * i as f64, -id / 2.0 + 180.0, 0.0);
                }
            }
            if out && d > 4500.0 {
                // 隣の店との境の壁。通路の側はあけておく。
                k.wall((-w / 2.0, -d / 2.0 + 300.0), (-w / 2.0, d / 2.0), false, None);
                k.wall((w / 2.0, -d / 2.0 + 300.0), (w / 2.0, d / 2.0), false, None);
                k.rooms.push(("店舗", dvec2(-w / 2.0, -d / 2.0 + 300.0), dvec2(w / 2.0, d / 2.0)));
            }
        }
    }
    k.people.extend((0..2).filter(|i| pick(n * 3 + i, 205) < 0.7).map(|i| dvec2((pick(n * 3 + i, 206) - 0.5) * iw, -d / 2.0 + 250.0)));
    k.grid(if u == Use::Shop { Lamp::Spots } else { Lamp::Panel }, iw + 400.0, id + 400.0, if u == Use::Shop { (2200.0, 1900.0) } else { (2400.0, 2400.0) }, u != Use::Store && kind != 3);
}

/// 飲食店。窓に面した区画は客席、ほかは厨房とカウンター。
fn food(k: &mut Kit, w: f64, d: f64, out: bool, n: usize) {
    let (iw, id) = (w - GAP * 2.0, d - GAP * 2.0);
    if !out && n % 2 == 0 && id > 4200.0 && iw > 2600.0 {
        for x in rows(iw, 1800.0, 0.0) {
            k.put(K::Range, x, id / 2.0 - 400.0, 0.0);
        }
        for x in rows(iw, 2400.0, 0.0) {
            k.put(K::Counter, x, -id / 2.0 + 1500.0, 180.0);
        }
        for x in rows(iw, 380.0, 320.0) {
            k.put(K::Stool, x, -id / 2.0 + 800.0, 0.0);
        }
        k.put(K::Fridge, iw / 2.0 - 325.0, id / 2.0 - 1400.0, -90.0);
        k.wall((-w / 2.0, d / 2.0), (w / 2.0, d / 2.0), false, None);
        k.rooms.push(("厨房", dvec2(-w / 2.0, -d / 2.0 + 2200.0), dvec2(w / 2.0, d / 2.0)));
        k.grid(Lamp::Down, iw, id, (1800.0, 1800.0), true);
        return;
    }
    // 片側の壁に沿った長椅子の席と、4人掛けの席
    let wall = iw > 4200.0 && n % 3 != 0;
    let (room, x0) = if wall { (iw - 2100.0, 1050.0) } else { (iw, 0.0) };
    for y in rows(id, 1900.0, 350.0) {
        for x in rows(room, 1250.0, 550.0) {
            k.dine(x + x0, y, K::Table);
            k.lamps.push((Lamp::Pendant, dvec2(x + x0, y), 0.0, true));
        }
        if wall {
            let x = -iw / 2.0;
            k.put(K::Banquette, x + 300.0, y, 90.0);
            k.put(K::CafeTable, x + 1000.0, y, 0.0);
            k.put(K::Chair, x + 1650.0, y, -90.0);
        }
    }
    if out && d > 4500.0 {
        k.wall((-w / 2.0, -d / 2.0 + 300.0), (-w / 2.0, d / 2.0), false, None);
        k.wall((w / 2.0, -d / 2.0 + 300.0), (w / 2.0, d / 2.0), false, None);
        k.rooms.push(("飲食店", dvec2(-w / 2.0, -d / 2.0 + 300.0), dvec2(w / 2.0, d / 2.0)));
    }
    k.grid(Lamp::Down, w, d, (2600.0, 2600.0), true);
}

/// 客室。通路の側に水まわり、窓の側にベッドを置く。窓に面しない区画には、部屋を作らない。
fn hotel(k: &mut Kit, w: f64, d: f64, out: bool, n: usize) {
    if !out && w > 4200.0 && d > 4200.0 {
        // 窓のない所は、リネン庫などの裏方の部屋にし、四方に廊下を残す
        let (x, y) = (w / 2.0 - 750.0, d / 2.0 - 750.0);
        k.wall((-x, -y), (x, -y), false, Some(x));
        k.wall((x, -y), (x, y), false, None);
        k.wall((x, y), (-x, y), false, None);
        k.wall((-x, y), (-x, -y), false, None);
        for v in rows(y * 2.0 - 1600.0, 900.0, 1100.0) {
            for u in rows(x * 2.0 - 400.0, 1800.0, 0.0) {
                k.put(K::Gondola, u, v + 600.0, 0.0);
            }
        }
        k.rooms.push(("リネン庫", dvec2(-x, -y), dvec2(x, y)));
        k.grid(Lamp::Down, x * 2.0 - 900.0, y * 2.0 - 900.0, (2600.0, 2600.0), true);
        return;
    }
    if !out || d < 5200.0 {
        k.grid(Lamp::Down, w, d, (3200.0, 3200.0), true);
        return;
    }
    // 奥行きに余裕があれば、通路の分を空ける
    let foot = -d / 2.0 + if d > 7200.0 { 1500.0 } else { 0.0 };
    let count = (w / 4000.0).round().max(1.0);
    let wide = w / count;
    if wide < 3000.0 {
        return;
    }
    k.wall((-w / 2.0, foot), (-w / 2.0, d / 2.0), false, None);
    for i in 0..count as usize {
        // 隣の部屋とは左右を逆にして、水まわりを背中合わせにする
        let c = -w / 2.0 + wide * (i as f64 + 0.5);
        let m = if (i + n) % 2 == 0 { 1.0 } else { -1.0 };
        let at = |x: f64| c + m * x;
        let h = wide / 2.0;
        let turn = |a: f64| if m > 0.0 { a } else { -a };
        k.wall((c + h, foot), (c + h, d / 2.0), false, None);
        k.wall((c - h, foot), (c + h, foot), false, Some(if m > 0.0 { wide - 650.0 } else { 650.0 }));
        // 水まわり
        let (bx, by) = (-h + 1950.0, foot + 2350.0);
        k.wall((at(bx), foot), (at(bx), by), false, Some(1500.0));
        k.wall((at(-h), by), (at(bx), by), false, None);
        k.put(K::Bath, at(-h + 950.0), by - 480.0, 0.0);
        k.put(K::Toilet, at(-h + 480.0), foot + 480.0, turn(90.0));
        k.put(K::WashStand, at(-h + 1250.0), foot + 350.0, 180.0);
        // ベッド2台を、頭を壁に付けて並べる
        let y = |t: f64| by + t;
        for t in [800.0, 2450.0] {
            if y(t) + 650.0 < d / 2.0 - 200.0 {
                k.put(K::Bed, at(-h + 1100.0), y(t), turn(90.0));
            }
        }
        k.put(K::NightTable, at(-h + 260.0), y(1625.0), turn(90.0));
        k.put(K::Tv, at(h - 260.0), y(700.0), turn(-90.0));
        k.put(K::WriteDesk, at(h - 340.0), y(2100.0), turn(-90.0));
        k.put(K::Chair, at(h - 950.0), y(2100.0), turn(90.0) + 180.0);
        if d / 2.0 - y(3100.0) > 900.0 {
            k.put(K::Armchair, at(h - 700.0), d / 2.0 - 750.0, turn(-45.0));
        }
        for s in [-1.0, 1.0] {
            k.put(K::Curtain, c + s * (h - 850.0), d / 2.0 - 130.0, 0.0);
        }
        k.lamps.extend([(Lamp::Down, dvec2(at(h - 700.0), foot + 1100.0), 0.0, true), (Lamp::Down, dvec2(at(-h + 900.0), foot + 1200.0), 0.0, true)]);
        k.lamps.extend([dvec2(at(-h + 500.0), y(1625.0)), dvec2(c, y(800.0)), dvec2(c, y(2800.0))].map(|p| (Lamp::Down, p, 0.0, true)));
        k.rooms.push(("客室", dvec2(c - h, foot), dvec2(c + h, d / 2.0)));
        k.rooms.push(("浴室", dvec2(at(-h).min(at(bx)), foot), dvec2(at(-h).max(at(bx)), by)));
    }
    if foot > -d / 2.0 {
        for x in along(w, 3200.0) {
            k.lamps.push((Lamp::Down, dvec2(x, -d / 2.0 + 750.0), 0.0, true));
        }
    }
}

impl Kit {
    /// 窓の側の壁と部屋を、外壁まで gap だけ伸ばす。d は区画の奥行き。
    pub fn reach(&mut self, d: f64, gap: f64) {
        let edge = |y: &mut f64| if (*y - d / 2.0).abs() < 1.0 { *y += gap };
        for w in self.walls.iter_mut().filter(|w| (w.a.x - w.b.x).abs() < 1.0) {
            edge(&mut w.a.y);
            edge(&mut w.b.y);
        }
        for r in &mut self.rooms {
            edge(&mut r.2.y);
        }
        for p in self.pieces.iter_mut().filter(|p| p.0 == K::Curtain) {
            p.1.y += gap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USES: [Use; 16] = [Use::Office, Use::Shop, Use::Depart, Use::Store, Use::Food, Use::Hotel, Use::Lobby, Use::Meeting, Use::Hall, Use::Theater, Use::Gym, Use::School, Use::Station, Use::Arcade, Use::Parking, Use::Plant];

    /// 置いた物の、床の上での範囲（角の4点）
    fn foot(p: &(K, DVec2, f64, f64)) -> light_bim::region::Ring {
        let [w, d, _] = p.0.size();
        let a = DVec2::from_angle(p.3.to_radians());
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| (p.1 + a * (q.0 * w / 2.0) + a.perp() * (q.1 * d / 2.0)).into()).to_vec()
    }

    #[test]
    fn furniture_stays_inside_its_bay_without_overlap() {
        let mut bad = vec![];
        for u in USES {
            for (w, d) in [(3000.0, 3000.0), (4800.0, 9600.0), (9000.0, 9000.0), (9600.0, 6600.0), (9600.0, 9600.0)] {
                for n in 0..12 {
                    for (out, core) in [(true, false), (false, true), (false, false)] {
                        let k = design(u, w, d, out, core, n);
                        let list: Vec<_> = k.pieces.iter().filter(|p| p.0 != K::Dish).collect();
                        for (i, p) in list.iter().enumerate() {
                            let r = foot(p);
                            if r.iter().any(|q| q[0].abs() > w / 2.0 + 1.0 || q[1].abs() > d / 2.0 + 1.0) {
                                bad.push(format!("{u:?} {w}×{d} n={n}：{:?} が区画の外 {}", p.0, p.1));
                            }
                            // 椅子は机の下に入るので、椅子どうしと、椅子以外どうしだけを調べる
                            let seat = |k: K| matches!(k, K::Chair | K::OfficeChair | K::Stool);
                            for q in &list[i + 1..] {
                                let a = light_bim::region::overlap(&r, &foot(q));
                                if seat(p.0) == seat(q.0) && a > 20_000.0 {
                                    bad.push(format!("{u:?} {w}×{d} n={n}：{:?} {} と {:?} {} が重なる", p.0, p.1, q.0, q.1));
                                }
                            }
                        }
                        for s in &k.walls {
                            assert!(s.a.abs().cmple(dvec2(w, d) / 2.0 + 1.0).all() && s.b.abs().cmple(dvec2(w, d) / 2.0 + 1.0).all(), "{u:?} {s:?}");
                            assert!(s.door.is_none_or(|t| t > 500.0 && t < s.a.distance(s.b) - 500.0), "{u:?} {w}×{d} {s:?}");
                        }
                    }
                }
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "{}件\n{}", bad.len(), bad.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn partitions_reach_the_outer_wall() {
        let mut k = design(Use::Hotel, 9000.0, 9000.0, true, false, 0);
        k.reach(9000.0, 1800.0);
        let deep = |y: f64| (y - 6300.0).abs() < 1.0;
        assert_eq!(k.walls.iter().filter(|w| deep(w.b.y)).count(), 3);
        assert_eq!(k.rooms.iter().filter(|r| r.0 == "客室" && deep(r.2.y)).count(), 2);
        // 浴室と廊下側の壁は動かない
        assert!(k.rooms.iter().filter(|r| r.0 == "浴室").all(|r| r.2.y < 0.0));
    }

    #[test]
    fn every_use_fills_a_full_bay() {
        for u in USES {
            let n: usize = (0..4).map(|n| design(u, 9000.0, 9000.0, true, false, n).pieces.len()).sum();
            assert!(n >= 6, "{u:?} {n}");
            assert!(!design(u, 9000.0, 9000.0, true, false, 1).lamps.is_empty(), "{u:?}");
        }
        // 事務室は、1人あたり 4〜8m² になる
        let desks = design(Use::Office, 9000.0, 9000.0, true, false, 2).pieces.iter().filter(|p| p.0 == K::Desk).count();
        assert!((10..=20).contains(&desks), "{desks}");
    }
}
