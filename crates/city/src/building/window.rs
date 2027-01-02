//! 小さいビルの窓と店先を、1組ずつの部材として作る。長さは m。
//!
//! 1組は、枠、方立、ガラス、ブラインドかカーテン、奥の浅い室内、天井の照明からなる。
//! 室内があるので、夜は明かりが奥から漏れ、階や窓枠と明かりの区切りがずれない。
//! 大きさと中身が同じ窓は、1つの立体を使い回す。寸法と中身は推定で、実際の窓を調べたものではない。

use crate::site::{METAL, Yard, plain, snap};
use crate::soup::Soup;
use crate::street::pick;
use light_bim::asset::{Asset, Content};
use light_bim::doc::*;
use light_bim::geometry::*;
use glam::{DVec2, DVec3, dvec3};
use std::collections::HashMap;

/// 窓の開き方
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Slide,
    Fixed,
    Vent,
    /// 床まで開く、バルコニーに出る窓
    Terrace,
    /// 店先のガラスの引き戸
    Front,
    Shutter,
}

/// 奥に見える室内
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inside {
    Office,
    Dining,
    Shop,
    Room,
    Stair,
}

/// 明かりの色。None は消えている。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    None,
    /// 青みのある白
    White,
    /// 黄みの少ない、温かみのある白
    Soft,
    /// 電球色
    Warm,
}

/// ブラインドかカーテンの下ろし方
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cover {
    Open,
    Half,
    Shut,
}

/// 窓1組の指定。同じ値の窓は、同じ立体になる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Unit {
    pub form: Form,
    pub inside: Inside,
    pub tone: Tone,
    pub cover: Cover,
    /// 開口の幅と高さ（100mm 単位）
    pub wide: u8,
    pub high: u8,
    /// 室内の奥行き（100mm 単位）。0 なら室内を作らない（別に内装のある建物）。
    pub deep: u8,
    /// 枠の素材
    pub frame: u8,
    /// 家具などの並べ方の番号
    pub look: u8,
}

/// 壁の面から窓枠までの奥行き
pub const REVEAL: f64 = 0.1;
/// 壁の面から、日よけの布までの距離（m）
const CLOTH: f64 = REVEAL + 0.12;

impl Tone {
    /// 名前と、光る面の色。天井の照明は面が小さいので、いちばん明るい値にする。
    fn tint(self) -> (&'static str, [u8; 3]) {
        match self {
            Tone::None => ("消灯", [200, 200, 196]),
            Tone::White => ("昼白色", [212, 231, 255]),
            Tone::Soft => ("温白色", [255, 236, 208]),
            Tone::Warm => ("電球色", [255, 206, 142]),
        }
    }
}

impl Unit {
    /// 見た目の変わらない違いをなくし、立体の種類を減らす
    fn plain(mut self) -> Unit {
        if self.form == Form::Shutter {
            return Unit { inside: Inside::Stair, tone: Tone::None, cover: Cover::Open, deep: 0, look: 0, ..self };
        }
        if self.cover == Cover::Shut {
            // 奥は見えないので、布の種類だけを残す
            self.inside = if self.inside == Inside::Room { Inside::Room } else { Inside::Office };
            (self.deep, self.look) = (self.deep.min(5), 0);
        }
        self.look %= match self.cover {
            Cover::Half => 4,
            _ => 3,
        };
        self
    }

    /// 符号の名前。建具の種類、大きさ（mm）、中の明かりの色を並べる。
    fn name(&self) -> String {
        let form = match self.form {
            Form::Slide => "引違い窓",
            Form::Fixed => "嵌め殺し窓",
            Form::Vent => "縦すべり出し窓",
            Form::Terrace => "掃き出し窓",
            Form::Front => "店先の引き戸",
            Form::Shutter => "シャッター",
        };
        let lit = if self.tone == Tone::None { String::new() } else { format!(" {}{}", self.tone.tint().0, if self.cover == Cover::Shut { " 幕越し" } else { "" }) };
        format!("窓 {form} {}×{}{lit}", self.wide as usize * 100, self.high as usize * 100)
    }

    /// 部材の符号。明かりのついた窓では、天井の照明が部材の色で光る。
    fn ty(&self) -> Type {
        let (_, mut tint) = self.tone.tint();
        if self.cover == Cover::Shut {
            // 幕の全面が光るので、天井の照明より、ずっと暗くする
            tint = tint.map(|c| (c as f64 * 0.21) as u8);
        }
        plain(&self.name(), Role::Wall, Material::Panel, if self.tone == Tone::None { 1 } else { 41 }, tint, METAL)
    }

