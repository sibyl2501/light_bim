//! IFC の立体の形を調べ、壁、線材、板として読み取る。読み取れない形は、三角形の立体にまとめる。
//! 使う順番と、部材の種類ごとの選び方は、ifc_read.rs の Tools::convert にある。

use crate::asset::Shape3;
use crate::doc::*;
use crate::ifc_geom::{Geo, Piece, Profile, Tris};
use crate::ifc_info::Key;
use crate::path::bulge_through;
use crate::region::Ring;
use crate::roof::{area, simplify};
use glam::{DAffine3, DVec2, DVec3, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// 立体を分けた部分の、三角形と見た目
pub(super) type Lump = Vec<(Tris, Option<Key>)>;

/// 座標は建物全体での mm
pub(super) enum Raw {
    Member { a: DVec3, b: DVec3, roll: f64, section: Section },
    /// lean は高さあたりの左へのずれ
    Wall { a: DVec2, b: DVec2, bulge: f64, z: (f64, f64), t: f64, openings: Vec<Opening>, attach: bool, lean: f64 },
    /// at は上面の点
    Slab { at: DVec3, outline: Ring, holes: Vec<Ring>, slope: DVec2, t: f64 },
    /// at を原点に、z 軸まわりに angle 度回した座標での形
    Mesh { at: DVec3, angle: f64, half: f64, parts: Arc<Lump> },
}

/// 高さが一定の、鉛直な板の輪郭から、壁の芯と厚さを求める
pub(super) fn core(ring: &[DVec2]) -> Option<(DVec2, DVec2, f64, f64)> {
    let r = if ring.len() > 6 { ring.to_vec() } else { simplify(ring) };
    let n = r.len();
    if n < 4 || n % 2 == 1 {
        return None;
    }
    // 両側の面の点が向かい合うように組にする
    let mut best: Option<(f64, Vec<DVec2>, f64)> = None;
    // 輪郭の n 個の点は、片側の面を進み、端で折り返して、反対側の面を戻る。
    // どこで折り返すかは決まっていないので、始まりの点 k を順に変えて、厚さが一定になる組み方を探す。
    for k in 0..n / 2 {
        let pair: Vec<(DVec2, DVec2)> = (0..n / 2).map(|i| (r[(k + i) % n], r[(k + n - 1 - i) % n])).collect();
        let t = pair[0].0.distance(pair[0].1);
        if t < 1.0 || pair.iter().any(|p| (p.0.distance(p.1) - t).abs() > 0.5) {
            continue;
        }
        let mid: Vec<DVec2> = pair.iter().map(|p| (p.0 + p.1) / 2.0).collect();
        let len: f64 = mid.windows(2).map(|w| w[0].distance(w[1])).sum();
        // 端が直角に切られているものだけを壁とみなす
        let square = mid.len() < 2 || (pair[0].0 - pair[0].1).normalize().dot((mid[1] - mid[0]).normalize_or_zero()).abs() < 0.15;
        if square && best.as_ref().is_none_or(|b| len > b.0) {
            best = Some((len, mid, t));
        }
    }
    let (len, mid, t) = best.filter(|b| b.0 >= b.2 * 0.999)?;
    let (a, b) = (mid[0], mid[mid.len() - 1]);
    if mid.len() == 2 {
        return Some((a, b, 0.0, t));
    }
    let bulge = bulge_through(a, b, mid[mid.len() / 2]);
    let path = crate::path::Path::new(a, b, bulge);
    // 途中の点がすべて1つの円弧に乗るか
    (mid.iter().all(|p| path.nearest(*p).0 < 5.0) && (path.len() / len - 1.0).abs() < 0.02).then_some((a, b, bulge, t))
}

/// 断面の輪郭を、建物全体の座標での点にする
pub(super) fn lift(at: &DAffine3, p: &Profile, ring: &[DVec2]) -> Vec<DVec3> {
    ring.iter().map(|q| at.transform_point3(p.place.transform_point2(*q).extend(0.0))).collect()
}

/// 押し出しの形を、壁（始点、終点、厚さ、高さ）として読む
pub(super) fn wall(p: &Piece) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = &p.geo else { return None };
    let ring = lift(at, profile, &profile.rings[0]);
    let z = ring[0].z;
    let upright = dir.truncate().length() < 1e-3 * dir.length();
    if profile.rings.len() > 1 || dir.z.abs() < 0.4 * dir.length() || ring.iter().any(|q| (q.z - z).abs() > 0.5) {
        return None;
    }
    // 傾いた壁では、下の端の輪郭を使う
    let foot = if !upright && dir.z < 0.0 { dir.truncate() } else { DVec2::ZERO };
    let flat: Vec<DVec2> = ring.iter().map(|q| q.truncate() + foot).collect();
    let (mut a, mut b, mut bulge, mut t) = core(&flat)?;
    // 線の向きは、断面の座標の x 軸にそろえる
    let x = at.transform_vector3(DVec3::X).truncate();
    if (b - a).dot(x) < -1e-6 {
        (a, b, bulge) = (b, a, -bulge);
    }
    let mut lean = 0.0;
    if !upright {
        let (d, shift) = ((b - a).normalize_or_zero(), dir.truncate() / dir.z);
        // 壁の面に直角な向きにだけ倒れているものを、傾いた壁とみなす
        if bulge != 0.0 || shift.dot(d).abs() > 1e-3 {
            return None;
        }
        lean = shift.dot(d.perp());
        t /= lean.hypot(1.0);
    }
    let z = (z.min(z + dir.z), z.max(z + dir.z));
    (t <= 1500.0).then(|| Raw::Wall { a, b, bulge, z, t: (t * 100.0).round() / 100.0, openings: vec![], attach: false, lean })
}

