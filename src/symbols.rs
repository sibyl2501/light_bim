//! 平面に描く記号：ドアの開く範囲、引き戸の動く向き。単位は mm。

use crate::doc::{Body, Data, Fill, Id, Opening};
use glam::DVec2;

/// 高さ z で切った平面に現れる開口の記号（折れ線の集まり）
pub fn openings(data: &Data, level: Id) -> Vec<Vec<DVec2>> {
    let z = data.levels.get(&level).map_or(0.0, |l| l.z) + 1200.0;
    let mut out = vec![];
    for e in data.elements.values() {
        let (Body::Wall { a, top, openings, offset, .. }, Some(path)) = (&e.body, e.path()) else { continue };
        let base = data.z(a);
        if z < base || z > data.z(top) {
            continue;
        }
        for o in openings {
            // ドアは足元まで開いているので、切断面より低い開口も記号を描く
            if base + o.sill > z || base + o.sill + o.h < z - 700.0 {
                continue;
            }
            let at = |s: f64| path.point(s) + path.tangent(s).perp() * *offset;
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
            let (Body::Wall { a, openings, offset, .. }, path) = (&e.body, e.path()?) else { return None };
            let (o, base) = (openings.get(n)?, data.z(a));
            if base + o.sill > z || base + o.sill + o.h < z - 700.0 {
                return None;
            }
            let s = o.at + o.w / 2.0;
            let left = path.tangent(s).perp();
            // 窓は進行方向の右（反時計回りに描いた外壁では外）に書く
            let out = if !o.fill.is_window() && o.flip & 2 == 2 { left } else { -left };
            let half = data.types.get(&e.ty)?.section.size().0 / 2.0;
            Some((path.point(s) + left * *offset + out * half, out, text))
        })
        .collect()
}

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