    /// 枠の見付け（正面から見た幅、m）
    fn edge(&self) -> f64 {
        if matches!(self.form, Form::Front) { 0.06 } else { 0.045 }
    }

    /// 細かい形と、画面で使う粗い形。原点は開口の左下で、x は壁に沿う向き、y は室内へ向かう向き。
    fn solid(&self) -> (Soup, Soup) {
        let (w, h) = (self.wide as f64 / 10.0, self.high as f64 / 10.0);
        let (mut fine, mut rough) = (Soup::default(), Soup::default());
        let y0 = REVEAL;
        if self.form == Form::Shutter {
            front(&mut rough, (0.0, w), (0.0, h), y0, GALV);
            for k in 0..(h / 0.25) as usize {
                let z = k as f64 * 0.25;
                block(&mut fine, (0.0, w), (y0 - 0.015, y0 + 0.02), (z + 0.02, z + 0.23), GALV);
            }
            front(&mut fine, (0.0, w), (0.0, h), y0 + 0.01, DARK);
            return (fine, rough);
        }
        self.sash(&mut fine, &mut rough);
        self.blind(&mut fine, &mut rough);
        if self.deep == 0 || self.cover == Cover::Shut {
            if self.deep > 0 {
                front(&mut fine, (0.0, w), (0.0, h), CLOTH + 0.06, DARK);
            }
            return (fine, rough);
        }
        // 室内：奥、左右、床、天井
        let y1 = y0 + self.deep as f64 / 10.0;
        let back = match self.inside {
            Inside::Dining => WOOD,
            Inside::Stair if h > 2.0 => STONE,
            _ => WHITE,
        };
        front(&mut fine, (0.0, w), (0.0, h), y1, back);
        front(&mut rough, (0.0, w), (0.0, h), y1, back);
        fine.face(&[vec![dvec3(0.0, y0, 0.0), dvec3(0.0, y1, 0.0), dvec3(0.0, y1, h), dvec3(0.0, y0, h)]], WHITE);
        fine.face(&[vec![dvec3(w, y1, 0.0), dvec3(w, y0, 0.0), dvec3(w, y0, h), dvec3(w, y1, h)]], WHITE);
        fine.face(&[vec![dvec3(0.0, y0, 0.0), dvec3(w, y0, 0.0), dvec3(w, y1, 0.0), dvec3(0.0, y1, 0.0)]], if self.inside == Inside::Dining { WOOD } else { STONE });
        under(&mut fine, (0.0, w), (y0, y1), h, WHITE);
        self.furniture(&mut fine, y1);
        // 照明
        if self.tone != Tone::None {
            self.lamps(&mut fine, &mut rough, y1);
        }
        (fine, rough)
    }

    /// 枠、方立、引手とガラス。ガラスの材料は、店先は透明、階段室はすり、ほかは空を映す Low-E にする。
    fn sash(&self, fine: &mut Soup, rough: &mut Soup) {
        let (w, h, y0) = (self.wide as f64 / 10.0, self.high as f64 / 10.0, REVEAL);
        // 枠と、下の水切り
        let f = self.edge();
        let edge = (y0, y0 + 0.07);
        // Rust の文法：&mut *fine は、受け取った可変の参照を、この繰り返しの間だけ借り直す書き方。fine をそのまま配列に入れると参照が移り、この後で使えなくなる。
        for s in [&mut *fine, &mut *rough] {
            for x in [(0.0, f), (w - f, w)] {
                block(s, x, edge, (0.0, h), self.frame);
            }
            for z in [(0.0, f), (h - f, h)] {
                block(s, (f, w - f), edge, z, self.frame);
            }
        }
        if !matches!(self.form, Form::Front | Form::Terrace) {
            block(fine, (-0.03, w + 0.03), (-0.035, y0), (-0.025, 0.012), self.frame);
        }
        // 方立と召し合わせ
        let stiles: Vec<f64> = match self.form {
            Form::Slide | Form::Terrace if w > 2.5 => vec![0.25, 0.5, 0.75],
            Form::Slide | Form::Terrace => vec![0.5],
            Form::Fixed | Form::Front if w > 1.3 => {
                let n = (w / 1.2).ceil();
                (1..n as usize).map(|k| k as f64 / n).collect()
            }
            _ => vec![],
        };
        for t in &stiles {
            for s in [&mut *fine, &mut *rough] {
                block(s, (w * t - 0.022, w * t + 0.022), (y0 + 0.005, y0 + 0.065), (f, h - f), self.frame);
            }
        }
        if matches!(self.form, Form::Fixed | Form::Front) && h > 2.3 {
            // 上の欄間
            block(fine, (f, w - f), (y0 + 0.005, y0 + 0.065), (h - 0.55, h - 0.505), self.frame);
        }
        if self.form == Form::Front {
            for x in [-0.09, 0.09] {
                block(fine, (w * 0.5 + x - 0.012, w * 0.5 + x + 0.012), (y0 - 0.05, y0 - 0.026), (0.8, 1.4), CHROME);
            }
        }
        let glass = match (self.form, self.inside) {
            (Form::Front, _) => GLASS,
            (_, Inside::Stair) => FROST,
            _ => LOWE,
        };
        for s in [&mut *fine, &mut *rough] {
            front(s, (f, w - f), (f, h - f), y0 + 0.035, glass);
        }
    }