/// 両面が平らで、上端の形だけが違う壁（妻壁など）。上端は屋根に合わせる。
pub(super) fn panel(p: &Piece, place: &DAffine3) -> Option<Raw> {
    // 立体どうしの引き算でできた穴や欠きは、上端の形だけでは表せない
    if p.carved {
        return None;
    }
    let t = p.geo.tris();
    let x = place.matrix3.x_axis.truncate().try_normalize()?;
    if place.matrix3.z_axis.z < 0.999 || t.pos.is_empty() {
        return None;
    }
    let o = place.translation.truncate();
    let local: Vec<DVec3> = t.pos.iter().map(|q| {
        let d = q.truncate() - o;
        DVec3::new(d.dot(x), d.dot(x.perp()), q.z)
    }).collect();
    let (lo, hi) = local.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), q| (l.min(*q), h.max(*q)));
    let size = hi - lo;
    let faces = local.iter().all(|q| q.y - lo.y < 1.0 || hi.y - q.y < 1.0);
    if !faces {
        return leaning(&t, o, x);
    }
    if size.y > 1000.0 || size.x < size.y || size.z < 100.0 {
        return None;
    }
    let mid = (lo.y + hi.y) / 2.0;
    let at = |s: f64| o + x * s + x.perp() * mid;
    // 上端が水平か。角の留めで、両端が厚さの分だけ斜めになっていてもよい。
    let span = |f: &dyn Fn(&&DVec3) -> bool| local.iter().filter(f).fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x)));
    let top = span(&|q| hi.z - q.z < 1.0);
    let whole = local.iter().all(|q| q.z - lo.z < 1.0 || hi.z - q.z < 1.0) && top.0 - lo.x < size.y + 1.0 && hi.x - top.1 < size.y + 1.0;
    // 傾いた壁に合わせて、端だけが斜めになった壁
    if let Some(w) = (!whole).then(|| leaning(&t, o, x)).flatten() {
        return Some(w);
    }
    // 下の角がそろっていなければ、上端以外の形も違う
    let feet = local.iter().filter(|q| q.z - lo.z < 1.0).fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x)));
    if feet.0 - lo.x > 1.0 || hi.x - feet.1 > 1.0 {
        return None;
    }
    // 留めの角では、両側の面の端の中央が芯の端になる
    let (right, left) = (span(&|q| q.y - lo.y < 1.0), span(&|q| hi.y - q.y < 1.0));
    let (s0, s1) = ((right.0 + left.0) / 2.0, (right.1 + left.1) / 2.0);
    let t0 = (size.y * 100.0).round() / 100.0;
    Some(Raw::Wall { a: at(s0), b: at(s1), bulge: 0.0, z: (lo.z, hi.z), t: t0, openings: vec![], attach: !whole, lean: 0.0 })
}

