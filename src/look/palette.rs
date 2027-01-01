//! 素材の色と質感。画面の描画、レンダリング、IFC がすべてこの表を使う。

use crate::doc::{Id, Material, Role, Section, Type};
use crate::ids::IdMap;
use crate::layers::{Layer, Stuff};
use crate::paint::Paint;
use std::collections::BTreeMap;

/// 模様の種類。GPU側のコードには、shared() が同じ番号を PAT_名前 として渡す。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Pattern {
    Plain = 0,
    Wood = 1,
    Concrete = 2,
    Brick = 3,
    Tile = 4,
    Leaf = 5,
    Glass = 6,
    Lamp = 7,
    Cloth = 8,
    /// 縦と横の溝。板張りやサイディング
    Plank = 9,
    /// 立平葺きのように、等しい間隔で立ち上がる筋
    Seam = 10,
    Corrugate = 11,
    Kawara = 12,
    Tatami = 13,
    Stone = 14,
    Gravel = 15,
    Water = 16,
    Stucco = 17,
    Paper = 18,
    Carpet = 19,
    Marble = 20,
    Granite = 21,
    /// 光を散らして通すガラス
    Frost = 22,
    /// 下から重ねて葺く板
    Shingle = 23,
    /// 絵画の画面
    Art = 24,
    Grass = 25,
    Bark = 26,
    /// 遠くの建物の窓
    Window = 27,
    /// 人の肌。きめと、わずかな赤みのむら
    Skin = 28,
    /// 髪の毛の流れ
    Hair = 29,
    /// 日が沈むと光る面。看板、線状の照明、航空障害灯など
    Glow = 30,
}

impl Pattern {
    /// 番号の順
    pub const ALL: [Pattern; 31] = [Plain, Wood, Concrete, Brick, Tile, Leaf, Glass, Lamp, Cloth, Plank, Seam, Corrugate, Kawara, Tatami, Stone, Gravel, Water, Stucco, Paper, Carpet, Marble, Granite, Frost, Shingle, Art, Grass, Bark, Window, Skin, Hair, Glow];

    /// 目地か間隔の寸法を変えられるか：(横, 縦)
    pub fn joints(self) -> (bool, bool) {
        match self {
            Brick | Tile | Plank | Kawara | Shingle | Marble | Granite | Concrete => (true, true),
            Seam | Corrugate | Stone => (true, false),
            _ => (false, false),
        }
    }
}

/// 仕上げの見た目：色、質感、模様。
/// ふだんの3Dは主に色と模様を使い、リアルな表示とレンダリングは、粗さ、金属、凹凸も光の反射の計算に使う。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 画面に表示する色（sRGB の 0〜1）。光の計算では linear() に直して使う。
    pub rgb: [f32; 3],
    /// 表面の粗さ（0 で鏡面、1 で完全に拡散）
    pub rough: f32,
    pub metal: f32,
    pub pattern: Pattern,
    /// 目地の間隔（m）：横、縦。0 なら、その向きの目地がない。
    pub joint: [f32; 2],
    /// 凹凸の高さ（m）。レンダリングとリアルな表示で、光の当たり方に反映する。
    pub relief: f32,
}

impl Look {
    /// 光の反射率としての値。rgb は画面の色（sRGB）なので、光の量に比例する値に直す。
    pub fn linear(&self) -> [f32; 3] {
        self.rgb.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
    }
}

const fn look(r: f32, g: f32, b: f32, rough: f32, metal: f32, pattern: Pattern) -> Look {
    Look { rgb: [r, g, b], rough, metal, pattern, joint: [0.0, 0.0], relief: 0.0 }
}

/// 目地と凹凸のある素材
#[allow(clippy::too_many_arguments)]
const fn rich(r: f32, g: f32, b: f32, rough: f32, metal: f32, pattern: Pattern, joint: [f32; 2], relief: f32) -> Look {
    Look { rgb: [r, g, b], rough, metal, pattern, joint, relief }
}

use Pattern::*;
/// 割り当てのない番号に入れておく見た目
const GRAY: Look = look(0.60, 0.60, 0.60, 0.8, 0.0, Plain);

/// 形状の中で使う素材（geometry::Mesh::mat）の番号から、表の位置を求める。BASE は部材ごとの色なので含まない。
/// 128 以降は取り込んだ材料（paint.rs）で、番号がそのまま表の位置になる。
/// shared.wgsl の row_of と同じ式。
pub const fn of_material(mat: u8) -> u32 {
    if mat <= 3 { 20 + mat as u32 } else if mat < 28 { 36 + mat as u32 } else if mat < 41 { 64 + mat as u32 } else if mat < crate::paint::FIRST { 65 + mat as u32 } else { mat as u32 }
}