    /// 日よけ。住宅と客室はカーテン、ほかはブラインドにする。`cover` が下ろし方、`look` が途中まで下ろす長さを決める。
    /// 明かりのついた窓で全部を下ろすと、布を部材の色で塗る材料（BASE）にするので、夜は布の全面が光って見える。
    fn blind(&self, fine: &mut Soup, rough: &mut Soup) {
        let (w, h, f) = (self.wide as f64 / 10.0, self.high as f64 / 10.0, self.edge());
        let cloth = if self.tone != Tone::None && self.cover == Cover::Shut { BASE } else { LINEN };
        let home = matches!(self.inside, Inside::Room);
        let drop: f64 = match self.cover {
            Cover::Open => 0.0,
            Cover::Half => [0.3, 0.45, 0.62, 0.75][self.look as usize % 4],
            Cover::Shut => 1.0,
        };
        // ひだのある布。x の範囲を、折れた細い面に分ける。
        let folds = |s: &mut Soup, x: (f64, f64)| {
            let n = ((x.1 - x.0) / 0.11).ceil().max(2.0) as usize * 2;
            let p = |k: usize| dvec3(x.0 + (x.1 - x.0) * k as f64 / n as f64, CLOTH + if k % 2 == 0 { 0.0 } else { 0.045 }, 0.0);
            for k in 0..n {
                let (a, b) = (p(k), p(k + 1));
                s.face(&[vec![a, b, b + DVec3::Z * h, a + DVec3::Z * h]], cloth);
            }
        };
        match (self.cover, home) {
            (Cover::Open, true) => [(f, w * 0.13), (w * 0.87, w - f)].into_iter().for_each(|x| folds(fine, x)),
            (Cover::Half, true) => folds(fine, (f, w * drop.max(0.4))),
            (Cover::Shut, true) => folds(fine, (f, w - f)),
            (Cover::Open, false) => {}
            (_, false) => {
                front(fine, (f, w - f), (h * (1.0 - drop), h), CLOTH, cloth);
                block(fine, (f, w - f), (CLOTH - 0.01, CLOTH + 0.012), ((h * (1.0 - drop)).max(0.02), (h * (1.0 - drop)).max(0.02) + 0.025), FRAME_WHITE);
            }
        }
        if self.cover != Cover::Open {
            let x = if home && self.cover == Cover::Half { (f, w * drop.max(0.4)) } else { (f, w - f) };
            front(rough, x, (if home { 0.0 } else { h * (1.0 - drop) }, h), CLOTH, cloth);
        }
    }

