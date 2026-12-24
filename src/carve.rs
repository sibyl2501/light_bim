//! 立体どうしの引き算。計算は crates/kernel の幾何カーネルで行う。

use crate::derive::{Model, Solid};
use crate::doc::{Body as Shape, Data, Element, Id, Material, Role};
use crate::geometry;
use crate::ids::IdMap;
use crate::ifc_geom::Tris;
use bim_kernel::{Body, Error, Fixes, LIMIT, Op, UNIT};
use glam::DVec3;
use rayon::prelude::*;
use std::collections::HashMap;

/// カーネルの座標の1あたりの mm
const STEP: f64 = UNIT * 1000.0;

type Result<T> = std::result::Result<T, Error>;

/// o を原点とする整数の座標に直す（mm）
fn point(p: DVec3) -> Result<[i64; 3]> {
    let q = (p / STEP).round();
    // 壊れたファイルの、数でない値もここで断る
    if q.abs().cmple(DVec3::splat(LIMIT as f64)).all() { Ok(q.to_array().map(|v| v as i64)) } else { Err(Error::TooLarge) }
}

/// 2つ目の値は、隙間や重なりを直したか
fn body(t: &Tris, o: DVec3) -> Result<(Body, bool)> {
    let points = t.pos.iter().map(|p| point(*p - o)).collect::<Result<Vec<_>>>()?;
    let tris: Vec<[u32; 3]> = t.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let h = Body::heal(0, &points, &tris)?;
    // 丸めで折れた面を1枚に戻す。戻すと凸の立体と分かることが多く、計算も速くなる。戻せなくても、立体としては正しい。
    Ok((h.body.flatten().map_or(h.body, |a| a.body), h.fixes != Fixes::default()))
}

/// 引き算の結果
pub struct Cut {
    /// 形が変わらなければ None
    pub tris: Option<Tris>,
    /// 隙間や重なりを直してから計算した立体の数
    pub healed: usize,
}

/// whole から tools を引く。keep なら、tools と重なる部分だけを残す。
pub fn cut(whole: &Tris, tools: &[Tris], keep: bool) -> Result<Cut> {
    let (lo, hi) = whole.pos.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    if whole.idx.is_empty() {
        return Ok(Cut { tris: None, healed: 0 });
    }
    let o = ((lo + hi) / 2.0).round();
    let (base, fixed) = body(whole, o)?;
    let mut healed = fixed as usize;
    let mut list = vec![];
    for t in tools {
        let (t, fixed) = body(t, o)?;
        healed += fixed as usize;
        // ほとんど同じ平面にある面をそろえ、薄い膜が残らないようにする
        list.push(t.align(&base).map_or(t, |a| a.body));
    }
    let out = if keep {
        let mut sum = Body::default();
        for t in &list {
            sum = sum.combine(t, Op::Union)?;
        }
        base.combine(&sum, Op::Intersect)?
    } else {
        base.subtract(&list)?
    };
    if (out.volume() - base.volume()).abs() <= base.volume() * 1e-9 {
        return Ok(Cut { tris: None, healed: 0 });
    }
    let m = out.shell()?.mesh()?;
    Ok(Cut { tris: Some(Tris { pos: m.pos.iter().map(|p| DVec3::from(*p) * 1000.0 + o).collect(), idx: m.tris.concat() }), healed })
}

/// 部材の立体。o（m）を原点とする。
fn solid(s: &Solid, o: DVec3) -> Result<Body> {
    let at = |p: DVec3| (s.center - o + s.rot * p) * 1000.0;
    let Some((kind, params)) = &s.params else {
        let h = s.half.as_dvec3();
        let [c, u, v, w] = [-h, DVec3::new(h.x, -h.y, -h.z), DVec3::new(-h.x, h.y, -h.z), DVec3::new(-h.x, -h.y, h.z)].map(|p| point(at(p)));
        let c = c?;
        let edge = |p: Result<[i64; 3]>| p.map(|p| std::array::from_fn(|k| p[k] - c[k]));
        return Body::brick(0, c, edge(u)?, edge(v)?, edge(w)?);
    };
    let m = geometry::build(*kind, params);
    body(&Tris { pos: m.pos.iter().map(|p| at(glam::Vec3::from(*p).as_dvec3())).collect(), idx: m.idx }, DVec3::ZERO).map(|b| b.0)
}