/// GPU側のコード（shader.wgsl、trace.wgsl）の先頭に付ける、素材・模様・分類の番号と、素材の表の形。
/// 番号を2か所に書くと、片方だけを変えたときにエラーが出ないまま見た目が変わるので、ここから作る。
pub fn shared() -> String {
    let mats = crate::geometry::NAMED.iter().map(|(n, v)| format!("const MAT_{n} = {v}u;\n"));
    let patterns = Pattern::ALL.iter().map(|p| format!("const PAT_{} = {}u;\n", format!("{p:?}").to_uppercase(), *p as u32));
    let roles = [("WALL", Role::Wall), ("FLOOR", Role::Floor), ("ROOF", Role::Roof), ("CEILING", Role::Ceiling)];
    let roles = roles.iter().map(|(n, r)| format!("const ROLE_{n} = {}u;\n", *r as u32));
    // Rust の文法：include_str! は、コンパイルの時にファイルの中身を文字列として取り込む。実行する時に、.wgsl のファイルは要らない。
    mats.chain(patterns).chain(roles).collect::<String>() + include_str!("shared.wgsl")
}

/// 素材の色と空の計算。レンダリングと、動かしている間の3Dで、同じ見た目にするために共通にする。
pub const SURFACE: &str = concat!(include_str!("surface.wgsl"), "\n");
pub const SKY: &str = concat!(include_str!("sky.wgsl"), "\n");
/// 露出と階調の変換
pub const TONE: &str = concat!(include_str!("tone.wgsl"), "\n");

/// 画面と計算で使う素材の表の大きさ。後ろの半分は、色や目地を変えた符号のために使う。
pub const SLOTS: usize = 256;
/// 決まった仕上げの数。これより後ろは、色や目地を変えた符号と、取り込んだ材料に使う。
const FREE: usize = 128;