    /// 家具や棚。y1 は、室内の奥の壁までの距離（m）。`look` から作る乱数で、位置と大きさを変える。
    fn furniture(&self, fine: &mut Soup, y1: f64) {
        let (w, h, y0) = (self.wide as f64 / 10.0, self.high as f64 / 10.0, REVEAL);
        let wide = self.deep > 9;
        let r = |k: usize| pick(self.look as usize * 17 + k, 501);
        let mid = (y0 + y1) / 2.0;
        // 家具。窓台より下は見えないので、開口の下端を机や棚の高さとみなす。
        match self.inside {
            Inside::Office => {
                block(fine, (w * (0.05 + 0.4 * r(0)), w * (0.35 + 0.5 * r(1)).min(0.95)), (y1 - 0.12, y1), (0.0, h * (0.3 + 0.35 * r(2))), FRAME_SILVER);
                for k in 0..if wide { ((w / 1.2) as usize).max(1) } else { 0 } {
                    let x = (k as f64 + 0.25 + 0.3 * r(3 + k)) * 1.2;
                    if x + 0.55 < w {
                        block(fine, (x, x + 0.52), (mid - 0.02, mid + 0.02), (0.05, 0.38), DARK);
                    }
                }
            }
            Inside::Dining | Inside::Shop => {
                // 棚と、並んだ瓶や商品
                let bar = self.inside == Inside::Dining;
                let goods = if bar { [DARK, FRAME_BRONZE, CERAMIC, GLASS, WOOD] } else { [CANVAS, DENIM, PAPER, CERAMIC, WOOD] };
                for j in 0..if h > 2.0 { 3 } else { 2 } {
                    let z = h * (0.18 + 0.24 * j as f64);
                    block(fine, (w * 0.06, w * 0.94), (y1 - 0.24, y1), (z - 0.03, z), WOOD);
                    let mut x = w * 0.08;
                    for k in 0..14 {
                        // 瓶は細く、商品の箱は幅が広い
                        let size = if bar { 0.1 + 0.14 * r(20 + j * 24 + k) } else { 0.16 + 0.22 * r(20 + j * 24 + k) };
                        if x + size > w * 0.92 {
                            break;
                        }
                        block(fine, (x, x + if bar { 0.075 } else { size * 0.8 }), (y1 - 0.2, y1 - 0.08), (z, z + if bar { 0.24 } else { 0.1 } + 0.1 * r(90 + j * 24 + k)), goods[(r(160 + j * 24 + k) * 5.0) as usize]);
                        x += size;
                    }
                }
                if wide {
                    // 手前のカウンターか陳列台
                    block(fine, (w * 0.1, w * (0.55 + 0.3 * r(1))), (mid - 0.2, mid + 0.2), (0.0, if h > 2.2 { 0.95 } else { 0.18 }), if self.inside == Inside::Dining { WOOD } else { WHITE });
                }
            }
            Inside::Room => {
                block(fine, (w * (0.1 + 0.4 * r(0)), w * (0.4 + 0.4 * r(1)).min(0.94)), (y1 - 0.1, y1), (0.0, h * (0.35 + 0.3 * r(2))), WOOD);
            }
            Inside::Stair if h > 2.0 => {
                // 玄関：エレベーターの扉、集合郵便受け、鉢植えの代わりの箱
                let x = w * (0.3 + 0.3 * r(0));
                block(fine, (x - 0.5, x + 0.5), (y1 - 0.05, y1), (0.0, 2.05), FRAME_SILVER);
                block(fine, (x - 0.008, x + 0.008), (y1 - 0.06, y1 - 0.05), (0.0, 2.05), DARK);
                if wide && w > 1.6 {
                    block(fine, (w - 0.3, w - 0.02), (mid - 0.45, mid + 0.35), (0.75, 1.65), CHROME);
                }
            }
            Inside::Stair => {}
        }
    }

    /// 照明。材料を BASE（部材の色で塗る面）にするので、`ty` で発光する仕上げと明かりの色を付けた窓だけが、夜に光って見える。
    fn lamps(&self, fine: &mut Soup, rough: &mut Soup, y1: f64) {
        let (w, h, y0) = (self.wide as f64 / 10.0, self.high as f64 / 10.0, REVEAL);
        let (wide, mid) = (self.deep > 9, (y0 + y1) / 2.0);
        let lamps: &[f64] = if wide { &[0.35, 0.8] } else { &[0.55] };
        for s in [&mut *fine, &mut *rough] {
            match self.inside {
                Inside::Office | Inside::Shop | Inside::Stair => {
                    for t in lamps {
                        let y = y0 + 0.07 + (y1 - y0 - 0.07) * t;
                        under(s, (w * 0.06, w * 0.94), (y - 0.075, y + 0.075), h - 0.015, BASE);
                    }
                }
                Inside::Dining => {
                    // 天井から下げた、小さな灯り
                    let n = (w / 0.75).round().max(1.0);
                    for k in 0..n as usize {
                        let x = w * (k as f64 + 0.5) / n;
                        block(s, (x - 0.09, x + 0.09), (mid - 0.09, mid + 0.09), (h * 0.74, h * 0.74 + 0.15), BASE);
                        under(s, (x - 0.09, x + 0.09), (mid - 0.09, mid + 0.09), h * 0.74, BASE);
                        block(s, (x - 0.008, x + 0.008), (mid - 0.008, mid + 0.008), (h * 0.74 + 0.15, h), DARK);
                    }
                }
                Inside::Room => under(s, (w * 0.5 - 0.27, w * 0.5 + 0.27), (mid - 0.2, mid + 0.2), h - 0.05, BASE),
            }
        }
    }
}

