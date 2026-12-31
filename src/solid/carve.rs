//! 立体どうしの引き算。計算は crates/kernel の幾何カーネルで行う。

use crate::asset::Shape3;
use crate::derive::Model;
use crate::doc::{Body as Shape, Cut as Void, Data, Element, Fill, Id, Material, Role};
use crate::geometry;
use crate::ids::IdMap;
use crate::ifc_geom::Tris;
use crate::joint::Solid;
use bim_kernel::{Body, Error, Fixes, LIMIT, Op, UNIT};
use glam::{DVec2, DVec3, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// カーネルの座標の1あたりの mm
const STEP: f64 = UNIT * 1000.0;

type Result<T> = std::result::Result<T, Error>;

/// o を原点とする整数の座標に直す（mm）
fn point(p: DVec3) -> Result<[i64; 3]> {
    let q = (p / STEP).round();
    // おかしな値の入ったファイルにある、数でない値もここでエラーにする
    if q.abs().cmple(DVec3::splat(LIMIT as f64)).all() { Ok(q.to_array().map(|v| v as i64)) } else { Err(Error::TooLarge) }
}

/// 2つ目の値は、隙間や重なりを直したかどうか
fn body(t: &Tris, o: DVec3) -> Result<(Body, bool)> {
    // Rust の文法：成功か失敗（Result）の列は、collect で「成功した値をすべて並べた Vec か、最初の失敗」にまとめられる。
    // ::<Result<Vec<_>>> は集める先の型の指定で、_ の部分はコンパイラーが決める。最後の ? は、失敗ならこの関数から抜ける印。
    let points = t.pos.iter().map(|p| point(*p - o)).collect::<Result<Vec<_>>>()?;
    let tris: Vec<[u32; 3]> = t.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let h = Body::heal(0, &points, &tris)?;
    // 丸めで折れた面を1枚に戻す。戻すと凸の立体と分かることが多く、計算も速くなる。戻せなくても、立体としては正しい。
    Ok((h.body.flatten().map_or(h.body, |a| a.body), h.fixes != Fixes::default()))
}

/// 平らな面を1枚にまとめたときの、立体の角（mm）。計算できなければ None。
pub fn corners(t: &Tris) -> Option<Vec<DVec3>> {
    let o = t.pos.first()?.round();
    let s = body(t, o).ok()?.0.shell().ok()?;
    let mut v: Vec<DVec3> = s.verts.iter().map(|p| DVec3::from(*p) * 1000.0 + o).collect();
    // 丸めで1枚にまとまらなかった面では、辺の途中に点が残る。ほかの2点を結ぶ線の上の点は、角に数えない。
    let on = |p: DVec3, a: DVec3, b: DVec3| {
        let d = b - a;
        let t = (p - a).dot(d) / d.length_squared().max(1e-12);
        t > 0.0 && t < 1.0 && (a + d * t).distance(p) < 0.5
    };
    if v.len() <= 32 {
        while let Some(i) = (0..v.len()).find(|i| (0..v.len()).any(|j| (0..j).any(|k| j != *i && k != *i && on(v[*i], v[j], v[k])))) {
            v.remove(i);
        }
    }
    Some(v)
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

// ---- 取り込んだ立体にあけた開口 ----

/// 開口を、立体の表と裏へ余分に延ばす長さ（mm）。面の細かい凹凸で、膜が残るのを防ぐ。
const SPARE: f64 = 10.0;

/// 開口1つあたりの、形のパラメータの数
const EACH: usize = 8;

/// 開口の内容を、形状のパラメータに直す
pub fn recipe(cuts: &[Void]) -> impl Iterator<Item = f32> + '_ {
    cuts.iter().flat_map(|c| [c.at[0], c.at[1], c.at[2], c.angle, c.w, c.d, c.h].into_iter().map(|v| v as f32).chain([(c.fill as u32 + c.flip as u32 * 16) as f32]))
}

/// 開口をあけた後の、外接直方体の半分の大きさ（m）。取っ手などの建具が、元の立体より外に出ることがある。
pub fn reach(half: Vec3, cuts: &[Void]) -> Vec3 {
    cuts.iter().filter(|c| c.fill != Fill::Open).fold(half, |a, c| {
        let (u, r) = (c.dir().abs(), DVec2::new(c.w / 2.0, 80.0));
        let r = DVec3::new(u.x * r.x + u.y * r.y, u.y * r.x + u.x * r.y, c.h / 2.0);
        a.max(((DVec3::from(c.at).abs() + r) / 1000.0).as_vec3())
    })
}

type Hollow = Result<Arc<Shape3>>;

/// 計算した形。画面の上でカーソルを動かすたびに同じ形を使うので、最近のものを保存しておく。
// Rust の文法：static は、プログラムに1つだけある値。LazyLock は、初めて使う時に中身を作る。複数のスレッドが同時に書き換えないように、Mutex で、使えるスレッドを1度に1つに限る。
static KEPT: LazyLock<Mutex<(u64, HashMap<Vec<u32>, (u64, Hollow)>)>> = LazyLock::new(Default::default);
/// 保存しておく形の数の上限
const KEEP: usize = 256;

/// 取り込んだ立体 whole に開口をあける。key は立体の番号、cuts は recipe の値。
pub fn hollow(whole: &Shape3, key: &[f32], cuts: &[f32]) -> Hollow {
    let id: Vec<u32> = key.iter().chain(cuts).map(|v| v.to_bits()).collect();
    {
        let mut kept = KEPT.lock().unwrap();
        kept.0 += 1;
        let now = kept.0;
        if let Some(k) = kept.1.get_mut(&id) {
            k.0 = now;
            return k.1.clone();
        }
    }
    let made = pierce(whole, cuts).map(Arc::new);
    let mut kept = KEPT.lock().unwrap();
    if kept.1.len() >= KEEP {
        // 古い方から半分を捨てる
        let mut ages: Vec<u64> = kept.1.values().map(|k| k.0).collect();
        ages.sort_unstable();
        let mid = ages[KEEP / 2];
        kept.1.retain(|_, k| k.0 > mid);
    }
    let now = kept.0;
    kept.1.insert(id, (now, made.clone()));
    made
}

/// 部材に保存した開口で、hollow を求める
pub fn pierced(whole: &Shape3, cuts: &[Void]) -> Hollow {
    hollow(whole, &crate::asset::split_key(whole.key()), &recipe(cuts).collect::<Vec<_>>())
}

/// 立体 whole に、cuts の開口をあける。cuts は、開口1つにつき EACH 個の数を並べたもの。
fn pierce(whole: &Shape3, cuts: &[f32]) -> Result<Shape3> {
    let points = whole.pos.iter().map(|p| point(Vec3::from(*p).as_dvec3() * 1000.0)).collect::<Result<Vec<_>>>()?;
    let tris: Vec<[u32; 3]> = whole.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let mut base = Body::heal(0, &points, &tris)?.body;
    // 素材が1つなら、丸めで折れた面を1枚に戻す。2つ以上なら、面ごとの素材を残すためにそのままにする。
    let mat = |t: usize| whole.mat.get(whole.idx[t * 3] as usize).copied().unwrap_or(geometry::BASE);
    let main = mat(0);
    if (1..tris.len()).all(|t| mat(t) == main)
        && let Ok(a) = base.flatten()
    {
        base = a.body;
    }
    let list: Vec<&[f32]> = cuts.chunks_exact(EACH).collect();
    let tools = list.iter().zip(1..).map(|(c, part)| {
        let c = c.iter().map(|v| *v as f64).collect::<Vec<_>>();
        let (u, at) = (DVec2::from_angle(c[3].to_radians()), DVec3::new(c[0], c[1], c[2]));
        let (u, v) = ((u * c[4]).extend(0.0), (u.perp() * c[5]).extend(0.0));
        let w = DVec3::Z * c[6];
        let o = point(at - (u + v + w) / 2.0)?;
        let edge = |d: DVec3| point(d);
        let t = Body::brick(part, o, edge(u)?, edge(v)?, edge(w)?)?;
        // 床の高さや端とそろう開口で、薄い膜が残らないようにする
        Ok(t.align(&base).map_or(t, |a| a.body))
    }).collect::<Result<Vec<_>>>()?;
    let out = base.subtract(&tools)?;
    let s = out.shell()?;
    let m = s.mesh()?;
    let mut made = Shape3::default();
    let mut ids: HashMap<(u32, u8), u32> = HashMap::new();
    for (t, f) in m.tris.iter().zip(&m.face) {
        let o = s.faces[*f as usize].origin;
        // 開口の内側の面は、立体のおもな素材にする
        let mat = if o.part == 0 { mat(o.face as usize) } else { main };
        for v in t {
            made.idx.push(*ids.entry((*v, mat)).or_insert_with(|| {
                made.pos.push(DVec3::from(m.pos[*v as usize]).as_vec3().into());
                made.mat.push(mat);
                made.pos.len() as u32 - 1
            }));
        }
    }
    for c in list {
        fit(&mut made, c);
    }
    Ok(made)
}

/// 開口に建具を入れる。同じ大きさの壁に入る建具を作り、壁の部分を除いて使う。
fn fit(out: &mut Shape3, c: &[f32]) {
    // c の並びは recipe と同じ：0〜2 中心の位置（mm）、3 角度（度）、4 幅、5 奥行き、6 高さ（mm）、7 建具の種類 + 向き × 16
    let code = c[7] as u32;
    if code.is_multiple_of(16) {
        return;
    }
    let (w, d, h) = (c[4] / 1000.0, (c[5] - 2.0 * SPARE as f32).max(20.0) / 1000.0, c[6] / 1000.0);
    let hole = geometry::Hole { s0: 0.0, z0: 0.0, s1: w, z1: h, fill: (code % 16) as u8, flip: (code / 16) as u8 };
    let line = [([-w / 2.0, 0.0], [0.0, 1.0], 0.0), ([w / 2.0, 0.0], [0.0, 1.0], w)];
    let (params, shift) = geometry::panel(&line, h, d, &geometry::PanelBody::Wall(vec![hole]));
    let m = geometry::build(geometry::Kind::Panel, &params);
    let turn = glam::Quat::from_rotation_z(c[3].to_radians());
    let at = Vec3::new(c[0], c[1], c[2]) / 1000.0;
    let mut ids: HashMap<u32, u32> = HashMap::new();
    for t in m.idx.chunks_exact(3).filter(|t| !matches!(m.mat[t[0] as usize], geometry::BASE | geometry::INNER)) {
        for v in t {
            out.idx.push(*ids.entry(*v).or_insert_with(|| {
                let p = Vec3::from(m.pos[*v as usize]) + shift - Vec3::Z * h / 2.0;
                out.pos.push((at + turn * p).into());
                out.mat.push(m.mat[*v as usize]);
                out.pos.len() as u32 - 1
            }));
        }
    }
}

/// 立体の、向き u での範囲と、高さの範囲（mm）
pub fn span(m: &Shape3, u: DVec2) -> ([f64; 2], [f64; 2]) {
    m.pos.iter().map(|p| Vec3::from(*p).as_dvec3() * 1000.0).fold(([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]), |(a, z), p| {
        let s = p.truncate().dot(u);
        ([a[0].min(s), a[1].max(s)], [z[0].min(p.z), z[1].max(p.z)])
    })
}

/// 立体の表面か内側の点 p（中心からの mm）に近い、立った面にあける開口。
/// 大きさ (幅, 高さ, 下端の高さ) と、位置の丸めの単位を渡す。平面図で指した点は、切断面の上なので立体の内側にある。
pub fn place(m: &Shape3, p: DVec3, size: (f64, f64, f64), step: f64) -> std::result::Result<Void, String> {
    let at = |i: u32| Vec3::from(m.pos[i as usize]).as_dvec3() * 1000.0;
    let mut near: Vec<(f64, DVec3)> = m.idx.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]).filter_map(|t| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).try_normalize()?;
        Some((away(p, t, n), n))
    }).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let flat = |n: &DVec3| n.z.abs() > 0.5;
    if near.first().is_none_or(|n| n.0 < 5.0 && flat(&n.1)) {
        return Err("壁のように立った面をクリックしてください".into());
    }
    // 近い面から順に試す。壁の端の面のように、狭くて入らない面は飛ばす。
    let mut tried: Vec<DVec2> = vec![];
    let mut error = None;
    for (_, n) in near.iter().filter(|n| n.0 < 1000.0 && !flat(&n.1)) {
        let n = n.truncate().normalize();
        if tried.iter().any(|t| t.dot(n) > 0.999) {
            continue;
        }
        tried.push(n);
        match on_face(m, p, n, size, step) {
            Ok(c) => return Ok(c),
            Err(e) => error = error.or(Some(e)),
        }
        if tried.len() == 4 {
            break;
        }
    }
    Err(error.unwrap_or("壁のように立った面をクリックしてください").into())
}

