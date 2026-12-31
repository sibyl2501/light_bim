//! 人の形。体と服を「表面までの距離」を返す式で表し、その 0 になる面を三角形にする。
//!
//! 球や円錐をなめらかにつなげるので、肩や膝のような、円柱を並べただけでは出せない形になる。
//! 画面では粗く、レンダリングでは細かく作る。長さは、身長 1.7m の人の寸法で書き、最後に拡大か縮小をする。
//! 向きは、+x が左手の側、-y が前、z が高さ。

use crate::geometry::{CLOTH, DARK, DENIM, HAIR, LIP, Mesh, SKIN, WHITE};
use glam::{Vec2, Vec3};
use std::sync::OnceLock;

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// 両端の太さが違う、端の丸い棒までの距離
fn cone(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + d * t) - (ra + (rb - ra) * t)
}

/// 楕円体までの、おおよその距離
fn oval(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = p - c;
    let (k0, k1) = ((q / r).length(), (q / (r * r)).length());
    if k1 < 1e-6 { -r.min_element() } else { k0 * (k0 - 1.0) / k1 }
}

/// 2つの形を、幅 k の丸みでつなぐ
fn join(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// a から b を、幅 k の丸みで削る
fn carve(a: f32, b: f32, k: f32) -> f32 {
    -join(-a, b, k)
}

/// 服のしわ。向きと間隔の違う波を重ねて、同じ模様が並ばないようにする。
fn folds(p: Vec3, seed: f32) -> f32 {
    let q = p * 21.0 + seed;
    let warp = (q.x * 0.9 + (q.z * 0.31).sin() * 1.7).sin() + (q.y * 1.1 - q.z * 0.23).cos();
    let wave = (q.z * 0.85 + warp * 1.55 + q.x * 0.95 + q.y * 0.55).sin();
    // 山は丸く、谷は細くする
    (1.0 - wave.abs()).powi(2) - 0.35
}

/// 片側の腕と脚の、関節の位置
#[derive(Clone, Copy)]
struct Side {
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
    /// かかとからつま先への向き
    toe: Vec3,
    shoulder: Vec3,
    elbow: Vec3,
    wrist: Vec3,
}

/// 人の姿勢と服装
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pose {
    Stand,
    Walk,
    /// 小さな歩幅で歩く、スカートの女性
    Stroll,
}

/// 姿勢ごとの、右半身と左半身の関節の位置（m）
fn sides(pose: Pose) -> [Side; 2] {
    let flip = |mut s: Side| {
        for p in [&mut s.hip, &mut s.knee, &mut s.ankle, &mut s.toe, &mut s.shoulder, &mut s.elbow, &mut s.wrist] {
            p.x = -p.x;
        }
        s
    };
    match pose {
        // 片足に重心を置き、もう片方の膝を軽く曲げる
        Pose::Stand => [
            Side { hip: v(0.088, 0.005, 0.90), knee: v(0.090, -0.004, 0.49), ankle: v(0.088, 0.026, 0.085), toe: v(0.14, -0.99, 0.0), shoulder: v(0.172, 0.012, 1.385), elbow: v(0.200, 0.040, 1.105), wrist: v(0.196, -0.022, 0.875) },
            flip(Side { hip: v(0.086, 0.0, 0.885), knee: v(0.104, -0.045, 0.49), ankle: v(0.116, 0.010, 0.085), toe: v(0.30, -0.95, 0.0), shoulder: v(0.170, 0.014, 1.372), elbow: v(0.198, 0.050, 1.095), wrist: v(0.186, -0.030, 0.868) }),
        ],
        // かかとから着く前の足と、つま先で蹴る後ろの足。腕は脚と逆に振る。
        Pose::Walk => [
            Side { hip: v(0.086, -0.012, 0.895), knee: v(0.084, -0.150, 0.515), ankle: v(0.080, -0.228, 0.112), toe: v(0.08, -0.96, 0.26), shoulder: v(0.170, 0.030, 1.382), elbow: v(0.205, 0.135, 1.120), wrist: v(0.200, 0.118, 0.880) },
            flip(Side { hip: v(0.086, 0.012, 0.895), knee: v(0.088, 0.030, 0.490), ankle: v(0.084, 0.275, 0.165), toe: v(0.05, -0.80, -0.60), shoulder: v(0.170, -0.006, 1.386), elbow: v(0.200, -0.020, 1.105), wrist: v(0.180, -0.190, 0.950) }),
        ],
        Pose::Stroll => [
            Side { hip: v(0.080, -0.005, 0.905), knee: v(0.066, -0.075, 0.505), ankle: v(0.058, -0.105, 0.090), toe: v(0.10, -0.99, 0.10), shoulder: v(0.148, 0.018, 1.378), elbow: v(0.186, 0.070, 1.115), wrist: v(0.184, 0.030, 0.885) },
            flip(Side { hip: v(0.080, 0.005, 0.905), knee: v(0.068, 0.005, 0.500), ankle: v(0.060, 0.135, 0.130), toe: v(0.06, -0.88, -0.46), shoulder: v(0.148, 0.004, 1.382), elbow: v(0.182, 0.016, 1.110), wrist: v(0.170, -0.080, 0.905) }),
        ],
    }
}

/// 頭と首。目、口、耳まで含む。
fn head(p: Vec3, woman: bool) -> f32 {
    // 左右対称なので、片側だけを計算する
    let q = v(p.x.abs(), p.y, p.z);
    let slim = if woman { 0.94 } else { 1.0 };
    let mut d = oval(p, v(0.0, 0.004, 1.610), v(0.0735, 0.0930, 0.0860));
    // ほお、あご、下あごの角
    d = join(d, oval(p, v(0.0, -0.034, 1.553), v(0.0520 * slim, 0.0480, 0.0600)), 0.045);
    d = join(d, oval(p, v(0.0, -0.064, 1.507), v(0.0230 * slim, 0.0210, 0.0165)), 0.032);
    d = join(d, oval(q, v(0.0370 * slim, -0.010, 1.533), v(0.0140, 0.0270, 0.0200)), 0.038);
    d = join(d, oval(q, v(0.0410, -0.0620, 1.5650), v(0.0200, 0.0160, 0.0140)), 0.030);
    // 眉の高まりと、目のくぼみ
    d = join(d, cone(q, v(0.010, -0.0850, 1.6120), v(0.0440, -0.0700, 1.6130), 0.0085, 0.0060), 0.020);
    d = carve(d, oval(q, v(0.0315, -0.0960, 1.5925), v(0.0180, 0.0150, 0.0110)), 0.016);
    // まぶた：眼球を覆い、中央だけを開ける
    let lid = oval(q, v(0.0315, -0.0705, 1.5925), v(0.0150, 0.0145, 0.0130));
    d = join(d, lid, 0.006);
    d = carve(d, oval(q, v(0.0315, -0.0880, 1.5915), v(0.0138, 0.0130, 0.0058)), 0.002);
    // 鼻筋、鼻先、小鼻
    let nose = cone(p, v(0.0, -0.0860, 1.5980), v(0.0, -0.1060, 1.5620), 0.0070, 0.0085);
    d = join(d, nose, 0.014);
    d = join(d, oval(q, v(0.0105, -0.0985, 1.5570), v(0.0065, 0.0080, 0.0055)), 0.006);
    d = carve(d, oval(q, v(0.0060, -0.1015, 1.5510), v(0.0030, 0.0042, 0.0028)), 0.003);
    // 唇と、その合わせ目
    d = join(d, oval(p, v(0.0, -0.0860, 1.5305), v(0.0235, 0.0080, 0.0095)), 0.010);
    d = carve(d, oval(p, v(0.0, -0.1000, 1.5308), v(0.0240, 0.0100, 0.0010)), 0.003);
    // 耳
    let ear = carve(oval(q, v(0.0765, 0.008, 1.585), v(0.0070, 0.0165, 0.0300)), oval(q, v(0.0850, 0.004, 1.587), v(0.0065, 0.0090, 0.0190)), 0.006);
    d = join(d, ear, 0.006);
    // 首。のどと、うなじの筋を付ける
    let neck = cone(p, v(0.0, 0.016, 1.53), v(0.0, 0.022, 1.40), 0.0445 * slim * slim, 0.0510 * slim * slim);
    d = join(d, neck, 0.030);
    join(d, cone(q, v(0.045, 0.020, 1.545), v(0.016, -0.026, 1.425), 0.010, 0.010), 0.030)
}

/// 正面から見た平面での、太さの変わる線までの距離
fn stroke(p: Vec2, line: &[(f32, f32, f32)]) -> f32 {
    line.windows(2).map(|w| {
        let (a, b) = (Vec2::new(w[0].0, w[0].1), Vec2::new(w[1].0, w[1].1));
        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        p.distance(a.lerp(b, t)) - (w[0].2 + (w[1].2 - w[0].2) * t)
    }).fold(f32::MAX, f32::min)
}

/// 眉と、上まぶたの縁のまつげ。顔の表面に沿う、薄い膜として作る。
fn brows(p: Vec3, woman: bool) -> f32 {
    let q = Vec2::new(p.x.abs(), p.z);
    let w = if woman { 0.72 } else { 1.0 };
    let brow = stroke(q, &[(0.0140, 1.6105, 0.0030 * w), (0.0240, 1.6145, 0.0032 * w), (0.0350, 1.6160, 0.0026 * w), (0.0470, 1.6110, 0.0010)]);
    // 毛の流れの分だけ、縁を細かく揺らす
    let brow = brow + (q.x * 1900.0 + q.y * 2600.0).sin() * 0.0003;
    let lash = {
        let q = v(p.x.abs(), p.y, p.z);
        let line = [v(0.0185, -0.0790, 1.5920), v(0.0245, -0.0832, 1.5962), v(0.0315, -0.0846, 1.5976), v(0.0385, -0.0828, 1.5960), v(0.0450, -0.0770, 1.5918)];
        line.windows(2).map(|w| cone(q, w[0], w[1], 0.0011, 0.0011)).fold(f32::MAX, f32::min)
    };
    (head(p, woman) - 0.0011).max(brow).max(p.y + 0.04).min(lash)
}

/// 唇。顔の表面に沿う、薄い膜として作る。
fn lips(p: Vec3, woman: bool) -> f32 {
    let w = if woman { 1.0 } else { 0.94 };
    let x = p.x.abs() / w;
    // 上の縁は、中央をくぼませる
    let edge = 1.0 - (x / 0.0225).min(1.0).powi(2);
    let upper = 1.5308 + 0.0075 * edge - 0.0017 * (1.0 - (x / 0.0050).min(1.0));
    let lower = 1.5306 - 0.0088 * edge.powf(0.8);
    (head(p, woman) - 0.0009).max(p.z - upper).max(lower - p.z).max(x - 0.0222).max(p.y + 0.05)
}

/// 立てて折り返した襟
fn collar(p: Vec3) -> f32 {
    let lean = p.z - 1.449 + (p.y + 0.055) * -0.20;
    let ring = (Vec2::new(p.x / 0.0600, (p.y - 0.014) / 0.0640).length() - 1.0) * 0.060 - lean * -0.12;
    let d = (ring.abs() - 0.0040).max(lean.abs() - 0.0210);
    // 前だけを、上へ広がるV字に開ける
    let gap = (p.x.abs() - 0.006 - (lean + 0.021).max(0.0) * 0.55).max(p.y + 0.02);
    carve(d, gap, 0.003)
}

fn eyes(p: Vec3) -> f32 {
    v(p.x.abs(), p.y, p.z).distance(v(0.0315, -0.0705, 1.5925)) - 0.0120
}

fn eyes_mat(p: Vec3) -> u8 {
    let q = v(p.x.abs() - 0.0310, 0.0, p.z - 1.5920);
    if q.length() < 0.0063 && p.y < -0.07 { DARK } else { WHITE }
}

/// 髪。毛の束に見えるように、流れに沿った細い起伏を付ける。
fn hair(p: Vec3, woman: bool) -> f32 {
    let q = v(p.x.abs(), p.y, p.z);
    let skull = |grow: f32| oval(p, v(0.0, 0.006, 1.612), v(0.0735 + grow, 0.0930 + grow, 0.0860 + grow));
    let part = p.x - 0.022;
    let a = (p.y - 0.01).atan2(part);
    let strand = (a * 43.0 + p.z * 40.0 + (p.z * 70.0).sin() * 0.8).sin() * 0.0009 + (a * 97.0 - p.z * 60.0).sin() * 0.0005;
    if woman {
        // 肩までの髪。顔の横を通り、後ろへ流す
        let mut d = skull(0.0165);
        let back = oval(p, v(0.0, 0.048, 1.525), v(0.0790, 0.0600, 0.1330));
        d = join(d, back, 0.045);
        let lock = cone(q, v(0.0680, -0.004, 1.615), v(0.0730, 0.006, 1.462), 0.0165, 0.0110);
        d = join(d, lock, 0.040);
        // 顔の部分を開ける
        let face = oval(p, v(0.0, -0.115, 1.565), v(0.0655, 0.0880, 0.0960));
        d = carve(d, face, 0.014);
        d - strand - 0.0010 * ((p.z * 60.0).sin() * (q.x * 80.0).cos())
    } else {
        // 短い髪。上は厚く、横と後ろは刈り上げる
        let top = ((p.z - 1.600) / 0.09).clamp(0.0, 1.0);
        let mut d = skull(0.0028 + 0.0165 * top + 0.004 * (p.y * -9.0).clamp(0.0, 1.0) * top);
        // 生え際：額は高く、耳の前後で下がる
        let line = if p.y < -0.030 {
            // 前髪は、分け目から片側へ流す
            1.6590 - 0.0170 * (q.x / 0.05).min(1.35).powi(3) - 0.0045 * (part / 0.05).clamp(-1.0, 1.0) + 0.0008 * (p.x * 420.0).sin()
        } else if p.y < 0.004 {
            1.6340 - (p.y + 0.030) / 0.034 * 0.038
        } else {
            (1.5960 - (p.y - 0.004) * 1.05).max(1.515)
        };
        d = carve(d, p.z - line, 0.005).max(line - p.z);
        d = carve(d, oval(q, v(0.0800, 0.008, 1.585), v(0.0130, 0.0200, 0.0330)), 0.004);
        d - strand
    }
}

/// 手。指を軽く曲げて下げる。
fn hand(p: Vec3, s: &Side) -> f32 {
    let down = (s.wrist - s.elbow).normalize();
    // 手のひらは体の側を向く
    let inward = v(-s.wrist.x.signum(), 0.0, 0.0);
    let palm = (inward - down * inward.dot(down)).normalize();
    let ahead = {
        // 親指の側。前（-y）を向く
        let c = down.cross(palm);
        if c.y < 0.0 { c } else { -c }
    };
    let q = p - s.wrist;
    let q = v(q.dot(ahead), q.dot(palm), q.dot(down)) / 0.92;
    let mut d = cone(q, v(0.0, 0.0, -0.060), v(0.0, 0.0, 0.012), 0.0270, 0.0225);
    d = join(d, oval(q, v(0.001, 0.002, 0.054), v(0.0370, 0.0145, 0.0440)), 0.020);
    for (i, (len, r)) in [(0.066, 0.0088), (0.073, 0.0090), (0.068, 0.0086), (0.054, 0.0076)].into_iter().enumerate() {
        let x = 0.0275 - i as f32 * 0.0182;
        let a = v(x * 0.96, 0.002, 0.086 - (i as f32 - 1.0).abs() * 0.003);
        // 外側の指ほど深く曲げる
        let bend = 0.24 + i as f32 * 0.07;
        let b = a + v(x * 0.05, bend * 0.55, 1.0).normalize() * len * 0.46;
        let c = b + v(0.0, bend * 1.9, 1.0).normalize() * len * 0.32;
        let e = c + v(0.0, bend * 3.0, 1.0).normalize() * len * 0.26;
        let f = cone(q, a, b, r, r * 0.93).min(cone(q, b, c, r * 0.93, r * 0.86)).min(cone(q, c, e, r * 0.86, r * 0.72));
        d = join(d, f, 0.0065);
    }
    let (a, b) = (v(0.028, 0.004, 0.026), v(0.0490, 0.0140, 0.0600));
    let e = b + v(0.004, 0.012, 0.030);
    join(d, cone(q, a, b, 0.0140, 0.0105).min(cone(q, b, e, 0.0105, 0.0080)), 0.012)
}

/// 上着：胴と袖。裾と袖口で切る。
fn top(p: Vec3, s: &[Side; 2], woman: bool, seed: f32) -> f32 {
    let q = v(p.x.abs(), p.y, p.z);
    let w = if woman { 0.86 } else { 1.0 };
    let mut d = oval(p, v(0.0, 0.006, 1.270), v(0.152 * w, 0.104 * w, 0.190));
    d = join(d, oval(p, v(0.0, 0.004, 1.060), v(0.140 * w * if woman { 0.92 } else { 1.0 }, 0.101 * w, 0.170)), 0.10);
    // 肩から首へのつながりと、背中の丸み
    d = join(d, cone(q, v(0.0, 0.020, 1.428), v(0.140 * w, 0.014, 1.384), 0.050, 0.036), 0.050);
    d = join(d, oval(q, v(0.070 * w, 0.050, 1.300), v(0.070, 0.050, 0.110)), 0.06);
    d = join(d, oval(q, v(0.066 * w, if woman { -0.058 } else { -0.052 }, 1.275), if woman { v(0.058, 0.044, 0.058) } else { v(0.070, 0.042, 0.062) }), 0.055);
    for s in s {
        let r = if woman { 0.82 } else { 1.0 };
        let arm = join(cone(p, s.shoulder - v(0.0, 0.0, 0.012), s.elbow, 0.0480 * r, 0.0420 * r), cone(p, s.elbow, s.wrist, 0.0420 * r, 0.0330 * r), 0.040);
        // 袖口は、手首の少し手前で切る
        let along = (s.wrist - s.elbow).normalize();
        let arm = arm.max((p - s.wrist).dot(along) + 0.004);
        d = join(d, arm, 0.036);
    }
    // しわは、肘、脇、腰の近くで深くする
    let near = s.iter().map(|s| (1.0 - p.distance(s.elbow) / 0.13).max(0.0) + 0.8 * (1.0 - p.distance(s.shoulder - v(0.0, 0.0, 0.09)) / 0.10).max(0.0)).fold(0.0, f32::max);
    let waist = (1.0 - (p.z - 1.02).abs() / 0.16).max(0.0) * 0.8;
    d -= folds(p, seed) * 0.0105 * (0.16 + near.max(waist).min(1.0));
    if !woman {
        // 前立てとボタン
        let strip = (p.x.abs() - 0.0155).max(p.y + 0.04);
        d -= 0.0022 * (1.0 - (strip / 0.002).clamp(0.0, 1.0)) * (1.0 - ((p.z - 1.40) / 0.02).clamp(0.0, 1.0));
    }
    // 襟ぐり
    d = carve(d, cone(p, v(0.0, 0.010, 1.520), v(0.0, 0.002, 1.446), 0.062, 0.054), 0.006);
    let hem = if woman { 0.985 } else { 0.905 };
    d.max(hem + 0.006 * (p.x * 26.0).sin() - p.z)
}

/// ズボンの表面までの距離（負なら内側）。しわは、膝、裾、股の近くで深くする。
fn trousers(p: Vec3, s: &[Side; 2], seed: f32) -> f32 {
    let mut d = oval(p, v(0.0, 0.010, 0.945), v(0.142, 0.106, 0.120));
    d = join(d, oval(v(p.x.abs(), p.y, p.z), v(0.066, 0.050, 0.905), v(0.074, 0.066, 0.085)), 0.05);
    let mut legs = f32::MAX;
    for s in s {
        let leg = join(cone(p, s.hip, s.knee, 0.0870, 0.0600), cone(p, s.knee, s.ankle, 0.0600, 0.0510), 0.060);
        let along = (s.ankle - s.knee).normalize();
        // 裾は、靴の甲に少しかかる長さで切る
        let leg = leg.max((p - s.ankle).dot(along) - 0.010);
        let fold = (1.0 - p.distance(s.knee) / 0.15).max(0.0) + (1.0 - (p - s.ankle).dot(-along).abs() / 0.13).max(0.0) + 0.5 * (1.0 - p.distance(s.hip) / 0.16).max(0.0);
        legs = legs.min(leg - folds(p, seed) * 0.0110 * (0.12 + fold.min(1.0)));
    }
    join(d, legs, 0.035).max(p.z - 1.03)
}

/// ひだのあるスカート。裾へ向けて広がる。
fn skirt(p: Vec3, s: &[Side; 2]) -> f32 {
    let t = ((1.035 - p.z) / 0.50).clamp(0.0, 1.0);
    // 前に出した脚の側へ、裾を寄せる
    let lead = (s[0].knee.y + s[1].knee.y) * 0.5 * t;
    let q = Vec2::new(p.x, p.y - 0.006 - lead);
    let a = q.y.atan2(q.x);
    let (rx, ry) = (0.122 + 0.078 * t.powf(0.8), 0.090 + 0.085 * t.powf(0.8));
    let round = 1.0 / Vec2::new(a.cos() / rx, a.sin() / ry).length();
    let pleat = ((a * 11.0 + (a * 3.0).sin() * 0.9).sin() * 0.0125 + (a * 23.0 + 1.0).sin() * 0.0035) * t * t;
    let d = (q.length() - round - pleat) * 0.80;
    d.max(p.z - 1.035).max(0.535 + 0.008 * (a * 2.0).sin() - p.z)
}

/// 素足の脚。ふくらはぎとすねの形を付ける。
fn legs(p: Vec3, s: &[Side; 2]) -> f32 {
    let mut out = f32::MAX;
    for s in s {
        let (back, shin) = (v(0.0, 0.018, 0.0), (s.ankle - s.knee));
        let mut d = join(cone(p, s.hip, s.knee, 0.0720, 0.0455), cone(p, s.knee, s.ankle, 0.0420, 0.0290), 0.022);
        d = join(d, oval(p, s.knee + shin * 0.30 + back, v(0.0400, 0.0400, 0.0980)), 0.035);
        d = join(d, oval(p, s.knee - back * 1.4, v(0.0260, 0.0230, 0.0290)), 0.018);
        out = out.min(join(d, s.ankle.distance(p) - 0.0330, 0.012));
    }
    out
}

/// 靴と、その向きに合わせた座標：(距離, 底からの高さ)
fn shoe(p: Vec3, s: &Side, woman: bool) -> (f32, f32) {
    let toe = s.toe.normalize();
    let side = toe.cross(Vec3::Z).normalize();
    let up = side.cross(toe);
    // 足首の真下に、かかとを置く
    let q = p - s.ankle;
    let q = v(q.dot(side), q.dot(toe), q.dot(up) + 0.078);
    let r = if woman { 0.84 } else { 1.0 };
    let mut d = cone(q, v(0.0, -0.034, 0.032), v(0.004, 0.075, 0.030), 0.0350 * r, 0.0430 * r);
    d = join(d, cone(q, v(0.004, 0.070, 0.030), v(0.0, 0.140, 0.024), 0.0420 * r, 0.0300 * r), 0.02);
    if !woman {
        d = join(d, cone(q, v(0.0, -0.012, 0.060), v(0.0, 0.004, 0.100), 0.0390, 0.0400), 0.022);
        d = join(d, cone(q, v(0.0, 0.010, 0.078), v(0.0, 0.085, 0.046), 0.0300, 0.0270), 0.020);
    } else {
        // 足の甲が見える浅い靴
        d = carve(d, cone(q, v(0.0, -0.020, 0.095), v(0.0, 0.070, 0.082), 0.0400, 0.0380), 0.006);
    }
    (d.max(-q.z), q.z)
}

/// 浅い靴からのぞく足の甲
fn foot(p: Vec3, s: &Side) -> f32 {
    let toe = s.toe.normalize();
    let up = toe.cross(Vec3::Z).normalize().cross(toe);
    let at = |y: f32, z: f32| s.ankle + toe * y + up * (z - 0.078);
    join(cone(p, at(-0.030, 0.034), at(0.0, 0.085), 0.026, 0.030), cone(p, at(0.004, 0.066), at(0.100, 0.026), 0.0280, 0.0210), 0.02)
}

/// 距離の式 f が 0 になる面を、一辺 cell の格子で三角形にする（surface nets 法）。
/// 面が通る格子ごとに頂点を1つ置き、隣どうしをつなぐ。lo〜hi は、形の外側まで含む範囲。
fn mesh(m: &mut Mesh, f: &(dyn Fn(Vec3) -> f32 + Sync), mat: &dyn Fn(Vec3) -> u8, lo: Vec3, hi: Vec3, cell: f32) {
    // 端の格子に面が掛かると穴があくので、1つ分の余裕を付ける
    let lo = lo - cell;
    let n = ((hi - lo) / cell).ceil().as_uvec3() + 2;
    let (nx, ny, nz) = (n.x as usize, n.y as usize, n.z as usize);
    let at = |i: usize, j: usize, k: usize| lo + v(i as f32, j as f32, k as f32) * cell;
    let index = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    // ここで rayon を使うと、待っている間に、同じ人の形を求める別の処理を始めてしまい、互いに待ち合って止まる。
    // そのため、専用のスレッドで高さごとに分けて計算する。
    let mut far = vec![0.0f32; nx * ny * nz];
    let threads = if far.len() < 60_000 { 1 } else { std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) };
    std::thread::scope(|scope| {
        for (t, part) in far.chunks_mut(nx * ny * nz.div_ceil(threads)).enumerate() {
            let mut work = move || {
                for (n, d) in part.iter_mut().enumerate() {
                    *d = f(at(n % nx, n / nx % ny, t * nz.div_ceil(threads) + n / (nx * ny)));
                }
            };
            if threads == 1 { work() } else { drop(scope.spawn(work)) }
        }
    });
    const CORNERS: [[usize; 3]; 8] = [[0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0], [0, 0, 1], [1, 0, 1], [0, 1, 1], [1, 1, 1]];
    const EDGES: [[usize; 2]; 12] = [[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]];
    let mut made: std::collections::HashMap<usize, u32> = Default::default();
    for k in 0..nz - 1 {
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let c = CORNERS.map(|o| far[index(i + o[0], j + o[1], k + o[2])]);
                if c.iter().all(|d| *d > 0.0) || c.iter().all(|d| *d <= 0.0) {
                    continue;
                }
                let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                for [a, b] in EDGES {
                    if (c[a] > 0.0) != (c[b] > 0.0) {
                        let p = |c: [usize; 3]| v(c[0] as f32, c[1] as f32, c[2] as f32);
                        sum += p(CORNERS[a]).lerp(p(CORNERS[b]), c[a] / (c[a] - c[b]));
                        count += 1.0;
                    }
                }
                let p = at(i, j, k) + sum / count * cell;
                made.insert(index(i, j, k), m.pos.len() as u32);
                m.pos.push(p.into());
                m.mat.push(mat(p));
            }
        }
    }
    // 面を通る格子の辺ごとに、それを囲む4つの頂点を四角形にする
    for k in 1..nz - 1 {
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let a = far[index(i, j, k)];
                for axis in 0..3 {
                    let next = [index(i + 1, j, k), index(i, j + 1, k), index(i, j, k + 1)][axis];
                    if (a > 0.0) == (far[next] > 0.0) {
                        continue;
                    }
                    let (u, w) = ([1, nx, nx * ny][(axis + 1) % 3], [1, nx, nx * ny][(axis + 2) % 3]);
                    let c = index(i, j, k);
                    let ring = [c, c - u, c - u - w, c - w].map(|c| made.get(&c).copied());
                    let [Some(p), Some(q), Some(r), Some(s)] = ring else { continue };
                    m.idx.extend(if a <= 0.0 { [p, q, r, p, r, s] } else { [p, r, q, p, s, r] });
                }
            }
        }
    }
}

