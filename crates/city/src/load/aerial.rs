//! 空中写真から、建物ごとの屋上の色を読む。
//!
//! 国土地理院の「写真」のタイル（1画素が約0.5m）に建物の輪郭を重ね、影を除いた中で、いちばん広い面の色を求める。
//! 求めた色は FINISHES の12種類のうち、いちばん近いものに置き換える。写真そのものはモデルに入れない。
//! 影に入って読めない建物には、近くの読めた建物の仕上げを割り当てる（推定）。

use crate::Frame;
use crate::gml::{self, Building};
use crate::land::{inside, pixel};
use crate::photo;
use crate::site::{METAL, Plan, center, plain};
use crate::street::pick;
use light_bim::doc::{Material, Role, Type};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, dvec2};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;

type Rgb = [u8; 3];

/// 屋上の仕上げの色。大阪の約1,400棟を読んだ結果の分布から決めた。
/// 灰色は、写真でいちばん多いので、明るさで5段階に分ける。薄い緑は、roof/photo.rs の COPPER と同じ色にして、見た目の種類を増やさない。
pub const FINISHES: [Rgb; 12] = [
    [98, 100, 101],  // 露出アスファルト防水、スレートなどの濃い灰色
    [122, 123, 122], // 汚れた保護コンクリート
    [150, 150, 146], // 保護コンクリート
    [182, 182, 177], // シート防水などの明るい灰色
    [216, 214, 206], // 遮熱塗料などの白
    [178, 162, 146], // 赤みのある明るい灰色
    [100, 126, 106], // 緑の塗膜防水
    [124, 150, 138], // 薄い緑の塗膜防水、緑青
    [118, 132, 146], // 青みのある灰色（折板、金属屋根）
    [78, 114, 148],  // 青い折板屋根
    [156, 90, 82],   // 赤い屋根
    [116, 98, 88],   // 茶色の屋根
];
/// 写真のズームレベルと、タイル1枚の画素の数
const ZOOM: u32 = 18;
const TILE: usize = 256;
/// これより暗い画素は、影とみなす
const SHADE: f64 = 82.0;

/// 写真のタイル。番号から RGB の並びを引く。
struct Photo(HashMap<(u32, u32), Vec<u8>>);

impl Photo {
    /// 画素の色。写真のない所では None。
    fn at(&self, p: DVec2) -> Option<Rgb> {
        let (x, y) = (p.x as usize, p.y as usize);
        let t = self.0.get(&((x / TILE) as u32, (y / TILE) as u32))?;
        let i = (y % TILE * TILE + x % TILE) * 3;
        Some([t[i], t[i + 1], t[i + 2]])
    }

    fn light(&self, p: DVec2) -> f64 {
        self.at(p).map_or(0.0, light)
    }

