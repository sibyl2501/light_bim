//! 作図ツール：スナップ、点の入力、部材の配置。

use super::{App, Tool};
use crate::build::{Builder, Items, Roof, corners, default_roof, type_ids};
use crate::doc::*;
use crate::scene::CATEGORY_SHIFT;
use egui::{Pos2, Rect};
use glam::{DVec2, DVec3, Vec2, Vec3};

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

/// 四則演算とかっこ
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
    fn atom(s: &mut &[u8]) -> Option<f64> {
        match s.first()? {
            b'-' => {
                *s = &s[1..];
                Some(-atom(s)?)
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

    pub fn snap(&self, pane: usize, screen: &Screen, cursor: Pos2, free: bool, lock: bool) -> Option<Snap> {
        let plan = pane == 0;
        let data = &self.doc.data;
        let last = self.points.last().copied();
        let z = if plan { self.work_z() } else { last.map_or(self.work_z(), |p| p.z) };
        let raw = screen.on_plane(cursor, z);
        let look = self.look(pane);
        let mut best: Option<(f32, Snap)> = None;
        if !free {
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
            for e in data.elements.values() {
                let role = data.types.get(&e.ty).map_or(0, |t| t.role as u32);
                match &e.body {
                    // 平面では床を透かして見せるので、床の角にはいつでも合わせられる
                    Body::Slab { at, outline, slope: [0.0, 0.0], .. } => {
                        let z = data.z(at);
                        if seen(z) && (plan || look.hidden >> role & 1 == 0) {
                            outline.iter().for_each(|p| node(DVec3::new(p[0], p[1], z), "床の角", 1.0));
                        }
                    }
                    Body::Member { a, b, .. } | Body::Wall { a, b, .. } | Body::Stair { a, b, .. } if look.hidden >> role & 1 == 0 => {
                        let (a, b) = (data.at(a), data.at(b));
                        for p in [a, b] {
                            if seen(p.z) {
                                node(p, "端点", 0.5);
                            }
                        }
                        let m = (a + b) / 2.0;
                        if seen(m.z) && a.truncate().distance(b.truncate()) > 1.0 {
                            node(m, "中点", 3.0);
                        }
                    }
                    _ => {}
                }
            }
            for (i, p) in self.points.iter().enumerate() {
                node(*p, if i == 0 { "始点" } else { "入力した点" }, 0.0);
            }
        }
        if let Some((_, s)) = best {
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
            for e in data.elements.values() {
                let (Body::Member { a, b, .. } | Body::Wall { a, b, .. }) = &e.body else { continue };
                if (data.z(a) - z).abs() > 1.0 || data.elements.len() > 200_000 {
                    continue;
                }
                let (a, b) = (a.xy(), b.xy());
                let d = (b - a).normalize_or_zero();
                let t = (at - a).dot(d);
                if d != DVec2::ZERO && t > 0.0 && t < a.distance(b) {
                    push(&mut lines, a, d, "部材の軸線".into(), limit);
                }
            }
        }
        lines.sort_by(|a, b| a.off.total_cmp(&b.off));
        let step = self.opt.step.max(1.0);
        let guide = |l: &Line, p: DVec2| {
            let from = last.map(|q| q.truncate()).filter(|q| (p - *q).perp_dot(l.d).abs() < 1.0).unwrap_or(p - l.d * 3000.0);
            (from.extend(z), p.extend(z))
        };
        if let Some(first) = lines.first() {
            let second = lines.iter().skip(1).find(|l| l.d.perp_dot(first.d).abs() > 0.05);
            if let Some(l) = second {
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

    /// 打ち込んだ数値から、次の点を決める
    pub fn typed_point(&self) -> Option<DVec3> {
        let last = *self.points.last()?;
        match parse_input(&self.typed)?[..] {
            [len] => {
                let to = self.snap.as_ref()?.p;
                let d = (to - last).normalize_or_zero();
                (d != DVec3::ZERO).then(|| last + d * len)
            }
            [dx, dy] => Some(last + DVec3::new(dx, dy, 0.0)),
            [dx, dy, dz] => Some(last + DVec3::new(dx, dy, dz)),
            _ => None,
        }
    }

    /// 次の点を p としたときにできる部材。確定前の表示にも使う。
    pub fn draft(&mut self, p: DVec3, plan: bool) -> Option<(&'static str, Items)> {
        let ty = self.current_type(self.tool)?;
        let first = self.points.first().copied();
        let last = self.points.last().copied();
        let (above, opt) = (self.next_z(p.z), self.opt.clone());
        let names = type_ids(&self.doc.data);
        let selected: Vec<Id> = self.selected.iter().copied().collect();
        let mut b = Builder::new(&mut self.doc);
        let label = match self.tool {
            Tool::Column => {
                b.member(ty, p, p.truncate().extend(above));
                "柱を配置"
            }
            Tool::Footing => {
                b.member(ty, p - DVec3::Z * opt.depth, p);
                "独立基礎を配置"
            }
            Tool::Beam => {
                b.member(ty, last?, p);
                "梁を配置"
            }
            Tool::Slant => {
                let mut p = p;
                if plan {
                    p.z = above;
                }
                b.member(ty, last?, p);
                "斜材を配置"
            }
            Tool::Wall => {
                let a = last?;
                let top = self.doc.data.sorted_levels().iter().map(|l| l.1.z).find(|l| *l > a.z + 500.0).unwrap_or(a.z + 3000.0);
                let mut b2 = Builder::new(&mut self.doc);
                let id = b2.wall(ty, a, p.truncate(), top, vec![]);
                if let Some((_, Some(Item::Element(Element { body: Body::Wall { offset, .. }, .. })))) = b2.items.iter_mut().find(|i| i.0 == id) {
                    *offset = opt.offset;
                }
                return Some(("壁を配置", b2.items));
            }
            Tool::Slab => {
                let mut ring = self.points.iter().map(|p| p.truncate()).collect::<Vec<_>>();
                if opt.rect {
                    ring = corners(first?.truncate(), p.truncate());
                } else if ring.last().is_none_or(|l| l.distance(p.truncate()) > 1.0) {
                    ring.push(p.truncate());
                }
                if ring.len() < 3 {
                    return None;
                }
                b.slab(ty, first?, ring, DVec2::ZERO);
                "床を配置"
            }
            Tool::Stair => {
                let a = last?;
                let z = if p.z > a.z + 500.0 { p.z } else { above };
                let (a, p) = (b.point(a), b.point(p.truncate().extend(z)));
                b.add(ty, Body::Stair { a, b: p, width: opt.stair });
                "階段を配置"
            }
            Tool::Spread => {
                let [p0, p1, q0] = self.points[..] else { return None };
                b.spread(ty, [p0, p1], [q0, p], opt.pitch.max(50.0), opt.ends);
                "割付で配置"
            }
            Tool::Roof => {
                let (lo, hi) = (first?.truncate().min(p.truncate()), first?.truncate().max(p.truncate()));
                if (hi - lo).min_element() < 900.0 {
                    return None;
                }
                let roof = Roof { gable: opt.gable, ridge_x: opt.ridge_x, pitch: opt.slope, eaves: opt.eaves, verge: opt.verge, ..default_roof(&names) };
                b.roof(&roof, lo, hi, first?.z);
                "小屋組を作成"
            }
            Tool::Move | Tool::Copy => {
                let d = p - first?;
                let copies = if self.tool == Tool::Copy { opt.copies.max(1) } else { 1 };
                for n in 1..=copies {
                    for id in &selected {
                        let Some(mut e) = b.doc.data.elements.get(id).cloned() else { continue };
                        e.map_xy(|q| q + d.truncate() * n as f64);
                        for q in e.points_mut() {
                            q.dz += d.z * n as f64;
                        }
                        let id = if self.tool == Tool::Copy { b.doc.new_id() } else { *id };
                        b.items.push((id, Some(Item::Element(e))));
                    }
                }
                if self.tool == Tool::Copy { "複写" } else { "移動" }
            }
            Tool::Select | Tool::Opening => return None,
        };
        Some((label, b.items))
    }

    /// 1点を入力する
    pub fn click(&mut self, p: DVec3, plan: bool) {
        self.typed.clear();
        let need = match self.tool {
            Tool::Column | Tool::Footing => 1,
            Tool::Spread => 4,
            Tool::Slab if !self.opt.rect => {
                let close = self.points.len() >= 3 && self.points[0].distance(p) < 1.0;
                if !close {
                    if self.points.last().is_none_or(|l| l.distance(p) > 1.0) {
                        self.points.push(p);
                    }
                    return;
                }
                return self.finish();
            }
            _ => 2,
        };
        if self.points.len() + 1 < need {
            self.points.push(p);
            return;
        }
        if self.points.last().is_some_and(|l| l.distance(p) < 1.0) {
            return;
        }
        let Some((label, items)) = self.draft(p, plan) else { return };
        self.commit(label, items);
        // 梁と壁は、続けて描けるよう終点を次の始点にする
        self.points = match self.tool {
            Tool::Beam | Tool::Wall => vec![p],
            _ => vec![],
        };
        if matches!(self.tool, Tool::Move) {
            self.tool = Tool::Select;
        }
    }

    /// 多角形の入力を閉じる
    pub fn finish(&mut self) {
        if self.tool == Tool::Slab && !self.opt.rect && self.points.len() >= 3 {
            let last = self.points[self.points.len() - 1];
            if let Some((label, items)) = self.draft(last, true) {
                self.commit(label, items);
            }
        }
        self.points.clear();
        self.typed.clear();
    }

    /// 指した壁に開口をあける
    pub fn open_wall(&mut self, id: Id, hit: DVec3) {
        let Some(mut e) = self.doc.data.elements.get(&id).cloned() else { return };
        let Body::Wall { a, b, openings, .. } = &mut e.body else {
            self.say("開口は壁の上でクリックしてください");
            return;
        };
        let len = a.xy().distance(b.xy());
        let (w, h, sill) = self.opt.opening;
        if w >= len {
            self.say("開口の幅が壁より広くなっています");
            return;
        }
        let t = (hit.truncate() - a.xy()).dot((b.xy() - a.xy()) / len);
        let step = self.opt.step.max(1.0);
        let at = (((t - w / 2.0) / step).round() * step).clamp(0.0, len - w);
        if openings.iter().any(|o| at < o.at + o.w && o.at < at + w && sill < o.sill + o.h && o.sill < sill + h) {
            self.say("ほかの開口と重なっています");
            return;
        }
        openings.push(Opening { at, sill, w, h });
        self.commit("開口を追加", vec![(id, Some(Item::Element(e)))]);
    }

    /// 平面で見せる床の輪郭
    pub fn floor_outlines(&self) -> Vec<Vec<DVec3>> {
        let clip = self.look(0).clip * 1000.0;
        let mut out = vec![];
        for e in self.doc.data.elements.values() {
            let Body::Slab { at, outline, holes, .. } = &e.body else { continue };
            let z = self.doc.data.z(at);
            let role = self.doc.data.types.get(&e.ty).map_or(0, |t| t.role as u32);
            if z < clip.x as f64 || z > clip.y as f64 || self.hidden >> role & 1 == 1 {
                continue;
            }
            for r in std::iter::once(outline).chain(holes) {
                out.push(r.iter().map(|p| DVec3::new(p[0], p[1], z)).collect());
            }
        }
        out
    }
}

/// 床・屋根面を隠すためのビット
pub const FLOORS: u32 = 1 << Role::Floor as u32 | 1 << Role::Roof as u32;
const _: () = assert!(CATEGORY_SHIFT == 16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_expressions() {
        assert_eq!(expression("910*4"), Some(3640.0));
        assert_eq!(expression("(1000 + 500)/2 - 50"), Some(700.0));
        assert_eq!(expression("-3*2"), Some(-6.0));
        assert_eq!(parse_input("3640, 910/2"), Some(vec![3640.0, 455.0]));
        for bad in ["", "12a", "3*", "(1", "1/0"] {
            assert_eq!(parse_input(bad), None, "{bad}");
        }
    }
}
