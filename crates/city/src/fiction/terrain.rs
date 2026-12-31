//! 山を含む広い範囲の地形。中心から離れるほど升目を大きくして、三角形の数を抑える。長さは m。
//!
//! 森や草地の色は、上から見た1枚の画像にして貼る。色ごとに立体を分けると、遠くから見たときに小さな断片が省かれて、穴があくため。

use crate::street::pick;
use light_bim::asset::{Shape3, Texture};
use anyhow::Result;
use glam::{DVec2, DVec3, IVec2, dvec2};
use rayon::prelude::*;
use std::collections::HashMap;

/// 0〜1 の値が、size ごとの格子の間でなめらかに変わる模様
pub fn noise(p: DVec2, size: f64, seed: usize) -> f64 {
    let q = p / size;
    // o は升目の角、f は升目の中の位置（0〜1）。s は、升目の境で傾きが急に変わらないように、f を滑らかな曲線で直した値。
    // 升目の4つの角に決まった乱数を置き、row で横に、最後の行で縦に補間する。
    let (o, f) = (q.floor(), q - q.floor());
    let s = f * f * (3.0 - 2.0 * f);
    let at = |i: f64, j: f64| pick((o.x + i + 50_000.0) as usize * 100_003 + (o.y + j + 50_000.0) as usize, seed);
    let row = |j: f64| at(0.0, j) + (at(1.0, j) - at(0.0, j)) * s.x;
    row(0.0) + (row(1.0) - row(0.0)) * s.y
}

/// 中心からの範囲（正方形の1辺の半分）と、その中の升目の大きさ、画像の1辺の画素の数
#[derive(Clone, Copy)]
pub struct Ring {
    pub half: f64,
    pub cell: f64,
    pub dots: u32,
}

/// 1つの範囲の地形
pub struct Sheet {
    /// 上から見た色
    pub image: Texture,
    /// 区画ごとの、立体の中心と形。素材の番号には、指定した番号に範囲の順番を足した値が入る。
    pub tiles: Vec<(DVec3, Shape3)>,
}

/// 地形の決め方
#[derive(Clone, Copy)]
pub struct Relief<'a> {
    pub at: DVec2,
    /// 内側から順に並べる。範囲はその升目の倍数、升目はすぐ内側の升目の倍数にする。
    pub rings: &'a [Ring],
    /// 地面の高さ
    pub z: &'a (dyn Fn(DVec2) -> f64 + Sync),
    /// 升目の中央の点から決める、そこに地形を作るかどうか
    pub shown: &'a (dyn Fn(DVec2) -> bool + Sync),
    pub color: &'a (dyn Fn(DVec2) -> [u8; 3] + Sync),
    /// いちばん内側の範囲の、素材の番号
    pub slot: u8,
    /// 区画の縁を、隣の下へ折り返す深さ（升目の大きさに対する割合）
    pub hem: f64,
}

/// 1つの立体にまとめる升目の、1辺の数
const TILE: i32 = 30;

