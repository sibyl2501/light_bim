//! 大きなビルの屋上：防水の区画、笠木、塔屋、設備、目隠し、清掃用のゴンドラ。長さは m。
//! 屋上に広場のある建物の、広場の部分は garden.rs で作る。
//!
//! 塔屋は、躯体のエレベーターと階段の真上に置く。設備の数は、延べ面積と用途から決める。
//! 設備の種類と位置は、実際の建物の調査によらない推定。
//! 主要な建物では、空中写真から読み取った配置（photo.rs）を使い、推定では置かない。

use crate::classic::lathe;
use crate::deck::{self, rings};
use crate::garden;
use crate::photo;
use crate::frame::{self, Body, Bones, Core, DEEP, SHAFT, WELL};
use crate::land::bounds;
use crate::night::{Glow, Night};
use crate::common::Set;
use crate::plan::Use;
use crate::site::{Body3, METAL, Yard, center, coat as coat_of, mm, part, plain, snap};
use crate::soup::{Soup, normal};
use crate::street::pick;
use crate::wheel::WHEEL;
use light_bim::asset::{Asset, Content};
use light_bim::doc::*;
use light_bim::geometry::{BASE, DARK, FRAME_SILVER, GALV, STONE, WHITE};
use light_bim::parts::Part;
use light_bim::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};

/// 冷却塔を置く、延べ面積の下限（m²）。これより小さい建物は、室外機で冷やすものとする。
const CENTRAL: f64 = 12_000.0;

/// 屋上を作るのに要る、外壁の側の情報
pub struct Site<'a> {
    name: &'a str,
    wall: Type,
    /// 空中写真から読んだ屋上の色。写真がない街と、配置まで読み取った建物では None。
    tint: Option<[u8; 3]>,
    seed: usize,
    /// 外壁の側でパラペットまで作ってある屋根の、上端の高さ
    raised: Vec<f64>,
    /// 平らな床を張らない範囲：傾いた屋根、観覧車やヘリポートのある所
    keep: Vec<Region>,
    /// 床を張ってよいほど緩く傾いた屋根の面
    slant: Vec<Vec<DVec3>>,
}

impl<'a> Site<'a> {
    /// tint は、空中写真から読んだ屋上の色
    pub fn of(set: &Set<'a>, tint: Option<[u8; 3]>) -> Site<'a> {
        let (mut raised, mut keep, mut slant) = (vec![], vec![], vec![]);
        for p in &set.of {
            match &p.body {
                Body3::Raised(_, z) => raised.push(z.1),
                Body3::Faces(f) => {
                    slant.extend(f.iter().filter(|f| (0.985..0.9999).contains(&normal(&f.rings[0]).normalize_or_zero().z)).map(|f| f.rings[0].clone()));
                    let tilted = f.iter().filter(|f| (0.05..0.985).contains(&normal(&f.rings[0]).normalize_or_zero().z));
                    keep.extend(tilted.map(|f| mm(&f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>())));
                }
                Body3::Brick(_) => {}
            }
        }
        let round = |x: f64, y: f64, r: f64| -> region::Ring { (0..24).map(|i| ((dvec2(x, y) + DVec2::from_angle(i as f64 / 24.0 * TAU) * r) * 1000.0).into()).collect() };
        let name = set.main.name.as_str();
        if name.contains("HEP FIVE") {
            let (c, d) = (WHEEL.c.truncate(), WHEEL.d);
            keep.push([(-37.0, -5.6), (37.0, -5.6), (37.0, 5.6), (-37.0, 5.6)].map(|q| ((c + d.rotate(q.into())) * 1000.0).into()).to_vec());
        } else if name.contains("弁護士会館") {
            keep.push(round(235.6, 113.3, 9.6));
        } else if name.contains("取引所") {
            keep.push(round(319.6, -231.4, 18.6));
        }
        Site { name, wall: coat_of(&set.main.skin), tint, seed: set.seed, raised, keep: region::union(&keep), slant }
    }
}

/// 建物の向きに合わせた座標の長方形
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub c: DVec2,
    pub h: DVec2,
}

impl Rect {
    pub fn meets(&self, o: &Rect, gap: f64) -> bool {
        let d = (self.c - o.c).abs() - self.h - o.h;
        d.max_element() < gap
    }
}

/// 置く設備。大きさは、幅、奥行き、高さ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    /// 冷却塔。上のファンで、横から入った空気を抜く。
    Tower,
    /// 外気を取り入れる空調機
    Air,
    /// 空冷のチラー
    Chiller,
    /// 排気ファン
    Fan,
    /// 非常用の発電機と煙突
    Engine,
    /// 外壁の清掃用のゴンドラを吊るクレーン
    Crane,
    /// 避雷針と通信用のアンテナ
    Mast,
    /// 小さいビルの排気ファンと、上へ曲げた短いダクト
    Blower,
}

impl Unit {
    pub fn size(self) -> DVec3 {
        match self {
            Unit::Tower => dvec3(4.0, 5.6, 4.4),
            Unit::Air => dvec3(6.0, 2.4, 2.7),
            Unit::Chiller => dvec3(3.0, 1.1, 2.4),
            Unit::Fan => dvec3(1.5, 2.6, 2.0),
            Unit::Engine => dvec3(8.0, 3.0, 3.6),
            Unit::Crane => dvec3(11.0, 2.4, 4.0),
            Unit::Mast => dvec3(1.2, 1.2, 9.0),
            Unit::Blower => dvec3(0.9, 1.5, 1.5),
        }
    }

    fn ty(self) -> Type {
        let (name, tint) = match self {
            Unit::Tower => ("冷却塔", [206, 208, 204]),
            Unit::Air => ("空調機", [196, 198, 196]),
            Unit::Chiller => ("空冷チラー", [214, 214, 208]),
            Unit::Fan => ("排気ファン", [176, 180, 182]),
            Unit::Engine => ("非常用発電機", [188, 190, 184]),
            Unit::Crane => ("清掃用ゴンドラ", [206, 206, 200]),
            Unit::Mast => ("避雷針とアンテナ", [190, 192, 194]),
            Unit::Blower => ("小型の排気ファン", [176, 180, 182]),
        };
        plain(&format!("屋上設備 {name}"), Role::Object, Material::Steel, 1, tint, METAL)
    }

    /// 細かい形と、画面で遠くから見るときの粗い形。原点は、床の中心。
    fn solid(self) -> (Soup, Soup) {
        let (h, tall) = (self.size().truncate() / 2.0, self.size().z);
        let (mut m, mut rough) = (Soup::default(), Soup::default());
        cube(&mut rough, [-h.x, -h.y, 0.0], [h.x, h.y, tall], BASE);
        match self {
            Unit::Tower => tower(&mut m, h),
            Unit::Air => air(&mut m, h),
            Unit::Chiller => {
                feet(&mut m, h, 0.2);
                cube(&mut m, [-h.x, -h.y, 0.2], [h.x, h.y, 2.2], BASE);
                for y in [-1.0, 1.0] {
                    louver(&mut m, dvec3(0.0, y * h.y, 0.9), DVec2::X * -y, (-h.x + 0.1, h.x - 0.1), 1.2);
                }
                for x in [-0.75, 0.75] {
                    fan(&mut m, dvec3(x, 0.0, 2.2), 0.45, 0.2);
                }
            }
            Unit::Fan => {
                feet(&mut m, h, 0.25);
                cube(&mut m, [-h.x, -h.y, 0.25], [h.x, 0.1, 1.75], BASE);
                cube(&mut m, [-0.3, -h.y - 0.2, 0.6], [0.3, -h.y, 1.1], DARK);
                // 斜めに切った吐出し口
                cube(&mut m, [-0.5, 0.1, 0.7], [0.5, h.y, 1.7], GALV);
                cube(&mut m, [-0.45, h.y, 0.78], [0.45, h.y + 0.02, 1.62], DARK);
                cube(&mut m, [-0.55, h.y - 0.1, 1.7], [0.55, h.y + 0.45, 1.76], GALV);
            }
            Unit::Engine => {
                feet(&mut m, h, 0.3);
                cube(&mut m, [-h.x, -h.y, 0.3], [h.x, h.y, 3.2], BASE);
                for y in [-1.0, 1.0] {
                    louver(&mut m, dvec3(2.0, y * h.y, 0.9), DVec2::X * -y, (-1.4, 1.4), 1.7);
                    cube(&mut m, [-2.4, (y * h.y).min(y * (h.y + 0.03)), 0.35], [-1.4, (y * h.y).max(y * (h.y + 0.03)), 2.4], WHITE);
                }
                m.append(moved(&stack(0.32, 3.4), dvec3(-2.9, 0.0, 3.2)));
                cube(&mut m, [-1.9, -0.5, 3.2], [1.6, 0.5, 3.9], GALV);
            }
            Unit::Crane => crane(&mut m, h),
            Unit::Blower => {
                feet(&mut m, h, 0.15);
                cube(&mut m, [-h.x, -h.y, 0.15], [h.x, 0.1, 0.95], BASE);
                louver(&mut m, dvec3(0.0, -h.y, 0.3), DVec2::X, (-0.35, 0.35), 0.5);
                cube(&mut m, [-0.25, 0.1, 0.35], [0.25, 0.7, 0.8], GALV);
                cube(&mut m, [-0.25, 0.3, 0.8], [0.25, 0.7, 1.4], GALV);
                cube(&mut m, [-0.32, 0.23, 1.4], [0.32, h.y, 1.46], DARK);
            }
            Unit::Mast => {
                cube(&mut m, [-0.5, -0.5, 0.0], [0.5, 0.5, 0.3], STONE);
                m.column(dvec3(0.0, 0.0, 0.3), 0.07, 5.2, GALV);
                m.column(dvec3(0.0, 0.0, 5.5), 0.025, 3.5, FRAME_SILVER);
                for i in 0..3 {
                    let d = DVec2::from_angle(i as f64 / 3.0 * TAU);
                    tube(&mut m, (d * 0.55).extend(0.3), dvec3(0.0, 0.0, 2.6), 0.025, GALV);
                    m.block((d * 0.32).extend(0.0), d, dvec3(-0.06, -0.14, 3.4), dvec3(0.06, 0.14, 4.9), WHITE);
                    tube(&mut m, dvec3(0.0, 0.0, 4.1), (d * 0.3).extend(4.1), 0.02, GALV);
                }
                rough = Soup::default();
                cube(&mut rough, [-0.08, -0.08, 0.0], [0.08, 0.08, 6.5], BASE);
            }
        }
        (m, rough)
    }
}