/// 外向きの法線が n の面にあける開口
fn on_face(m: &Shape3, p: DVec3, n: DVec2, (w, h, sill): (f64, f64, f64), step: f64) -> std::result::Result<Void, &'static str> {
    let at = |i: u32| Vec3::from(m.pos[i as usize]).as_dvec3() * 1000.0;
    let tris = || m.idx.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]);
    // 外の面から見て、幅は左から右、奥は面の内側へ向ける
    let inward = -n;
    let u = -inward.perp();
    let ([lo, hi], [bottom, top]) = span(m, u);
    if w > hi - lo || sill + h > top - bottom {
        return Err("開口が、立体より大きくなっています");
    }
    let left = lo + (((p.truncate().dot(u) - lo - w / 2.0) / step).round() * step).clamp(0.0, hi - lo - w);
    // 開口の範囲を格子状に調べ、指した面から、その裏の面までの範囲を求める
    let face = p.truncate().dot(inward);
    let mut deep = (f64::MAX, f64::MIN);
    for i in 0..5 {
        for j in 0..5 {
            let s = left + 1.0 + (w - 2.0) * i as f64 / 4.0;
            let z = bottom + sill + 1.0 + (h - 2.0) * j as f64 / 4.0;
            if let Some(r) = through(tris(), (u * s).extend(z), inward, face) {
                deep = (deep.0.min(r.0), deep.1.max(r.1));
            }
        }
    }
    if deep.0 > deep.1 {
        return Err("開口の位置に、立体がありません");
    }
    let mid = u * (left + w / 2.0) + inward * (deep.0 + deep.1) / 2.0;
    let r = |v: f64| (v * 100.0).round() / 100.0;
    Ok(Void {
        at: [r(mid.x), r(mid.y), r(bottom + sill + h / 2.0)],
        angle: (u.to_angle().to_degrees() * 1e4).round() / 1e4,
        w, h,
        d: r(deep.1 - deep.0 + 2.0 * SPARE),
        fill: Fill::Open,
        flip: 0,
    })
}

