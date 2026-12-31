//! 仕上げと内装、家具、周りの環境まで入った見本の建物。長さは mm。
//! 躯体だけの見本（frames.rs）を土台にして、外装や内装を重ねるものもある。

pub mod around;
pub mod frames;
mod chapel;
mod house;
mod library;
mod museum;
mod solid;
mod tower;
mod town;

use crate::build::{Builder, Template, corners};
use crate::doc::*;
use crate::roof;
use glam::{DVec2, DVec3};
use std::collections::HashMap;

/// 部材を名前で置くための型
pub struct Kit<'a, 'b> {
    pub b: &'b mut Builder<'a>,
    ty: &'b HashMap<String, Id>,
}

/// 開口の一覧で使う短い書き方。look は (枠の色, ガラスの種類)。
fn hole(at: f64, sill: f64, w: f64, h: f64, fill: Fill, look: (usize, usize)) -> Opening {
    Opening { at, sill, w, h, fill, flip: set_fitting_look(0, look.0, look.1) }
}

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

impl Kit<'_, '_> {
    pub fn id(&self, name: &str) -> Id {
        self.ty.get(name).copied().unwrap_or_else(|| panic!("見本の符号「{name}」がない"))
    }

    /// 部品を置く。angle は度で、0 のとき背面が +y を向く。
    fn put(&mut self, name: &str, x: f64, y: f64, z: f64, angle: f64) {
        let id = self.id(name);
        self.b.object(id, DVec3::new(x, y, z), angle);
    }

    /// 水平な長方形の板。z は上面の高さ。
    fn flat(&mut self, name: &str, a: DVec2, b: DVec2, z: f64) {
        let id = self.id(name);
        self.b.slab(id, a.min(b).extend(z), corners(a, b), DVec2::ZERO);
    }

    /// 穴のある水平な板
    fn plate(&mut self, name: &str, outline: &[DVec2], holes: &[Vec<DVec2>], z: f64) {
        let id = self.id(name);
        let at = self.b.point(outline[0].extend(z));
        let ring = |r: &[DVec2]| r.iter().map(|q| [(q.x * 10.0).round() / 10.0, (q.y * 10.0).round() / 10.0]).collect();
        self.b.add(id, Body::Slab { at, outline: ring(outline), holes: holes.iter().map(|h| ring(h)).collect(), slope: [0.0, 0.0] });
    }

    fn bar(&mut self, name: &str, a: DVec3, b: DVec3) {
        let id = self.id(name);
        self.b.member(id, a, b);
    }

    fn wall(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>) {
        let id = self.id(name);
        self.b.wall(id, a.extend(z.0), b, z.1, openings);
    }

