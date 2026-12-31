//! グループ：同じ部材の組を、複数の場所に置いたもの。1か所を変えると、ほかの場所にも反映する。
//! 部材はどの場所の分もふつうの部材として持ち、グループには並びの対応と位置だけを記録する。

use crate::build::Items;
use crate::doc::{Assembly, Change, Data, Element, Group, Id, Item, Place, Point};
use crate::edit::moved;
use crate::ids::IdSet;
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, HashMap, HashSet};

/// 座標の計算誤差を丸める
fn round(p: DVec2) -> DVec2 {
    (p * 1e4).round() / 1e4
}

impl Place {
    /// 組の中での座標を、建物の座標に直す。鏡映、回転、移動の順に行う。
    fn out(&self, p: DVec2) -> DVec2 {
        let p = if self.flip { DVec2::new(-p.x, p.y) } else { p };
        DVec2::from(self.at) + DVec2::from_angle(self.angle.to_radians()).rotate(p)
    }

    /// 建物の座標を、組の中での座標に直す。out の逆の変換。
    fn into(&self, p: DVec2) -> DVec2 {
        let q = DVec2::from_angle(-self.angle.to_radians()).rotate(p - DVec2::from(self.at));
        if self.flip { DVec2::new(-q.x, q.y) } else { q }
    }

    /// 平面の変換と、高さの移動をした後の位置
    pub fn mapped(&self, f: impl Fn(DVec2) -> DVec2, dz: f64) -> Place {
        // 原点と2つの軸の先を変換し、その位置関係から向きと裏返しを求め直す
        let (o, x, y) = (f(self.out(DVec2::ZERO)), f(self.out(DVec2::X * 1e4)), f(self.out(DVec2::Y * 1e4)));
        let angle = (y - o).to_angle().to_degrees() - 90.0;
        Place {
            at: round(o).into(),
            angle: ((angle * 1e7).round() / 1e7).rem_euclid(360.0),
            flip: (x - o).perp_dot(y - o) < 0.0,
            dz: self.dz + dz,
            level: self.level,
            members: self.members.clone(),
        }
    }
}

/// 点を n 階分動かす。移動先の階がなければ、いちばん近い階からの高さで表す。
pub fn shift(data: &Data, p: &mut Point, n: i32, rise: f64) {
    if n != 0 && !crate::derive::shift_level(data, p, n) {
        *p = data.point_at(DVec3::new(p.x, p.y, data.z(p) + rise));
    }
}

/// from の場所にある部材を、to の場所へ写した形
fn carry(data: &Data, e: &Element, from: &Place, to: &Place) -> Element {
    let same = (from.at, from.angle, from.flip) == (to.at, to.angle, to.flip);
    let mut e = if same { e.clone() } else { moved(e, |p| to.out(from.into(p))) };
    let order = data.sorted_levels();
    let at = |l: Id| order.iter().position(|o| o.0 == l).map(|i| (i as i32, order[i].1.z));
    let (n, rise) = at(from.level).zip(at(to.level)).map_or((0, 0.0), |(a, b)| (b.0 - a.0, b.1 - a.1));
    for p in e.points_mut() {
        shift(data, p, n, rise);
        p.dz = ((p.dz + to.dz - from.dz) * 1e4).round() / 1e4;
    }
    e
}

/// 計算誤差を除いて同じか
fn alike(a: &Element, b: &Element) -> bool {
    // JSON に直して比べると、部材の種類ごとに項目を書き並べずに済む
    fn near(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        use serde_json::Value::*;
        match (a, b) {
            (Number(x), Number(y)) => {
                let d = (x.as_f64().unwrap_or(0.0) - y.as_f64().unwrap_or(0.0)).abs();
                // 0度と360度は同じ向き
                d < 0.01 || (d - 360.0).abs() < 1e-4
            }
            (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| near(x, y)),
            (Object(x), Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| near(v, w))),
            _ => a == b,
        }
    }
    let json = |e: &Element| serde_json::to_value(&e.body).unwrap_or_default();
    a == b || a.ty == b.ty && near(&json(a), &json(b))
}

/// 部材が入っているグループと、その何番目の写しか
pub fn owner(data: &Data, id: Id) -> Option<(Id, usize)> {
    data.groups.iter().find_map(|(g, v)| Some((*g, v.copies.iter().position(|c| c.members.contains(&id))?)))
}

