//! 取り込んだ建物の周りに、地面、道路、植栽、街並みをまとめて置く。

use super::{Kit, p, town};
use crate::build::{Builder, Items};
use crate::doc::*;
use glam::DVec2;
use std::collections::{BTreeSet, HashMap};

/// まとめて置いたものを入れるグループの名前。消すときと、建物の範囲を求めるときに使う。
pub const NAME: &str = "周辺";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Around {
    Garden,
    Street,
    Field,
}

impl Around {
    pub const ALL: [(Around, &str, &str); 3] = [
        (Around::Garden, "庭のある住宅地", "芝生、玄関までの道、生垣、庭木、前の道路"),
        (Around::Street, "街なか", "歩道、広い道路、街路樹、周りの建物、人と車"),
        (Around::Field, "草原と木立", "広い草地と、まばらな木"),
    ];
}

/// 周辺として置いた部材
pub fn members(data: &Data) -> BTreeSet<Id> {
    data.groups.values().filter(|g| g.name == NAME).flat_map(|g| &g.copies).flat_map(|c| c.members.iter().copied()).collect()
}

/// 周辺を消す変更
pub fn clear(data: &Data) -> Items {
    let groups = data.groups.iter().filter(|g| g.1.name == NAME).map(|g| (*g.0, None));
    groups.chain(members(data).into_iter().map(|i| (i, None))).collect()
}

/// 建物の範囲 lo〜hi と、地面の高さ base（mm）から、周辺を作る。terrain は、IFC に地形があるか。
pub fn make(doc: &mut Doc, lo: DVec2, hi: DVec2, base: f64, kind: Around, terrain: bool) -> Items {
    // 符号は、建物にあるものを使い、足りないものだけを加える
    let mut ty: HashMap<String, Id> = doc.data.types.iter().map(|(i, t)| (t.name.clone(), *i)).collect();
    let mut fresh: Items = vec![];
    for t in super::types().into_iter().chain(crate::build::part_presets()) {
        if !ty.contains_key(&t.name) {
            let id = doc.new_id();
            ty.insert(t.name.clone(), id);
            fresh.push((id, Some(Item::Type(t))));
        }
    }
    let mut b = Builder::new(doc);
    let mut k = Kit { b: &mut b, ty: &ty };
    let base = base - 10.0;
    match kind {
        Around::Garden => garden(&mut k, lo, hi, base, terrain),
        Around::Street => street(&mut k, lo, hi, base, terrain),
        Around::Field => field(&mut k, lo, hi, base, terrain),
    }
    let mut items = std::mem::take(&mut b.items);
    let ids: Vec<Id> = items.iter().map(|i| i.0).collect();
    let used: BTreeSet<Id> = items.iter().filter_map(|i| i.1.as_ref()?.element().map(|e| e.ty)).collect();
    fresh.retain(|t| used.contains(&t.0));
    let level = doc.data.sorted_levels().first().map_or(0, |l| l.0);
    let group = Group { name: NAME.into(), copies: vec![Place { level, at: [0.0; 2], angle: 0.0, flip: false, dz: 0.0, members: ids }] };
    items.push((doc.new_id(), Some(Item::Group(group))));
    fresh.append(&mut items);
    fresh
}

/// 散らして置く位置。建物の範囲から away 以上離れた点だけを、毎回同じ並びで返す。
fn scatter(lo: DVec2, hi: DVec2, away: f64, spread: f64, n: usize) -> Vec<(DVec2, f64)> {
    let (c, r) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    (0..n * 4)
        .filter_map(|i| {
            // 黄金比の列は、どこで打ち切っても偏りが少ない
            let (u, v) = ((i as f64 * 0.754_877_666).fract() * 2.0 - 1.0, (i as f64 * 0.569_840_29).fract() * 2.0 - 1.0);
            let q = c + p(u, v) * (r + spread);
            let out = (q - c).abs() - r;
            (out.x > away || out.y > away).then_some((q, (i as f64 * 137.5) % 360.0))
        })
        .take(n)
        .collect()
}

