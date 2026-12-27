//! 画面上の点や範囲から部材を選ぶ。

use crate::asset::{self, BLOCK};
use crate::derive::Model;
use crate::doc::Id;
use crate::engine::Look;
use crate::geometry::{self, Kind};
use crate::scene::{Instance, Scene};
use glam::{Vec2, Vec3};

/// 光線が直方体に入る位置と出る位置
fn slab(o: Vec3, d: Vec3, min: Vec3, max: Vec3) -> Option<(f32, f32)> {
    let inv = d.recip();
    let (a, b) = ((min - o) * inv, (max - o) * inv);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    (near <= far && far > 0.0).then_some((near.max(0.0), far))
}

/// 表示範囲 [t0, t1] の中で、光線が部材に最初に当たる位置
fn hit(i: &Instance, model: &Model, o: Vec3, d: Vec3, range: (f32, f32)) -> Option<f32> {
    let inv = i.quat().inverse();
    let (lo, ld) = (inv * (o - Vec3::from(i.center)), inv * d);
    let half = Vec3::from(i.half);
    let (near, far) = slab(lo, ld, -half, half)?;
    if far < range.0 || near > range.1 {
        return None;
    }
    if i.is_box() {
        return Some(near.max(range.0));
    }
    let s = model.shape(i.shape);
    let mut ts = if s.kind == Kind::Mesh && s.params.len() <= 8 {
        // 取り込んだ立体は、複製せずに調べる。左右を反転して置いたものは、立体の代わりに光線を反転する。
        let whole = asset::find(&s.params[3..7])?;
        let flip = if s.params[7] == 1.0 { Vec3::new(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        imported(whole.coarse.as_deref().unwrap_or(&whole), lo * flip, ld * flip)
    } else {
        let mesh = geometry::build(s.kind, &s.params);
        crossings(&mesh.pos, &mesh.idx, lo, ld).collect()
    };
    first(&mut ts, range)
}

/// 光線を前後に延ばした直線が、三角形と交わる位置
fn crossings<'a>(pos: &'a [[f32; 3]], idx: &'a [u32], o: Vec3, d: Vec3) -> impl Iterator<Item = f32> + 'a {
    idx.chunks_exact(3).filter_map(move |t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|k| Vec3::from(pos[k as usize]));
        let (e1, e2) = (b - a, c - a);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let s = o - a;
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = d.dot(q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| e2.dot(q) / det)
    })
}

/// 取り込んだ立体と直線が交わる位置。直線が通らない箱の三角形は、まとめて除く。
fn imported(m: &asset::Shape3, o: Vec3, d: Vec3) -> Vec<f32> {
    // 軸に平行な直線で 0 での割り算にならないように、ごく小さい値に替える
    let inv = Vec3::from_array(d.to_array().map(|v| if v.abs() < 1e-12 { 1e12 } else { v.recip() }));
    // 箱の面の上にある三角形を計算の誤差で除かないように、箱を少し広げる
    let pad = Vec3::splat(1e-4 + (o.abs().max_element() + 1.0) * 1e-6);
    let parts = m.blocks().iter().zip(m.idx.chunks(BLOCK * 3));
    parts
        .filter(|((min, max), _)| {
            let (a, b) = ((*min - pad - o) * inv, (*max + pad - o) * inv);
            a.min(b).max_element() <= a.max(b).min_element()
        })
        .flat_map(|(_, idx)| crossings(&m.pos, idx, o, d))
        .collect()
}