    /// 柱や梁と取り合わない壁。基準線を壁の外へ離し、壁だけを元の位置に戻して描く。
    fn free(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>) {
        // 壁から基準線までの距離（mm）
        const AWAY: f64 = 260.0;
        let n = (b - a).normalize_or_zero().perp() * AWAY;
        self.shifted(name, a - n, b - n, z, openings, AWAY, 0.0, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn shifted(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>, offset: f64, bulge: f64, attach: bool) {
        let id = self.id(name);
        let (pa, pb, top) = (self.b.point(a.extend(z.0)), self.b.point(b.extend(z.0)), self.b.point(a.extend(z.1)));
        self.b.add(id, Body::Wall { a: pa, b: pb, top, offset, openings, bulge, attach, lean: 0.0 });
    }

    /// 輪郭（反時計回り）に沿って一周する壁。角は留めになる。開口の位置は、輪郭の角から測る。
    fn around(&mut self, name: &str, ring: &[DVec2], z: (f64, f64), openings: Vec<Vec<Opening>>, attach: bool) {
        // 壁から基準線までの距離（mm）
        const AWAY: f64 = 260.0;
        let out = roof::expand(ring, AWAY);
        let mut list = openings.into_iter();
        for i in 0..ring.len() {
            let mut holes = list.next().unwrap_or_default();
            // 角が直角なので、基準線は両端で AWAY だけ長い
            holes.iter_mut().for_each(|o| o.at += AWAY);
            self.shifted(name, out[i], out[(i + 1) % ring.len()], z, holes, AWAY, 0.0, attach);
        }
    }

    fn rail(&mut self, a: DVec2, b: DVec2, z: f64, style: u8) {
        let id = self.id("手すり");
        let (a, b) = (self.b.point(a.extend(z)), self.b.point(b.extend(z)));
        self.b.add(id, Body::Railing { a, b, bulge: 0.0, style });
    }

    /// カーテンウォール。u は方立の間隔、v は無目の間隔。
    fn glass(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), u: f64, v: f64) {
        let id = self.id(name);
        let (pa, pb, top) = (self.b.point(a.extend(z.0)), self.b.point(b.extend(z.0)), self.b.point(a.extend(z.1)));
        self.b.add(id, Body::Curtain { a: pa, b: pb, top, offset: 0.0, bulge: 0.0, u, v });
    }

    /// 構図を1つ、視点として保存する。eye は m、yaw と pitch は度。
    fn shot(&mut self, name: &str, eye: [f32; 3], yaw: f32, pitch: f32, set: impl FnOnce(&mut crate::render::Settings)) {
        let mut s = crate::render::Settings { samples: 128, clouds: 0.45, ..Default::default() };
        set(&mut s);
        let id = self.b.doc.new_id();
        let level = self.b.doc.data.sorted_levels().first().map_or(0, |l| l.0);
        self.b.items.push((id, Some(Item::Scenery(Scenery { name: name.into(), eye, yaw: yaw.to_radians(), pitch: pitch.to_radians(), hidden: 0, range: 0, level, shot: Some(s) }))));
    }

    fn room(&mut self, level: Id, name: &str, a: DVec2, b: DVec2, ceiling: f64) {
        let id = self.b.doc.new_id();
        let outline = corners(a, b).into_iter().map(Into::into).collect();
        self.b.items.push((id, Some(Item::Room(Room { level, name: name.into(), outline, ceiling, ..Room::default() }))));
    }
}

/// 見本でだけ使う符号。色を変えた仕上げ、大きさの違う部品など。
pub fn types() -> Vec<Type> {
    use Material::{Concrete as RC, Glass as GL, Panel as PN, Steel as ST, Timber as WD};
    use Role::*;
    let plate = |t: f64| Section::Plate { t };
    let rect = |b: f64, h: f64| Section::Rect { b, h };
    let t = |name: &str, role, material, section, finish: u8, inner: u8, tint: Option<[u8; 3]>| Type { name: name.into(), role, material, section, finish, inner, tint, ..Default::default() };
    let joint = |t: Type, x: f64, y: f64| Type { joint: [x, y], ..t };
    // 色か大きさを変えた部品
    let part = |name: &str, p: crate::parts::Part, size: Option<[f64; 3]>, tint: Option<[u8; 3]>| {
        let i = p.info();
        let [w, d, h] = size.unwrap_or(i.size);
        Type { name: name.into(), role: if matches!(i.group, 3 | 4) { Site } else { Object }, material: PN, section: Section::Block { w, d, h }, part: Some(p), tint, ..Default::default() }
    };
    use crate::parts::Part as P;
    vec![
        // 壁
        t("外壁 白い塗り壁", Wall, PN, plate(180.0), 13, 15, Some([236, 232, 222])),
        t("外壁 白い塗り壁 150", Wall, PN, plate(150.0), 13, 15, Some([236, 232, 222])),
        t("外壁 焼杉", Wall, WD, plate(180.0), 20, 15, None),
        t("間仕切り 大壁", Wall, PN, plate(130.0), 15, 15, None),
        t("間仕切り 壁紙仕上げ", Wall, PN, plate(100.0), 15, 15, None),
        joint(t("外壁 タイル", Wall, RC, plate(200.0), 8, 15, Some([148, 128, 112])), 227.0, 60.0),
        t("打放し壁", Wall, RC, plate(300.0), 2, 2, None),
        t("白い内壁", Wall, PN, plate(200.0), 1, 1, None),
        t("パラペット", Wall, RC, plate(180.0), 2, 2, None),
        joint(t("石積みの塀", Wall, RC, plate(350.0), 29, 29, Some([132, 126, 116])), 380.0, 0.0),
        joint(t("石の壁", Wall, RC, plate(220.0), 7, 7, Some([214, 202, 182])), 1200.0, 600.0),
        // 幾何カーネルで彫り出した立体
        joint(t("礼拝堂の壁", Wall, RC, plate(500.0), 2, 13, Some([214, 208, 198])), 2400.0, 300.0),
        joint(t("礼拝堂の屋根", Roof, RC, plate(300.0), 2, 19, Some([206, 200, 190])), 2400.0, 1200.0),
        joint(t("ヴォールト", Roof, RC, plate(220.0), 2, 2, Some([204, 200, 192])), 0.0, 4150.0),
        joint(t("ヴォールトの妻壁", Wall, RC, plate(220.0), 7, 7, Some([214, 202, 182])), 1200.0, 600.0),
        t("反射板", Ceiling, PN, plate(28.0), 1, 1, None),
        t("彫り込み窓のガラス", Curtain, GL, rect(12.0, 12.0), 0, 0, None),
        t("木の造作", Trim, WD, rect(60.0, 60.0), 4, 0, Some([150, 104, 66])),
        t("石の造作", Trim, RC, rect(900.0, 900.0), 7, 0, Some([222, 214, 200])),
        t("スパンドレル", Wall, PN, plate(40.0), 5, 5, Some([62, 72, 80])),
        t("ガラス間仕切り", Curtain, GL, rect(40.0, 60.0), 2, 0, None),
        t("CW 店先", Curtain, GL, rect(50.0, 120.0), 0, 0, None),
        t("CW 事務所", Curtain, GL, rect(50.0, 120.0), 2, 3, None),
        t("CW 高層", Curtain, GL, rect(60.0, 220.0), 2, 3, None),
        // 床と天井
        t("フロア オーク", Floor, PN, plate(15.0), 4, 0, Some([186, 142, 96])),
        t("フロア ウォールナット", Floor, PN, plate(15.0), 4, 0, Some([120, 80, 54])),
        t("畳敷き", Floor, PN, plate(15.0), 17, 0, None),
        joint(t("土間タイル", Floor, PN, plate(15.0), 8, 0, Some([96, 94, 90])), 600.0, 600.0),
        joint(t("白いタイル", Floor, PN, plate(15.0), 7, 0, Some([226, 224, 218])), 300.0, 300.0),
        t("石の床", Floor, PN, plate(20.0), 30, 0, Some([206, 198, 186])),
        t("石の床 段", Floor, PN, plate(160.0), 30, 0, Some([214, 206, 194])),
        joint(t("御影石の床", Floor, RC, plate(450.0), 31, 0, Some([150, 148, 146])), 900.0, 900.0),
        t("タイルカーペット", Floor, PN, plate(10.0), 18, 0, Some([92, 98, 106])),
        t("ラグ", Floor, PN, plate(14.0), 18, 0, Some([214, 204, 186])),
        t("事務所の床", Floor, RC, plate(150.0), 0, 0, None),
        t("天井 白", Ceiling, PN, plate(12.0), 15, 15, None),
        joint(t("天井 岩綿板", Ceiling, PN, plate(15.0), 21, 21, Some([236, 236, 232])), 600.0, 600.0),
        joint(t("天井 板張り", Ceiling, PN, plate(12.0), 19, 19, Some([190, 146, 98])), 105.0, 0.0),
        joint(t("大屋根", Roof, PN, plate(420.0), 1, 19, None), 105.0, 0.0),
        t("屋上の防水", Floor, PN, plate(20.0), 16, 0, Some([150, 154, 152])),
        t("屋上の緑", Site, PN, plate(120.0), 11, 0, None),
        // 線材
        t("木の階段", Stair, WD, plate(60.0), 4, 0, None),
        t("窓台・まぐさ", Stud, WD, rect(105.0, 105.0), 0, 0, None),
        t("打放し柱", Column, RC, rect(600.0, 600.0), 2, 0, Some([204, 200, 192])),
        t("白い見切り 細", Trim, ST, rect(60.0, 60.0), 2, 0, None),
        t("木の縦格子 外", Trim, WD, rect(50.0, 180.0), 4, 0, Some([158, 112, 72])),
        t("バルコニー柱", Column, WD, rect(120.0, 120.0), 20, 0, None),
        t("笠木", Trim, ST, rect(240.0, 40.0), 40, 0, Some([92, 96, 100])),
        t("木の縦格子", Trim, WD, rect(45.0, 90.0), 4, 0, Some([176, 128, 82])),
        t("鋼管柱 白", Column, ST, Section::Round { d: 220.0, t: 12.0 }, 1, 0, None),
        t("縁石", Trim, RC, rect(150.0, 160.0), 0, 0, None),
        t("白い見切り", Trim, ST, rect(60.0, 460.0), 1, 0, None),
        // 外構
        t("芝生", Site, PN, plate(150.0), 11, 0, Some([84, 102, 54])),
        t("車道", Site, RC, plate(100.0), 33, 0, Some([74, 75, 78])),
        joint(t("歩道", Site, RC, plate(120.0), 34, 0, Some([128, 124, 118])), 300.0, 100.0),
        joint(t("広場の石", Site, RC, plate(120.0), 31, 0, Some([126, 122, 116])), 900.0, 450.0),
        t("白線", Site, PN, plate(4.0), 1, 0, None),
        t("砂利 白", Site, RC, plate(60.0), 32, 0, Some([196, 190, 178])),
        t("水面", Site, PN, plate(60.0), 35, 0, None),
        // 部品
        part("乗用車 白", P::Car, None, Some([236, 236, 234])),
        part("乗用車 紺", P::Car, None, Some([34, 52, 92])),
        part("乗用車 赤", P::Car, None, Some([150, 28, 26])),
        part("ワゴン車 黒", P::Van, None, Some([32, 33, 36])),
        part("ワゴン車 白", P::Van, None, Some([230, 230, 226])),
        part("人物 白い服", P::Person, None, Some([226, 224, 216])),
        part("人物 歩く 茶", P::Walker, None, Some([128, 92, 62])),
        part("人物 歩く 緑", P::Walker, Some([560.0, 760.0, 1760.0]), Some([70, 92, 74])),
        part("人物 女性 赤", P::Woman, None, Some([164, 56, 52])),
        part("人物 女性 白", P::Woman, None, Some([232, 226, 214])),
        part("ソファ 生成り", P::Sofa, Some([2300.0, 900.0, 780.0]), Some([198, 188, 170])),
        part("ひとり掛け 茶革", P::Armchair, None, Some([134, 82, 50])),
        part("椅子 生成り", P::DiningChair, None, Some([204, 194, 174])),
        part("ベッド 青灰", P::DoubleBed, None, Some([104, 118, 132])),
        part("ベッド 生成り", P::Bed, None, Some([206, 196, 178])),
        part("座卓", P::Table, Some([1200.0, 750.0, 380.0]), Some([112, 74, 48])),
        part("食卓", P::Table, Some([1800.0, 850.0, 720.0]), None),
        part("カーテン 白 2.7m", P::Curtain, Some([2800.0, 120.0, 2250.0]), Some([236, 234, 228])),
        part("カーテン 白 1.8m", P::Curtain, Some([1900.0, 120.0, 2200.0]), Some([236, 234, 228])),
        part("絵画 大", P::Painting, Some([2200.0, 60.0, 1600.0]), None),
        part("絵画 縦", P::Painting, Some([900.0, 50.0, 1200.0]), None),
        part("絵画 小", P::Painting, Some([600.0, 40.0, 450.0]), None),
        part("彫刻 大", P::Sculpture, Some([1500.0, 1500.0, 3600.0]), Some([222, 218, 208])),
        part("受付カウンター", P::Counter, Some([4200.0, 800.0, 1050.0]), None),
        part("丸い机", P::Stool, Some([700.0, 700.0, 720.0]), Some([236, 234, 230])),
        part("大きな木", P::Tree, Some([6500.0, 6500.0, 9000.0]), None),
        part("街路樹", P::Tree, Some([3800.0, 3800.0, 6500.0]), None),
        part("生垣 低い", P::Hedge, Some([2400.0, 500.0, 900.0]), None),
        part("庇 玄関", P::Canopy, Some([2200.0, 1100.0, 260.0]), None),
        part("大庇", P::Canopy, Some([9000.0, 3200.0, 700.0]), None),
        part("棚 収納", P::Closet, Some([2400.0, 600.0, 2300.0]), None),
        part("照明パネル 大", P::Panel, Some([1500.0, 1500.0, 50.0]), None),
        part("会衆席", P::Pew, Some([2700.0, 560.0, 880.0]), Some([150, 104, 66])),
        part("球形ペンダント 小", P::Globe, Some([260.0, 260.0, 2700.0]), None),
        part("景石 大", P::Rock, Some([1900.0, 1300.0, 950.0]), Some([116, 112, 104])),
        part("鐘", P::Vase, Some([900.0, 900.0, 1500.0]), None),
        part("読書机", P::MeetingTable, Some([3200.0, 1100.0, 720.0]), None),
        part("ラウンジチェア 茶革", P::Lounge, None, Some([112, 66, 40])),
        part("街の建物 A", P::City, Some([18_000.0, 16_000.0, 32_000.0]), Some([196, 190, 180])),
        part("街の建物 B", P::City, Some([24_000.0, 18_000.0, 21_000.0]), Some([150, 126, 108])),
        part("街の建物 C", P::City, Some([15_000.0, 20_000.0, 45_000.0]), Some([172, 180, 186])),
        part("街の建物 D", P::City, Some([12_000.0, 14_000.0, 14_000.0]), Some([222, 216, 204])),
        part("街の建物 E", P::City, Some([20_000.0, 22_000.0, 58_000.0]), Some([128, 138, 146])),
    ]
}

/// 躯体の符号の見た目を、仕上げ付きの見本に合わせて直す
pub fn dress(t: Template, list: &mut [Type]) {
    for y in list {
        let n = y.name.as_str();
        match t {
            Template::Office if ["C1", "C2", "G1", "G2", "B1", "EW25", "W18", "S18"].contains(&n) => y.finish = 2,
            Template::HighRise if n.starts_with("SC") || n.starts_with("SG") || n.starts_with("SB") || n.starts_with("SV") => {
                (y.finish, y.tint) = (1, Some([206, 208, 210]));
            }
            // 平屋は、黒い板張りの外壁と、薄い金属の屋根にする
            Template::Home if n == "外壁 白い塗り壁 150" => (y.finish, y.tint) = (20, Some([52, 47, 43])),
            Template::Home | Template::Villa if n == "ウッドデッキ" => (y.finish, y.tint) = (4, Some([150, 110, 76])),
            Template::Spiral if n == "CW1 アルミ" => (y.finish, y.inner) = (2, 3),
            Template::Spiral if n == "C3 円柱" => y.finish = 1,
            Template::Spiral if n.starts_with("SG") || n.starts_with("SB") => (y.finish, y.tint) = (1, Some([206, 208, 210])),
            Template::Office | Template::HighRise | Template::Spiral if n == "手すり" => {}
            _ => {}
        }
    }
}

/// 見本の部材を作る
pub fn raise(t: Template, b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    match t {
        Template::Home => house::finish_home(&mut Kit { b, ty }, z),
        Template::Villa => house::villa(&mut Kit { b, ty }, z),
        Template::Office => {
            frames::concrete(b, ty, z);
            town::office(&mut Kit { b, ty }, z);
        }
        Template::HighRise => {
            frames::tower(b, ty, z);
            tower::high_rise(&mut Kit { b, ty }, z);
        }
        Template::Spiral => {
            frames::twisted(b, ty, z);
            tower::spiral(&mut Kit { b, ty }, z);
        }
        Template::Museum => museum::museum(&mut Kit { b, ty }, z),
        Template::Chapel => chapel::chapel(&mut Kit { b, ty }, z),
        Template::Library => library::library(&mut Kit { b, ty }, z),
        _ => {}
    }
}
