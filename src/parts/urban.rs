//! 街路と水辺の部品。寸法は mm で形の比率を定め、build が指定した外寸に合わせる。
//! 正面は -Y。繰り返し配置しても共通の形を使えるように、配置場所には依存しない。
use super::*;

/// (x, y) に立つ、bottom から top までの丸い柱。r は半径。
fn post(m: &mut Mesh, x: f32, y: f32, r: f32, bottom: f32, top: f32, mat: u8) {
    m.with(mat, |m| m.cylinder(x, y, r, bottom, top, 10));
}

// 信号は静止した景観用。赤だけを着色し、照明の計算には加えない。
pub(super) fn signal(m: &mut Mesh, pedestrian: bool) {
    let (x, h, bottom, r) = if pedestrian { (175., 3000., 2320., 50.) } else { (650., 5200., 4750., 75.) };
    post(m, 0., r, r, 0., bottom, GALV);
    post(m, 0., r, r * 1.32, 0., 240., DARK);
    cube(m, [-x, -80., bottom], [x, 150., h], DARK);
    if pedestrian {
        for (z, mat) in [(2490., SCREEN), (2830., RED)] {
            cube(m, [-134., -94., z - 135.], [134., -80., z + 135.], mat);
            cube(m, [-145., -200., z + 135.], [145., -80., z + 153.], FRAME);
        }
        // 上段の立ち姿
        m.stand(&circle(0., 2900., 27., 8), -100., -94., WHITE);
        cube(m, [-36., -100., 2790.], [36., -94., 2865.], WHITE);
        for a in [-22., 22.] {
            cube(m, [a - 12., -100., 2720.], [a + 12., -94., 2790.], WHITE);
        }
    } else {
        for (a, mat) in [(-420., SCREEN), (0., SCREEN), (420., RED)] {
            m.stand(&circle(a, 4975., 162., 16), -102., -80., mat);
            cube(m, [a - 178., -330., 5140.], [a + 178., -80., 5165.], FRAME);
        }
    }
}

/// 車両進入禁止の標識
pub(super) fn no_entry(m: &mut Mesh) {
    post(m, 0., 0., 38., 0., 2590., GALV);
    m.stand(&circle(0., 2400., 300., 24), -60., -38., WHITE);
    m.stand(&circle(0., 2400., 280., 24), -64., -60., RED);
    cube(m, [-210., -67., 2346.], [210., -64., 2454.], WHITE);
}

/// ガードレール
pub(super) fn guardrail(m: &mut Mesh) {
    for x in [-1000., 1000.] {
        post(m, x, 0., 65., 0., 835., GALV);
        post(m, x, 0., 69., 835., 850., WHITE);
    }
    // 波形の鋼板を長手方向へ押し出す。
    let strip = [[-65., 830.], [-160., 740.], [-85., 650.], [-160., 560.], [-65., 470.]];
    let section: Vec<_> = strip.iter().copied().chain(strip.iter().rev().map(|[y, z]| [y - 10., *z])).collect();
    m.with(WHITE, |m| m.extrude(&section, &[], -2000., 2000., |y, z, x| [x, y, z]));
}

/// 点字ブロック。warning なら点の並ぶ警告用、そうでなければ線の並ぶ誘導用。
pub(super) fn tile(m: &mut Mesh, warning: bool) {
    cube(m, [-150., -150., 0.], [150., 150., 35.], BASE);
    if warning {
        for i in -2..=2 {
            for j in -2..=2 {
                m.with(BASE, |m| m.cylinder(i as f32 * 55., j as f32 * 55., 11., 35., 40., 6));
            }
        }
    } else {
        for x in [-90., -30., 30., 90.] {
            cube(m, [x - 10., -135., 35.], [x + 10., 135., 40.], BASE);
        }
    }
}

/// バス停の上屋
pub(super) fn shelter(m: &mut Mesh) {
    for x in [-1900., 0., 1900.] {
        cube(m, [x - 50., 570., 0.], [x + 50., 670., 2550.], FRAME);
        cube(m, [x - 40., -730., 2460.], [x + 40., 570., 2550.], FRAME);
    }
    for x in [-950., 950.] {
        cube(m, [x - 900., 612., 180.], [x + 900., 628., 2370.], GLASS);
        cube(m, [x - 900., 600., 1290.], [x + 900., 612., 1350.], WHITE);
    }
    cube(m, [-2100., -850., 2550.], [2100., 850., 2700.], FRAME_SILVER);
    for x in [-1100., 1100.] {
        cube(m, [x - 50., 20., 0.], [x + 50., 350., 395.], FRAME);
    }
    for y in [20., 180., 340.] {
        cube(m, [-1500., y - 70., 395.], [1500., y + 70., 450.], WOOD);
    }
}