/// 光線を前後に延ばした直線が面と交わる位置 ts から、表示範囲の中で最初に当たる位置を選ぶ
fn first(ts: &mut Vec<f32>, range: (f32, f32)) -> Option<f32> {
    ts.sort_by(f32::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    let i = ts.partition_point(|t| *t < range.0);
    // 切断面が立体の中を通っていれば、切り口に当たる。
    // 閉じた立体なら、直線は面と偶数回交わる。地面のような1枚の面では奇数回になるので、中とはみなさない。
    if range.0 > 0.0 && ts.len() % 2 == 0 && (ts.len() - i) % 2 == 1 {
        return Some(range.0);
    }
    ts.get(i).copied().filter(|t| *t <= range.1)
}

/// 光線が最初に当たる部材と、当たった位置（m）
pub fn pick(scene: &Scene, model: &Model, look: &Look, o: Vec3, d: Vec3) -> Option<(Id, Vec3)> {
    // 高さで切断している場合は、光線のうち見えている範囲だけを調べる
    let (mut t0, mut t1) = (0.0f32, f32::MAX);
    if d.z.abs() > 1e-6 {
        let (a, b) = ((look.clip.x - o.z) / d.z, (look.clip.y - o.z) / d.z);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    } else if o.z < look.clip.x || o.z > look.clip.y {
        return None;
    }
    let mut best: Option<(f32, u32)> = None;
    let reach = |min, max, best: &Option<(f32, u32)>| {
        slab(o, d, min, max).is_some_and(|(n, f)| f >= t0 && n <= best.map_or(t1, |b| b.0))
    };
    for c in scene.chunks.iter().filter(|c| !c.groups.is_empty()) {
        if !reach(c.min, c.max, &best) {
            continue;
        }
        for g in &c.groups {
            if !reach(g.min, g.max, &best) {
                continue;
            }
            for k in g.first..g.first + g.count {
                let i = &scene.instances[k as usize];
                if look.hidden >> i.category() & 1 == 1 {
                    continue;
                }
                if let Some(t) = hit(i, model, o, d, (t0, best.map_or(t1, |b| b.0))) {
                    if best.is_none_or(|b| t < b.0) {
                        best = Some((t, k));
                    }
                }
            }
        }
    }
    best.map(|(t, k)| (scene.ids[k as usize], o + d * t))
}

/// 画面上の長方形で選ぶ。crossing なら一部が掛かるもの、そうでなければ完全に入るもの。
pub fn pick_rect(scene: &Scene, look: &Look, aspect: f32, a: Vec2, b: Vec2, crossing: bool) -> Vec<Id> {
    let (lo, hi) = (a.min(b), a.max(b));
    let mut out = vec![];
    for c in 0..scene.chunks.len() {
        for k in scene.chunk_range(c) {
            let i = &scene.instances[k];
            let (p, h) = (Vec3::from(i.center), Vec3::from(i.half));
            let wz = i.world_half().z;
            if look.hidden >> i.category() & 1 == 1 || p.z + wz < look.clip.x || p.z - wz > look.clip.y {
                continue;
            }
            let q = i.quat();
            let corners: Vec<Option<Vec2>> = (0..8)
                .map(|n| {
                    let s = Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32) * 2.0 - 1.0;
                    look.cam.project(p + q * (s * h), aspect).map(|v| v.0)
                })
                .collect();
            let inside = |v: &Vec2| v.cmpge(lo).all() && v.cmple(hi).all();
            let seen: Vec<Vec2> = corners.iter().flatten().copied().collect();
            let hit = if crossing {
                // 12本の辺のどれかが長方形に掛かるか、面の中に長方形が入るか
                seen.iter().any(inside)
                    || (0..8usize).any(|n| {
                        [1, 2, 4].iter().any(|b| match (corners[n], corners[n ^ b]) {
                            (Some(p), Some(q)) => crosses(p, q, lo, hi),
                            _ => false,
                        })
                    })
            } else {
                seen.len() == 8 && seen.iter().all(inside)
            };
            if hit {
                out.push(scene.ids[k]);
            }
        }
    }
    out
}

