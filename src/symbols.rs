//! 平面に描く記号：ドアの開く範囲、引き戸の動く向き。単位は mm。

use crate::asset::Content;
use crate::doc::{Body, Data, Element, Fill, Id, Opening};
use glam::DVec2;

/// 取り込んだ立体にあけた開口。a から b へ進むときの左右は、壁の開口と同じ意味になる。
pub struct Placed {
    pub opening: Opening,
    pub a: DVec2,
    pub b: DVec2,
    /// 立体の下端の高さ。開口の sill はここから測る。
    pub base: f64,
    /// 立体の中を通る奥行き
    pub depth: f64,
}

/// 取り込んだ立体の開口を、建物の座標で返す
pub fn placed(data: &Data, e: &Element) -> Vec<Placed> {
    let Body::Mesh { at, angle, flip, shape, cuts } = &e.body else { return vec![] };
    let Some(Content::Shape(m)) = data.assets.get(shape).filter(|_| !cuts.is_empty()).map(|a| &a.content) else { return vec![] };
    let o = data.at(at);
    let low = crate::carve::span(m, DVec2::X).1[0];
    let to = |p: DVec2| o.truncate() + DVec2::from_angle(angle.to_radians()).rotate(if *flip { DVec2::new(-p.x, p.y) } else { p });
    cuts.iter().map(|c| {
        let (p, u) = (DVec2::new(c.at[0], c.at[1]), c.dir() * c.w / 2.0);
        // 反転した部材では左右が入れ替わるので、始点と終点、吊元を入れ替える
        let (a, b) = if *flip { (p + u, p - u) } else { (p - u, p + u) };
        Placed {
            opening: Opening { at: 0.0, sill: c.at[2] - c.h / 2.0 - low, w: c.w, h: c.h, fill: c.fill, flip: c.flip ^ *flip as u8 },
            a: to(a),
            b: to(b),
            base: o.z + low,
            depth: c.d,
        }
    }).collect()
}

/// 高さ z で切った平面に現れる開口の記号（折れ線の集まり）
pub fn openings(data: &Data, level: Id, shown: impl Fn(Id) -> bool) -> Vec<Vec<DVec2>> {
    let z = data.levels.get(&level).map_or(0.0, |l| l.z) + 1200.0;
    let mut out = vec![];
    for e in data.elements.values().filter(|e| shown(e.ty)) {
        for p in placed(data, e) {
            let sill = p.base + p.opening.sill;
            if sill <= z && sill + p.opening.h >= z - 700.0 {
                symbol(&p.opening, p.a, p.b, &mut out);
            }
        }
        let Body::Wall { a, top, openings, offset, .. } = &e.body else { continue };
        let Some(path) = e.path().filter(|_| !openings.is_empty()) else { continue };
        let base = data.z(a);
        if z < base || z > data.z(top) {
            continue;
        }
        for o in openings {
            // ドアは足元まで開いているので、切断面より低い開口も記号を描く
            if base + o.sill > z || base + o.sill + o.h < z - 700.0 {
                continue;
            }
            // 傾いた壁では、切断面の高さでの位置に書く
            let k = e.lean();
            let shift = *offset * k.hypot(1.0) + k * (z - base).clamp(o.sill, o.sill + o.h);
            let at = |s: f64| path.point(s) + path.tangent(s).perp() * shift;
            symbol(o, at(o.at), at(o.at + o.w), &mut out);
        }
    }
    out
}