/// 6つ以下の平面だけでできた形か。角を厳密に求める計算は、窓の多い外壁では1つに数秒かかるので、先に除くために使う。
pub(super) fn six_faced(t: &Tris) -> bool {
    // 座標の丸めで折れた面も1枚とみなすための幅（mm）
    const LOOSE: f64 = 5.0;
    let mut tris: Vec<(f64, [DVec3; 3], DVec3)> = t.idx.chunks_exact(3).map(|i| {
        let p = [0, 1, 2].map(|k| t.pos[i[k] as usize]);
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        (n.length(), p, n)
    }).filter(|t| t.0 > 1e-6).collect();
    // 広い三角形から順に面を決めると、小さな三角形の向きの誤差に影響されない
    tris.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let mut planes: Vec<(DVec3, DVec3)> = vec![];
    for (size, p, n) in tris {
        if !planes.iter().any(|(o, m)| p.iter().all(|q| (*q - *o).dot(*m).abs() < LOOSE)) {
            planes.push((p[0], n / size));
            if planes.len() > 6 {
                return false;
            }
        }
    }
    true
}

/// 傾いた壁か、傾いた壁に合わせて端を斜めに切った壁。上端と下端が水平で、角が8つのもの。
pub(super) fn leaning(t: &Tris, o: DVec2, x: DVec2) -> Option<Raw> {
    if !six_faced(t) {
        return None;
    }
    let corners = crate::carve::corners(t)?;
    let local: Vec<DVec3> = corners.iter().map(|q| {
        let d = q.truncate() - o;
        DVec3::new(d.dot(x), d.dot(x.perp()), q.z)
    }).collect();
    let (z0, z1) = local.iter().fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.z), a.1.max(q.z)));
    // 高さ z にある4つの角：手前の面の (左端, 右端, 位置) と、奥の面の同じもの
    let level = |z: f64| -> Option<[[f64; 3]; 2]> {
        let mut v: Vec<&DVec3> = local.iter().filter(|q| (q.z - z).abs() < 1.0).collect();
        v.sort_by(|a, b| a.y.total_cmp(&b.y));
        let [a, b, c, d] = v[..] else { return None };
        ((a.y - b.y).abs() < 1.0 && (c.y - d.y).abs() < 1.0).then(|| [(a, b), (c, d)].map(|(p, q)| [p.x.min(q.x), p.x.max(q.x), (p.y + q.y) / 2.0]))
    };
    let ([near, far], [up, back]) = (level(z0)?, level(z1)?);
    let (wide, height) = (far[2] - near[2], z1 - z0);
    let lean = (up[2] - near[2]) / height.max(1.0);
    // 厚さの変わる立体は、上と下で幅が違う
    if local.len() != 8 || (back[2] - up[2] - wide).abs() > 1.0 || wide > 1500.0 || wide < 1.0 || height < 100.0 || lean.abs() > 1.8 {
        return None;
    }
    let (s0, s1, mid) = ((near[0] + far[0]) / 2.0, (near[1] + far[1]) / 2.0, (near[2] + far[2]) / 2.0);
    let at = |s: f64| o + x * s + x.perp() * mid;
    let t = (wide / lean.hypot(1.0) * 100.0).round() / 100.0;
    (s1 - s0 >= wide).then(|| Raw::Wall { a: at(s0), b: at(s1), bulge: 0.0, z: (z0, z1), t, openings: vec![], attach: false, lean })
}

