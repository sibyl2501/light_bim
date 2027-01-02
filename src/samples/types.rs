//! 見本の建物でだけ使う符号の一覧。
//!
//! 符号（`Type`）は、部材の断面、材料、仕上げをまとめたもの。見本の建物は、`k.wall("外壁 焼杉", …)` のように名前で符号を選ぶ。
//! ここの値が画面に表れるまでの流れは次のとおり。
//! - 断面（`section`）：joint.rs が部材の太さや厚さに使い、geometry.rs が三角形にする
//! - 仕上げの番号（`finish`、`inner`）と色（`tint`）：palette.rs の `Skins` が、色、粗さ、模様の表の行に直し、シェーダーがその行を読んで塗る。`inner` は壁の内側の仕上げ
//! - 目地の間隔（`joint`、横と縦、mm）：同じ表の行に入り、シェーダーがタイルや板の継ぎ目を描く位置になる

use crate::doc::*;
use crate::parts::Part as P;
use Material::{Concrete as RC, Glass as GL, Panel as PN, Steel as ST, Timber as WD};
use Role::*;

/// 見本でだけ使うすべての符号。並ぶ順に番号が付くので、途中に加えると、それより後の符号の番号が変わる。
pub fn types() -> Vec<Type> {
    [walls(), carved(), floors(), bars(), grounds(), objects()].concat()
}

/// 厚さ t の板
fn plate(t: f64) -> Section {
    Section::Plate { t }
}

/// 幅 b、せい h の長方形の断面
fn rect(b: f64, h: f64) -> Section {
    Section::Rect { b, h }
}

/// 符号1つ。finish と inner は、外側と内側の仕上げの番号で、0 なら材料の色、1以降は `FINISHES` の順。tint が None なら、仕上げの元の色を使う。
fn t(name: &str, role: Role, material: Material, section: Section, finish: u8, inner: u8, tint: Option<[u8; 3]>) -> Type {
    Type { name: name.into(), role, material, section, finish, inner, tint, ..Default::default() }
}

/// 目地の間隔を、横 x、縦 y（mm）にする
fn joint(t: Type, x: f64, y: f64) -> Type {
    Type { joint: [x, y], ..t }
}

/// 色か大きさを変えた部品。size は幅、奥行き、高さ（mm）で、None なら部品の元の大きさ。
fn part(name: &str, p: P, size: Option<[f64; 3]>, tint: Option<[u8; 3]>) -> Type {
    let i = p.info();
    let [w, d, h] = size.unwrap_or(i.size);
    Type { name: name.into(), role: if matches!(i.group, 3 | 4) { Site } else { Object }, material: PN, section: Section::Block { w, d, h }, part: Some(p), tint, ..Default::default() }
}

/// 壁とガラスの面
fn walls() -> Vec<Type> {
    vec![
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
    ]
}

/// 幾何カーネルで彫り出した立体と、その周りの造作
fn carved() -> Vec<Type> {
    vec![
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
    ]
}

/// 床、天井、屋根の仕上げ
fn floors() -> Vec<Type> {
    vec![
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
    ]
}

/// 柱、階段、見切りなどの線材
fn bars() -> Vec<Type> {
    vec![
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
    ]
}

/// 芝生、道路、水面などの外構
fn grounds() -> Vec<Type> {
    vec![
        t("芝生", Site, PN, plate(150.0), 11, 0, Some([84, 102, 54])),
        t("車道", Site, RC, plate(100.0), 33, 0, Some([74, 75, 78])),
        joint(t("歩道", Site, RC, plate(120.0), 34, 0, Some([128, 124, 118])), 300.0, 100.0),
        joint(t("広場の石", Site, RC, plate(120.0), 31, 0, Some([126, 122, 116])), 900.0, 450.0),
        t("白線", Site, PN, plate(4.0), 1, 0, None),
        t("砂利 白", Site, RC, plate(60.0), 32, 0, Some([196, 190, 178])),
        t("水面", Site, PN, plate(60.0), 35, 0, None),
    ]
}

/// 色か大きさを変えた部品
fn objects() -> Vec<Type> {
    vec![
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
