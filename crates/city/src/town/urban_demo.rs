//! 実在の地区データを用意しなくても、部品の接地、向き、反復配置を確認できる見本。
//! 単位は Builder に合わせて mm。水面を 0、歩道と橋面を 3000 とする。
use light_bim::build::{self, Builder, Template};
use light_bim::doc::{Doc, Id, Item, Level, Material, Role, Scenery, Section, Type};
use light_bim::parts::Part::*;
use anyhow::{Context, Result};
use glam::{DVec2, DVec3};
use std::collections::HashMap;
use std::path::Path;

/// 運河、遊歩道、歩道橋、バス停などを並べた街区を、新しいファイル file に作る
pub fn create(file: &Path) -> Result<()> {
    std::fs::File::create_new(file).with_context(|| format!("{} を新規作成できません。未使用の名前を指定してください", file.display()))?;
    let mut d = Doc::open(file)?;
    build::create(&mut d, Template::Blank);
    prepare(&mut d);
    let types = build::type_ids(&d.data);
    let mut b = Builder::new(&mut d);
    pave(&mut b, &types);

    let mut place = |p: light_bim::parts::Part, x, y, z, a| {
        b.object(types[p.info().name], DVec3::new(x, y, z), a);
    };
    for sign in [-1., 1.] {
        let angle = sign * -90.;
        for i in -8..8 {
            let y = i as f64 * 4000. + 2000.;
            place(QuayWall, sign * 12500., y, 0., angle);
            if i % 2 == 0 {
                place(DockFender, sign * 11850., y, 350., angle);
                place(MooringPost, sign * 12400., y + 1000., 3000., angle);
            }
            if y.abs() >= 6000. {
                for dy in [-1000., 1000.] {
                    place(PromenadeRail, sign * 12800., y + dy, 3000., angle);
                }
            }
            if i % 2 == 0 {
                place(Tree, sign * 24500., y, 3000., 0.);
                // 西岸の上屋と信号機の区間には街路灯を置かない。
                if sign > 0. || y.abs() > 8000. {
                    place(StreetLamp, if sign > 0. { 16900. } else { -14800. }, y, 3000., sign * 90.);
                }
            }
        }
        place(Footbridge, sign * 6000., 0., 2680., 0.);
        place(WalkSignal, -19000. + sign * 3500., sign * 1750., 3000., angle);
        place(TrafficSignal, -19000. + sign * 3820., sign * 2700., 3000., if sign > 0. { 0. } else { 180. });
        for i in -2..=2 {
            place(WarningTile, -19000. + sign * 3220., i as f64 * 300., 3000., 0.);
        }
    }
    // 中央の橋脚の天端を桁下に合わせる。
    place(BridgePier, 0., 0., -2820., 90.);
    for i in 0..4 {
        place(Boardwalk, 14250., i as f64 * 4000. - 6000., 2680., 90.);
    }
    place(BusShelter, -14300., -5700., 3000., -90.);
    place(NoEntry, -22600., -3200., 3000., 0.);
    place(Guardrail, -22300., -6100., 3000., 90.);
    for i in 0..5 {
        place(Delineator, -21750., -4000. - i as f64 * 1100., 2860., 0.);
        place(Grate, -16180., -4000. - i as f64 * 1000., 2860., 90.);
    }
    for i in 0..7 {
        place(GuidanceTile, -15480. + i as f64 * 300., 0., 3000., 90.);
    }
    place(Car, -20300., -8100., 2860., 180.);
    place(Walker, -4900., -450., 3000., 90.);
    place(Woman, 2800., 600., 3000., -90.);
    place(Person, -15100., -4900., 3000., -90.);
    let items = b.items;
    d.commit("道路と水辺の部品を配置", items);
    Ok(())
}