/// 部材を含む写しを、まるごと加えた番号の一覧。except の写しは広げない。
pub fn expand(data: &Data, ids: Vec<Id>, except: Option<(Id, usize)>) -> Vec<Id> {
    if data.groups.is_empty() {
        return ids;
    }
    let mut set: HashSet<Id> = ids.iter().copied().collect();
    let mut out = ids;
    for (g, v) in &data.groups {
        for (_, c) in v.copies.iter().enumerate().filter(|(n, _)| except != Some((*g, *n))) {
            if c.members.iter().any(|m| set.contains(m)) {
                out.extend(c.members.iter().filter(|m| set.insert(**m)));
            }
        }
    }
    out
}

/// 選んだ部材に、まるごと含まれる写し
pub fn whole(data: &Data, ids: &IdSet) -> Vec<(Id, usize)> {
    data.groups.iter().flat_map(|(g, v)| v.copies.iter().enumerate().filter(|(_, c)| c.members.iter().all(|m| ids.contains(m))).map(|(n, _)| (*g, n))).collect()
}

/// 部材を複写したときに、まるごと写したグループの写しを増やす
#[derive(Default)]
pub struct Links(BTreeMap<Id, Group>);

impl Links {
    /// new は元の部材から新しい部材への対応、n は動かした階の数
    pub fn add(&mut self, data: &Data, new: &HashMap<Id, Id>, f: impl Fn(DVec2) -> DVec2, n: i32, dz: f64) {
        for (id, g) in &data.groups {
            for c in &g.copies {
                let Some(members) = c.members.iter().map(|m| new.get(m).copied()).collect::<Option<Vec<Id>>>() else { continue };
                let mut place = Place { members, ..c.mapped(&f, dz) };
                if n != 0 {
                    let Some(l) = data.level_above(c.level, n) else { continue };
                    place.level = l;
                }
                self.0.entry(*id).or_insert_with(|| g.clone()).copies.push(place);
            }
        }
    }

    pub fn items(self) -> Items {
        self.0.into_iter().map(|(id, g)| (id, Some(Item::Group(g)))).collect()
    }
}

/// まるごと動かした写しの、新しい位置
pub fn follow_move(data: &Data, ids: &IdSet, f: impl Fn(DVec2) -> DVec2, dz: f64) -> Items {
    let mut out: BTreeMap<Id, Group> = BTreeMap::new();
    for (id, n) in whole(data, ids) {
        let g = out.entry(id).or_insert_with(|| data.groups[&id].clone());
        g.copies[n] = g.copies[n].mapped(&f, dz);
    }
    out.into_iter().map(|(id, g)| (id, Some(Item::Group(g)))).collect()
}

/// 選んだ部材を1つのグループにする
pub fn make(data: &Data, mut ids: Vec<Id>, name: String) -> Result<Group, &'static str> {
    if ids.is_empty() {
        return Err("先に部材を選択してください");
    }
    if ids.iter().any(|i| owner(data, *i).is_some()) {
        return Err("すでにグループに入っている部材があります。先にグループを解除してください");
    }
    ids.sort_unstable();
    let points: Vec<&Point> = ids.iter().filter_map(|i| data.elements.get(i)).flat_map(|e| e.points()).collect();
    let n = points.len().max(1) as f64;
    let at = round(points.iter().map(|p| p.xy()).sum::<DVec2>() / n);
    // いちばん低い点の階を基準にする
    let level = points.iter().min_by(|a, b| data.z(a).total_cmp(&data.z(b))).map_or(0, |p| p.level);
    Ok(Group { name, copies: vec![Place { level, at: at.into(), angle: 0.0, flip: false, dz: 0.0, members: ids }] })
}

/// グループの写し (id, n) に部材を加え、ほかの写しにも同じ部材を作る
pub fn join(data: &Data, id: Id, n: usize, list: &[(Id, Element)], mut new: impl FnMut() -> Id) -> Items {
    let Some(mut g) = data.groups.get(&id).cloned() else { return vec![] };
    let mut items = vec![];
    let from = g.copies[n].clone();
    for (k, c) in g.copies.iter_mut().enumerate() {
        for (i, e) in list {
            if k == n {
                c.members.push(*i);
            } else {
                let i = new();
                items.push((i, Some(Item::Element(carry(data, e, &from, c)))));
                c.members.push(i);
            }
        }
    }
    items.push((id, Some(Item::Group(g))));
    items
}

