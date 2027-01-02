//! 作図ツール：スナップ、点の入力、部材の配置。
//!
//! 作図面で部材を描くときの順
//! 1. snap：カーソルの近くで、端点や交点など、合わせる点を決める。カーソルを動かすたびに呼ぶ
//! 2. draft：次の点をそこにしたときにできる部材を作る。確定前の表示にも、確定するときにも使う
//! 3. click：点を1つ入力する。必要な数がそろったら、draft の部材を commit で建物に加える

use super::lines::line_type;
use super::{App, Options, Shape, Tool};
use crate::asset::Content;
use crate::build::{Builder, Items, Roof, RoofKind, StairShape, Stairs, close_gables, corners, cut_floors, default_roof, new_roof, stair_void, type_ids};
use crate::carve;
use crate::doc::*;
use crate::edit;
use crate::path::{Path, bulge_through};
use crate::region::{Region, Ring};
use crate::scene::CATEGORY_SHIFT;
use crate::text::number;
use egui::{Pos2, Rect};
use glam::{DVec2, DVec3, Vec2, Vec3};
use std::collections::HashMap;

/// 操作の名前と、それで作るか変える項目
pub type Draft = (&'static str, Items);

/// スナップした点（mm）と、その理由
#[derive(Clone, Debug)]
pub struct Snap {
    pub p: DVec3,
    pub label: String,
    /// 位置の根拠になった線
    pub guides: Vec<(DVec3, DVec3)>,
}

/// 画面と座標の変換
#[derive(Clone, Copy)]
pub struct Screen {
    pub rect: Rect,
    pub cam: crate::camera::Camera,
}

impl Screen {
    pub fn aspect(&self) -> f32 {
        self.rect.width() / self.rect.height()
    }
    pub fn ndc(&self, p: Pos2) -> Vec2 {
        let q = (p - self.rect.min) / self.rect.size() * 2.0;
        Vec2::new(q.x - 1.0, 1.0 - q.y)
    }
    pub fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        self.cam.ray(self.ndc(p), self.aspect())
    }
    /// 画面上の位置と奥行き（m）。引数は mm。
    pub fn at(&self, p: DVec3) -> Option<(Pos2, f32)> {
        let (n, depth) = self.cam.project((p / 1000.0).as_vec3(), self.aspect())?;
        let size = self.rect.size();
        Some((self.rect.min + egui::vec2((n.x + 1.0) / 2.0 * size.x, (1.0 - n.y) / 2.0 * size.y), depth))
    }
    /// 線分を画面上の線分にする。視点の後ろへ回る部分は切り取る。
    pub fn line(&self, a: DVec3, b: DVec3) -> Option<[Pos2; 2]> {
        let (dir, _, _) = self.cam.axes();
        let depth = |p: DVec3| ((p / 1000.0).as_vec3() - self.cam.eye).dot(dir) - 0.1;
        let (da, db) = (depth(a), depth(b));
        if da < 0.0 && db < 0.0 {
            return None;
        }
        let cut = |p: DVec3, q: DVec3, dp: f32, dq: f32| if dp < 0.0 { p.lerp(q, (dp / (dp - dq)) as f64) } else { p };
        Some([self.at(cut(a, b, da, db))?.0, self.at(cut(b, a, db, da))?.0])
    }
    /// 高さ z（mm）の水平面と交わる点
    pub fn on_plane(&self, p: Pos2, z: f64) -> Option<DVec3> {
        let (o, d) = self.ray(p);
        let t = (z / 1000.0 - o.z as f64) / d.z as f64;
        (t > 0.0 && t < 5000.0).then(|| {
            let q = (o.as_dvec3() + d.as_dvec3() * t) * 1000.0;
            DVec3::new(q.x, q.y, z)
        })
    }
}

/// 作図中に打ち込んだ「3640」「910*4」「3640,910」を読む
pub fn parse_input(s: &str) -> Option<Vec<f64>> {
    s.split(',').map(|e| expression(e).filter(|v| v.is_finite())).collect()
}

/// 四則演算とかっこを含む式を計算する。読めない式なら None。
/// 足し算と引き算（sum）の中で、掛け算と割り算（product）を、その中で数とかっこ（atom）を読む。
/// 内側の関数ほど先に計算されるので、演算の優先順位のとおりになる（再帰下降構文解析）。
pub fn expression(s: &str) -> Option<f64> {
    fn sum(s: &mut &[u8]) -> Option<f64> {
        let mut v = product(s)?;
        while let Some(c @ (b'+' | b'-')) = s.first().copied() {
            *s = &s[1..];
            let r = product(s)?;
            v = if c == b'+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn product(s: &mut &[u8]) -> Option<f64> {
        let mut v = atom(s)?;
        while let Some(c @ (b'*' | b'/')) = s.first().copied() {
            *s = &s[1..];
            let r = atom(s)?;
            v = if c == b'*' { v * r } else { v / r };
        }
        Some(v)
    }
    /// 式のうち、数、かっこ、符号を読む。s は、読んだ分だけ先へ進む。
    fn atom(s: &mut &[u8]) -> Option<f64> {
        match s.first()? {
            b'-' => {
                *s = &s[1..];
                Some(-atom(s)?)
            }
            b'+' => {
                *s = &s[1..];
                atom(s)
            }
            b'(' => {
                *s = &s[1..];
                let v = sum(s)?;
                *s = s.strip_prefix(b")")?;
                Some(v)
            }
            _ => {
                let n = s.iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
                let v = std::str::from_utf8(&s[..n]).ok()?.parse().ok()?;
                *s = &s[n..];
                Some(v)
            }
        }
    }
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut rest = clean.as_bytes();
    let v = sum(&mut rest)?;
    rest.is_empty().then_some(v)
}

/// 上下が逆になるときに出す説明
pub(super) const UPSIDE_DOWN: &str = "上端が下端より低くなります。上下端のずれを確かめてください";

/// 柱、壁、カーテンウォールの、下端と上端の基準の階とずれを ends にそろえる。平面の位置は変えない。
pub(super) fn set_ends(items: &mut Items, [foot, head]: [Point; 2]) {
    let set = |p: &mut Point, e: &Point| (p.level, p.dz) = (e.level, e.dz);
    for (_, i) in items {
        let Some(Item::Element(e)) = i else { continue };
        match &mut e.body {
            Body::Member { a, b, .. } => {
                set(a, &foot);
                set(b, &head);
            }
            Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. } => {
                set(a, &foot);
                set(b, &foot);
                set(top, &head);
            }
            _ => {}
        }
    }
}

/// 吸着できる線：通り芯や、入力した点を通る補助線など。p は線の上の点、d は向き。
struct Line {
    p: DVec2,
    d: DVec2,
    label: String,
    /// 画面上でのカーソルとの距離
    off: f32,
}

impl App {
    /// 今の作業面の高さ
    pub fn work_z(&self) -> f64 {
        let z = self.doc.data.levels.get(&self.level).map_or(0.0, |l| l.z);
        if self.tool == Tool::Beam && self.opt.upper { self.next_z(z) } else { z }
    }