/// 冷却塔：水槽、両側の羽板、上のファン、はしごと手すり。h は幅と奥行きの半分（m）。
fn tower(m: &mut Soup, h: DVec2) {
    feet(m, h, 0.45);
    // 水槽と、両脇の壁、上の床
    cube(m, [-h.x, -h.y, 0.45], [h.x, h.y, 0.95], BASE);
    cube(m, [-h.x + 0.35, -h.y + 0.02, 0.95], [h.x - 0.35, h.y - 0.02, 3.5], DARK);
    for y in [-1.0, 1.0] {
        cube(m, [-h.x, (y * h.y).min(y * (h.y - 0.08)), 0.95], [h.x, (y * h.y).max(y * (h.y - 0.08)), 3.5], BASE);
    }
    cube(m, [-h.x, -h.y, 3.5], [h.x, h.y, 3.75], BASE);
    // 空気を取り入れる羽板
    for x in [-1.0, 1.0] {
        for k in 0..9 {
            let z = 1.02 + k as f64 * 0.275;
            cube(m, [(x * h.x).min(x * (h.x - 0.3)), -h.y + 0.08, z], [(x * h.x).max(x * (h.x - 0.3)), h.y - 0.08, z + 0.05], GALV);
        }
        cube(m, [(x * h.x).min(x * (h.x - 0.1)), -0.06, 0.95], [(x * h.x).max(x * (h.x - 0.1)), 0.06, 3.5], BASE);
    }
    fan(m, dvec3(0.0, 0.0, 3.75), 1.45, 0.65);
    ladder(m, dvec3(1.0, -h.y - 0.05, 0.0), DVec2::X, 4.4);
    rail(m, &[dvec2(-h.x, -h.y), dvec2(h.x, -h.y), dvec2(h.x, h.y), dvec2(-h.x, h.y)], 3.75, 0.9, true, GALV);
}

/// 空調機：継ぎ目と点検扉のある箱と、端の外気の取入れ口
fn air(m: &mut Soup, h: DVec2) {
    feet(m, h, 0.3);
    cube(m, [-h.x, -h.y, 0.3], [h.x, h.y, 2.55], BASE);
    cube(m, [-h.x - 0.05, -h.y - 0.05, 2.55], [h.x + 0.05, h.y + 0.05, 2.62], BASE);
    // 板の継ぎ目と点検扉
    for k in 1..5 {
        let x = -h.x + k as f64 * 1.2;
        cube(m, [x - 0.02, -h.y - 0.012, 0.3], [x + 0.02, h.y + 0.012, 2.55], GALV);
    }
    for x in [-1.8, 0.6] {
        cube(m, [x - 0.4, -h.y - 0.03, 0.5], [x + 0.4, -h.y, 2.2], WHITE);
        cube(m, [x + 0.25, -h.y - 0.08, 1.2], [x + 0.3, -h.y - 0.03, 1.5], DARK);
    }
    // 端の外気の取入れ口
    louver(m, dvec3(h.x, 0.0, 0.7), DVec2::Y, (-0.9, 0.9), 1.6);
    cube(m, [h.x, -1.0, 2.35], [h.x + 0.7, 1.0, 2.45], GALV);
}

/// 外壁の清掃用のゴンドラ
fn crane(m: &mut Soup, h: DVec2) {
    // 走行台、旋回する柱、止めてある腕、吊り下げるかご
    cube(m, [-1.3, -0.9, 0.25], [1.3, 0.9, 0.95], BASE);
    for (x, y) in [(-1.0, -0.75), (1.0, -0.75), (-1.0, 0.75), (1.0, 0.75)] {
        cube(m, [x - 0.22, y - 0.1, 0.16], [x + 0.22, y + 0.1, 0.4], DARK);
    }
    cube(m, [-0.9, -0.7, 0.95], [0.5, 0.7, 2.1], BASE);
    cube(m, [-0.95, -0.72, 1.3], [-0.9, 0.72, 1.9], DARK);
    m.column(dvec3(0.0, 0.0, 2.1), 0.32, 1.1, BASE);
    cube(m, [-1.8, -0.28, 3.1], [4.4, 0.28, 3.65], BASE);
    cube(m, [4.4, -0.2, 3.16], [h.x, 0.2, 3.56], GALV);
    cube(m, [-2.4, -0.45, 2.85], [-1.5, 0.45, 3.75], DARK);
    cube(m, [h.x - 0.25, -0.9, 3.4], [h.x - 0.05, 0.9, 3.55], BASE);
    // かごは、腕の先の下の床に置いておく
    let (x0, x1) = (h.x - 2.8, h.x - 0.1);
    cube(m, [x0, -0.4, 0.15], [x1, 0.4, 0.25], GALV);
    cube(m, [x0, -0.4, 0.25], [x1, -0.36, 1.2], FRAME_SILVER);
    cube(m, [x0, 0.36, 0.25], [x1, 0.4, 1.2], FRAME_SILVER);
    for x in [x0 + 0.2, x1 - 0.2] {
        cube(m, [x - 0.012, -0.012, 0.25], [x + 0.012, 0.012, 3.4], DARK);
    }
}

/// 直方体。lo と hi は、対角の頂点の位置（m）。
fn cube(m: &mut Soup, lo: [f64; 3], hi: [f64; 3], mat: u8) {
    m.block(DVec3::ZERO, DVec2::X, lo.into(), hi.into(), mat);
}

/// 設備を載せる3本の台。z は台の高さ（m）。
fn feet(m: &mut Soup, h: DVec2, z: f64) {
    for x in [-h.x + 0.2, 0.0, h.x - 0.2] {
        cube(m, [x - 0.12, -h.y + 0.1, 0.0], [x + 0.12, h.y - 0.1, z], STONE);
    }
}

fn moved(s: &Soup, by: DVec3) -> Soup {
    Soup { pos: s.pos.iter().map(|p| *p + by).collect(), ..s.clone() }
}

/// 上に抜ける煙突。口の中は暗くする。
fn stack(r: f64, tall: f64) -> Soup {
    let mut m = Soup::default();
    m.column(DVec3::ZERO, r, tall, GALV);
    m.column(DVec3::Z * tall, r * 0.85, 0.01, DARK);
    m
}

/// 上向きのファン：筒、暗い中、羽根、金網の代わりの十字の桟
fn fan(m: &mut Soup, c: DVec3, r: f64, tall: f64) {
    m.column(c, r, tall, GALV);
    m.column(c + DVec3::Z * tall, r * 0.92, 0.012, DARK);
    for i in 0..5 {
        m.block(c, DVec2::from_angle(i as f64 / 5.0 * TAU), dvec3(0.1, -r * 0.13, tall + 0.012), dvec3(r * 0.88, r * 0.13, tall + 0.03), WHITE);
    }
    for i in 0..4 {
        m.block(c, DVec2::from_angle(i as f64 / 8.0 * TAU), dvec3(-r, -0.02, tall + 0.05), dvec3(r, 0.02, tall + 0.08), GALV);
    }
}

/// 壁に付ける横桟の換気口。c は壁の上の点、u は壁に沿う向き（外は右側）、x は u の向きの範囲。
fn louver(m: &mut Soup, c: DVec3, u: DVec2, x: (f64, f64), tall: f64) {
    m.block(c, u, dvec3(x.0, -0.03, 0.0), dvec3(x.1, 0.0, tall), DARK);
    let n = (tall / 0.2).round().max(2.0);
    for k in 0..n as usize {
        let z = tall * k as f64 / n;
        m.block(c, u, dvec3(x.0, -0.1, z), dvec3(x.1, -0.03, z + 0.06), GALV);
    }
    for x in [x.0, x.1 - 0.06] {
        m.block(c, u, dvec3(x, -0.11, 0.0), dvec3(x + 0.06, 0.0, tall), GALV);
    }
}

/// 壁に付けたはしご。c は壁の足元の点、u は壁に沿う向き（外は右側）。
fn ladder(m: &mut Soup, c: DVec3, u: DVec2, tall: f64) {
    for x in [-0.23, 0.19] {
        m.block(c, u, dvec3(x, -0.2, 0.2), dvec3(x + 0.04, -0.15, tall + 0.9), GALV);
    }
    for k in 0..(tall / 0.35) as usize {
        let z = 0.4 + k as f64 * 0.35;
        m.block(c, u, dvec3(-0.2, -0.19, z), dvec3(0.2, -0.16, z + 0.03), GALV);
    }
}

/// 2段の手すり。round なら、最後の点から最初の点へも続ける。
fn rail(m: &mut Soup, line: &[DVec2], z: f64, tall: f64, round: bool, mat: u8) {
    let n = line.len();
    for i in 0..if round { n } else { n - 1 } {
        let (a, b) = (line[i], line[(i + 1) % n]);
        let (u, l) = ((b - a).normalize_or_zero(), a.distance(b));
        for k in [0.5, 1.0] {
            m.block(a.extend(z), u, dvec3(0.0, -0.02, tall * k - 0.04), dvec3(l, 0.02, tall * k), mat);
        }
        let posts = (l / 1.6).ceil().max(1.0);
        for k in 0..posts as usize {
            let x = l * k as f64 / posts;
            m.block(a.extend(z), u, dvec3(x - 0.02, -0.02, 0.0), dvec3(x + 0.02, 0.02, tall), mat);
        }
    }
}

