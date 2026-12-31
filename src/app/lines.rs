//! 平面に描く線：画面への表示と、選択のために探す処理。
//! 線には立体がなく、3Dや断面図には出ない。

use super::App;
use super::theme::{accent, gray};
use super::tools::Screen;
use super::viewport::draw_solid;
use crate::doc::*;
use egui::{Color32, Pos2, Rect, Shape, Stroke};
use glam::DVec3;

/// 線の種類
pub(super) const DASHES: [(u8, &str); 3] = [(0, "実線"), (1, "破線"), (2, "一点鎖線")];

/// 線の部材に付ける符号。レイヤーの一覧に「作図線」として載せるために使う。
pub(super) fn line_type() -> Type {
    Type { name: "作図線".into(), role: Role::Line, ..Default::default() }
}

/// 線1本を画面に描く
pub(super) fn draw_line(p: &egui::Painter, s: &Screen, e: &Element, z: f64, color: Color32, extra: f32) {
    let (Body::Line { style, width, .. }, Some(path)) = (&e.body, e.path()) else { return };
    let ends: Vec<Pos2> = path.points().iter().filter_map(|q| Some(s.at(q.extend(z))?.0)).collect();
    // 紙の上の太さに応じて、画面でも太さを変える
    let pen = Stroke::new((*width as f32 * 4.0).clamp(0.8, 4.0) + extra, color);
    match style {
        1 => p.extend(Shape::dashed_line(&ends, pen, 7.0, 4.0)),
        2 => p.extend(Shape::dashed_line_with_offset(&ends, pen, &[14.0, 2.0], &[3.0, 3.0], 0.0)),
        _ => drop(p.add(Shape::line(ends, pen))),
    }
}

impl App {
    /// 作業中の階に描いた線のうち、隠していないもの
    fn lines(&self) -> impl Iterator<Item = (Id, &Element)> {
        self.doc.data.elements.iter().map(|(i, e)| (*i, e)).filter(|(_, e)| self.shows_line(e))
    }
    fn shows_line(&self, e: &Element) -> bool {
        matches!(&e.body, Body::Line { a, .. } if a.level == self.level) && !self.hides(e.ty)
    }

    /// 平面に線を描く
    pub(super) fn overlay_strokes(&mut self, p: &egui::Painter, s: &Screen) {
        // 毎回すべての部材を調べないように、線の番号だけを記録しておく
        if self.cache.strokes.as_ref().is_none_or(|c| c.0 != self.cache.edits) {
            let ids = self.doc.data.elements.iter().filter(|e| e.1.is_line()).map(|e| *e.0).collect();
            self.cache.strokes = Some((self.cache.edits, ids));
        }
        let Some((_, ids)) = &self.cache.strokes else { return };
        for (id, e) in ids.iter().filter_map(|i| Some((i, self.doc.data.elements.get(i)?))).filter(|e| self.shows_line(e.1)) {
            let (color, extra) = if self.selected.contains(id) { (accent(), 1.2) } else if self.hovered == Some(*id) { (accent(), 0.0) } else { (gray(40), 0.0) };
            draw_line(p, s, e, self.work_z(), color, extra);
        }
    }

    /// カーソルの近くの線と、その上の点（mm）
    pub(super) fn line_at(&self, s: &Screen, c: Pos2) -> Option<(Id, DVec3)> {
        let z = self.work_z();
        let at = s.on_plane(c, z)?.truncate();
        let reach = self.reach(s, c, 6.0);
        let near = self.model.near(at, reach)?;
        near.into_iter()
            .filter_map(|i| Some((i, self.doc.data.elements.get(&i).filter(|e| self.shows_line(e))?.path()?)))
            .map(|(i, p)| (i, p.nearest(at), p))
            .filter(|(_, n, _)| n.0 <= reach)
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
            .map(|(i, n, p)| (i, p.point(n.1).extend(z)))
    }

    /// 画面の長方形に入る線。crossing なら一部が掛かるものも含む。
    pub(super) fn lines_in(&self, s: &Screen, r: Rect, crossing: bool) -> Vec<Id> {
        let z = self.work_z();
        self.lines()
            .filter(|(_, e)| {
                let ends: Vec<Pos2> = e.path().map_or(vec![], |p| p.points().iter().filter_map(|q| Some(s.at(q.extend(z))?.0)).collect());
                if crossing {
                    ends.windows(2).any(|w| r.intersects_segment(w[0], w[1]))
                } else {
                    !ends.is_empty() && ends.iter().all(|q| r.contains(*q))
                }
            })
            .map(|e| e.0)
            .collect()
    }

    /// 確定する前の部材を、線で示す
    pub(super) fn ghost(&self, p: &egui::Painter, s: &Screen, e: &Element, fine: bool) {
        if e.is_line() {
            draw_line(p, s, e, self.work_z(), accent(), 0.6);
        } else if let Some(solid) = self.model.preview(&self.doc.data, e) {
            draw_solid(p, s, &solid, fine);
        }
    }
}

/// 長方形と線分が交わるか、線分が中に入るか
// Rust の文法：trait は、型が持つ処理の約束。egui の Rect はこのプロジェクトの型ではないので、処理を直接は加えられない。
// 自分で決めた trait を Rect に実装すると、rect.intersects_segment(…) のように呼べる。
trait Cross {
    fn intersects_segment(&self, a: Pos2, b: Pos2) -> bool;
}
impl Cross for Rect {
    fn intersects_segment(&self, a: Pos2, b: Pos2) -> bool {
        // 線分を、上下と左右の範囲で順に切り詰める
        let (mut t0, mut t1) = (0f32, 1f32);
        for (o, d, lo, hi) in [(a.x, b.x - a.x, self.left(), self.right()), (a.y, b.y - a.y, self.top(), self.bottom())] {
            if d.abs() < 1e-6 {
                if o < lo || o > hi {
                    return false;
                }
                continue;
            }
            let (u, v) = ((lo - o) / d, (hi - o) / d);
            (t0, t1) = (t0.max(u.min(v)), t1.min(u.max(v)));
        }
        t0 <= t1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_segment_can_cross_a_box_without_an_end_inside() {
        let r = Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0));
        assert!(r.intersects_segment(pos2(0.0, 15.0), pos2(30.0, 15.0)));
        assert!(r.intersects_segment(pos2(12.0, 12.0), pos2(13.0, 13.0)));
        assert!(!r.intersects_segment(pos2(0.0, 25.0), pos2(30.0, 25.0)));
        assert!(!r.intersects_segment(pos2(0.0, 12.0), pos2(12.0, 0.0)));
        assert!(!r.intersects_segment(pos2(0.0, 15.0), pos2(5.0, 15.0)));
    }
}
