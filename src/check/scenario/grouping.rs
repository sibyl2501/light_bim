//! グループと、保存した視点

use super::*;

/// 建物にある、グループの写しの数の合計
fn copies(ui: &mut Headless) -> usize {
    ui.app().doc.data.groups.values().map(|g| g.copies.len()).sum()
}

/// グループ、等間隔の複写、回転と反転、視点の保存
pub(super) fn grouping(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("group.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.app().opt.arc = false;
    ui.app().opt.offset = 0.0;
    ui.key(Key::K)?;
    clicks(ui, &[(1000.0, 1000.0), (4000.0, 1000.0), (4000.0, 3000.0)])?;
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::SelectAll);
    ui.app().run(Action::Group);
    ensure!(copies(ui) == 1 && walls(ui).len() == 2, "グループにできない: {} {:?}", copies(ui), walls(ui));
    // 5m間隔で2回、2列に複写する
    ui.key(Key::P)?;
    (ui.app().opt.copies, ui.app().opt.rows, ui.app().opt.row_gap) = (2, 2, 4000.0);
    // 部材を選んだままでも、部材の設定ではなく複写の設定が出る
    ensure!(ui.command(json!({ "do": "settings" }))?["tool"] == "Copy" && shows(ui, "tool", "列の間隔")?, "列の間隔の欄が出ない");
    let p = plan(ui, 1000.0, 1000.0);
    click(ui, p)?;
    let p = plan(ui, 6000.0, 1000.0);
    ui.hover(p[0], p[1])?;
    ui.save(&out.join("30-array.png"))?;
    click(ui, p)?;
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ensure!(copies(ui) == 6 && walls(ui).len() == 12, "並べられない: {} {}", copies(ui), walls(ui).len());
    ensure!(walls(ui).contains(&[11000, 5000, 14000, 5000]), "間隔が違う: {:?}", walls(ui));
    // クリックすると写しをまるごと選び、ダブルクリックで中の1つを選ぶ
    ui.app().selected.clear();
    clicks(ui, &[(7500.0, 1000.0)])?;
    ensure!(ui.app().selected.len() == 2, "写しをまるごと選べない: {}", ui.app().selected.len());
    let id = {
        let ids: Vec<Id> = ui.app().selected.iter().copied().collect();
        *ids.iter().find(|i| ui.app().doc.data.elements[*i].path().is_some_and(|p| (p.a.y - p.b.y).abs() < 1.0)).unwrap()
    };
    let p = plan(ui, 7500.0, 1000.0);
    ui.double_click(p[0], p[1])?;
    ensure!(ui.app().selected.iter().copied().collect::<Vec<_>>() == [id], "中の1つを選べない: {}", ui.app().selected.len());
    ui.save(&out.join("31-group.png"))?;
    // 写しの1つを動かすと、すべての写しで動く
    ui.key(Key::G)?;
    clicks(ui, &[(6000.0, 1000.0), (6000.0, 1500.0)])?;
    ensure!(walls(ui).iter().filter(|w| w[1] == w[3] && (w[1] == 1500 || w[1] == 5500)).count() == 6, "写しに反映しない: {:?}", walls(ui));
    // 中を編集している間に描いた壁は、どの写しにもできる
    ui.key(Key::K)?;
    clicks(ui, &[(6000.0, 1500.0), (6000.0, 3000.0)])?;
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ensure!(walls(ui).len() == 18, "写しに壁が加わらない: {}", walls(ui).len());
    ui.app().run(Action::Undo);
    ensure!(walls(ui).len() == 12, "まとめて戻らない: {}", walls(ui).len());
    ui.key(Key::Escape)?;
    ui.key(Key::Escape)?;
    // 90度の回転を繰り返して1周させる
    clicks(ui, &[(2500.0, 1500.0)])?;
    ensure!(ui.app().selected.len() == 2, "編集を終えられない");
    ui.key(Key::Num4)?;
    (ui.app().opt.keep, ui.app().opt.circle, ui.app().opt.copies) = (true, true, 3);
    clicks(ui, &[(-3000.0, -3000.0)])?;
    ensure!(copies(ui) == 9, "回転して複写できない: {}", copies(ui));
    ui.key(Key::Escape)?;
    ui.app().run(Action::Undo);
    // 軸で裏返す
    ui.app().opt.keep = true;
    ui.app().run(Action::Tool(crate::app::Tool::Mirror));
    clicks(ui, &[(0.0, 0.0), (0.0, 3000.0)])?;
    ensure!(walls(ui).contains(&[-4000, 1500, -1000, 1500]), "裏返せない: {:?}", walls(ui));
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::Fit);
    ui.settle()?;
    ui.save(&out.join("32-mirror.png"))?;
    // 1つだけ独立させると、残りの写しとは別に変えられる
    clicks(ui, &[(-2500.0, 1500.0)])?;
    ui.step(vec![])?;
    press(ui, "tool", "独立させる")?;
    ensure!(copies(ui) == 6 && walls(ui).len() == 14, "独立させられない: {}", copies(ui));

    saved_views(ui, dir, out)?;
    (ui.app().opt.copies, ui.app().opt.rows, ui.app().opt.keep, ui.app().opt.circle) = (1, 1, false, false);
    large_group(ui, dir)?;
    roof_group(ui, dir)?;
    println!("グループと視点の試験: 成功");
    Ok(())
}