/// a から b への管。端の面は作らない。
pub fn tube(m: &mut Soup, a: DVec3, b: DVec3, r: f64, mat: u8) {
    const N: usize = 8;
    let d = (b - a).normalize_or_zero();
    let u = if d.z.abs() > 0.9 { DVec3::X } else { DVec3::Z.cross(d).normalize_or_zero() };
    let (u, v) = (u, d.cross(u));
    let at = |i: usize| { let t = i as f64 / N as f64 * TAU; (u * t.cos() + v * t.sin()) * r };
    for i in 0..N {
        m.face(&[vec![a + at(i), a + at(i + 1), b + at(i + 1), b + at(i)]], mat);
    }
}

/// 外から見える、同じ高さの屋根の範囲と、床の高さ（m）、それより高い部分
pub struct Roof {
    pub open: Vec<Region>,
    pub z: f64,
    pub above: Vec<Region>,
}

/// 建物の屋根を、高い順に並べる。高い部分に隠れる範囲と、keep の範囲は除く。
fn roofs(b: &Body, keep: &[Region]) -> Vec<Roof> {
    let mut list: Vec<_> = b.prisms.iter().collect();
    list.sort_by(|a, b| b.z.1.total_cmp(&a.z.1));
    let (mut out, mut above): (Vec<Roof>, Vec<Region>) = (vec![], vec![]);
    let mut i = 0;
    while i < list.len() {
        let top = list[i].z.1;
        let n = list[i..].iter().take_while(|p| top - p.z.1 < 400.0).count();
        // 屋根の面どうしの細いすき間をふさぐ
        let same = region::grow(&region::grow(&region::union(&list[i..i + n].iter().map(|p| p.ring.clone()).collect::<Vec<_>>()), 150.0), -150.0);
        let open: Vec<Region> = region::minus(&region::minus(&same, &above), keep).into_iter().filter(|r| r.area() > 40e6).collect();
        out.push(Roof { open, z: top / 1000.0 - crate::shell::PARAPET.1, above: above.clone() });
        // 穴を残してまとめる。高い部分に囲まれた、一段低い屋根も見えるため。
        above.extend(same);
        above = region::grow(&above, 0.0);
        i += n;
    }
    out
}

/// 屋根1面の上で、物を置く場所を探す
struct Field<'a> {
    a: DVec2,
    /// 物を置ける範囲（mm）
    room: &'a [Region],
    /// 配管やダクトを通せない範囲（mm）
    keep: &'a [Region],
    used: Vec<Rect>,
}

impl Field<'_> {
    fn world(&self, p: DVec2) -> DVec2 {
        self.a * p.x + self.a.perp() * p.y
    }

    fn local(&self, p: DVec2) -> DVec2 {
        dvec2(p.dot(self.a), p.dot(self.a.perp()))
    }

    /// a から b まで、keep の範囲を横切らずに渡せるか
    fn open(&self, a: DVec2, b: DVec2) -> bool {
        let n = (a.distance(b) / 0.8).ceil().max(1.0);
        (0..=n as usize).all(|i| !frame::within(self.world(a.lerp(b, i as f64 / n)) * 1000.0, self.keep))
    }

    fn fits(&self, r: &Rect, gap: f64) -> bool {
        const T: [f64; 5] = [-1.0, -0.5, 0.0, 0.5, 1.0];
        !self.used.iter().any(|u| r.meets(u, gap)) && T.iter().all(|x| T.iter().all(|y| frame::within(self.world(r.c + r.h * dvec2(*x, *y)) * 1000.0, self.room)))
    }

    /// near にいちばん近い、大きさ size の空き。向きは2通りを試す。
    fn find(&mut self, size: DVec2, near: DVec2, gap: f64) -> Option<(Rect, bool)> {
        let (lo, hi) = bounds(self.room.iter().flat_map(|r| region::points(&r.outline)).map(|p| self.local(p / 1000.0)));
        let n = ((hi - lo) / 1.2).ceil();
        let mut best: Option<(f64, Rect, bool)> = None;
        for turn in [false, true] {
            let h = if turn { dvec2(size.y, size.x) } else { size } / 2.0;
            for i in 0..=n.x as usize {
                for j in 0..=n.y as usize {
                    let r = Rect { c: lo + dvec2(i as f64, j as f64) * 1.2, h };
                    let far = r.c.distance(near) + if turn { 2.0 } else { 0.0 };
                    if best.as_ref().is_none_or(|b| far < b.0) && self.fits(&r, gap) {
                        best = Some((far, r, turn));
                    }
                }
            }
        }
        let (_, r, turn) = best?;
        self.used.push(r);
        Some((r, turn))
    }
}

/// 種類ごとに集めた立体
#[derive(Default)]
pub struct Parts {
    house: Soup,
    slab: Soup,
    joint: Soup,
    coat: Soup,
    trim: Soup,
    metal: Soup,
    screen: Soup,
    pipe: Soup,
    duct: Soup,
    rail: Soup,
    deck: Soup,
    mark: Soup,
    wall: Soup,
    /// 色を指定した床や箱
    tints: Vec<([u8; 3], Soup)>,
    /// 床の色。なければ、保護コンクリートの色。
    base: Option<[u8; 3]>,
}

impl Parts {
    pub fn tint(&mut self, t: [u8; 3]) -> &mut Soup {
        let i = self.tints.iter().position(|q| q.0 == t).unwrap_or_else(|| {
            self.tints.push((t, Soup::default()));
            self.tints.len() - 1
        });
        &mut self.tints[i].1
    }
}

/// ヘリポートの標示の文字
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    H,
    R,
}

/// ヘリポートや緊急救助用スペースの床
#[derive(Clone, Copy)]
pub struct Pad {
    pub size: DVec2,
    /// 屋根から床の上面までの高さ
    pub top: f64,
    pub tint: [u8; 3],
    pub round: bool,
    pub sign: Sign,
}

/// 屋上を作る。同じ設備は立体を1つだけ作り、使い回す。
#[derive(Default)]
pub struct Maker {
    made: HashMap<Unit, (Id, Id, DVec3)>,
    pub roofs: usize,
    pub units: usize,
    /// 今作っている建物で、設備を置いた位置と、塔屋などのある範囲
    at: Vec<DVec3>,
    taken: Vec<(f64, Vec<DVec2>)>,
}

/// 屋上を作った後に残った、何も置いていない面
pub struct Bare {
    pub roofs: Vec<crate::gml::Rings>,
    /// 物を置けない範囲と、その屋根の高さ
    pub taken: Vec<(f64, Vec<DVec2>)>,
    /// 建物のどこかに、すでに物を置いたか
    pub placed: bool,
}

impl Maker {
    pub fn put(&mut self, s: &mut Yard, u: Unit, at: DVec3, turn: f64) {
        let (ty, shape, mid) = *self.made.entry(u).or_insert_with(|| {
            let ty = s.ty(u.ty());
            let (fine, rough) = u.solid();
            let (mid, mut shape) = fine.shape(0.0).expect("設備には必ず面がある");
            shape.coarse = Some(rough.around(mid));
            let id = s.b.doc.new_id();
            s.b.items.push((id, Some(Item::Asset(Asset { name: "屋上設備".into(), content: Content::Shape(shape.into()) }))));
            (ty, id, mid)
        });
        self.units += 1;
        self.at.push(at);
        let at = s.b.point(((at + DVec2::from_angle(turn).rotate(mid.truncate()).extend(mid.z)) * 1000.0).round());
        s.b.add(ty, light_bim::doc::Body::Mesh { at, angle: snap(turn.to_degrees(), 0.01), flip: false, shape, cuts: vec![] });
    }

    /// 1棟の屋上。躯体の作れない建物では、bones がない。設備を置けなかった面を返す。
    pub fn build(&mut self, s: &mut Yard, night: &mut Night, site: &Site, b: &Body, bones: Option<&Bones>) -> Bare {
        (self.at, self.taken) = (vec![], vec![]);
        let list = self.lay(s, night, site, b, bones);
        let empty = |r: &Region, z: f64| !self.at.iter().any(|q| (q.z - z).abs() < 0.6 && r.contains(q.truncate() * 1000.0));
        // 屋上の縁の通路を空ける。狭い屋根では空けない。
        let inner = |r: &Region| {
            let less = region::grow(std::slice::from_ref(r), -2000.0);
            if less.iter().map(Region::area).sum::<f64>() > 40e6 { less } else { region::grow(std::slice::from_ref(r), -500.0) }
        };
        let roofs = list.iter().flat_map(|(z, r)| r.iter().filter(|r| empty(r, *z)).flat_map(inner).map(|r| crate::gear::lift(&r, z + 0.05)).collect::<Vec<_>>()).collect();
        Bare { roofs, taken: std::mem::take(&mut self.taken), placed: !self.at.is_empty() || photo::find(site.name, b).is_some() }
    }