    /// z より上にある次の階の高さ。なければ3m上。
    pub fn next_z(&self, z: f64) -> f64 {
        self.doc.data.sorted_levels().iter().map(|l| l.1.z).find(|l| *l > z + 500.0).unwrap_or(z + 3000.0)
    }

    /// 高さ foot.z に置く柱や壁の、下端と上端。階の高さが変わると追従するように、下端は foot の階、上端は次の階を基準にして、
    /// ずれ shift を加える。上端が下端より高くならなければ None。
    pub(super) fn ends(&self, shift: [f64; 2], mut foot: DVec3) -> Option<[Point; 2]> {
        let d = &self.doc.data;
        // 3Dでは、すでにずらして置いた部材の端に点を合わせることがある。その高さには同じずれが含まれるので、階の高さに戻す。
        // 階の高さそのものを指したときは、その階を基準にする。
        let level = |z: f64| d.levels.values().map(|l| l.z).find(|l| (l - z).abs() < 0.5);
        if let (None, Some(z)) = (level(foot.z), level(foot.z - shift[0])) {
            foot.z = z;
        }
        let mut ends = [foot, foot.truncate().extend(self.next_z(foot.z))].map(|p| d.point_at(p));
        ends.iter_mut().zip(shift).for_each(|(p, dz)| p.dz += dz);
        (d.z(&ends[1]) - d.z(&ends[0]) >= 1.0).then_some(ends)
    }