/// 点から三角形までの距離
fn away(p: DVec3, t: [DVec3; 3], n: DVec3) -> f64 {
    let inside = (0..3).all(|i| (t[(i + 1) % 3] - t[i]).cross(p - t[i]).dot(n) >= 0.0);
    if inside {
        return (p - t[0]).dot(n).abs();
    }
    (0..3).map(|i| {
        let (a, d) = (t[i], t[(i + 1) % 3] - t[i]);
        (a + d * ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0)).distance(p)
    }).fold(f64::MAX, f64::min)
}

/// 点 o を通る水平な直線が、立体の中を通る範囲のうち、位置 face に最も近いもの。向き d に測る。
fn through(tris: impl Iterator<Item = [DVec3; 3]>, o: DVec3, d: DVec2, face: f64) -> Option<(f64, f64)> {
    let dir = d.extend(0.0);
    let mut hits: Vec<(f64, bool)> = tris.filter_map(|[a, b, c]| {
        let (e1, e2, s) = (b - a, c - a, o - a);
        let p = dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            return None;
        }
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = dir.dot(q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| (e2.dot(q) / det, det > 0.0))
    }).collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    hits.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-3 && a.1 == b.1);
    // 入る点と出る点を組にする。空洞のある壁では、間が150mm以内なら続いているとみなす。
    let mut list: Vec<(f64, f64)> = vec![];
    let (mut depth, mut from) = (0, 0.0);
    for (t, enter) in hits {
        if enter {
            if depth == 0 {
                from = t;
            }
            depth += 1;
        } else if depth > 0 {
            depth -= 1;
            if depth == 0 {
                match list.last_mut().filter(|l| from - l.1 < 150.0) {
                    Some(l) => l.1 = t,
                    None => list.push((from, t)),
                }
            }
        }
    }
    let gap = |r: &(f64, f64)| (r.0 - face).max(face - r.1).max(0.0);
    list.into_iter().filter(|r| gap(r) < 300.0).min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

