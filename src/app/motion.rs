//! 部材の動き：3Dでの再生と、設定の画面。
//!
//! 動きの内容は doc.rs の Motion、位置の書き換えは derive.rs の Model::advance にある。

use super::page::Page;
use super::{App, Layout, Tool};
use crate::doc::{Id, Item, Motion, Pose};
use crate::text::number;

/// 動きの再生の状態
#[derive(Default)]
pub struct Play {
    /// 表示している時刻（秒）
    pub time: f64,
    pub running: bool,
    /// 再生中に、最後にコマを描いた時刻
    last: Option<f64>,
}

/// 描画が途切れたときに、一度に進める時間の上限（秒）
const LEAP: f64 = 0.25;
/// 動きの長さの上限（秒）
const LONGEST: f64 = 3600.0;

impl App {
    /// すべての動きが終わる時刻（秒）。動きがなければ None。
    pub fn span(&self) -> Option<f64> {
        self.doc.data.motions.values().map(Motion::end).reduce(f64::max).filter(|t| *t > 0.0)
    }

    /// 再生する。再生中なら止め、最後まで進んでいれば始めに戻す。
    pub fn play(&mut self) {
        let Some(end) = self.span() else { return self.say("動く部材がありません。部材を選び、「編集」の「部材の動き」で付けられます") };
        if !matches!(self.layout, Layout::Space) {
            self.go(Layout::Space);
        }
        self.set_tool(Tool::Select);
        self.play.running ^= true;
        self.play.last = None;
        if self.play.running && self.play.time >= end {
            self.play.time = 0.0;
        }
    }

    /// 時刻 t（秒）の位置を表示する
    pub fn seek(&mut self, t: f64) {
        (self.play.time, self.play.running) = (t.clamp(0.0, self.span().unwrap_or(0.0)), false);
    }

    /// 再生を1コマ進め、部材を今の時刻の位置に動かす。平面を表示している間と作図の間は、寸法や吸着と合うように、元の位置に戻す。
    pub(super) fn animate(&mut self, ctx: &egui::Context) {
        let end = self.span().unwrap_or(0.0);
        let drawing = matches!(self.layout, Layout::Plan | Layout::Split) || self.layout == Layout::Space && self.tool != Tool::Select;
        let p = &mut self.play;
        p.running &= self.layout == Layout::Space && !drawing;
        p.time = p.time.min(end);
        if p.running {
            let now = ctx.input(|i| i.time);
            p.time = (p.time + p.last.map_or(0.0, |t| (now - t).clamp(0.0, LEAP))).min(end);
            p.last = Some(now);
            p.running = p.time < end;
            ctx.request_repaint();
        }
        let t = if drawing { 0.0 } else { p.time };
        self.model.advance(&self.doc.data, &mut self.engine.scene, t);
    }

