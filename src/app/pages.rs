//! Swift の画面のうち、道具の設定と、選んだ部材・符号の設定。

use super::choices::{FITTINGS, RAILS, ROOFS, core, grades, shapes, sizes, step_note};
use super::lines::DASHES;
use super::page::{Line, Page, Pick};
use super::{Action, App, Options, Shape, Tool};
use crate::build::{self, Items, RoofKind, StairShape};
use crate::doc::*;
use crate::layers::{self, Layer};
use crate::parts::GROUPS as PARTS;
use crate::region::Ring;
use crate::text::number;
use glam::DVec2;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// 高さのずれや開口の位置の欄で受け付ける範囲（mm）
const FAR: std::ops::RangeInclusive<f64> = -100_000.0..=100_000.0;
/// 階の番号と名前
type Levels = [(Id, String)];

// ---- 部材1つの項目 ----

/// 階と、そこからの高さ
fn height(p: &mut Page, levels: &Levels, label: &str, at: &mut Point) {
    p.choose(&format!("{label}の階"), &mut at.level, levels);
    p.number(&format!("{label}のずれ"), &mut at.dz, "mm", FAR);
}

/// 平面での位置
fn place(p: &mut Page, label: &str, at: &mut Point) {
    p.numbers(label, [&mut at.x, &mut at.y], ["x", "y"], -1e7..=1e7);
}

/// 円弧の矢高。内部では、弦の半分との比で表している。
fn curve(p: &mut Page, label: &str, bulge: &mut f64, chord: f64) {
    let half = (chord / 2.0).max(1.0);
    let mut v = (*bulge * half).round();
    if p.number(label, &mut v, "mm", -half..=half) {
        *bulge = v / half;
    }
}