    /// 柱や壁の設定に添える、部材の高さと、上下端の基準の階
    pub(super) fn ends_note(&self, shift: [f64; 2]) -> std::result::Result<String, &'static str> {
        let d = &self.doc.data;
        let [a, b] = self.ends(shift, DVec3::Z * self.work_z()).ok_or(UPSIDE_DOWN)?;
        let at = |p: &Point| {
            let name = d.levels.get(&p.level).map_or("", |l| l.name.as_str());
            if p.dz == 0.0 { name.to_owned() } else { format!("{name}{}{}", if p.dz > 0.0 { "＋" } else { "−" }, number(p.dz.abs())) }
        };
        Ok(format!("{} mm（{} 〜 {}）", number(d.z(&b) - d.z(&a)), at(&a), at(&b)))
    }

    /// 作業中の階から次の階までの、階段で上る高さ
    pub(super) fn climb(&self) -> f64 {
        let z = self.work_z();
        self.next_z(z) - z
    }

    pub fn snap(&self, pane: usize, screen: &Screen, cursor: Pos2, free: bool, lock: bool) -> Option<Snap> {
        self.snap_from(pane, screen, cursor, free, lock, self.input.points.last().copied(), false)
    }

    /// last を前の点とみなしてスナップする。moving なら、選択中の部材は動かしている途中なので、合わせる相手から外す。
    /// free はスナップを止めるとき、lock は Shift で向きを固定しているとき。
    ///
    /// 1. 通り芯の交点、端点、中点などのうち、カーソルから11画素以内で最も近い点に合わせる
    /// 2. 点がなければ、水平・垂直・45°、通り芯、部材の軸線、下図の線のうち、近くを通る線を集める
    /// 3. 近くで2本が交わればその交点、そうでなければ最も近い線の上で、刻みに合う位置にする
    /// 4. 線もなければ、前の点（なければ原点）から刻みに合う位置にする
    #[allow(clippy::too_many_arguments)]
    pub(super) fn snap_from(&self, pane: usize, screen: &Screen, cursor: Pos2, free: bool, lock: bool, last: Option<DVec3>, moving: bool) -> Option<Snap> {
        let plan = pane == 0;
        let z = if plan { self.work_z() } else { last.map_or(self.work_z(), |p| p.z) };
        let raw = screen.on_plane(cursor, z);
        let best = if free { None } else { self.near_point(pane, screen, cursor, z, moving) };
        if let Some(s) = best {
            if !lock || last.is_none() {
                return Some(s);
            }
        }
        let raw = raw?;
        if free {
            return Some(Snap { p: raw, label: "スナップなし".into(), guides: vec![] });
        }

        // 線へのスナップ。2本見つかれば交点に合わせる。
        let at = raw.truncate();
        let lines = self.near_lines(pane, screen, cursor, at, z, last, lock, moving);
        let step = self.opt.step.max(1.0);
        let guide = |l: &Line, p: DVec2| {
            let from = last.map(|q| q.truncate()).filter(|q| (p - *q).perp_dot(l.d).abs() < 1.0).unwrap_or(p - l.d * 3000.0);
            (from.extend(z), p.extend(z))
        };
        if let Some(first) = lines.first() {
            let second = lines.iter().skip(1).find(|l| l.d.perp_dot(first.d).abs() > 0.05);
            if let Some(l) = second {
                // first の線の上を、l と交わる所まで進む長さ
                let t = (l.p - first.p).perp_dot(l.d) / first.d.perp_dot(l.d);
                let p = first.p + first.d * t;
                let near = screen.at(p.extend(z)).is_some_and(|s| s.0.distance(cursor) < 14.0);
                if near {
                    let guides = vec![guide(first, p), guide(l, p)];
                    return Some(Snap { p: p.extend(z), label: format!("{} と {} の交点", first.label, l.label), guides });
                }
            }
            // 線の上では、前の点（なければ線の基点）からの距離を刻みに合わせる
            let origin = last.map(|q| q.truncate()).filter(|q| (first.p - *q).perp_dot(first.d).abs() < 1.0).unwrap_or(first.p);
            let t = ((at - origin).dot(first.d) / step).round() * step;
            let p = origin + first.d * t;
            return Some(Snap { p: p.extend(z), label: first.label.clone(), guides: vec![guide(first, p)] });
        }
        let base = last.map_or(DVec2::ZERO, |l| l.truncate());
        let p = base + ((at - base) / step).round() * step;
        Some(Snap { p: p.extend(z), label: format!("{step}mm 刻み"), guides: vec![] })
    }

    /// 通り芯の交点、部材の端点と中点、床の角、下図の端点、入力した点のうち、カーソルから11画素以内で最も合う点。
    ///
    /// 返した `Snap` は `input.snap` に入り、画面ではカーソルの印と、種類の名前（label）になる。クリックすると、その p が部材の端の位置（mm）になる。
    /// - `z`：点を置く高さ。平面では、見つけた点の高さもこの値にそろえる
    /// - `moving`：選択中の部材を動かしている途中か。自分自身の端点に吸い付かないように、相手から外す
    fn near_point(&self, pane: usize, screen: &Screen, cursor: Pos2, z: f64, moving: bool) -> Option<Snap> {
        let plan = pane == 0;
        let data = &self.doc.data;
        let raw = screen.on_plane(cursor, z);
        let look = self.look(pane);
        let mut best: Option<(f32, Snap)> = None;
        // 点を1つ調べ、これまでの候補より良ければ best に入れる。
        // penalty は種類ごとの優先度で、小さいほど選ばれやすい（通り芯の交点 0、端点 0.5、中点 3 など）。
        let mut node = |p: DVec3, label: &str, penalty: f32| {
            let Some((s, depth)) = screen.at(p) else { return };
            // 透視図では、同じくらいの近さなら手前の点を優先する
            let off = s.distance(cursor);
            let score = off + penalty + if plan { 0.0 } else { depth * 0.02 };
            if off < 11.0 && best.as_ref().is_none_or(|b| score < b.0) {
                let p = if plan { DVec3::new(p.x, p.y, z) } else { p };
                best = Some((score, Snap { p, label: label.into(), guides: vec![] }));
            }
        };
        let (xs, ys): (Vec<_>, Vec<_>) = data.grids.values().partition(|g| g.along_y);
        for x in &xs {
            for y in &ys {
                node(DVec3::new(x.pos, y.pos, z), &format!("通り芯 {}・{}", x.name, y.name), 0.0);
            }
        }
        let seen = |z: f64| z / 1000.0 >= look.clip.x as f64 - 0.01 && z / 1000.0 <= look.clip.y as f64 + 0.01;
        // 平面では、カーソルの近くにある部材だけを調べる
        let near = raw.filter(|_| plan).and_then(|c| self.model.near(c.truncate(), self.reach(screen, cursor, 12.0)));
        for e in self.listed(&near, moving) {
            let role = data.types.get(&e.ty).map_or(0, |t| t.role as u32);
            if self.model.veiled.contains(&e.ty) {
                continue;
            }
            match &e.body {
                // 平面では床を透かして見せるので、床の角にはいつでも合わせられる
                Body::Slab { at, outline, slope: [0.0, 0.0], .. } => {
                    let z = data.z(at);
                    if seen(z) && (plan || look.hidden >> role & 1 == 0) {
                        outline.iter().for_each(|p| node(DVec3::new(p[0], p[1], z), "床の角", 1.0));
                    }
                }
                Body::Member { a, b, .. } | Body::Wall { a, b, .. } | Body::Stair { a, b, .. } | Body::Curtain { a, b, .. } | Body::Shell { a, b, .. } | Body::Line { a, b, .. } if look.hidden >> role & 1 == 0 && (plan || !e.is_line()) => {
                    let (a, b) = (data.at(a), data.at(b));
                    for p in [a, b] {
                        if seen(p.z) {
                            node(p, "端点", 0.5);
                        }
                    }
                    let mut m = (a + b) / 2.0;
                    if let Some(p) = e.path().filter(|p| p.theta != 0.0) {
                        m = p.point(p.len() / 2.0).extend(m.z);
                        if let Some(c) = p.center().filter(|_| seen(a.z)) {
                            node(c.extend(a.z), "円弧の中心", 2.0);
                        }
                    }
                    if seen(m.z) && a.truncate().distance(b.truncate()) > 1.0 {
                        node(m, "中点", 3.0);
                    }
                }
                _ => {}
            }
        }
        if let Some(c) = raw.filter(|_| plan) {
            for n in self.underlay_near(c.truncate(), self.reach(screen, cursor, 11.0)).0 {
                node(n.extend(z), "下図の端点", 1.0);
            }
        }
        for (i, p) in self.input.points.iter().enumerate() {
            node(*p, if i == 0 { "始点" } else { "入力した点" }, 0.0);
        }
        best.map(|b| b.1)
    }

    /// カーソルの近くを通る線を、近い順に集める。前の点からの水平・垂直・45°、通り芯、部材の軸線、下図の線を調べる。
    ///
    /// 呼び出し元（`snap_from`）が、2本の交点か、最も近い線の上の点を選ぶ。選んだ線は `Snap::guides` として、画面に案内の線で表れる。
    /// - `at`：カーソルの位置（mm）
    /// - `last`：前に入力した点。水平・垂直・45°の線は、ここから引く
    /// - `lock`：Shift で向きを固定しているか。固定中は、離れていても最も近い向きの線を使う
    fn near_lines(&self, pane: usize, screen: &Screen, cursor: Pos2, at: DVec2, z: f64, last: Option<DVec3>, lock: bool, moving: bool) -> Vec<Line> {
        let (plan, data) = (pane == 0, &self.doc.data);
        let off = |p: DVec2, d: DVec2| {
            let foot = p + d * (at - p).dot(d);
            screen.at(foot.extend(z)).map_or(f32::MAX, |s| s.0.distance(cursor))
        };
        let mut lines: Vec<Line> = vec![];
        let push = |lines: &mut Vec<Line>, p: DVec2, d: DVec2, label: String, limit: f32| {
            let off = off(p, d);
            if off < limit {
                lines.push(Line { p, d, label, off });
            }
        };
        if let Some(l) = last {
            let v = at - l.truncate();
            for (k, name) in [(0, "水平"), (2, "垂直"), (1, "45°"), (3, "45°")] {
                let d = DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_4);
                // Shift を押している間は、最も近い向きに固定する
                let nearest = lock && (v.normalize_or_zero().dot(d).abs() > 0.92);
                push(&mut lines, l.truncate(), d, name.into(), if nearest { f32::MAX } else { 8.0 });
            }
        }
        if !lock || last.is_none() || !lines.is_empty() {
            let limit = 8.0;
            for g in data.grids.values() {
                let (p, d) = if g.along_y { (DVec2::new(g.pos, 0.0), DVec2::Y) } else { (DVec2::new(0.0, g.pos), DVec2::X) };
                push(&mut lines, p, d, format!("通り芯 {}", g.name), limit);
            }
            let near = plan.then_some(at).and_then(|c| self.model.near(c, self.reach(screen, cursor, 9.0)));
            for e in self.listed(&near, moving) {
                let (Body::Member { a, .. } | Body::Wall { a, .. } | Body::Curtain { a, .. } | Body::Line { a, .. }) = &e.body else { continue };
                if e.is_line() && (!plan || self.hides(e.ty)) {
                    continue;
                }
                if (data.z(a) - z).abs() > 1.0 || near.is_none() && data.elements.len() > 200_000 {
                    continue;
                }
                let Some(path) = e.path().filter(|p| p.chord() > 1.0) else { continue };
                let (_, t) = path.nearest(at);
                if t > 0.0 && t < path.len() {
                    // 円弧では、最も近い点での接線に合わせる
                    push(&mut lines, path.point(t), path.tangent(t), if e.is_line() { "線" } else { "部材の軸線" }.into(), limit);
                }
            }
        }
        if plan && (!lock || last.is_none()) {
            for (p, d) in self.underlay_near(at, self.reach(screen, cursor, 8.0)).1 {
                push(&mut lines, p, d, "下図の線".into(), 8.0);
            }
        }
        lines.sort_by(|a, b| a.off.total_cmp(&b.off));
        lines
    }

    /// 番号の一覧にある部材。一覧がなければ全部材。moving なら、選択中の部材を除く。
    fn listed<'a>(&'a self, ids: &'a Option<Vec<Id>>, moving: bool) -> Box<dyn Iterator<Item = &'a Element> + 'a> {
        let all = &self.doc.data.elements;
        match ids {
            Some(v) => Box::new(v.iter().filter(move |i| !(moving && self.selected.contains(*i))).filter_map(|i| all.get(i))),
            None if moving => Box::new(all.iter().filter(|e| !self.selected.contains(e.0)).map(|e| e.1)),
            None => Box::new(all.values()),
        }
    }

    /// 画面で px 分の長さが、作業面で何 mm になるか
    pub fn reach(&self, screen: &Screen, at: Pos2, px: f32) -> f64 {
        let z = self.work_z();
        screen.on_plane(at, z).zip(screen.on_plane(at + egui::vec2(px, 0.0), z)).map_or(0.0, |(a, b)| a.distance(b))
    }

    /// 円弧の通過点を入力する段階なら、円弧の両端
    pub fn arc_ends(&self) -> Option<(DVec3, DVec3)> {
        match (self.tool, &self.input.points[..]) {
            (Tool::Beam | Tool::Wall | Tool::Curtain | Tool::Railing | Tool::Line, [a, b]) if self.opt.arc => Some((*a, *b)),
            (Tool::Slab | Tool::Room | Tool::Void, [.., a]) if self.polygon() => Some((*a, self.input.arc_end?)),
            _ => None,
        }
    }

    /// 角を順に入力して輪郭を描く状態か
    pub fn polygon(&self) -> bool {
        (matches!(self.tool, Tool::Slab | Tool::Void) || self.tool == Tool::Room && !self.opt.room_auto) && self.opt.shape == Shape::Polygon
            || self.tool == Tool::Roof && self.opt.roof == RoofKind::Hip && self.opt.roof_polygon
    }

    /// 打ち込んだ数値から、次の点を決める
    pub fn typed_point(&self) -> Option<DVec3> {
        let values = parse_input(&self.input.typed)?;
        if let (Some((a, b)), [rise]) = (self.arc_ends(), &values[..]) {
            // 円弧の通過点では、数値を矢高（弦からの膨らみ）として、カーソルのある側に膨らませる
            let (p, q) = (a.truncate(), b.truncate());
            let left = (q - p).normalize_or_zero().perp();
            let side = (self.input.snap.as_ref()?.p.truncate() - p).dot(left).signum();
            return Some(((p + q) / 2.0 + left * side * *rise).extend(b.z));
        }
        let last = *self.input.points.last()?;
        match values[..] {
            [len] => {
                let to = self.input.snap.as_ref()?.p;
                let d = (to - last).normalize_or_zero();
                (d != DVec3::ZERO).then(|| last + d * len)
            }
            [dx, dy] => Some(last + DVec3::new(dx, dy, 0.0)),
            [dx, dy, dz] => Some(last + DVec3::new(dx, dy, dz)),
            _ => None,
        }
    }

    /// 描いている途中の床や部屋の輪郭。入力済みの点に、カーソルの位置 p を加えて求める。
    pub fn outline(&self, p: DVec3) -> Option<Vec<DVec2>> {
        let mut ring = self.input.points.iter().map(|p| p.truncate()).collect::<Vec<_>>();
        let (from, to) = (ring.first().copied()?, p.truncate());
        if self.opt.shape == Shape::Rect {
            ring = corners(from, to);
        } else if self.opt.shape == Shape::Circle {
            let r = from.distance(to);
            let n = ((r / 60.0).sqrt() * 8.0).clamp(24.0, 128.0) as usize / 4 * 4;
            let round = |v: DVec2| (v * 100.0).round() / 100.0;
            ring = (0..n).map(|i| round(from + DVec2::from_angle(i as f64 / n as f64 * std::f64::consts::TAU) * r)).collect();
        } else if let Some(end) = self.input.arc_end {
            ring.extend(arc_points(*ring.last()?, end.truncate(), to));
        } else if ring.last().is_none_or(|l| l.distance(to) > 1.0) {
            ring.push(to);
        }
        if ring.len() > 3 && ring[0].distance(ring[ring.len() - 1]) < 1.0 {
            ring.pop();
        }
        (ring.len() >= 3).then_some(ring)
    }

    /// 部品の位置と向き。壁の近くなら、背面を壁の面に付ける。
    fn object_place(&self, ty: Id, p: DVec3) -> (DVec3, f64) {
        let at = p + DVec3::Z * self.opt.lift;
        let Some(t) = self.doc.data.types.get(&ty) else { return (at, self.opt.angle) };
        let (Section::Block { d, .. }, Some(part)) = (t.section, t.part) else { return (at, self.opt.angle) };
        if !self.opt.hug || !part.info().wall {
            return (at, self.opt.angle);
        }
        let q = p.truncate();
        let mut best: Option<(f64, DVec2, f64)> = None;
        // 背面を付けるのは、面までの距離が d/2 + 500 より近い壁。芯はそこから厚さと芯ずれの分だけ離れる。
        let data = &self.doc.data;
        let near = self.model.near(q, d / 2.0 + 5000.0).unwrap_or_else(|| data.elements.keys().copied().collect());
        for e in near.iter().filter_map(|i| data.elements.get(i)) {
            let (Body::Wall { a, top, offset, .. }, Some(path), Some(w)) = (&e.body, e.path(), self.doc.data.types.get(&e.ty)) else { continue };
            if at.z < self.doc.data.z(a) - 1.0 || at.z > self.doc.data.z(top) {
                continue;
            }
            let (_, s) = path.nearest(q);
            if s <= 1.0 || s >= path.len() - 1.0 {
                continue;
            }
            let normal = path.tangent(s).perp();
            let core = path.point(s) + normal * *offset;
            let side = if (q - core).dot(normal) >= 0.0 { 1.0 } else { -1.0 };
            let half = w.section.size().0 / 2.0;
            let gap = (q - core).dot(normal) * side - half;
            if gap < d / 2.0 + 500.0 && best.is_none_or(|b| gap < b.0) {
                let out = normal * side;
                // 正面（-y）を壁から離れる向きに向ける
                best = Some((gap, core + out * (half + d / 2.0), out.to_angle().to_degrees() + 90.0));
            }
        }
        best.map_or((at, self.opt.angle), |(_, c, a)| (c.extend(at.z), (a * 1e6).round() / 1e6))
    }

    /// 次の点を p としたときにできる部材と、操作の名前。確定前の表示にも使う。
    /// 部材を作って返すだけで、建物には加えない。点が足りないときや、作れない位置では None。
    pub fn draft(&mut self, p: DVec3, plan: bool) -> Option<Draft> {
        match self.tool {
            Tool::Room => return self.draft_room(p),
            Tool::Void => return self.draft_void(p),
            Tool::Line => return self.draft_line(p),
            Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror => {
                let (label, steps, copy) = self.steps(p)?;
                return Some((label, self.transfer(steps, copy)));
            }
            _ => {}
        }
        let ty = self.current_type(self.tool)?;
        let first = self.input.points.first().copied();
        let last = self.input.points.last().copied();
        let (above, mut opt) = (self.next_z(p.z), self.opt.clone());
        let names = type_ids(&self.doc.data);
        let place = (self.tool == Tool::Object).then(|| self.object_place(ty, p));
        let model = self.doc.data.types.get(&ty).and_then(|t| Some((t.model?, if let Section::Block { h, .. } = t.section { h } else { 0.0 })));
        // 柱は指した点、壁とカーテンウォールは始点の高さで、上下端が決まる
        let ends = opt.ends(self.tool).and_then(|s| self.ends(*s, first.unwrap_or(p)));
        let mut b = Builder::new(&mut self.doc);
        let label = match self.tool {
            Tool::Column => {
                b.member(ty, p, p.truncate().extend(above));
                set_ends(&mut b.items, ends?);
                "柱を配置"
            }
            Tool::Footing => {
                b.member(ty, p - DVec3::Z * opt.depth, p);
                "独立基礎を配置"
            }
            Tool::Beam => {
                let (from, to, bulge) = arc(&self.input.points, p)?;
                let id = b.member(ty, from, to);
                set_curve(&mut b.items, id, bulge, opt.rise / (from.distance(to) / 2.0).max(1.0), 0.0);
                "梁を配置"
            }
            Tool::Slant => {
                let mut p = p;
                if plan {
                    p.z = above;
                }
                let from = last?;
                let id = b.member(ty, from, p);
                set_curve(&mut b.items, id, 0.0, opt.rise / (from.distance(p) / 2.0).max(1.0), 0.0);
                "斜材を配置"
            }
            Tool::Wall | Tool::Curtain => return self.draft_wall(ty, p, above, ends, &opt),
            Tool::Slab => {
                let ring = self.outline(p)?;
                let mut b = Builder::new(&mut self.doc);
                b.slab(ty, first? + DVec3::Z * opt.slab_dz, ring, DVec2::ZERO);
                return Some(("床を配置", b.items));
            }
            Tool::Stair => {
                let a = last?;
                let z = if p.z > a.z + 500.0 { p.z } else { above };
                if opt.stair_shape == StairShape::Spiral {
                    let d = p.truncate() - a.truncate();
                    let (at, top) = (b.point(a), b.point(a.truncate().extend(z)));
                    let turn = opt.turn * if opt.stair_left { 1.0 } else { -1.0 };
                    b.add(ty, Body::Spiral { at, top, radius: d.length().round(), start: d.to_angle().to_degrees(), turn, steps: opt.stair_steps });
                } else {
                    let rail = names.get("手すり").copied().filter(|_| opt.stair_rail);
                    b.stairs(&Stairs { ty, shape: opt.stair_shape, width: opt.stair, left: opt.stair_left, rail, steps: opt.stair_steps }, a, p.truncate(), z);
                }
                "階段を配置"
            }
            Tool::Object => {
                let (at, angle) = place?;
                let at = b.point(at);
                let angle = angle.rem_euclid(360.0);
                b.add(ty, match model {
                    Some((m, h)) => super::models::standing(&at, angle, opt.mirror, m, h),
                    None => Body::Object { at, angle, flip: opt.mirror },
                });
                "部品を配置"
            }
            Tool::Railing => {
                let (from, to, bulge) = arc(&self.input.points, p)?;
                let (a, e) = (b.point(from), b.point(to));
                b.add(ty, Body::Railing { a, b: e, bulge, style: opt.rail_style });
                "手すりを配置"
            }
            Tool::Spread => {
                let [p0, p1, q0] = self.input.points[..] else { return None };
                b.spread(ty, [p0, p1], [q0, p], opt.pitch.max(50.0), opt.ends);
                "割付で配置"
            }
            Tool::Roof => return self.draft_roof(p, &opt, &names),
            Tool::Select | Tool::Opening | Tool::Dim | Tool::Room | Tool::Void | Tool::Trim | Tool::Parallel | Tool::Split | Tool::Underlay | Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror | Tool::Line => return None,
        };
        Some((label, b.items))
    }

    /// 部屋。壁に囲まれた範囲を自動で求めるか、輪郭を点で指定する。
    fn draft_room(&mut self, p: DVec3) -> Option<Draft> {
        let name = format!("部屋{}", self.doc.data.rooms.len() + 1);
        let mut room = Room { level: self.level, name, ..Room::default() };
        if self.opt.room_auto {
            let r = self.region_at(p.truncate())?;
            (room.outline, room.holes, room.seed) = (r.outline, r.holes, Some(p.truncate().into()));
        } else {
            room.outline = self.outline(p)?.into_iter().map(Into::into).collect();
        }
        Some(("部屋を作成", vec![(self.doc.new_id(), Some(Item::Room(room)))]))
    }

    /// 床の穴。天窓の設定なら、屋根に穴をあけて窓を入れる。
    fn draft_void(&mut self, p: DVec3) -> Option<Draft> {
        let ring: Ring = self.outline(p)?.into_iter().map(Into::into).collect();
        let z = self.work_z();
        let (label, items) = if self.opt.skylight {
            ("天窓を入れる", crate::trim::skylight(&mut self.doc, &ring, z))
        } else {
            ("床に穴をあける", cut_floors(&mut self.doc, &[ring], z - 100.0, z))
        };
        (!items.is_empty()).then_some((label, items))
    }

    /// 平面の線。線の符号がまだなければ、一緒に作る。
    fn draft_line(&mut self, p: DVec3) -> Option<Draft> {
        let (from, to, bulge) = arc(&self.input.points, p)?;
        let mut items = vec![];
        let ty = self.current_type(Tool::Line).unwrap_or_else(|| {
            let id = self.doc.new_id();
            items.push((id, Some(Item::Type(line_type()))));
            id
        });
        // 作業中の階の平面に描く。高さは持たせない。
        let at = |p: DVec3| Point { x: p.x, y: p.y, level: self.level, dz: 0.0 };
        let (style, width) = self.opt.line;
        let body = Body::Line { a: at(from), b: at(to), bulge, style, width };
        items.push((self.doc.new_id(), Some(Item::Element(Element { ty, body }))));
        Some(("線を描く", items))
    }

    /// 壁とカーテンウォール。above は上の階の高さ、ends は設定から決めた上下端で、None なら上下が逆になるので作らない。
    fn draft_wall(&mut self, ty: Id, p: DVec3, above: f64, ends: Option<[Point; 2]>, opt: &Options) -> Option<Draft> {
        let (a, p, bulge) = arc(&self.input.points, p)?;
        let mut b = Builder::new(&mut self.doc);
        if self.tool == Tool::Curtain {
            let (a, e, top) = (b.point(a), b.point(p.truncate().extend(a.z)), b.point(a.truncate().extend(above)));
            let (u, v) = opt.curtain;
            b.add(ty, Body::Curtain { a, b: e, top, offset: opt.offset, bulge, u, v });
            set_ends(&mut b.items, ends?);
            return Some(("カーテンウォールを配置", b.items));
        }
        let id = b.wall(ty, a, p.truncate(), above, vec![]);
        set_curve(&mut b.items, id, bulge, 0.0, opt.offset);
        if let Some((_, Some(Item::Element(Element { body: Body::Wall { attach, .. }, .. })))) = b.items.last_mut() {
            *attach = opt.attach;
        }
        set_ends(&mut b.items, ends?);
        Some(("壁を配置", b.items))
    }

    /// 小屋組。寄棟は多角形の輪郭でも作れる。ほかは、向かい合う2点を角とする長方形にする。
    fn draft_roof(&mut self, p: DVec3, opt: &Options, names: &HashMap<String, Id>) -> Option<Draft> {
        let first = self.input.points.first().copied()?;
        let polygon = opt.roof == RoofKind::Hip && opt.roof_polygon;
        let (lo, hi) = (first.truncate().min(p.truncate()), first.truncate().max(p.truncate()));
        if (hi - lo).min_element() < 900.0 && !polygon {
            return None;
        }
        let mut roof = Roof {
            kind: opt.roof, ridge_x: opt.ridge_x, pitch: opt.slope, eaves: opt.eaves, verge: opt.verge,
            rise: opt.vault_rise, rib_pitch: opt.rib_pitch.max(100.0), flip: opt.shed_flip, ..default_roof(names)
        };
        // 付けない設定のもの（破風板、軒樋と竪樋、軒天井）は、符号の番号を 0 にする
        for (on, ids) in opt.edges.iter().zip([[&mut roof.fascia, &mut 0], [&mut roof.gutter, &mut roof.spout], [&mut roof.soffit, &mut 0]]) {
            if !on {
                ids.into_iter().for_each(|i| *i = 0);
            }
        }
        let ring = if polygon {
            self.input.points.iter().map(|p| p.truncate()).chain([p.truncate()]).collect()
        } else {
            corners(lo, hi)
        };
        let mut items = new_roof(&mut self.doc, roof, ring, first.z).ok()?;
        if opt.gable {
            items.extend(close_gables(&self.doc.data, &items));
        }
        Some(("小屋組を作成", items))
    }

    /// 道具を使っているときに、点 p を1つ入力する。必要な数の点がそろったら、部材を作って建物に加える。
    /// plan は、平面でクリックしたか（3Dなら false）。
    pub fn click(&mut self, p: DVec3, plan: bool) {
        self.input.typed.clear();
        if self.tool == Tool::Underlay {
            if self.under.current.is_none_or(|c| !self.doc.data.underlays.contains_key(&c)) {
                return self.say("先に「下図を読み込む…」で、下図にするファイルを読み込んでください");
            }
            if self.input.points.len() >= 2 {
                self.input.points.clear();
            }
            self.input.points.push(p);
            return self.align_underlay();
        }
        // 部材ができるまでに入力する点の数。寸法と多角形は点の数え方が違うので、この中で処理を終える。
        let need = match self.tool {
            Tool::Column | Tool::Footing | Tool::Object => 1,
            Tool::Room if self.opt.room_auto => 1,
            Tool::Turn => if self.opt.turn_points { 3 } else { 1 },
            Tool::Spread => 4,
            Tool::Dim => return self.click_dimension(p),
            Tool::Beam | Tool::Wall | Tool::Curtain | Tool::Railing | Tool::Line if self.opt.arc => 3,
            _ if self.polygon() => return self.click_polygon(p),
            _ => 2,
        };
        // まだ足りなければ、点を加えて次のクリックを待つ
        if self.input.points.len() + 1 < need {
            self.input.points.push(p);
            return;
        }
        if self.input.points.last().is_some_and(|l| l.distance(p) < 1.0) {
            return;
        }
        let Some((label, mut items)) = self.draft(p, plan) else {
            return self.say(match self.tool {
                Tool::Room => "壁に囲まれた範囲がありません。壁の端がつながっているか確かめてください",
                Tool::Void if self.opt.skylight => "この位置の上に、天窓を入れられる屋根がありません。範囲が屋根の1つの面に収まるように描いてください",
                Tool::Void => "この位置には、穴をあけられる床がありません",
                Tool::Column | Tool::Wall | Tool::Curtain => UPSIDE_DOWN,
                _ => "この位置には作れません。大きさや軒の出を確かめてください",
            });
        };
        if let (Tool::Room, Some((_, Some(Item::Room(r)))), true) = (self.tool, items.first(), self.opt.room_auto) {
            let same = |o: &&Room| o.level == r.level && crate::region::inside(o.center(), &r.outline) && !r.holes.iter().any(|h| crate::region::inside(o.center(), h));
            if let Some(o) = self.doc.data.rooms.values().find(same) {
                return self.say(format!("ここにはすでに「{}」があります", o.name));
            }
        }
        // 階段の通る床に、穴をあける
        if self.tool == Tool::Stair && self.opt.stair_void {
            items.extend(self.stair_holes(&items));
        }
        self.reveal(&items);
        self.commit(label, items);
        let end = if need == 3 { self.input.points[1] } else { p };
        // 梁と壁は、続けて描けるように終点を次の始点にする
        self.input.points = match self.tool {
            Tool::Beam | Tool::Wall | Tool::Curtain | Tool::Railing | Tool::Line => vec![end],
            _ => vec![],
        };
        // 元を残さない変換は、1回で選択に戻る
        if self.tool == Tool::Move || matches!(self.tool, Tool::Turn | Tool::Mirror) && !self.opt.keep {
            self.tool = Tool::Select;
        }
    }

    /// 寸法の道具でのクリック。1点目と2点目で測る範囲を、3点目で寸法線を置く位置を決める。
    /// できた `Dim` は、平面と、平面図・伏図の PDF と DXF に、寸法線と数字で表れる。
    fn click_dimension(&mut self, p: DVec3) {
        let [a, b] = self.input.points[..] else {
            if self.input.points.last().is_none_or(|l| l.distance(p) > 1.0) {
                self.input.points.push(p);
            }
            return;
        };
        let d = self.dimension(a.truncate(), b.truncate(), p.truncate());
        let id = self.doc.new_id();
        self.commit("寸法を記入", vec![(id, Some(Item::Dim(d)))]);
        self.input.points.clear();
    }

    /// 床や部屋などの輪郭を描くときのクリック。始点をもう一度指すと輪郭を閉じ、`finish` で部材にする。
    ///
    /// 「次の辺を円弧にする」（`opt.arc`）を選んでいれば、先に終点（`input.arc_end`）、次に通過点を受け取り、円弧を短い辺の並びに直して加える。
    /// 入力した点（`input.points`）は、画面では作図中の線として表れる。
    fn click_polygon(&mut self, p: DVec3) {
        if self.opt.arc && self.tool != Tool::Roof && !self.input.points.is_empty() {
            let Some(end) = self.input.arc_end else {
                self.input.arc_end = Some(p);
                return;
            };
            let from = self.input.points[self.input.points.len() - 1];
            self.input.arc_end = None;
            let z = self.input.points[0].z;
            self.input.points.extend(arc_points(from.truncate(), end.truncate(), p.truncate()).into_iter().map(|q| q.extend(z)));
            if self.input.points.len() > 3 && self.input.points[0].distance(end) < 1.0 {
                self.input.points.pop();
                return self.finish();
            }
            return;
        }
        let close = self.input.points.len() >= 3 && self.input.points[0].distance(p) < 1.0;
        if !close {
            if self.input.points.last().is_none_or(|l| l.distance(p) > 1.0) {
                self.input.points.push(p);
            }
            return;
        }
        self.finish();
    }

    /// 作った階段 items が通る床に、穴をあける変更。low は上り始め、top は上り終わりの高さ（mm）で、この間にある床だけが対象になる。
    /// 画面では床に開口ができ、床の面積と体積もその分減る。
    fn stair_holes(&mut self, items: &Items) -> Items {
        // 上る高さは、作った階段の最も高い点で決まる
        let high = items.iter().filter_map(|(_, i)| if let Some(Item::Element(e)) = i { Some(e) } else { None });
        let zs: Vec<f64> = high.filter(|e| matches!(e.body, Body::Stair { .. } | Body::Spiral { .. })).flat_map(|e| e.points()).map(|p| self.doc.data.z(p)).collect();
        let (low, top) = zs.iter().fold((f64::MAX, f64::MIN), |(l, h), z| (l.min(*z), h.max(*z)));
        let rings = stair_void(&self.doc.data, items, top);
        cut_floors(&mut self.doc, &rings, low + 1500.0, top)
    }

    /// 2点 a, b と、寸法線を置く位置から寸法を決める。
    /// a と b が斜めに並ぶとき、寸法線を上下に引き出せば横の長さ、左右に引き出せば縦の長さを測る。
    pub fn dimension(&self, a: DVec2, b: DVec2, on: DVec2) -> Dim {
        let (lo, hi) = (a.min(b), a.max(b));
        let between = |v: f64, k: usize| v > lo[k] && v < hi[k];
        let dir = match (between(on.x, 0), between(on.y, 1)) {
            _ if hi.x - lo.x < 1.0 => DVec2::Y,
            _ if hi.y - lo.y < 1.0 => DVec2::X,
            (true, false) => DVec2::X,
            (false, true) => DVec2::Y,
            _ => (b - a).normalize_or_zero(),
        };
        Dim { level: self.level, a: a.into(), b: b.into(), on: on.into(), dir: dir.into() }
    }

    /// 多角形の入力を閉じる
    pub fn finish(&mut self) {
        self.input.arc_end = None;
        if self.polygon() && self.input.points.len() >= 3 {
            let last = self.input.points[self.input.points.len() - 1];
            match self.draft(last, true) {
                Some((label, items)) => {
                    self.reveal(&items);
                    self.commit(label, items);
                }
                None => self.say("輪郭が交差しているか、軒の出が大きすぎます"),
            }
        }
        self.input.points.clear();
        self.input.typed.clear();
    }

    /// 指した壁に開口をあける
    pub fn open_wall(&mut self, id: Id, hit: DVec3) {
        let Some(mut e) = self.doc.data.elements.get(&id).cloned() else { return };
        if matches!(e.body, Body::Mesh { .. }) {
            return self.open_solid(id, e, hit);
        }
        let (path, lean) = (e.path(), e.lean());
        let low = e.points().first().map_or(0.0, |p| self.doc.data.z(p));
        let (Body::Wall { openings, .. }, Some(path)) = (&mut e.body, path) else {
            self.say("開口は壁の上でクリックしてください");
            return;
        };
        let len = path.len();
        let (w, h, sill) = self.opt.opening;
        if w >= len {
            self.say("開口の幅が壁より広くなっています");
            return;
        }
        let t = path.nearest(hit.truncate()).1;
        // 指した側へ開くようにする
        let right = (hit.truncate() - path.point(t)).dot(path.tangent(t).perp()) < lean * (hit.z - low);
        let flip = self.opt.flip & !2 | (right as u8) << 1;
        let step = self.opt.step.max(1.0);
        let at = (((t - w / 2.0) / step).round() * step).clamp(0.0, len - w);
        if openings.iter().any(|o| at < o.at + o.w && o.at < at + w && sill < o.sill + o.h && o.sill < sill + h) {
            self.say("ほかの開口と重なっています");
            return;
        }
        openings.push(Opening { at, sill, w, h, fill: self.opt.fill, flip });
        self.commit("開口を追加", vec![(id, Some(Item::Element(e)))]);
    }

    /// 取り込んだ立体の、指した面に開口をあける
    fn open_solid(&mut self, id: Id, mut e: Element, hit: DVec3) {
        let Body::Mesh { at, angle, flip, shape, cuts } = &mut e.body else { return };
        let Some(Content::Shape(m)) = self.doc.data.assets.get(shape).map(|a| &a.content) else { return };
        // 指した点を、立体の中心を原点とする、動かす前の座標に直す
        let mut p = glam::DQuat::from_rotation_z(-angle.to_radians()) * (hit - self.doc.data.at(at));
        if *flip {
            p.x = -p.x;
        }
        let result = carve::place(m, p, self.opt.opening, self.opt.step.max(1.0)).and_then(|mut c| {
            c.fill = self.opt.fill;
            // 指した側へ開くようにする。反転した部材では、吊元の左右が入れ替わる。
            c.flip = (self.opt.flip & !2 | 2) ^ *flip as u8;
            if cuts.iter().any(|o| carve::clash(o, &c)) {
                return Err("ほかの開口と重なっています".into());
            }
            cuts.push(c);
            carve::pierced(m, cuts).map(|_| ()).map_err(|e| format!("この立体には開口をあけられません（{e}）"))
        });
        match result {
            Ok(()) => self.commit("開口を追加", vec![(id, Some(Item::Element(e)))]),
            Err(e) => self.say(e),
        }
    }

    /// 点 p を囲む壁の内側
    pub fn region_at(&mut self, p: DVec2) -> Option<Region> {
        if self.cache.regions.as_ref().is_none_or(|r| (r.0, r.1) != (self.cache.panels_changed, self.level)) {
            self.cache.regions = Some((self.cache.panels_changed, self.level, crate::region::enclosed(&self.doc.data, self.level)));
        }
        self.cache.regions.as_ref()?.2.iter().find(|r| r.contains(p)).cloned()
    }

    /// 平行複写でできる部材。p のある側へ写す。
    pub fn parallel_at(&self, id: Id, p: DVec2) -> Result<Element, String> {
        let e = self.doc.data.elements.get(&id).ok_or("部材がありません")?;
        let path = e.path().ok_or("壁や梁など、線で描いた部材を選んでください")?;
        let s = path.nearest(p).1;
        let side = (p - path.point(s)).dot(path.tangent(s).perp());
        edit::parallel(e, self.opt.distance * if side < 0.0 { -1.0 } else { 1.0 })
    }

    /// 延長切断で、指した部材がどう変わるか
    pub fn trim_at(&self, id: Id, p: DVec2) -> Option<Result<Items, String>> {
        let (first, at, line) = self.input.picked?;
        Some(match first {
            Some(f) if self.opt.corner => edit::corner(&self.doc.data, (f, at), (id, p)),
            _ => edit::trim(&self.doc.data, id, p, &line).map(|e| vec![(id, Some(Item::Element(e)))]),
        })
    }

    /// 部材を直接指すツール（延長切断、平行、分割）でのクリック
    pub fn click_line(&mut self, hit: Option<(Id, DVec3)>, cursor: DVec2, reach: f64) {
        // トリムは2回クリックする。1回目で境界（picked）を決め、2回目で、延ばすか切る部材を選ぶ。平行と分割は1回で終わる。
        let result = match (self.tool, hit) {
            (Tool::Trim, hit) if self.input.picked.is_none() => {
                let line = hit.and_then(|(id, p)| Some((Some(id), p.truncate(), self.doc.data.elements.get(&id)?.path().filter(|p| p.chord() > 1.0)?)));
                // 部材がなければ、近くの通り芯を境界にする
                let grid = || self.doc.data.grids.values().filter(|_| !self.opt.corner).find_map(|g| {
                    let (a, d) = if g.along_y { (DVec2::new(g.pos, 0.0), DVec2::Y) } else { (DVec2::new(0.0, g.pos), DVec2::X) };
                    ((cursor - a).perp_dot(d).abs() < reach).then(|| (None, cursor, Path::new(a, a + d * 1000.0, 0.0)))
                });
                self.input.picked = line.or_else(grid);
                if self.input.picked.is_none() {
                    self.say("壁や梁など、線で描いた部材か通り芯をクリックしてください");
                }
                return;
            }
            (_, None) => Err("壁や梁など、線で描いた部材をクリックしてください".into()),
            (Tool::Trim, Some((id, p))) => {
                let r = self.trim_at(id, p.truncate()).unwrap_or(Ok(vec![]));
                if self.opt.corner && r.is_ok() {
                    self.input.picked = None;
                }
                r.map(|items| ("延長・切断", items))
            }
            (Tool::Parallel, Some((id, p))) => self.parallel_at(id, p.truncate()).map(|e| ("平行に複写", vec![(self.doc.new_id(), Some(Item::Element(e)))])),
            (_, Some((id, p))) => edit::split(&self.doc.data, id, p.truncate(), self.opt.step)
                .map(|(a, b)| ("分割", vec![(id, Some(Item::Element(a))), (self.doc.new_id(), Some(Item::Element(b)))])),
        };
        match result {
            Ok((label, items)) => self.commit(label, items),
            Err(e) => self.say(e),
        }
    }

    /// 選択した部材1つの、動かせる点
    pub fn grips(&self) -> Vec<DVec3> {
        let (Tool::Select, 1) = (self.tool, self.selected.len()) else { return vec![] };
        let Some(e) = self.selected.iter().next().and_then(|i| self.doc.data.elements.get(i)) else { return vec![] };
        let z = self.work_z();
        match &e.body {
            Body::Slab { outline, holes, .. } if outline.len() + holes.iter().map(Vec::len).sum::<usize>() <= 80 => {
                outline.iter().chain(holes.iter().flatten()).map(|p| DVec3::new(p[0], p[1], z)).collect()
            }
            Body::Slab { .. } => vec![],
            Body::Object { at, .. } | Body::Spiral { at, .. } | Body::Mesh { at, .. } => vec![at.xy().extend(z)],
            _ => e.points()[..2].iter().map(|p| p.xy().extend(z)).collect(),
        }
    }

    /// n 番目の点を to へ動かした部材
    pub fn with_grip(&self, n: usize, to: DVec2) -> Option<(Id, Element)> {
        let id = *self.selected.iter().next()?;
        let mut e = self.doc.data.elements.get(&id)?.clone();
        // 柱のように両端が同じ位置なら、傾けずに全体を動かす
        let whole = matches!(e.path(), Some(p) if p.chord() < 1.0);
        match &mut e.body {
            Body::Slab { outline, holes, .. } => *outline.iter_mut().chain(holes.iter_mut().flatten()).nth(n)? = to.into(),
            Body::Mesh { at, .. } => at.set_xy(to),
            Body::Object { at, .. } => at.set_xy(to),
            Body::Spiral { at, top, .. } => {
                at.set_xy(to);
                top.set_xy(to);
            }
            Body::Wall { a, top, .. } | Body::Curtain { a, top, .. } if n == 0 => {
                a.set_xy(to);
                top.set_xy(to);
            }
            _ => {
                for (i, p) in e.points_mut().into_iter().take(2).enumerate() {
                    if whole || i == n {
                        p.set_xy(to);
                    }
                }
            }
        }
        Some((id, e))
    }

    /// 平面で見せる床の輪郭
    pub fn floor_outlines(&self) -> Vec<Vec<DVec3>> {
        let clip = self.look(0).clip * 1000.0;
        let mut out = vec![];
        for e in self.doc.data.elements.values() {
            let Body::Slab { at, outline, holes, .. } = &e.body else { continue };
            let z = self.doc.data.z(at);
            if z < clip.x as f64 || z > clip.y as f64 || self.hides(e.ty) {
                continue;
            }
            for r in std::iter::once(outline).chain(holes) {
                out.push(r.iter().map(|p| DVec3::new(p[0], p[1], z)).collect());
            }
        }
        out
    }
}

