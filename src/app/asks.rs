//! Swift の画面のうち、必要なときに開く小さなウィンドウ：新しい建物、階、通り芯、上の階へ複写、点検、読み込みの結果。

use super::App;
use super::page::{Line, Page, Pick};
use crate::build::{self, Items, Template, parse_spans};
use crate::doc::*;
use crate::text::number;

impl App {
    pub(super) fn new_page(&mut self, p: &mut Page) {
        p.title = "新しい建物".into();
        p.note("書類フォルダの LightBIM に保存し、以後の変更も自動で保存します。");
        let lines = Template::ALL.iter().map(|t| Line { text: t.1.into(), detail: t.2.into(), ..Default::default() }).collect();
        let mut pick = p.list("見本", lines).and_then(|k| if let Pick::Line(n) = k { Some(Template::ALL[n].0) } else { None });
        p.heading("躯体だけの見本");
        let names = Template::FRAMES.map(|f| f.1);
        pick = pick.or(p.buttons(&names).map(|n| Template::FRAMES[n].0));
        if let Some(t) = pick {
            self.new_file(t);
        }
    }

    /// 階高、名前、階の追加と削除
    pub(super) fn levels_page(&mut self, p: &mut Page) {
        p.title = "階".into();
        let list: Vec<(Id, Level)> = self.doc.data.sorted_levels().into_iter().map(|(i, l)| (i, l.clone())).collect();
        let mut edit: Option<(&str, Items)> = None;
        p.note("階高（その階の床から上の階の床まで）を変えると、それより上の階がまとめて動きます。床の高さを変えると、その階だけが動きます。壁、柱、梁、屋根は階に合わせて動き、天井、開口、家具は床からの高さを保ちます。");
        for (n, (id, l)) in list.iter().enumerate().rev() {
            p.heading(&format!("{}{}", l.name, if *id == self.level { "　作業中" } else { "" }));
            p.scoped(&id.to_string(), |p| {
                if let Some(name) = p.text("名前", &l.name, "").filter(|n| !n.is_empty()) {
                    edit = Some(("階の名前を変更", vec![(*id, Some(Item::Level(Level { name, ..l.clone() })))]));
                }
                if let Some((_, up)) = list.get(n + 1) {
                    let mut h = up.z - l.z;
                    let old = h;
                    if p.number("階高", &mut h, "mm", 200.0..=50_000.0) {
                        let new: Vec<(Id, f64)> = list[n + 1..].iter().map(|(i, l)| (*i, l.z + h - old)).collect();
                        edit = Some(("階高を変更", build::set_levels(&self.doc.data, &new)));
                    }
                }
                // 上下の階を越えない範囲で、この階だけを動かす
                let low = n.checked_sub(1).map_or(-1e6, |k| list[k].1.z + 200.0);
                let high = list.get(n + 1).map_or(1e6, |u| u.1.z - 200.0);
                let mut z = l.z;
                if low <= high && p.number("床の高さ", &mut z, "mm", low..=high) {
                    edit = Some(("床の高さを変更", build::set_levels(&self.doc.data, &[(*id, z)])));
                }
                let used = self.doc.data.elements.values().any(|e| e.points().iter().any(|p| p.level == *id));
                if !used && list.len() > 1 && p.button("この階を削除") {
                    edit = Some(("階を削除", vec![(*id, None)]));
                }
            });
        }
        p.heading("追加");
        if p.button("最上階の上に階を追加") {
            let top = list.last().map_or(0.0, |l| l.1.z);
            let h = if list.len() > 1 { top - list[list.len() - 2].1.z } else { 3500.0 };
            let name = format!("{}F", (list.len()..).find(|n| list.iter().all(|l| l.1.name != format!("{n}F"))).unwrap_or(1));
            edit = Some(("階を追加", vec![(self.doc.new_id(), Some(Item::Level(Level { name, z: top + h })))]));
        }
        p.note("部材が使っている階は削除できません。");
        if let Some((label, items)) = edit {
            let gone = items.iter().any(|i| i.1.is_none() && i.0 == self.level);
            self.commit(label, items);
            if gone {
                self.level = self.doc.data.sorted_levels().first().map_or(0, |l| l.0);
            }
        }
    }