/// 人を1人作る。h は身長、half は箱の幅と奥行きの半分（m）、fine はレンダリング用の細かさにするか。
/// 形を求める計算は重いので、姿勢と細かさごとに1回だけ行い、あとは大きさだけを合わせて使う。
pub fn figure(m: &mut Mesh, h: f32, half: Vec2, pose: Pose, fine: bool) {
    // Rust の文法：[値; 6] は同じ値を6つ並べる書き方で、複製できない型では使えない。const { … } で囲むと、コンパイルの時に1つずつ作った値が並ぶ。
    static MADE: [OnceLock<Mesh>; 6] = [const { OnceLock::new() }; 6];
    let made = MADE[pose as usize * 2 + fine as usize].get_or_init(|| model(pose, fine));
    let k = h / TALL;
    let from = m.pos.len() as u32;
    m.pos.extend(made.pos.iter().map(|p| [(p[0] * k).clamp(-half.x, half.x), (p[1] * k).clamp(-half.y, half.y), (p[2] * k).clamp(0.0, h)]));
    m.idx.extend(made.idx.iter().map(|i| i + from));
    m.mat.extend(&made.mat);
}

/// 髪の厚みまで入れた、元の形の身長（m）
const TALL: f32 = 1.72;

/// 身長が TALL の人の形
fn model(pose: Pose, fine: bool) -> Mesh {
    let mut out = Mesh::default();
    let m = &mut out;
    let woman = pose == Pose::Stroll;
    let s = sides(pose);
    let k = if fine { [0.0046, 0.0050, 0.0108, 0.0085] } else { [0.0220, 0.0190, 0.0500, 0.0340] };
    let [face, fingers, body, shoes] = k;
    let one = |mat: u8| move |_: Vec3| mat;
    let pad = |r: f32| Vec3::splat(r);
    // 首は、襟の内側で切る
    mesh(m, &|p| head(p, woman).max(1.400 - p.z), &one(SKIN), v(-0.105, -0.135, 1.37), v(0.105, 0.125, 1.725), face);
    if fine {
        mesh(m, &eyes, &eyes_mat, v(-0.05, -0.09, 1.575), v(0.05, -0.05, 1.61), 0.0016);
        mesh(m, &|p| brows(p, woman), &one(HAIR), v(-0.055, -0.10, 1.585), v(0.055, -0.035, 1.625), 0.0012);
        mesh(m, &|p| lips(p, woman), &one(LIP), v(-0.026, -0.105, 1.516), v(0.026, -0.045, 1.544), 0.0013);
    }
    if !woman {
        mesh(m, &collar, &one(CLOTH), v(-0.085, -0.075, 1.40), v(0.085, 0.10, 1.50), face);
    }
    mesh(m, &|p| hair(p, woman), &one(HAIR), v(-0.11, -0.125, 1.36), v(0.11, 0.13, 1.735), face * 1.15);
    let seed = if pose == Pose::Walk { 3.7 } else { 0.0 };
    mesh(m, &|p| top(p, &s, woman, seed), &one(CLOTH), v(-0.28, -0.28, 0.85), v(0.28, 0.24, 1.50), body);
    if woman {
        mesh(m, &|p| skirt(p, &s), &one(DENIM), v(-0.24, -0.25, 0.50), v(0.24, 0.23, 1.06), body * 0.85);
        mesh(m, &|p| legs(p, &s).max(p.z - 0.62), &one(SKIN), v(-0.17, -0.22, 0.04), v(0.17, 0.26, 0.66), body * 0.75);
        for s in &s {
            let (a, b) = (s.ankle - pad(0.18), s.ankle + pad(0.16));
            mesh(m, &|p| foot(p, s), &one(SKIN), a, b, shoes);
        }
    } else {
        mesh(m, &|p| trousers(p, &s, seed + 1.3), &one(DENIM), v(-0.24, -0.36, 0.03), v(0.24, 0.40, 1.08), body);
    }
    for s in &s {
        let c = s.wrist + (s.wrist - s.elbow).normalize() * 0.06;
        mesh(m, &|p| hand(p, s), &one(SKIN), c - pad(0.135), c + pad(0.135), fingers);
        let c = s.ankle + s.toe.normalize() * 0.05;
        // 底は別の色にする。形は1つなので、頂点の高さで塗り分ける
        let sole = |p: Vec3| if !woman && shoe(p, s, woman).1 < 0.021 { WHITE } else { DARK };
        mesh(m, &|p| shoe(p, s, woman).0, &sole, c - pad(0.17), c + pad(0.17), shoes);
    }
    // 歩く姿勢では、足の低い方を地面に着け、腰が下がった分だけ拡大して身長をそろえる
    let (lo, hi) = m.bounds();
    let k = TALL / (hi.z - lo.z);
    m.pos.iter_mut().for_each(|p| *p = [p[0] * k, p[1] * k, (p[2] - lo.z) * k]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// たくさんのスレッドから同時に求めても、互いに待ち合って止まらない
    #[test]
    fn many_threads_can_ask_at_once() {
        use rayon::prelude::*;
        let n: usize = (0..4000).into_par_iter().map(|i| {
            let mut m = Mesh::default();
            figure(&mut m, 1.7, Vec2::new(0.3, 0.4), [Pose::Stand, Pose::Walk, Pose::Stroll][i % 3], i % 500 == 0);
            // 中でも並列に計算する、ほかの処理を挟む
            (0..64).into_par_iter().map(|k| m.idx.len() + k).max().unwrap_or(0)
        }).sum();
        assert!(n > 0);
    }

    #[test]
    fn figures_are_closed_and_look_human() {
        for (pose, x, y, h) in [(Pose::Stand, 0.25, 0.15, 1.70), (Pose::Walk, 0.28, 0.38, 1.72), (Pose::Stroll, 0.24, 0.28, 1.62)] {
            for fine in [false, true] {
                let t = std::time::Instant::now();
                let mut m = Mesh::default();
                figure(&mut m, h, Vec2::new(x, y), pose, fine);
                let n = m.idx.len() / 3;
                println!("{pose:?} fine={fine} 三角形 {n}  {:.0}ms", t.elapsed().as_secs_f32() * 1e3);
                assert!(if fine { (40_000..160_000).contains(&n) } else { n < 9000 }, "{n}");
                assert_eq!(m.pos.len(), m.mat.len());
                // 体積は 40〜90 リットル。面の向きがそろっていなければ、小さくなるか負になる。
                let v = m.volume();
                assert!((0.035..0.10).contains(&v), "{pose:?} {v}");
                let (lo, hi) = m.bounds();
                assert!(lo.z < 0.01 && hi.z > h - 0.03, "{pose:?} {lo} {hi}");
                // どの辺も、逆向きの辺と組になる
                let mut edges = std::collections::HashMap::<(u32, u32), i32>::new();
                for t in m.idx.chunks_exact(3) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                    }
                }
                let open: Vec<_> = edges.iter().filter(|e| *e.1 != 0).take(3).map(|e| (m.pos[e.0.0 as usize], m.mat[e.0.0 as usize])).collect();
                assert!(open.is_empty(), "{pose:?} fine={fine} の面が閉じていない: {open:?}");
            }
        }
    }
}
