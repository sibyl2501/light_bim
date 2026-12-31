//! Swift の画面に出す項目の組み立て。
//!
//! 画面ごとの関数が、項目を上から順に並べる。Swift で値を変えると、変わった項目の名前と値を渡して、
//! 同じ関数をもう一度呼ぶ。その項目の行だけが「変わった」と答えるので、値の表示と変更の処理を1か所に書ける。

use super::{App, Tool};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::RangeInclusive;

/// 設定の画面1枚分の項目。並べる関数（number、check など）は、項目を rows に加えるのと同時に、
/// Swift でその項目が変えられていれば（event）、渡された変数を書き換えて true や新しい値を返す。
#[derive(Default)]
pub struct Page {
    pub rows: Vec<Value>,
    /// Swift で変えた項目の名前と値
    event: Option<(String, Value)>,
    /// 変更を渡されて作ったか
    live: bool,
    /// 同じ名前の項目を区別するための番号
    seen: HashMap<String, u32>,
    /// 名前の前に付ける、まとまりの名前
    scope: String,
    pub title: String,
    /// 読み取れない値を打ったときの説明
    pub trouble: Option<String>,
}

/// 一覧の1行
#[derive(Default)]
pub struct Line {
    pub text: String,
    pub detail: String,
    pub on: bool,
    pub color: Option<[u8; 3]>,
    /// 行の先頭の印。None なら出さない。
    pub check: Option<bool>,
}

/// 一覧で起きたこと
pub enum Pick {
    Line(usize),
    Check(usize, bool),
}

/// 数値の欄に打たれた文字を読む。「910*4」や全角の数字も受け付ける。
fn read(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    let half: String = v.as_str()?.chars().map(super::choices::half_width).filter(|c| !c.is_whitespace() && *c != ',').collect();
    super::tools::expression(&half).filter(|n| n.is_finite())
}

impl Page {
    pub fn new(event: Option<(String, Value)>) -> Self {
        Page { live: event.is_some(), event, ..Default::default() }
    }

    /// 項目の名前を決め、その項目が変えられていれば値を返す
    fn row(&mut self, kind: &str, label: &str, mut j: Value) -> Option<Value> {
        let base = format!("{}{kind}:{label}", self.scope);
        let n = self.seen.entry(base.clone()).or_insert(0);
        *n += 1;
        let id = if *n == 1 { base } else { format!("{base}#{n}") };
        j["kind"] = json!(kind);
        j["id"] = json!(id);
        j["label"] = json!(label);
        self.rows.push(j);
        self.event.take_if(|e| e.0 == id).map(|e| e.1)
    }

    /// 直前の項目に説明を付ける。指を重ねると表示される。
    pub fn help(&mut self, text: &str) -> &mut Self {
        if let Some(r) = self.rows.last_mut() {
            r["help"] = json!(text);
        }
        self
    }

    /// 直前の項目を選べるかどうか
    pub fn enabled(&mut self, on: bool) {
        if let Some(r) = self.rows.last_mut() {
            r["off"] = json!(!on);
        }
    }

    pub fn heading(&mut self, text: &str) {
        self.row("heading", text, json!({}));
    }
    pub fn note(&mut self, text: &str) {
        self.row("note", text, json!({}));
    }
    pub fn warn(&mut self, text: &str) {
        self.row("warn", text, json!({}));
    }
    pub fn info(&mut self, label: &str, text: &str) {
        self.row("info", label, json!({ "value": text }));
    }
    pub fn progress(&mut self, label: &str, k: f32) {
        self.row("progress", label, json!({ "value": k }));
    }

    /// 入力された値を数値として読み、範囲に収める。読めなければ理由を trouble に入れる。今の値と同じなら None。
    fn numeric(&mut self, v: &Value, now: f64, range: &RangeInclusive<f64>) -> Option<f64> {
        match read(v) {
            Some(n) => Some(n.clamp(*range.start(), *range.end())).filter(|n| *n != now),
            None => {
                self.trouble = Some(format!("「{}」は数値として読めません", v.as_str().unwrap_or("")));
                None
            }
        }
    }