/// 決まった仕上げの表。番号の割り当ては of_material と of_finish を参照。
pub const LOOKS: [Look; FREE] = {
    let mut t = [GRAY; FREE];
    // 0〜12：100万部材の検証用モデル
    t[0] = look(0.62, 0.62, 0.60, 0.8, 0.0, Plain);
    t[1] = look(0.95, 0.93, 0.80, 0.8, 0.0, Plain);
    t[2] = look(0.80, 0.78, 0.74, 0.8, 0.0, Plain);
    t[3] = look(0.58, 0.57, 0.55, 0.8, 0.0, Plain);
    t[4] = look(0.55, 0.33, 0.27, 0.8, 0.0, Plain);
    t[5] = look(0.34, 0.50, 0.60, 0.8, 0.0, Plain);
    t[6] = look(0.55, 0.40, 0.26, 0.8, 0.0, Plain);
    t[7] = look(0.72, 0.56, 0.38, 0.8, 0.0, Plain);
    t[8] = look(0.24, 0.33, 0.45, 0.8, 0.0, Plain);
    t[9] = look(0.90, 0.92, 0.93, 0.8, 0.0, Plain);
    t[10] = look(0.38, 0.40, 0.42, 0.8, 0.0, Plain);
    t[11] = look(0.35, 0.52, 0.42, 0.8, 0.0, Plain);
    t[12] = look(0.75, 0.25, 0.20, 0.8, 0.0, Plain);
    // 16〜20：木、コンクリート、鉄骨、面材、基礎
    t[16] = look(0.84, 0.64, 0.40, 0.55, 0.0, Wood);
    t[17] = look(0.74, 0.74, 0.71, 0.85, 0.0, Concrete);
    t[18] = look(0.60, 0.27, 0.21, 0.5, 0.0, Plain);
    t[19] = look(0.88, 0.77, 0.57, 0.6, 0.0, Wood);
    t[20] = look(0.60, 0.61, 0.62, 0.9, 0.0, Concrete);
    // 21〜23：建具の枠、ガラス、ドア
    t[21] = look(0.30, 0.32, 0.34, 0.35, 0.6, Plain);
    t[22] = look(0.38, 0.60, 0.70, 0.0, 0.0, Glass);
    t[23] = look(0.62, 0.42, 0.25, 0.45, 0.0, Wood);
    // 24〜35：仕上げ（doc.rs の FINISHES と同じ順）
    t[24] = look(0.93, 0.93, 0.91, 0.7, 0.0, Plain);
    t[25] = rich(0.80, 0.80, 0.78, 0.7, 0.0, Concrete, [1.8, 0.9], 0.0025);
    t[26] = rich(0.62, 0.30, 0.22, 0.85, 0.0, Brick, [0.23, 0.075], 0.006);
    t[27] = look(0.66, 0.44, 0.25, 0.5, 0.0, Wood);
    t[28] = look(0.16, 0.17, 0.18, 0.5, 0.0, Plain);
    t[29] = look(0.72, 0.74, 0.76, 0.3, 0.8, Plain);
    t[30] = rich(0.78, 0.70, 0.56, 0.7, 0.0, Tile, [0.3, 0.3], 0.0015);
    t[31] = rich(0.36, 0.38, 0.41, 0.35, 0.0, Tile, [0.3, 0.3], 0.0015);
    t[32] = look(0.60, 0.40, 0.26, 0.9, 0.1, Concrete);
    t[33] = look(0.28, 0.46, 0.38, 0.6, 0.3, Plain);
    t[34] = look(0.40, 0.46, 0.28, 1.0, 0.0, Grass);
    t[35] = look(0.20, 0.32, 0.50, 0.5, 0.0, Plain);
    // 40〜：部品の素材（geometry.rs の CERAMIC 以降と同じ順）
    t[40] = look(0.90, 0.90, 0.88, 0.12, 0.0, Plain);
    t[41] = look(0.34, 0.37, 0.42, 0.95, 0.0, Cloth);
    t[42] = look(0.07, 0.07, 0.08, 0.4, 0.0, Plain);
    t[43] = look(0.75, 0.76, 0.78, 0.15, 1.0, Plain);
    t[44] = look(0.33, 0.38, 0.20, 0.5, 0.0, Leaf);
    t[45] = rich(0.42, 0.36, 0.30, 0.95, 0.0, Bark, [0.0, 0.0], 0.012);
    t[46] = look(1.00, 0.86, 0.66, 1.0, 0.0, Lamp);
    t[47] = look(0.60, 0.42, 0.25, 0.45, 0.0, Wood);
    t[48] = look(0.02, 0.02, 0.025, 0.1, 0.0, Plain);
    t[49] = look(0.92, 0.93, 0.94, 0.02, 1.0, Plain);
    t[50] = look(0.62, 0.62, 0.64, 0.9, 0.0, Plain);
    t[51] = look(0.55, 0.57, 0.60, 0.18, 0.3, Plain);
    t[52] = look(0.03, 0.03, 0.03, 0.9, 0.0, Plain);
    t[53] = look(0.86, 0.86, 0.84, 0.4, 0.0, Plain);
    t[54] = look(0.82, 0.80, 0.76, 0.95, 0.0, Cloth);
    t[55] = look(0.30, 0.30, 0.31, 0.25, 0.0, Concrete);
    // 56〜：建具の枠の色、ガラスの種類、金物（geometry.rs の 20 番以降と同じ順）
    t[56] = look(0.90, 0.90, 0.89, 0.35, 0.1, Plain);
    t[57] = look(0.70, 0.71, 0.72, 0.3, 0.8, Plain);
    t[58] = look(0.24, 0.17, 0.12, 0.35, 0.5, Plain);
    t[59] = look(0.86, 0.90, 0.91, 0.6, 0.0, Frost);
    t[60] = look(0.22, 0.34, 0.38, 0.0, 0.0, Glass);
    t[61] = GRAY;
    t[62] = look(0.62, 0.65, 0.67, 0.4, 0.85, Plain);
    t[63] = look(0.72, 0.09, 0.07, 0.4, 0.0, Plain);
    // 64〜：仕上げの続き（doc.rs の FINISHES の13番目から）
    t[64] = rich(0.92, 0.91, 0.87, 0.95, 0.0, Stucco, [0.0, 0.0], 0.0012);
    t[65] = rich(0.80, 0.74, 0.64, 0.95, 0.0, Stucco, [0.0, 0.0], 0.003);
    t[66] = rich(0.93, 0.92, 0.90, 0.92, 0.0, Paper, [0.0, 0.0], 0.0004);
    t[67] = rich(0.66, 0.67, 0.68, 0.92, 0.0, Paper, [0.0, 0.0], 0.0004);
    t[68] = rich(0.73, 0.72, 0.49, 0.85, 0.0, Tatami, [0.91, 1.82], 0.0008);
    t[69] = rich(0.40, 0.41, 0.45, 1.0, 0.0, Carpet, [0.0, 0.0], 0.004);
    t[70] = rich(0.80, 0.62, 0.42, 0.5, 0.0, Plank, [0.105, 0.0], 0.004);
    t[71] = rich(0.15, 0.14, 0.13, 0.85, 0.0, Plank, [0.18, 0.0], 0.005);
    t[72] = rich(0.80, 0.79, 0.75, 0.75, 0.0, Plank, [3.03, 0.455], 0.005);
    t[73] = rich(0.50, 0.53, 0.57, 0.35, 0.5, Plank, [0.3, 0.0], 0.008);
    t[74] = rich(0.22, 0.23, 0.25, 0.35, 0.6, Seam, [0.4, 0.0], 0.03);
    t[75] = rich(0.68, 0.70, 0.72, 0.3, 0.85, Seam, [0.4, 0.0], 0.03);
    t[76] = rich(0.62, 0.64, 0.66, 0.4, 0.7, Corrugate, [0.5, 0.0], 0.09);
    t[77] = rich(0.26, 0.27, 0.30, 0.45, 0.0, Kawara, [0.265, 0.235], 0.05);
    t[78] = rich(0.68, 0.36, 0.24, 0.6, 0.0, Kawara, [0.30, 0.34], 0.06);
    t[79] = rich(0.28, 0.29, 0.31, 0.85, 0.0, Shingle, [0.455, 0.182], 0.006);
    t[80] = rich(0.56, 0.53, 0.48, 0.9, 0.0, Stone, [0.42, 0.0], 0.03);
    t[81] = rich(0.91, 0.90, 0.88, 0.12, 0.0, Marble, [0.6, 0.6], 0.0005);
    t[82] = rich(0.48, 0.48, 0.49, 0.25, 0.0, Granite, [0.6, 0.6], 0.0005);
    t[83] = rich(0.62, 0.60, 0.56, 1.0, 0.0, Gravel, [0.0, 0.0], 0.015);
    t[84] = rich(0.19, 0.19, 0.20, 0.95, 0.0, Stucco, [0.0, 0.0], 0.003);
    t[85] = rich(0.64, 0.64, 0.62, 0.9, 0.0, Brick, [0.2, 0.1], 0.004);
    t[86] = rich(0.06, 0.16, 0.18, 0.02, 0.0, Water, [0.0, 0.0], 0.02);
    t[87] = look(0.87, 0.86, 0.83, 0.95, 0.0, Plain);
    t[88] = look(0.80, 0.66, 0.45, 0.6, 0.0, Wood);
    t[89] = look(0.92, 0.82, 0.56, 1.0, 0.0, Cloth);
    t[90] = look(0.74, 0.75, 0.76, 0.22, 1.0, Plain);
    t[91] = look(0.62, 0.65, 0.67, 0.45, 0.8, Plain);
    // 92〜：部品の素材の続き（geometry.rs の 28 番以降と同じ順）
    t[92] = look(0.34, 0.50, 0.55, 0.0, 0.0, Glass);
    t[93] = rich(0.80, 0.60, 0.49, 0.48, 0.0, Skin, [0.0, 0.0], 0.00012);
    t[94] = look(0.17, 0.21, 0.31, 0.95, 0.0, Cloth);
    t[95] = look(0.93, 0.92, 0.89, 0.9, 0.0, Plain);
    t[96] = look(0.80, 0.74, 0.62, 0.85, 0.0, Art);
    t[97] = look(0.30, 0.38, 0.44, 0.04, 0.3, Window);
    t[98] = look(0.56, 0.21, 0.10, 0.5, 0.0, Leaf);
    t[99] = look(0.93, 0.86, 0.885, 0.6, 0.0, Leaf);
    t[100] = look(0.52, 0.42, 0.74, 0.6, 0.0, Leaf);
    t[101] = look(0.74, 0.67, 0.55, 0.8, 0.0, Leaf);
    t[103] = rich(0.115, 0.085, 0.065, 0.42, 0.0, Hair, [0.0, 0.0], 0.0008);
    t[105] = look(1.00, 0.94, 0.84, 0.6, 0.0, Glow);
    t[106] = look(0.84, 0.92, 1.00, 1.0, 0.0, Lamp);
    t[104] = look(0.735, 0.485, 0.425, 0.36, 0.0, Skin);
    t[102] = rich(0.46, 0.45, 0.42, 0.95, 0.0, Stucco, [0.0, 0.0], 0.006);
    t
};