/// 赤と白の縞の、車線を分けるポール
pub(super) fn delineator(m: &mut Mesh) {
    post(m, 0., 0., 100., 0., 45., RUBBER);
    for (a, b, mat) in [(45., 550., RED), (550., 630., WHITE), (630., 680., RED), (680., 760., WHITE), (760., 820., RED)] {
        post(m, 0., 0., 45., a, b, mat);
    }
}

/// 側溝の格子のふた
pub(super) fn grate(m: &mut Mesh) {
    for y in [-165., 165.] {
        cube(m, [-500., y - 10., 0.], [500., y + 10., 45.], FRAME);
    }
    for i in -12..=12 {
        let x = i as f32 * 41.;
        cube(m, [x - 8., -155., 0.], [x + 8., 155., 45.], GALV);
    }
}

/// トラス歩道橋
pub(super) fn bridge(m: &mut Mesh) {
    cube(m, [-6000., -1400., 180.], [6000., 1400., 320.], WOOD);
    for x in -3..=3 {
        let x = x as f32 * 1960.;
        cube(m, [x - 70., -1400., 0.], [x + 70., 1400., 180.], GALV);
    }
    for y in [-1500., 1500.] {
        for (lo, hi) in [(0., 320.), (2200., 2400.)] {
            cube(m, [-6000., y - 100., lo], [6000., y + 100., hi], BASE);
        }
        for x in [-5920., 5920.] {
            cube(m, [x - 80., y - 80., 320.], [x + 80., y + 80., 2200.], BASE);
        }
        for i in 0..8 {
            let x = -5920. + i as f32 * 1480.;
            let (a, b) = if i % 2 == 0 { (290., 2230.) } else { (2230., 290.) };
            m.with(BASE, |m| m.bar([x, y, a], [x + 1480., y, b], 85.));
        }
        let inner = y * 0.92;
        for z in [700., 1050., 1420.] {
            cube(m, [-6000., inner - 20., z - 20.], [6000., inner + 20., z + 20.], GALV);
        }
        for i in -4..=4 {
            let x = i as f32 * 1480.;
            cube(m, [x - 22., inner - 20., 320.], [x + 22., inner + 20., 1400.], GALV);
        }
    }
}

/// 橋脚
pub(super) fn pier(m: &mut Mesh) {
    m.stand(
        &[
            [-850., 0.],
            [850., 0.],
            [850., 3750.],
            [2500., 4820.],
            [2500., 5500.],
            [-2500., 5500.],
            [-2500., 4820.],
            [-850., 3750.],
        ],
        -750.,
        750.,
        BASE,
    );
}

pub(super) fn deck(m: &mut Mesh) {
    for y in [-1050., 0., 1050.] {
        cube(m, [-2000., y - 70., 0.], [2000., y + 70., 250.], FRAME);
    }
    for i in -12..=12 {
        let x = i as f32 * 160.;
        cube(m, [x - 77., -1250., 250.], [x + 77., 1250., 320.], WOOD);
    }
}

pub(super) fn quay(m: &mut Mesh) {
    cube(m, [-2000., -420., 0.], [2000., 500., 2720.], BASE);
    cube(m, [-2000., -500., 2720.], [2000., 500., 3000.], STONE);
    for x in [-1640., 1640.] {
        cube(m, [x - 160., -485., 320.], [x + 160., -420., 2720.], DARK);
    }
}

pub(super) fn mooring(m: &mut Mesh) {
    cube(m, [-310., -225., 0.], [310., 225., 65.], DARK);
    for x in [-150., 150.] {
        post(m, x, 0., 105., 65., 452., DARK);
        post(m, x, 0., 143., 452., 530., DARK);
    }
}

pub(super) fn fender(m: &mut Mesh) {
    for x in [-175., 175.] {
        cube(m, [x - 75., 95., 0.], [x + 75., 150., 1800.], GALV);
        cube(m, [x - 50., -50., 0.], [x + 50., 95., 1800.], RUBBER);
    }
    cube(m, [-250., -150., 0.], [250., -50., 1800.], RUBBER);
}