impl Relief<'_> {
    /// 範囲ごとに、貼る画像と、立体に分けた地形を作る
    pub fn build(&self) -> Result<Vec<Sheet>> {
        (0..self.rings.len()).map(|k| Ok(Sheet { image: self.image(self.rings[k])?, tiles: self.tiles(k) })).collect()
    }

    /// 範囲1つ分の、地面の色の画像（真上から見たもの）
    fn image(&self, Ring { half, dots, .. }: Ring) -> Result<Texture> {
        let step = half * 2.0 / dots as f64;
        let px: Vec<u8> = (0..dots * dots).into_par_iter().flat_map_iter(|i| {
            (self.color)(self.at + dvec2((i % dots) as f64 + 0.5, (dots - 1 - i / dots) as f64 + 0.5) * step - half)
        }).collect();
        let mut out = std::io::Cursor::new(vec![]);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode(&px, dots, dots, image::ExtendedColorType::Rgb8)?;
        Texture::new(&out.into_inner(), dots)
    }

    /// 格子の点 i の高さ。外側の範囲との境では、外側の大きな升目の辺の上に点をそろえて、すき間が開かないようにする。
    fn height(&self, k: usize, i: IVec2) -> f64 {
        let Ring { half, cell, .. } = self.rings[k];
        let n = (half / cell).round() as i32;
        let of = |p: DVec2| (self.z)(self.at + p * cell);
        let p = i.as_dvec2();
        let Some(outer) = self.rings.get(k + 1).filter(|_| i.x.abs() == n || i.y.abs() == n) else { return of(p) };
        let c = (outer.cell / cell).round();
        let (lo, hi) = ((p / c).floor() * c, (p / c).ceil() * c);
        let t = (p - lo).max_element() / c;
        of(lo) + (of(hi) - of(lo)) * t
    }

    /// k 番目の範囲を、TILE ごとの立体に分ける。内側のもっと細かい範囲と重なる升目は除く。
    fn tiles(&self, k: usize) -> Vec<(DVec3, Shape3)> {
        let Ring { half, cell, .. } = self.rings[k];
        let n = (half / cell).round() as i32;
        let hole = k.checked_sub(1).map_or(0, |i| (self.rings[i].half / cell).round() as i32);
        let starts: Vec<IVec2> = (-n..n).step_by(TILE as usize).flat_map(|x| (-n..n).step_by(TILE as usize).map(move |y| IVec2::new(x, y))).collect();
        starts.par_iter().filter_map(|o| {
            let end = (*o + TILE).min(IVec2::splat(n));
            let on = |c: IVec2| {
                let inner = c.cmpge(IVec2::splat(-hole)).all() && c.cmplt(IVec2::splat(hole)).all();
                c.cmpge(*o).all() && c.cmplt(end).all() && !inner && (self.shown)(self.at + (c.as_dvec2() + 0.5) * cell)
            };
            self.tile(k, *o, end, on)
        }).collect()
    }

    /// 格子の o から end までの升目のうち、on の所の立体
    fn tile(&self, k: usize, o: IVec2, end: IVec2, on: impl Fn(IVec2) -> bool) -> Option<(DVec3, Shape3)> {
        let Ring { half, cell, .. } = self.rings[k];
        let mut pos: Vec<DVec3> = vec![];
        let mut s = Shape3::default();
        let mut seen: HashMap<(IVec2, IVec2), u32> = HashMap::new();
        // 格子の点 i。side が 0 でなければ、その向きの隣の下へ折り返した縁の点。
        let mut point = |s: &mut Shape3, i: IVec2, side: IVec2| {
            *seen.entry((i, side)).or_insert_with(|| {
                let p = self.at + i.as_dvec2() * cell;
                let q = p + side.as_dvec2() * cell * self.hem / 3.0;
                pos.push(q.extend(self.height(k, i) - if side == IVec2::ZERO { 0.0 } else { cell * self.hem }));
                let d = cell * 0.5;
                let slope = dvec2((self.z)(p + DVec2::X * d) - (self.z)(p - DVec2::X * d), (self.z)(p + DVec2::Y * d) - (self.z)(p - DVec2::Y * d)) / (2.0 * d);
                s.normal.push(light_bim::render::pack_normal((-slope).extend(1.0).normalize().as_vec3()));
                let uv = (p - self.at + half) / (2.0 * half);
                s.uv.push([uv.x as f32, 1.0 - uv.y as f32]);
                let [r, g, b] = (self.color)(p);
                s.tone.push(u32::from_le_bytes([r, g, b, 255]));
                s.mat.push(self.slot + k as u8);
                pos.len() as u32 - 1
            })
        };
        for c in (o.y..end.y).flat_map(|y| (o.x..end.x).map(move |x| IVec2::new(x, y))).filter(|c| on(*c)) {
            const CORNERS: [IVec2; 4] = [IVec2::new(0, 0), IVec2::new(1, 0), IVec2::new(1, 1), IVec2::new(0, 1)];
            let z = CORNERS.map(|d| self.height(k, c + d));
            let q = CORNERS.map(|d| point(&mut s, c + d, IVec2::ZERO));
            // 高さの差の小さい対角線で分けて、尾根や谷がぎざぎざにならないようにする
            s.idx.extend(if (z[0] - z[2]).abs() < (z[1] - z[3]).abs() { [q[0], q[1], q[2], q[0], q[2], q[3]] } else { [q[0], q[1], q[3], q[1], q[2], q[3]] });
            // 縁の折り返し。遠くから見て三角形が減り、縁が少しずれたときも、隣との間から奥が見えないようにする。
            for (i, side) in [IVec2::NEG_Y, IVec2::X, IVec2::Y, IVec2::NEG_X].into_iter().enumerate().filter(|e| !on(c + e.1)) {
                let j = (i + 1) % 4;
                let (a, b) = (point(&mut s, c + CORNERS[i], side), point(&mut s, c + CORNERS[j], side));
                s.idx.extend([q[i], a, b, q[i], b, q[j]]);
            }
        }
        if s.idx.is_empty() {
            return None;
        }
        let (lo, hi) = pos.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let mid = ((lo + hi) / 2.0 * 1000.0).round() / 1000.0;
        // 原点は、外接直方体の中心にそろえる
        let half = (hi - mid).max(mid - lo);
        s.pos = pos.iter().map(|p| (*p - mid).clamp(-half, half).as_vec3().into()).collect();
        Some((mid, s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RINGS: [Ring; 2] = [Ring { half: 80.0, cell: 10.0, dots: 64 }, Ring { half: 240.0, cell: 40.0, dots: 64 }];

    fn height(p: DVec2) -> f64 {
        (p.x / 37.0).sin() * 9.0 + (p.y / 23.0).cos() * 6.0
    }

    /// 折り返しを除いた三角形
    fn faces(at: DVec2) -> Vec<[DVec3; 3]> {
        let shown = |p: DVec2| (p - at).abs().max_element() > 20.0;
        let r = Relief { at, rings: &RINGS, z: &height, shown: &shown, color: &|_| [90, 100, 60], slot: 128, hem: 0.6 };
        (0..2).flat_map(|k| r.tiles(k)).flat_map(|(mid, s)| {
            assert!(s.mat.len() == s.pos.len() && s.uv.len() == s.pos.len() && s.normal.len() == s.pos.len() && s.tone.len() == s.pos.len());
            s.idx.chunks_exact(3).map(|t| [0, 1, 2].map(|i| glam::Vec3::from(s.pos[t[i] as usize]).as_dvec3() + mid)).collect::<Vec<_>>()
        }).filter(|t| t.iter().all(|p| ((p.truncate() - at) / 10.0).round().distance((p.truncate() - at) / 10.0) < 1e-3)).collect()
    }

    #[test]
    fn rings_of_different_cells_meet_without_gaps() {
        let at = dvec2(5.0, -5.0);
        let list = faces(at);
        let area: f64 = list.iter().map(|t| (t[1] - t[0]).cross(t[2] - t[0]).z / 2.0).sum();
        assert!((area - (480.0 * 480.0 - 40.0 * 40.0)).abs() < 0.1, "{area}");
        // 1つの面だけに属する辺は、外周、穴の縁、升目の変わる境だけにある。境では、大きな升目の辺の上に載る。
        let key = |p: DVec3| p.to_array().map(|v| (v * 100.0).round() as i64);
        let mut edges: HashMap<_, i32> = HashMap::new();
        for t in &list {
            for i in 0..3 {
                let (a, b) = (key(t[i]), key(t[(i + 1) % 3]));
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        for ((a, b), _) in edges.iter().filter(|e| *e.1 == 1) {
            let p = dvec2((a[0] + b[0]) as f64, (a[1] + b[1]) as f64) / 200.0;
            let mid = p - at;
            let far = mid.abs().max_element();
            assert!([20.0, 80.0, 240.0].iter().any(|r| (far - r).abs() < 1e-6), "{mid}");
            if (far - 80.0).abs() < 1e-6 {
                let q = if (mid.x.abs() - 80.0).abs() < 1e-6 { DVec2::Y } else { DVec2::X };
                let t = mid.dot(q).rem_euclid(40.0);
                let (l, h) = (height(p - q * t), height(p + q * (40.0 - t)));
                let want = l + (h - l) * t / 40.0;
                assert!(((a[2] + b[2]) as f64 / 200.0 - want).abs() < 0.02, "{mid}");
            }
        }
    }

    #[test]
    fn the_image_has_north_at_the_top() {
        let r = Relief { at: DVec2::ZERO, rings: &RINGS[..1], z: &height, shown: &|_| true, color: &|p| if p.y > 0.0 { [200, 0, 0] } else { [0, 0, 200] }, slot: 128, hem: 0.6 };
        let sheet = r.build().unwrap().remove(0);
        let (w, _, px) = sheet.image.full().unwrap();
        assert!(w == 64 && px[0] > 150 && px[2] < 60);
        let (mid, s) = &sheet.tiles[0];
        for ((p, uv), tone) in s.pos.iter().zip(&s.uv).zip(&s.tone) {
            let north = p[1] as f64 + mid.y > 1.0;
            assert!(!north || uv[1] < 0.5 && tone & 255 == 200);
        }
    }

    #[test]
    fn noise_is_smooth_and_in_range() {
        for i in 0..200 {
            let p = dvec2(i as f64 * 7.3 - 700.0, i as f64 * -3.1);
            let v = noise(p, 40.0, 3);
            assert!((0.0..=1.0).contains(&v) && (noise(p + 0.01, 40.0, 3) - v).abs() < 0.01);
        }
    }
}