/// 外接直方体（m）
fn bounds(s: &Solid) -> (DVec3, DVec3) {
    let m = glam::DMat3::from_quat(s.rot);
    let h = s.half.as_dvec3();
    let r = m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z;
    (s.center - r, s.center + r)
}

/// RC の床が、RC の柱・梁・基礎と重なる部分
#[derive(Default)]
pub struct Overlaps {
    /// 床ごとの、重なる部分の体積（m³）
    pub volume: IdMap<f64>,
    /// 計算できなかった床の数
    pub failed: usize,
}

/// 索引の区画の大きさ（m）
const CELL: DVec3 = DVec3::new(8.0, 8.0, 3.0);

/// 床の数量から差し引く体積。only があれば、その床だけを調べる。
/// 柱と梁は全体を数え、床は柱と梁に掛からない部分だけを数える。
pub fn overlaps(data: &Data, model: &Model, only: Option<Id>) -> Overlaps {
    let concrete = |e: &Element| data.types.get(&e.ty).filter(|t| t.material == Material::Concrete).map(|t| t.role);
    let slab = |e: &Element| matches!(e.body, Shape::Slab { .. }) && matches!(concrete(e), Some(Role::Floor | Role::Roof | Role::Footing | Role::Stair));
    let bar = |e: &Element| matches!(e.body, Shape::Member { .. }) && matches!(concrete(e), Some(Role::Column | Role::Girder | Role::Beam | Role::Footing));
    let pick = |f: &(dyn Fn(Id, &Element) -> bool + Sync)| -> Vec<(Id, Solid)> {
        let mut ids: Vec<Id> = data.elements.par_iter().filter(|(i, e)| f(**i, e)).map(|e| *e.0).collect();
        ids.sort_unstable();
        model.solids(data, &ids)
    };
    let slabs = pick(&|i, e| only.is_none_or(|o| o == i) && slab(e));
    if slabs.is_empty() {
        return Overlaps::default();
    }
    let bars = pick(&|_, e| bar(e));
    let range = |(lo, hi): (DVec3, DVec3)| {
        let (a, b) = ((lo / CELL).floor().as_ivec3(), (hi / CELL).floor().as_ivec3());
        (a.x..=b.x).flat_map(move |x| (a.y..=b.y).flat_map(move |y| (a.z..=b.z).map(move |z| (x, y, z))))
    };
    let mut cells: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (i, b) in bars.iter().enumerate() {
        range(bounds(&b.1)).for_each(|c| cells.entry(c).or_default().push(i));
    }
    let list: Vec<(Id, Result<f64>)> = slabs.par_iter().filter_map(|(id, s)| {
        let (lo, hi) = bounds(s);
        let mut near: Vec<usize> = range((lo, hi)).filter_map(|c| cells.get(&c)).flatten().copied().collect();
        near.sort_unstable();
        near.dedup();
        near.retain(|i| {
            let b = bounds(&bars[*i].1);
            (b.0 + 1e-5).cmplt(hi).all() && (b.1 - 1e-5).cmpgt(lo).all()
        });
        if near.is_empty() {
            return None;
        }
        // 床の体積から、柱と梁をすべて引いた残りを引く。柱と梁が重なる部分も、1回だけ数えることになる。
        let v = || {
            let whole = solid(s, s.center)?;
            let tools = near.iter().map(|i| solid(&bars[*i].1, s.center)).collect::<Result<Vec<_>>>()?;
            Ok(whole.volume() - whole.subtract(&tools)?.volume())
        };
        Some((*id, v()))
    }).collect();
    let mut out = Overlaps::default();
    for (id, v) in list {
        match v {
            Ok(v) if v > 1e-9 => drop(out.volume.insert(id, v)),
            Ok(_) => {}
            Err(_) => out.failed += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::{Doc, Level, Point, Section, Type};
    use crate::scene::Scene;

    fn overlap(data: &Data) -> Overlaps {
        let mut m = Model::default();
        m.rebuild(data, &mut Scene::default());
        overlaps(data, &m, None)
    }

    /// 柱4本、大梁4本、小梁1本に載る床。答えは手で求める。
    #[test]
    fn beams_and_columns_are_taken_from_the_slab() {
        for turn in [0.0f64, 0.4321] {
            let mut data = Data::default();
            data.levels.insert(1, Level { name: "1F".into(), z: 0.0 });
            let mut next = 10;
            let mut add = |data: &mut Data, role: Role, material: Material, section: Section, bodies: Vec<Shape>| -> Vec<Id> {
                next += 1;
                let ty = next;
                data.types.insert(ty, Type { name: format!("{role:?}{ty}"), role, material, section, ..Default::default() });
                bodies.into_iter().map(|body| {
                    next += 1;
                    data.elements.insert(next, Element { ty, body });
                    next
                }).collect()
            };
            let spin = |x: f64, y: f64| glam::DVec2::from_angle(turn).rotate(glam::DVec2::new(x, y));
            let at = |x: f64, y: f64, z: f64| { let p = spin(x, y); Point { x: p.x, y: p.y, level: 1, dz: z } };
            let bar = |role: Role, a: Point, b: Point| {
                let roll = if a.dz != b.dz { turn.to_degrees() } else { 0.0 };
                Shape::Member { a, b, roll, align: role.align(), bulge: 0.0, arch: 0.0 }
            };
            let (w, d) = (6000.0, 8000.0);
            let corners = [(0.0, 0.0), (w, 0.0), (w, d), (0.0, d)];
            let posts = corners.map(|c| bar(Role::Column, at(c.0, c.1, 0.0), at(c.0, c.1, 3000.0)));
            add(&mut data, Role::Column, Material::Concrete, Section::Rect { b: 600.0, h: 600.0 }, posts.into());
            let girders = (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).map(|(p, q)| bar(Role::Girder, at(p.0, p.1, 3000.0), at(q.0, q.1, 3000.0)));
            add(&mut data, Role::Girder, Material::Concrete, Section::Rect { b: 400.0, h: 700.0 }, girders.collect());
            add(&mut data, Role::Beam, Material::Concrete, Section::Rect { b: 300.0, h: 500.0 }, vec![bar(Role::Beam, at(w / 2.0, 0.0, 3000.0), at(w / 2.0, d, 3000.0))]);
            // 鉄骨の梁は差し引かない
            add(&mut data, Role::Beam, Material::Steel, Section::H { h: 400.0, b: 200.0, tw: 8.0, tf: 13.0 }, vec![bar(Role::Beam, at(1500.0, 0.0, 3000.0), at(1500.0, d, 3000.0))]);
            let outline = corners.map(|c| spin(c.0, c.1).into()).to_vec();
            let slab = Shape::Slab { at: at(0.0, 0.0, 3000.0), outline, holes: vec![], slope: [0.0; 2] };
            let slab = add(&mut data, Role::Floor, Material::Concrete, Section::Plate { t: 180.0 }, vec![slab])[0];
            // 床に残るのは、大梁の内側の面で囲まれた範囲から、小梁と、柱の角のはみ出しを除いた部分
            let left = (5.6 * 7.6 - 0.3 * 7.6 - 4.0 * 0.1 * 0.1) * 0.18;
            let o = overlap(&data);
            assert_eq!((o.failed, o.volume.len()), (0, 1));
            let want = 6.0 * 8.0 * 0.18 - left;
            assert!((o.volume[&slab] - want).abs() < 2e-4, "{turn}: {} {want}", o.volume[&slab]);
        }
    }

    /// 見本の建物で、すべての床を計算できる
    #[test]
    fn sample_buildings_have_no_failures() {
        for (t, name) in [(Template::Concrete, "concrete"), (Template::House, "house"), (Template::Tower, "tower")] {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("overlap-{name}"))).unwrap();
            create(&mut d, t);
            let o = overlap(&d.data);
            assert_eq!(o.failed, 0, "{name}");
            if t == Template::Concrete {
                assert!(o.volume.len() > 40, "{}", o.volume.len());
            }
        }
    }
}
