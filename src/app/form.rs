//! 部材の設定の項目。名前、値、種類、範囲をここで決め、Swift の画面は受け取った順に並べるだけにする。

use super::{App, Tool};
use crate::build::Items;
use crate::doc::*;
use serde::Serialize;
use serde_json::{Value, json};

/// 設定の1項目
#[derive(Serialize)]
pub struct Field {
    /// 値を変えるときに使う名前
    key: String,
    label: &'static str,
    /// number、choice、switch、text、note のどれか
    kind: &'static str,
    value: Value,
    unit: &'static str,
    range: [f64; 2],
    /// choice の選択肢。番号、名前、色（#rrggbb、なければ空）
    options: Vec<(i64, String, String)>,
    /// 「詳しい設定」にまとめる
    more: bool,
    /// 選んだ部材で値が違う
    mixed: bool,
}

impl Field {
    fn new(key: impl Into<String>, label: &'static str, kind: &'static str, value: Value) -> Self {
        Field { key: key.into(), label, kind, value, unit: "", range: [0.0; 2], options: vec![], more: false, mixed: false }
    }
    fn number(key: impl Into<String>, label: &'static str, v: f64, unit: &'static str, range: [f64; 2]) -> Self {
        Field { unit, range, ..Self::new(key, label, "number", json!(v)) }
    }
    fn switch(key: &str, label: &'static str, on: bool) -> Self {
        Self::new(key, label, "switch", json!(on))
    }
    fn choice(key: &str, label: &'static str, v: i64, options: Vec<(i64, String, String)>) -> Self {
        Field { options, ..Self::new(key, label, "choice", json!(v)) }
    }
    fn note(label: &'static str, text: impl Into<String>) -> Self {
        Self::new("", label, "note", json!(text.into()))
    }
    fn more(mut self) -> Self {
        self.more = true;
        self
    }
}

/// 設定の画面1つ分
#[derive(Serialize)]
pub struct Form {
    title: String,
    /// 選んだ部材の設定か。そうでなければ、これから描く部材の設定。
    selection: bool,
    /// この部材だけの項目
    own: Vec<Field>,
    /// 符号を選ぶ項目
    types: Option<Field>,
    /// 符号の項目。変えると、同じ符号の部材すべてに反映される。
    shared: Vec<Field>,
    /// 符号の名前と、使っている部材の数
    name: String,
    used: usize,
}

const FAR: [f64; 2] = [-100_000.0, 100_000.0];

fn plain(list: &[&str]) -> Vec<(i64, String, String)> {
    list.iter().enumerate().map(|(i, n)| (i as i64, n.to_string(), String::new())).collect()
}

/// 断面の寸法の名前と値
fn sizes(s: &mut Section) -> Vec<(&'static str, &mut f64)> {
    match s {
        Section::Rect { b, h } => vec![("幅", b), ("せい", h)],
        Section::H { h, b, tw, tf } | Section::Channel { h, b, tw, tf } | Section::Tee { h, b, tw, tf } => vec![("せい", h), ("幅", b), ("ウェブ厚", tw), ("フランジ厚", tf)],
        Section::Tube { b, h, t } => vec![("幅", b), ("せい", h), ("板厚", t)],
        Section::Round { d, t } => vec![("直径", d), ("肉厚（0は中実）", t)],
        Section::Plate { t } => vec![("厚さ", t)],
        Section::Block { w, d, h } => vec![("幅", w), ("奥行き", d), ("高さ", h)],
        Section::Angle { h, b, t } => vec![("縦の辺", h), ("横の辺", b), ("板厚", t)],
        Section::Lip { h, b, c, t } => vec![("せい", h), ("幅", b), ("リップ", c), ("板厚", t)],
        Section::Gutter { d, t } => vec![("直径", d), ("板厚", t)],
    }
}

