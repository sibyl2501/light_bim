//! 建物を見る視点の候補を、形から自動で決める。
//! 外観は、建物全体が画面に収まる距離まで離れた所。室内は、いちばん遠くまで見通せる所を選ぶ。

use crate::camera::Camera;
use crate::doc::*;
use crate::render::{Settings, World};
use glam::{DVec2, Vec2, Vec3};

/// 外観と室内で使うレンズ（mm）。外観は、3Dの表示と同じ画角。
const OUTSIDE: f32 = 22.0;
const INSIDE: f32 = 18.0;
/// 画像の縦横比
const ASPECT: f32 = 16.0 / 9.0;

/// 敷地の位置と向きを、レンダリングの設定に入れる
pub fn locate(s: &mut Settings, site: Option<&Site>) {
    let Some(site) = site else { return };
    s.latitude = site.latitude.unwrap_or(s.latitude);
    s.longitude = site.longitude.unwrap_or(s.longitude);
    s.north = site.north;
}

/// (名前, 視点, レンダリングの設定)
pub type Sight = (String, Camera, Settings);

/// 平面での角度（+x から左回り）を、方位の名前にする
fn compass(angle: f32, north: f64) -> &'static str {
    // 建物の +y は、真北から north 度だけ東にある
    let from_north = (90.0 - angle.to_degrees() as f64 + north).rem_euclid(360.0);
    ["北", "北東", "東", "南東", "南", "南西", "西", "北西"][((from_north + 22.5) / 45.0) as usize % 8]
}

/// 見ている面に、斜め前から日が当たる時刻にする。towards は、建物から見た視点の向き。
fn light(s: &mut Settings, towards: f32) {
    let bearing = 90.0 - towards.to_degrees() as f64 + s.north;
    let far = |hour: f64| {
        let (alt, az) = Settings { hour, ..s.clone() }.sun();
        let d = (az - bearing + 540.0).rem_euclid(360.0) - 180.0;
        if alt < 12.0 { 1e3 } else { (d.abs() - 40.0).abs() }
    };
    let hours = (16..=34).map(|h| h as f64 / 2.0);
    s.hour = hours.min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(10.0);
}

/// 外観の視点。lo〜hi は建物の範囲（m）、ground は地面の高さ。
pub fn outside(world: &World, lo: Vec3, hi: Vec3, ground: f32, base: &Settings) -> Vec<Sight> {
    let (mid, r) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    let tan = Vec2::new(ASPECT, 1.0) * (12.0 / OUTSIDE);
    let corners: Vec<Vec3> = (0..8).map(|i| mid + r * Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 })).collect();
    let fits = |cam: &Camera| {
        let (f, right, up) = cam.axes();
        corners.iter().all(|c| {
            let v = *c - cam.eye;
            let z = v.dot(f);
            z > 0.1 && (v.dot(right) / z).abs() < tan.x * 0.86 && (v.dot(up) / z).abs() < tan.y * 0.84
        })
    };
    // 視点から建物を見たとき、手前の木や隣の建物に遮られない割合
    let clear = |eye: Vec3| {
        let points: Vec<Vec3> = (0..5).flat_map(|i| (0..3).map(move |j| (i, j))).map(|(i, j)| {
            let side = (mid - eye).truncate().normalize_or_zero().perp();
            (mid.truncate() + side * r.truncate().length() * 0.7 * (i as f32 / 2.0 - 1.0)).extend(lo.z + (hi.z - lo.z) * (0.2 + 0.3 * j as f32))
        }).collect();
        let open = points.iter().filter(|q| {
            let d = (**q - eye).normalize_or_zero();
            // 建物の範囲に入るまでの距離
            let inv = d.recip();
            let (a, b) = ((lo - eye) * inv, (hi - eye) * inv);
            let near = a.min(b).max_element();
            near.is_finite() && world.reach(eye, d, f32::MAX).is_none_or(|t| t > near - 1.0)
        }).count();
        open as f32 / points.len() as f32
    };
    let mut out = vec![];
    for angle in [-45.0f32, -135.0, 135.0, 45.0] {
        // 木などに遮られるときは、少し横へずれた所からも試す
        let tries = [0.0f32, 10.0, -10.0, 20.0, -20.0].into_iter().filter_map(|turn| {
            let a = (angle + turn).to_radians();
            let dir = Vec3::new(a.cos(), a.sin(), 0.0);
            (0..60).find_map(|i| {
                let d = r.truncate().length() * 0.7 + (3.0 + r.length() * 0.05) * i as f32;
                let eye = (mid + dir * d).truncate().extend(ground + 1.6);
                let cam = Camera::look(eye, mid.truncate().extend(ground + (hi.z - ground) * 0.45));
                fits(&cam).then(|| (clear(eye) - turn.abs() * 0.004, a, cam))
            })
        });
        let Some((_, a, cam)) = tries.max_by(|x, y| x.0.total_cmp(&y.0)).filter(|t| t.0 > 0.35) else { continue };
        let mut s = Settings { lens: OUTSIDE, ..base.clone() };
        light(&mut s, a);
        out.push((format!("外観 {}から", compass(angle.to_radians(), base.north)), cam, s));
    }
    // 上空からは、遮るものがないので必ず加える
    let a = (-50.0f32).to_radians();
    let dir = Vec3::new(a.cos() * 0.8, a.sin() * 0.8, 0.6);
    let cam = (0..80).map(|i| Camera::look(mid + dir * r.length() * (1.0 + 0.08 * i as f32), mid)).find(&fits);
    if let Some(cam) = cam {
        let mut s = Settings { lens: OUTSIDE, upright: false, ..base.clone() };
        light(&mut s, a);
        out.push(("上空から".into(), cam, s));
    }
    out
}