/// 直方体。x、y、z は、それぞれの向きの範囲（m）。
fn block(s: &mut Soup, x: (f64, f64), y: (f64, f64), z: (f64, f64), mat: u8) {
    s.block(DVec3::ZERO, DVec2::X, dvec3(x.0, y.0, z.0), dvec3(x.1, y.1, z.1), mat);
}

/// 外を向いた長方形の面
fn front(s: &mut Soup, x: (f64, f64), z: (f64, f64), y: f64, mat: u8) {
    s.face(&[vec![dvec3(x.0, y, z.0), dvec3(x.1, y, z.0), dvec3(x.1, y, z.1), dvec3(x.0, y, z.1)]], mat);
}

/// 下を向いた長方形の面
fn under(s: &mut Soup, x: (f64, f64), y: (f64, f64), z: f64, mat: u8) {
    s.face(&[vec![dvec3(x.0, y.1, z), dvec3(x.1, y.1, z), dvec3(x.1, y.0, z), dvec3(x.0, y.0, z)]], mat);
}

/// これまでに作った窓。同じ窓は、同じ立体を置く。
#[derive(Default)]
pub struct Stock {
    made: HashMap<Unit, (Id, Id, DVec3)>,
    pub count: usize,
    pub lit: usize,
}

impl Stock {
    /// 開口の左下 o（m）に、壁に沿う向き dir で置く。dir の左側が室内になる。
    pub fn put(&mut self, s: &mut Yard, u: Unit, o: DVec3, dir: DVec2) {
        let u = u.plain();
        let (ty, shape, mid) = *self.made.entry(u).or_insert_with(|| {
            let ty = s.ty(u.ty());
            let (fine, rough) = u.solid();
            let (mid, mut shape) = fine.shape(0.0).expect("窓には必ず面がある");
            shape.coarse = Some(rough.around(mid));
            let id = s.b.doc.new_id();
            s.b.items.push((id, Some(Item::Asset(Asset { name: "窓".into(), content: Content::Shape(shape.into()) }))));
            (ty, id, mid)
        });
        self.count += 1;
        self.lit += usize::from(u.tone != Tone::None);
        let at = s.b.point(((o + dir.rotate(mid.truncate()).extend(mid.z)) * 1000.0).round());
        s.b.add(ty, Body::Mesh { at, angle: snap(dir.to_angle().to_degrees(), 0.01), flip: false, shape, cuts: vec![] });
    }

    pub fn shapes(&self) -> usize {
        self.made.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: Unit = Unit { form: Form::Slide, inside: Inside::Office, tone: Tone::White, cover: Cover::Open, wide: 18, high: 16, deep: 15, frame: FRAME_SILVER, look: 0 };

    /// 部材の色で光る面の、面積と向きの合計
    fn glow(s: &Soup) -> (f64, DVec3) {
        s.idx.chunks_exact(3).filter(|t| s.mat[t[0] as usize] == BASE).map(|t| crate::soup::normal(&[0, 1, 2].map(|i| s.pos[t[i] as usize])) / 2.0).fold((0.0, DVec3::ZERO), |a, n| (a.0 + n.length(), a.1 + n))
    }

    #[test]
    fn lamps_hang_from_the_ceiling_and_stay_inside() {
        let (fine, rough) = UNIT.solid();
        for s in [&fine, &rough] {
            let (area, sum) = glow(s);
            assert!(area > 0.3 && sum.z < -0.99 * area, "照明が下を向いていない");
        }
        // 開口からはみ出すのは、下の水切りだけ
        assert!(fine.pos.iter().all(|p| (-0.031..1.831).contains(&p.x) && (-0.036..1.61).contains(&p.y) && (-0.026..1.601).contains(&p.z)));
    }

    #[test]
    fn dark_windows_and_shutters_never_glow() {
        for inside in [Inside::Office, Inside::Dining, Inside::Shop, Inside::Room, Inside::Stair] {
            for cover in [Cover::Open, Cover::Half, Cover::Shut] {
                assert_eq!(glow(&Unit { inside, cover, tone: Tone::None, ..UNIT }.solid().0).0, 0.0);
                assert!(glow(&Unit { inside, cover, ..UNIT }.solid().0).0 > 0.1);
            }
        }
        assert_eq!(glow(&Unit { form: Form::Shutter, tone: Tone::None, ..UNIT }.solid().0).0, 0.0);
    }

    #[test]
    fn drawn_curtains_are_dimmer_than_lamps() {
        let (open, shut) = (UNIT.ty(), Unit { cover: Cover::Shut, ..UNIT }.ty());
        assert!(open.name != shut.name && open.tint.unwrap()[1] > shut.tint.unwrap()[1] * 2);
    }
}