    /// 写真の屋根の、輪郭からのずれ（画素）。写真は建物の足元に位置を合わせてあるので、高い建物の屋根ほど外側にずれて写る。
    /// 輪郭の内と外の明るさの差がいちばん大きくなる位置を探す。高さは m。
    fn shift(&self, ring: &[DVec2], tall: f64) -> DVec2 {
        if tall < 15.0 {
            return DVec2::ZERO;
        }
        // 輪郭の上に約1.5mおきに取った点と、外向きか内向きの2画素
        let marks: Vec<(DVec2, DVec2)> = (0..ring.len()).flat_map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (long, side) = (a.distance(b), (b - a).normalize_or_zero().perp() * 2.0);
            let n = if long < 4.0 { 0 } else { (long / 3.0) as usize + 1 };
            (0..n).map(move |k| (a.lerp(b, (k as f64 + 0.5) / n as f64), side))
        }).collect();
        // 車や木の強い明暗に引きずられないように、1点の差には上限を付ける
        let score = |d: DVec2| marks.iter().map(|(p, n)| (self.light(*p + d + *n) - self.light(*p + d - *n)).abs().min(60.0)).sum::<f64>();
        // 測ったずれは、高さ1mにつき最大で約0.2画素だった
        let reach = (tall * 0.25).min(30.0);
        let n = (reach / 2.0) as i32;
        let steps = (-n..=n).flat_map(|x| (-n..=n).map(move |y| dvec2(x as f64, y as f64) * 2.0)).filter(|d| d.length() <= reach);
        let best = steps.map(|d| (score(d), d)).max_by(|a, b| a.0.total_cmp(&b.0));
        // はっきり良くならなければ、動かさない
        best.filter(|b| b.0 > score(DVec2::ZERO) * 1.25).map_or(DVec2::ZERO, |b| b.1)
    }

    /// 輪郭の中でいちばん広い面の色。影が多くて読めなければ None。輪郭は写真の画素の位置。
    fn read(&self, ring: &[DVec2], tall: f64) -> Option<Rgb> {
        let d = self.shift(ring, tall);
        let (lo, hi) = ring.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let (lo, hi) = (lo.floor().as_ivec2(), hi.ceil().as_ivec2());
        let all: Vec<Rgb> = (lo.y..hi.y).flat_map(|y| (lo.x..hi.x).map(move |x| dvec2(x as f64 + 0.5, y as f64 + 0.5))).filter(|p| inside(*p, ring)).filter_map(|p| self.at(p + d)).collect();
        let lit: Vec<Rgb> = all.iter().copied().filter(|c| light(*c) > SHADE).collect();
        if all.len() < 20 || lit.len() * 10 < all.len() * 3 {
            return None;
        }
        // 色を12段ごとの升に分け、隣の升も合わせて、画素のいちばん多い所を探す。設備や手すりの色は、ここで除かれる。
        let cell = |c: Rgb| c.map(|v| (v / 12) as i32);
        let mut count: HashMap<[i32; 3], usize> = HashMap::new();
        lit.iter().for_each(|c| *count.entry(cell(*c)).or_default() += 1);
        let close = |a: [i32; 3], b: [i32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 1);
        // 数が同じときも結果が変わらないように、升の番号でも順番を決める
        let peak = *count.keys().max_by_key(|a| (count.iter().filter(|b| close(**a, *b.0)).map(|b| b.1).sum::<usize>(), **a))?;
        let same: Vec<Rgb> = lit.iter().copied().filter(|c| close(cell(*c), peak)).collect();
        let mean = [0, 1, 2].map(|k| (same.iter().map(|c| c[k] as usize).sum::<usize>() / same.len()) as u8);
        // 影の多い建物で読めた暗い色は、屋上の色ではなく、影の縁の色のことが多い
        (light(mean) > 108.0 || lit.len() * 10 > all.len() * 7).then_some(mean)
    }
}

fn light(c: Rgb) -> f64 {
    (c[0] as f64 * 3.0 + c[1] as f64 * 6.0 + c[2] as f64) / 10.0
}

/// いちばん近い仕上げの番号。色みの違いは、明るさの違いより目立つので、重く数える。
fn nearest(c: Rgb) -> usize {
    let gap = |t: &Rgb| {
        let d: [f64; 3] = std::array::from_fn(|k| c[k] as f64 - t[k] as f64);
        let mean = d.iter().sum::<f64>() / 3.0;
        mean * mean + 3.0 * d.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
    };
    (0..FINISHES.len()).min_by(|a, b| gap(&FINISHES[*a]).total_cmp(&gap(&FINISHES[*b]))).unwrap_or(0)
}

/// 建物ごとの屋上の色を答える
pub struct Roofs {
    frame: Frame,
    photo: Photo,
    /// 写真から読めた建物の、中心と仕上げの番号
    known: Vec<(DVec2, usize)>,
}

impl Roofs {
    /// files は、名前が「x の番号-y の番号.jpg」の写真。なければ、どの建物の色も答えない。
    pub fn load(frame: Frame, files: &[PathBuf], all: &[Building]) -> Result<Roofs> {
        let tiles = files.par_iter().filter_map(|p| {
            let (x, y) = p.file_stem()?.to_str()?.split_once('-')?;
            Some(((x.parse().ok()?, y.parse().ok()?), p))
        }).map(|(at, p)| {
            let t = image::open(p).with_context(|| format!("{} を読めない", p.display()))?.to_rgb8().into_raw();
            ensure!(t.len() == TILE * TILE * 3, "{} の大きさが違う", p.display());
            Ok((at, t))
        }).collect::<Result<HashMap<_, _>>>()?;
        let mut out = Roofs { frame, photo: Photo(tiles), known: vec![] };
        if !out.photo.0.is_empty() {
            out.known = all.par_iter().filter_map(|b| {
                let foot = b.footprint();
                Some((center(&foot), out.read(&foot, tall(b))?))
            }).collect();
            let count: Vec<usize> = (0..FINISHES.len()).map(|k| out.known.iter().filter(|o| o.1 == k).count()).collect();
            println!("屋上の色  写真 {}枚  読めた建物 {} / {}  仕上げごとの数 {count:?}", out.photo.0.len(), out.known.len(), all.len());
        }
        Ok(out)
    }

    /// 写真から読んだ仕上げの番号
    fn read(&self, ring: &[DVec2], tall: f64) -> Option<usize> {
        let ring: Vec<DVec2> = ring.iter().map(|p| self.frame.globe(*p)).map(|(lat, lon)| pixel(ZOOM, lat, lon)).collect();
        self.photo.read(&ring, tall).map(nearest)
    }

