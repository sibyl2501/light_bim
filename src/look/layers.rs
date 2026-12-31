//! 壁・床・屋根の層構成と、材料ごとの性質。

use serde::{Deserialize, Serialize};

/// 層の材料
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Stuff {
    Gypsum,
    Plywood,
    GlassWool,
    Foam,
    Air,
    Siding,
    Mortar,
    Plaster,
    Timber,
    Flooring,
    Concrete,
    Light,
    Tile,
    Metal,
    Slate,
    Membrane,
    Stud,
    Urethane,
    Cellulose,
    RockWool,
    Spray,
    Paper,
    Tatami,
    Carpet,
    Kawara,
    Stone,
}

/// 層の材料の性質
pub struct Info {
    pub stuff: Stuff,
    pub name: &'static str,
    /// 熱伝導率 W/(m·K)。空気層と防水シートは 0 とし、別に扱う。
    pub lambda: f64,
    /// 図面の切り口の明るさ
    pub gray: f64,
    /// 初めの厚さ（mm）
    pub t: f64,
}

const fn info(stuff: Stuff, name: &'static str, lambda: f64, gray: f64, t: f64) -> Info {
    Info { stuff, name, lambda, gray, t }
}

/// 熱伝導率は、省エネルギー基準の計算で使われる代表的な値
pub const ALL: [Info; 26] = [
    info(Stuff::Gypsum, "石こうボード", 0.221, 0.96, 12.5),
    info(Stuff::Plywood, "合板", 0.16, 0.80, 12.0),
    info(Stuff::GlassWool, "グラスウール16K", 0.045, 0.99, 105.0),
    info(Stuff::Foam, "押出法ポリスチレン3種", 0.028, 0.92, 50.0),
    info(Stuff::Air, "通気層・空気層", 0.0, 1.0, 18.0),
    info(Stuff::Siding, "窯業系サイディング", 0.35, 0.70, 16.0),
    info(Stuff::Mortar, "モルタル", 1.5, 0.75, 20.0),
    info(Stuff::Plaster, "しっくい", 0.70, 0.94, 5.0),
    info(Stuff::Timber, "木材", 0.12, 0.86, 30.0),
    info(Stuff::Flooring, "フローリング", 0.12, 0.84, 12.0),
    info(Stuff::Concrete, "コンクリート", 1.6, 0.72, 150.0),
    info(Stuff::Light, "ALCパネル", 0.19, 0.82, 100.0),
    info(Stuff::Tile, "タイル", 1.3, 0.62, 10.0),
    info(Stuff::Metal, "鋼板", 55.0, 0.10, 0.5),
    info(Stuff::Slate, "スレート", 0.96, 0.55, 5.0),
    info(Stuff::Membrane, "防水シート", 0.0, 0.05, 1.0),
    info(Stuff::Stud, "間柱・下地（空洞）", 0.0, 0.97, 65.0),
    info(Stuff::Urethane, "吹付け硬質ウレタン", 0.034, 0.92, 30.0),
    info(Stuff::Cellulose, "セルロースファイバー", 0.040, 0.98, 105.0),
    info(Stuff::RockWool, "ロックウール", 0.038, 0.98, 105.0),
    info(Stuff::Spray, "吹付け塗装", 0.70, 0.90, 3.0),
    info(Stuff::Paper, "壁紙", 0.17, 0.98, 1.0),
    info(Stuff::Tatami, "畳", 0.083, 0.90, 55.0),
    info(Stuff::Carpet, "カーペット", 0.08, 0.88, 7.0),
    info(Stuff::Kawara, "瓦", 1.0, 0.50, 20.0),
    info(Stuff::Stone, "石材", 2.9, 0.60, 25.0),
];

impl Stuff {
    pub fn info(self) -> &'static Info {
        &ALL[self as usize]
    }
}

/// 層1つ。壁では進行方向の右（外側）から左（内側）へ、床と屋根では上から下へ並べる。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub stuff: Stuff,
    pub t: f64,
}

pub fn thickness(list: &[Layer]) -> f64 {
    list.iter().map(|l| l.t).sum()
}