/// 仕上げの番号（FINISHES の何番目か。1から数える）から、表の位置を求める
pub const fn of_finish(f: u8) -> u32 {
    // 92〜104 は部品の素材が使っているので、41番目からは、その後に続ける
    if f <= 12 { 23 + f as u32 } else if f <= 40 { 51 + f as u32 } else { 64 + f as u32 }
}

/// 材料そのものの見た目
fn of_role(m: Material, r: Role) -> u32 {
    match (m, r) {
        (Material::Concrete, Role::Footing) => 20,
        (m, _) => [16, 17, 18, 19, 22][m as usize],
    }
}

/// 層の材料が表面に出たときの見た目。隠れて見えない材料では None。
fn of_stuff(s: Stuff) -> Option<u32> {
    Some(match s {
        Stuff::Air | Stuff::Membrane | Stuff::Stud => return None,
        Stuff::Concrete | Stuff::Mortar | Stuff::Light => 17,
        Stuff::Plywood => of_finish(37),
        Stuff::GlassWool | Stuff::Foam | Stuff::Urethane | Stuff::Cellulose | Stuff::RockWool => of_finish(38),
        Stuff::Siding => of_finish(21),
        Stuff::Plaster => of_finish(13),
        Stuff::Timber | Stuff::Flooring => of_finish(4),
        Stuff::Tile => of_finish(8),
        Stuff::Metal => of_finish(23),
        Stuff::Slate => of_finish(28),
        Stuff::Gypsum => of_finish(36),
        Stuff::Spray => of_finish(14),
        Stuff::Paper => of_finish(15),
        Stuff::Tatami => of_finish(17),
        Stuff::Carpet => of_finish(18),
        Stuff::Kawara => of_finish(26),
        Stuff::Stone => of_finish(31),
    })
}