/// 2つの開口が重なるか
pub fn clash(a: &Void, b: &Void) -> bool {
    let (p, q) = (DVec3::from(a.at), DVec3::from(b.at));
    if (p.z - q.z).abs() >= (a.h + b.h) / 2.0 {
        return false;
    }
    let d = (q - p).truncate();
    let corners = |c: &Void| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(s, t)| c.dir() * c.w / 2.0 * s + c.dir().perp() * c.d / 2.0 * t);
    // どちらかの辺の向きで分けられれば、重ならない
    ![a.dir(), a.dir().perp(), b.dir(), b.dir().perp()].iter().any(|n| {
        let size = |c: &Void| corners(c).iter().map(|v| v.dot(*n)).fold(0.0, f64::max);
        d.dot(*n).abs() >= size(a) + size(b) - 0.01
    })
}

/// 部材の立体。o（m）を原点とする。
pub(crate) fn solid(s: &Solid, o: DVec3) -> Result<Body> {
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

    /// 断面（x, z）を y 方向へ押し出した立体。中心を原点に移す。
    fn slab_shape(ring: &[[f64; 2]], t: f64) -> Shape3 {
        let b = Body::prism(0, 1, &[ring.iter().map(|p| [(p[1] * 100.0) as i64, (p[0] * 100.0) as i64]).collect()], bim_kernel::Cap::At(0), bim_kernel::Cap::At((t * 100.0) as i64)).unwrap();
        let m = b.shell().unwrap().mesh().unwrap();
        let (lo, hi) = m.pos.iter().map(|p| DVec3::from(*p)).fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
        Shape3 { pos: m.pos.iter().map(|p| (DVec3::from(*p) - (lo + hi) / 2.0).as_vec3().into()).collect(), idx: m.tris.concat(), ..Default::default() }
    }

    fn volume(s: &Shape3) -> f64 {
        let t = Tris { pos: s.pos.iter().map(|p| Vec3::from(*p).as_dvec3()).collect(), idx: s.idx.clone() };
        t.volume()
    }

    #[test]
    fn openings_are_placed_on_the_pointed_face() {
        // 長さ5m、厚さ200mm、片側が高い壁
        let m = slab_shape(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 3500.0], [0.0, 2600.0]], 200.0);
        let whole = volume(&m);
        assert!((whole - 5.0 * 0.2 * 3.05).abs() < 1e-6);
        // 手前の面（−y）。中心からの座標で、左から1.5m、高さは下端から1.2m。
        let hit = DVec3::new(-1000.0, -100.0, -550.0);
        let c = place(&m, hit, (1600.0, 1100.0, 900.0), 100.0).unwrap();
        assert_eq!((c.at, c.angle, c.d), ([-1000.0, 0.0, -300.0], 0.0, 220.0));
        // 裏の面から指すと、左右が逆になる
        let back = place(&m, DVec3::new(-1000.0, 100.0, 0.0), (1600.0, 1100.0, 900.0), 100.0).unwrap();
        assert_eq!((back.at, back.angle.abs()), ([-1000.0, 0.0, -300.0], 180.0));
        // 平面図で指した点は、壁の中にある。近い方の面からあける。端の近くでも、端の面ではなく広い面を選ぶ。
        let inside = place(&m, DVec3::new(-1000.0, -20.0, 0.0), (1600.0, 1100.0, 900.0), 100.0).unwrap();
        assert_eq!((inside.at, inside.angle), (c.at, 0.0));
        let end = place(&m, DVec3::new(2490.0, 30.0, 0.0), (900.0, 2000.0, 0.0), 100.0).unwrap();
        assert_eq!(end.at[0], 2050.0, "端に寄せる");
        // 体積は、開口の分だけ減る
        let one = pierced(&m, &[c]).unwrap();
        assert!((whole - volume(&one) - 1.6 * 1.1 * 0.2).abs() < 1e-6);
        // 床まで開く開口を足しても、薄い膜は残らない
        let two = pierced(&m, &[c, end]).unwrap();
        assert!((whole - volume(&two) - (1.6 * 1.1 + 0.9 * 2.0) * 0.2).abs() < 1e-6, "{}", whole - volume(&two));
        assert!(clash(&c, &back) && !clash(&c, &end));
        // 斜めの上端より上にははみ出せる。大きすぎる開口はエラーにし、上の面にはあけられない。
        assert!(place(&m, hit, (6000.0, 1000.0, 0.0), 100.0).is_err());
        assert!(place(&m, DVec3::new(0.0, 0.0, 1300.0), (900.0, 1000.0, 0.0), 100.0).is_err());
    }

    /// 傾いた壁、厚さの変わる壁、凹凸のある壁でも、裏まで抜ける
    #[test]
    fn openings_go_through_uneven_walls() {
        // 断面（奥行き, 高さ）を、長さ4mの壁に押し出す
        let wall = |ring: &[[f64; 2]]| {
            let mut m = slab_shape(ring, 4000.0);
            // 幅の向きを x 軸にそろえるため、鉛直な軸で90度回す
            m.pos.iter_mut().for_each(|p| *p = [-p[1], p[0], p[2]]);
            m
        };
        type Case = (&'static str, Vec<[f64; 2]>, fn(f64) -> f64);
        let cases: [Case; 3] = [
            ("厚さが変わる", vec![[0.0, 0.0], [400.0, 0.0], [200.0, 3000.0], [0.0, 3000.0]], |z: f64| 400.0 - 200.0 * z / 3000.0),
            ("傾いている", vec![[0.0, 0.0], [200.0, 0.0], [800.0, 3000.0], [600.0, 3000.0]], |_: f64| 200.0),
            ("張り出しがある", vec![[0.0, 0.0], [200.0, 0.0], [200.0, 1000.0], [350.0, 1000.0], [350.0, 1500.0], [200.0, 1500.0], [200.0, 3000.0], [0.0, 3000.0]], |z: f64| if z > 1000.0 && z < 1500.0 { 350.0 } else { 200.0 }),
        ];
        for (name, ring, area) in cases {
            let m = wall(&ring);
            let (lo, hi) = (span(&m, DVec2::Y).0, span(&m, DVec2::X).1);
            // 奥行きの小さい側の面を、下端から300mmの高さで指す
            let hit = DVec3::new(0.0, lo[0] + if name == "傾いている" { 60.0 } else { 0.0 }, hi[0] + 300.0);
            let c = place(&m, hit, (1000.0, 1200.0, 600.0), 10.0).unwrap_or_else(|e| panic!("{name}: {e}"));
            let gone: f64 = (0..12_000).map(|i| area(600.0 + (i as f64 + 0.5) * 0.1) * 0.1).sum::<f64>() * 1000.0 / 1e9;
            let made = pierced(&m, &[c]).unwrap();
            assert!((volume(&m) - volume(&made) - gone).abs() < 1e-5, "{name}: {} {gone} {c:?}", volume(&m) - volume(&made));
        }
    }

    /// 建具が入り、素材の色が残る
    #[test]
    fn fittings_and_colors_survive() {
        let mut m = slab_shape(&[[0.0, 0.0], [4000.0, 0.0], [4000.0, 3000.0], [0.0, 3000.0]], 150.0);
        // 上に載せた笠木だけ、別の素材にする
        let cap = slab_shape(&[[0.0, 0.0], [4200.0, 0.0], [4200.0, 100.0], [0.0, 100.0]], 250.0);
        let n = m.pos.len() as u32;
        m.mat = vec![geometry::WHITE; n as usize];
        m.pos.extend(cap.pos.iter().map(|p| [p[0], p[1], p[2] + 1.55]));
        m.idx.extend(cap.idx.iter().map(|i| i + n));
        m.mat.resize(m.pos.len(), geometry::STONE);
        let mut c = place(&m, DVec3::new(0.0, -75.0, 0.0), (900.0, 2000.0, 0.0), 10.0).unwrap();
        let area = |s: &Shape3, mat: u8| s.idx.chunks_exact(3).filter(|t| s.mat[t[0] as usize] == mat).map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(s.pos[i as usize]));
            (b - a).cross(c - a).length() as f64 / 2.0
        }).sum::<f64>();
        let bare = pierced(&m, &[c]).unwrap();
        // 笠木は、壁と重なる面（4000×150）が消えるだけ
        assert!((area(&m, geometry::STONE) - area(&bare, geometry::STONE) - 4.0 * 0.15).abs() < 1e-4);
        assert!(bare.mat.iter().all(|m| [geometry::WHITE, geometry::STONE].contains(m)));
        c.fill = Fill::Door;
        let door = pierced(&m, &[c]).unwrap();
        // 幅800mm、高さ1946mm、厚さ40mm の扉
        let leaf = 2.0 * (0.8 * 1.946 + 0.8 * 0.04 + 1.946 * 0.04);
        assert!((area(&door, geometry::DOOR) - leaf).abs() < 1e-3, "{} {leaf}", area(&door, geometry::DOOR));
        // 建具は、開口と表示の範囲に収まる
        let r = reach(m.half(), &[c]);
        assert!(door.pos.iter().all(|p| Vec3::from(*p).abs().cmple(r + 1e-4).all()));
        let inside = |p: &[f32; 3]| p[0].abs() < 0.4501 && p[1].abs() < 0.08 && p[2] < 0.5001;
        assert!(door.pos.iter().zip(&door.mat).filter(|p| *p.1 == geometry::DOOR).all(|p| inside(p.0)));
    }

    /// 動かす、回す、反転する、保存して開き直す、元に戻す
    #[test]
    fn openings_follow_the_element_and_survive_saving() {
        use crate::asset::{Asset, Content};
        use crate::doc::Item;
        let path = crate::doc::tests::temp("carve-save");
        let mut d = Doc::open(&path).unwrap();
        let level = d.new_id();
        let shape = Arc::new(slab_shape(&[[0.0, 0.0], [5000.0, 0.0], [5000.0, 3000.0], [0.0, 3000.0]], 200.0));
        let (asset, ty, wall) = (d.new_id(), d.new_id(), d.new_id());
        let at = |x: f64, y: f64| Point { x, y, level, dz: 1500.0 };
        let mut c = place(&shape, DVec3::new(-1500.0, -100.0, 0.0), (900.0, 2000.0, 0.0), 10.0).unwrap();
        (c.fill, c.flip) = (Fill::Door, 2);
        let body = |cuts: Vec<Void>| Shape::Mesh { at: at(10_000.0, 0.0), angle: 0.0, flip: false, shape: asset, cuts };
        let ty_item = Type { name: "取込 壁".into(), role: Role::Wall, material: Material::Panel, section: Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, ..Default::default() };
        d.commit("読み込み", vec![
            (level, Some(Item::Level(Level { name: "1F".into(), z: 0.0 }))),
            (asset, Some(Item::Asset(Asset { name: "壁".into(), content: Content::Shape(shape.clone()) }))),
            (ty, Some(Item::Type(ty_item))),
            (wall, Some(Item::Element(Element { ty, body: body(vec![]) }))),
        ]);
        let text = serde_json::to_string(&d.data.elements[&wall]).unwrap();
        assert!(!text.contains("cuts"), "開口がなければ、前のバージョンと同じ書き方にする: {text}");
        d.commit("開口を追加", vec![(wall, Some(Item::Element(Element { ty, body: body(vec![c]) })))]);
        let built = |d: &Doc| {
            let mut m = Model::default();
            m.rebuild(&d.data, &mut Scene::default());
            let s = m.solid(&d.data, wall).unwrap();
            let (k, p) = s.params.clone().unwrap();
            (s, geometry::build(k, &p))
        };
        let door = |d: &Doc| {
            let (s, m) = built(d);
            let list: Vec<DVec3> = m.pos.iter().zip(&m.mat).filter(|p| *p.1 == geometry::DOOR).map(|p| s.center + s.rot * Vec3::from(*p.0).as_dvec3()).collect();
            list.iter().sum::<DVec3>() / list.len().max(1) as f64
        };
        assert!(door(&d).distance(DVec3::new(8.5, 0.0, 1.0)) < 0.05, "{}", door(&d));
        // 平面の記号と、建具の位置が合う
        let check = |d: &Doc| {
            let p = &crate::symbols::placed(&d.data, &d.data.elements[&wall])[0];
            let mid = (p.a + p.b) / 2000.0;
            assert!(mid.distance(door(d).truncate()) < 0.05, "{mid} {}", door(d));
            assert!((p.opening.sill.abs() < 1e-3) && (p.base).abs() < 1e-3);
            (p.b - p.a).normalize()
        };
        assert!(check(&d).distance(DVec2::X) < 1e-9);
        let mut e = d.data.elements[&wall].clone();
        e.map_xy(|p| DVec2::new(-p.y, p.x) + 3000.0);
        d.commit("回す", vec![(wall, Some(Item::Element(e.clone())))]);
        assert!(door(&d).distance(DVec3::new(3.0, 11.5, 1.0)) < 0.05, "{}", door(&d));
        assert!(check(&d).distance(DVec2::Y) < 1e-9);
        // 鏡に映すと、あけた面も裏返り、始点と終点が入れ替わる
        e.map_xy(|p| DVec2::new(-p.x, p.y));
        d.commit("反転", vec![(wall, Some(Item::Element(e)))]);
        assert!(door(&d).distance(DVec3::new(-3.0, 11.5, 1.0)) < 0.05, "{}", door(&d));
        assert!(check(&d).distance(-DVec2::Y) < 1e-9);
        let (table, marks) = crate::tables::fittings(&d.data);
        assert_eq!((table.rows.len(), marks.get(&(wall, 0)).map(String::as_str)), (1, Some("D1")));
        assert_eq!(&table.rows[0][2..5], ["900", "2000", "0"]);
        // 閉じて開き直しても同じ形になり、元に戻せる
        let before = built(&d).1.pos;
        drop(d);
        let mut d = Doc::open(&path).unwrap();
        assert_eq!(built(&d).1.pos, before);
        for _ in 0..3 {
            d.travel(false).unwrap();
        }
        assert_eq!(built(&d).1.pos.len(), shape.pos.len());
        d.travel(true).unwrap();
        assert!(door(&d).distance(DVec3::new(8.5, 0.0, 1.0)) < 0.05);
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