/// 熱貫流率 W/(m²·K)。surface は内外の表面熱抵抗の合計。
/// 下地の木材による熱の逃げは含まない、層だけの値。
pub fn u_value(list: &[Layer], surface: f64) -> f64 {
    let r: f64 = list
        .iter()
        .map(|l| match l.stuff {
            // 密閉されていない空気層の代表的な値
            Stuff::Air | Stuff::Stud => 0.09,
            Stuff::Membrane => 0.0,
            s => l.t / 1000.0 / s.info().lambda,
        })
        .sum();
    1.0 / (r + surface)
}

/// 層の構成の例：名前と、外（上）からの層
pub const SETS: [(&str, &[(Stuff, f64)]); 14] = [
    ("木造の外壁", &[(Stuff::Siding, 16.0), (Stuff::Air, 18.0), (Stuff::Plywood, 9.0), (Stuff::GlassWool, 105.0), (Stuff::Gypsum, 12.5)]),
    ("木造の外壁（付加断熱）", &[(Stuff::Siding, 16.0), (Stuff::Air, 18.0), (Stuff::Foam, 50.0), (Stuff::Plywood, 9.0), (Stuff::GlassWool, 105.0), (Stuff::Gypsum, 12.5)]),
    ("RC外断熱の壁", &[(Stuff::Metal, 0.5), (Stuff::Air, 20.0), (Stuff::Foam, 75.0), (Stuff::Concrete, 180.0), (Stuff::Plaster, 5.0)]),
    ("RC内断熱の壁", &[(Stuff::Tile, 10.0), (Stuff::Mortar, 20.0), (Stuff::Concrete, 180.0), (Stuff::Foam, 50.0), (Stuff::Gypsum, 9.5)]),
    ("間仕切り", &[(Stuff::Gypsum, 12.5), (Stuff::Stud, 65.0), (Stuff::Gypsum, 12.5)]),
    ("木造の床", &[(Stuff::Flooring, 12.0), (Stuff::Plywood, 24.0)]),
    ("RCの床", &[(Stuff::Flooring, 12.0), (Stuff::Mortar, 28.0), (Stuff::Concrete, 180.0)]),
    ("断熱した屋根", &[(Stuff::Metal, 0.5), (Stuff::Plywood, 12.0), (Stuff::Air, 30.0), (Stuff::Foam, 100.0)]),
    ("瓦屋根", &[(Stuff::Kawara, 20.0), (Stuff::Air, 15.0), (Stuff::Membrane, 1.0), (Stuff::Plywood, 12.0)]),
    ("木造の外壁（塗り壁）", &[(Stuff::Spray, 3.0), (Stuff::Mortar, 20.0), (Stuff::Air, 18.0), (Stuff::Plywood, 9.0), (Stuff::GlassWool, 105.0), (Stuff::Gypsum, 12.5), (Stuff::Paper, 1.0)]),
    ("畳の床", &[(Stuff::Tatami, 55.0), (Stuff::Plywood, 24.0)]),
    ("カーペットの床", &[(Stuff::Carpet, 7.0), (Stuff::Mortar, 30.0), (Stuff::Concrete, 180.0)]),
    ("石張りの床", &[(Stuff::Stone, 25.0), (Stuff::Mortar, 40.0), (Stuff::Concrete, 180.0)]),
    ("壁紙の間仕切り", &[(Stuff::Paper, 1.0), (Stuff::Gypsum, 12.5), (Stuff::Stud, 65.0), (Stuff::Gypsum, 12.5), (Stuff::Paper, 1.0)]),
];

pub fn set(n: usize) -> Vec<Layer> {
    SETS[n].1.iter().map(|(stuff, t)| Layer { stuff: *stuff, t: *t }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_order_and_heat_transfer() {
        for (i, a) in ALL.iter().enumerate() {
            assert_eq!(a.stuff as usize, i, "{}", a.name);
        }
        // 手計算：0.016/0.35 + 0.09 + 0.009/0.16 + 0.105/0.045 + 0.0125/0.221 + 0.15
        let r = 0.045714 + 0.09 + 0.05625 + 2.333333 + 0.056561 + 0.15;
        assert!((u_value(&set(0), 0.15) - 1.0 / r).abs() < 1e-4);
        assert_eq!(thickness(&set(0)), 160.5);
    }
}