/// 表の1行。shared.wgsl の Look と同じ並び。
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Row {
    pub rgb: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    pub pattern: u32,
    pub joint: [f32; 2],
    /// 壁の内側、床や屋根の下面に使う行。0 なら外側と同じ。
    pub inner: u32,
    pub relief: f32,
    /// ガラスの種類：0 透明、1 熱線反射、2 Low-E
    pub glass: u32,
    /// 画像の番号（Skins::images の何番目か。1から数え、0 ならない）：色、凹凸、つや
    pub base: u32,
    pub normal: u32,
    pub gloss: u32,
    /// 不透明度がこれより小さい所を抜く（Images::cut と同じ）
    pub cut: f32,
    pub pad: u32,
}

impl Row {
    fn new(l: &Look, inner: u32) -> Row {
        Row { rgb: l.rgb, rough: l.rough, metal: l.metal, pattern: l.pattern as u32, joint: l.joint, inner, relief: l.relief, glass: 0, base: 0, normal: 0, gloss: 0, cut: 0.0, pad: 0 }
    }
    /// 光の計算に使う色へ直した行
    pub fn linear(self) -> Row {
        let l = Look { rgb: self.rgb, ..GRAY };
        Row { rgb: l.linear(), ..self }
    }
}

/// 建物で使う素材の表と、符号ごとの表の位置。
/// 部材の Instance::style には表の位置だけを入れるので、色を変えたときも、表の位置が同じなら、部材を送り直さずに表だけを替えれば済む。
#[derive(Clone, Debug, PartialEq)]
pub struct Skins {
    of: IdMap<u32>,
    pub rows: Vec<Row>,
    /// 使っている画像の番号
    pub images: Vec<Id>,
}

impl Default for Skins {
    fn default() -> Self {
        let mut rows: Vec<Row> = LOOKS.iter().map(|l| Row::new(l, 0)).collect();
        rows.resize(SLOTS, Row::new(&GRAY, 0));
        Skins { of: Default::default(), rows, images: vec![] }
    }
}

/// 仕上げの行、色、目地の間隔、内側の仕上げの行
type Key = (u32, Option<[u8; 3]>, [u32; 2], u32);