/// 建具の記号を書く位置：(壁の面の点, 壁から離れる向き, 記号)。ドアの開く側とは反対に置く。
pub fn marks(data: &Data, level: Id) -> Vec<(DVec2, DVec2, String)> {
    let z = data.levels.get(&level).map_or(0.0, |l| l.z) + 1200.0;
    let (_, marks) = crate::tables::fittings(data);
    marks
        .into_iter()
        .filter_map(|((id, n), text)| {
            let e = data.elements.get(&id)?;
            if let Some(p) = placed(data, e).get(n) {
                let (o, sill) = (p.opening, p.base + p.opening.sill);
                let left = (p.b - p.a).normalize_or_zero().perp();
                let out = if !o.fill.is_window() && o.flip & 2 == 2 { left } else { -left };
                return (sill <= z && sill + o.h >= z - 700.0).then_some(((p.a + p.b) / 2.0 + out * p.depth / 2.0, out, text));
            }
            let (Body::Wall { a, openings, offset, .. }, path) = (&e.body, e.path()?) else { return None };
            let (o, base) = (openings.get(n)?, data.z(a));
            if base + o.sill > z || base + o.sill + o.h < z - 700.0 {
                return None;
            }
            let s = o.at + o.w / 2.0;
            let left = path.tangent(s).perp();
            // 窓は進行方向の右（反時計回りに描いた外壁では外）に書く
            let out = if !o.fill.is_window() && o.flip & 2 == 2 { left } else { -left };
            let k = e.lean();
            let half = data.types.get(&e.ty)?.section.size().0 / 2.0 * k.hypot(1.0);
            let shift = *offset * k.hypot(1.0) + k * (z - base).clamp(o.sill, o.sill + o.h);
            Some((path.point(s) + left * shift + out * half, out, text))
        })
        .collect()
}

/// 開口1つの記号。a は始点側の端、b は終点側の端。
fn symbol(o: &Opening, a: DVec2, b: DVec2, out: &mut Vec<Vec<DVec2>>) {
    let (hinge_end, right) = (o.flip & 1 == 1, o.flip & 2 == 2);
    let along = (b - a).normalize_or_zero();
    let side = along.perp() * if right { -1.0 } else { 1.0 };
    let width = a.distance(b);
    // 吊元 h から閉じた戸先 t までの戸を、side の側へ90度開いた線と弧
    let mut leaf = |h: DVec2, t: DVec2| {
        let r = h.distance(t);
        let shut = (t - h) / r.max(1.0);
        let arc = (0..=12).map(|i| {
            let (s, c) = (i as f64 / 12.0 * std::f64::consts::FRAC_PI_2).sin_cos();
            h + (side * c + shut * s) * r
        });
        out.push(std::iter::once(h).chain(arc).collect());
    };
    match o.fill {
        Fill::Door => if hinge_end { leaf(b, a) } else { leaf(a, b) },
        Fill::GlassDoor if width <= 1200.0 => if hinge_end { leaf(b, a) } else { leaf(a, b) },
        Fill::DoubleDoor | Fill::GlassDoor => {
            let m = (a + b) / 2.0;
            leaf(a, m);
            leaf(b, m);
        }
        Fill::Folding => {
            // 折れ戸：たたみかけた戸のジグザグ
            let n = ((width / 1500.0).round().max(1.0) * 2.0) as i32;
            let pitch = width / n as f64;
            let zig = (0..=n).map(|i| {
                // 折れ目ごとに、開く側へ出る
                a + along * (pitch * i as f64 * 0.8) + if i % 2 == 1 { side * pitch * 0.6 } else { DVec2::ZERO }
            });
            out.push(zig.collect());
        }
        Fill::SlideDoor => {
            // 引き込む側へ伸びる戸の位置と矢印
            let (h, d) = if hinge_end { (b, along) } else { (a, -along) };
            let off = side * 90.0;
            let end = h + d * width;
            out.push(vec![h + off, end + off]);
            out.push(vec![end + off - d * 160.0 + side * 60.0, end + off, end + off - d * 160.0 - side * 60.0]);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swing_follows_hinge_and_side() {
        let (a, b) = (DVec2::ZERO, DVec2::new(900.0, 0.0));
        let end = |flip| {
            let mut v = vec![];
            symbol(&Opening { at: 0.0, sill: 0.0, w: 900.0, h: 2100.0, fill: Fill::Door, flip }, a, b, &mut v);
            // 折れ線は、吊元 → 開いた戸先 → 弧 → 閉じた戸先
            (v[0][0], v[0][1].round(), v[0][v[0].len() - 1].round())
        };
        assert_eq!(end(0), (a, DVec2::new(0.0, 900.0), b));
        assert_eq!(end(1), (b, DVec2::new(900.0, 900.0), a));
        assert_eq!(end(2).1, DVec2::new(0.0, -900.0));
        assert_eq!(end(3).1, DVec2::new(900.0, -900.0));
    }
}