/// 部材の項目。levels は階の番号と名前。
fn body_fields(body: &Body, levels: &[(i64, String, String)]) -> Vec<Field> {
    // 階と、階からの高さ
    let height = |k: &str, a: &'static str, b: &'static str, p: &Point| {
        vec![Field::choice(&format!("{k}.level"), a, p.level as i64, levels.to_vec()), Field::number(format!("{k}.dz"), b, p.dz, "mm", FAR)]
    };
    let mut out = vec![];
    match body {
        Body::Wall { a, top, offset, bulge, attach, lean, openings, .. } => {
            out.extend(height("a", "下端の階", "下端のずれ", a));
            out.extend(height("top", "上端の階", "上端のずれ", top));
            out.push(Field::number("offset", "芯ずれ", *offset, "mm", [-5000.0, 5000.0]));
            out.push(Field::switch("attach", "上端を屋根に合わせる", *attach).more());
            out.push(Field::number("bulge", "円弧の矢高", *bulge, "mm", FAR).more());
            // 円弧の壁と、屋根に合わせる壁では傾きを使わない
            if *bulge == 0.0 && !attach {
                out.push(Field::number("lean", "傾き", *lean, "°", [-LEAN, LEAN]).more());
            }
            if !openings.is_empty() {
                out.push(Field::note("開口", format!("{}か所", openings.len())).more());
            }
        }
        Body::Member { a, b, roll, align, bulge, arch } => {
            let post = a.xy().distance(b.xy()) < 1.0;
            let n = if post { ["下端の階", "下端のずれ", "上端の階", "上端のずれ"] } else { ["始点の階", "始点のずれ", "終点の階", "終点のずれ"] };
            out.extend(height("a", n[0], n[1], a));
            out.extend(height("b", n[2], n[3], b));
            out.push(Field::number("roll", "軸の回転", *roll, "°", [-360.0, 360.0]));
            if !post {
                out.push(Field::choice("align", "基準の位置", *align as i64, plain(&["上端", "中心", "下端"])).more());
                out.push(Field::number("bulge", "円弧の矢高", *bulge, "mm", FAR).more());
                out.push(Field::number("arch", "上への反り", *arch, "mm", FAR).more());
            }
        }
        Body::Slab { at, slope, .. } => {
            out.extend(height("a", "階", "上面のずれ", at));
            out.push(Field::number("slope.x", "勾配 x", slope[0], "", [-10.0, 10.0]).more());
            out.push(Field::number("slope.y", "勾配 y", slope[1], "", [-10.0, 10.0]).more());
        }
        Body::Curtain { a, top, offset, u, v, .. } => {
            out.extend(height("a", "下端の階", "下端のずれ", a));
            out.extend(height("top", "上端の階", "上端のずれ", top));
            out.push(Field::number("u", "方立の間隔", *u, "mm", [100.0, 20_000.0]));
            out.push(Field::number("v", "無目の間隔", *v, "mm", [100.0, 20_000.0]));
            out.push(Field::number("offset", "芯ずれ", *offset, "mm", [-5000.0, 5000.0]).more());
        }
        Body::Railing { a, style, .. } => {
            out.extend(height("a", "階", "下端のずれ", a));
            out.push(Field::choice("style", "種類", *style as i64, plain(&["縦格子", "ガラス", "横桟"])));
        }
        Body::Stair { a, b, width } => {
            out.push(Field::number("width", "幅", *width, "mm", [300.0, 10_000.0]));
            out.extend(height("a", "上り始めの階", "上り始めのずれ", a));
            out.extend(height("b", "上り終わりの階", "上り終わりのずれ", b));
        }
        Body::Object { at, angle, flip } | Body::Mesh { at, angle, flip, .. } => {
            out.extend(height("a", "階", "床からの高さ", at));
            out.push(Field::number("angle", "向き", *angle, "°", [-360.0, 360.0]));
            out.push(Field::switch("flip", "左右を反転", *flip));
        }
        Body::Spiral { at, top, radius, turn, .. } => {
            out.push(Field::number("radius", "半径", *radius, "mm", [300.0, 20_000.0]));
            out.push(Field::number("turn", "回る角度", *turn, "°", [-1080.0, 1080.0]));
            out.extend(height("a", "下端の階", "下端のずれ", at));
            out.extend(height("top", "上端の階", "上端のずれ", top));
        }
        Body::Shell { width, arch, .. } => {
            out.push(Field::number("width", "幅", *width, "mm", [100.0, 100_000.0]));
            out.push(Field::number("arch", "矢高", *arch, "mm", FAR));
        }
    }
    out
}