/// 見た目の種類が room を超えるとき、同じ仕上げの中で近い色どうしをまとめる。
/// それぞれが使う見た目の番号と、その色（組の平均）を返す。まとめたときの色のずれの2乗の合計が、いちばん小さくなる組から順にまとめる。
/// size は見た目ごとの重み。重いものどうしはまとまりにくく、軽いものとまとめたときは、重いものの色が残る。
fn gather(keys: &[Key], size: &[f32], rows: &[Row], room: usize) -> (Vec<usize>, Vec<[f32; 3]>) {
    let mut of: Vec<usize> = (0..keys.len()).collect();
    let mut rgb: Vec<[f32; 3]> = keys.iter().map(|k| k.1.map_or(rows[k.0 as usize].rgb, |c| c.map(|v| v as f32 / 255.0))).collect();
    let mut left = keys.len();
    if left <= room {
        return (of, rgb);
    }
    let mut count = size.to_vec();
    // a と b をまとめたときの、ずれの増え方。目地の間隔が違うものは、色が少し違うものより後にする。
    // 灰色が緑などに寄ると、明るさのずれより目立つので、色みの違いは重く数える。
    const HUE: f32 = 6.0;
    let cost = |rgb: &[[f32; 3]], count: &[f32], a: usize, b: usize| {
        let d: [f32; 3] = std::array::from_fn(|k| rgb[a][k] - rgb[b][k]);
        let mean = d.iter().sum::<f32>() / 3.0;
        let gap = d.iter().map(|v| mean * mean + HUE * (v - mean).powi(2)).sum::<f32>() + if keys[a].2 == keys[b].2 { 0.0 } else { 0.0225 };
        gap * count[a] * count[b] / (count[a] + count[b])
    };
    // 組ごとに、自分より後ろの、いちばんまとめやすい相手を保存しておく
    let nearest = |of: &[usize], rgb: &[[f32; 3]], count: &[f32], a: usize| {
        (a + 1..keys.len()).filter(|b| of[*b] == *b && (keys[a].0, keys[a].3) == (keys[*b].0, keys[*b].3)).map(|b| (cost(rgb, count, a, b), b)).min_by(|x, y| x.0.total_cmp(&y.0))
    };
    let mut best: Vec<Option<(f32, usize)>> = (0..keys.len()).map(|a| nearest(&of, &rgb, &count, a)).collect();
    while left > room {
        let Some((a, (_, b))) = (0..keys.len()).filter(|a| of[*a] == *a).filter_map(|a| Some((a, best[a]?))).min_by(|x, y| x.1.0.total_cmp(&y.1.0)) else { break };
        let (n, m) = (count[a], count[b]);
        rgb[a] = std::array::from_fn(|k| (rgb[a][k] * n + rgb[b][k] * m) / (n + m));
        count[a] = n + m;
        of.iter_mut().filter(|o| **o == b).for_each(|o| *o = a);
        left -= 1;
        // 色の変わった組と、それを相手にしていた組だけを調べ直す
        for c in (0..keys.len()).filter(|c| of[*c] == *c && (keys[*c].0, keys[*c].3) == (keys[a].0, keys[a].3)) {
            if c == a || best[c].is_some_and(|x| x.1 == a || x.1 == b) {
                best[c] = nearest(&of, &rgb, &count, c);
            } else if c < a {
                let d = cost(&rgb, &count, c, a);
                if best[c].is_none_or(|x| d < x.0) {
                    best[c] = Some((d, a));
                }
            }
        }
    }
    (of, rgb)
}

impl Skins {
    /// 符号と、取り込んだ材料の内容だけから決まる。変更の順番によらないので、一部だけ直した結果と、全部を作り直した結果が一致する。
    pub fn new(types: &BTreeMap<Id, Type>, paints: &BTreeMap<Id, Paint>) -> Skins {
        let mut out = Skins::default();
        let mut free = [true; SLOTS];
        for p in paints.values() {
            free[p.slot as usize] = false;
            let mut row = Row { glass: p.glass(), ..Row::new(&p.look(), 0) };
            if let Some(i) = p.images.as_ref().filter(|_| p.choice == crate::paint::PLAIN) {
                let mut put = |id: Option<Id>| id.map_or(0, |id| {
                    let k = out.images.iter().position(|o| *o == id).unwrap_or_else(|| {
                        out.images.push(id);
                        out.images.len() - 1
                    });
                    k as u32 + 1
                });
                (row.base, row.normal, row.gloss, row.cut) = (put(i.base), put(i.normal), put(i.gloss), i.cut);
            }
            out.rows[p.slot as usize] = row;
        }
        // 色を変えた符号は、取り込んだ材料が使わない所に入れる
        let free: Vec<u32> = (FREE..SLOTS).filter(|i| free[*i]).map(|i| i as u32).collect();
        let slot = |p: Option<Id>| p.and_then(|p| paints.get(&p)).map(|p| p.slot as u32);
        // 符号ごとの見た目。色も目地も変えていなければ None で、仕上げの行をそのまま使う。
        let looks: Vec<(Id, u32, Option<Key>)> = types.iter().map(|(id, t)| {
            let (mut base, mut inner) = sides(t);
            if let Some(s) = slot(t.paint) {
                (base, inner) = (s, 0);
            }
            if let Some(s) = slot(t.inner_paint).filter(|_| two_sided(t)) {
                inner = if s == base { 0 } else { s };
            }
            let joint = t.joint.map(|v| (v / 1000.0) as f32);
            let plain = t.tint.is_none() && joint == [0.0; 2] && inner == 0;
            (*id, base, (!plain).then(|| (base, t.tint, joint.map(f32::to_bits), inner)))
        }).collect();
        let mut keys: Vec<Key> = vec![];
        let mut size: Vec<f32> = vec![];
        let mut index: BTreeMap<Key, usize> = BTreeMap::new();
        // looks は types と同じ順に並んでいる
        for (k, t) in looks.iter().zip(types.values()).filter_map(|(l, t)| Some((l.2?, t))) {
            let i = *index.entry(k).or_insert_with(|| {
                keys.push(k);
                size.push(0.0);
                keys.len() - 1
            });
            size[i] = size[i].max(spread(t));
        }
        let (same, colors) = gather(&keys, &size, &out.rows, free.len());
        let mut at: Vec<Option<u32>> = vec![None; keys.len()];
        let mut free = free.into_iter();
        for (i, (base, _, joint, inner)) in keys.iter().enumerate().filter(|(i, _)| same[*i] == *i) {
            let Some(s) = free.next() else { break };
            let mut row = Row { inner: *inner, rgb: colors[i], ..out.rows[*base as usize] };
            for (own, new) in row.joint.iter_mut().zip(joint.map(f32::from_bits)).filter(|j| j.1 > 0.0) {
                *own = new;
            }
            out.rows[s as usize] = row;
            at[i] = Some(s);
        }
        for (id, base, key) in looks {
            // まとめても入りきらなければ、色を変えない見た目で表示する
            out.of.insert(id, key.and_then(|k| at[same[index[&k]]]).unwrap_or(base));
        }
        out
    }

