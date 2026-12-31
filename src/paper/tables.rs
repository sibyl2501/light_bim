//! 面積表、建具表、仕上表、層構成表。画面、図面、CSV で同じ内容を使う。

use crate::derive::Model;
use crate::doc::{Body, Data, Fill, Id, Role, Room, Type};
use crate::layers::u_value;
use crate::region;
use crate::region::inside;
use std::collections::BTreeMap;

/// 1畳の面積（m²）。不動産の広告の基準（1畳は1.62m²以上）に合わせる。
const TATAMI: f64 = 1.62;
/// 鋼の密度（t/m³）
pub const STEEL: f64 = 7.85;

/// 表の種類。並びは KINDS と同じ。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Area,
    Fitting,
    Finish,
    Layer,
    Member,
}

pub const KINDS: [(Kind, &str); 5] = [(Kind::Area, "面積表"), (Kind::Fitting, "建具表"), (Kind::Finish, "仕上表"), (Kind::Layer, "層構成表"), (Kind::Member, "部材表")];

/// 表1つ。セルは、すべて表示用の文字にしてある。
pub struct Table {
    pub head: Vec<&'static str>,
    /// 列の幅の比
    pub widths: Vec<f64>,
    pub rows: Vec<Vec<String>>,
    pub note: &'static str,
}

impl Kind {
    pub fn title(self) -> &'static str {
        KINDS[self as usize].1
    }
    pub fn table(self, data: &Data, model: &Model) -> Table {
        match self {
            Kind::Area => areas(data),
            Kind::Fitting => fittings(data).0,
            Kind::Finish => finishes(data),
            Kind::Layer => layers(data, model),
            Kind::Member => members(data, model),
        }
    }
}

impl Table {
    /// 表計算ソフトで文字化けしないように、先頭に印を付けた UTF-8 で書く
    pub fn csv(&self) -> String {
        let cell = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() };
        let mut out = String::from("\u{feff}");
        for r in std::iter::once(self.head.iter().map(|h| h.to_string()).collect::<Vec<_>>()).chain(self.rows.clone()) {
            out += &r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",");
            out.push('\n');
        }
        out
    }
}

/// 面積表
fn areas(data: &Data) -> Table {
    let mut rows = vec![];
    let (mut total, mut rooms_total) = (0.0, 0.0);
    for (id, l) in data.sorted_levels() {
        let rooms: Vec<&Room> = data.rooms.values().filter(|r| r.level == id).collect();
        let (floor, void) = region::floor_area(data, id);
        if rooms.is_empty() && floor == 0.0 {
            continue;
        }
        let sum: f64 = rooms.iter().map(|r| r.area()).sum();
        for r in rooms {
            rows.push(vec![l.name.clone(), r.name.clone(), format!("{:.2}", r.area()), format!("{:.2}", r.area() / TATAMI)]);
        }
        if sum > 0.0 {
            rows.push(vec![l.name.clone(), "部屋の合計".into(), format!("{sum:.2}"), format!("{:.2}", sum / TATAMI)]);
        }
        if floor > 0.0 {
            if void > 0.005 {
                rows.push(vec![l.name.clone(), "床の穴（吹き抜け・階段）".into(), format!("{void:.2}"), String::new()]);
            }
            rows.push(vec![l.name.clone(), "壁の芯で囲まれた面積".into(), format!("{floor:.2}"), format!("{:.2}", floor / TATAMI)]);
        }
        total += floor;
        rooms_total += sum;
    }
    if !rows.is_empty() {
        rows.push(vec!["合計".into(), "部屋".into(), format!("{rooms_total:.2}"), format!("{:.2}", rooms_total / TATAMI)]);
        rows.push(vec!["合計".into(), "壁の芯で囲まれた面積".into(), format!("{total:.2}"), format!("{:.2}", total / TATAMI)]);
    }
    Table {
        head: vec!["階", "部屋", "面積 m²", "畳（1.62m²）"],
        widths: vec![1.0, 3.0, 1.2, 1.2],
        rows,
        note: "面積は壁の芯で測った値です。吹き抜けや、法令で床面積に入れない部分は差し引いていません。",
    }
}