/// 階、舗装などの符号、見本の視点を加える。
/// 符号の `finish` は仕上げの番号（35 は水面、33 はアスファルトなど）、`tint` はその色で、`create` が置く板の見た目になる。
fn prepare(d: &mut Doc) {
    let water = d.new_id();
    let walk = d.new_id();
    let mut items = vec![
        (water, Some(Item::Level(Level { name: "水面".into(), z: 0. }))),
        (
            walk,
            Some(Item::Level(Level {
                name: "遊歩道".into(),
                z: 3000.,
            })),
        ),
    ];
    for (name, finish, tint) in [
        ("運河", 35, [46, 99, 113]),
        ("歩道", 34, [185, 177, 165]),
        ("車道", 33, [67, 71, 75]),
        ("路面標示", 1, [239, 239, 230]),
    ] {
        let t = Type {
            name: name.into(),
            role: Role::Site,
            material: Material::Panel,
            section: Section::Plate { t: 100. },
            finish,
            tint: Some(tint),
            ..Default::default()
        };
        items.push((d.new_id(), Some(Item::Type(t))));
    }
    for (name, eye, yaw, pitch) in [
        ("運河の上から", [8., -22., 10.], 111., -17.),
        ("バス停と横断歩道", [-18.6, -10., 5.5], 70., -7.),
        ("橋の上", [-13., 0., 4.6], 0., -4.),
    ] {
        let view = Scenery {
            name: name.into(),
            eye,
            yaw: f32::to_radians(yaw),
            pitch: f32::to_radians(pitch),
            hidden: 0,
            range: 0,
            level: walk,
            shot: None,
        };
        items.push((d.new_id(), Some(Item::Scenery(view))));
    }
    d.commit("水面と歩道、見本の視点", items);
}

/// 運河、歩道、車道と、路面の白線。水面から歩道まで 3m、歩道と車道の段差は 14cm。
fn pave(b: &mut Builder, types: &HashMap<String, Id>) {
    let mut plane = |name: &str, x: f64, y: f64, z: f64, w: f64, h: f64| {
        b.slab(
            types[name],
            DVec3::new(x, y, z),
            vec![DVec2::new(x, y), DVec2::new(x + w, y), DVec2::new(x + w, y + h), DVec2::new(x, y + h)],
            DVec2::ZERO,
        );
    };
    plane("運河", -12000., -45000., 0., 24000., 90000.);
    plane("歩道", -38000., -32000., 3000., 16000., 64000.);
    plane("歩道", -16000., -32000., 3000., 3000., 64000.);
    plane("歩道", 15500., -32000., 3000., 19500., 64000.);
    for y in [-32000., 8000.] {
        plane("歩道", 13000., y, 3000., 2500., 24000.);
    }
    plane("車道", -22000., -32000., 2860., 6000., 64000.);
    for i in 0..7 {
        plane("路面標示", -21850. + i as f64 * 850., -1500., 2868., 430., 3000.);
    }
    for i in [-3, -2, -1, 1, 2, 3] {
        plane("路面標示", -19060., i as f64 * 8000. - 2000., 2868., 120., 4000.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urban_demo_uses_every_part_and_preserves_existing_files() {
        let path = crate::temp("urban-demo");
        create(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(create(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let d = Doc::view(&path).unwrap();
        assert_eq!(d.data.scenes.len(), 3);
        let placed: std::collections::HashSet<_> = d.data.elements.values().filter_map(|e| d.data.types[&e.ty].part).collect();
        for p in build::later_parts().filter(|p| !p.part.newest()) {
            assert!(placed.contains(&p.part), "{}", p.name);
        }
        let mut m = light_bim::derive::Model::default();
        let mut scene = light_bim::scene::Scene::default();
        m.rebuild(&d.data, &mut scene);
        let parts = |part| {
            (0..scene.chunks.len())
                .flat_map(|c| scene.chunk_range(c))
                .filter_map(|k| {
                    let e = d.data.elements.get(&scene.ids[k])?;
                    (d.data.types[&e.ty].part == Some(part)).then_some(scene.instances[k])
                })
                .collect::<Vec<_>>()
        };
        let shelter = parts(BusShelter)[0];
        for lamp in parts(StreetLamp) {
            let delta = (glam::Vec3::from(lamp.center) - glam::Vec3::from(shelter.center)).abs();
            assert!(delta.cmpge(lamp.world_half() + shelter.world_half()).any(), "街路灯が上屋と重なる");
        }
        let canal = d.data.elements.iter().find(|(_, e)| d.data.types[&e.ty].name == "運河").unwrap();
        let s = &m.solids(&d.data, &[*canal.0])[0].1;
        assert_eq!(s.center.truncate(), DVec2::ZERO);
        assert_eq!(s.half.x, 12.);
    }
}