/// 建具の枠の色とガラスの種類
fn fitting(p: &mut Page, flip: &mut u8) {
    let (mut frame, mut glass) = fitting_look(*flip);
    let list = |l: &[&'static str]| l.iter().copied().enumerate().collect::<Vec<_>>();
    p.choose("枠の色", &mut frame, &list(&FRAMES));
    p.choose("ガラス", &mut glass, &list(&GLASSES));
    *flip = set_fitting_look(*flip, frame, glass);
}

/// 開口1つ分の、種類と向き。「削除」を押したら true。
fn opening(p: &mut Page, fill: &mut Fill, flip: &mut u8) -> bool {
    p.choose("建具", fill, &Fill::ALL);
    let hit = p.buttons(&["吊元を反対側に", "反対側へ開く", "削除"]);
    if let Some(k) = hit.filter(|k| *k < 2) {
        *flip ^= 1 << k;
    }
    fitting(p, flip);
    hit == Some(2)
}

/// 階段の段数。rise は上る高さ。
fn step_rows(p: &mut Page, steps: &mut u32, shape: StairShape, rise: f64) {
    let mut own = *steps > 0;
    if p.check("段数を自分で決める", &mut own) {
        // 自動で決まっていた段数から変え始める
        *steps = if own { shape.total(rise, 0) } else { 0 };
    }
    p.help("オフなら、蹴上げが200mm以下になる最も少ない段数にします");
    let (now, least) = (shape.total(rise, *steps), shape.total(rise, 1));
    if let Some(n) = p.whole("段数", now as i64, "段", least as i64..=STEPS as i64) {
        *steps = n as u32;
    }
    p.help("建築基準法では、住宅の階段は蹴上げ230mm以下、踏面150mm以上です（共同住宅の共用の階段を除く）");
    p.enabled(*steps > 0);
}

/// 部材の位置と形。many なら、複数の部材で共通にできる項目だけを出す。
fn body(p: &mut Page, e: &mut Element, levels: &Levels, data: &Data, many: bool) {
    let mut turned = false;
    match &mut e.body {
        Body::Member { a, b, roll, align, bulge, arch } => member_rows(p, levels, many, (a, b), (roll, align), (bulge, arch)),
        Body::Wall { a, b, top, offset, openings, bulge, attach, lean } => turned = wall_rows(p, levels, many, (a, b, top), offset, openings, (bulge, attach, lean)),
        Body::Slab { at, slope, outline, holes } => {
            height(p, levels, "上面", at);
            for (k, l) in ["x方向の勾配", "y方向の勾配"].into_iter().enumerate() {
                let mut v = slope[k] * 100.0;
                if p.number(l, &mut v, "%", -300.0..=300.0) {
                    slope[k] = v / 100.0;
                }
            }
            if !many {
                outline_rows(p, outline, holes);
            }
        }
        Body::Curtain { a, b, top, offset, bulge, u, v } => {
            let chord = a.xy().distance(b.xy());
            line_ends(p, many, ["始点", "終点"], a, b);
            height(p, levels, "下端", a);
            height(p, levels, "上端", top);
            p.number("方立の間隔", u, "mm", 100.0..=20_000.0);
            p.number("無目の間隔", v, "mm", 100.0..=20_000.0);
            p.number("芯ずれ", offset, "mm", -5000.0..=5000.0);
            curve(p, "円弧の矢高", bulge, chord);
        }
        Body::Railing { a, b, bulge, style } => {
            let chord = a.xy().distance(b.xy());
            p.switch("種類", style, &RAILS);
            line_ends(p, many, ["始点", "終点"], a, b);
            height(p, levels, "始点", a);
            height(p, levels, "終点", b);
            curve(p, "円弧の矢高", bulge, chord);
        }
        Body::Line { a, b, bulge, style, width } => {
            let chord = a.xy().distance(b.xy());
            line_rows(p, style, width);
            line_ends(p, many, ["始点", "終点"], a, b);
            curve(p, "円弧の矢高", bulge, chord);
        }
        Body::Object { at, angle, flip } | Body::Mesh { at, angle, flip, .. } => {
            if !many {
                place(p, "位置", at);
            }
            height(p, levels, "高さ", at);
            if p.number("向き", angle, "°", -360.0..=360.0) {
                *angle = angle.rem_euclid(360.0);
            }
            p.check("左右を反転", flip);
        }
        Body::Spiral { at, top, radius, start, turn, steps } => spiral_rows(p, levels, data, many, (at, top), (radius, start, turn), steps),
        Body::Shell { a, b, width, arch } => {
            let chord = a.xy().distance(b.xy());
            line_ends(p, many, ["始点", "終点"], a, b);
            height(p, levels, "始点", a);
            height(p, levels, "終点", b);
            p.number("幅", width, "mm", 100.0..=200_000.0);
            curve(p, "矢高", arch, chord);
        }
        Body::Stair { a, b, width, steps } => {
            line_ends(p, many, ["上り始め", "上り終わり"], a, b);
            height(p, levels, "下端", a);
            height(p, levels, "上端", b);
            p.number("幅", width, "mm", 300.0..=20_000.0);
            let rise = data.z(b) - data.z(a);
            step_rows(p, steps, StairShape::Straight, rise);
            if !many {
                p.info("段の寸法", &step_note(risers(rise, *steps), rise, Some(a.xy().distance(b.xy()))));
            }
        }
    }
    if let (Body::Mesh { shape, cuts, .. }, false) = (&mut e.body, many) {
        if let Some(crate::asset::Content::Shape(m)) = data.assets.get(shape).map(|a| &a.content) {
            cut_rows(p, m, cuts);
        }
    }
    if turned {
        *e = crate::edit::reverse(e);
    }
}

/// 線材（柱、梁、斜材など）の位置と形の項目。
/// 平面での長さ chord が1mm未満なら柱とみなし、両端の位置を1つの欄で動かす。`bulge`（平面での円弧）と `arch`（上への反り）は、geometry.rs で曲がった立体になる。
fn member_rows(p: &mut Page, levels: &Levels, many: bool, (a, b): (&mut Point, &mut Point), (roll, align): (&mut f64, &mut Align), (bulge, arch): (&mut f64, &mut f64)) {
    let chord = a.xy().distance(b.xy());
    let post = chord < 1.0;
    let old = *a;
    if !many {
        place(p, if post { "位置" } else { "始点" }, a);
        if post {
            b.set_xy(b.xy() + a.xy() - old.xy());
        } else {
            place(p, "終点", b);
        }
    }
    height(p, levels, if post { "下端" } else { "始点" }, a);
    height(p, levels, if post { "上端" } else { "終点" }, b);
    p.number("軸の回転", roll, "°", -360.0..=360.0);
    if !post {
        p.switch("基準の位置", align, &[(Align::Top, "上端"), (Align::Center, "中心"), (Align::Bottom, "下端")]);
        p.fold("詳しい設定", false, |p| {
            curve(p, "円弧の矢高", bulge, chord);
            curve(p, "上への反り", arch, chord);
        });
    }
}

/// 壁の位置と形の項目。戻り値は、「内と外を入れ替える」を押したか。
///
/// - `offset`（芯ずれ）：通り芯から、壁の厚さの中心までの距離。画面では壁が平行にずれる
/// - `attach`：上端を屋根の下面に合わせるか。joint.rs が、屋根の面で壁の立体を切る
/// - `lean`（傾き）：鉛直からの角度。上端がずれ、開口も一緒に傾く
fn wall_rows(p: &mut Page, levels: &Levels, many: bool, (a, b, top): (&mut Point, &mut Point, &mut Point), offset: &mut f64, openings: &mut Vec<Opening>, (bulge, attach, lean): (&mut f64, &mut bool, &mut f64)) -> bool {
    let mut turned = false;
    let chord = a.xy().distance(b.xy());
    line_ends(p, many, ["始点", "終点"], a, b);
    height(p, levels, "下端", a);
    height(p, levels, "上端", top);
    p.number("芯ずれ", offset, "mm", -5000.0..=5000.0);
    p.check("上端を屋根に合わせる", attach);
    p.help("屋根の下面まで壁を延ばすか切ります。屋根のない所は、上端の高さのままです");
    p.fold("詳しい設定", false, |p| {
        curve(p, "円弧の矢高", bulge, chord);
        // 円弧の壁と、屋根に合わせる壁では使えないので、欄を出さない
        if *bulge == 0.0 && !*attach {
            p.number("傾き", lean, "°", -LEAN..=LEAN);
            p.help("鉛直が0°。正なら、始点から終点へ向かって左に倒れます。厚さは壁に直角に測ります");
        }
        turned = p.button("内と外を入れ替える");
    });
    if !many && !openings.is_empty() {
        opening_rows(p, openings);
    }
    turned
}

/// らせん階段の位置と形の項目。`radius` は半径、`start` は上り始めの向き、`turn` は上るまでに回る角度。
/// 段数 `steps` は、0 なら蹴上げが200mm以下になるように自動で決まる。
fn spiral_rows(p: &mut Page, levels: &Levels, data: &Data, many: bool, (at, top): (&mut Point, &mut Point), (radius, start, turn): (&mut f64, &mut f64, &mut f64), steps: &mut u32) {
    if !many {
        let old = *at;
        place(p, "中心", at);
        if *at != old {
            top.set_xy(at.xy());
        }
    }
    height(p, levels, "下端", at);
    height(p, levels, "上端", top);
    p.number("半径", radius, "mm", 400.0..=20_000.0);
    p.number("始まりの向き", start, "°", -360.0..=360.0);
    p.number("回る角度", turn, "°", -1080.0..=1080.0);
    let rise = data.z(top) - data.z(at);
    step_rows(p, steps, StairShape::Spiral, rise);
    if !many {
        p.info("段の寸法", &step_note(risers(rise, *steps), rise, None));
    }
}

/// 線状の部材の両端の位置。複数の部材を選んでいるとき（many）は、共通の値にできないので出さない。
fn line_ends(p: &mut Page, many: bool, names: [&str; 2], a: &mut Point, b: &mut Point) {
    if !many {
        place(p, names[0], a);
        place(p, names[1], b);
    }
}

/// 壁の開口の一覧。1か所ずつ折りたたむ。
fn opening_rows(p: &mut Page, openings: &mut Vec<Opening>) {
    p.heading(&format!("開口　{}か所", openings.len()));
    let mut gone = None;
    for (n, o) in openings.iter_mut().enumerate() {
        p.fold_as(&format!("開口{n}"), &format!("{}　{}　{:.0} × {:.0}", n + 1, o.fill.label(), o.w, o.h), false, |p| {
            p.numbers("位置と高さ", [&mut o.at, &mut o.sill], ["始点からの距離", "下端の高さ"], 0.0..=100_000.0);
            p.numbers("幅と高さ", [&mut o.w, &mut o.h], ["幅", "高さ"], 0.0..=100_000.0);
            if opening(p, &mut o.fill, &mut o.flip) {
                gone = Some(n);
            }
        });
    }
    gone.into_iter().for_each(|n| { openings.remove(n); });
}

/// 床の穴をふさぐボタンと、輪郭の角の座標。角は40個まで出す。
fn outline_rows(p: &mut Page, outline: &mut Ring, holes: &mut Vec<Ring>) {
    if !holes.is_empty() {
        p.heading(&format!("穴　{}か所", holes.len()));
        let names: Vec<String> = holes.iter().enumerate().map(|(n, h)| format!("{}　{:.2} m² をふさぐ", n + 1, crate::region::size(h) / 1e6)).collect();
        let gone = names.iter().position(|n| p.button(n));
        gone.into_iter().for_each(|n| { holes.remove(n); });
    }
    p.fold("角の座標", false, |p| {
        for (n, q) in outline.iter_mut().enumerate().take(40) {
            let [x, y] = q;
            p.numbers(&format!("{}", n + 1), [x, y], ["x", "y"], -1e7..=1e7);
        }
    });
}

/// 取り込んだ立体にあけた開口。位置は、立体の左端と下端からの距離で表す。
fn cut_rows(p: &mut Page, m: &crate::asset::Shape3, cuts: &mut Vec<Cut>) {
    p.heading(&format!("開口　{}か所", cuts.len()));
    if cuts.is_empty() {
        return p.note("開口ツール（O）で、立った面をクリックするとあけられます");
    }
    let mut gone = None;
    for (n, c) in cuts.iter_mut().enumerate() {
        p.fold_as(&format!("開口{n}"), &format!("{}　{}　{:.0} × {:.0}", n + 1, c.fill.label(), c.w, c.h), false, |p| {
            let u = c.dir();
            let ([lo, _], [bottom, _]) = crate::carve::span(m, u);
            let q = DVec2::new(c.at[0], c.at[1]);
            let r = |v: f64| (v * 100.0).round() / 100.0;
            let (mut left, mut low) = (r(q.dot(u) - c.w / 2.0 - lo), r(c.at[2] - c.h / 2.0 - bottom));
            let mut hit = p.numbers("位置", [&mut left, &mut low], ["立体の左端からの距離", "立体の下端からの高さ"], FAR);
            hit |= p.numbers("大きさ", [&mut c.w, &mut c.h, &mut c.d], ["幅", "高さ", "奥行き"], 10.0..=100_000.0);
            if hit {
                let to = u * (lo + left + c.w / 2.0) + u.perp() * q.dot(u.perp());
                c.at = [r(to.x), r(to.y), r(bottom + low + c.h / 2.0)];
            }
            if opening(p, &mut c.fill, &mut c.flip) {
                gone = Some(n);
            }
        });
    }
    gone.into_iter().for_each(|n| { cuts.remove(n); });
}

// ---- 道具の設定 ----

/// 床や部屋の輪郭の描き方
fn outline(p: &mut Page, o: &mut Options) {
    p.switch("描き方", &mut o.shape, &[(Shape::Rect, "長方形"), (Shape::Polygon, "多角形"), (Shape::Circle, "円")]);
    if o.shape == Shape::Polygon {
        p.check("次の辺を円弧にする", &mut o.arc);
    }
}

/// 小屋組の設定
fn roof_options(p: &mut Page, o: &mut Options) {
    p.choose("種類", &mut o.roof, &ROOFS);
    if o.roof == RoofKind::Hip {
        p.check("L字などの多角形に架ける", &mut o.roof_polygon);
    } else {
        p.switch("棟の向き", &mut o.ridge_x, &[(true, "東西"), (false, "南北")]);
    }
    if o.roof == RoofKind::Shed {
        p.check("高い側を反対にする", &mut o.shed_flip);
    }
    if o.roof == RoofKind::Vault {
        p.number("矢高", &mut o.vault_rise, "mm", 100.0..=50_000.0);
        p.number("梁の間隔", &mut o.rib_pitch, "mm", 300.0..=20_000.0);
    } else {
        p.number("勾配", &mut o.slope, "寸", 0.5..=20.0);
        p.number("軒の出", &mut o.eaves, "mm", 0.0..=3000.0);
        for (k, n) in ["破風板・鼻隠しを付ける", "雨樋を付ける", "軒天を張る"].into_iter().enumerate() {
            p.check(n, &mut o.edges[k]);
        }
    }
    if o.roof != RoofKind::Hip {
        p.number("けらばの出", &mut o.verge, "mm", 0.0..=3000.0);
        p.check("妻側の壁の上端を屋根に合わせる", &mut o.gable);
    }
}

/// 開口と建具の設定
fn opening_options(p: &mut Page, o: &mut Options) {
    let mut now = FITTINGS.iter().position(|f| f.1 == o.fill && f.2 == o.opening).unwrap_or(usize::MAX);
    let list: Vec<(usize, &str)> = FITTINGS.iter().map(|f| f.0).enumerate().collect();
    if p.choose("よく使う建具", &mut now, &list) {
        (o.fill, o.opening) = (FITTINGS[now].1, FITTINGS[now].2);
    }
    p.choose("種類", &mut o.fill, &Fill::ALL);
    p.number("幅", &mut o.opening.0, "mm", 50.0..=50_000.0);
    p.number("高さ", &mut o.opening.1, "mm", 50.0..=20_000.0);
    p.number("下端の高さ", &mut o.opening.2, "mm", 0.0..=20_000.0);
    p.help("壁の下端から測ります。壁を階の高さからずらしているときは、床からの高さと違います");
    let mut end = o.flip & 1 == 1;
    p.check("吊元を壁の終点側にする", &mut end);
    o.flip = o.flip & !1 | end as u8;
    fitting(p, &mut o.flip);
    p.note("ドアは、クリックした側へ開きます");
}

/// 階段の設定。climb は、今の階から上る高さ。
fn stair_options(p: &mut Page, o: &mut Options, climb: f64) {
    p.switch("形", &mut o.stair_shape, &[(StairShape::Straight, "直進"), (StairShape::Bend, "L字"), (StairShape::Turn, "折返し"), (StairShape::Spiral, "らせん")]);
    let spiral = o.stair_shape == StairShape::Spiral;
    if spiral {
        p.note("中心、外周の上り始めの順にクリックします");
        p.number("回る角度", &mut o.turn, "°", 90.0..=1080.0);
    } else {
        p.number("幅", &mut o.stair, "mm", 300.0..=10_000.0);
        p.check("手すりを付ける", &mut o.stair_rail);
    }
    step_rows(p, &mut o.stair_steps, o.stair_shape, climb);
    p.info("段の寸法", &step_note(o.stair_shape.total(climb, o.stair_steps), climb, None));
    p.check("上の階の床に穴をあける", &mut o.stair_void);
    if o.stair_shape != StairShape::Straight {
        p.switch("向き", &mut o.stair_left, &if spiral { [(true, "左回り"), (false, "右回り")] } else { [(true, "左へ曲がる"), (false, "右へ曲がる")] });
    }
}

/// 複写の回数と、列の並べ方
fn copy_options(p: &mut Page, o: &mut Options) {
    o.copies = p.whole("回数", o.copies as i64, "", 1..=200).map_or(o.copies, |n| n as usize);
    if o.copies > 1 {
        p.switch("間隔", &mut o.divide, &[(false, "同じ間隔で続ける"), (true, "距離を等分する")]);
    }
    o.rows = p.whole("列の数", o.rows as i64, "", 1..=100).map_or(o.rows, |n| n as usize);
    p.help("複写する向きと直角に、同じ並びを増やします");
    if o.rows > 1 {
        p.number("列の間隔", &mut o.row_gap, "mm", -200_000.0..=200_000.0);
        p.help("正の値なら、進む向きの左側に並びます");
    }
}

/// 回転。「選択の中央を中心にして回す」を押したら true。
fn turn_options(p: &mut Page, o: &mut Options) -> bool {
    p.switch("決め方", &mut o.turn_points, &[(false, "角度を入力"), (true, "2点で指示")]);
    p.check("元を残して複写する", &mut o.keep);
    if o.keep {
        o.copies = p.whole("回数", o.copies as i64, "", 1..=200).map_or(o.copies, |n| n as usize);
        p.check("1周を等分する", &mut o.circle);
    }
    if !o.turn_points && !(o.keep && o.circle) {
        p.number("角度", &mut o.turn_angle, "°", -360.0..=360.0);
        p.help("正の値なら、左回り");
    }
    !o.turn_points && p.button("選択の中央を中心にして回す")
}

/// 材種、配筋、SRC・CFT
fn grade_rows(p: &mut Page, t: &Type, next: &mut Type) {
    if t.part.is_some() || matches!(t.role, Role::Curtain | Role::Railing | Role::Site) {
        return;
    }
    // 一覧にない材種は、下の欄に直接書く
    let list = grades(t.material);
    let known: Vec<(String, &str)> = std::iter::once((String::new(), "書かない")).chain(list.iter().map(|g| (g.to_string(), *g))).collect();
    p.choose("材種", &mut next.grade, &known);
    if let Some(v) = p.text("材種（自由入力）", &t.grade, "") {
        next.grade = v;
    }
    if t.material == Material::Concrete {
        if let Some(v) = p.text("配筋", &t.rebar, "") {
            next.rebar = v;
        }
        if matches!(t.section, Section::Rect { .. } | Section::Round { .. }) && matches!(t.role, Role::Column | Role::Girder | Role::Beam) {
            let mut on = t.core.is_some();
            if p.check("鉄骨を入れる（SRC）", &mut on) {
                next.core = on.then(|| core(&t.section));
            }
            if let Some(Section::H { h, b, tw, tf }) = &mut next.core {
                p.numbers("鉄骨", [h, b], ["せい", "幅"], 1.0..=3000.0);
                p.numbers("鉄骨の板厚", [tw, tf], ["ウェブ", "フランジ"], 1.0..=3000.0);
            }
        }
    }
    if t.material == Material::Steel && matches!(t.section, Section::Tube { .. } | Section::Round { .. }) {
        p.check("コンクリートを詰める（CFT）", &mut next.filled);
    }
}

/// 層構成。変えたら、新しい層の並びを返す。
fn layer_rows(p: &mut Page, t: &Type) -> Option<Vec<Layer>> {
    let mut next = t.layers.clone();
    let mut set = usize::MAX;
    let sets: Vec<(usize, String)> = layers::SETS.iter().enumerate().map(|(n, s)| (n, format!("{}　厚{}", s.0, layers::thickness(&layers::set(n))))).collect();
    if p.choose("例から選ぶ", &mut set, &sets) {
        return Some(layers::set(set));
    }
    if next.is_empty() {
        return p.button("層に分ける").then(|| vec![Layer { stuff: layers::Stuff::Gypsum, t: t.section.size().0.max(1.0) }]);
    }
    p.note(if t.role == Role::Wall { "上が外側（線を描いた向きの右）、下が内側" } else { "上から順" });
    let stuffs: Vec<(layers::Stuff, &str)> = layers::ALL.iter().map(|i| (i.stuff, i.name)).collect();
    let (mut gone, mut up) = (None, None);
    for (n, l) in next.iter_mut().enumerate() {
        p.fold_as(&format!("層{n}"), &format!("{}　{}　{}", n + 1, l.stuff.info().name, l.t), false, |p| {
            if p.choose("材料", &mut l.stuff, &stuffs) {
                l.t = l.stuff.info().t;
            }
            p.number("厚さ", &mut l.t, "mm", 0.1..=2000.0);
            match p.buttons(&["1つ上へ", "削除"]) {
                Some(0) if n > 0 => up = Some(n),
                Some(1) => gone = Some(n),
                _ => {}
            }
        });
    }
    up.into_iter().for_each(|n| next.swap(n, n - 1));
    gone.into_iter().for_each(|n| { next.remove(n); });
    match p.buttons(&["層を追加", "層をなくす"]) {
        Some(0) => next.push(Layer { stuff: layers::Stuff::Gypsum, t: 12.5 }),
        Some(_) => next.clear(),
        None => {}
    }
    p.info("合計", &format!("{} mm", layers::thickness(&next)));
    if let (Some(r), false) = (crate::tables::surface_resistance(t.role), next.is_empty()) {
        p.info("熱貫流率", &format!("{:.2} W/(m²·K)", layers::u_value(&next, r)));
        p.help("外気に面する場合の、層だけの値です。柱や下地を伝わる熱は含みません");
    }
    (next != t.layers).then_some(next)
}

impl App {
    /// 選択のうち、この道具で作る部材。選択の道具なら、選んだ部材すべて。
    /// 選んだ部材を写す道具などでは空にし、部材の設定ではなく、写す回数などの道具の設定を出す。
    fn chosen(&self, tool: Tool) -> Vec<Id> {
        if tool.moves() {
            return vec![];
        }
        let d = &self.doc.data;
        let fits = |i: &Id| d.elements.get(i).and_then(|e| d.types.get(&e.ty)).is_some_and(|t| tool == Tool::Select || tool.fits(t));
        let mut v: Vec<Id> = self.selected.iter().copied().filter(fits).collect();
        v.sort_unstable();
        // 壁の符号で作った板のように、作り方の違う部材が混ざるときは、多い方にそろえる。
        // 混ざったままでは、高さなどをまとめて変えられない。
        if tool != Tool::Select {
            let kind = |i: &Id| std::mem::discriminant(&d.elements[i].body);
            let mut count: std::collections::HashMap<_, usize> = Default::default();
            v.iter().for_each(|i| *count.entry(kind(i)).or_default() += 1);
            let most = count.values().copied().max().unwrap_or(0);
            if let Some(k) = v.iter().map(kind).find(|k| count[k] == most) {
                v.retain(|i| kind(i) == k);
            }
        }
        v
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

    /// 部材の符号を付け替える
    pub(super) fn retype(&mut self, ids: Vec<Id>, ty: Id) {
        let types = &self.doc.data.types;
        let block = |t: Id| types.get(&t).and_then(|t| Some((t.model?, if let Section::Block { h, .. } = t.section { h } else { 0.0 })));
        let items = ids.iter().filter_map(|i| {
            let e = self.doc.data.elements.get(i)?;
            let mut body = e.body.clone();
            // 3Dモデルでは立体も替え、足もとの高さをそろえる
            if let (Body::Mesh { shape, at, .. }, Some((m, h)), Some((_, old))) = (&mut body, block(ty), block(e.ty)) {
                *shape = m;
                at.dz += (h - old) / 2.0;
            }
            Some((*i, Some(Item::Element(Element { ty, body }))))
        }).collect();
        self.commit("符号を付け替え", items);
    }
    /// 設定を開く道具。部材を選んでいれば選択の道具にして、その部材の設定を出す。
    pub(super) fn tool_to_set(&self) -> Tool {
        if self.selected.is_empty() || self.tool.moves() { self.tool } else { Tool::Select }
    }

    /// 符号の一覧。道具を右クリックしたときのメニューに使う。
    pub(super) fn type_menu(&mut self, tool: Tool) -> Value {
        let now = self.chosen(tool).first().and_then(|i| self.doc.data.elements.get(i)).map(|e| e.ty).or_else(|| self.current_type(tool));
        let list: Vec<Value> = self.types_of(tool).into_iter().map(|(i, n)| json!({ "id": i, "name": n, "on": Some(i) == now })).collect();
        json!(list)
    }

    /// この道具で使える符号を、材料の順に並べる
    fn types_of(&self, tool: Tool) -> Vec<(Id, String)> {
        let mut list: Vec<(Id, &Type)> = self.doc.data.types.iter().filter(|t| tool.fits(t.1)).map(|(i, t)| (*i, t)).collect();
        list.sort_by_key(|t| t.1.material);
        list.into_iter().map(|(i, t)| (i, format!("{}　{}", t.name, t.section.label()))).collect()
    }

    /// 符号を選ぶ。部材を選んでいればその部材の符号を替え、選んでいなければ次に置く部材の符号にする。
    pub(super) fn pick_type(&mut self, tool: Tool, id: Id) {
        if !self.doc.data.types.get(&id).is_some_and(|t| tool.fits(t)) {
            return;
        }
        let ids = self.chosen(tool);
        if ids.is_empty() { self.set_type(tool, id) } else { self.retype(ids, id) }
    }

    /// 道具か、選んだ部材の設定
    pub(super) fn tool_page(&mut self, p: &mut Page, tool: Tool) {
        let mut ids = self.chosen(tool);
        // 設定を開いたまま別の種類の部材を選んだら、その部材の設定に替える
        if ids.is_empty() && self.tool == Tool::Select {
            ids = self.chosen(Tool::Select);
        }
        if !ids.is_empty() {
            return self.selection_page(p, &ids);
        }
        // 1. 上下端の高さ：柱、壁、カーテンウォールだけにある
        let info = tool.info();
        p.title = if tool == Tool::Select { "部材の設定".into() } else { format!("{}の設定", info.1) };
        if tool == Tool::Select {
            return p.note("部材を選ぶと、ここで断面や位置を編集できます。ダブルクリックで同じ符号をまとめて選べます。");
        }
        self.end_rows(p, tool, info.1);
        // 2. 道具ごとの設定
        let climb = self.climb();
        let turn = tool_options(p, &mut self.opt, tool, climb);
        if turn {
            return self.turn_here();
        }
        // 3. カーソルの位置を丸める刻み。壁や部材を直接指す道具では使わない。
        if !matches!(tool, Tool::Opening | Tool::Trim | Tool::Parallel) {
            p.number("刻み", &mut self.opt.step, "mm", 1.0..=10_000.0);
            p.help("Shift：向きを固定　Option：スナップなし");
        }
        // 4. 符号の一覧と、選んだ符号の編集。符号を使わない道具では出さず、下図や部屋などの一覧があれば代わりに出す。
        match tool {
            Tool::Opening | Tool::Roof | Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror | Tool::Void | Tool::Trim | Tool::Parallel | Tool::Split | Tool::Line => {}
            Tool::Underlay => self.underlay_page(p),
            Tool::Room => self.rooms(p),
            Tool::Dim => self.dimensions(p),
            _ => {
                p.heading("符号");
                let mut now = self.current_type(tool).unwrap_or(0);
                if tool == Tool::Object {
                    self.part_rows(p, now);
                } else if p.choose("符号", &mut now, &self.types_of(tool)) {
                    self.set_type(tool, now);
                    self.input.points.clear();
                }
                if let Some(id) = self.current_type(tool) {
                    self.type_rows(p, id, &[], tool);
                }
            }
        }
    }

    /// 上端と下端のずれの項目。値は `opt` の、道具ごとの両端のずれに入り、次に置く柱や壁の高さになる。
    /// 上端が下端より低くなるときは、高さの代わりに警告を出す。
    fn end_rows(&mut self, p: &mut Page, tool: Tool, name: &str) {
        if let Some(ends) = self.opt.ends(tool) {
            for (n, v) in ["下端のずれ", "上端のずれ"].into_iter().zip(ends.iter_mut()) {
                p.number(n, v, "mm", -20_000.0..=20_000.0);
                p.help("階の高さが基準です。正の値なら上へ、負の値なら下へずらします");
            }
            let shift = *ends;
            match self.ends_note(shift) {
                Ok(t) => p.info(&format!("{}の高さ", name), &t),
                Err(t) => p.warn(t),
            }
        }
    }

    /// 部品の一覧。分類ごとに折りたたみ、言葉で絞り込める。
    fn part_rows(&mut self, p: &mut Page, now: Id) {
        if let Some(w) = p.text("絞り込み", &self.filter, "部品の名前") {
            self.filter = w;
        }
        let words = self.filter.trim().to_owned();
        let list: Vec<(Id, Type)> = self.doc.data.types.iter().filter(|t| Tool::Object.fits(t.1) && (words.is_empty() || t.1.name.contains(&words))).map(|(i, t)| (*i, t.clone())).collect();
        let groups = std::iter::once((None, "取り込んだ3Dモデル")).chain(PARTS.iter().enumerate().map(|(g, n)| (Some(g), *n)));
        for (g, name) in groups {
            let items: Vec<&(Id, Type)> = list.iter().filter(|(_, t)| t.part.filter(|_| t.model.is_none()).map(|p| p.info().group) == g && (g.is_some() || t.model.is_some())).collect();
            if items.is_empty() {
                continue;
            }
            let open = !words.is_empty() || items.iter().any(|t| t.0 == now);
            let hit = p.fold(name, open, |p| p.list("部品", items.iter().map(|(i, t)| Line { text: t.name.clone(), detail: t.section.label(), on: *i == now, ..Default::default() }).collect()));
            if let Some(Pick::Line(n)) = hit {
                self.set_type(Tool::Object, items[n].0);
            }
        }
        if p.button("glTF を読み込む…") {
            self.run(Action::LoadModel);
        }
        if self.lacks_parts() {
            if p.button("道路、橋、店舗などの部品を追加") {
                self.add_parts();
            }
            p.help("加えると、前のバージョンの LightBIM では開けない建物になります");
        }
    }

    /// 作業中の階の部屋
    fn rooms(&mut self, p: &mut Page) {
        let list: Vec<(Id, Room)> = self.doc.data.rooms.iter().filter(|r| r.1.level == self.level).map(|(i, r)| (*i, r.clone())).collect();
        let total: f64 = list.iter().map(|r| r.1.area()).sum();
        p.heading(&format!("この階の部屋　{}室　{total:.2} m²", list.len()));
        if p.button("まとめて作る") {
            self.run(Action::AutoRooms);
        }
        p.help("壁に囲まれていて、まだ部屋のない範囲すべてに作ります");
        for (id, r) in list {
            let mut next = r.clone();
            let mut gone = false;
            p.fold_as(&format!("部屋{id}"), &format!("{}　{:.2} m²", r.name, r.area()), false, |p| {
                if let Some(n) = p.text("名前", &r.name, "") {
                    next.name = n;
                }
                if r.note == crate::region::OPEN {
                    p.warn("壁が開いているため、前の輪郭のままです");
                } else if r.note != crate::region::CLOSED {
                    p.warn("仕切りの壁がなくなり、ほかの部屋と同じ範囲になっています");
                }
                let (auto, high) = crate::tables::detected(&self.doc.data, &r);
                for (k, l) in ["床", "幅木", "壁", "天井"].into_iter().enumerate() {
                    if let Some(v) = p.text(l, &r.finish[k], &auto[k]) {
                        next.finish[k] = v;
                    }
                }
                let mut h = if r.ceiling > 0.0 { r.ceiling } else { high.round() };
                if p.number("天井高", &mut h, "mm", 0.0..=100_000.0) {
                    next.ceiling = h;
                }
                if r.seed.is_none() && p.button("壁に合わせて輪郭を決める") {
                    next.seed = Some(r.center().into());
                }
                gone = p.button("部屋を削除");
            });
            if gone {
                self.commit("部屋を削除", vec![(id, None)]);
            } else if next != r {
                self.commit("部屋を変更", vec![(id, Some(Item::Room(next)))]);
            }
        }
        p.note("空欄には、床・壁・天井の符号から読み取った内容が入ります");
    }

    /// 作業中の階に書き込んだ寸法の一覧
    fn dimensions(&mut self, p: &mut Page) {
        let list: Vec<(Id, Dim)> = self.doc.data.dims.iter().filter(|d| d.1.level == self.level).map(|(i, d)| (*i, *d)).collect();
        p.heading(&format!("この階の寸法　{}件", list.len()));
        for (id, d) in list {
            let len = (DVec2::from(d.b) - DVec2::from(d.a)).dot(d.dir.into()).abs();
            if p.scoped(&id.to_string(), |p| p.button(&format!("{} mm を削除", number(len)))) {
                self.commit("寸法を削除", vec![(id, None)]);
            }
        }
    }

    /// 選んだ部材の設定
    fn selection_page(&mut self, p: &mut Page, ids: &[Id]) {
        let d = &self.doc.data;
        let kinds: BTreeSet<Id> = ids.iter().filter_map(|i| Some(d.elements.get(i)?.ty)).collect();
        let Some(ty) = kinds.first().copied() else { return };
        let name = d.types.get(&ty).map_or("部材", |t| t.role.label());
        p.title = format!("選んだ{}　{}個", if kinds.len() == 1 { name } else { "部材" }, number(ids.len() as f64));
        // 同じ種類の部材だけなら、符号をまとめて付け替えられる
        let made = |t: &Type| [Tool::Column, Tool::Wall, Tool::Slab, Tool::Beam, Tool::Slant, Tool::Stair, Tool::Curtain, Tool::Railing, Tool::Object, Tool::Footing].into_iter().find(|x| x.fits(t));
        let same = kinds.iter().filter_map(|k| d.types.get(k)).map(made).collect::<std::collections::HashSet<_>>();
        if let (1, Some(Some(tool))) = (same.len(), same.iter().next().copied()) {
            let mut now = if kinds.len() == 1 { ty } else { 0 };
            if p.choose("符号", &mut now, &self.types_of(tool)) {
                self.retype(ids.to_vec(), now);
            }
            if kinds.len() > 1 {
                p.help("選んだ部材の符号が複数あります");
            }
        }
        p.scoped("部材", |p| self.element_rows(p, ids));
        self.group_page(p);
        let roof = self.doc.data.roofs.iter().find(|(_, r)| r.members.iter().any(|m| self.selected.contains(m))).map(|r| *r.0);
        if let Some(r) = roof {
            self.roof_page(p, r);
        }
        if let ([id], true) = (ids, kinds.len() == 1) {
            for (name, list) in self.facts(*id) {
                p.fold(&name, false, |p| list.iter().for_each(|(n, v)| p.info(n, v)));
            }
        }
        // 線の符号には、断面も仕上げもない
        let line = self.doc.data.types.get(&ty).is_some_and(|t| t.role == Role::Line);
        if kinds.len() == 1 && !line {
            self.type_rows(p, ty, ids, Tool::Select);
        }
    }

    /// 「この部材だけ」の項目。同じ種類の部材を複数選んでいれば、まとめて変える。
    fn element_rows(&mut self, p: &mut Page, ids: &[Id]) {
        let d = &self.doc.data;
        let Some(first) = ids.first().and_then(|i| d.elements.get(i)) else { return };
        let kind = std::mem::discriminant(&first.body);
        if ids.iter().any(|i| d.elements.get(i).is_none_or(|e| std::mem::discriminant(&e.body) != kind)) {
            return p.note("種類の違う部材を選んでいるので、位置や高さはまとめて変えられません");
        }
        let many = ids.len() > 1;
        p.heading(if many { "選んだ部材すべて" } else { "この部材だけ" });
        let levels: Vec<(Id, String)> = d.sorted_levels().iter().map(|(i, l)| (*i, l.name.clone())).collect();
        let start = p.rows.len();
        let mut next = first.clone();
        let event = p.event();
        body(p, &mut next, &levels, d, many);
        // 変えた項目が、この中にあったか
        let used = event.is_some() && p.event().is_none();
        let mut items: Items = vec![];
        if next != *first {
            items.push((ids[0], Some(Item::Element(next))));
        }
        // 2つ目からの部材にも、同じ項目の変更を当てはめる。値が違う項目には印を付ける。
        for i in ids.iter().skip(1).filter(|_| used || event.is_none() && ids.len() <= 3000) {
            let Some(e) = d.elements.get(i) else { continue };
            if used {
                let mut q = p.like(event.clone());
                let mut next = e.clone();
                body(&mut q, &mut next, &levels, d, true);
                if next != *e {
                    items.push((*i, Some(Item::Element(next))));
                }
            } else {
                let mut q = p.like(None);
                body(&mut q, &mut e.clone(), &levels, d, true);
                p.mix(start, &q.rows);
            }
        }
        if let (false, true, Some(path)) = (many, first.is_line(), first.path()) {
            p.info("長さ", &format!("{} mm", number(path.len().round())));
        }
        if !many {
            if let Some(net) = self.model.net.get(&ids[0]) {
                if net.length > 0.0 {
                    p.info("正味の長さ", &format!("{} mm", number((net.length * 1000.0).round())));
                }
                if net.area > 0.0 {
                    p.info("面積", &format!("{:.2} m²", net.area));
                }
                let over = crate::carve::overlaps(d, &self.model, Some(ids[0])).volume.get(&ids[0]).copied().unwrap_or(0.0);
                p.info("体積", &format!("{:.3} m³", net.volume));
                if over > 0.0 {
                    p.info("うちRCの柱・梁・基礎と重なる部分", &format!("{over:.3} m³"));
                }
            }
        }
        if !items.is_empty() {
            self.commit("部材を変更", items);
        }
    }

    /// 符号の項目。変えると、同じ符号の部材すべてに反映される。
    fn type_rows(&mut self, p: &mut Page, id: Id, ids: &[Id], tool: Tool) {
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let used = self.used(id);
        p.heading(&format!("符号「{}」　{}か所に反映", t.name, number(used as f64)));
        let mut next = t.clone();
        if let Some(n) = p.text("名前", &t.name, "").filter(|n| !n.is_empty()) {
            next.name = n;
        }
        self.model_kind(p, id, &t);
        p.info("役割と材料", &format!("{}・{}", t.role.label(), t.material.label()));
        let plate = matches!(t.section, Section::Plate { .. });
        let whole = !matches!(t.role, Role::Curtain | Role::Railing) && !plate && t.part.is_none() && t.model.is_none();
        if whole {
            let kinds = shapes(&t.section);
            let same = |s: &Section| std::mem::discriminant(s) == std::mem::discriminant(&t.section);
            let mut now = kinds.iter().position(|k| same(&k.1)).unwrap_or(usize::MAX);
            let names: Vec<(usize, &str)> = kinds.iter().map(|k| k.0).enumerate().collect();
            if p.choose("断面の形", &mut now, &names) {
                next.section = kinds[now].1;
            }
        }
        if t.role == Role::Curtain {
            p.note("幅は枠の見付け、せいは枠の見込みです");
        } else if t.role == Role::Railing {
            p.note("幅は笠木の幅、せいは手すりの高さです");
        }
        if t.model.is_none() {
            if plate && !t.layers.is_empty() {
                p.info("厚さ", &format!("{} mm（層の合計）", layers::thickness(&t.layers)));
            } else {
                for (l, v) in sizes(&mut next.section) {
                    p.number(l, v, "mm", 0.0..=20_000.0);
                }
            }
        }
        grade_rows(p, &t, &mut next);
        if plate && matches!(t.role, Role::Wall | Role::Floor | Role::Roof | Role::Ceiling) {
            if let Some(list) = p.fold("層構成", !t.layers.is_empty(), |p| layer_rows(p, &t)) {
                if !list.is_empty() {
                    next.section = Section::Plate { t: (layers::thickness(&list) * 1000.0).round() / 1000.0 };
                }
                next.layers = list;
            }
        }
        if next != t {
            if next.section.valid() {
                self.commit("符号を変更", vec![(id, Some(Item::Type(next)))]);
            } else {
                self.say("その寸法では断面が成り立ちません");
            }
        }
        let copy = if ids.is_empty() { "この符号を複製" } else { "選んだ部材だけ別の符号にする" };
        let names = if used == 0 { vec![copy, "符号を削除"] } else { vec![copy] };
        match p.buttons(&names) {
            Some(0) => self.split_type(id, ids, tool),
            Some(_) => self.commit("符号を削除", vec![(id, None)]),
            None => {}
        }
    }

    /// 小屋組全体。変えると、部材をすべて作り直す。
    fn roof_page(&mut self, p: &mut Page, id: Id) {
        let Some(a) = self.doc.data.roofs.get(&id).cloned() else { return };
        p.heading("小屋組全体");
        let mut next = a.clone();
        let r = &mut next.roof;
        // 四角形でない輪郭には、寄棟だけが架けられる
        let kinds: Vec<_> = ROOFS.into_iter().filter(|k| a.ring.len() == 4 || k.0 == RoofKind::Hip).collect();
        p.choose("種類", &mut r.kind, &kinds);
        if r.kind != RoofKind::Hip {
            p.switch("棟の向き", &mut r.ridge_x, &[(true, "横"), (false, "縦")]);
        }
        if r.kind == RoofKind::Shed {
            p.check("高い側を反対にする", &mut r.flip);
        }
        if r.kind == RoofKind::Vault {
            p.number("矢高", &mut r.rise, "mm", 100.0..=50_000.0);
            p.number("梁の間隔", &mut r.rib_pitch, "mm", 300.0..=20_000.0);
        } else {
            p.number("勾配", &mut r.pitch, "寸", 0.5..=20.0);
            p.number("軒の出", &mut r.eaves, "mm", 0.0..=3000.0);
            p.number("垂木の間隔", &mut r.rafter_pitch, "mm", 100.0..=5000.0);
            p.number("母屋の間隔", &mut r.purlin_pitch, "mm", 300.0..=5000.0);
        }
        if r.kind != RoofKind::Hip {
            p.number("けらばの出", &mut r.verge, "mm", 0.0..=3000.0);
        }
        if r.kind != RoofKind::Vault {
            let names = build::default_roof(&build::type_ids(&self.doc.data));
            for (n, on, to) in [("破風板・鼻隠しを付ける", &mut r.fascia, names.fascia), ("雨樋を付ける", &mut r.gutter, names.gutter), ("軒天を張る", &mut r.soffit, names.soffit)] {
                let mut v = *on > 0;
                if p.check(n, &mut v) {
                    *on = if v { to } else { 0 };
                }
            }
            r.spout = if r.gutter == 0 { 0 } else if r.spout == 0 { names.spout } else { r.spout };
        }
        p.number("桁の高さ", &mut next.at.dz, "mm", FAR);
        p.note("変えると小屋組の部材をすべて作り直すので、1本ずつ直した内容は元に戻ります。");
        if p.button("小屋組全体を選択") {
            self.selected = a.members.iter().copied().filter(|m| self.doc.data.elements.contains_key(m)).collect();
        }
        if next != a && p.used() {
            match build::rebuild_roof(&mut self.doc, id, next) {
                Ok(items) => self.commit("小屋組を作り直し", items),
                Err(e) => self.say(e),
            }
        }
    }

    // ---- 材料と仕上げ ----

    /// 選んだ部材の符号ごとの、外側と内側の仕上げ。選んでいなければ建物全体。
    pub(super) fn finishes(&self) -> Value {
        let d = &self.doc.data;
        let all: BTreeSet<Id> = if self.selected.is_empty() { d.elements.values().map(|e| e.ty).collect() } else { self.selected.iter().filter_map(|i| Some(d.elements.get(i)?.ty)).collect() };
        let rows: Vec<Value> = all.iter().filter_map(|i| {
            let t = d.types.get(i)?;
            if t.model.is_some() || t.part.is_some_and(|p| p.main().is_none()) {
                return None;
            }
            let curtain = t.role == Role::Curtain;
            let s = self.model.skins.rows[self.model.skins.of(*i) as usize];
            let pattern = crate::palette::LOOKS.iter().map(|l| l.pattern).find(|p| *p as u32 == s.pattern).map_or((false, false), |p| p.joints());
            let joint: Vec<f64> = (0..pattern.0 as usize + pattern.1 as usize).map(|k| if t.joint[k] > 0.0 { t.joint[k] } else { (s.joint[k] as f64 * 1000.0).round() }).collect();
            Some(json!({
                "id": i, "name": t.name, "role": t.role.label(), "curtain": curtain, "two": curtain || crate::palette::two_sided(t), "layered": !t.layers.is_empty(),
                "outer": t.finish, "inner": t.inner, "rgb": t.tint.unwrap_or(s.rgb.map(|v| (v * 255.0).round() as u8)), "tinted": t.tint.is_some(), "joint": joint,
            }))
        }).collect();
        let list: Vec<Value> = FINISHES.iter().enumerate().map(|(i, n)| {
            let c = crate::palette::LOOKS[crate::palette::of_finish(i as u8 + 1) as usize].rgb.map(|v| (v * 255.0) as u8);
            json!({ "id": i + 1, "name": n, "rgb": c })
        }).collect();
        json!({ "rows": rows, "finishes": list, "frames": FRAMES, "glasses": GLASSES })
    }

    /// 仕上げ、色、目地を変える
    pub(super) fn set_finish(&mut self, id: Id, v: &Value) {
        let Some(old) = self.doc.data.types.get(&id).cloned() else { return };
        let mut t = old.clone();
        if let Some(n) = v["n"].as_u64() {
            *if v["inner"].as_bool() == Some(true) { &mut t.inner } else { &mut t.finish } = n.min(FINISHES.len() as u64) as u8;
        }
        if let Some(c) = v["rgb"].as_array() {
            t.tint = (c.len() == 3).then(|| [0, 1, 2].map(|k| c[k].as_u64().unwrap_or(0) as u8));
        }
        if let (Some(k), Some(n)) = (v["joint"].as_u64(), v["value"].as_f64()) {
            t.joint[(k as usize).min(1)] = n.clamp(0.0, 10_000.0);
        }
        if t != old {
            self.commit("仕上げを変更", vec![(id, Some(Item::Type(t)))]);
        }
    }
}

/// 道具ごとの項目。値は `Options`（作図の設定）に入り、tools.rs の `draft` が、次に置く部材の寸法や形に使う。すでに置いた部材は変わらない。
/// climb は階段の上る高さ（mm）。戻り値は、回転の道具で「選んだ部材を、その場で回す」ボタンを押したか。
fn tool_options(p: &mut Page, o: &mut Options, tool: Tool, climb: f64) -> bool {
    let mut turn = false;
    match tool {
        Tool::Beam => {
            p.check("上の階の高さに架ける", &mut o.upper);
            p.check("平面で円弧にする", &mut o.arc);
            p.number("上への反り", &mut o.rise, "mm", -20_000.0..=20_000.0);
        }
        Tool::Slant => drop(p.number("上への反り", &mut o.rise, "mm", -20_000.0..=20_000.0)),
        Tool::Wall | Tool::Curtain => {
            p.number("芯ずれ", &mut o.offset, "mm", -2000.0..=2000.0);
            if tool == Tool::Curtain {
                p.number("方立の間隔", &mut o.curtain.0, "mm", 100.0..=20_000.0);
                p.number("無目の間隔", &mut o.curtain.1, "mm", 100.0..=20_000.0);
            } else {
                p.check("上端を屋根に合わせる", &mut o.attach);
                p.help("屋根の下面まで壁を延ばすか切ります。屋根のない所は、「上端のずれ」で決まる高さになります");
            }
            p.check("円弧にする", &mut o.arc);
        }
        Tool::Room => {
            p.switch("作り方", &mut o.room_auto, &[(true, "壁に囲まれた範囲"), (false, "輪郭を描く")]);
            if o.room_auto { p.note("壁を動かすと、部屋の範囲と面積も変わります") } else { outline(p, o) }
        }
        Tool::Trim => {
            p.switch("動作", &mut o.corner, &[(false, "境界まで延ばす・切る"), (true, "2本を角にそろえる")]);
            p.note("どちらも、残したい側をクリックします。境界は Esc で選び直せます。");
        }
        Tool::Parallel => {
            p.number("間隔", &mut o.distance, "mm", 1.0..=100_000.0);
            p.note("芯どうしの間隔です。部材の左右どちらを指すかで、写す側が決まります。");
        }
        Tool::Slab | Tool::Void => {
            outline(p, o);
            if tool == Tool::Void {
                p.check("屋根にあけて、天窓を入れる", &mut o.skylight);
            } else {
                p.number("高さのずれ", &mut o.slab_dz, "mm", -20_000.0..=20_000.0);
            }
        }
        Tool::Footing => drop(p.number("せい・杭の長さ", &mut o.depth, "mm", 100.0..=80_000.0)),
        Tool::Stair => stair_options(p, o, climb),
        Tool::Railing => {
            p.switch("種類", &mut o.rail_style, &RAILS);
            p.check("円弧にする", &mut o.arc);
        }
        Tool::Line => {
            line_rows(p, &mut o.line.0, &mut o.line.1);
            p.check("円弧にする", &mut o.arc);
            p.note("線は、描いた階の平面図にだけ表れます。3D、数量、IFCには出ません。");
        }
        Tool::Object => {
            p.number("向き", &mut o.angle, "°", -360.0..=360.0);
            p.number("床からの高さ", &mut o.lift, "mm", -5000.0..=20_000.0);
            p.check("左右を反転", &mut o.mirror);
            p.check("壁の近くでは、背面を壁に付ける", &mut o.hug);
        }
        Tool::Opening => opening_options(p, o),
        Tool::Spread => {
            p.number("間隔", &mut o.pitch, "mm", 50.0..=20_000.0);
            p.check("両端にも置く", &mut o.ends);
        }
        Tool::Roof => roof_options(p, o),
        Tool::Copy => copy_options(p, o),
        Tool::Turn => turn = turn_options(p, o),
        Tool::Mirror => drop(p.check("元を残して複写する", &mut o.keep)),
        _ => {}
    }
    turn
}

/// 平面に描く線の種類と太さ
fn line_rows(p: &mut Page, style: &mut u8, width: &mut f64) {
    p.switch("種類", style, &DASHES);
    p.number("太さ", width, "mm", 0.05..=2.0);
    p.help("図面のPDFに印刷するときの太さです");
}