    /// 屋上を作り、広場と、写真で読み取った面と、玄関のひさしを除いた屋根を返す
    fn lay(&mut self, s: &mut Yard, night: &mut Night, site: &Site, b: &Body, bones: Option<&Bones>) -> Vec<(f64, Vec<Region>)> {
        let cores = bones.map_or(&[][..], |b| &b.cores);
        let gross = frame::plates(b).iter().map(|r| frame::area(r)).sum::<f64>();
        // ガラスの屋根の所にも、床を張らない
        let a = DVec2::from_angle(b.angle);
        let mut keep = site.keep.clone();
        keep.extend(b.voids.iter().filter(|v| v.sky).map(|v| {
            let ring = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|q| (v.at + a.rotate((v.size + 600.0) * DVec2::from(q))).into());
            Region { outline: ring.to_vec(), holes: vec![] }
        }));
        let list = roofs(b, &keep);
        let high = list.iter().map(|r| r.z).fold(f64::MIN, f64::max);
        let foot = b.floors[0] / 1000.0;
        let size = |r: &Roof| r.open.iter().map(Region::area).sum::<f64>();
        let Some(main) = (0..list.len()).filter(|i| list[*i].z > high - 18.0).max_by(|i, j| size(&list[*i]).total_cmp(&size(&list[*j]))) else { return vec![] };
        let mut p = Parts::default();
        let survey = photo::find(site.name, b);
        p.base = survey.and_then(|v| v.floor).or(site.tint);
        let mut laid = survey.map(|v| photo::lay(self, s, night, &mut p, &list, b, &site.slant, v));
        for (i, r) in list.iter().enumerate().filter(|(_, r)| size(r) > 60e6) {
            self.roofs += 1;
            let garden = garden::find(site.name, r.z - foot);
            // 外壁の側でパラペットを作っていなければ、ここで加える
            rim(&mut p, r, &keep, !site.raised.iter().any(|t| (t - r.z - crate::shell::PARAPET.1).abs() < 0.45));
            // 目地のない防水にするか。写真の色があれば色で決め、なければ、小さい建物の一部だけをそうする。
            let paint = survey.is_none() && site.tint.map_or(gross < CENTRAL && pick(site.seed, 720) < 0.5, |t| !crate::aerial::paved(t));
            if i < main {
                // 塔屋の上や、頂部の狭い段
                floor(&mut p, &r.open, r.z, b.angle, paint);
                continue;
            }
            if i == main {
                floor(&mut p, &r.open, r.z, b.angle, paint);
                self.top(s, night, &mut p, r, &list[..main], &keep, b, cores, gross, laid.as_mut().map(|l| std::mem::take(&mut l.used)));
                continue;
            }
            // 広場にしない残りは、ほかの低層部の屋根と同じにする
            let rest = garden.and_then(|g| garden::build(s, night, r, b.angle, g)).unwrap_or_else(|| r.open.clone());
            floor(&mut p, &rest, r.z, b.angle, paint);
            // 玄関のひさしのような低い屋根には、設備を置かない
            if r.z - foot > 6.0 && !laid.as_ref().is_some_and(|l| l.roofs.contains(&i)) {
                self.low(s, &mut p, &rest, r.z, b);
            }
        }
        let Parts { house, slab, joint, coat, trim, metal, screen, pipe, duct, rail, deck, mark, wall: edge, tints, .. } = p;
        use Material::{Concrete as RC, Steel as ST};
        for (t, m) in [
            (plain("屋上 塔屋", Role::Wall, RC, 14, [196, 194, 188], METAL), &house),
            (plain("屋上 保護コンクリート", Role::Roof, RC, 14, [150, 150, 146], METAL), &slab),
            (plain("屋上 伸縮目地と排水溝", Role::Roof, RC, 14, [92, 94, 94], METAL), &joint),
            (plain("屋上 塗膜防水", Role::Roof, RC, 14, [126, 138, 134], METAL), &coat),
            (plain("屋上 笠木", Role::Trim, ST, 6, [176, 178, 178], METAL), &trim),
            (plain("屋上 鋼材", Role::Beam, ST, 40, [150, 154, 156], METAL), &metal),
            (plain("屋上 目隠しルーバー", Role::Wall, ST, 6, [176, 180, 182], METAL), &screen),
            (plain("屋上 冷却水の配管", Role::Pipe, ST, 40, [172, 176, 178], METAL), &pipe),
            (plain("屋上 ダクト", Role::Pipe, ST, 40, [172, 176, 178], METAL), &duct),
            (plain("屋上 手すりと点検歩廊", Role::Railing, ST, 40, [150, 154, 156], METAL), &rail),
            (plain("屋上 緊急救助用スペースの床", Role::Floor, ST, 14, [74, 104, 86], METAL), &deck),
            (plain("屋上 標示", Role::Roof, ST, 1, [226, 186, 48], METAL), &mark),
        ] {
            let id = s.ty(t);
            s.lump(id, m, b.angle);
        }
        for (t, m) in &tints {
            let id = s.ty(plain(&format!("屋上 仕上げ {:02x}{:02x}{:02x}", t[0], t[1], t[2]), Role::Roof, RC, 14, *t, METAL));
            s.lump(id, m, b.angle);
        }
        let id = s.ty(site.wall.clone());
        s.lump(id, &edge, b.angle);
        if survey.is_some() {
            return vec![];
        }
        let keep = |(i, r): &(usize, Roof)| garden::find(site.name, r.z - foot).is_none() && (*i <= main || r.z - foot > 6.0);
        list.into_iter().enumerate().filter(keep).map(|(_, r)| (r.z, r.open)).collect()
    }

    /// いちばん上の屋根：塔屋、設備置場、配管、ゴンドラ、緊急救助用スペース。
    /// seen は、空中写真から読み取って、すでに物を置いた範囲。
    #[allow(clippy::too_many_arguments)]
    fn top(&mut self, s: &mut Yard, night: &mut Night, p: &mut Parts, roof: &Roof, higher: &[Roof], keep: &[Region], b: &Body, cores: &[(Core, usize, f64)], gross: f64, seen: Option<Vec<Rect>>) {
        let (z, a) = (roof.z, DVec2::from_angle(b.angle));
        let tall = z - b.floors[0] / 1000.0;
        // 外周はゴンドラのレールと通路にする
        let track = tall > 60.0 && roof.open.iter().map(Region::area).sum::<f64>() > 900e6;
        let inner = region::grow(&roof.open, if track { -4600.0 } else { -2000.0 });
        let known = seen.is_some();
        let mut f = Field { a, room: &inner, keep, used: seen.unwrap_or_default() };
        // 元のデータにある塔屋は、よけて置く。hut は、その高さ。
        let mut hut: f64 = 0.0;
        for r in region::meet(&roof.above, &roof.open.iter().map(|r| Region { outline: r.outline.clone(), holes: vec![] }).collect::<Vec<_>>()) {
            let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|q| f.local(q / 1000.0)));
            f.used.push(Rect { c: (lo + hi) / 2.0, h: (hi - lo) / 2.0 });
            // 塔屋の高さ：この範囲にある、いちばん低い面の高さ
            let tall = b.prisms.iter().filter(|q| q.z.1 / 1000.0 > z + crate::shell::PARAPET.1 + 0.4 && region::overlap(&q.ring, &r.outline) > 1e6).map(|q| q.z.1 / 1000.0 - crate::shell::PARAPET.1 - z).fold(f64::MAX, f64::min);
            if tall < 30.0 {
                hut = hut.max(tall);
            }
            if tall > 2.9 {
                dress(p, night, &rings(&r)[0], z);
            }
        }
        // 塔屋：最上階まで続くコアの真上
        let most = cores.iter().map(|c| c.1).max().unwrap_or(0);
        let mut heart: Option<Rect> = None;
        for (c, count, _) in cores {
            let (lo, hi) = bounds(c.rect(Core::size(c.lifts) / -2.0, Core::size(c.lifts) / 2.0).iter().map(|q| f.local(DVec2::from(*q) / 1000.0)));
            let r = Rect { c: (lo + hi) / 2.0, h: (hi - lo) / 2.0 + 0.3 };
            if *count + 1 < most || !f.fits(&r, 0.3) {
                continue;
            }
            f.used.push(r);
            house(p, night, c, z);
            if heart.is_none_or(|h| h.h.element_product() < r.h.element_product()) {
                heart = Some(r);
            }
        }
        // コアの上に置けないときは、元のデータの塔屋を中心とみなす
        let (lo, hi) = bounds(roof.open.iter().flat_map(|r| region::points(&r.outline)).map(|q| f.local(q / 1000.0)));
        let heart = heart.or(f.used.iter().copied().max_by(|a, b| a.h.element_product().total_cmp(&b.h.element_product()))).unwrap_or(Rect { c: (lo + hi) / 2.0, h: DVec2::ONE });
        let long = if hi.x - lo.x > hi.y - lo.y { DVec2::X } else { DVec2::Y };
        let side = if (heart.c - (lo + hi) / 2.0).dot(long) > 0.0 { -1.0 } else { 1.0 };
        if !known {
            self.guess(s, p, &mut f, b, &heart, long * side, z, gross);
        }
        // 点検歩廊：設備の範囲の外を一周させ、配管の通らない3つの向きで塔屋とつなぐ
        walkway(p, night, roof, &mut f, &heart, long * side, if track { 4.05 } else { 1.45 });
        if track {
            self.gondola(s, p, roof, z);
        }
        // 緊急救助用スペース：塔屋より高い位置の床。高さ100mを超える建物に付ける。
        if !known && tall > 95.0 && f.used.len() > 1 {
            // 一段高い部分に食い込むときは、その高い部分の屋根の中央に置く。そこにも収まらなければ、付けない。
            let up = (hut + 3.0).max(7.4);
            let square = |c: DVec2, h: f64| -> region::Ring { [(-h, -h), (h, -h), (h, h), (-h, h)].map(|q| ((c + a.rotate(q.into())) * 1000.0).into()).to_vec() };
            let clear = |c: DVec2, level: f64| b.prisms.iter().all(|q| q.z.1 / 1000.0 - crate::shell::PARAPET.1 < level - 1.0 || region::overlap(&q.ring, &square(c, 7.2)) < 1e6);
            let spots = std::iter::once((f.world(heart.c), z, up)).chain(higher.iter().rev().filter_map(|r| {
                let big = r.open.iter().max_by(|a, b| a.area().total_cmp(&b.area()))?;
                let c = center(&region::points(&big.outline)) / 1000.0;
                square(c, 7.2).iter().all(|q| r.open.iter().any(|r| r.contains((*q).into()))).then_some((c, r.z, 2.6))
            }));
            if let Some((c, z, up)) = spots.into_iter().find(|s| clear(s.0, s.1 + s.2)) {
                rescue(p, night, c, a, z, Pad { size: dvec2(12.0, 12.0), top: up, tint: [74, 104, 86], round: false, sign: Sign::R });
            }
        }
        self.taken.extend(f.used.iter().map(|r| (z, [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|k| f.world(r.c + r.h * DVec2::from(k))).to_vec())));
        for k in 0..2 {
            if let Some((r, _)) = f.find(DVec2::splat(1.4), if k == 0 { lo } else { hi }, 0.6) {
                self.put(s, Unit::Mast, f.world(r.c).extend(z), b.angle);
            }
        }
    }

    /// 冷却塔、空調機、ファンなどを、延べ面積と用途から推定して置く。away は、塔屋から見て屋根の広い側。
    #[allow(clippy::too_many_arguments)]
    fn guess(&mut self, s: &mut Yard, p: &mut Parts, f: &mut Field, b: &Body, heart: &Rect, away: DVec2, z: f64, gross: f64) {
        let tall = z - b.floors[0] / 1000.0;
        let turn = |t| turned(b, t);

        // 冷却塔の置場。百貨店や店の多い建物では、増やす。
        let shops = b.uses.iter().filter(|u| matches!(u, Use::Depart | Use::Shop | Use::Food | Use::Store)).count() as f64 / b.uses.len().max(1) as f64;
        let central = gross > CENTRAL;
        if central {
            self.cooling(s, p, f, b, heart, away, z, (gross * (1.0 + shops) / 13_000.0).round().clamp(2.0, 12.0) as usize);
        }
        // 残りの設備は、塔屋のまわりから順に置く
        let near = |k: usize| heart.c + heart.h * dvec2([1.3, -1.3, 0.2, -0.4][k % 4], [1.5, -1.5, -1.6, 1.6][k % 4]);
        let row = |me: &mut Maker, f: &mut Field, s: &mut Yard, p: &mut Parts, u: Unit, n: usize, k: usize, duct: bool| {
            let one = u.size().truncate() + dvec2(0.5, 0.7);
            for n in (1..=n).rev() {
                let size = dvec2(one.x, one.y * n as f64);
                let Some((r, t)) = f.find(size, near(k), 1.4) else { continue };
                coat(p, f, &r, z);
                let d = DVec2::from_angle(turn(t));
                for i in 0..n {
                    let q = f.world(r.c) + d.perp() * (one.y * (i as f64 - (n - 1) as f64 / 2.0));
                    me.put(s, u, q.extend(z + 0.12), turn(t));
                }
                if duct {
                    trunk(p, f, &r, heart, z);
                }
                return;
            }
        };
        if central {
            row(self, f, s, p, Unit::Air, (gross / 22_000.0).round().clamp(1.0, 4.0) as usize, 0, true);
            row(self, f, s, p, Unit::Air, (gross / 30_000.0).round().clamp(1.0, 3.0) as usize, 1, true);
            row(self, f, s, p, Unit::Chiller, (gross / 9000.0).round().clamp(3.0, 9.0) as usize, 2, false);
        } else {
            // 室外機：1台で、およそ 700m² を受け持つ
            let n = (gross / 700.0).round().clamp(2.0, 16.0) as usize;
            row(self, f, s, p, Unit::Chiller, n.min(8), 2, false);
            if n > 8 {
                row(self, f, s, p, Unit::Chiller, n - 8, 0, false);
            }
        }
        row(self, f, s, p, Unit::Fan, (gross * (1.0 + shops) / 20_000.0).round().clamp(1.0, 7.0) as usize, 3, true);
        if central {
            row(self, f, s, p, Unit::Fan, 3, 1, true);
        }
        if tall > 31.0 && gross > 6000.0 {
            row(self, f, s, p, Unit::Engine, 1, 2, false);
        }
        for (part_, [w, d, h], k) in [(Part::Cubicle, [7200.0, 2200.0, 2500.0], 1), (Part::Tank, [5000.0, 3000.0, 2700.0], 3)] {
            if let Some((r, t)) = f.find(dvec2(w, d) / 1000.0 + 0.8, near(k), 1.4) {
                coat(p, f, &r, z);
                let id = s.ty(Type { role: Role::Object, ..part(&format!("屋上設備 {}", part_.info().name), part_, [w, d, h], None) });
                s.b.object(id, (f.world(r.c).extend(z + 0.12) * 1000.0).round(), snap(turn(t).to_degrees(), 0.01));
                self.units += 1;
                self.at.push(f.world(r.c).extend(z));
            }
        }
        // 広い屋上に空きが多ければ、設備の列を足す
        self.fill(s, p, f, b, heart, away, z, if central { 8 } else { 1 });
    }

    /// 囲いの中に並べた冷却塔と、塔屋へ延びる主管。cells は並べる数の上限で、場所が足りなければ減らし、2台も入らなければ置かない。
    #[allow(clippy::too_many_arguments)]
    fn cooling(&mut self, s: &mut Yard, p: &mut Parts, f: &mut Field, b: &Body, heart: &Rect, away: DVec2, z: f64, mut cells: usize) {
        let turn = |t| turned(b, t);
        let mut yard = None;
        while cells >= 2 && yard.is_none() {
            let rows = if cells > 4 { 2 } else { 1 };
            let cols = cells.div_ceil(rows);
            let size = dvec2(cols as f64 * 4.5 + 3.0, rows as f64 * 6.8 + 2.4);
            yard = f.find(size, heart.c + away * (heart.h.dot(away.abs()) + size.max_element() / 2.0 + 3.0), 2.0).map(|y| (y, rows, cols, size));
            cells -= 1;
        }
        if let Some(((r, t), rows, cols, size)) = yard {
            coat(p, f, &r, z);
            let (o, d) = (f.world(r.c), DVec2::from_angle(turn(t)));
            fence(p, o, d, size / 2.0, z, 4.8);
            for i in 0..rows * cols {
                let q = dvec2((i % cols) as f64 - (cols - 1) as f64 / 2.0, (i / cols) as f64 - (rows - 1) as f64 / 2.0) * dvec2(4.5, 6.8);
                self.put(s, Unit::Tower, (o + d.rotate(q)).extend(z + 0.1), turn(t));
            }
            // 冷却塔の間を通る主管を、塔屋まで延ばす
            let from = o + d.rotate(dvec2(size.x / 2.0 - 0.8, 0.0));
            let start = o - d.rotate(dvec2(size.x / 2.0 - 0.8, 0.0));
            for y in [-0.35, 0.35] {
                let off = d.perp() * y;
                tube(&mut p.pipe, (start + off).extend(z + 0.75), (from + off).extend(z + 0.75), 0.21, BASE);
                route(&mut p.pipe, &mut p.metal, f, if (heart.c - f.local(from)).length() < (heart.c - f.local(start)).length() { from + off } else { start + off }, heart, z + 0.75, 0.21);
            }
        }
    }

    /// 広い屋上で、物が載る面積が36%になるまで、設備の列を足す。most は足す列の数の上限。
    #[allow(clippy::too_many_arguments)]
    fn fill(&mut self, s: &mut Yard, p: &mut Parts, f: &mut Field, b: &Body, heart: &Rect, away: DVec2, z: f64, most: usize) {
        let turn = |t| turned(b, t);
        let whole = f.room.iter().map(Region::area).sum::<f64>() / 1e6;
        for i in 0..most {
            if f.used.iter().map(|r| r.h.element_product() * 4.0).sum::<f64>() > whole * 0.36 {
                break;
            }
            let u = [Unit::Air, Unit::Chiller, Unit::Fan][i % 3];
            // 冷却塔の反対の側に集める
            let q = heart.c - away * (heart.h.dot(away.abs()) + 9.0 + 5.0 * (i / 2) as f64) + away.perp().abs() * [7.0, -7.0][i % 2];
            let one = u.size().truncate() + dvec2(0.5, 0.7);
            let n = [4, 7, 5][i % 3];
            if let Some((r, t)) = f.find(dvec2(one.x, one.y * n as f64), q, 1.8) {
                coat(p, f, &r, z);
                let d = DVec2::from_angle(turn(t));
                for k in 0..n {
                    self.put(s, u, (f.world(r.c) + d.perp() * (one.y * (k as f64 - (n - 1) as f64 / 2.0))).extend(z + 0.12), turn(t));
                }
                if u != Unit::Chiller {
                    trunk(p, f, &r, heart, z);
                }
            }
        }
    }

    /// 外周に沿ったレールと、止めてあるゴンドラ
    fn gondola(&mut self, s: &mut Yard, p: &mut Parts, roof: &Roof, z: f64) {
        let lines = [-1900.0, -3400.0].map(|d| region::grow(&roof.open, d));
        for l in &lines {
            for r in l.iter().filter(|r| r.area() > 200e6) {
                let o = rings(r).remove(0);
                for i in 0..o.len() {
                    let (q, w) = (o[i], o[(i + 1) % o.len()]);
                    p.metal.block(q.extend(z), (w - q).normalize_or_zero(), dvec3(0.0, -0.06, 0.1), dvec3(q.distance(w), 0.06, 0.26), BASE);
                }
            }
        }
        // 枕の台
        let Some(mid) = region::grow(&roof.open, -2650.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) else { return };
        let o = rings(&mid).remove(0);
        let edges: Vec<(DVec2, DVec2)> = (0..o.len()).map(|i| (o[i], o[(i + 1) % o.len()])).collect();
        for (q, w) in &edges {
            let (u, l) = ((*w - *q).normalize_or_zero(), q.distance(*w));
            for k in 0..(l / 2.4) as usize {
                p.slab.block((*q + u * (1.2 + k as f64 * 2.4)).extend(z), u, dvec3(-0.15, -1.05, 0.0), dvec3(0.15, 1.05, 0.1), BASE);
            }
        }
        let mut long: Vec<_> = edges.into_iter().filter(|e| e.0.distance(e.1) > 24.0).collect();
        long.sort_by(|a, b| b.0.distance(b.1).total_cmp(&a.0.distance(a.1)));
        for (k, (q, w)) in long.into_iter().take(2).enumerate() {
            self.put(s, Unit::Crane, q.lerp(w, 0.35 + 0.2 * k as f64).extend(z), (w - q).to_angle());
        }
    }

    /// 低層部の屋根：排気ファンと空調機を、少しだけ置く
    fn low(&mut self, s: &mut Yard, p: &mut Parts, open: &[Region], z: f64, b: &Body) {
        let inner = region::grow(open, -1500.0);
        let size = inner.iter().map(Region::area).sum::<f64>() / 1e6;
        if size < 60.0 {
            return;
        }
        let mut f = Field { a: DVec2::from_angle(b.angle), room: &inner, keep: &[], used: vec![] };
        let (lo, hi) = bounds(inner.iter().flat_map(|r| region::points(&r.outline)).map(|q| f.local(q / 1000.0)));
        for i in 0..(size / 160.0).round().clamp(1.0, 14.0) as usize {
            let u = [Unit::Air, Unit::Fan, Unit::Chiller, Unit::Fan][i % 4];
            let near = lo + (hi - lo) * dvec2(pick(b.seed * 17 + i, 701), pick(b.seed * 17 + i, 702));
            // 広い屋根では、同じ設備を列にして置く
            let n = 1 + ((size / 700.0) as usize).min(if u == Unit::Chiller { 6 } else { 2 });
            let one = u.size().truncate() + dvec2(0.5, 0.7);
            if let Some((r, t)) = f.find(dvec2(one.x, one.y * n as f64), near, 1.2) {
                coat(p, &f, &r, z);
                let turn = b.angle + if t { FRAC_PI_2 } else { 0.0 };
                for k in 0..n {
                    let q = f.world(r.c) + DVec2::from_angle(turn).perp() * (one.y * (k as f64 - (n - 1) as f64 / 2.0));
                    self.put(s, u, q.extend(z + 0.12), turn);
                }
            }
        }
    }
}

