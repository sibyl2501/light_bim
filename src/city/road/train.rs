//! 大阪駅と大阪梅田駅に停まっている電車。長さは m。

use crate::city::roads::steps;
use crate::city::site::{METAL, Yard, plain};
use crate::city::soup::Soup;
use crate::city::street::{Spread, pick};
use crate::doc::*;
use crate::geometry::{BASE, SCREEN, WINDOW};
use glam::{DVec2, DVec3};

/// 電車1両。原点は、レールの上の、車両の中央。
fn car(line: bool) -> (Soup, Soup) {
    let (mut body, mut band) = (Soup::default(), Soup::default());
    let x = DVec2::X;
    body.block(DVec3::ZERO, x, DVec3::new(-9.6, -1.4, 0.95), DVec3::new(9.6, 1.4, 3.6), BASE);
    body.block(DVec3::ZERO, x, DVec3::new(-9.4, -1.15, 3.6), DVec3::new(9.4, 1.15, 3.8), BASE);
    for x0 in [-6.6, 6.6] {
        body.block(DVec3::ZERO, x, DVec3::new(x0 - 1.7, -1.1, 0.1), DVec3::new(x0 + 1.7, 1.1, 0.95), SCREEN);
        body.block(DVec3::ZERO, x, DVec3::new(x0 - 1.5, -0.8, 3.8), DVec3::new(x0 + 1.5, 0.8, 4.05), BASE);
    }
    for s in [-1.0, 1.0] {
        body.block(DVec3::ZERO, x, DVec3::new(-9.2, s * 1.405 - 0.01, 1.95), DVec3::new(9.2, s * 1.405 + 0.01, 2.85), WINDOW);
        if line {
            band.block(DVec3::ZERO, x, DVec3::new(-9.6, s * 1.41 - 0.01, 1.55), DVec3::new(9.6, s * 1.41 + 0.01, 1.85), BASE);
            band.block(DVec3::ZERO, x, DVec3::new(-9.6, s * 1.41 - 0.01, 2.95), DVec3::new(9.6, s * 1.41 + 0.01, 3.1), BASE);
        }
    }
    (body, band)
}

/// 端のつながる線路をつなぐ。分岐では、向きの変わらない方へ進む。
fn joined(tracks: &[Vec<DVec2>]) -> Vec<Vec<DVec2>> {
    let mut left: Vec<Vec<DVec2>> = tracks.to_vec();
    let mut out = vec![];
    while let Some(mut l) = left.pop() {
        for _ in 0..2 {
            loop {
                let (e, d) = (l[l.len() - 1], (l[l.len() - 1] - l[l.len() - 2]).normalize_or_zero());
                let ahead = |t: &Vec<DVec2>| {
                    let n = t.len();
                    if t[0].distance(e) < 0.05 { (t[1] - t[0]).normalize_or_zero().dot(d) } else if t[n - 1].distance(e) < 0.05 { (t[n - 2] - t[n - 1]).normalize_or_zero().dot(d) } else { -1.0 }
                };
                let Some((i, s)) = left.iter().enumerate().map(|(i, t)| (i, ahead(t))).max_by(|a, b| a.1.total_cmp(&b.1)) else { break };
                if s < 0.97 {
                    break;
                }
                let mut t = left.swap_remove(i);
                if t[0].distance(e) >= 0.05 {
                    t.reverse();
                }
                l.extend(&t[1..]);
            }
            l.reverse();
        }
        out.push(l);
    }
    out.sort_by(|a, b| length(b).total_cmp(&length(a)));
    out
}

/// 線の長さ
pub fn length(l: &[DVec2]) -> f64 {
    l.windows(2).map(|s| s[0].distance(s[1])).sum()
}

/// 駅に停まっている電車。rail は線路の高架の床の高さ、free は電車を置ける所か。
pub fn build(s: &mut Yard, tracks: &[Vec<DVec2>], rail: f64, free: impl Fn(DVec2) -> bool) {
    use Material::Steel as ST;
    let lines = joined(tracks);
    // 阪急の線路は、駅ビルの北の端から先に見えている。JR との境は、大阪梅田駅の南の端。
    let hankyu = |p: DVec2| p.y > 260.0 && p.x < 260.0;
    let silver = s.ty(plain("電車 銀", Role::Object, ST, 39, [196, 198, 200], METAL));
    let maroon = s.ty(plain("電車 マルーン", Role::Object, ST, 6, [92, 32, 34], METAL));
    let bands = [[226, 98, 28], [30, 92, 168], [226, 98, 28], [92, 134, 60]].map(|c: [u8; 3]| s.ty(plain(&format!("電車の帯 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Object, ST, 1, c, METAL)));
    let gray = s.ty(plain("電車の屋根", Role::Object, ST, 22, [150, 152, 154], METAL));
    let mut used = Spread::new();
    let mut n = 0;
    for (i, l) in lines.iter().enumerate().filter(|(_, l)| length(l) > 150.0) {
        let at: Vec<(DVec2, DVec2)> = steps(l, 20.0);
        let cars = 8.min(at.len());
        // 始まりの位置をずらし、2本に1本だけに電車を置く
        if pick(i, 61) < 0.45 {
            continue;
        }
        let from = (pick(i, 62) * (at.len() - cars) as f64) as usize;
        for (p, d) in &at[from..from + cars] {
            let whole = [-9.5, 0.0, 9.5].iter().all(|t| free(*p + *d * *t));
            if !whole || !used.clear(*p, 3.4) {
                continue;
            }
            used.add(*p);
            used.add(*p + *d * 7.0);
            used.add(*p - *d * 7.0);
            let own = hankyu(*p);
            let (body, band) = car(!own);
            let place = |m: &Soup| Soup { pos: m.pos.iter().map(|q| (*p + d.rotate(q.truncate())).extend(q.z + rail + 0.39)).collect(), ..m.clone() };
            s.lump(if own { maroon } else { silver }, &place(&body), d.to_angle());
            s.lump(if own { gray } else { bands[i % bands.len()] }, &place(&band), d.to_angle());
            n += 1;
        }
    }
    println!("電車 {n}両");
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec2;

    #[test]
    fn tracks_are_joined_straight_ahead() {
        let l = |v: &[(f64, f64)]| v.iter().map(|p| dvec2(p.0, p.1)).collect::<Vec<_>>();
        // 分岐では、まっすぐな線路につながる
        let j = joined(&[l(&[(0.0, 0.0), (100.0, 0.0)]), l(&[(200.0, 0.0), (100.0, 0.0)]), l(&[(100.0, 0.0), (180.0, 60.0)])]);
        assert_eq!(j.iter().map(|l| length(l).round()).collect::<Vec<_>>(), [200.0, 100.0]);
    }
}