/// 入力した点から、始点・終点・bulge を決める。2点だけなら直線。
fn arc(points: &[DVec3], p: DVec3) -> Option<(DVec3, DVec3, f64)> {
    match points {
        [a] => Some((*a, p, 0.0)),
        [a, b] => Some((*a, *b, bulge_through(a.truncate(), b.truncate(), p.truncate()))),
        _ => None,
    }
}

/// a の次の点から b までを、p を通る円弧で結ぶ
fn arc_points(a: DVec2, b: DVec2, p: DVec2) -> Vec<DVec2> {
    let path = Path::new(a, b, bulge_through(a, b, p));
    path.points().into_iter().skip(1).map(|p| (p * 100.0).round() / 100.0).collect()
}

/// 作った部材 id に曲がりを付ける。curve は平面での円弧、rise は線材の反り、shift は壁の芯ずれ。
fn set_curve(items: &mut Items, id: Id, curve: f64, rise: f64, shift: f64) {
    let Some((_, Some(Item::Element(e)))) = items.iter_mut().find(|i| i.0 == id) else { return };
    match &mut e.body {
        Body::Member { bulge, arch, .. } => (*bulge, *arch) = (curve, rise.clamp(-1.0, 1.0)),
        Body::Wall { bulge, offset, .. } => (*bulge, *offset) = (curve, shift),
        _ => {}
    }
}

/// 床・屋根面を隠すためのビット
pub const FLOORS: u32 = 1 << Role::Floor as u32 | 1 << Role::Roof as u32 | 1 << Role::Ceiling as u32;
const _: () = assert!(CATEGORY_SHIFT == 16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_expressions() {
        assert_eq!(expression("910*4"), Some(3640.0));
        assert_eq!(expression("(1000 + 500)/2 - 50"), Some(700.0));
        assert_eq!(expression("-3*2"), Some(-6.0));
        assert_eq!(expression("+200"), Some(200.0));
        assert_eq!(parse_input("3640, 910/2"), Some(vec![3640.0, 455.0]));
        for bad in ["", "12a", "3*", "(1", "1/0"] {
            assert_eq!(parse_input(bad), None, "{bad}");
        }
    }
}