/// 部材の項目を1つ変える。その部材にない項目なら false。
fn set_body(body: &mut Body, key: &str, v: &Value) -> bool {
    let (n, on) = (v.as_f64(), v.as_bool());
    // 高さの項目は、部材の種類が違っても同じ名前で扱う
    if let Some((k, part)) = key.split_once('.').filter(|k| k.0 != "slope") {
        let p = match (k, body) {
            ("a", Body::Wall { a, .. } | Body::Member { a, .. } | Body::Curtain { a, .. } | Body::Railing { a, .. } | Body::Stair { a, .. }) => a,
            ("a", Body::Slab { at, .. } | Body::Object { at, .. } | Body::Mesh { at, .. } | Body::Spiral { at, .. }) => at,
            ("b", Body::Member { b, .. } | Body::Stair { b, .. }) => b,
            ("top", Body::Wall { top, .. } | Body::Curtain { top, .. } | Body::Spiral { top, .. }) => top,
            _ => return false,
        };
        match (part, n) {
            ("level", Some(n)) => p.level = n as Id,
            ("dz", Some(n)) => p.dz = n,
            _ => return false,
        }
        return true;
    }
    if let Some(on) = on {
        match (key, body) {
            ("attach", Body::Wall { attach, .. }) => *attach = on,
            ("flip", Body::Object { flip, .. } | Body::Mesh { flip, .. }) => *flip = on,
            _ => return false,
        }
        return true;
    }
    let Some(n) = n else { return false };
    if let (Body::Member { align, .. }, "align") = (&mut *body, key) {
        *align = [Align::Top, Align::Center, Align::Bottom][(n as usize).min(2)];
        return true;
    }
    if let (Body::Railing { style, .. }, "style") = (&mut *body, key) {
        *style = n as u8;
        return true;
    }
    let to = match (key, body) {
        ("offset", Body::Wall { offset, .. } | Body::Curtain { offset, .. }) => offset,
        ("bulge", Body::Wall { bulge, .. } | Body::Member { bulge, .. }) => bulge,
        ("lean", Body::Wall { lean, .. }) => lean,
        ("roll", Body::Member { roll, .. }) => roll,
        ("arch", Body::Member { arch, .. } | Body::Shell { arch, .. }) => arch,
        ("slope.x", Body::Slab { slope, .. }) => &mut slope[0],
        ("slope.y", Body::Slab { slope, .. }) => &mut slope[1],
        ("u", Body::Curtain { u, .. }) => u,
        ("v", Body::Curtain { v, .. }) => v,
        ("width", Body::Stair { width, .. } | Body::Shell { width, .. }) => width,
        ("angle", Body::Object { angle, .. } | Body::Mesh { angle, .. }) => angle,
        ("radius", Body::Spiral { radius, .. }) => radius,
        ("turn", Body::Spiral { turn, .. }) => turn,
        _ => return false,
    };
    *to = n;
    true
}

impl App {
    /// 選択のうち、この道具で作る部材
    fn chosen(&self, tool: Tool) -> Vec<Id> {
        let d = &self.doc.data;
        let mut v: Vec<Id> = self.selected.iter().copied().filter(|i| d.elements.get(i).and_then(|e| d.types.get(&e.ty)).is_some_and(|t| tool.fits(t))).collect();
        v.sort_unstable();
        v
    }

    /// 選んだ部材に合う道具。部材を直接指して設定を開くときに使う。
    pub(super) fn tool_of_selection(&self) -> Option<Tool> {
        let d = &self.doc.data;
        let e = d.elements.get(self.selected.iter().min()?)?;
        let t = d.types.get(&e.ty)?;
        [Tool::Column, Tool::Wall, Tool::Slab, Tool::Beam, Tool::Slant, Tool::Stair, Tool::Curtain, Tool::Railing, Tool::Object, Tool::Footing].into_iter().find(|x| x.fits(t))
    }