    /// 数値の欄。変えられたら v を書き換え、true を返す。
    pub fn number(&mut self, label: &str, v: &mut f64, unit: &str, range: RangeInclusive<f64>) -> bool {
        let e = self.row("number", label, json!({ "value": *v, "unit": unit }));
        let new = e.and_then(|e| self.numeric(&e, *v, &range));
        if let Some(n) = new {
            *v = n;
        }
        new.is_some()
    }

    /// 整数の欄
    pub fn whole(&mut self, label: &str, now: i64, unit: &str, range: RangeInclusive<i64>) -> Option<i64> {
        let mut v = now as f64;
        self.number(label, &mut v, unit, *range.start() as f64..=*range.end() as f64).then_some(v.round() as i64)
    }

    /// 1行に並べた数値。hints は、それぞれの意味。
    pub fn numbers<const N: usize>(&mut self, label: &str, v: [&mut f64; N], hints: [&str; N], range: RangeInclusive<f64>) -> bool {
        let now: Vec<f64> = v.iter().map(|v| **v).collect();
        let Some(e) = self.row("numbers", label, json!({ "value": now, "hints": hints.to_vec() })) else { return false };
        let k = e[0].as_u64().unwrap_or(0) as usize;
        let Some(to) = v.into_iter().nth(k) else { return false };
        let new = self.numeric(&e[1], *to, &range);
        if let Some(n) = new {
            *to = n;
        }
        new.is_some()
    }

    /// つまみ。shown は値の表記。live なら動かしている間も値を伝え、そうでなければ離したときだけ伝える。
    pub fn slide<N: egui::emath::Numeric>(&mut self, label: &str, v: &mut N, range: RangeInclusive<N>, step: f64, shown: &str, live: bool) -> bool {
        let (min, max) = (range.start().to_f64(), range.end().to_f64());
        let e = self.row("slide", label, json!({ "value": v.to_f64(), "min": min, "max": max, "step": step, "shown": shown, "live": live }));
        let Some(n) = e.and_then(|e| e.as_f64()) else { return false };
        let n = N::from_f64(((n / step).round() * step).clamp(min, max));
        let changed = n != *v;
        *v = n;
        changed
    }

    /// オンとオフの切り替え。変えられたら true。
    pub fn check(&mut self, label: &str, on: &mut bool) -> bool {
        let e = self.row("check", label, json!({ "value": *on })).and_then(|e| e.as_bool()).filter(|e| e != on);
        if let Some(e) = e {
            *on = e;
        }
        e.is_some()
    }

    /// 選択肢の欄（choose と switch の共通の処理）。Swift とは選択肢の番号でやり取りし、今の値が一覧になければ -1 を渡す。
    fn pick<T: PartialEq + Clone, S: AsRef<str>>(&mut self, kind: &str, label: &str, v: &mut T, list: &[(T, S)]) -> bool {
        let at = list.iter().position(|l| l.0 == *v);
        let names: Vec<&str> = list.iter().map(|l| l.1.as_ref()).collect();
        let e = self.row(kind, label, json!({ "value": at.map_or(-1, |a| a as i64), "options": names }));
        let new = e.and_then(|e| e.as_u64()).and_then(|i| list.get(i as usize)).filter(|l| l.0 != *v);
        if let Some(l) = new {
            *v = l.0.clone();
        }
        new.is_some()
    }
    /// 一覧から選ぶ欄
    pub fn choose<T: PartialEq + Clone, S: AsRef<str>>(&mut self, label: &str, v: &mut T, list: &[(T, S)]) -> bool {
        self.pick("choice", label, v, list)
    }
    /// 横に並べて選ぶ欄
    pub fn switch<T: PartialEq + Clone, S: AsRef<str>>(&mut self, label: &str, v: &mut T, list: &[(T, S)]) -> bool {
        self.pick("switch", label, v, list)
    }
    /// 文字の欄。変えたときだけ、前後の空白を除いた文字を返す。
    pub fn text(&mut self, label: &str, now: &str, hint: &str) -> Option<String> {
        let e = self.row("text", label, json!({ "value": now, "hint": hint }))?;
        Some(e.as_str()?.trim().to_owned()).filter(|t| t != now)
    }