/// 面の表だけを、高さ z に置く
pub fn sheet(out: &mut Soup, list: &[Region], z: f64) {
    for r in list {
        out.face(&rings(r).into_iter().map(|r| r.into_iter().map(|p| p.extend(z)).collect()).collect::<Vec<_>>(), BASE);
    }
}

/// 屋根の縁の立ち上がりと笠木
fn rim(p: &mut Parts, r: &Roof, keep: &[Region], bare: bool) {
    let high = |q: DVec2| frame::within(q * 1000.0, &r.above) || frame::within(q * 1000.0, keep);
    let (thick, tall) = crate::shell::PARAPET;
    if bare {
        deck::guard(&mut p.wall, &r.open, r.z, tall, thick, high);
    }
    // 笠木は、パラペットの上に少しはみ出して載せる
    let mut cap = Soup::default();
    deck::guard(&mut cap, &region::grow(&r.open, 40.0), r.z + tall, 0.05, thick + 0.08, high);
    p.trim.append(cap);
}

/// 防水の保護コンクリート、伸縮目地、排水溝。paint なら、目地のない塗膜防水やシート防水。
fn floor(p: &mut Parts, open: &[Region], z: f64, angle: f64, paint: bool) {
    let inner = region::grow(open, -crate::shell::PARAPET.0 * 1000.0);
    let slab = region::grow(&inner, -650.0);
    sheet(&mut p.joint, &region::minus(&region::grow(&inner, -250.0), &region::grow(&inner, -480.0)), z + 0.03);
    let own = match p.base {
        Some(t) => p.tint(t),
        None if paint => &mut p.coat,
        None => &mut p.slab,
    };
    sheet(own, &slab, z + 0.05);
    if paint {
        return;
    }
    let a = DVec2::from_angle(angle);
    let (lo, hi) = bounds(slab.iter().flat_map(|r| region::points(&r.outline)).map(|q| dvec2(q.dot(a), q.dot(a.perp())) / 1000.0));
    // 目地は 3m ごと。向きごとに分けて切り抜き、交差する所の重なりは、高さを変えて避ける。
    for (turn, up) in [(false, 0.062), (true, 0.066)] {
        let (from, to, side) = if turn { (lo.y, hi.y, (lo.x, hi.x)) } else { (lo.x, hi.x, (lo.y, hi.y)) };
        let strips: Vec<Region> = (1..((to - from) / 3.0).ceil().max(1.0) as usize).map(|k| {
            let t = from + k as f64 * 3.0;
            let c = [(t - 0.02, side.0), (t + 0.02, side.0), (t + 0.02, side.1), (t - 0.02, side.1)];
            let mut o: Vec<[f64; 2]> = c.iter().map(|q| if turn { dvec2(q.1, q.0) } else { dvec2(q.0, q.1) }).map(|q| ((a * q.x + a.perp() * q.y) * 1000.0).into()).collect();
            if turn {
                o.reverse();
            }
            Region { outline: o, holes: vec![] }
        }).collect();
        sheet(&mut p.joint, &region::meet(&slab, &strips), z + up);
    }
}