    /// 部材の動きの一覧と設定
    pub(super) fn motions_page(&mut self, p: &mut Page) {
        p.title = "部材の動き".into();
        p.note("選んだ部材を、時刻に合わせて平行に動かします。3Dの下の欄で再生します。図面、数量表、IFC には、元の位置を使います。");
        let mut edit: Option<(&str, Id, Option<Motion>)> = None;
        let mut pick = None;
        let chosen: Vec<Id> = self.selected.iter().copied().collect();
        if p.button("選んだ部材に動きを付ける") {
            let name = (1..).map(|n| format!("動き{n}")).find(|n| self.doc.data.motions.values().all(|m| m.name != *n)).unwrap_or_default();
            let poses = vec![Pose::default(), Pose { at: 5.0, shift: [0.0, 0.0, 3000.0] }];
            edit = Some(("動きを付ける", self.doc.new_id(), Some(Motion { name, members: chosen.clone(), poses })));
        }
        p.enabled(!chosen.is_empty());
        p.help("部材を選んでから押します。1つの部材に付けられる動きは1つです");
        let few = self.doc.data.motions.len() <= 3;
        for (id, m) in &self.doc.data.motions {
            let count = m.members.iter().filter(|i| self.doc.data.elements.contains_key(i)).count();
            p.fold_as(&id.to_string(), &format!("{}　{} 部材　{} 秒", m.name, number(count as f64), number(m.end())), few, |p| {
                if let Some(name) = p.text("名前", &m.name, "").filter(|n| !n.is_empty()) {
                    edit = Some(("動きの名前を変更", *id, Some(Motion { name, ..m.clone() })));
                }
                for (n, pose) in m.poses.iter().enumerate() {
                    p.scoped(&n.to_string(), |p| {
                        let mut new = *pose;
                        // 前後の時刻を越えないようにする
                        let low = n.checked_sub(1).map_or(0.0, |k| m.poses[k].at);
                        let high = m.poses.get(n + 1).map_or(LONGEST, |q| q.at);
                        let moved = p.number("時刻", &mut new.at, "秒", low..=high);
                        let [x, y, z] = &mut new.shift;
                        if p.numbers("ずれ", [x, y, z], ["x（mm）", "y（mm）", "高さ（mm）"], -1e6..=1e6) || moved {
                            let mut poses = m.poses.clone();
                            poses[n] = new;
                            edit = Some(("動きを変更", *id, Some(Motion { poses, ..m.clone() })));
                        }
                    });
                }
                match p.buttons(&["時刻を追加", "最後の時刻を削除"]) {
                    Some(0) => {
                        let last = m.poses.last().copied().unwrap_or_default();
                        let poses = m.poses.iter().copied().chain([Pose { at: (last.at + 5.0).min(LONGEST), ..last }]).collect();
                        edit = Some(("動きを変更", *id, Some(Motion { poses, ..m.clone() })));
                    }
                    Some(_) if m.poses.len() > 2 => {
                        edit = Some(("動きを変更", *id, Some(Motion { poses: m.poses[..m.poses.len() - 1].to_vec(), ..m.clone() })));
                    }
                    _ => {}
                }
                match p.buttons(&["部材を選択", "動きを削除"]) {
                    Some(0) => pick = Some(m.members.clone()),
                    Some(_) => edit = Some(("動きを削除", *id, None)),
                    None => {}
                }
            });
        }
        if let Some(ids) = pick {
            self.select(ids, false);
        }
        if let Some((label, id, next)) = edit {
            let mut items = vec![(id, next.clone().map(Item::Motion))];
            if let Some(new) = next.filter(|_| label == "動きを付ける") {
                // 前の動きに入っていた部材は、そちらから外す
                for (k, m) in &self.doc.data.motions {
                    let left: Vec<Id> = m.members.iter().filter(|i| !new.members.contains(i)).copied().collect();
                    if left.len() < m.members.len() {
                        items.push((*k, (!left.is_empty()).then(|| Item::Motion(Motion { members: left, ..m.clone() }))));
                    }
                }
            }
            self.commit(label, items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 設定の画面から、動きを付け、時刻と距離を変え、別の動きに移し、消せる
    #[test]
    fn motions_are_edited_from_the_page() {
        let mut a = App::new(crate::engine::Gpu::headless().unwrap(), &crate::doc::tests::temp("motion-page")).unwrap();
        a.create(crate::build::Template::Home);
        let row = |a: &mut App, label: &str, n: usize| -> String {
            fn walk(v: &serde_json::Value, label: &str, out: &mut Vec<String>) {
                if v["label"] == label  {
                    out.extend(v["id"].as_str().map(str::to_owned));
                }
                v["rows"].as_array().into_iter().flatten().for_each(|r| walk(r, label, out));
            }
            let mut out = vec![];
            walk(&a.page("motions", None, None).unwrap(), label, &mut out);
            out.get(n).unwrap_or_else(|| panic!("「{label}」がない")).clone()
        };
        let ids: Vec<Id> = a.doc.data.elements.keys().copied().take(6).collect();
        a.select(ids.clone(), false);
        let add = row(&mut a, "選んだ部材に動きを付ける", 0);
        a.page("motions", None, Some((add.clone(), json!(0)))).unwrap();
        let first = *a.doc.data.motions.keys().next().unwrap();
        assert_eq!(a.doc.data.motions[&first].members.len(), 6);
        let time = row(&mut a, "時刻", 1);
        a.page("motions", None, Some((time, json!("8")))).unwrap();
        assert_eq!((a.doc.data.motions[&first].poses[1].at, a.span()), (8.0, Some(8.0)));
        // 2つ目の動きに移した部材は、1つ目から外れる
        a.select(ids[..2].to_vec(), false);
        a.page("motions", None, Some((add, json!(0)))).unwrap();
        assert_eq!(a.doc.data.motions.values().map(|m| m.members.len()).collect::<Vec<_>>(), [4, 2]);
        let gone = row(&mut a, "部材を選択", 0);
        a.page("motions", None, Some((gone, json!(1)))).unwrap();
        assert_eq!(a.doc.data.motions.len(), 1);
    }
}