/// 押し出しの形を、線材（軸と断面）として読む
pub(super) fn member(p: &Piece) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = &p.geo else { return None };
    let mut turn = profile.place;
    let section = match profile.section {
        Some(s) => s,
        // 長方形に描かれた輪郭は、矩形の断面として読む
        None if profile.rings.len() == 1 => {
            let r = simplify(&profile.rings[0]);
            let [a, b, c, d] = r[..] else { return None };
            if (a + c).distance(b + d) > 0.1 || (b - a).normalize().dot((c - b).normalize()).abs() > 1e-4 {
                return None;
            }
            let mid = profile.place.transform_point2((a + c) / 2.0);
            let x = profile.place.transform_vector2(b - a).normalize();
            // 輪郭を描き始めた辺によらず、x 軸に近い方を幅とする
            let (x, w, h) = if x.x.abs() >= x.y.abs() { (x, a.distance(b), b.distance(c)) } else { (x.perp(), b.distance(c), a.distance(b)) };
            turn = glam::DAffine2::from_cols(x, x.perp(), mid);
            Section::Rect { b: (w * 100.0).round() / 100.0, h: (h * 100.0).round() / 100.0 }
        }
        None => return None,
    };
    let d = dir.try_normalize()?;
    let (wide, tall) = (at.transform_vector3(turn.matrix2.x_axis.extend(0.0)), at.transform_vector3(turn.matrix2.y_axis.extend(0.0)));
    if wide.dot(d).abs() > 1e-3 || (wide.length() - 1.0).abs() > 1e-3 {
        return None;
    }
    // 端を鉛直に切った勾配のある部材では、軸に直角に測ったせいに直す
    // skew は、断面の縦の向きと軸の向きの内積。0 なら、断面は軸に直角になっている。
    let skew = tall.dot(d);
    let section = match section {
        s if skew.abs() <= 1e-3 => s,
        Section::Rect { b, h } if skew.abs() < 0.97 => Section::Rect { b, h: (h * (1.0 - skew * skew).sqrt() * 100.0).round() / 100.0 },
        _ => return None,
    };
    let tall = (tall - d * skew).normalize();
    let mut a = at.transform_point3(turn.translation.extend(0.0));
    let mut b = a + *dir;
    let roll = if a.truncate().distance(b.truncate()) < 1.0 {
        if b.z < a.z {
            std::mem::swap(&mut a, &mut b);
        }
        wide.truncate().to_angle()
    } else {
        let side = DVec3::Z.cross(d).normalize();
        let up = d.cross(side);
        d.dot(up.cross(tall)).atan2(up.dot(tall))
    };
    // 断面は180度回しても同じ
    let half = std::f64::consts::PI;
    let roll = (roll + half / 2.0).rem_euclid(half) - half / 2.0;
    let roll = (roll.to_degrees() * 1e4).round() / 1e4;
    Some(Raw::Member { a, b, roll, section })
}

/// 平らな板。傾いた板では、上面の輪郭を平面に投影する。
pub(super) fn plate(g: &Geo) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = g else { return None };
    let mut n = at.matrix3.z_axis.try_normalize()?;
    if n.z < 0.0 {
        n = -n;
    }
    let t = dir.dot(n).abs();
    if n.z < 0.2 || t < 0.1 {
        return None;
    }
    // 上の面は、押し出しの始まりと終わりのうち高い方
    let up = if dir.dot(n) > 0.0 { *dir } else { DVec3::ZERO };
    let ring = |r: &Vec<DVec2>, ccw: bool| -> Ring {
        let mut v: Vec<DVec2> = lift(at, profile, r).iter().map(|q| (*q + up).truncate()).collect();
        if (area(&v) > 0.0) != ccw {
            v.reverse();
        }
        simplify(&v).into_iter().map(Into::into).collect()
    };
    let outline = ring(&profile.rings[0], true);
    let p = lift(at, profile, &profile.rings[0])[0] + up;
    // 面に直角な向き n から、x、y 方向に1進んだときの上がりを求める
    let slope = DVec2::new(-n.x / n.z, -n.y / n.z);
    let slope = if slope.length() < 1e-6 { DVec2::ZERO } else { slope };
    let holes = profile.rings[1..].iter().map(|r| ring(r, false)).collect();
    (outline.len() >= 3).then(|| Raw::Slab { at: p, outline, holes, slope, t: (t * 100.0).round() / 100.0 })
}

/// 三角形の集まりの中心を求め、そこを原点にする。戻り値は、動かした形、中心、中心から角までの長さ。
pub(super) fn centered(mut parts: Lump) -> Option<(Arc<Lump>, DVec3, f64)> {
    let (lo, hi) = parts.iter().flat_map(|l| &l.0.pos).fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    if lo.x > hi.x {
        return None;
    }
    // 中心は丸めない。丸めると、斜めに置いた部材では位置の端数が形に残り、同じ形どうしでも一致しなくなる。
    let mid = (lo + hi) / 2.0;
    parts.iter_mut().flat_map(|p| &mut p.0.pos).for_each(|p| *p -= mid);
    Some((parts.into(), mid, (hi - lo).length() / 2.0))
}

/// 四捨五入。ちょうど半分の値は、計算の誤差で上下が入れ替わらないように、必ず切り上げる。
/// IFC の座標は 0.001mm 単位で書かれることが多く、0.01mm 単位に丸めるときに、半分の値がよく現れる。
pub(super) fn steady(p: DVec3) -> DVec3 {
    (p + 0.5 + 1e-5).floor()
}