/// 点検歩廊：床から少し上げた格子の板。屋根の縁から in_ の所を一周し、塔屋の壁からも延ばす。足元に弱い明かりを付ける。
/// skip は、冷却水の配管が通る向き。
fn walkway(p: &mut Parts, night: &mut Night, roof: &Roof, f: &mut Field, heart: &Rect, skip: DVec2, in_: f64) {
    const HALF: f64 = 0.4;
    let z = roof.z;
    let mut lay = |q: DVec2, w: DVec2| {
        let (u, l) = ((w - q).normalize_or_zero(), q.distance(w));
        p.rail.block(q.extend(z), u, dvec3(-HALF, -HALF, 0.14), dvec3(l + HALF, HALF, 0.2), BASE);
        for k in 0..(l / 9.0) as usize {
            night.of(Glow::White).block((q + u * (4.5 + k as f64 * 9.0)).extend(z), u, dvec3(-0.06, HALF, 0.2), dvec3(0.06, HALF + 0.05, 0.3), BASE);
        }
    };
    for r in region::grow(&roof.open, -in_ * 1000.0).iter().filter(|r| r.area() > 100e6) {
        let o = rings(r).remove(0);
        (0..o.len()).for_each(|i| lay(o[i], o[(i + 1) % o.len()]));
    }
    for d in [DVec2::X, -DVec2::X, DVec2::Y, -DVec2::Y].into_iter().filter(|d| d.dot(skip) < 0.5) {
        let from = heart.h.dot(d.abs());
        let across = heart.h.dot(d.perp().abs());
        let way = [0.0, 0.4, -0.4, 0.75, -0.75].into_iter().find_map(|t| {
            let o = heart.c + d.perp() * across * t + d * from;
            // 置ける範囲の縁まで延ばす
            let far = (1..200).map(|k| k as f64 * 0.5).find(|l| !frame::within(f.world(o + d * *l) * 1000.0, f.room))?;
            let r = Rect { c: o + d * far / 2.0, h: d.abs() * (far / 2.0 - 0.6).max(0.1) + d.perp().abs() * HALF };
            let free = !f.used.iter().any(|u| u.c != heart.c && r.meets(u, 0.1));
            (far > 2.0 && free).then_some((o, far, r))
        });
        if let Some((o, far, r)) = way {
            f.used.push(r);
            lay(f.world(o + d * HALF), f.world(o + d * far));
        }
    }
}

/// 設備を置く角度（ラジアン）。t なら、建物の向きから90度回す。
fn turned(b: &Body, t: bool) -> f64 {
    b.angle + if t { FRAC_PI_2 } else { 0.0 }
}

/// 設備の下の、塗膜防水の区画と、低い基礎の縁
fn coat(p: &mut Parts, f: &Field, r: &Rect, z: f64) {
    let h = (r.h + 0.25).extend(0.0);
    p.coat.block(f.world(r.c).extend(z), f.a, dvec3(-h.x, -h.y, 0.05), dvec3(h.x, h.y, 0.1), BASE);
}

/// 箱型の設備や機械室。横に換気口、上に笠木を付ける。
#[allow(clippy::too_many_arguments)]
pub fn louver_box(p: &mut Parts, c: DVec2, u: DVec2, h: DVec2, z: f64, tall: f64, tint: [u8; 3]) {
    let o = c.extend(z);
    p.tint(tint).block(o, u, (-h).extend(0.05), h.extend(tall), BASE);
    for (d, half, off) in [(u, h.x, h.y), (-u, h.x, h.y), (u.perp(), h.y, h.x), (-u.perp(), h.y, h.x)] {
        let at = (c - d.perp() * off).extend(z);
        p.trim.block(at, d, dvec3(-half - 0.06, -0.06, tall - 0.06), dvec3(half + 0.06, 0.2, tall + 0.16), BASE);
        let n = (half * 2.0 / 5.0).floor();
        for k in 0..n as usize {
            let x = half * (2.0 * (k as f64 + 0.5) / n - 1.0);
            louver(&mut p.house, at + (d * x).extend(tall * 0.35), d, (-1.4, 1.4), tall * 0.4);
        }
    }
}