/// 建具の記号に付ける分類：S シャッター、W 窓、D ドア
fn class(f: Fill) -> &'static str {
    match f {
        Fill::Shutter => "S",
        f if f.is_window() => "W",
        _ => "D",
    }
}

/// 建具表と、開口ごとの記号
pub fn fittings(data: &Data) -> (Table, BTreeMap<(Id, usize), String>) {
    type Key = (&'static str, u8, i64, i64);
    let mut groups: BTreeMap<Key, (Fill, Vec<(Id, usize, f64, Id)>)> = BTreeMap::new();
    for (id, e) in &data.elements {
        let (level, openings) = match &e.body {
            Body::Wall { a, openings, .. } => (a.level, openings.clone()),
            Body::Mesh { at, .. } => (at.level, crate::symbols::placed(data, e).into_iter().map(|p| p.opening).collect()),
            _ => continue,
        };
        for (n, o) in openings.iter().enumerate().filter(|o| o.1.fill != Fill::Open) {
            // 幅と高さの大きい順に番号を付ける
            let key = (class(o.fill), o.fill as u8, -(o.w.round() as i64), -(o.h.round() as i64));
            groups.entry(key).or_insert((o.fill, vec![])).1.push((*id, n, o.sill, level));
        }
    }
    let mut marks = BTreeMap::new();
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rows = vec![];
    for ((class, _, w, h), (fill, list)) in &groups {
        let n = count.entry(class).or_default();
        *n += 1;
        let mark = format!("{class}{n}");
        let mut sills: Vec<i64> = list.iter().map(|l| l.2.round() as i64).collect();
        sills.sort_unstable();
        sills.dedup();
        let mut where_ = vec![];
        for (id, l) in data.sorted_levels() {
            let n = list.iter().filter(|x| x.3 == id).count();
            if n > 0 {
                where_.push(format!("{} {n}", l.name));
            }
        }
        rows.push(vec![
            mark.clone(), fill.label().into(), format!("{}", -w), format!("{}", -h),
            sills.iter().map(i64::to_string).collect::<Vec<_>>().join("、"),
            list.len().to_string(), where_.join("、"), format!("{:.2}", (w * h) as f64 / 1e6 * list.len() as f64),
        ]);
        for l in list {
            marks.insert((l.0, l.1), mark.clone());
        }
    }
    let table = Table {
        head: vec!["記号", "種類", "幅 mm", "高さ mm", "下端の高さ mm", "数", "階ごとの数", "面積 m²"],
        widths: vec![0.8, 1.6, 1.0, 1.0, 1.6, 0.6, 2.4, 1.0],
        rows,
        note: "記号は W が窓、D がドア、S がシャッター。同じ種類・大きさの建具に同じ記号を付けています。",
    };
    (table, marks)
}

/// 部屋にある床・壁・天井の符号から読み取った仕上げと、天井の高さ（mm）
pub fn detected(data: &Data, room: &Room) -> ([String; 4], f64) {
    let (c, base) = (room.center(), data.levels.get(&room.level).map_or(0.0, |l| l.z));
    let above = data.sorted_levels().iter().map(|l| l.1.z).find(|z| *z > base + 500.0).unwrap_or(base + 4000.0);
    let mut out = [const { String::new() }; 4];
    let mut height = 0.0;
    // 仕上げは、最も上の床と、最も低い天井
    let (mut top, mut low) = (f64::MIN, f64::MAX);
    let mut ids: Vec<&Id> = data.elements.keys().collect();
    ids.sort_unstable();
    let mut walls: BTreeMap<&str, f64> = BTreeMap::new();
    for e in ids.into_iter().map(|i| &data.elements[i]) {
        let Some(t) = data.types.get(&e.ty) else { continue };
        match &e.body {
            Body::Slab { at, outline, holes, .. } if inside(c, outline) && !holes.iter().any(|h| inside(c, h)) => {
                let z = data.z(at);
                if t.role == Role::Floor && (z - base).abs() < 300.0 && z > top {
                    (top, out[0]) = (z, surface(t, false));
                }
                let under = z - t.section.size().0;
                if t.role == Role::Ceiling && under > base + 1000.0 && under < above && under < low {
                    (low, out[3], height) = (under, surface(t, true), under - base);
                }
            }
            Body::Wall { a, top, .. } if data.z(a) < base + 1000.0 && data.z(top) > base + 1000.0 => {
                let Some(p) = e.path() else { continue };
                // 部屋の輪郭の上にある長さで比べる
                let n = room.outline.len();
                let on = |q: glam::DVec2| (0..n).any(|i| crate::path::Path::new(room.outline[i].into(), room.outline[(i + 1) % n].into(), 0.0).nearest(q).0 < 30.0);
                let hits = (1..10).filter(|i| on(p.point(p.len() * *i as f64 / 10.0))).count();
                if hits > 0 {
                    *walls.entry(&t.name).or_default() += p.len() * hits as f64 / 9.0;
                }
            }
            _ => {}
        }
    }
    if let Some((name, _)) = walls.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
        if let Some(t) = data.types.values().find(|t| t.name == *name) {
            out[2] = surface(t, true);
        }
    }
    (out, height)
}