/// 立体の中で、いちばん広い面に使われている材料。遠くにある部材は箱で描くので、その箱の色になる。
/// 材料のない面が混ざる立体では、その面まで同じ色になってしまうので決めない。透ける材料は、箱には向かないので除く。
pub(super) fn main_paint(parts: &Lump, slots: &[Option<usize>], clear: impl Fn(usize) -> bool) -> Option<usize> {
    let mut area: BTreeMap<usize, f64> = BTreeMap::new();
    for ((t, _), slot) in parts.iter().zip(slots).filter(|p| !p.0.0.idx.is_empty()) {
        let [a, b] = [1, 2].map(|k| move |i: &[u32]| t.pos[i[k] as usize] - t.pos[i[0] as usize]);
        *area.entry((*slot)?).or_default() += t.idx.chunks_exact(3).map(|i| a(i).cross(b(i)).length()).sum::<f64>();
    }
    area.into_iter().filter(|a| !clear(a.0)).max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// 取り込んだ立体の形にまとめる。mat は、部分の順番から素材の番号を引く。
pub(super) fn shape(parts: &Lump, mat: impl Fn(usize) -> u8) -> Shape3 {
    let mut s = Shape3::default();
    for (k, (t, _)) in parts.iter().enumerate() {
        // 同じ位置の頂点をまとめ、面積のなくなった三角形を除く
        let mut at: HashMap<[u32; 3], u32> = HashMap::new();
        let map: Vec<u32> = t.pos.iter().map(|p| {
            let q = (steady(*p * 100.0) / 1e5).as_vec3() + Vec3::ZERO;
            *at.entry(q.to_array().map(f32::to_bits)).or_insert_with(|| {
                s.pos.push(q.into());
                s.mat.push(mat(k));
                s.pos.len() as u32 - 1
            })
        }).collect();
        let tris = t.idx.chunks_exact(3).map(|i| [map[i[0] as usize], map[i[1] as usize], map[i[2] as usize]]);
        s.idx.extend(tris.filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).flatten());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 6つの面でできた形だけを、傾いた壁の候補に残す
    #[test]
    fn six_faced_shapes_are_told_from_the_rest() {
        let solid = |p: &[DVec2]| {
            let n = p.len() as u32;
            let pos = [0.0, 3000.0].iter().flat_map(|z| p.iter().map(|q| q.extend(*z))).collect();
            let mut idx: Vec<u32> = (1..n - 1).flat_map(|k| [0, k + 1, k, n, n + k, n + k + 1]).collect();
            idx.extend((0..n).flat_map(|a| { let b = (a + 1) % n; [a, b, n + b, a, n + b, n + a] }));
            Tris { pos, idx }
        };
        let quad = [DVec2::ZERO, DVec2::new(4000.0, 0.0), DVec2::new(3900.0, 150.0), DVec2::new(100.0, 150.0)];
        assert!(six_faced(&solid(&quad)));
        let five = [DVec2::ZERO, DVec2::new(4000.0, 0.0), DVec2::new(4000.0, 150.0), DVec2::new(2000.0, 400.0), DVec2::new(0.0, 150.0)];
        assert!(!six_faced(&solid(&five)));
    }

    #[test]
    fn walls_are_read_from_rectangles_and_arcs() {
        let p = |v: &[[f64; 2]]| v.iter().map(|p| DVec2::from(*p)).collect::<Vec<_>>();
        let (a, b, bulge, t) = core(&p(&[[0.0, -100.0], [5000.0, -100.0], [5000.0, 100.0], [0.0, 100.0]])).unwrap();
        assert_eq!((a.distance(b), bulge, t), (5000.0, 0.0, 200.0));
        // L字や、壁にならない形は受け付けない
        assert!(core(&p(&[[0.0, 0.0], [3000.0, 0.0], [3000.0, 200.0], [200.0, 200.0], [200.0, 3000.0], [0.0, 3000.0]])).is_none());
        let arc = |r: f64| (0..=12).map(move |i| DVec2::from_angle(i as f64 / 12.0 * 1.5) * r);
        let ring: Vec<DVec2> = arc(5100.0).chain(arc(4900.0).collect::<Vec<_>>().into_iter().rev()).collect();
        let (a, b, bulge, t) = core(&ring).unwrap();
        let path = crate::path::Path::new(a, b, bulge);
        assert!((path.len() - 7500.0).abs() < 1.0 && (t - 200.0).abs() < 1e-6, "{} {t}", path.len());
    }
}