/// コアの上の塔屋。階段室は低く、エレベーターの機械室は高くする。
fn house(p: &mut Parts, night: &mut Night, c: &Core, z: f64) {
    let (at, d) = (c.at / 1000.0, c.dir);
    let half = Core::size(c.lifts) / 2000.0;
    let (low, high) = (3.4, 5.8);
    let cap = |p: &mut Parts, x: (f64, f64), y: (f64, f64), top: f64| {
        p.house.block(at.extend(z), d, dvec3(x.0, y.0, 0.0), dvec3(x.1, y.1, top), BASE);
        p.slab.block(at.extend(z), d, dvec3(x.0, y.0, top), dvec3(x.1, y.1, top + 0.03), BASE);
        for (lo, hi) in [((x.0 - 0.06, y.0 - 0.06), (x.1 + 0.06, y.0 + 0.2)), ((x.0 - 0.06, y.1 - 0.2), (x.1 + 0.06, y.1 + 0.06)), ((x.0 - 0.06, y.0), (x.0 + 0.2, y.1)), ((x.1 - 0.2, y.0), (x.1 + 0.06, y.1))] {
            p.trim.block(at.extend(z), d, dvec3(lo.0, lo.1, top - 0.06), dvec3(hi.0, hi.1, top + 0.16), BASE);
        }
    };
    // 間のホールも、低い屋根で覆う
    cap(p, (-half.x, half.x), (-half.y, half.y), low);
    for (y, side, x, turn) in c.sides() {
        let (y, x) = (y / 1000.0, x / 1000.0);
        let (a, b) = (x + turn * WELL / 1000.0, x + turn * (WELL + c.count() as f64 * SHAFT) / 1000.0);
        let depth = (y.min(y + side * DEEP / 1000.0), y.max(y + side * DEEP / 1000.0));
        cap(p, (a.min(b) + 0.02, a.max(b) - 0.02), (depth.0 + 0.02, depth.1 - 0.02), high);
        // 外を向く壁の、機械室の換気口
        let out = y + side * DEEP / 1000.0;
        let n = ((a - b).abs() / 5.2).floor().max(1.0);
        for k in 0..n as usize {
            let m = a + (b - a) * (k as f64 + 0.5) / n;
            louver(&mut p.house, (at + d * m + d.perp() * out).extend(z + low + 0.45), d * -side, (-1.5, 1.5), 1.5);
        }
        // 階段室の扉、ひさし、明かり、屋根へ上るはしご
        let u = d * -side;
        door(p, night, at + d * (x + turn * 1.8) + d.perp() * out, u, z);
        ladder(&mut p.rail, (at + d * (x + turn * 4.6) + d.perp() * out).extend(z), u, low);
    }
    let r = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| at + d * (q.0 * (half.x - 0.15)) + d.perp() * (q.1 * (half.y - 0.15)));
    if c.lifts > 0 {
        rail(&mut p.rail, &r, z + low + 0.12, 1.1, true, BASE);
    }
}

/// 元のデータにある塔屋の壁に、換気口と扉を付ける
fn dress(p: &mut Parts, night: &mut Night, ring: &[DVec2], z: f64) {
    let edge = |i: usize| (ring[i], ring[(i + 1) % ring.len()]);
    let Some(most) = (0..ring.len()).max_by(|i, j| { let l = |i: usize| edge(i).0.distance(edge(i).1); l(*i).total_cmp(&l(*j)) }) else { return };
    for (a, b) in (0..ring.len()).map(edge).filter(|e| e.0.distance(e.1) > 6.0) {
        let (u, n) = ((b - a).normalize(), (a.distance(b) / 6.5).floor().max(1.0));
        for k in 0..n as usize {
            let at = a.lerp(b, (k as f64 + 0.5) / n);
            if (a, b) == edge(most) && k == 0 {
                door(p, night, at, u, z);
            } else {
                louver(&mut p.house, at.extend(z + 0.9), u, (-1.5, 1.5), 1.5);
            }
        }
    }
}

/// 塔屋の扉、ひさし、明かり。at は壁の足元の点、u は壁に沿う向き（外は右側）。
fn door(p: &mut Parts, night: &mut Night, at: DVec2, u: DVec2, z: f64) {
    p.house.block(at.extend(z), u, dvec3(-0.5, -0.05, 0.1), dvec3(0.5, 0.0, 2.2), DARK);
    p.house.block(at.extend(z), u, dvec3(-0.8, -0.9, 2.45), dvec3(0.8, 0.0, 2.55), GALV);
    night.of(Glow::White).block(at.extend(z), u, dvec3(-0.18, -0.12, 2.28), dvec3(0.18, -0.05, 2.38), BASE);
}

/// 設備置場を囲む、横桟の目隠し。角の近くに点検口を空ける。
fn fence(p: &mut Parts, o: DVec2, d: DVec2, h: DVec2, z: f64, tall: f64) {
    for (u, half, off) in [(d, h.x, h.y), (-d, h.x, h.y), (d.perp(), h.y, h.x), (-d.perp(), h.y, h.x)] {
        // u の右側が外
        let c = (o - u.perp() * off).extend(z);
        let n = (half * 2.0 / 2.6).ceil();
        for k in 0..=n as usize {
            let x = -half + half * 2.0 * k as f64 / n;
            p.metal.block(c, u, dvec3(x - 0.07, 0.0, 0.0), dvec3(x + 0.07, 0.14, tall), BASE);
        }
        let gate = if u == d { -half + 1.3 } else { -half };
        for k in 0..(tall / 0.3) as usize {
            let lo = 0.25 + k as f64 * 0.3;
            let from = if lo < 2.2 { gate } else { -half };
            p.screen.block(c, u, dvec3(from, -0.1, lo), dvec3(half, 0.0, lo + 0.2), BASE);
        }
    }
}

/// 点 from から塔屋 to の近い壁まで、直角に曲がる管と、受けの台
#[allow(clippy::too_many_arguments)]
fn route(pipe: &mut Soup, metal: &mut Soup, f: &Field, from: DVec2, to: &Rect, z: f64, r: f64) {
    let p = f.local(from);
    let end = p.clamp(to.c - to.h + 0.6, to.c + to.h - 0.6);
    let gap = (p - to.c).abs() - to.h;
    // 遠い方の向きへ先に進む
    let turn = if gap.x > gap.y { dvec2(end.x, p.y) } else { dvec2(p.x, end.y) };
    if !f.open(p, turn) || !f.open(turn, end) {
        return;
    }
    for (a, b) in [(p, turn), (turn, end)] {
        if a.distance(b) < 0.1 {
            continue;
        }
        let (a, b) = (f.world(a), f.world(b));
        tube(pipe, a.extend(z), b.extend(z), r, BASE);
        let d = (b - a).normalize_or_zero();
        for k in 0..(a.distance(b) / 3.0) as usize + 1 {
            metal.block((a + d * (k as f64 * 3.0)).extend(z), d, dvec3(-0.08, -0.35, -0.7), dvec3(0.08, 0.35, -r), BASE);
        }
    }
}

/// 設備 r から塔屋 to までの角ダクト。ほかの設備や塔屋の上を通るなら、付けない。
fn trunk(p: &mut Parts, f: &Field, r: &Rect, to: &Rect, z: f64) {
    let end = r.c.clamp(to.c - to.h + 0.8, to.c + to.h - 0.8);
    let gap = (r.c - to.c).abs() - to.h;
    let clear = |t: DVec2| f.open(r.c, t) && f.open(t, end) && [(r.c, t), (t, end)].iter().all(|(a, b)| {
        let way = Rect { c: (*a + *b) / 2.0, h: (*a - *b).abs() / 2.0 + 0.5 };
        f.used.iter().all(|u| u.c == r.c || u.c == to.c || !u.meets(&way, 0.0))
    });
    let ways = [dvec2(end.x, r.c.y), dvec2(r.c.x, end.y)];
    let ways = if gap.x > gap.y { ways } else { [ways[1], ways[0]] };
    let Some(turn) = ways.into_iter().find(|t| clear(*t)) else { return };
    // 設備の上から出て、通路の上をまたぐ高さで渡す
    let top = z + 2.9;
    p.duct.block(f.world(r.c).extend(z), f.a, dvec3(-0.55, -0.55, 1.6), dvec3(0.55, 0.55, 3.5), BASE);
    for (a, b) in [(r.c, turn), (turn, end)] {
        let l = a.distance(b);
        if l < 0.1 {
            continue;
        }
        let (a, d) = (f.world(a), (f.world(b) - f.world(a)).normalize_or_zero());
        p.duct.block(a.extend(top), d, dvec3(-0.45, -0.45, 0.0), dvec3(l + 0.45, 0.45, 0.6), BASE);
        for k in 0..(l / 1.5) as usize {
            let x = 0.75 + k as f64 * 1.5;
            p.duct.block(a.extend(top), d, dvec3(x - 0.03, -0.5, -0.05), dvec3(x + 0.03, 0.5, 0.65), BASE);
        }
        for k in 0..(l / 4.0) as usize + 1 {
            for y in [-0.5, 0.45] {
                p.metal.block(a.extend(z), d, dvec3(k as f64 * 4.0 + 0.9, y, 0.05), dvec3(k as f64 * 4.0 + 0.97, y + 0.06, 2.9), BASE);
            }
        }
    }
}