/// 室内に見える側の材料。層があれば、最後（天井と壁）か最初（床）の層。
fn surface(t: &Type, last: bool) -> String {
    let l = if last { t.layers.last() } else { t.layers.first() };
    l.map_or(t.name.clone(), |l| l.stuff.info().name.into())
}

/// 仕上表
fn finishes(data: &Data) -> Table {
    let mut rows = vec![];
    for (id, l) in data.sorted_levels() {
        for r in data.rooms.values().filter(|r| r.level == id) {
            let (auto, high) = detected(data, r);
            let mut row = vec![l.name.clone(), r.name.clone()];
            row.extend((0..4).map(|k| if r.finish[k].is_empty() { auto[k].clone() } else { r.finish[k].clone() }));
            let h = if r.ceiling > 0.0 { r.ceiling } else { high };
            row.push(if h > 0.0 { format!("{h:.0}") } else { String::new() });
            rows.push(row);
        }
    }
    Table {
        head: vec!["階", "部屋", "床", "幅木", "壁", "天井", "天井高 mm"],
        widths: vec![0.7, 2.0, 2.0, 1.3, 2.0, 2.0, 1.1],
        rows,
        note: "入力のない欄には、部屋にある床・壁・天井の符号から読み取った内容を書いています。",
    }
}

/// 外気に面するときの、内外の表面熱抵抗の合計 m²·K/W
pub fn surface_resistance(role: Role) -> Option<f64> {
    match role {
        Role::Wall => Some(0.15),
        Role::Roof | Role::Ceiling => Some(0.13),
        Role::Floor => Some(0.19),
        _ => None,
    }
}

/// 層構成表
fn layers(data: &Data, model: &Model) -> Table {
    let mut area: BTreeMap<Id, f64> = BTreeMap::new();
    for (id, e) in &data.elements {
        if let Some(n) = model.net.get(id) {
            *area.entry(e.ty).or_default() += n.area;
        }
    }
    let mut rows = vec![];
    for (id, t) in data.types.iter().filter(|t| !t.1.layers.is_empty()) {
        let a = area.get(id).copied().unwrap_or(0.0);
        let u = surface_resistance(t.role).map_or(String::new(), |r| format!("{:.2}", u_value(&t.layers, r)));
        for (i, l) in t.layers.iter().enumerate() {
            let head = |s: String| if i == 0 { s } else { String::new() };
            rows.push(vec![
                head(t.name.clone()), (i + 1).to_string(), l.stuff.info().name.into(), format!("{}", l.t),
                format!("{a:.2}"), format!("{:.3}", a * l.t / 1000.0), head(u.clone()),
            ]);
        }
    }
    Table {
        head: vec!["符号", "順", "材料", "厚さ mm", "面積 m²", "体積 m³", "熱貫流率 W/(m²·K)"],
        widths: vec![2.0, 0.5, 2.4, 1.0, 1.0, 1.0, 1.6],
        rows,
        note: "順は、壁では外から内、床と屋根では上から下。熱貫流率は層だけの値で、柱や下地を伝わる熱は含みません。",
    }
}