    fn type_choice(&self, tool: Tool, now: Id) -> Field {
        let list = self.doc.data.types.iter().filter(|(_, t)| tool.fits(t)).map(|(i, t)| (*i as i64, format!("{}　{}", t.name, t.section.label()), String::new())).collect();
        Field::choice("type", "符号", now as i64, list)
    }

    /// 道具を選ぶと選択が外れるので、直後のダブルクリックなら戻す
    pub(super) fn restore_selection(&mut self, tool: Tool) {
        let Some((old, at)) = self.dropped.take() else { return };
        let now = std::mem::replace(&mut self.selected, old);
        if at.elapsed().as_secs_f32() < 1.5 && !self.chosen(tool).is_empty() {
            self.tool = Tool::Select;
        } else {
            self.selected = now;
        }
    }

    /// 道具の設定。その道具で作る部材を選んでいれば、選んだ部材の設定になる。
    pub(super) fn form(&mut self, tool: Tool) -> Form {
        let ids = self.chosen(tool);
        let name = tool.info().1;
        let d = &self.doc.data;
        let first = ids.first().and_then(|i| d.elements.get(i)).cloned();
        let selection = first.is_some();
        let (own, ty) = match &first {
            Some(e) => {
                let levels: Vec<_> = d.sorted_levels().iter().map(|(i, l)| (*i as i64, l.name.clone(), String::new())).collect();
                let mut own = body_fields(&e.body, &levels);
                // 値の違う部材があれば印を付ける。多く選んだときは、初めの2千個だけを比べる。
                for i in ids.iter().skip(1).take(2000) {
                    let Some(o) = d.elements.get(i) else { continue };
                    for (f, g) in own.iter_mut().zip(body_fields(&o.body, &[])) {
                        f.mixed |= f.key != g.key || f.value != g.value;
                    }
                }
                (own, Some(e.ty))
            }
            None => (self.option_fields(tool), self.current_type(tool)),
        };
        let used = ty.map_or(0, |t| self.used(t));
        let d = &self.doc.data;
        let mut types = ty.map(|t| self.type_choice(tool, t));
        if let Some(f) = &mut types {
            f.mixed = ids.iter().any(|i| d.elements.get(i).map(|e| e.ty) != ty) && selection;
        }
        let t = ty.and_then(|t| d.types.get(&t)).filter(|_| types.as_ref().is_some_and(|f| !f.mixed));
        let mut shared = vec![];
        if let Some(t) = t {
            shared.push(Field::new("name", "名前", "text", json!(t.name)));
            if t.layers.is_empty() && t.model.is_none() {
                shared.extend(sizes(&mut t.section.clone()).into_iter().enumerate().map(|(i, (l, v))| Field::number(format!("size.{i}"), l, *v, "mm", [0.0, 20_000.0])));
            } else if !t.layers.is_empty() {
                shared.push(Field::note("厚さ", format!("{} mm（層の合計）", t.section.size().1)));
            }
            shared.push(Field::note("材料", format!("{}・{}", t.role.label(), t.material.label())));
        }
        Form {
            title: if selection { format!("選んだ{name}　{}個", crate::text::number(ids.len() as f64)) } else { format!("これから描く{name}") },
            selection, own, types, shared,
            name: t.map_or(String::new(), |t| t.name.clone()),
            used,
        }
    }

