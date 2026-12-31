//! 面積表・建具表・仕上表・層構成表の画面と、層・仕上げの編集。

use super::App;
use super::later::{Got, Later, SOON};
use crate::derive::Model;
use crate::doc::*;
use crate::tables::{Kind, STEEL, Table};
use crate::text::number;
use std::collections::BTreeMap;
use std::time::Duration;

/// 表の条件：編集の回数と、表の種類（None は数量表）
pub type Key = (u64, Option<Kind>);
/// 画面に出す表と、CSV の内容
pub type Made = (Table, String);

/// 表を計算している間に出す文
pub(super) const COUNTING: &str = "表を計算しています…";

/// 表と CSV の内容を作る。時間がかかるので、別のスレッドで呼ぶ。
fn make(data: &Data, model: &Model, kind: Option<Kind>) -> Made {
    match kind {
        Some(k) => {
            let t = k.table(data, model);
            let csv = t.csv();
            (t, csv)
        }
        None => quantities(data, model),
    }
}

/// 符号ごとの数量。画面に出す表と、CSV の内容を返す。
fn quantities(data: &Data, model: &Model) -> (Table, String) {
    let mut rows: BTreeMap<(Material, Role, String), (usize, f64, crate::joint::Net, String)> = BTreeMap::new();
    let over = crate::carve::overlaps(data, model, None);
    for (id, e) in &data.elements {
        let (Some(t), Some(net)) = (data.types.get(&e.ty), model.net.get(id)) else { continue };
        let r = rows.entry((t.material, t.role, t.name.clone())).or_insert((0, 0.0, Default::default(), t.section.label()));
        r.0 += 1;
        r.1 += net.length;
        r.2.volume += net.volume - over.volume.get(id).copied().unwrap_or(0.0);
        r.2.area += net.area;
    }
    let mut csv = String::from("\u{feff}材料,役割,符号,断面,個数,長さm,面積m2,体積m3,重量t\n");
    let mut out = vec![];
    for ((m, r, n), (c, l, net, s)) in &rows {
        let (v, a) = (net.volume, net.area);
        let steel = *m == Material::Steel;
        let w = if steel { format!("{:.3}", v * STEEL) } else { String::new() };
        csv += &format!("{},{},{},{s},{c},{l:.3},{a:.3},{v:.4},{w}\n", m.label(), r.label(), n.replace(',', " "));
        let some = |v: f64, d: usize| if v > 0.0 { format!("{v:.d$}") } else { "-".into() };
        out.push(vec![m.label().into(), r.label().into(), n.clone(), s.clone(), number(*c as f64), some(*l, 1), some(a, 1), format!("{v:.2}"), if steel { format!("{:.1}", v * STEEL) } else { "-".into() }]);
    }
    let table = Table {
        head: vec!["材料", "役割", "符号", "断面", "個数", "長さ m", "面積 m²", "体積 m³", "鉄骨 t"],
        widths: vec![1.3, 1.1, 1.9, 2.3, 0.8, 1.0, 1.0, 1.0, 0.8],
        rows: out,
        note: if over.failed == 0 {
            "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いています。面積には含みます。"
        } else {
            "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いていますが、計算できずに残した床があります。"
        },
    };
    (table, csv)
}

impl App {

    /// 今選んでいる表。編集するまでは、前に求めたものを使う。なければ別のスレッドで求め、wait の間に終わらなければ None を返す。
    pub(super) fn table(&mut self, wait: Duration) -> Option<&Made> {
        let key = (self.cache.edits, self.kind);
        while self.cache.table.as_ref().is_none_or(|t| t.0 != key) {
            let mut wait = wait;
            // 別の表を求めている途中なら、それが終わってから始める
            let (of, l) = self.work.table.get_or_insert_with(|| {
                let (data, model) = (self.doc.data.clone(), self.model.share());
                wait = wait.max(SOON);
                (key, Later::start(&self.work.ctx, move || make(&data, &model, key.1)))
            });
            let of = *of;
            let made = match l.get(wait) {
                Got::Yet => return None,
                Got::Done(t) => t,
                Got::Lost => (Table { head: vec![], widths: vec![], rows: vec![], note: "表を作る途中で問題が起きました" }, String::new()),
            };
            self.work.table = None;
            self.cache.table = Some((of, made));
        }
        self.cache.table.as_ref().map(|t| &t.1)
    }

    /// 表を、保存する場所を尋ねてから CSV に書き出す
    pub(super) fn save_table(&mut self, kind: Option<Kind>) {
        let name = kind.map_or("数量表", Kind::title);
        let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{name}.csv")).save_file() else { return };
        self.kind = kind;
        // 計算の途中なら、終わるまで待つ
        let Some((_, csv)) = self.table(Duration::MAX) else { return };
        let csv = csv.clone();
        self.say(match std::fs::write(&p, csv) {
            Ok(()) => format!("書き出しました：{}", p.display()),
            Err(e) => format!("書き出せません：{e}"),
        });
    }
}