    /// 色の欄。変えたときだけ、新しい色を返す。
    pub fn color(&mut self, label: &str, now: [u8; 3]) -> Option<[u8; 3]> {
        let e = self.row("color", label, json!({ "value": now }))?;
        let c = [0, 1, 2].map(|k| e[k].as_u64().unwrap_or(0) as u8);
        (c != now).then_some(c)
    }

    /// 押すボタンを横に並べる。押されたものの番号を返す。
    pub fn buttons(&mut self, names: &[&str]) -> Option<usize> {
        self.row("buttons", names.first().unwrap_or(&""), json!({ "options": names })).and_then(|e| e.as_u64()).map(|i| i as usize)
    }
    pub fn button(&mut self, name: &str) -> bool {
        self.buttons(&[name]).is_some()
    }
    /// 画面の主な操作のボタン
    pub fn main(&mut self, name: &str) -> bool {
        self.row("main", name, json!({})).is_some()
    }

    /// 行の一覧。行か、行の先頭の印を押したら、それを返す。
    pub fn list(&mut self, name: &str, lines: Vec<Line>) -> Option<Pick> {
        let rows: Vec<Value> = lines.iter().map(|l| json!({ "text": l.text, "detail": l.detail, "on": l.on, "color": l.color, "check": l.check })).collect();
        let e = self.row("list", name, json!({ "lines": rows }))?;
        let i = e[0].as_u64()? as usize;
        (i < lines.len()).then(|| match e[1].as_bool() {
            Some(on) => Pick::Check(i, on),
            None => Pick::Line(i),
        })
    }

    /// 折りたためるまとまり
    pub fn fold<R>(&mut self, label: &str, open: bool, f: impl FnOnce(&mut Page) -> R) -> R {
        self.fold_as(label, label, open, f)
    }

    /// 見出しに値を含むまとまり。値を変えても閉じないように、変わらない名前 key で区別する。
    pub fn fold_as<R>(&mut self, key: &str, label: &str, open: bool, f: impl FnOnce(&mut Page) -> R) -> R {
        self.row("fold", key, json!({ "value": open }));
        if let Some(r) = self.rows.last_mut() {
            r["label"] = json!(label);
        }
        let at = self.rows.len();
        let r = self.scoped(key, f);
        let inner = self.rows.split_off(at);
        if let Some(l) = self.rows.last_mut() {
            l["rows"] = json!(inner);
        }
        r
    }

    /// 中の項目の名前に、まとまりの名前を付ける。繰り返しの中で、ほかの回の項目と区別する。
    pub fn scoped<R>(&mut self, name: &str, f: impl FnOnce(&mut Page) -> R) -> R {
        let old = self.scope.clone();
        self.scope += &format!("{name}/");
        let r = f(self);
        self.scope = old;
        r
    }

    /// まだ使われていない変更
    pub fn event(&self) -> Option<(String, Value)> {
        self.event.clone()
    }
    /// 変更の処理のために呼ばれていて、その変更がすでに使われたか
    pub fn used(&self) -> bool {
        self.live && self.event.is_none()
    }
    /// 同じ名前の付け方をする、別の画面。同じ種類の部材に、同じ変更を当てはめるときに使う。
    pub fn like(&self, event: Option<(String, Value)>) -> Page {
        Page { scope: self.scope.clone(), ..Page::new(event) }
    }
    /// 値の違う項目に印を付ける。rows は、ほかの部材で並べた項目。
    pub fn mix(&mut self, start: usize, rows: &[Value]) {
        for (a, b) in self.rows[start..].iter_mut().zip(rows) {
            if a["value"] != b["value"] {
                a["mixed"] = json!(true);
            }
        }
    }

