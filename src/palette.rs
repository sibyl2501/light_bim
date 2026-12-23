//! 素材の色と質感。画面の描画、レンダリング、IFC がすべてこの表を使う。

/// 模様の種類（trace.wgsl と同じ番号）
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
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// 画面に表示する色（sRGB の 0〜1）。光の計算では linear() に直して使う。
    pub rgb: [f32; 3],
    /// 表面の粗さ（0 で鏡面、1 で完全に拡散）
    pub rough: f32,
    pub metal: f32,
    pub pattern: Pattern,
}

impl Look {
    /// 光の反射率としての値
    pub fn linear(&self) -> [f32; 3] {
        self.rgb.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
    }
}

const fn look(r: f32, g: f32, b: f32, rough: f32, metal: f32, pattern: Pattern) -> Look {
    Look { rgb: [r, g, b], rough, metal, pattern }
}

use Pattern::*;
const GRAY: Look = look(0.60, 0.60, 0.60, 0.8, 0.0, Plain);

/// 形状の中で使う素材（geometry::Mesh::mat）の番号から、表の位置を求める。BASE は部材ごとの色なので含まない。
pub const fn of_material(mat: u8) -> u32 {
    if mat <= 3 { 20 + mat as u32 } else { 36 + mat as u32 }
}

pub const LOOKS: [Look; 64] = {
    let mut t = [GRAY; 64];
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
    t[25] = look(0.80, 0.80, 0.78, 0.7, 0.0, Concrete);
    t[26] = look(0.62, 0.30, 0.22, 0.85, 0.0, Brick);
    t[27] = look(0.66, 0.44, 0.25, 0.5, 0.0, Wood);
    t[28] = look(0.16, 0.17, 0.18, 0.5, 0.0, Plain);
    t[29] = look(0.72, 0.74, 0.76, 0.3, 0.8, Plain);
    t[30] = look(0.78, 0.70, 0.56, 0.7, 0.0, Tile);
    t[31] = look(0.36, 0.38, 0.41, 0.35, 0.0, Tile);
    t[32] = look(0.60, 0.40, 0.26, 0.9, 0.1, Concrete);
    t[33] = look(0.28, 0.46, 0.38, 0.6, 0.3, Plain);
    t[34] = look(0.40, 0.46, 0.28, 1.0, 0.0, Leaf);
    t[35] = look(0.20, 0.32, 0.50, 0.5, 0.0, Plain);
    // 40〜：部品の素材（geometry.rs の CERAMIC 以降と同じ順）
    t[40] = look(0.90, 0.90, 0.88, 0.12, 0.0, Plain);
    t[41] = look(0.34, 0.37, 0.42, 0.95, 0.0, Cloth);
    t[42] = look(0.07, 0.07, 0.08, 0.4, 0.0, Plain);
    t[43] = look(0.75, 0.76, 0.78, 0.15, 1.0, Plain);
    t[44] = look(0.32, 0.42, 0.20, 0.8, 0.0, Leaf);
    t[45] = look(0.28, 0.20, 0.14, 0.95, 0.0, Plain);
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
    t
};

/// 画面の描画に使う WGSL の色の表
pub fn wgsl() -> String {
    let rows: Vec<String> = LOOKS.iter().map(|l| format!("vec3f({:?}, {:?}, {:?})", l.rgb[0], l.rgb[1], l.rgb[2])).collect();
    format!("const COLORS = array<vec3f, {}>({});\n", LOOKS.len(), rows.join(", "))
}