/// 小屋組を作り直したとき、ほかの写しの小屋組についても、作り直すための情報をそろえる
fn roofs(data: &Data, g: &Group, changes: &[Change]) -> Items {
    let mut items = vec![];
    for a in changes.iter().filter_map(|c| if let Some(Item::Roof(a)) = &c.after { Some(a) } else { None }) {
        for from in &g.copies {
            let Some(slots) = a.members.iter().map(|m| from.members.iter().position(|x| x == m)).collect::<Option<Vec<usize>>>() else { continue };
            for to in g.copies.iter().filter(|c| c.members != from.members) {
                let members: Vec<Id> = slots.iter().map(|s| to.members[*s]).collect();
                let Some((id, old)) = data.roofs.iter().find(|(_, r)| r.members.iter().any(|m| to.members.contains(m))) else { continue };
                let mut next = Assembly { members, ..a.clone() };
                for p in &mut next.ring {
                    *p = round(to.out(from.into((*p).into()))).into();
                }
                next.at = old.at;
                items.push((*id, Some(Item::Roof(next))));
            }
        }
    }
    items
}

/// 写しの1つが変わったとき、ほかの写しを同じように変える。data は変更した後の内容。
pub fn follow(data: &Data, changes: &[Change]) -> Items {
    if data.groups.is_empty() {
        return vec![];
    }
    // 1. 変わった部材：(変更前, 変更後)。消した部材では、変更後が None になる。
    let mut touched: HashMap<Id, (&Element, Option<&Element>)> = HashMap::new();
    for c in changes {
        if let Some(Item::Element(b)) = &c.before {
            touched.insert(c.id, (b, c.after.as_ref().and_then(Item::element)));
        }
    }
    if touched.is_empty() {
        return vec![];
    }
    // 2. 変わった部材を含むグループごとに、変更をほかの写しへ反映する
    let mut items = vec![];
    for (id, group) in &data.groups {
        if !group.copies.iter().any(|c| c.members.iter().any(|m| touched.contains_key(m))) {
            continue;
        }
        let old = changes.iter().find(|c| c.id == *id).and_then(|c| if let Some(Item::Group(g)) = &c.before { Some(g) } else { None });
        let mut g = group.clone();
        // 部材をすべて消した写しは、その場所だけを取り除く
        g.copies.retain(|c| !c.members.iter().all(|m| matches!(touched.get(m), Some((_, None)))));
        // 写しの中での順番ごとの変更。(変えた写しの番号, 変更後の部材) か、消したことを表す None。
        let mut next: BTreeMap<usize, Option<(usize, Element)>> = BTreeMap::new();
        for k in 0..g.copies.len() {
            let c = g.copies[k].clone();
            let was = old.and_then(|o| o.copies.iter().find(|o| o.members.first() == c.members.first())).unwrap_or(&c).clone();
            let hits: Vec<(usize, &Element, Option<&Element>)> = c.members.iter().enumerate().filter_map(|(s, m)| touched.get(m).map(|t| (s, t.0, t.1))).collect();
            let mut now = c.clone();
            // まるごと同じだけ平行に動いたのなら、置いた場所が変わっただけとみなす
            if hits.len() == c.members.len() && was == c {
                if let Some((_, b, Some(a))) = hits.first() {
                    let (p, q) = (b.points()[0], a.points()[0]);
                    let to = was.mapped(|v| v + q.xy() - p.xy(), data.z(q) - data.z(p));
                    if hits.iter().all(|(_, b, a)| a.is_some_and(|a| alike(&carry(data, b, &was, &to), a))) {
                        now = to;
                    }
                }
            }
            for (s, b, a) in hits {
                match a {
                    None => drop(next.insert(s, None)),
                    Some(a) if !alike(&carry(data, b, &was, &now), a) => {
                        next.entry(s).or_insert_with(|| Some((k, a.clone())));
                    }
                    _ => {}
                }
            }
            g.copies[k] = now;
        }
        // 変えた写しからほかの写しへ、置いた場所の違いに合わせて座標を直しながら写す
        for (s, change) in &next {
            for (k, c) in g.copies.iter().enumerate() {
                let m = c.members[*s];
                match change {
                    None => items.push((m, None)),
                    Some((from, e)) if *from != k => items.push((m, Some(Item::Element(carry(data, e, &g.copies[*from], c))))),
                    _ => {}
                }
            }
        }
        // 消した部材を、どの写しの一覧からも除き、同じ順番の部材どうしの対応を保つ
        for c in &mut g.copies {
            let mut s = 0;
            c.members.retain(|_| {
                s += 1;
                !matches!(next.get(&(s - 1)), Some(None))
            });
        }
        g.copies.retain(|c| !c.members.is_empty());
        items.extend(roofs(data, &g, changes));
        if g.copies.is_empty() {
            items.push((*id, None));
        } else if g != *group {
            items.push((*id, Some(Item::Group(g))));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::{Body, Doc, Opening, tests::temp};

    fn wall(d: &mut Doc, a: [f64; 2], b: [f64; 2]) -> Id {
        let (level, up) = (d.data.sorted_levels()[0].0, d.data.sorted_levels()[1].0);
        let ty = *crate::build::type_ids(&d.data).get("W18").unwrap();
        let p = |q: [f64; 2], level| Point { x: q[0], y: q[1], level, dz: 0.0 };
        let id = d.new_id();
        let body = Body::Wall { a: p(a, level), b: p(b, level), top: p(a, up), offset: 30.0, openings: vec![Opening { at: 500.0, sill: 900.0, w: 900.0, h: 1000.0, fill: crate::doc::Fill::Window, flip: 0 }], bulge: 0.0, attach: false, lean: 0.0 };
        d.commit("壁", vec![(id, Some(Item::Element(Element { ty, body })))]);
        id
    }

    fn ends(d: &Doc, id: Id) -> [DVec2; 2] {
        let p = d.data.elements[&id].path().unwrap();
        [p.a, p.b]
    }

    /// 壁2枚のグループを、f の変換と n 階の移動で写す
    fn pair(name: &str, f: impl Fn(DVec2) -> DVec2, n: i32) -> (Doc, Id, Vec<Id>, Vec<Id>) {
        let mut d = Doc::open(&temp(name)).unwrap();
        create(&mut d, Template::Empty);
        let ids = vec![wall(&mut d, [0.0, 0.0], [4000.0, 0.0]), wall(&mut d, [4000.0, 0.0], [4000.0, 3000.0])];
        let id = d.new_id();
        let g = make(&d.data, ids.clone(), "組".into()).unwrap();
        d.commit("グループ", vec![(id, Some(Item::Group(g)))]);
        assert!(make(&d.data, ids.clone(), "組2".into()).is_err());
        let mut items = vec![];
        let mut new = HashMap::new();
        for i in &ids {
            let mut e = moved(&d.data.elements[i], &f);
            for p in e.points_mut() {
                shift(&d.data, p, n, 0.0);
            }
            let k = d.new_id();
            new.insert(*i, k);
            items.push((k, Some(Item::Element(e))));
        }
        let mut links = Links::default();
        links.add(&d.data, &new, &f, n, 0.0);
        items.extend(links.items());
        d.commit("複写", items);
        assert_eq!(d.data.groups[&id].copies.len(), 2);
        let copy = ids.iter().map(|i| new[i]).collect();
        (d, id, ids, copy)
    }

    fn edit(d: &mut Doc, id: Id, f: impl Fn(&mut Element)) {
        let mut e = d.data.elements[&id].clone();
        f(&mut e);
        d.commit("変更", vec![(id, Some(Item::Element(e)))]);
    }

    #[test]
    fn edits_reach_rotated_and_mirrored_copies_on_other_floors() {
        let turn = |p: DVec2| DVec2::new(20_000.0 - p.y, 1000.0 + p.x);
        let (mut d, _, a, b) = pair("group-turn", turn, 1);
        edit(&mut d, a[0], |e| e.points_mut()[1].x = 5000.0);
        assert!(ends(&d, b[0])[1].distance(turn(DVec2::new(5000.0, 0.0))) < 1e-3, "{:?}", ends(&d, b[0]));
        assert_eq!(d.data.elements[&b[0]].points()[0].level, d.data.sorted_levels()[1].0);
        // 写しの側を変えても、元に反映する
        edit(&mut d, b[1], |e| e.points_mut()[1].x -= 700.0);
        assert!(ends(&d, a[1])[1].distance(DVec2::new(4000.0, 3700.0)) < 1e-3, "{:?}", ends(&d, a[1]));
        // 1回の操作で、まとめて元に戻る
        d.travel(false).unwrap();
        assert!(ends(&d, a[1])[1].distance(DVec2::new(4000.0, 3000.0)) < 1e-3);

        let mirror = |p: DVec2| DVec2::new(12_000.0 - p.x, p.y);
        let (mut d, _, a, b) = pair("group-mirror", mirror, 0);
        // 反転した壁は、内側（進む向きの左）が元と対応する側に来る
        let side = |d: &Doc, id: Id| {
            let p = d.data.elements[&id].path().unwrap();
            p.point(p.len() / 2.0) + p.tangent(0.0).perp() * 100.0
        };
        assert!(side(&d, b[0]).distance(mirror(side(&d, a[0]))) < 1e-3);
        edit(&mut d, a[0], |e| {
            let Body::Wall { openings, .. } = &mut e.body else { unreachable!() };
            openings[0].at = 200.0;
        });
        let door = |d: &Doc, id: Id| {
            let Body::Wall { openings, .. } = &d.data.elements[&id].body else { unreachable!() };
            d.data.elements[&id].path().unwrap().point(openings[0].at + openings[0].w / 2.0)
        };
        assert!(door(&d, b[0]).distance(mirror(door(&d, a[0]))) < 1e-3, "窓の位置が対応しない");
        let before = d.data.elements[&a[0]].clone();
        edit(&mut d, b[0], |e| e.points_mut()[2].dz = -200.0);
        assert_eq!(d.data.elements[&a[0]].points()[2].dz, -200.0);
        assert_eq!(ends(&d, a[0]), [before.path().unwrap().a, before.path().unwrap().b], "往復で位置がずれない");
    }

    #[test]
    fn moving_a_whole_copy_leaves_the_others_and_members_can_be_added_or_removed() {
        let shift = |p: DVec2| p + DVec2::new(10_000.0, 0.0);
        let (mut d, id, a, b) = pair("group-move", shift, 0);
        let items = b.iter().map(|i| (*i, Some(Item::Element(moved(&d.data.elements[i], |p| p + DVec2::new(0.0, 2000.0)))))).collect();
        d.commit("移動", items);
        assert_eq!(ends(&d, a[0]), [DVec2::ZERO, DVec2::new(4000.0, 0.0)]);
        edit(&mut d, a[0], |e| e.points_mut()[1].x = 4500.0);
        assert!(ends(&d, b[0])[1].distance(DVec2::new(14_500.0, 2000.0)) < 1e-3);
        // 加えた部材は、ほかの写しにもできる
        let extra = wall(&mut d, [0.0, 1000.0], [3000.0, 1000.0]);
        let e = d.data.elements[&extra].clone();
        let data = d.data.clone();
        let items = join(&data, id, 0, &[(extra, e)], || d.new_id());
        d.commit("加える", items);
        let other = d.data.groups[&id].copies[1].members[2];
        assert!(ends(&d, other)[0].distance(DVec2::new(10_000.0, 3000.0)) < 1e-3);
        // 1つ消すと、どの写しからも消える
        d.commit("削除", vec![(a[1], None)]);
        assert!(!d.data.elements.contains_key(&b[1]) && d.data.groups[&id].copies.iter().all(|c| c.members.len() == 2));
        // 写しをまるごと消しても、ほかの写しは残る
        d.commit("削除", vec![(b[0], None), (other, None)]);
        assert!(d.data.elements.contains_key(&a[0]) && d.data.groups[&id].copies.len() == 1);
        d.travel(false).unwrap();
        assert_eq!(d.data.groups[&id].copies.len(), 2);
        d.travel(true).unwrap();
        d.commit("削除", vec![(a[0], None), (extra, None)]);
        assert!(d.data.groups.is_empty(), "部材のないグループは消える");
    }

    #[test]
    fn stretching_the_grid_keeps_copies_equal() {
        // 1つ目は中で伸び、2つ目はまるごと動く変更
        let (mut d, id, a, b) = pair("group-grid", |p| p + DVec2::new(10_000.0, 0.0), 0);
        let f = |p: DVec2| if p.x > 3000.0 { p + DVec2::new(500.0, 0.0) } else { p };
        let items = a.iter().chain(&b).map(|i| (*i, Some(Item::Element(moved(&d.data.elements[i], f))))).collect();
        d.commit("通り芯を変更", items);
        assert_eq!(ends(&d, a[0])[1], DVec2::new(4500.0, 0.0));
        assert_eq!(ends(&d, b[0]), [DVec2::new(10_500.0, 0.0), DVec2::new(15_000.0, 0.0)]);
        assert_eq!(d.data.groups[&id].copies[1].at[0] - d.data.groups[&id].copies[0].at[0], 10_500.0);
    }
}