/// 1点からの見通し：いちばん遠くまで見える向きと、その良さ
fn view(world: &World, eye: Vec3) -> Option<(f32, f32)> {
    // 水平に近い32の向きへ光線を飛ばし、12m 先までで、物に当たるまでの距離を調べる
    const RAYS: usize = 32;
    let far: Vec<f32> = (0..RAYS).map(|i| {
        let a = i as f32 / RAYS as f32 * std::f32::consts::TAU;
        world.reach(eye, Vec3::new(a.cos(), a.sin(), -0.02), 12.0).unwrap_or(12.0)
    }).collect();
    // 壁や家具に近すぎる所と、物の中には立たない
    if far.iter().any(|d| *d < 0.35) {
        return None;
    }
    (0..RAYS).map(|i| {
        // 画面に入る範囲の平均。外まで抜ける向きばかりを選ばないように、上限を付ける。
        let sum: f32 = (0..9).map(|k| far[(i + RAYS + k - 4) % RAYS].min(9.0)).sum();
        (i as f32 / RAYS as f32 * std::f32::consts::TAU, sum / 9.0 + far[i].min(9.0) * 0.4)
    }).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// 室内の視点。部屋があれば部屋ごとに、なければ階ごとに、天井のある所から選ぶ。
pub fn inside(world: &World, data: &Data, lo: Vec3, hi: Vec3, base: &Settings) -> Vec<Sight> {
    // 選ぶ視点の数の上限
    const MOST: usize = 8;
    let mut out: Vec<Sight> = vec![];
    let mut add = |name: String, spots: &mut dyn Iterator<Item = Vec3>| {
        // 上に天井、下に床がある位置だけを使う
        let covered = |p: &Vec3| world.reach(*p, Vec3::Z, 9.0).is_some() && world.reach(*p, -Vec3::Z, 2.2).is_some();
        let best = spots.filter(covered).filter_map(|p| view(world, p).map(|v| (p, v))).max_by(|a, b| a.1.1.total_cmp(&b.1.1));
        // 見通しの短い、収納のような所は外す
        let Some((eye, (yaw, _))) = best.filter(|b| b.1.1 > 2.6) else { return };
        let cam = Camera { eye, yaw, pitch: -0.05, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
        out.push((name, cam, Settings { lens: INSIDE, hour: 10.0, ..base.clone() }));
    };
    let mut rooms: Vec<&Room> = data.rooms.values().filter(|r| (6.0..2000.0).contains(&r.area())).collect();
    rooms.sort_by(|a, b| b.area().total_cmp(&a.area()));
    if !rooms.is_empty() {
        // 同じ名前の部屋がいくつもある建物では、1つだけを使う
        let mut names: Vec<&str> = vec![];
        for r in rooms {
            if names.contains(&r.name.as_str()) || names.len() >= MOST {
                continue;
            }
            names.push(&r.name);
            let level = data.levels.get(&r.level);
            let z = (level.map_or(0.0, |l| l.z) / 1000.0) as f32 + 1.5;
            let (a, b) = r.outline.iter().map(|p| DVec2::from(*p)).fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(p), h.max(p)));
            // 部屋を格子に分け、床から 1.5m の高さの点を候補にする
            let step = ((b - a).max_element() / 9.0).max(500.0);
            let grid = (1..20).flat_map(|i| (1..20).map(move |j| (i, j))).map(|(i, j)| a + DVec2::new(i as f64, j as f64) * step - step * 0.4).filter(|q| q.x < b.x && q.y < b.y);
            let mut spots = grid.filter(|q| crate::region::inside(*q, &r.outline)).map(|q| (q / 1000.0).as_vec2().extend(z));
            add(format!("{} {}", level.map_or("", |l| &l.name), r.name), &mut spots);
        }
        return out;
    }
    let levels: Vec<(String, f32)> = data.sorted_levels().iter().map(|l| (l.1.name.clone(), (l.1.z / 1000.0) as f32)).filter(|l| l.1 >= lo.z - 0.5 && l.1 < hi.z - 1.5).collect();
    let every = levels.len().div_ceil(6).max(1);
    for (name, z) in levels.iter().step_by(every) {
        let step = ((hi - lo).truncate().max_element() / 12.0).max(0.8);
        let mut spots = (0..13).flat_map(|i| (0..13).map(move |j| Vec2::new(i as f32 + 0.5, j as f32 + 0.5) * step)).map(|q| (lo.truncate() + q).extend(z + 1.5)).filter(|q| q.x < hi.x && q.y < hi.y);
        add(format!("室内 {name}"), &mut spots);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_true_north() {
        // 右下（南東）から見る。+y が真北から東へ 90 度なら、そこは真の南西になる。
        assert_eq!(compass((-45.0f32).to_radians(), 0.0), "南東");
        assert_eq!(compass((-45.0f32).to_radians(), 90.0), "南西");
        let mut s = Settings::default();
        light(&mut s, (-45.0f32).to_radians());
        assert!((8.0..=14.0).contains(&s.hour), "{}", s.hour);
        light(&mut s, (-135.0f32).to_radians());
        assert!(s.hour > 11.0, "{}", s.hour);
    }
}