    pub fn json(self) -> Value {
        json!({ "title": self.title, "rows": self.rows })
    }
}

impl App {
    /// 画面の項目を返す。event があれば、先にその変更を済ませる。
    pub(crate) fn page(&mut self, name: &str, tool: Option<Tool>, event: Option<(String, Value)>) -> Result<Value> {
        if event.is_some() {
            let mut p = Page::new(event);
            self.fill(name, tool, &mut p)?;
            if let Some(t) = p.trouble {
                self.say(t);
            }
        }
        let mut p = Page::new(None);
        self.fill(name, tool, &mut p)?;
        Ok(p.json())
    }

    /// 名前 name の画面の項目を、p に並べる。event を持つ p なら、変わった項目の処理もここで行われる。
    fn fill(&mut self, name: &str, tool: Option<Tool>, p: &mut Page) -> Result<()> {
        match name {
            "tool" => self.tool_page(p, tool.unwrap_or(self.tool)),
            "sheets" => self.sheets_page(p),
            "render" => self.render_page(p),
            "viewer" => self.viewer_page(p),
            "levels" => self.levels_page(p),
            "new" => self.new_page(p),
            "grids" => self.grids_page(p),
            "copyup" => self.copy_page(p),
            "checks" => self.checks_page(p),
            "report" => self.report_page(p),
            "model" => self.model_page(p),
            "underlay" => self.pdf_page(p),
            "motions" => self.motions_page(p),
            _ => anyhow::bail!("画面 {name} がない"),
        }
        Ok(())
    }

    /// 開いている補助の画面の名前
    pub(super) fn asking(&self) -> Vec<&'static str> {
        let w = &self.windows;
        let list = [
            ("new", w.new), ("grids", w.grids.is_some()), ("copyup", w.copy_up.is_some()), ("checks", w.checks.is_some()), ("report", w.report.is_some()),
            ("model", w.model.is_some()), ("underlay", self.under.ask.is_some()), ("levels", w.levels), ("motions", w.motions),
        ];
        list.into_iter().filter(|l| l.1).map(|l| l.0).collect()
    }

    /// 補助の画面を閉じる
    pub(super) fn dismiss(&mut self, name: &str) {
        let w = &mut self.windows;
        match name {
            "new" => w.new = false,
            "grids" => w.grids = None,
            "copyup" => w.copy_up = None,
            "checks" => w.checks = None,
            "report" => w.report = None,
            "model" => w.model = None,
            "underlay" => self.under.ask = None,
            "levels" => w.levels = false,
            "motions" => w.motions = false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 変えた項目だけが値を受け取り、同じ名前の項目は番号で区別される
    #[test]
    fn only_the_named_row_changes() {
        let build = |p: &mut Page| {
            let (mut a, mut b, mut on) = (1.0, 2.0, false);
            p.number("幅", &mut a, "mm", 0.0..=100.0);
            p.number("幅", &mut b, "mm", 0.0..=100.0);
            p.fold("詳しい設定", false, |p| p.check("幅", &mut on));
            (a, b, on)
        };
        let ids = |p: &Page| p.rows.iter().map(|r| r["id"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>();
        let mut p = Page::new(None);
        assert_eq!(build(&mut p), (1.0, 2.0, false));
        let second = ids(&p)[1].clone();
        let inner = p.rows[2]["rows"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(build(&mut Page::new(Some((second, json!("９１０*0.1"))))), (1.0, 91.0, false));
        assert_eq!(build(&mut Page::new(Some((inner, json!(true))))), (1.0, 2.0, true));
        // 範囲を超えた値は範囲に収め、読めない値では変えない
        let first = ids(&p)[0].clone();
        assert_eq!(build(&mut Page::new(Some((first.clone(), json!("500"))))), (100.0, 2.0, false));
        let mut bad = Page::new(Some((first, json!("幅"))));
        assert_eq!(build(&mut bad), (1.0, 2.0, false));
        assert!(bad.trouble.is_some());
    }
}