/// 線分が長方形に掛かるか
fn crosses(p: Vec2, q: Vec2, lo: Vec2, hi: Vec2) -> bool {
    let d = q - p;
    let (mut t0, mut t1) = (0f32, 1f32);
    for k in 0..2 {
        if d[k].abs() < 1e-9 {
            if p[k] < lo[k] || p[k] > hi[k] {
                return false;
            }
        } else {
            let (a, b) = ((lo[k] - p[k]) / d[k], (hi[k] - p[k]) / d[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    t0 <= t1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create, type_ids};
    use crate::camera::Camera;
    use crate::doc::{Body, Doc, Fill, Item};

    /// 地面のような1枚の面を上から見たとき、視点までの距離を0としない。拡大や回転の中心がここで決まる。
    #[test]
    fn a_single_sheet_is_hit_where_it_lies() {
        let far = (0.0, f32::MAX);
        assert_eq!(first(&mut vec![1500.0], far), Some(1500.0));
        // 起伏のある地面では、視点の後ろでも面と交わることがある
        assert_eq!(first(&mut vec![-80.0, 1500.0], far), Some(1500.0));
        // 1枚の面を高さで切っても、切断面を切り口とみなさない
        assert_eq!(first(&mut vec![40.0], (10.0, f32::MAX)), Some(40.0));
        // 閉じた立体：切断面が中を通れば切り口、手前にあれば表面、過ぎていれば当たらない
        assert_eq!(first(&mut vec![5.0, 40.0], (10.0, f32::MAX)), Some(10.0));
        assert_eq!(first(&mut vec![20.0, 40.0], (10.0, f32::MAX)), Some(20.0));
        assert_eq!(first(&mut vec![2.0, 5.0], (10.0, f32::MAX)), None);
    }

    /// 取り込んだ立体で箱を使って除いても、全三角形を調べたときと同じ位置で交わる。左右を反転して置いたときも同じ。
    #[test]
    fn blocks_do_not_change_where_lines_cross() {
        // 起伏のある閉じた立体（約8万三角形）。面の一部は軸に平行にする。
        let (n, m) = (200u32, 200u32);
        let mut shape = asset::Shape3::default();
        for i in 0..=n {
            for j in 0..m {
                let (a, b) = (i as f32 / n as f32 * std::f32::consts::PI, j as f32 / m as f32 * std::f32::consts::TAU);
                let r = 3.0 + (a * 9.0).sin() * (b * 7.0).cos() * 0.4;
                shape.pos.push([r * a.sin() * b.cos(), r * a.sin() * b.sin(), (r * a.cos()).clamp(-2.5, 2.5)]);
            }
        }
        for i in 0..n {
            for j in 0..m {
                let v = |i: u32, j: u32| i * m + j % m;
                shape.idx.extend([v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j), v(i + 1, j + 1), v(i, j + 1)]);
            }
        }
        let mut x = 7u32;
        let mut r = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / 8_388_608.0 - 1.0
        };
        // 立体を反転したもの（geometry.rs の imported と同じ作り方）
        let mirror = Vec3::new(-1.0, 1.0, 1.0);
        let turned: Vec<[f32; 3]> = shape.pos.iter().map(|p| (Vec3::from(*p) * mirror).into()).collect();
        let mut back = shape.idx.clone();
        back.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        let mut crossed = 0;
        for k in 0..600 {
            let far = [5.0, 60.0, 900.0][k % 3];
            let o = Vec3::new(r(), r(), r()) * far;
            let d = match k % 5 {
                0 => Vec3::NEG_Z,
                1 => Vec3::X,
                _ => (Vec3::new(r(), r(), r()) * 3.0 - o).normalize(),
            };
            let o = if k % 5 < 2 { Vec3::new(r(), r(), r()) * 2.4 } else { o };
            let all: Vec<f32> = crossings(&shape.pos, &shape.idx, o, d).collect();
            assert_eq!(imported(&shape, o, d), all, "{o} {d}");
            let hit = |mut ts: Vec<f32>| first(&mut ts, (0.0, f32::MAX));
            let (a, b) = (hit(imported(&shape, o * mirror, d * mirror)), hit(crossings(&turned, &back, o, d).collect()));
            assert!(a.is_some() == b.is_some() && a.zip(b).is_none_or(|(a, b)| (a - b).abs() < 1e-3), "{o} {d} {a:?} {b:?}");
            crossed += all.len();
        }
        assert!(crossed > 600, "{crossed}");
    }

    #[test]
    fn picks_through_openings_and_respects_cut_height() {
        let path = std::env::temp_dir().join(format!("light-bim-pick-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::Concrete);
        // 建具のない開口は通り抜け、窓を入れれば窓（壁の一部）に当たる
        let glazed: Vec<_> = d.data.elements.iter().filter(|(_, e)| matches!(&e.body, Body::Wall { openings, .. } if !openings.is_empty())).map(|(i, e)| (*i, e.clone())).collect();
        let opened = glazed.iter().cloned().map(|(i, mut e)| {
            let Body::Wall { openings, .. } = &mut e.body else { unreachable!() };
            openings.iter_mut().for_each(|o| o.fill = Fill::Open);
            (i, Some(Item::Element(e)))
        }).collect();
        let (mut m, mut s) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut s);
        let ty = type_ids(&d.data);
        let name = |id: Id| ty.iter().find(|t| *t.1 == d.data.elements[&id].ty).unwrap().0.clone();
        let mut look = Look::new(Camera::plan(Vec2::ZERO, 20.0, 10.0));
        // 真上からは屋上の柱・梁が見え、1階で切ると1階の柱が見える
        let o = Vec3::new(6.5, 7.5, 100.0);
        let (id, p) = pick(&s, &m, &look, o, Vec3::NEG_Z).unwrap();
        assert!(p.z > 17.0, "{}", name(id));
        look.clip = Vec2::new(-1.0, 1.2);
        let (id, p) = pick(&s, &m, &look, o, Vec3::NEG_Z).unwrap();
        assert!(name(id) == "C1" && (p.z - 1.2).abs() < 1e-4, "{} {}", name(id), p.z);
        // 妻面の壁（x=26, y=0〜7.5）の窓を通る光線は壁に当たらない
        look.clip = crate::engine::NO_CLIP;
        let shoot = |z: f32| pick(&s, &m, &look, Vec3::new(30.0, 3.7, z), Vec3::NEG_X).map(|h| name(h.0));
        assert_eq!(shoot(0.5).as_deref(), Some("EW25"));
        assert_eq!(shoot(1.5).as_deref(), Some("EW25"));
        let changes = d.commit("建具を外す", opened);
        m.update(&d.data, &mut s, &changes);
        let name = |id: Id| ty.iter().find(|t| *t.1 == d.data.elements[&id].ty).unwrap().0.clone();
        let hit = pick(&s, &m, &look, Vec3::new(30.0, 3.7, 1.5), Vec3::NEG_X).map(|h| name(h.0));
        assert_ne!(hit.as_deref(), Some("EW25"));
        // 範囲選択：全体を囲めば全部材、端だけなら掛かるものだけ
        let look = Look::new(Camera::plan(Vec2::new(13.0, 6.75), 20.0, 20.0));
        assert_eq!(pick_rect(&s, &look, 1.0, Vec2::splat(-1.0), Vec2::splat(1.0), false).len(), d.data.elements.len());
        let small = (Vec2::new(-0.7, -0.4), Vec2::new(-0.6, -0.3));
        // この範囲（約2m角）には、X1・Y1の柱は完全に入り、梁と基礎は一部だけ掛かる
        let names = |crossing| pick_rect(&s, &look, 1.0, small.0, small.1, crossing).into_iter().map(name).collect::<Vec<_>>();
        let (inside, touching) = (names(false), names(true));
        assert!(inside.len() == 6 && inside.iter().all(|n| n.starts_with('C')), "{inside:?}");
        assert!(touching.len() > inside.len() && ["G1", "F1 独立基礎"].iter().all(|n| touching.iter().any(|t| t == n)), "{touching:?}");
        drop(d);
        let _ = std::fs::remove_file(path);
    }
}