    /// 通り芯の間隔を変える画面
    pub(super) fn grids_page(&mut self, p: &mut Page) {
        p.title = "通り芯".into();
        let Some((mut xs, mut ys, mut follow)) = self.windows.grids.take() else { return };
        p.note("間隔を左（下）から順に入力します。例：6000*3, 8000");
        for (l, v) in [("X方向", &mut xs), ("Y方向", &mut ys)] {
            if let Some(t) = p.text(l, v, "6000*3, 8000") {
                *v = t;
            }
        }
        p.check("部材も通り芯に合わせて動かす", &mut follow);
        let mut done = false;
        match (parse_spans(&xs), parse_spans(&ys)) {
            (Ok(x), Ok(y)) => {
                p.info("全長", &format!("X {} mm　Y {} mm", number(x.iter().sum()), number(y.iter().sum())));
                if p.main("変更する") {
                    let items = build::set_grids(&mut self.doc, &x, &y, follow);
                    self.commit("通り芯を変更", items);
                    done = true;
                }
            }
            (Err(e), _) | (_, Err(e)) => p.warn(&e.to_string()),
        }
        self.windows.grids = (!done).then_some((xs, ys, follow));
    }

    /// 選んだ部材を、上の階へまとめて複写する画面
    pub(super) fn copy_page(&mut self, p: &mut Page) {
        p.title = "上の階へ複写".into();
        let Some((mut from, mut to, mut twist)) = self.windows.copy_up else { return };
        p.note(&format!("選択した {} 個を複写します", self.selected.len()));
        from = p.whole("初めの階", from as i64, "階上", -100..=to as i64).map_or(from, |n| n as i32);
        to = p.whole("終わりの階", to as i64, "階上", from as i64..=100).map_or(to, |n| n as i32);
        p.heading("階ごとの変形（ねじれと絞り）");
        p.number("回転", &mut twist.angle, "°/階", -45.0..=45.0);
        let mut percent = twist.scale * 100.0;
        if p.number("拡大率", &mut percent, "%/階", 50.0..=150.0) {
            twist.scale = percent / 100.0;
        }
        p.numbers("中心", [&mut twist.center.x, &mut twist.center.y], ["x", "y"], -1e7..=1e7);
        if twist.angle != 0.0 || twist.scale != 1.0 {
            p.note("作業中の階を起点に変形します。選択した部材も、上端が次の階の形に合うように変わります。");
        }
        // 変形すると写しどうしの形が合わなくなるので、グループのままでは行わない
        let tied = !twist.is_none() && self.selected.iter().any(|i| crate::group::owner(&self.doc.data, *i).is_some());
        if tied {
            p.warn("グループの部材は、ねじれや絞りを付けて複写できません。先にグループを解除してください。");
        }
        let mut done = false;
        if p.main("複写する") && !tied {
            let ids: Vec<Id> = self.selected.iter().copied().collect();
            let items = build::copy_levels(&mut self.doc, &ids, from, to, self.level, twist);
            let n = items.iter().filter(|i| matches!(i.1, Some(Item::Element(_)))).count();
            self.commit("上の階へ複写", items);
            self.say(if n == 0 { "複写先の階がありません。先に階を追加してください".into() } else { format!("{n}個を複写しました") });
            done = true;
        }
        p.enabled(!tied);
        self.windows.copy_up = (!done).then_some((from, to, twist));
    }

    /// 躯体の点検の結果。行を選ぶと、その部材を選んで表示する。
    pub(super) fn checks_page(&mut self, p: &mut Page) {
        p.title = "躯体の点検".into();
        let Some(list) = self.windows.checks.take() else { return };
        p.note("支えのない柱や梁、重なりなどを探します。構造計算ではありません。");
        p.info("結果", &if list.is_empty() { "問題は見つかりませんでした".into() } else { format!("{}件（クリックで選択して表示）", number(list.len() as f64)) });
        // 多いときは、初めの500件だけを並べる
        let lines = list.iter().take(500).map(|(id, text)| Line { text: text.clone(), on: self.selected.contains(id), ..Default::default() }).collect();
        let hit = p.list("点検", lines);
        if list.len() > 500 {
            p.note("501件目からは、直した後にもう一度点検すると表示されます。");
        }
        let go = hit.and_then(|h| if let Pick::Line(n) = h { list.get(n).map(|l| l.0) } else { None });
        self.windows.checks = Some(list);
        if let Some(id) = go {
            self.show(id);
        }
    }

    pub(super) fn report_page(&mut self, p: &mut Page) {
        p.title = "IFCの読み込み結果".into();
        for l in self.windows.report.iter().flatten() {
            p.note(l);
        }
        if p.main("閉じる") {
            self.windows.report = None;
        }
    }
}