    pub fn of(&self, ty: Id) -> u32 {
        self.of.get(&ty).copied().unwrap_or(0)
    }

    pub fn rgb(&self, ty: Id) -> [f32; 3] {
        self.rows[self.of(ty) as usize].rgb
    }

    /// 前と表の位置が変わった符号
    pub fn moved<'a>(&'a self, old: &'a Skins) -> impl Iterator<Item = Id> + 'a {
        self.of.iter().filter(|(i, at)| old.of.get(*i).is_some_and(|o| o != *at)).map(|(i, _)| *i)
    }
}

/// 色をまとめるときの重み。屋根と地面は、街を見渡したときに広い面で見えるので、ほかの色と混ざりにくくする。
/// 実際の面積は使わない。面積で決めると、部材を1つ置いただけで、ほかの部材の色が変わることがあるため。
fn spread(t: &Type) -> f32 {
    match t.role {
        Role::Roof | Role::Site => 8.0,
        Role::Wall => 2.0,
        _ => 1.0,
    }
}

/// 両面を塗り分けられる符号か
pub fn two_sided(t: &Type) -> bool {
    matches!(t.section, Section::Plate { .. }) && matches!(t.role, Role::Wall | Role::Floor | Role::Roof | Role::Ceiling)
}

/// 外側（上面）と内側（下面）の見た目。内側が外側と同じなら 0。
/// 仕上げを選んでいなければ、層のうち表面に出る材料で決める。
fn sides(t: &Type) -> (u32, u32) {
    let shown = |mut l: Box<dyn Iterator<Item = &Layer> + '_>| l.find_map(|l| of_stuff(l.stuff));
    let two = two_sided(t);
    if t.role == Role::Curtain {
        // 仕上げの番号は枠とガラスの種類に使う。遠くで簡略に描くときの色はガラスにする。
        return (22, 0);
    }
    let first = shown(Box::new(t.layers.iter())).filter(|_| two);
    let base = if t.finish > 0 { of_finish(t.finish) } else { first.unwrap_or_else(|| t.part.and_then(|p| p.main()).map_or(of_role(t.material, t.role), of_material)) };
    let last = if t.inner > 0 { Some(of_finish(t.inner)) } else { shown(Box::new(t.layers.iter().rev())) };
    let inner = last.filter(|l| two && (*l != base || t.tint.is_some())).unwrap_or(0);
    (base.min(FREE as u32 - 1), inner.min(FREE as u32 - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::FINISHES;

    #[test]
    fn finishes_and_layers_map_to_the_table() {
        // 仕上げの名前と、表の見た目が対応していること
        let look = |name: &str| LOOKS[of_finish(FINISHES.iter().position(|f| *f == name).unwrap() as u8 + 1) as usize].pattern;
        for (n, p) in [("れんが", Brick), ("緑化", Grass), ("しっくい", Stucco), ("畳", Tatami), ("和瓦", Kawara), ("スレート屋根", Shingle), ("大理石", Marble), ("水面", Water), ("合板", Wood), ("発光面", Glow)] {
            assert_eq!(look(n), p, "{n}");
        }
        assert!((of_finish(FINISHES.len() as u8) as usize) < FREE);
        let mut t = Type { role: Role::Wall, material: Material::Timber, section: Section::Plate { t: 160.5 }, layers: crate::layers::set(0), ..Default::default() };
        let of = |t: &Type| {
            let s = Skins::new(&[(1, t.clone())].into(), &Default::default());
            s.rows[s.of(1) as usize]
        };
        // 層だけなら、外はサイディング、内は石こうボード
        let r = of(&t);
        assert_eq!((r.pattern, r.inner), (Plank as u32, of_finish(36)));
        // 仕上げを選ぶと、そちらが優先される
        (t.finish, t.inner, t.tint, t.joint) = (3, 15, Some([255, 0, 0]), [400.0, 0.0]);
        let r = of(&t);
        assert_eq!((r.rgb, r.inner, r.joint), ([1.0, 0.0, 0.0], of_finish(15), [0.4, 0.075]));
        // 線材は塗り分けない
        t.section = Section::Rect { b: 100.0, h: 100.0 };
        assert_eq!(of(&t).inner, 0);
    }

    #[test]
    fn patterns_are_listed_in_order() {
        assert!(Pattern::ALL.iter().enumerate().all(|(i, p)| *p as usize == i));
        assert!(crate::geometry::NAMED.iter().enumerate().all(|(i, m)| m.1 as usize == i) && crate::geometry::NAMED.len() == crate::geometry::MATERIALS as usize);
    }

    #[test]
    fn too_many_variations_share_the_nearest_look() {
        let types: BTreeMap<Id, Type> = (0..200).map(|i| (i, Type { finish: 1, tint: Some([i as u8, 0, 0]), ..Default::default() })).collect();
        let s = Skins::new(&types, &Default::default());
        // 200種類を128行に収めるので、隣り合う色が同じ行になる。色のずれは小さい。
        let near = |s: &Skins, few: i32| types.iter().all(|(i, t)| s.of(*i) as usize >= FREE && (s.rgb(*i)[0] * 255.0 - t.tint.unwrap()[0] as f32).abs() <= few as f32);
        assert!(near(&s, 4) && s.rows.len() == SLOTS && s.of.values().collect::<std::collections::HashSet<_>>().len() == SLOTS - FREE);
        // 仕上げの種類だけで行が足りないときは、色を変えない見た目にする
        let few = gather(&[(1, None, [0; 2], 1), (1, None, [0; 2], 2), (1, None, [0; 2], 3)], &[1.0; 3], &s.rows, 2);
        assert_eq!(few.0, [0, 1, 2]);
        // 白に近い色どうしは1つにまとまり、離れた色は、数が少なくても混ざらない
        let of = |c: [u8; 3]| (1, Some(c), [0; 2], 0);
        let few = gather(&[of([226, 226, 222]), of([206, 200, 166]), of([214, 217, 212]), of([222, 222, 218]), of([196, 190, 182])], &[1.0; 5], &s.rows, 3);
        assert_eq!(few.0, [0, 1, 0, 0, 4]);
        assert!((few.1[0][0] * 255.0 - 662.0 / 3.0).abs() < 0.01 && few.1[1][2] * 255.0 == 166.0);
        // 灰色は、明るさの近い緑より、明るさの離れた灰色とまとまる
        assert_eq!(gather(&[of([126, 128, 130]), of([112, 144, 128]), of([152, 154, 156])], &[1.0; 3], &s.rows, 2).0, [0, 1, 0]);
        // 重いものどうしは、色が近くても残り、軽いものが先にまとまる。まとめた色は、重いものに近い。
        let few = gather(&[of([150, 150, 146]), of([140, 140, 136]), of([120, 120, 116])], &[8.0, 8.0, 1.0], &s.rows, 2);
        assert_eq!(few.0, [0, 1, 1]);
        assert!((few.1[1][0] * 255.0 - (140.0 * 8.0 + 120.0) / 9.0).abs() < 0.01);
        // 取り込んだ材料の行は、符号のために使わない
        let paint = |slot| Paint { name: "石".into(), slot, rgb: None, choice: 31, tint: Some([1, 2, 3]), rough: None, metal: None, images: None };
        let s = Skins::new(&types, &[(900, paint(128)), (901, paint(130))].into());
        assert!(near(&s, 4) && types.keys().all(|i| !matches!(s.of(*i), 128 | 130)) && s.of(0) == 129);
        assert_eq!((s.rows[130].pattern, s.rows[130].rgb[2]), (Granite as u32, 3.0 / 255.0));
        let mut two = Type { role: Role::Wall, section: Section::Plate { t: 100.0 }, paint: Some(900), inner_paint: Some(901), ..Default::default() };
        let s = Skins::new(&[(1, two.clone())].into(), &[(900, paint(128)), (901, paint(130))].into());
        assert_eq!((s.of(1), s.rows[s.of(1) as usize].inner), (129, 130));
        two.inner_paint = None;
        assert_eq!(Skins::new(&[(1, two)].into(), &[(900, paint(128))].into()).of(1), 128);
    }
}