    /// 輪郭 ring、高さ tall（m）の建物の、屋上の色。写真がなければ None。
    fn color(&self, ring: &[DVec2], tall: f64) -> Option<Rgb> {
        if self.known.is_empty() {
            return None;
        }
        let of = self.read(ring, tall).unwrap_or_else(|| {
            // 近い順に12棟のうちの1棟と同じにすると、近所の割合に合う
            let c = center(ring);
            let mut near: Vec<(f64, usize)> = self.known.iter().map(|k| (k.0.distance_squared(c), k.1)).collect();
            let n = near.len().min(12);
            near.select_nth_unstable_by(n - 1, |a, b| a.0.total_cmp(&b.0));
            near[..n].sort_by(|a, b| a.0.total_cmp(&b.0));
            near[(pick((c.x * 10.0) as i64 as usize ^ (c.y * 10.0) as i64 as usize, 83) * n as f64) as usize].1
        });
        Some(FINISHES[of])
    }

    /// 遠景の建物の屋上の色
    pub fn of(&self, b: &Building) -> Option<Rgb> {
        self.color(&b.footprint(), tall(b))
    }

    /// 細かく作る建物の屋上の色。photo.rs に配置まで読み取ってある建物では、そちらの色を使うので None。
    pub fn tint(&self, p: &Plan, tall: f64) -> Option<Rgb> {
        if photo::known(&p.name, &p.outline) { None } else { self.color(&p.outline, tall) }
    }
}

fn tall(b: &gml::Building) -> f64 {
    let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
    high - low
}

/// 目地のある保護コンクリートの色か。ほかは、目地のない防水や屋根とみなす。
pub fn paved(t: Rgb) -> bool {
    FINISHES[1..3].contains(&t)
}

/// 屋上の面の符号。色が分からなければ、保護コンクリートの色にする。
pub fn top(t: Option<Rgb>) -> Type {
    t.map_or_else(|| plain("屋上", Role::Roof, Material::Concrete, 14, [150, 150, 146], METAL), finish)
}

/// 屋上の色から作る符号。近くの建物も遠景も同じ符号を使い、見た目の種類を増やさない。
pub fn finish(t: Rgb) -> Type {
    plain(&format!("屋上 仕上げ {:02x}{:02x}{:02x}", t[0], t[1], t[2]), Role::Roof, Material::Concrete, 14, t, METAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1枚だけの写真。色を位置から決める。
    fn photo(f: impl Fn(usize, usize) -> Rgb) -> Photo {
        Photo([((0, 0), (0..TILE * TILE).flat_map(|i| f(i % TILE, i / TILE)).collect())].into())
    }

    fn square(x: f64, y: f64, size: f64) -> Vec<DVec2> {
        vec![dvec2(x, y), dvec2(x + size, y), dvec2(x + size, y + size), dvec2(x, y + size)]
    }

    #[test]
    fn reads_the_widest_lit_surface() {
        // 緑の床に、白い設備と影がある
        let p = photo(|x, y| if y < 62 { [30, 34, 40] } else if x < 58 { [230, 230, 226] } else { [100, 128, 106] });
        assert_eq!(p.read(&square(50.0, 50.0, 40.0), 10.0).map(nearest), Some(6));
        // 全体が影なら読まない。影の縁の暗い色も使わない。
        let p = photo(|_, y| if y < 75 { [40, 44, 50] } else { [90, 92, 92] });
        assert_eq!(p.read(&square(50.0, 50.0, 20.0), 10.0), None);
        assert_eq!(p.read(&square(50.0, 50.0, 40.0), 10.0), None);
        // 写真の外
        assert_eq!(p.read(&square(500.0, 50.0, 40.0), 10.0), None);
    }

    #[test]
    fn follows_the_roof_of_a_tall_building() {
        // 高さ60mの建物の屋根が、輪郭から 10画素ずれて写っている
        let p = photo(|x, y| if (60..90).contains(&x) && (50..80).contains(&y) { [216, 214, 206] } else { [110, 110, 108] });
        assert_eq!(p.shift(&square(50.0, 50.0, 30.0), 60.0), dvec2(10.0, 0.0));
        assert_eq!(p.shift(&square(50.0, 50.0, 30.0), 10.0), DVec2::ZERO);
    }

    #[test]
    fn grays_stay_gray() {
        for (c, k) in [([92, 96, 98], 0), ([146, 146, 140], 2), ([190, 190, 184], 3), ([226, 224, 214], 4), ([120, 134, 148], 8), ([160, 88, 80], 10)] {
            assert_eq!(nearest(c), k, "{c:?}");
        }
    }
}