/// 庭のある住宅地：芝生、前の道路、生垣、庭木、人
fn garden(k: &mut Kit, lo: DVec2, hi: DVec2, z: f64, terrain: bool) {
    let mid = (lo.x + hi.x) / 2.0;
    // 南側に庭と道路を取る
    let front = lo.y - 7000.0;
    let road = front - 2200.0 * 2.0 - 5000.0;
    if !terrain {
        k.flat("芝生", p(lo.x - 45_000.0, front), p(hi.x + 45_000.0, hi.y + 45_000.0), z);
        k.flat("芝生", p(lo.x - 45_000.0, road - 40_000.0), p(hi.x + 45_000.0, road), z);
        town::road(k, (lo.x - 45_000.0, hi.x + 45_000.0), road, 5000.0, z, &[("乗用車 白", mid - 14_000.0), ("ワゴン車 白", mid + 19_000.0)]);
        // 道路から建物までの道
        for (i, y) in (0..).map(|i| (i, front + 600.0 + i as f64 * 900.0)).take_while(|v| v.1 < lo.y - 500.0) {
            let x = mid + (i as f64 * 0.7).sin() * 350.0;
            k.flat("広場の石", p(x - 700.0, y), p(x + 700.0, y + 700.0), z + 25.0);
        }
    }
    let mut x = lo.x - 9000.0;
    while x < hi.x + 9000.0 {
        if (x + 1200.0 - mid).abs() > 2600.0 {
            k.put("生垣 低い", x + 1200.0, front + 500.0, z, 0.0);
        }
        x += 2400.0;
    }
    for (name, x, y, a) in [
        ("もみじ", lo.x - 4200.0, lo.y - 3000.0, 20.0), ("大きな木", hi.x + 6500.0, lo.y - 1500.0, 75.0), ("大きな木", lo.x - 9500.0, hi.y + 5500.0, 130.0), ("街路樹", hi.x + 4500.0, hi.y + 4500.0, 200.0),
        ("街路樹", mid - 3500.0, hi.y + 6500.0, 250.0), ("低木", lo.x - 1700.0, lo.y - 1200.0, 0.0), ("低木", hi.x + 1700.0, lo.y - 1000.0, 90.0), ("草花", mid - 2600.0, lo.y - 2200.0, 0.0),
        ("草花", mid - 3500.0, lo.y - 2600.0, 120.0), ("穂のある草", hi.x + 1500.0, lo.y - 3600.0, 40.0), ("穂のある草", hi.x + 2500.0, lo.y - 3100.0, 200.0), ("景石", hi.x + 3300.0, lo.y - 4200.0, 30.0),
        ("人物 女性 白", mid + 1900.0, lo.y - 3300.0, 160.0), ("人物 歩く", mid - 300.0, front + 1600.0, 10.0),
    ] {
        k.put(name, x, y, z, a);
    }
    for (q, a) in scatter(lo, hi, 14_000.0, 38_000.0, 26).into_iter().filter(|q| q.0.y > lo.y - 4000.0) {
        k.put(if a < 180.0 { "大きな木" } else { "街路樹" }, q.x, q.y, z, a);
    }
}