pub(super) fn railing(m: &mut Mesh) {
    for x in [-960., 960.] {
        cube(m, [x - 40., -50., 0.], [x + 40., 50., 1040.], FRAME);
    }
    for z in [150., 935., 1070.] {
        cube(m, [-1000., -40., z - 30.], [1000., 40., z + 30.], FRAME);
    }
    for i in -6..=6 {
        let x = i as f32 * 140.;
        cube(m, [x - 12., -12., 180.], [x + 12., 12., 905.], GALV);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{self, Builder, Template};
    use crate::doc::{Doc, Item, tests::temp};
    use glam::DVec3;

    #[test]
    fn urban_parts_have_bounded_geometry() {
        assert_eq!(Part::DeskLamp as u8, 91);
        let mut total = 0;
        for p in build::later_parts().filter(|p| !p.part.newest()) {
            let [x, y, z] = p.size.map(|v| (v / 1000.) as f32);
            let m = build(p.part, x, y, z);
            assert!(m.triangles() <= 800, "{}", p.name);
            for t in m.idx.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(m.pos[t[i] as usize]));
                assert!((b - a).cross(c - a).length_squared() > 0., "{}", p.name);
            }
            total += m.triangles();
            println!("{}: {} 三角形", p.name, m.triangles());
        }
        assert!(total <= 5000);
    }

    #[test]
    fn urban_presets_are_opt_in_for_existing_files() {
        let path = temp("urban-upgrade");
        let version = || {
            crate::save::connect(&path)
                .unwrap()
                .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap()
        };
        {
            let mut d = Doc::open(&path).unwrap();
            let items = crate::make::presets::presets().into_iter().map(|t| (d.new_id(), Some(Item::Type(t)))).collect();
            d.commit("従来の符号", items);
        }
        {
            let d = Doc::open(&path).unwrap();
            assert!(build::missing_presets(&d.data).is_empty());
            assert_eq!(build::missing_parts(&d.data).len(), build::later_parts().count());
        }
        assert_eq!(version(), 9);
        {
            let mut d = Doc::open(&path).unwrap();
            let items = build::missing_parts(&d.data).into_iter().map(|t| (d.new_id(), Some(Item::Type(t)))).collect();
            d.commit("都市部品を追加", items);
        }
        assert_eq!(version(), 14);
        {
            let mut d = Doc::open(&path).unwrap();
            assert!(build::missing_parts(&d.data).is_empty());
            assert!(build::missing_presets(&d.data).is_empty());
            d.travel(false).unwrap();
            assert_eq!(build::missing_parts(&d.data).len(), build::later_parts().count());
        }
        assert_eq!(version(), 14);
        let mut d = Doc::open(&path).unwrap();
        d.travel(true).unwrap();
        assert!(build::missing_parts(&d.data).is_empty());
    }

    fn measure(copies: usize) -> (usize, usize, usize) {
        let path = temp("urban-share");
        let mut d = Doc::open(&path).unwrap();
        build::create(&mut d, Template::Empty);
        let mut empty = crate::derive::Model::default();
        empty.rebuild(&d.data, &mut crate::scene::Scene::default());
        assert_eq!(empty.shape_count(), 0);
        let types = build::type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        for j in 0..copies {
            for (i, p) in build::later_parts().filter(|p| !p.part.newest()).enumerate() {
                b.object(types[p.name], DVec3::new(i as f64 * 15000., j as f64 * 16000., 0.), (j % 8) as f64 * 45.);
            }
        }
        let items = b.items;
        d.commit("都市部品の反復", items);
        drop(d);
        let d = Doc::view(&path).unwrap();
        let mut m = crate::derive::Model::default();
        let mut scene = crate::scene::Scene::default();
        m.rebuild(&d.data, &mut scene);
        assert_eq!(m.shape_count(), 16);
        assert_eq!(d.data.elements.len(), 16 * copies);
        let w = crate::render::World::new(&scene, &m, 0, crate::engine::NO_CLIP, 0.).unwrap();
        println!(
            "{} 部材 / {} 形状 / {} 三角形 / World {} bytes",
            d.data.elements.len(),
            m.shape_count(),
            w.triangles(),
            w.bytes()
        );
        (m.shape_count(), w.triangles(), w.bytes())
    }

    #[test]
    fn urban_geometry_is_shared_across_rotations() {
        let single = measure(1);
        let repeated = measure(100);
        assert_eq!(single.0, repeated.0);
        assert_eq!(single.1, repeated.1);
        assert!(repeated.2 - single.2 <= 256 * (1600 - 16));
    }
}
