//! 幾何カーネルを使う部材：斜めの切断、傾いた壁、切り口

use super::*;

/// 取り込んだ壁に、画面の操作で開口をあける
pub(super) fn solids(dir: &Path, out: &Path) -> Result<()> {
    use crate::asset::{Asset, Content, Shape3};
    use crate::doc::{Element, Fill, Item, Level, Material, Point, Section, Type};
    let mut ui = Headless::new(&dir.join("solid.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    // 下が厚く、手前の面が傾いた、長さ6m、高さ3mの壁
    let side = [[-0.25, -1.5], [0.15, -1.5], [0.15, 1.5], [-0.05, 1.5]];
    let pos = [-3.0f32, 3.0].iter().flat_map(|x| side.iter().map(move |p| [*x, p[0], p[1]])).collect();
    let idx = vec![0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7];
    let shape = Shape3 { pos, idx, ..Default::default() };
    let d = &mut ui.app().doc;
    let level = d.data.sorted_levels().first().map(|l| l.0);
    let mut items = vec![];
    let level = level.unwrap_or_else(|| {
        let id = d.new_id();
        items.push((id, Some(Item::Level(Level { name: "1F".into(), z: 0.0 }))));
        id
    });
    let (asset, ty, wall) = (d.new_id(), d.new_id(), d.new_id());
    let z = d.data.levels.get(&level).map_or(0.0, |l| l.z);
    items.push((asset, Some(Item::Asset(Asset { name: "壁".into(), content: Content::Shape(shape.into()) }))));
    items.push((ty, Some(Item::Type(Type { name: "取込 壁".into(), role: Role::Wall, material: Material::Panel, section: Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, ..Default::default() }))));
    // 30度回して置く
    let body = Body::Mesh { at: Point { x: 6000.0, y: 6000.0, level, dz: 1500.0 }, angle: 30.0, flip: false, shape: asset, cuts: vec![] };
    items.push((wall, Some(Item::Element(Element { ty, body }))));
    ui.app().commit("壁を置く", items);
    ui.app().run(Action::Layout(Layout::Split));
    ui.app().run(Action::Fit);
    ui.settle()?;
    let cuts = |ui: &mut Headless| match &ui.app().doc.data.elements[&wall].body {
        Body::Mesh { cuts, .. } => cuts.clone(),
        _ => vec![],
    };
    let at = |x: f64, y: f64, z: f64| glam::DQuat::from_rotation_z(30f64.to_radians()) * DVec3::new(x, y, z) + DVec3::new(6000.0, 6000.0, 1500.0);

    // 平面図の壁をクリックして窓を入れる
    ui.key(Key::O)?;
    ui.app().opt.fill = Fill::Sliding;
    ui.app().opt.opening = (1600.0, 1100.0, 900.0);
    let p = at(-1500.0, 0.0, 0.0);
    let p = plan(&mut ui, p.x, p.y);
    click(&mut ui, p)?;
    ensure!(cuts(&mut ui).len() == 1, "平面図のクリックで、取り込んだ壁に開口があかない");
    // 3Dで、手前の傾いた面をクリックしてドアを入れる
    ui.app().opt.fill = Fill::Door;
    ui.app().opt.opening = (900.0, 2100.0, 0.0);
    let q = at(1500.0, -150.0, 0.0) + DVec3::Z * z;
    let eye = q + glam::DQuat::from_rotation_z(30f64.to_radians()) * DVec3::new(-2500.0, -7000.0, 1200.0);
    ui.app().panes[1].cam = crate::camera::Camera::look((eye / 1000.0).as_vec3(), (q / 1000.0).as_vec3());
    ui.settle()?;
    let p = space(&mut ui, q);
    click(&mut ui, p)?;
    ui.settle()?;
    let list = cuts(&mut ui);
    ensure!(list.len() == 2 && list[1].fill == Fill::Door, "3Dのクリックで、取り込んだ壁に開口があかない: {list:?}");
    // 同じ所には、重ねてあけられない
    click(&mut ui, p)?;
    ensure!(cuts(&mut ui).len() == 2, "開口が重なっている");
    ui.key(Key::Escape)?;
    let i = plan(&mut ui, 6000.0, 6000.0);
    click(&mut ui, i)?;
    ui.settle()?;
    ui.save(&out.join("34-solid.png"))?;
    // 右の欄から消し、元に戻す
    ui.find("開口　2か所", 0)?;
    // 1つ目の「削除」は、部材そのものを消すボタン
    let r = ui.find("削除", 1)?.center();
    ui.click(r.x, r.y)?;
    ensure!(cuts(&mut ui).len() == 1, "右の欄から開口を消せない");
    ui.app().run(Action::Undo);
    ui.settle()?;
    ensure!(cuts(&mut ui) == list, "開口の削除を元に戻せない");
    let app = ui.app();
    let checks = app.model.check(&app.doc.data);
    ensure!(checks.is_empty(), "点検: {checks:?}");
    println!("取り込んだ壁の開口の試験: 成功");
    Ok(())
}

/// 壁を傾け、開口をあけ、図面と数量に反映されることを、画面の操作で確かめる
pub(super) fn leaning(dir: &Path, out: &Path) -> Result<()> {
    use crate::doc::Fill;
    let mut ui = Headless::new(&dir.join("lean.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    // 四方を壁で囲む。左回りに描くので、進む向きの左が内側になる。
    ui.key(Key::K)?;
    let ring = [(0.0, 0.0), (6000.0, 0.0), (6000.0, 6000.0), (0.0, 6000.0), (0.0, 0.0)];
    for (x, y) in ring {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ui.key(Key::Escape)?;
    ui.key(Key::Escape)?;
    let ids: Vec<Id> = ui.app().doc.data.elements.iter().filter(|e| matches!(e.1.body, Body::Wall { .. })).map(|e| *e.0).collect();
    ensure!(ids.len() == 4, "壁が4枚置かれない: {}", ids.len());
    let volume = |ui: &mut Headless| ids.iter().map(|i| ui.app().model.net[i].volume).sum::<f64>();
    let before = volume(&mut ui);
    // 右の欄に傾きを入れる
    for (x, y) in [(3000.0, 0.0), (6000.0, 3000.0), (3000.0, 6000.0), (0.0, 3000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
        ui.settle()?;
        let r = ui.find("傾き", 0)?.center();
        let right = ui.app().screen(1).rect.right();
        ui.double_click(right + (1320.0 - right) * 0.85, r.y)?;
        ui.text("15")?;
        ui.key(Key::Enter)?;
        ui.key(Key::Escape)?;
        ui.settle()?;
    }
    let leans: Vec<f64> = ids.iter().map(|i| if let Body::Wall { lean, .. } = ui.app().doc.data.elements[i].body { lean } else { 0.0 }).collect();
    ensure!(leans == [15.0; 4], "右の欄から傾けられない: {leans:?}");
    ensure!(volume(&mut ui) != before, "数量が変わらない");
    // 傾いた面に、平面図と3Dから開口をあける
    ui.key(Key::O)?;
    ui.app().opt.fill = Fill::Sliding;
    ui.app().opt.opening = (1600.0, 1100.0, 900.0);
    let tan = 15f64.to_radians().tan();
    let p = plan(&mut ui, 3000.0, 1200.0 * tan);
    click(&mut ui, p)?;
    ui.app().opt.fill = Fill::Door;
    ui.app().opt.opening = (900.0, 2000.0, 0.0);
    let q = DVec3::new(6000.0 - 1500.0 * tan + 93.0, 3000.0, 1500.0);
    ui.app().panes[1].cam = crate::camera::Camera::look(glam::Vec3::new(16.0, -5.0, 6.0), glam::Vec3::new(3.0, 3.0, 1.2));
    ui.settle()?;
    let p = space(&mut ui, q);
    click(&mut ui, p)?;
    ui.key(Key::Escape)?;
    ui.settle()?;
    let fills: Vec<(Fill, u8)> = ids.iter().filter_map(|i| if let Body::Wall { openings, .. } = &ui.app().doc.data.elements[i].body { openings.first().map(|o| (o.fill, o.flip & 2)) } else { None }).collect();
    ensure!(fills.len() == 2 && fills.contains(&(Fill::Door, 2)), "傾いた壁に開口があかないか、外側から指したドアが外へ開かない: {fills:?}");
    let p = plan(&mut ui, 1000.0, 0.0);
    click(&mut ui, p)?;
    ui.settle()?;
    ui.save(&out.join("35-lean.png"))?;
    let checks = { let app = ui.app(); app.model.check(&app.doc.data) };
    ensure!(checks.is_empty(), "点検: {checks:?}");
    println!("傾いた壁の試験: 成功");
    Ok(())
}

/// 壁の底と基礎の上面が同じ高さでも、部材を置いた順番によらず、平面に切り口が塗られること
pub(super) fn cut_faces(dir: &Path) -> Result<()> {
    use crate::build::{Builder, corners, type_ids};
    use glam::DVec2;
    for wall_first in [true, false] {
        let mut ui = Headless::new(&dir.join(format!("cut-{wall_first}.lbim")), 1320.0, 820.0, 1.0)?;
        ui.key(Key::Escape)?;
        let doc = &mut ui.app().doc;
        let ty = type_ids(&doc.data);
        let mut b = Builder::new(doc);
        for wall in [wall_first, !wall_first] {
            if wall {
                b.wall(ty["W18"], DVec3::new(0.0, 6000.0, 0.0), DVec2::new(18_000.0, 6000.0), 3500.0, vec![]);
            } else {
                b.slab(ty["FS べた基礎"], DVec3::ZERO, corners(DVec2::ZERO, DVec2::new(18_000.0, 12_000.0)), DVec2::ZERO);
            }
        }
        let items = b.items;
        ui.app().commit("壁と基礎", items);
        ui.app().panes[0].cam.ortho = 4.0;
        ui.settle()?;
        // 壁の芯には通り芯の線が重なるので、厚さ180mmの中で少しずらす
        let p = plan(&mut ui, 7500.0, 6050.0);
        let rgb = ui.pixel(p[0] as u32, p[1] as u32)?;
        let floor = plan(&mut ui, 7500.0, 5000.0);
        let base = ui.pixel(floor[0] as u32, floor[1] as u32)?;
        ensure!(rgb[0] < 80 && base[0] > 100, "切り口が塗られない（壁が先: {wall_first}）: 壁 {rgb:?} 基礎 {base:?}");
    }
    Ok(())
}