    /// これから描く部材の設定
    fn option_fields(&self, tool: Tool) -> Vec<Field> {
        let o = &self.opt;
        let mm = |k: &str, l, v, r| Field::number(k, l, v, "mm", r);
        match tool {
            Tool::Wall => vec![mm("offset", "芯ずれ", o.offset, [-2000.0, 2000.0]), Field::switch("arc", "円弧にする", o.arc), Field::switch("attach", "上端を屋根に合わせる", o.attach)],
            Tool::Curtain => vec![mm("curtain.0", "方立の間隔", o.curtain.0, [100.0, 20_000.0]), mm("curtain.1", "無目の間隔", o.curtain.1, [100.0, 20_000.0]), mm("offset", "芯ずれ", o.offset, [-2000.0, 2000.0]), Field::switch("arc", "円弧にする", o.arc)],
            Tool::Beam => vec![Field::switch("upper", "上の階の高さに架ける", o.upper), mm("rise", "上への反り", o.rise, [0.0, 20_000.0]), Field::switch("arc", "円弧にする", o.arc)],
            Tool::Slab => vec![mm("slab_dz", "階からのずれ", o.slab_dz, [-20_000.0, 20_000.0])],
            Tool::Footing => vec![mm("depth", "せい", o.depth, [100.0, 60_000.0])],
            Tool::Stair => vec![mm("stair", "幅", o.stair, [300.0, 10_000.0]), Field::switch("stair_rail", "手すりを付ける", o.stair_rail), Field::switch("stair_void", "上の階の床に穴をあける", o.stair_void)],
            Tool::Railing => vec![Field::choice("rail_style", "種類", o.rail_style as i64, plain(&["縦格子", "ガラス", "横桟"]))],
            Tool::Opening => vec![
                Field::choice("fill", "建具", Fill::ALL.iter().position(|f| f.0 == o.fill).unwrap_or(0) as i64, Fill::ALL.iter().enumerate().map(|(i, f)| (i as i64, f.1.to_string(), String::new())).collect()),
                mm("opening.0", "幅", o.opening.0, [50.0, 50_000.0]), mm("opening.1", "高さ", o.opening.1, [50.0, 20_000.0]), mm("opening.2", "下端の高さ", o.opening.2, [0.0, 20_000.0]),
            ],
            Tool::Object => vec![Field::number("angle", "向き", o.angle, "°", [-360.0, 360.0]), mm("lift", "床からの高さ", o.lift, [-20_000.0, 20_000.0]), Field::switch("hug", "壁に沿わせる", o.hug)],
            _ => vec![],
        }
    }

    fn set_option(&mut self, key: &str, v: &Value) {
        let o = &mut self.opt;
        if let Some(on) = v.as_bool() {
            match key {
                "arc" => o.arc = on,
                "attach" => o.attach = on,
                "upper" => o.upper = on,
                "stair_rail" => o.stair_rail = on,
                "stair_void" => o.stair_void = on,
                "hug" => o.hug = on,
                _ => {}
            }
        } else if let Some(n) = v.as_f64() {
            match key {
                "offset" => o.offset = n,
                "curtain.0" => o.curtain.0 = n,
                "curtain.1" => o.curtain.1 = n,
                "rise" => o.rise = n,
                "slab_dz" => o.slab_dz = n,
                "depth" => o.depth = n,
                "stair" => o.stair = n,
                "rail_style" => o.rail_style = n as u8,
                "opening.0" => o.opening.0 = n,
                "opening.1" => o.opening.1 = n,
                "opening.2" => o.opening.2 = n,
                "fill" => o.fill = Fill::ALL[(n as usize).min(Fill::ALL.len() - 1)].0,
                "angle" => o.angle = n,
                "lift" => o.lift = n,
                _ => {}
            }
        }
    }

    /// 「この部材だけ」の項目を変える。選んでいなければ、これから描く部材の設定を変える。
    pub(super) fn set_own(&mut self, tool: Tool, key: &str, v: &Value) {
        let ids = self.chosen(tool);
        if ids.is_empty() {
            return self.set_option(key, v);
        }
        let mut items: Items = vec![];
        for i in ids {
            let Some(mut e) = self.doc.data.elements.get(&i).cloned() else { continue };
            let old = e.body.clone();
            if set_body(&mut e.body, key, v) && e.body != old {
                items.push((i, Some(Item::Element(e))));
            }
        }
        if !items.is_empty() {
            self.commit("部材を変更", items);
        }
    }

    /// 符号を選び直す
    pub(super) fn pick_type(&mut self, tool: Tool, id: Id) {
        if !self.doc.data.types.get(&id).is_some_and(|t| tool.fits(t)) {
            return;
        }
        let ids = self.chosen(tool);
        if ids.is_empty() {
            return self.set_type(tool, id);
        }
        self.retype(ids, id);
    }