/// 構造の部材の、断面・材種・配筋と数量。配筋か材種を書いた面材も載せる。
fn members(data: &Data, model: &Model) -> Table {
    use crate::doc::{Material, Section};
    let mut sum: BTreeMap<Id, (usize, f64, f64)> = BTreeMap::new();
    for (id, e) in &data.elements {
        let n = model.net.get(id).copied().unwrap_or_default();
        let s = sum.entry(e.ty).or_default();
        (s.0, s.1, s.2) = (s.0 + 1, s.1 + n.length, s.2 + n.volume);
    }
    let mut list: Vec<(&Id, &Type)> = data.types.iter().filter(|(i, t)| {
        let frame = matches!(t.role, Role::Column | Role::Girder | Role::Beam | Role::Sill | Role::Stud | Role::Brace | Role::Purlin | Role::Rafter | Role::Footing);
        sum.contains_key(i) && t.part.is_none() && (frame && !matches!(t.section, Section::Block { .. }) || !t.grade.is_empty() || !t.rebar.is_empty())
    }).collect();
    list.sort_by(|a, b| (a.1.role, a.1.material, &a.1.name).cmp(&(b.1.role, b.1.material, &b.1.name)));
    let rows = list.into_iter().map(|(i, t)| {
        let (n, len, vol) = sum[i];
        let core = t.core.map_or(String::new(), |c| format!("＋{}", c.label()));
        let kind = match (t.material, &t.core, t.filled) {
            (Material::Concrete, Some(_), _) => "SRC",
            (Material::Steel, _, true) => "CFT",
            (m, ..) => m.label(),
        };
        // 鋼材の重さ（t）。SRC は中の鉄骨、CFT は鋼管だけを数える。
        let steel = match (t.material, &t.core) {
            (Material::Steel, _) => vol * STEEL,
            (_, Some(c)) => c.area() / 1e6 * len * STEEL,
            _ => 0.0,
        };
        let some = |v: f64, d: usize| if v > 0.0 { format!("{v:.d$}") } else { String::new() };
        vec![t.name.clone(), t.role.label().into(), kind.into(), format!("{}{core}", t.section.label()), t.grade.clone(), t.rebar.clone(), n.to_string(), some(len, 1), some(steel, 2)]
    }).collect();
    Table {
        head: vec!["符号", "役割", "構造", "断面", "材種", "配筋", "数", "長さ m", "鋼材 t"],
        widths: vec![1.7, 1.3, 0.7, 2.6, 1.6, 2.2, 0.6, 0.9, 0.8],
        rows,
        note: "材種と配筋は、符号の欄に書いた内容です。鋼材の重さは、SRCでは中の鉄骨、CFTでは鋼管だけを数え、鉄筋は含みません。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::Doc;
    use crate::scene::Scene;

    #[test]
    fn tables_of_the_sample_house() {
        let mut d = Doc::open(&crate::doc::tests::temp("tables")).unwrap();
        create(&mut d, Template::Home);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let a = areas(&d.data);
        // 10.01m × 7.28m の平屋
        let last = a.rows.last().unwrap();
        assert_eq!(last[2], format!("{:.2}", 10.01 * 7.28));
        assert_eq!(a.rows[a.rows.len() - 2][2], last[2], "部屋の合計が全体と一致する");
        let (f, marks) = fittings(&d.data);
        let count: usize = f.rows.iter().map(|r| r[5].parse::<usize>().unwrap()).sum();
        assert_eq!((count, marks.len()), (16, 16));
        assert!(f.rows.iter().all(|r| r.len() == f.head.len() && f.widths.len() == f.head.len()));
        let bed = d.data.rooms.values().find(|r| r.name == "寝室").unwrap();
        let (got, h) = detected(&d.data, bed);
        assert_eq!((got[0].as_str(), got[3].as_str(), h.round()), ("フロア オーク", "天井", 2400.0));
        assert_eq!(finishes(&d.data).rows.len(), 5);
        assert!(f.csv().starts_with('\u{feff}') && f.csv().lines().count() == f.rows.len() + 1);
    }
}