/// 街なか：道路と車、歩道、街路樹、街路灯、周りの建物
fn street(k: &mut Kit, lo: DVec2, hi: DVec2, z: f64, terrain: bool) {
    // 車道の幅（mm）
    const WAY: f64 = 9000.0;
    let mid = (lo.x + hi.x) / 2.0;
    let near = lo.y - 6500.0;
    let road = near - 2200.0 * 2.0 - WAY;
    let (x0, x1) = (lo.x - 70_000.0, hi.x + 70_000.0);
    if !terrain {
        k.flat("歩道", p(x0, near), p(x1, hi.y + 70_000.0), z);
        k.flat("歩道", p(x0, road - 60_000.0), p(x1, road), z);
    }
    town::road(k, (x0, x1), road, WAY, z, &[("乗用車 白", mid - 21_000.0), ("ワゴン車 黒", mid - 4000.0), ("乗用車 紺", mid + 12_000.0), ("乗用車 赤", mid + 34_000.0), ("ワゴン車 白", mid - 43_000.0)]);
    town::crossing(k, hi.x + 5000.0, hi.x + 9000.0, road, WAY, z);
    let n = ((hi.x - lo.x + 50_000.0) / 9000.0) as i32;
    for i in 0..=n {
        let x = lo.x - 25_000.0 + i as f64 * 9000.0;
        k.put("街路樹", x, near + 1300.0, z, x / 90.0 % 360.0);
        if i % 2 == 0 {
            k.put("街路灯", x + 4500.0, near + 700.0, z, 0.0);
        }
    }
    town::walkers(k, &[(mid - 9000.0, near + 2600.0, 90.0), (mid - 2500.0, lo.y - 2600.0, 80.0), (mid + 5200.0, near + 3100.0, -95.0), (mid + 8000.0, lo.y - 1900.0, 10.0), (hi.x + 7000.0, road + 4500.0, 10.0), (hi.x + 14_000.0, near + 2300.0, -80.0)], z);
    // 周りの建物。建物の範囲に掛からない所にだけ置く。
    let names = ["街の建物 A", "街の建物 D", "街の建物 B", "街の建物 C"];
    let mut spots = vec![];
    for i in -2..=2 {
        let x = mid + i as f64 * 30_000.0;
        spots.push((x, road - 16_000.0));
        spots.push((x + 9000.0, hi.y + 22_000.0));
    }
    spots.extend([(lo.x - 20_000.0, (lo.y + hi.y) / 2.0), (hi.x + 24_000.0, (lo.y + hi.y) / 2.0), (lo.x - 48_000.0, (lo.y + hi.y) / 2.0), (hi.x + 52_000.0, (lo.y + hi.y) / 2.0)]);
    for (i, (x, y)) in spots.into_iter().enumerate() {
        k.put(names[(i * 3 + i / 4) % 4], x, y, z, if i % 3 == 0 { 90.0 } else { 0.0 });
    }
}

/// 草原と木立：芝生の上に、遠くには木、近くには草を散らす
fn field(k: &mut Kit, lo: DVec2, hi: DVec2, z: f64, terrain: bool) {
    if !terrain {
        k.flat("芝生", lo - 60_000.0, hi + 60_000.0, z);
    }
    for (q, a) in scatter(lo, hi, 9000.0, 50_000.0, 34) {
        k.put(if a < 200.0 { "大きな木" } else { "街路樹" }, q.x, q.y, z, a);
    }
    for (i, (q, a)) in scatter(lo, hi, 1800.0, 9000.0, 26).into_iter().enumerate() {
        k.put(["穂のある草", "低木", "草花", "穂のある草"][i % 4], q.x, q.y, z, a);
    }
    k.put("景石", lo.x - 3500.0, lo.y - 2500.0, z, 40.0);
    k.put("人物 女性 白", (lo.x + hi.x) / 2.0 + 1500.0, lo.y - 4200.0, z, 170.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};

    #[test]
    fn surroundings_stay_outside_and_can_be_removed() {
        for (kind, name, _) in Around::ALL {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("around-{kind:?}"))).unwrap();
            create(&mut d, Template::Blank);
            let level = d.new_id();
            d.commit("階", vec![(level, Some(Item::Level(Level { name: "GL".into(), z: 0.0 })))]);
            let (lo, hi) = (p(20_000.0, -3000.0), p(41_000.0, 9000.0));
            let items = make(&mut d, lo, hi, 0.0, kind, false);
            d.commit("周辺を置く", items);
            assert!(members(&d.data).len() > 30, "{name}");
            // 地面と道路のほかは、建物の範囲に入らない
            for e in d.data.elements.values() {
                if let Body::Object { at, .. } = &e.body {
                    assert!(at.x < lo.x || at.x > hi.x || at.y < lo.y || at.y > hi.y, "{name}: {at:?}");
                }
            }
            let gone = clear(&d.data);
            d.commit("周辺を消す", gone);
            assert!(d.data.elements.is_empty() && d.data.groups.is_empty());
        }
    }
}