    /// 符号の項目を変える。同じ符号の部材すべてに反映される。
    pub(super) fn set_shared(&mut self, tool: Tool, key: &str, v: &Value) {
        let first = self.chosen(tool).first().and_then(|i| self.doc.data.elements.get(i)).map(|e| e.ty);
        let Some(id) = first.or_else(|| self.current_type(tool)) else { return };
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let mut next = t.clone();
        match (key, v.as_f64()) {
            ("name", _) => next.name = v.as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&t.name).to_owned(),
            (k, Some(n)) => {
                let i = k.strip_prefix("size.").and_then(|i| i.parse::<usize>().ok());
                if let Some((_, x)) = i.and_then(|i| sizes(&mut next.section).into_iter().nth(i)) {
                    *x = n;
                }
            }
            _ => return,
        }
        if next == t {
            return;
        }
        if next.section.valid() {
            self.commit("符号を変更", vec![(id, Some(Item::Type(next)))]);
        } else {
            self.say("その寸法では断面が成り立ちません");
        }
    }

    /// 符号を複製する。部材を選んでいれば、その部材だけを新しい符号に付け替える。
    pub(super) fn split_type(&mut self, tool: Tool) {
        let ids = self.chosen(tool);
        let first = ids.first().and_then(|i| self.doc.data.elements.get(i)).map(|e| e.ty);
        let Some(id) = first.or_else(|| self.current_type(tool)) else { return };
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let name = (2..).map(|n| format!("{}-{n}", t.name)).find(|n| self.doc.data.types.values().all(|t| t.name != *n)).unwrap_or_default();
        let new = self.doc.new_id();
        let mut items: Items = vec![(new, Some(Item::Type(Type { name, ..t })))];
        items.extend(ids.iter().filter_map(|i| {
            let e = self.doc.data.elements.get(i).filter(|e| e.ty == id)?;
            Some((*i, Some(Item::Element(Element { ty: new, body: e.body.clone() }))))
        }));
        self.commit("符号を複製", items);
        if ids.is_empty() {
            self.set_type(tool, new);
        }
    }

    /// 「材料と仕上げ」の項目：選んだ部材の符号ごとの、外側と内側の仕上げ
    pub(super) fn finishes(&self) -> Value {
        let d = &self.doc.data;
        let mut ids: Vec<Id> = if self.selected.is_empty() {
            d.elements.values().map(|e| e.ty).collect::<std::collections::HashSet<_>>().into_iter().collect()
        } else {
            self.selected.iter().filter_map(|i| Some(d.elements.get(i)?.ty)).collect::<std::collections::HashSet<_>>().into_iter().collect()
        };
        ids.sort_unstable();
        let rows: Vec<Value> = ids.iter().filter_map(|i| {
            let t = d.types.get(i)?;
            // 家具や取り込んだ3Dモデル、カーテンウォールは、仕上げの選び方が違う
            if t.role == Role::Curtain || t.model.is_some() || t.part.is_some_and(|p| p.main().is_none()) {
                return None;
            }
            let two = crate::palette::two_sided(t);
            Some(json!({ "id": i, "name": t.name, "role": t.role.label(), "two": two, "outer": t.finish, "inner": t.inner }))
        }).collect();
        let list: Vec<Value> = FINISHES.iter().enumerate().map(|(i, n)| {
            let c = crate::palette::LOOKS[crate::palette::of_finish(i as u8 + 1) as usize].rgb.map(|v| (v * 255.0) as u8);
            json!({ "id": i + 1, "name": n, "rgb": c })
        }).collect();
        json!({ "rows": rows, "finishes": list, "selection": !self.selected.is_empty() })
    }

    pub(super) fn set_finish(&mut self, id: Id, inner: bool, n: u8) {
        let Some(mut t) = self.doc.data.types.get(&id).cloned() else { return };
        *if inner { &mut t.inner } else { &mut t.finish } = n.min(FINISHES.len() as u8);
        self.commit("仕上げを変更", vec![(id, Some(Item::Type(t)))]);
    }
}
