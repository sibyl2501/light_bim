//! 壁とカーテンウォールの上下端を、階の高さからずらして置く操作。柱は basics.rs の frame で確かめる。

use super::*;
use crate::doc::{Data, Element, Item};

/// 部材の、下端と上端の高さ（mm）
fn span(d: &Data, e: &Element) -> [f64; 2] {
    let p = e.points();
    [d.z(p[0]), d.z(p[2])]
}

/// 最後に置いた部材
fn newest(ui: &mut Headless) -> Element {
    ui.app().doc.data.elements.iter().max_by_key(|e| *e.0).unwrap().1.clone()
}

pub(super) fn heights(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("heights.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    let (level, up) = {
        let a = ui.app();
        (a.level, a.doc.data.level_above(a.level, 1).context("上の階がない")?)
    };
    let (z, above) = { let d = &ui.app().doc.data; (d.levels[&level].z, d.levels[&up].z) };

    // 壁4枚で囲む。下端を200mm下げ、上端を100mm上げる。
    ui.key(Key::K)?;
    ui.app().opt.wall = [-200.0, 100.0];
    clicks(ui, &[(0.0, 0.0), (6000.0, 0.0), (6000.0, 6000.0), (0.0, 6000.0), (0.0, 0.0)])?;
    ui.save(&out.join("44-heights-wall.png"))?;
    ui.key(Key::Escape)?;
    ensure!(count(ui, Role::Wall) == 4, "壁が4枚にならない: {}", count(ui, Role::Wall));
    let d = &ui.app().doc.data;
    for e in d.elements.values() {
        let p = e.points();
        ensure!([p[0], p[1], p[2]].map(|p| (p.level, p.dz)) == [(level, -200.0), (level, -200.0), (up, 100.0)], "壁の上下端: {p:?}");
    }
    // 下端が床より低くても、部屋の範囲を見つけられる
    ui.app().run(Action::AutoRooms);
    ensure!(ui.app().doc.data.rooms.len() == 1, "ずらした壁で囲んだ範囲が、部屋にならない");

    // 3Dで、ずらした壁の端から描き始めても、ずれは二重に加わらない
    ui.key(Key::K)?;
    let corner = DVec3::new(6000.0, 0.0, z - 200.0);
    let (a, b) = (space(ui, corner), space(ui, DVec3::new(12000.0, 0.0, z - 200.0)));
    click(ui, a)?;
    let from = ui.app().input.points.first().copied().context("3Dで始点を入力できない")?;
    ensure!(from.distance(corner) < 1.0, "3Dで壁の端に合わない: {from:?}");
    click(ui, b)?;
    ui.key(Key::Escape)?;
    let e = newest(ui);
    ensure!(count(ui, Role::Wall) == 5 && span(&ui.app().doc.data, &e) == [z - 200.0, above + 100.0], "3Dで続けた壁の上下端: {:?}", e.points());

    // 階高を変えると、ずれを保ったまま上端が動く
    let mut l = ui.app().doc.data.levels[&up].clone();
    l.z += 250.0;
    ui.app().commit("階高を変更", vec![(up, Some(Item::Level(l)))]);
    ensure!(span(&ui.app().doc.data, &e) == [z - 200.0, above + 350.0], "階高を変えても壁の上端が動かない");
    ui.app().run(Action::Undo);

    // カーテンウォールは、壁とは別のずれを使う
    ui.key(Key::L)?;
    ui.app().opt.glass = [300.0, -500.0];
    clicks(ui, &[(0.0, 9000.0), (6000.0, 9000.0)])?;
    ui.key(Key::Escape)?;
    let e = newest(ui);
    ensure!(matches!(e.body, Body::Curtain { .. }) && span(&ui.app().doc.data, &e) == [z + 300.0, above - 500.0], "カーテンウォールの上下端: {:?}", e.points());
    ui.settle()?;
    ui.save(&out.join("44b-heights-curtain.png"))?;

    // 上端が下端より低くなるときは置かない
    let n = ui.app().doc.data.elements.len();
    ui.app().opt.glass = [0.0, z - above];
    clicks(ui, &[(0.0, 12000.0), (6000.0, 12000.0)])?;
    ui.key(Key::Escape)?;
    ui.key(Key::K)?;
    ui.app().opt.wall = [above - z + 100.0, 0.0];
    clicks(ui, &[(0.0, 12000.0), (6000.0, 12000.0)])?;
    ui.key(Key::Escape)?;
    ensure!(ui.app().doc.data.elements.len() == n, "上下が逆の壁かカーテンウォールが置かれた");

    // ずれが下の階との差と同じでも、作業中の階を基準にする
    let low = ui.app().doc.new_id();
    let mut l = ui.app().doc.data.levels[&level].clone();
    (l.name, l.z) = ("GL".into(), z - 300.0);
    ui.app().commit("階を追加", vec![(low, Some(Item::Level(l)))]);
    ui.key(Key::K)?;
    ui.app().opt.wall = [300.0, 0.0];
    clicks(ui, &[(0.0, 12000.0), (6000.0, 12000.0)])?;
    ui.key(Key::Escape)?;
    let e = newest(ui);
    ensure!(span(&ui.app().doc.data, &e) == [z + 300.0, above], "下の階が基準になった: {:?}", e.points());

    // ずれがなければ、階から階まで
    ui.key(Key::K)?;
    ui.app().opt.wall = [0.0; 2];
    clicks(ui, &[(0.0, 10_500.0), (6000.0, 10_500.0)])?;
    ui.key(Key::Escape)?;
    let e = newest(ui);
    ensure!(span(&ui.app().doc.data, &e) == [z, above], "ずれのない壁の上下端: {:?}", e.points());
    ui.app().opt.glass = [0.0; 2];
    Ok(())
}