/// ヘリポートと緊急救助用スペース。黄色い輪の中に文字を書く。脚で浮かせる。
pub fn rescue(p: &mut Parts, night: &mut Night, c: DVec2, a: DVec2, z: f64, pad: Pad) {
    const N: usize = 40;
    let Pad { size, top, tint, round, sign } = pad;
    let h = size / 2.0;
    let o = c.extend(z);
    let deck = if sign == Sign::R { &mut p.deck } else { p.tint(tint) };
    if round {
        lathe(deck, c, 0.0, N, &[(h.x, z + top - 0.12), (h.x, z + top), (0.0, z + top)]);
        lathe(&mut p.metal, c, 0.0, N, &[(0.0, z + top - 0.55), (h.x - 0.1, z + top - 0.55), (h.x - 0.1, z + top - 0.12)]);
    } else {
        deck.block(o, a, dvec3(-h.x, -h.y, top - 0.12), dvec3(h.x, h.y, top), BASE);
        p.metal.block(o, a, dvec3(-h.x, -h.y, top - 0.55), dvec3(h.x, h.y, top - 0.12), BASE);
    }
    let foot = if round { h * 0.68 } else { h - 0.4 };
    for x in [-1.0, 0.0, 1.0] {
        for y in [-1.0, 1.0] {
            p.metal.block(o, a, dvec3(x * foot.x - 0.14, y * foot.y - 0.14, 0.0), dvec3(x * foot.x + 0.14, y * foot.y + 0.14, top - 0.5), BASE);
        }
    }
    // 落下を防ぐ張り出しの網
    let ring: Vec<DVec2> = if round {
        (0..N).map(|i| c + DVec2::from_angle(i as f64 / N as f64 * TAU) * h.x).collect()
    } else {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| c + a.rotate(h * dvec2(q.0, q.1))).to_vec()
    };
    let lamps = if round { 1 } else { 4 };
    for i in 0..ring.len() {
        let (q, w) = (ring[i], ring[(i + 1) % ring.len()]);
        let over = if round { 0.08 } else { 1.0 };
        p.rail.block(q.extend(z + top - 0.1), (w - q).normalize(), dvec3(-over, -1.0, 0.0), dvec3(q.distance(w) + over, 0.0, 0.04), BASE);
        for k in (0..lamps).filter(|_| !round || i % 3 == 0) {
            night.of(Glow::White).block((q.lerp(w, (k as f64 + 0.5) / lamps as f64) * 0.99 + c * 0.01).extend(z + top), a, dvec3(-0.07, -0.07, 0.0), dvec3(0.07, 0.07, 0.1), BASE);
        }
    }
    // 標示。大きい床では、外側に四角い線も引く。
    let up = z + top + 0.004;
    let m = h.min_element().min(6.0 + h.min_element() * 0.12);
    let (r0, r1) = (m * 0.72, m * 0.8);
    let at = |r: f64, i: usize| (c + DVec2::from_angle(i as f64 / N as f64 * TAU) * r).extend(up);
    p.mark.face(&[(0..N).map(|i| at(r1, i)).collect(), (0..N).rev().map(|i| at(r0, i)).collect()], BASE);
    if !round && h.min_element() > 7.0 {
        for (u, x, y) in [(a, h.x, h.y), (a.perp(), h.y, h.x)] {
            for s in [-1.0, 1.0] {
                let t = s * (y - 0.7);
                p.mark.block(c.extend(up), u, dvec3(0.7 - x, t - 0.15, 0.0), dvec3(x - 0.7, t + 0.15, 0.004), BASE);
            }
        }
    }
    let k = m * 0.11;
    let mut bar = |u: DVec2, at: DVec2, x: f64, y: f64| p.mark.block((c + a.rotate(at * k)).extend(up), a.rotate(u), dvec3(-x * k, -y * k, 0.0), dvec3(x * k, y * k, 0.004), BASE);
    match sign {
        Sign::H => {
            for (x, w, h) in [(-2.2, 0.55, 3.6), (2.2, 0.55, 3.6), (0.0, 1.7, 0.55)] {
                bar(DVec2::X, dvec2(x, 0.0), w, h);
            }
        }
        Sign::R => {
            for (q, x, y) in [((-1.9, 0.0), 0.5, 4.0), ((0.3, 3.5), 1.8, 0.5), ((0.3, 0.3), 1.8, 0.5), ((2.0, 1.9), 0.5, 1.9)] {
                bar(DVec2::X, q.into(), x, y);
            }
            let leg = dvec2(2.6, -4.0) - dvec2(0.2, 0.0);
            bar(leg.normalize(), dvec2(1.4, -2.0), leg.length() / 2.0, 0.5);
        }
    }
    // 屋上から上る階段
    let foot = c + a.rotate(dvec2(h.x + 0.7, -h.y + 0.8));
    let n = (top / 0.39).ceil() as usize * 2;
    for i in 0..n {
        let t = i as f64;
        let back = if i < n / 2 { t * 0.25 } else { (n - 1 - i) as f64 * 0.25 };
        let x = if i < n / 2 { 0.0 } else { 1.1 };
        p.rail.block(foot.extend(z), a, dvec3(x, back, (t + 1.0) * top / n as f64 - 0.05), dvec3(x + 1.0, back + 0.27, (t + 1.0) * top / n as f64), BASE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Prism;

    fn square(lo: (f64, f64), hi: (f64, f64)) -> region::Ring {
        light_bim::build::corners(dvec2(lo.0, lo.1), dvec2(hi.0, hi.1)).iter().map(|p| [p.x * 1000.0, p.y * 1000.0]).collect()
    }

    fn body(prisms: Vec<Prism>) -> Body {
        Body { prisms, angle: 0.0, floors: vec![0.0], voids: vec![], seed: 1, uses: vec![], zones: vec![] }
    }

    #[test]
    fn roofs_leave_out_what_the_higher_parts_cover() {
        let b = body(vec![
            Prism { ring: square((0.0, 0.0), (60.0, 40.0)), z: (0.0, 31_100.0), over: false },
            Prism { ring: square((0.0, 0.0), (30.0, 40.0)), z: (0.0, 101_100.0), over: false },
        ]);
        let r = roofs(&b, &[]);
        let size = |r: &Roof| (r.open.iter().map(Region::area).sum::<f64>() / 1e6).round();
        assert_eq!(r.iter().map(|r| ((r.z * 10.0).round(), size(r))).collect::<Vec<_>>(), [(1000.0, 1200.0), (300.0, 1200.0)]);
        assert!(r[0].above.is_empty() && r[1].above.len() == 1);
    }

    #[test]
    fn a_sunken_part_inside_the_roof_is_seen() {
        // 中央が 3m 低い屋根。まわりは4枚の面に分かれている。
        let ring = [((0.0, 0.0), (40.0, 10.0)), ((0.0, 20.0), (40.0, 30.0)), ((0.0, 10.0), (10.0, 20.0)), ((30.0, 10.0), (40.0, 20.0))];
        let mut list: Vec<Prism> = ring.iter().map(|r| Prism { ring: square(r.0, r.1), z: (0.0, 61_100.0), over: false }).collect();
        list.push(Prism { ring: square((10.0, 10.0), (30.0, 20.0)), z: (0.0, 58_100.0), over: false });
        let r = roofs(&body(list), &[]);
        let size = |r: &Roof| (r.open.iter().map(Region::area).sum::<f64>() / 1e6).round();
        assert_eq!((r.len(), size(&r[0]), size(&r[1])), (2, 1000.0, 200.0));
        // 床を張らない範囲は除く
        let keep = [Region { outline: square((0.0, 0.0), (40.0, 10.0)), holes: vec![] }];
        assert_eq!(size(&roofs(&body(vec![Prism { ring: square((0.0, 0.0), (40.0, 30.0)), z: (0.0, 61_100.0), over: false }]), &keep)[0]), 800.0);
    }

    #[test]
    fn things_do_not_overlap_or_leave_the_roof() {
        let room = [Region { outline: square((0.0, 0.0), (40.0, 20.0)), holes: vec![] }];
        let mut f = Field { a: DVec2::X, room: &room, keep: &[], used: vec![] };
        while f.find(dvec2(6.0, 3.0), dvec2(20.0, 10.0), 1.0).is_some() {}
        assert!(f.used.len() > 10);
        for (i, r) in f.used.iter().enumerate() {
            assert!((r.c - r.h).min_element() > -0.01 && (r.c + r.h).cmple(dvec2(40.01, 20.01)).all());
            assert!(f.used[..i].iter().all(|o| !r.meets(o, 0.99)));
        }
    }

    #[test]
    fn units_stand_on_the_floor_within_their_size() {
        for u in [Unit::Tower, Unit::Air, Unit::Chiller, Unit::Fan, Unit::Engine, Unit::Crane, Unit::Mast, Unit::Blower] {
            let (fine, rough) = u.solid();
            assert!(!rough.idx.is_empty() && fine.idx.len() / 3 < 1500, "{u:?} の三角形 {}", fine.idx.len() / 3);
            let (lo, hi) = fine.pos.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
            assert!(lo.z >= 0.0 && lo.z < 0.2, "{u:?} が浮いている");
            // 換気口のひさしなどの出は、80cm まで
            assert!((hi.truncate() - u.size().truncate() / 2.0).max_element() < 0.8 && (-lo.truncate() - u.size().truncate() / 2.0).max_element() < 0.8, "{u:?}");
        }
    }

    #[test]
    fn walkways_go_around_the_units() {
        let open = vec![Region { outline: square((0.0, 0.0), (60.0, 40.0)), holes: vec![] }];
        let room = region::grow(&open, -2000.0);
        let heart = Rect { c: dvec2(30.0, 20.0), h: dvec2(6.0, 4.0) };
        // 右の側は設備でふさぐ
        let wall = Rect { c: dvec2(45.0, 20.0), h: dvec2(2.0, 12.0) };
        let mut f = Field { a: DVec2::X, room: &room, keep: &[], used: vec![heart, wall] };
        let (mut p, mut night) = (Parts::default(), Night::default());
        walkway(&mut p, &mut night, &Roof { z: 30.0, open: open.clone(), above: vec![] }, &mut f, &heart, -DVec2::X, 1.45);
        assert_eq!(f.used.len(), 4, "上下の2本だけを延ばす");
        assert!(p.rail.pos.iter().all(|q| q.x > 1.0 && q.x < 59.0 && q.z > 30.1 && q.z < 30.21));
        assert!(!p.rail.pos.iter().any(|q| (44.0..46.0).contains(&q.x) && (8.0..32.0).contains(&q.y)));
    }

    #[test]
    fn tubes_face_outwards() {
        for d in [DVec3::X, DVec3::Y, DVec3::Z, dvec3(1.0, 1.0, 0.5)] {
            let mut m = Soup::default();
            tube(&mut m, DVec3::ZERO, d * 2.0, 0.2, BASE);
            for t in m.idx.chunks_exact(3) {
                let p = [0, 1, 2].map(|i| m.pos[t[i] as usize]);
                let c = (p[0] + p[1] + p[2]) / 3.0;
                let axis = d.normalize() * c.dot(d.normalize());
                assert!(crate::soup::normal(&p).dot(c - axis) > 0.0);
            }
        }
    }
}