/// 視点を保存し、動かした後に呼び出す。建物を開き直しても、グループと視点が残ること。
fn saved_views(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    // 視点を保存し、動かした後に呼び出す
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    let cam = ui.app().panes[1].cam;
    ui.app().run(Action::SaveView);
    ui.app().panes[1].cam = crate::camera::Camera::look(glam::Vec3::new(30.0, 30.0, 9.0), glam::Vec3::ZERO);
    ui.app().run(Action::Render);
    ui.settle()?;
    let id = ui.app().doc.data.scenes.iter().find(|s| s.1.name == "視点1").map(|s| *s.0).context("視点が保存されない")?;
    ui.command(json!({ "do": "scene", "id": id }))?;
    ensure!(ui.app().panes[1].cam == cam, "視点が戻らない");
    ui.save(&out.join("33-views.png"))?;
    ui.app().run(Action::Layout(Layout::Plan));
    let path = dir.join("group.lbim");
    ui.app().open(&dir.join("trace-before.lbim"), Some(Template::Empty))?;
    ui.app().open(&path, None)?;
    ensure!(copies(ui) == 6 && ui.app().doc.data.scenes.len() == 1, "開き直すとグループか視点がなくなる");
    Ok(())
}

/// 多くの写しがある建物で、1か所の変更を、すべての写しに反映する時間を測る
fn large_group(ui: &mut Headless, dir: &Path) -> Result<()> {
    // 大きなグループ：RC造の躯体337部材を30か所に並べ、柱を1本動かす
    ui.app().open(&dir.join("group-large.lbim"), Some(Template::Concrete))?;
    ui.app().selected = ui.app().doc.data.elements.keys().copied().collect();
    ui.app().run(Action::Group);
    (ui.app().opt.copies, ui.app().opt.rows, ui.app().opt.row_gap) = (5, 5, 30_000.0);
    ui.app().run(Action::Tool(crate::app::Tool::Copy));
    ui.app().click(DVec3::ZERO, true);
    ui.app().click(DVec3::new(40_000.0, 0.0, 0.0), true);
    let made = ui.app().edit_ms;
    let id = ui.app().doc.data.groups.values().next().unwrap().copies[7].members[0];
    let mut e = ui.app().doc.data.elements[&id].clone();
    e.map_xy(|p| p + glam::DVec2::new(100.0, 0.0));
    ui.app().commit("移動", vec![(id, Some(crate::doc::Item::Element(e)))]);
    println!("グループ {}か所 {}部材: 複写 {made:.1}ms  1本の変更を全体に反映 {:.1}ms", copies(ui), ui.app().doc.data.elements.len(), ui.app().edit_ms);
    ensure!(copies(ui) == 30, "大きなグループを並べられない: {}", copies(ui));
    (ui.app().opt.copies, ui.app().opt.rows) = (1, 1);
    Ok(())
}

/// 小屋組を含むグループでは、元と写しのどちらの勾配を変えても、両方の屋根が作り直されること
fn roof_group(ui: &mut Headless, dir: &Path) -> Result<()> {
    // 小屋組を含むグループ：元の勾配を変えると、写しの屋根も作り直される
    ui.app().open(&dir.join("group-roof.lbim"), Some(Template::House))?;
    ui.app().selected = ui.app().doc.data.elements.keys().copied().collect();
    ui.app().run(Action::Group);
    ui.app().run(Action::Tool(crate::app::Tool::Copy));
    ui.app().click(DVec3::ZERO, true);
    ui.app().click(DVec3::new(20_000.0, 0.0, 0.0), true);
    let (id, mut a) = ui.app().doc.data.roofs.iter().next().map(|r| (*r.0, r.1.clone())).unwrap();
    a.roof.pitch = 8.0;
    let items = crate::build::rebuild_roof(&mut ui.app().doc, id, a).map_err(anyhow::Error::msg)?;
    ui.app().commit("小屋組を作り直し", items);
    let top = |ui: &mut Headless, k: usize| {
        let d = &ui.app().doc.data;
        let c = &d.groups.values().next().unwrap().copies[k];
        (c.members.len(), c.members.iter().flat_map(|m| d.elements[m].points()).map(|p| d.z(p).round() as i64).max())
    };
    let n = ui.app().doc.data.elements.len();
    ensure!(top(ui, 0) == top(ui, 1) && n == top(ui, 0).0 * 2, "写しの屋根がそろわない: {:?} {:?} 全部で {n}", top(ui, 0), top(ui, 1));
    // 写しの側から作り直しても、部材が二重にならない
    let (id, mut a) = ui.app().doc.data.roofs.iter().next_back().map(|r| (*r.0, r.1.clone())).unwrap();
    ensure!(a.roof.pitch == 8.0 && ui.app().doc.data.roofs.len() == 2, "写しの小屋組の情報がそろわない: {}", a.roof.pitch);
    a.roof.pitch = 3.0;
    let items = crate::build::rebuild_roof(&mut ui.app().doc, id, a).map_err(anyhow::Error::msg)?;
    ui.app().commit("小屋組を作り直し", items);
    let n = ui.app().doc.data.elements.len();
    ensure!(top(ui, 0) == top(ui, 1) && n == top(ui, 0).0 * 2, "写しから作り直せない: {:?} {:?} 全部で {n}", top(ui, 0), top(ui, 1));
    Ok(())
}
