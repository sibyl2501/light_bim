//! 画面に出さずに、実際のクリックとキー入力で編集操作を試す。結果の画像も残す。

use crate::app::{Action, Headless, Layout, Speed};
use crate::build::{RoofKind, Template, Twist};
use crate::doc::{Body, Id, Role};
use crate::ifc_read::How;
use anyhow::{Context, Result, ensure};
use egui::{Key, Modifiers, PointerButton};
use glam::DVec3;
use std::path::Path;

/// 平面上の点（mm）を画面の位置に直す
fn plan(ui: &mut Headless, x: f64, y: f64) -> [f32; 2] {
    let s = ui.app().screen(0);
    let p = s.at(DVec3::new(x, y, 0.0)).map_or(egui::Pos2::ZERO, |p| p.0);
    [p.x, p.y]
}

fn space(ui: &mut Headless, p: DVec3) -> [f32; 2] {
    let s = ui.app().screen(1);
    let p = s.at(p).map_or(egui::Pos2::ZERO, |p| p.0);
    [p.x, p.y]
}

fn count(ui: &mut Headless, role: Role) -> usize {
    let d = &ui.app().doc.data;
    d.elements.values().filter(|e| d.types[&e.ty].role == role).count()
}

fn click(ui: &mut Headless, p: [f32; 2]) -> Result<()> {
    ui.click(p[0], p[1])
}

/// 操作の自動確認（ui-test）。実際のクリックとキー入力で一通り操作し、結果を確かめて画像を残す。
pub fn run(out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let dir = out.join("files");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    cut_faces(&dir)?;
    solids(&dir, out)?;
    leaning(&dir, out)?;
    let mut ui = Headless::new(&dir.join("edit.lbim"), 1320.0, 820.0, 2.0)?;
    ui.settle()?;
    ui.save(&out.join("01-new.png"))?;
    ui.key(Key::Escape)?;
    ui.settle()?;
    ui.save(&out.join("01b-plan.png"))?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;

    let before = frame(&mut ui, out)?;
    // 開き直しても同じ内容で、続けて元に戻せる
    let saved = ui.app().doc.data.elements.clone();
    drop(ui);
    let mut ui = Headless::new(&dir.join("edit.lbim"), 1320.0, 820.0, 2.0)?;
    ensure!(ui.app().doc.data.elements == saved, "保存した内容と違う");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.elements.len() == before, "開き直した後に元へ戻せない");

    curves(&mut ui, &dir, out)?;
    sheets(&mut ui, &dir, out)?;
    parts(&mut ui, out)?;
    quick_render(&mut ui, out)?;
    tabs(&mut ui, &dir, out)?;
    finishing(&mut ui, &dir, out)?;
    editing(&mut ui, &dir, out)?;
    background(&mut ui, &dir, out)?;
    trackpad(&mut ui, &dir, out)?;
    viewer(&dir, out)?;
    models(&dir, out)?;
    grouping(&mut ui, &dir, out)?;
    exchange(&mut ui, &dir, out)?;
    println!("操作の確認はすべて成功  画像: {}", out.display());
    Ok(())
}

/// 柱、梁、壁、床を描き、複写、元に戻す操作、3Dでの操作、符号の変更を試す。戻り値は、最後の操作の前の部材の数。
fn frame(ui: &mut Headless, out: &Path) -> Result<usize> {
    // 柱：通り芯の交点の近くをクリックすると、交点に立つ
    ui.key(Key::C)?;
    let p = plan(ui, 0.0, 0.0);
    ui.click(p[0] + 5.0, p[1] - 4.0)?;
    ensure!(count(ui, Role::Column) == 1, "柱が置かれない");
    let e = ui.app().doc.data.elements.values().next().unwrap().clone();
    ensure!(e.points()[0].xy() == glam::DVec2::ZERO, "通り芯に吸着しない: {:?}", e.points()[0]);

    // 一括配置：すでにある1本は重ならない
    ui.app().run(Action::GridColumns);
    ensure!(count(ui, Role::Column) == 12, "柱の一括配置: {}", count(ui, Role::Column));

    // 梁：始点をクリックし、右へ向けて数値を打つ
    ui.key(Key::B)?;
    ui.app().opt.upper = true;
    let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 4000.0, 100.0));
    click(ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.text("6000")?;
    ui.save(&out.join("02-beam.png"))?;
    ui.key(Key::Enter)?;
    let d = &ui.app().doc.data;
    let beam = d.elements.values().find(|e| d.types[&e.ty].role == Role::Girder).cloned();
    let Some(Body::Member { a, b, .. }) = beam.map(|b| b.body) else { anyhow::bail!("梁が置かれない") };
    ensure!((b.x - a.x, b.y - a.y, d.z(&b)) == (6000.0, 0.0, 3500.0), "梁の位置: {a:?} {b:?}");
    // 続けて次の梁を描ける。Esc で終える。
    let c = plan(ui, 6000.0, 6000.0);
    click(ui, c)?;
    ui.key(Key::Escape)?;
    ensure!(count(ui, Role::Girder) == 2, "続けて描けない");
    ui.app().run(Action::GridBeams);
    ensure!(count(ui, Role::Girder) == 17, "梁の一括配置: {}", count(ui, Role::Girder));

    // 壁と開口
    ui.key(Key::K)?;
    let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 0.0, 6000.0));
    click(ui, a)?;
    click(ui, b)?;
    ui.key(Key::Escape)?;
    ui.key(Key::O)?;
    let p = plan(ui, 0.0, 3000.0);
    click(ui, p)?;
    let d = &ui.app().doc.data;
    let holes: usize = d.elements.values().map(|e| if let Body::Wall { openings, .. } = &e.body { openings.len() } else { 0 }).sum();
    ensure!(holes == 1, "開口があかない");

    // 床：長方形
    ui.key(Key::F)?;
    let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 18000.0, 12000.0));
    click(ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.save(&out.join("03-slab.png"))?;
    click(ui, b)?;
    ensure!(count(ui, Role::Floor) == 1, "床が張れない");

    // 多角形の床。最初の点に戻って閉じる。
    ui.app().run(Action::LevelUp);
    ui.app().opt.shape = crate::app::Shape::Polygon;
    for (x, y) in [(0.0, 0.0), (12000.0, 0.0), (18000.0, 6000.0), (0.0, 12000.0), (0.0, 0.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ensure!(count(ui, Role::Floor) == 2, "多角形の床が閉じない");
    ui.app().run(Action::LevelDown);

    // 範囲選択 → 上の階へ複写 → 元に戻す → やり直す
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    let (a, b) = (plan(ui, -2500.0, 14500.0), plan(ui, 20500.0, -2500.0));
    ui.drag(a, b, PointerButton::Primary)?;
    ensure!(ui.app().selected.len() >= 13, "範囲選択: {}", ui.app().selected.len());
    ui.app().run(Action::Layout(Layout::Split));
    let n = ui.app().doc.data.elements.len();
    let ids: Vec<_> = ui.app().selected.iter().copied().collect();
    let items = {
        let level = ui.app().level;
        crate::build::copy_levels(&mut ui.app().doc, &ids, 1, 1, level, Twist::NONE)
    };
    ui.app().commit("上の階へ複写", items);
    let m = ui.app().doc.data.elements.len();
    ensure!(m == n + ids.len(), "複写: {n} → {m}");
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::Z)?;
    ensure!(ui.app().doc.data.elements.len() == n, "元に戻らない");
    ui.modifiers = Modifiers::COMMAND | Modifiers::SHIFT;
    ui.key(Key::Z)?;
    ui.modifiers = Modifiers::NONE;
    ensure!(ui.app().doc.data.elements.len() == m, "やり直せない");
    ui.save(&out.join("04-copied.png"))?;

    // 3D：柱の頭どうしを結んで斜材を架ける
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ui.key(Key::X)?;
    let (a, b) = (space(ui, DVec3::new(18000.0, 0.0, 0.0)), space(ui, DVec3::new(18000.0, 6000.0, 7000.0)));
    click(ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.save(&out.join("05-brace.png"))?;
    click(ui, b)?;
    let d = &ui.app().doc.data;
    let brace = d.elements.values().find(|e| d.types[&e.ty].role == Role::Brace).cloned();
    let Some(Body::Member { a, b, .. }) = brace.map(|b| b.body) else { anyhow::bail!("斜材が置かれない") };
    ensure!((d.z(&a), d.z(&b)) == (0.0, 7000.0), "3Dのスナップ: {a:?} {b:?}");

    // 3D：部材をクリックして選び、削除する
    ui.key(Key::V)?;
    let before = ui.app().doc.data.elements.len();
    let p = space(ui, DVec3::new(0.0, 0.0, 5000.0));
    click(ui, p)?;
    ensure!(ui.app().selected.len() == 1, "3Dで選べない");
    ui.save(&out.join("06-selected.png"))?;

    // 右の欄で「せい」を打ち替えると、同じ符号の柱すべてが変わる
    let c1 = *ui.app().selected.iter().next().unwrap();
    let ty = ui.app().doc.data.elements[&c1].ty;
    let height = |ui: &mut Headless| ui.app().doc.data.types[&ty].section.size().1;
    let c = ui.find("せい", 0)?.center();
    ui.click(1290.0, c.y)?;
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::A)?;
    ui.modifiers = Modifiers::NONE;
    ui.text("500*2")?;
    ensure!(ui.app().selected.len() == 1, "欄に打った文字が図面の操作になった");
    ui.key(Key::Enter)?;
    ui.step(vec![])?;
    ensure!(height(ui) == 1000.0, "断面を変えられない: {}", height(ui));
    ui.save(&out.join("06b-section.png"))?;
    ui.app().run(Action::Undo);
    ensure!(height(ui) == 800.0, "断面の変更を1回で戻せない");
    ui.key(Key::Backspace)?;
    ensure!(ui.app().doc.data.elements.len() == before - 1, "削除できない");

    // 視点の操作
    let eye = ui.app().panes[1].cam.eye;
    ui.drag([700.0, 400.0], [820.0, 360.0], PointerButton::Primary)?;
    ensure!(ui.app().panes[1].cam.eye.distance(eye) > 1.0, "視点が回らない");
    let eye = ui.app().panes[1].cam.eye;
    ui.scroll(60.0)?;
    ensure!(ui.app().panes[1].cam.eye.distance(eye) > 0.5, "拡大できない");

    // 機能検索：ひらがなで探して実行する
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::K)?;
    ui.modifiers = Modifiers::NONE;
    ui.step(vec![])?;
    ui.text("てんけん")?;
    ui.save(&out.join("07-palette.png"))?;
    ui.key(Key::Enter)?;
    ui.save(&out.join("08-check.png"))?;
    Ok(before)
}

/// 割付、小屋組、円弧、多角形の床、寄棟、ヴォールト
fn curves(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    // 空の建物に、割付・移動・小屋組を試す
    ui.app().open(&dir.join("tools.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.key(Key::R)?;
    ui.app().opt.pitch = 1000.0;
    for (x, y) in [(0.0, 0.0), (6000.0, 0.0), (0.0, 6000.0), (6000.0, 6000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ensure!(count(ui, Role::Beam) == 7, "割付: {}", count(ui, Role::Beam));
    ui.key(Key::V)?;
    ui.app().run(Action::SelectAll);
    ui.key(Key::G)?;
    let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 3000.0, 0.0));
    click(ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.text("１２０００")?;
    ui.key(Key::Enter)?;
    let xs = ui.app().doc.data.elements.values().map(|e| e.points()[0].x).fold(f64::MAX, f64::min);
    ensure!(xs == 12_000.0, "全角の数字で12m動かせない: {xs}");
    ui.key(Key::Y)?;
    ui.app().opt.roof = RoofKind::Shed;
    for (x, y) in [(0.0, 0.0), (6000.0, 6000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ensure!(count(ui, Role::Rafter) > 10 && count(ui, Role::Roof) == 1, "小屋組ができない");
    ui.app().run(Action::Layout(Layout::Split));
    ui.app().run(Action::Fit);
    ui.save(&out.join("09-roof.png"))?;

    // 曲線：円弧の壁に窓、円弧の梁、円形の床、カーテンウォール
    ui.app().open(&dir.join("curves.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.app().opt.arc = true;
    ui.key(Key::K)?;
    for (x, y) in [(0.0, 0.0), (12000.0, 0.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    let p = plan(ui, 6000.0, -2500.0);
    ui.hover(p[0], p[1])?;
    ui.text("3000")?;
    ui.save(&out.join("11-arc.png"))?;
    ui.key(Key::Enter)?;
    ui.key(Key::Escape)?;
    let wall = ui.app().doc.data.elements.values().find_map(|e| if let Body::Wall { bulge, .. } = e.body { Some(bulge) } else { None });
    ensure!(wall.is_some_and(|b| (b - 0.5).abs() < 1e-9), "矢高3mの円弧にならない: {wall:?}");
    ui.key(Key::O)?;
    let p = plan(ui, 6000.0, -3000.0);
    click(ui, p)?;
    let hole = ui.app().doc.data.elements.values().find_map(|e| if let Body::Wall { openings, .. } = &e.body { openings.first().copied() } else { None });
    ensure!(hole.is_some_and(|o| o.fill == crate::doc::Fill::Sliding), "円弧の壁に窓が入らない");
    ui.key(Key::L)?;
    for (x, y) in [(0.0, 12000.0), (12000.0, 12000.0), (6000.0, 15000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ui.key(Key::Escape)?;
    ensure!(count(ui, Role::Curtain) == 1, "カーテンウォールが置けない");
    ui.app().opt.arc = false;
    ui.key(Key::F)?;
    ui.app().opt.shape = crate::app::Shape::Circle;
    for (x, y) in [(6000.0, 6000.0), (12000.0, 6000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    // 多角形の床の1辺を円弧にする
    ui.app().run(Action::LevelUp);
    ui.app().opt.shape = crate::app::Shape::Polygon;
    for (x, y) in [(0.0, 0.0), (0.0, 12000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ui.app().opt.arc = true;
    for (x, y) in [(12000.0, 12000.0), (6000.0, 15000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ui.app().opt.arc = false;
    for (x, y) in [(12000.0, 0.0), (0.0, 0.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    let corners = ui.app().doc.data.elements.values().filter_map(|e| if let Body::Slab { outline, .. } = &e.body { Some(outline.len()) } else { None }).collect::<Vec<_>>();
    ensure!(corners.len() == 2 && corners.iter().all(|n| *n > 12), "曲線の床: {corners:?}");
    // L字の寄棟
    ui.app().run(Action::LevelUp);
    ui.key(Key::Y)?;
    (ui.app().opt.roof, ui.app().opt.roof_polygon) = (RoofKind::Hip, true);
    for (x, y) in [(0.0, 0.0), (12000.0, 0.0), (12000.0, 6000.0), (6000.0, 6000.0), (6000.0, 12000.0), (0.0, 12000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ui.save(&out.join("12-hip-draft.png"))?;
    ui.key(Key::Enter)?;
    ensure!(count(ui, Role::Roof) == 6, "L字の寄棟: {}面", count(ui, Role::Roof));
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.app().run(Action::Fit);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.save(&out.join("13-curves.png"))?;
    // ヴォールト
    ui.app().open(&dir.join("vault.lbim"), Some(Template::Empty))?;
    ui.settle()?;
    ui.key(Key::Y)?;
    ui.app().opt.roof = RoofKind::Vault;
    ui.app().opt.vault_rise = 3500.0;
    for (x, y) in [(0.0, 0.0), (18000.0, 12000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ensure!(count(ui, Role::Girder) == 11, "ヴォールトの梁: {}", count(ui, Role::Girder));
    ui.key(Key::Escape)?;
    ui.save(&out.join("14-vault.png"))?;
    Ok(())
}

/// 寸法の書き込みと図面。躯体だけの見本も開いてみる。
fn sheets(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    // 寸法を書き込み、図面を下見してPDFに書き出す
    ui.app().open(&dir.join("sheet.lbim"), Some(Template::Concrete))?;
    ui.settle()?;
    ui.key(Key::M)?;
    // X1・Y1 から X2・Y2 を、下に引き出して測ると横の長さになる
    for (x, y) in [(0.0, 0.0), (6500.0, 7500.0), (3000.0, -3000.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    ui.save(&out.join("15-dimension.png"))?;
    let dims: Vec<_> = ui.app().doc.data.dims.values().copied().collect();
    ensure!(dims.len() == 1 && dims[0].dir == [1.0, 0.0], "寸法: {dims:?}");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.dims.is_empty(), "寸法を元に戻せない");
    ui.app().run(Action::Redo);
    ui.key(Key::Escape)?;
    ui.app().run(Action::Drawings);
    ui.save(&out.join("16-sheets.png"))?;
    let texts = ui.app().sheet_page().map_or(0, |p| {
        p.prims.iter().filter(|p| matches!(p, crate::sheet::Prim::Text { text, .. } if text == "6,500")).count()
    });
    ensure!(texts == 5, "書き込んだ寸法が図面に出ない: {texts}");
    let pdf = out.join("sheet.pdf");
    let _ = std::fs::remove_file(&pdf);
    ui.app().export_drawings(pdf.clone(), &egui::Context::default());
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while ui.app().exporting() && std::time::Instant::now() < limit {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ensure!(std::fs::read(&pdf)?.starts_with(b"%PDF"), "PDFができない");
    // IFC は、書き出しを始めたときの内容で書く。その後の編集は含まない。
    let ifc = out.join("sheet.ifc");
    let _ = std::fs::remove_file(&ifc);
    ui.app().export_ifc(ifc.clone());
    ui.app().run(Action::SelectAll);
    ui.app().run(Action::Delete);
    ui.app().run(Action::Quantities);
    ui.settle()?;
    ensure!(ui.find("部材がありません。", 0).is_ok(), "編集した後の数量表が古い");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while ui.app().exporting_ifc() && std::time::Instant::now() < limit {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ensure!(std::fs::read_to_string(&ifc)?.contains("IFCCOLUMN"), "IFC に、書き出しを始めたときの柱がない");
    ui.app().run(Action::Undo);
    ui.settle()?;
    ensure!(ui.find("部材がありません。", 0).is_err(), "元に戻した後の数量表が古い");

    for (t, name) in [(Template::House, "house"), (Template::Concrete, "concrete"), (Template::Tower, "tower"), (Template::Twisted, "twisted"), (Template::Home, "home")] {
        ui.app().open(&dir.join(format!("{name}.lbim")), Some(t))?;
        ui.save(&out.join(format!("10-{name}.png")))?;
        let app = ui.app();
        let w = app.model.check(&app.doc.data).len();
        println!("{name}: {} 部材  形状 {}  点検 {w}件", ui.app().doc.data.elements.len(), ui.app().model.shape_count());
    }
    Ok(())
}

/// 部品と部屋：壁に付ける、つかんで動かす、別の階に貼り付ける
fn parts(ui: &mut Headless, out: &Path) -> Result<()> {
    // 部品：壁の近くに置くと、背面が壁に付く
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.key(Key::N)?;
    let ty = crate::build::type_ids(&ui.app().doc.data);
    ui.app().set_type(crate::app::Tool::Object, ty["本棚"]);
    let before: std::collections::HashSet<_> = ui.app().doc.data.elements.keys().copied().collect();
    let p = plan(ui, 9400.0, 2900.0);
    click(ui, p)?;
    let placed = ui.app().doc.data.elements.iter().find(|e| !before.contains(e.0)).map(|e| (*e.0, e.1.body.clone()));
    let Some((shelf, Body::Object { at, angle, .. })) = placed else { anyhow::bail!("部品が置けない") };
    // 東の外壁（芯 x = 10010、厚さ150）の内側の面に、奥行き300の本棚の背面が付く
    ensure!((at.x - (10_010.0 - 75.0 - 150.0)).abs() < 1.0 && (angle - 270.0).abs() < 1e-6, "壁に沿わない: {} {angle}", at.x);
    // 選択すると出る点をドラッグして動かす
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().selected = [shelf].into();
    ui.step(vec![])?;
    let (a, b) = (plan(ui, at.x, at.y), plan(ui, 8000.0, 2000.0));
    ui.drag(a, b, PointerButton::Primary)?;
    let moved = ui.app().doc.data.elements[&shelf].points()[0].xy();
    ensure!(moved.distance(glam::DVec2::new(8000.0, 2000.0)) < 60.0, "点を動かせない: {moved}");
    // コピーして別の階に貼り付ける
    ui.step(vec![egui::Event::Copy])?;
    let n = ui.app().doc.data.elements.len();
    ui.app().run(Action::LevelUp);
    ui.step(vec![egui::Event::Paste("x".into())])?;
    ensure!(ui.app().doc.data.elements.len() == n + 1, "貼り付けできない");
    for _ in 0..4 {
        ui.app().run(Action::Undo);
    }
    ui.app().run(Action::LevelDown);
    // 部屋
    let rooms = ui.app().doc.data.rooms.len();
    ui.key(Key::Z)?;
    ui.app().opt.shape = crate::app::Shape::Rect;
    ui.app().opt.room_auto = false;
    for (x, y) in [(0.0, 0.0), (3640.0, 3640.0)] {
        let p = plan(ui, x, y);
        click(ui, p)?;
    }
    let area = ui.app().doc.data.rooms.values().last().map_or(0.0, |r| r.area());
    ensure!(ui.app().doc.data.rooms.len() == rooms + 1 && (area - 13.2496).abs() < 1e-6, "部屋: {area}");
    ui.app().run(Action::Undo);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.save(&out.join("17-parts.png"))?;
    Ok(())
}

/// レンダリングが終わるまで画面を進める。戻り値は、1コマずつの時間（ms）。
/// 画面が消えているときなど、GPUが遅い状態では時間がかかるので、長さではなく、進まなくなったかどうかで判定する。
fn finish_render(ui: &mut Headless) -> Result<Vec<f32>> {
    let (mut times, mut last) = (vec![], (0.0, std::time::Instant::now()));
    while !ui.app().windows.studio.as_ref().is_some_and(|s| s.finished()) {
        ensure!(last.1.elapsed().as_secs() < 20, "レンダリングが進まない: {} 標本", last.0);
        let t = std::time::Instant::now();
        ui.step(vec![])?;
        times.push(t.elapsed().as_secs_f32() * 1e3);
        let now = ui.app().windows.studio.as_ref().and_then(|s| s.render.as_ref()).map_or(0.0, |r| r.progress());
        if now > last.0 {
            last = (now, t);
        }
    }
    Ok(times)
}

/// 下書きの品質のレンダリングが、最後まで進む
fn quick_render(ui: &mut Headless, out: &Path) -> Result<()> {
    // レンダリング：下書きの品質で最後まで進める
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(12.5, -11.0, 1.6), yaw: 118f32.to_radians(), pitch: 0.07, ortho: 0.0, shift: 0.0 };
    ui.app().run(Action::Render);
    if let Some(s) = &mut ui.app().windows.studio {
        s.settings.samples = 32;
    }
    let mut times = finish_render(ui)?;
    times.sort_by(f32::total_cmp);
    if let Some(last) = times.len().checked_sub(1) {
        println!("レンダリング中の1フレーム: 中央値 {:.1}ms  95% {:.1}ms", times[last / 2], times[last * 95 / 100]);
    }
    ui.save(&out.join("18-render.png"))?;
    Ok(())
}

/// 高さ100mの見本と、それを並べて増やしたモデルで、操作ごとの時間を測る
pub fn bench(out: &Path, skip: usize, limit: usize) -> Result<()> {
    use crate::doc::{Item, Level};
    use crate::bench::{footprint, mb};
    use std::time::Instant;
    let dir = out.join("bench");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    println!("| 部材 | 操作 | 中央値 ms | 95% ms | 最大 ms |\n|---|---|---|---|---|");
    for (template, copies) in [(Template::Twisted, 1), (Template::Tower, 1), (Template::Tower, 30), (Template::HighRise, 1), (Template::Spiral, 1)].into_iter().skip(skip).take(limit) {
        let mut ui = Headless::new(&dir.join("start.lbim"), 1320.0, 820.0, 2.0)?;
        ui.app().open(&dir.join(format!("{template:?}-{copies}.lbim")), Some(template))?;
        // 見本のビルを、敷地に並べて増やす
        let base: Vec<_> = ui.app().doc.data.elements.values().cloned().collect();
        let mut items = vec![];
        for n in 1..copies {
            for e in &base {
                let mut e = e.clone();
                let d = glam::DVec2::new((n % 6) as f64 * 60_000.0, (n / 6) as f64 * 45_000.0);
                e.map_xy(|p| p + d);
                items.push((ui.app().doc.new_id(), Some(Item::Element(e))));
            }
        }
        ui.app().commit("ビルを並べる", items);
        // 平面と3Dの両方を描く、いちばん重い表示で測る
        ui.app().run(Action::Layout(Layout::Split));
        ui.settle()?;
        let n = format!("{template:?} {}", ui.app().doc.data.elements.len());
        let report = |name: &str, mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let at = |p: f32| v[((v.len() - 1) as f32 * p) as usize];
            println!("| {n} | {name} | {:.1} | {:.1} | {:.1} |", at(0.5), at(0.95), at(1.0));
        };
        let timed = |ui: &mut Headless, f: &mut dyn FnMut(&mut Headless) -> Result<()>| -> Result<f32> {
            let t = Instant::now();
            f(ui)?;
            Ok(t.elapsed().as_secs_f32() * 1e3)
        };
        let mut v = vec![];
        for i in 0..120 {
            let a = i as f32 * 0.05;
            v.push(timed(&mut ui, &mut |ui| {
                let c = glam::Vec3::new(21.0, 12.0, 45.0);
                ui.app().panes[1].cam = crate::camera::Camera::look(c + glam::Vec3::new(a.cos() * 110.0, a.sin() * 110.0, 40.0), c);
                ui.step(vec![])
            })?);
        }
        report("3Dの視点を回す（画面全体）", v);
        ui.key(Key::B)?;
        let p = plan(&mut ui, 0.0, 0.0);
        ui.click(p[0], p[1])?;
        let v = (0..120).map(|i| timed(&mut ui, &mut |ui| ui.hover(p[0] + i as f32 * 1.3, p[1] - i as f32 * 0.4))).collect::<Result<_>>()?;
        report("梁を描きながらカーソルを動かす", v);
        ui.key(Key::Escape)?;
        ui.key(Key::V)?;
        let s = ui.app().screen(1).rect;
        let v = (0..120).map(|i| timed(&mut ui, &mut |ui| ui.hover(s.left() + 60.0 + i as f32 * 3.0, s.center().y))).collect::<Result<_>>()?;
        report("3Dで部材を指す", v);

        let columns: Vec<_> = {
            let d = &ui.app().doc.data;
            let mut c: Vec<_> = d.elements.iter().filter(|(_, e)| d.types[&e.ty].role == Role::Column).map(|(i, e)| (*i, e.clone())).collect();
            c.sort_by_key(|c| c.0);
            c
        };
        let mut v = vec![];
        for i in 0..40 {
            let (id, mut e) = columns[i * 37 % columns.len()].clone();
            e.map_xy(|p| p + glam::DVec2::new(100.0, 0.0));
            v.push(timed(&mut ui, &mut |ui| {
                ui.app().commit("柱を移動", vec![(id, Some(Item::Element(e.clone())))]);
                ui.step(vec![])
            })?);
        }
        report("柱を1本動かして描き直す", v);
        let v = (0..40).map(|_| timed(&mut ui, &mut |ui| { ui.app().run(Action::Undo); ui.step(vec![]) })).collect::<Result<_>>()?;
        report("元に戻して描き直す", v);
        let mut v = vec![];
        for i in 0..8 {
            let levels: Vec<_> = ui.app().doc.data.sorted_levels().into_iter().map(|(i, l)| (i, l.clone())).collect();
            let d = if i % 2 == 0 { 200.0 } else { -200.0 };
            let items = levels[5..].iter().map(|(i, l)| (*i, Some(Item::Level(Level { z: l.z + d, ..l.clone() })))).collect();
            let mut items = Some(items);
            v.push(timed(&mut ui, &mut |ui| {
                if let Some(i) = items.take() { ui.app().commit("階高を変更", i); }
                ui.step(vec![])
            })?);
        }
        report("5階の階高を変える（上の全部材が動く）", v);
        // 前のバージョンと比べられるように、ここまでの操作の後のメモリも記録する
        println!("| {n} | メモリ {:.0}MB |", mb(footprint().0));
        let (ty, id) = (columns[0].1.ty, columns[0].0);
        for (name, section) in [("柱の符号の仕上げを変える", false), ("柱の符号の断面を変える", true)] {
            let v = (0..8).map(|i| {
                let mut t = ui.app().doc.data.types[&ty].clone();
                if section {
                    t.section = crate::doc::Section::Tube { b: 500.0 + i as f64 * 10.0, h: 500.0, t: 22.0 };
                } else {
                    t.finish = 1 + i as u8;
                }
                let mut items = Some(vec![(ty, Some(Item::Type(t)))]);
                timed(&mut ui, &mut |ui| {
                    if let Some(i) = items.take() { ui.app().commit("符号を変更", i); }
                    ui.step(vec![])
                })
            }).collect::<Result<_>>()?;
            report(name, v);
        }
        ui.app().selected = [id].into();
        ui.app().run(Action::SelectSame);
        let picked = ui.app().selected.len();
        let v = (0..60).map(|i| timed(&mut ui, &mut |ui| ui.hover(s.left() + 60.0 + i as f32 * 3.0, s.center().y + 20.0))).collect::<Result<_>>()?;
        report(&format!("柱 {picked} 本を選択してから、カーソルを動かす"), v);
        println!("| {n} | 符号の変更と大量選択の後のメモリ {:.0}MB |", mb(footprint().0));
        ui.save(&out.join(format!("20-bench-{template:?}-{copies}.png")))?;
        // トラックパッドの操作：選んだ柱を平面でつかんで動かし、3Dを2本指で回す
        ui.app().selected = columns.iter().map(|c| c.0).collect();
        ui.step(vec![])?;
        let k = columns.len();
        let at = columns[0].1.points()[0].xy();
        let p = plan(&mut ui, at.x, at.y);
        ui.hold(p, [p[0] + 20.0, p[1]])?;
        let v = (0..60).map(|i| timed(&mut ui, &mut |ui| ui.hover(p[0] + 20.0 + i as f32 * 0.7, p[1] - i as f32 * 0.4))).collect::<Result<_>>()?;
        report(&format!("柱 {k} 本をつかんで動かす"), v);
        let v = vec![timed(&mut ui, &mut |ui| ui.release())?];
        report(&format!("柱 {k} 本を置く"), v);
        let c = ui.app().screen(1).rect.center();
        ui.hover(c.x, c.y)?;
        let v = (0..20).map(|i| Ok(timed(&mut ui, &mut |ui| ui.swipe(if i % 2 == 0 { 90.0 } else { -90.0 }, 0.0))? / 9.0)).collect::<Result<_>>()?;
        report("2本指で3Dを回す（1フレーム平均）", v);
    }
    Ok(())
}

/// ファイルを開いた直後の画面を画像にする
fn clicks(ui: &mut Headless, list: &[(f64, f64)]) -> Result<()> {
    for (x, y) in list {
        let p = plan(ui, *x, *y);
        click(ui, p)?;
    }
    Ok(())
}

/// 壁の両端の位置（mm）。向きによらないように、小さい方を先にする。
fn walls(ui: &mut Headless) -> Vec<[i64; 4]> {
    let mut v: Vec<_> = ui.app().doc.data.elements.values().filter_map(|e| if let Body::Wall { a, b, .. } = &e.body {
        let (p, q) = ((a.x.round() as i64, a.y.round() as i64), (b.x.round() as i64, b.y.round() as i64));
        let (p, q) = (p.min(q), p.max(q));
        Some([p.0, p.1, q.0, q.1])
    } else { None }).collect();
    v.sort();
    v
}

/// 線の編集、部屋の自動認識、床の穴、屋根に合わせた壁、層
fn editing(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("editing.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    // 交差する4枚の壁を、角にそろえて長方形にする
    ui.app().opt.arc = false;
    ui.key(Key::K)?;
    for (a, b) in [((-1000.0, 0.0), (11000.0, 0.0)), ((12000.0, 1000.0), (12000.0, 7000.0)), ((11000.0, 6000.0), (0.0, 6000.0)), ((0.0, 5000.0), (0.0, 1000.0))] {
        clicks(ui, &[a, b])?;
        ui.key(Key::Escape)?;
    }
    ensure!(walls(ui).len() == 4, "壁: {:?}", walls(ui));
    ui.key(Key::I)?;
    ui.app().opt.corner = true;
    for (a, b) in [((6000.0, 0.0), (12000.0, 3000.0)), ((12000.0, 3000.0), (6000.0, 6000.0)), ((6000.0, 6000.0), (0.0, 3000.0)), ((0.0, 3000.0), (6000.0, 0.0))] {
        clicks(ui, &[a, b])?;
    }
    ensure!(walls(ui) == [[0, 0, 0, 6000], [0, 0, 12000, 0], [0, 6000, 12000, 6000], [12000, 0, 12000, 6000]], "角にそろわない: {:?}", walls(ui));
    // 平行に写し、境界まで切る
    ui.key(Key::Num1)?;
    ui.app().opt.distance = 4000.0;
    clicks(ui, &[(60.0, 3000.0)])?;
    ensure!(walls(ui).contains(&[4000, 0, 4000, 6000]), "平行に写せない: {:?}", walls(ui));
    ui.app().opt.distance = 2500.0;
    clicks(ui, &[(8000.0, 60.0)])?;
    ui.key(Key::I)?;
    ui.app().opt.corner = false;
    let p = plan(ui, 4000.0, 5000.0);
    click(ui, p)?;
    let p = plan(ui, 8000.0, 2500.0);
    ui.hover(p[0], p[1])?;
    ui.save(&out.join("20-trim.png"))?;
    click(ui, p)?;
    ensure!(walls(ui).contains(&[4000, 2500, 12000, 2500]), "境界で切れない: {:?}", walls(ui));
    ui.key(Key::Escape)?;
    // 分割して、1回で元に戻す
    ui.key(Key::Num2)?;
    clicks(ui, &[(8000.0, 2500.0)])?;
    ensure!(walls(ui).len() == 7, "分割できない");
    ui.app().run(Action::Undo);
    ensure!(walls(ui).len() == 6, "分割を戻せない");
    // 部屋：壁の内側をクリックし、残りはまとめて作る
    ui.key(Key::Z)?;
    ui.app().opt.room_auto = true;
    clicks(ui, &[(2000.0, 3000.0)])?;
    ui.app().run(Action::AutoRooms);
    let areas = |ui: &mut Headless| {
        let mut v: Vec<i64> = ui.app().doc.data.rooms.values().map(|r| (r.area() * 100.0).round() as i64).collect();
        v.sort();
        v
    };
    ensure!(areas(ui) == [2000, 2400, 2800], "部屋の面積: {:?}", areas(ui));
    ui.save(&out.join("21-rooms.png"))?;
    // 壁を動かすと部屋も変わり、元に戻すと一緒に戻る
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    let id = *ui.app().doc.data.elements.iter().find(|e| matches!(&e.1.body, Body::Wall { a, b, .. } if a.x.round() == 4000.0 && b.x.round() == 4000.0)).unwrap().0;
    ui.app().selected = [id].into();
    ui.key(Key::G)?;
    clicks(ui, &[(4000.0, 0.0), (5000.0, 0.0)])?;
    ensure!(areas(ui)[0] != 2000 || areas(ui)[1] != 2400, "壁を動かしても部屋が変わらない: {:?}", areas(ui));
    ui.app().run(Action::Undo);
    ensure!(areas(ui) == [2000, 2400, 2800], "部屋が一緒に戻らない: {:?}", areas(ui));

    // 床に穴をあけ、階段の上にもあける
    ui.key(Key::F)?;
    ui.app().opt.shape = crate::app::Shape::Rect;
    clicks(ui, &[(0.0, 0.0), (12000.0, 6000.0)])?;
    ui.app().run(Action::LevelUp);
    ui.settle()?;
    clicks(ui, &[(0.0, 0.0), (12000.0, 6000.0)])?;
    ui.key(Key::U)?;
    clicks(ui, &[(5000.0, 3500.0), (8000.0, 4800.0)])?;
    let holes = |ui: &mut Headless| ui.app().doc.data.elements.values().map(|e| if let Body::Slab { holes, .. } = &e.body { holes.len() } else { 0 }).sum::<usize>();
    let n = holes(ui);
    ensure!(n == 1, "床の穴: {n}");
    ui.app().run(Action::LevelDown);
    ui.settle()?;
    ui.key(Key::T)?;
    ui.app().opt.stair_shape = crate::build::StairShape::Straight;
    clicks(ui, &[(5000.0, 1200.0), (9500.0, 1200.0)])?;
    ensure!(holes(ui) == 2, "階段の上に穴があかない: {}", holes(ui));

    // 2階の壁に切妻屋根を架けると、妻壁が三角になる
    ui.app().run(Action::LevelUp);
    ui.settle()?;
    ui.key(Key::Escape)?;
    ui.key(Key::K)?;
    clicks(ui, &[(0.0, 0.0), (12000.0, 0.0), (12000.0, 6000.0), (0.0, 6000.0), (0.0, 0.0)])?;
    ui.key(Key::Escape)?;
    ui.app().run(Action::LevelUp);
    ui.settle()?;
    ui.key(Key::Y)?;
    (ui.app().opt.roof, ui.app().opt.slope, ui.app().opt.ridge_x) = (RoofKind::Gable, 5.0, true);
    clicks(ui, &[(0.0, 0.0), (12000.0, 6000.0)])?;
    let gables: Vec<Id> = ui.app().doc.data.elements.iter().filter(|e| matches!(e.1.body, Body::Wall { attach: true, .. })).map(|e| *e.0).collect();
    ensure!(gables.len() == 2, "妻壁: {}", gables.len());
    let area = |ui: &mut Headless| ui.app().model.net[&gables[0]].area;
    let low = area(ui);
    ensure!(low > 3.5 * 6.0 + 3.0, "妻壁が屋根まで届かない: {low}");
    // 小屋組の勾配を変えると、部材と妻壁が作り直される
    let (id, mut a) = ui.app().doc.data.roofs.iter().next().map(|r| (*r.0, r.1.clone())).unwrap();
    a.roof.pitch = 10.0;
    let items = crate::build::rebuild_roof(&mut ui.app().doc, id, a).map_err(anyhow::Error::msg)?;
    ui.app().commit("小屋組を作り直し", items);
    ensure!(area(ui) > low + 3.0, "妻壁が新しい勾配に合わない: {low} → {}", area(ui));
    // 外壁に層を付ける
    let wall = ui.app().doc.data.elements[&gables[0]].ty;
    let mut t = ui.app().doc.data.types[&wall].clone();
    t.layers = crate::layers::set(0);
    t.section = crate::doc::Section::Plate { t: crate::layers::thickness(&t.layers) };
    ui.app().commit("層", vec![(wall, Some(crate::doc::Item::Type(t)))]);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().selected = [gables[0]].into();
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.app().run(Action::Fit);
    ui.save(&out.join("22-gable.png"))?;
    ui.app().selected.clear();
    // 表
    ui.app().run(Action::Tables);
    ui.save(&out.join("23-tables.png"))?;
    let app = ui.app();
    let warnings = app.model.check(&app.doc.data);
    println!("編集の試験: {} 部材  点検 {}件", ui.app().doc.data.elements.len(), warnings.len());
    Ok(())
}

/// タブの切り替え、道具のタイル、階の一覧、レンダリングの画像の上での視点の操作
fn tabs(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    use crate::app::Tool;
    ui.app().open(&dir.join("tabs.lbim"), Some(Template::Concrete))?;
    let press = |ui: &mut Headless, text: &str, n: usize| -> Result<()> {
        let c = ui.find(text, n)?.center();
        ui.click(c.x, c.y)?;
        ui.settle()
    };
    // 文字をクリックして切り替え、それぞれの画面の中身が出ること
    for (tab, layout, inside) in [
        ("図面", Layout::Sheets, "用紙"), ("表", Layout::Tables, "数量表"), ("レンダリング", Layout::Render, "日時と場所"),
        ("3D", Layout::Space, "この階で切断"), ("平面", Layout::Plan, "階を編集"), ("並べる", Layout::Split, "この階で切断"), ("並べる", Layout::Plan, "階を編集"),
    ] {
        press(ui, tab, 0)?;
        ensure!(ui.app().layout == layout, "{tab} に切り替わらない: {:?}", ui.app().layout);
        ui.find(inside, 0)?;
    }
    // キーでも切り替わり、図面のタブでは道具や削除のキーが無効になる
    let n = ui.app().doc.data.elements.len();
    ui.app().run(Action::SelectAll);
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::Num3)?;
    ui.modifiers = Modifiers::NONE;
    ui.key(Key::C)?;
    ui.key(Key::Backspace)?;
    let app = ui.app();
    ensure!(app.layout == Layout::Sheets && app.tool == Tool::Select && app.doc.data.elements.len() == n, "見えていない部材を編集した");
    ui.key(Key::Escape)?;
    ensure!(ui.app().layout == Layout::Plan, "Esc で作図の画面に戻らない");
    ui.app().selected.clear();
    // 道具のタイル
    press(ui, "壁", 0)?;
    ensure!(ui.app().tool == Tool::Wall, "タイルで道具を選べない");
    ui.key(Key::Escape)?;
    // 階の一覧で作業中の階を選び、階高を打ち替えると、上の階がまとめて動く
    press(ui, "3F", 0)?;
    let app = ui.app();
    ensure!(app.doc.data.levels[&app.level].name == "3F", "階を選べない");
    press(ui, "階を編集", 0)?;
    let z = |ui: &mut Headless, name: &str| ui.app().doc.data.levels.values().find(|l| l.name == name).map_or(0.0, |l| l.z);
    let (z3, z4, z5) = (z(ui, "3F"), z(ui, "4F"), z(ui, "5F"));
    let y = ui.find("3F", 0)?.center().y;
    let left = ui.app().screen(0).rect.left();
    ui.click(left + 140.0, y)?;
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::A)?;
    ui.modifiers = Modifiers::NONE;
    ui.text("4200")?;
    ui.key(Key::Enter)?;
    ui.settle()?;
    let d = 4200.0 - (z4 - z3);
    ensure!(d != 0.0 && z(ui, "4F") == z4 + d && z(ui, "5F") == z5 + d, "階高を変えられない: {} {}", z(ui, "4F"), z(ui, "5F"));
    ui.app().run(Action::Undo);
    press(ui, "編集を終える", 0)?;
    // 「全体表示」の後は、タブや並べ方が変わって大きさが変わっても、全体が入り続ける
    ui.app().run(Action::Fit);
    for l in [Layout::Plan, Layout::Split, Layout::Plan] {
        ui.app().run(Action::Layout(l));
        ui.settle()?;
        let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 26_000.0, 13_500.0));
        let r = ui.app().screen(0).rect;
        ensure!(r.contains(a.into()) && r.contains(b.into()), "{l:?} で全体が入らない: {a:?} {b:?} {r:?}");
    }
    // レンダリングの画像の上をドラッグすると視点が回り、部材は選ばれない
    ui.app().run(Action::Render);
    ui.settle()?;
    let (eye, c) = (ui.app().panes[1].cam.eye, ui.app().screen(1).rect.center());
    ui.drag([c.x, c.y], [c.x + 90.0, c.y - 20.0], PointerButton::Primary)?;
    ensure!(ui.app().panes[1].cam.eye.distance(eye) > 1.0 && ui.app().selected.is_empty(), "画像の上で視点が回らない");
    // 建物を変えると、ほかのタブにいる間に古い画像を破棄する
    ui.app().run(Action::Layout(Layout::Plan));
    ui.app().run(Action::GridSlabs);
    ui.settle()?;
    ensure!(ui.app().windows.studio.as_ref().is_some_and(|s| s.render.is_none()), "古くなった画像が残る");
    // 拡大を続けると、窓を通り抜けて部屋の中に入れる
    ui.app().open(&dir.join("tabs-home.lbim"), Some(Template::Home))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    // 南の掃き出し窓の正面、4m手前に立つ
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(1.9, -4.0, 1.6), yaw: 90f32.to_radians(), pitch: 0.0, ortho: 0.0, shift: 0.0 };
    ui.settle()?;
    let c = ui.app().screen(1).rect.center();
    ui.hover(c.x, c.y)?;
    let mut last = -4.0;
    for n in 0..60 {
        ui.scroll(60.0)?;
        let y = ui.app().panes[1].cam.eye.y;
        ensure!(y > last + 0.05, "面の手前で止まる: {n}回目 y = {y}");
        last = y;
        if y > 1.5 {
            break;
        }
    }
    ensure!(last > 1.5, "部屋の中に入れない: y = {last}");
    // 建物から遠く離れて空を指していても、数回の拡大で近づける
    let there = ui.app().panes[1].cam;
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(1.9, -600.0, 60.0), yaw: 90f32.to_radians(), pitch: 0.3, ortho: 0.0, shift: 0.0 };
    ui.settle()?;
    ui.pinch(1.25)?;
    let far = ui.app().panes[1].cam.eye.y;
    ensure!((-500.0..-460.0).contains(&far), "遠くから近づくのが遅い: y = {far}");
    // 地面の近くで地平線を指しても、1回の操作で遠くまで移動しない
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(60.0, 60.0, 1.6), yaw: 45f32.to_radians(), pitch: -0.001, ortho: 0.0, shift: 0.0 };
    ui.settle()?;
    let eye = ui.app().panes[1].cam.eye;
    ui.pinch(1.25)?;
    let jump = ui.app().panes[1].cam.eye.distance(eye);
    ensure!(jump < 20.0, "地平線を指すと、一度に {jump}m 進む");
    ui.app().panes[1].cam = there;
    ui.settle()?;
    // Option を押しながらドラッグすると、立ち位置を変えずに見回せる
    let cam = ui.app().panes[1].cam;
    ui.modifiers = Modifiers::ALT;
    ui.drag([c.x, c.y], [c.x + 200.0, c.y], PointerButton::Primary)?;
    ui.modifiers = Modifiers::NONE;
    let now = ui.app().panes[1].cam;
    ensure!(now.eye.distance(cam.eye) < 1e-4 && (now.yaw - cam.yaw).abs() > 0.1, "その場で見回せない: {:?} → {:?}", (cam.eye, cam.yaw), (now.eye, now.yaw));
    ui.save(&out.join("27-inside.png"))?;
    // 高いビルでも、3Dに上から下まで入る
    ui.app().open(&dir.join("tabs-tower.lbim"), Some(Template::Tower))?;
    for l in [Layout::Space, Layout::Split] {
        ui.app().run(Action::Layout(l));
        ui.settle()?;
        let r = ui.app().screen(1).rect;
        for (x, y) in [(0.0, 0.0), (43_200.0, 0.0), (0.0, 25_200.0), (43_200.0, 25_200.0)] {
            for z in [0.0, 100_000.0] {
                let p = space(ui, DVec3::new(x, y, z));
                ensure!(r.contains(p.into()), "{l:?} でビルの全体が入らない: {x} {y} {z} → {p:?} {r:?}");
            }
        }
    }
    println!("タブの試験: 成功");
    Ok(())
}

/// 仕上げと納まり：両面の塗り分け、色、天窓、幅木、床の束、杭
fn finishing(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    use crate::app::Tool;
    use crate::doc::{Item, Type};
    ui.app().open(&dir.join("finishing.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    let ty = crate::build::type_ids(&ui.app().doc.data);
    let named = |ui: &mut Headless, name: &str| {
        let d = &ui.app().doc.data;
        d.elements.values().filter(|e| d.types[&e.ty].name == name).count()
    };
    // 壁で囲んで部屋を作り、床を張る
    ui.key(Key::K)?;
    ui.app().set_type(Tool::Wall, ty["外壁 サイディング"]);
    clicks(ui, &[(0.0, 0.0), (12_000.0, 0.0), (12_000.0, 6000.0), (0.0, 6000.0), (0.0, 0.0)])?;
    ui.key(Key::Escape)?;
    ui.app().run(Action::AutoRooms);
    ui.app().run(Action::RoomTrims);
    ensure!(named(ui, "幅木") == 4, "幅木: {}", named(ui, "幅木"));
    ui.key(Key::F)?;
    ui.app().opt.shape = crate::app::Shape::Rect;
    ui.app().set_type(Tool::Slab, ty["ウッドデッキ"]);
    clicks(ui, &[(0.0, -3000.0), (6000.0, -200.0)])?;
    ui.key(Key::Escape)?;
    let deck = *ui.app().doc.data.elements.iter().find(|e| e.1.ty == ty["ウッドデッキ"]).unwrap().0;
    let mut e = ui.app().doc.data.elements[&deck].clone();
    if let Body::Slab { at, .. } = &mut e.body {
        at.dz = 500.0;
    }
    ui.app().commit("床を上げる", vec![(deck, Some(Item::Element(e)))]);
    ui.app().selected = [deck].into();
    ui.app().run(Action::FloorPosts);
    ensure!(named(ui, "大引") >= 3 && named(ui, "床束") >= 12, "束: {} {}", named(ui, "大引"), named(ui, "床束"));
    // 右の欄で内側の仕上げを選ぶと、素材の表の内側が変わる
    let wall = ty["外壁 サイディング"];
    let inner = |ui: &mut Headless| {
        let s = &ui.app().model.skins;
        s.rows[s.of(wall) as usize].inner
    };
    let before = inner(ui);
    let id = *ui.app().doc.data.elements.iter().find(|e| e.1.ty == wall).unwrap().0;
    ui.key(Key::V)?;
    ui.app().selected = [id].into();
    ui.settle()?;
    let y = ui.find("内側の仕上げ", 0)?.center().y;
    ui.click(1260.0, y)?;
    ui.settle()?;
    let c = ui.find("木板", 0)?.center();
    ui.click(c.x, c.y)?;
    ui.settle()?;
    ensure!(inner(ui) != before && ui.app().doc.data.types[&wall].inner == 4, "内側の仕上げを変えられない: {before} → {}", inner(ui));
    let t = Type { tint: Some([40, 90, 160]), ..ui.app().doc.data.types[&wall].clone() };
    ui.app().commit("色", vec![(wall, Some(Item::Type(t)))]);
    ensure!(ui.app().model.skins.rgb(wall)[2] > 0.6, "色を変えられない");
    ui.app().run(Action::Undo);
    // 屋根を架けて、天窓を入れる
    ui.app().selected.clear();
    ui.app().run(Action::LevelUp);
    ui.settle()?;
    ui.key(Key::Y)?;
    (ui.app().opt.roof, ui.app().opt.ridge_x, ui.app().opt.edges) = (RoofKind::Gable, true, [true; 3]);
    clicks(ui, &[(0.0, 0.0), (12_000.0, 6000.0)])?;
    ensure!(named(ui, "破風板") == 6 && named(ui, "雨樋") == 2 && named(ui, "軒天") == 2, "縁の部材がない");
    ui.key(Key::U)?;
    ui.app().opt.skylight = true;
    clicks(ui, &[(4000.0, 800.0), (5500.0, 2000.0)])?;
    ensure!(named(ui, "天窓") == 1, "天窓が入らない");
    ui.app().opt.skylight = false;
    // 杭を選ぶと、せいが杭の長さになる
    ui.app().run(Action::LevelDown);
    ui.settle()?;
    ui.key(Key::J)?;
    ui.app().set_type(Tool::Footing, ty["杭 場所打ち φ1200"]);
    ensure!(ui.app().opt.depth == 15_000.0, "杭の長さ: {}", ui.app().opt.depth);
    clicks(ui, &[(18_000.0, 0.0)])?;
    ensure!(named(ui, "杭 場所打ち φ1200") == 1, "杭を打てない");
    ui.app().run(Action::Undo);
    ui.app().set_type(Tool::Footing, ty["F1 独立基礎"]);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().selected = [id].into();
    ui.app().run(Action::Layout(Layout::Space));
    ui.app().run(Action::Fit);
    ui.save(&out.join("28-finishing.png"))?;
    ui.app().selected.clear();
    println!("仕上げと納まりの試験: 成功");
    Ok(())
}

/// 別のスレッドの読み込みが終わるまで画面を進める
fn wait(ui: &mut Headless) -> Result<()> {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while ui.app().under.busy().is_some() && std::time::Instant::now() < limit {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ensure!(ui.app().under.busy().is_none(), "読み込みが終わらない");
    ui.step(vec![])
}

/// グループ、等間隔の複写、回転と反転、視点の保存
fn grouping(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
    let copies = |ui: &mut Headless| ui.app().doc.data.groups.values().map(|g| g.copies.len()).sum::<usize>();
    ensure!(copies(ui) == 1 && walls(ui).len() == 2, "グループにできない: {} {:?}", copies(ui), walls(ui));
    // 5m間隔で2回、2列に複写する
    ui.key(Key::P)?;
    (ui.app().opt.copies, ui.app().opt.rows, ui.app().opt.row_gap) = (2, 2, 4000.0);
    ui.step(vec![])?;
    ui.find("列の間隔", 0)?;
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
    let r = ui.find("独立させる", 0)?;
    click(ui, [r.center().x, r.center().y])?;
    ensure!(copies(ui) == 6 && walls(ui).len() == 14, "独立させられない: {}", copies(ui));

    // 視点を保存し、動かした後に呼び出す
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    let cam = ui.app().panes[1].cam;
    ui.app().run(Action::SaveView);
    ui.app().panes[1].cam = crate::camera::Camera::look(glam::Vec3::new(30.0, 30.0, 9.0), glam::Vec3::ZERO);
    ui.app().run(Action::Render);
    ui.settle()?;
    let r = ui.find("視点1", 0)?;
    click(ui, [r.center().x, r.center().y])?;
    ui.step(vec![])?;
    ensure!(ui.app().panes[1].cam == cam, "視点が戻らない");
    ui.save(&out.join("33-views.png"))?;
    ui.app().run(Action::Layout(Layout::Plan));
    let path = dir.join("group.lbim");
    ui.app().open(&dir.join("trace-before.lbim"), Some(Template::Empty))?;
    ui.app().open(&path, None)?;
    ensure!(copies(ui) == 6 && ui.app().doc.data.scenes.len() == 1, "開き直すとグループか視点がなくなる");
    (ui.app().opt.copies, ui.app().opt.rows, ui.app().opt.keep, ui.app().opt.circle) = (1, 1, false, false);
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
    println!("グループと視点の試験: 成功");
    Ok(())
}

/// 部材の両端（mm）
fn ends(ui: &mut Headless, id: Id) -> Vec<glam::DVec2> {
    ui.app().doc.data.elements[&id].points()[..2].iter().map(|p| p.xy()).collect()
}

/// 1秒30コマに抑えると、続けて起きた操作が1コマにまとまって伝わる。まとまっても、結果が変わらないこと。
fn batched(ui: &mut Headless, wall: Id) -> Result<()> {
    use egui::{Event, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2, vec2};
    ui.app().run(Action::Layout(Layout::Plan));
    ui.app().run(Action::Fit);
    ui.settle()?;
    let at = |p: [f32; 2]| Event::PointerMoved(pos2(p[0], p[1]));
    let button = |p: [f32; 2], pressed| Event::PointerButton { pos: pos2(p[0], p[1]), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let (a, b) = (plan(ui, 3000.0, 0.0), plan(ui, 3000.0, 3000.0));
    // 押して離すまでが1コマに収まるクリック
    ui.app().selected.clear();
    ui.step(vec![at(a), button(a, true), button(a, false)])?;
    ui.step(vec![])?;
    ensure!(ui.app().selected.contains(&wall), "短いクリックで選べない");
    // 2回のクリックが1コマに収まっても、ダブルクリックとしてグループの中に入る
    ui.app().run(Action::Group);
    let group = *ui.app().doc.data.groups.keys().next().unwrap();
    ui.step(vec![at(a), button(a, true), button(a, false), button(a, true), button(a, false)])?;
    ui.step(vec![])?;
    ensure!(ui.app().inside.is_some_and(|i| i.0 == group), "短いダブルクリックでグループの中に入らない");
    ui.app().inside = None;
    ui.app().run(Action::Undo);
    ui.click(b[0] + 5.0, b[1])?;
    // つまむ操作と2本指の移動は、まとまった分だけ進む
    let cam = ui.app().panes[0].cam;
    ui.step(vec![at(b), Event::Zoom(1.1), Event::Zoom(1.2)])?;
    let k = cam.ortho / ui.app().panes[0].cam.ortho;
    ensure!((k - 1.32).abs() < 0.01, "まとまったピンチが抜ける: {k}（速さ {:?}）", ui.app().control.speed);
    ui.app().panes[0].cam = cam;
    ui.settle()?;
    let far = DVec3::new(3000.0, 3000.0, 0.0);
    let from = ui.app().screen(0).at(far).map(|p| p.0).unwrap();
    let wheel = |phase, delta| Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, source: MouseWheelSource::Trackpad, modifiers: Modifiers::NONE };
    ui.step(vec![wheel(TouchPhase::Start, vec2(0.0, 0.0)), wheel(TouchPhase::Move, vec2(20.0, 5.0)), wheel(TouchPhase::Move, vec2(10.0, 7.0)), wheel(TouchPhase::End, vec2(0.0, 0.0))])?;
    let by = ui.app().screen(0).at(far).map(|p| p.0).unwrap() - from;
    ensure!((by - vec2(30.0, 12.0)).length() < 0.5, "まとまった2本指の動きが抜ける: {by:?}");
    ui.app().panes[0].cam = cam;
    ui.settle()?;
    // つかんで動かす操作。動きと、指を離したことが同じコマに伝わっても、離した位置に置く。
    let home = ends(ui, wall);
    ui.app().selected = [wall].into();
    ui.drag(a, b, PointerButton::Primary)?;
    let want = ends(ui, wall);
    ensure!(want != home, "つかんで動かせない");
    ui.app().run(Action::Undo);
    ui.app().selected = [wall].into();
    ui.settle()?;
    ui.step(vec![at(a), button(a, true)])?;
    ui.step(vec![at([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])])?;
    ui.step(vec![at(b), button(b, false)])?;
    ui.step(vec![])?;
    ensure!(ends(ui, wall) == want, "動きと離したことが同じコマに届くと、置く位置が変わる: {:?} と {want:?}", ends(ui, wall));
    ui.app().run(Action::Undo);
    Ok(())
}

/// トラックパッドの指の操作
fn trackpad(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    use crate::app::{Hand, Pace, Tool};
    use glam::DVec2;
    ui.app().open(&dir.join("trackpad.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    let c = ui.app().screen(0).rect.center();
    let far = DVec3::new(6000.0, 6000.0, 0.0);
    let seen = |ui: &mut Headless| ui.app().screen(0).at(far).map(|p| p.0).unwrap();

    // 平面：2本指で動かした分だけ画面が動き、縮尺は変わらない
    ui.hover(c.x, c.y)?;
    let (from, scale) = (seen(ui), ui.app().panes[0].cam.ortho);
    ui.swipe(60.0, -36.0)?;
    let by = seen(ui) - from;
    ensure!((by - egui::vec2(60.0, -36.0)).length() < 0.5 && ui.app().panes[0].cam.ortho == scale, "2本指で画面が動かない: {by:?}");
    ui.swipe(-60.0, 36.0)?;
    // ピンチとマウスのホイールは、カーソルの下の点を中心に拡大する
    ui.pinch(1.25)?;
    let pinched = ui.app().panes[0].cam.ortho;
    ensure!((scale / pinched - 1.25).abs() < 0.01, "ピンチで拡大しない: {scale} → {pinched}");
    ui.pinch(0.8)?;
    // 速さを上げると、同じ指の動きで大きく動く
    ui.app().run(Action::Speed(Speed::Fast));
    let from = seen(ui);
    ui.swipe(60.0, 0.0)?;
    let by = seen(ui).x - from.x;
    ensure!((by - 60.0 * Speed::Fast.gain()).abs() < 0.5, "速さを上げても、移動が変わらない: {by}");
    ui.swipe(-60.0, 0.0)?;
    let before = ui.app().panes[0].cam.ortho;
    ui.pinch(1.25)?;
    let k = before / ui.app().panes[0].cam.ortho;
    ensure!((k - 1.25f32.powf(Speed::Fast.gain())).abs() < 0.01, "速さを上げても、拡大が変わらない: {k}");
    ui.pinch(0.8)?;
    ui.app().run(Action::Speed(Speed::Even));
    ui.scroll(60.0)?;
    ensure!(ui.app().panes[0].cam.ortho < scale * 0.95, "ホイールで拡大しない");
    ui.app().run(Action::Fit);
    ui.settle()?;

    // 壁を2枚描く
    (ui.app().opt.arc, ui.app().opt.offset) = (false, 0.0);
    ui.key(Key::K)?;
    for (a, b) in [((0.0, 0.0), (6000.0, 0.0)), ((12_000.0, 0.0), (12_000.0, 6000.0))] {
        clicks(ui, &[a, b])?;
        ui.key(Key::Escape)?;
    }
    ui.key(Key::V)?;
    let all: Vec<Id> = ui.app().doc.data.elements.keys().copied().collect();
    ensure!(all.len() == 2, "壁が2枚にならない: {}", all.len());
    let level = |ui: &mut Headless| *all.iter().find(|i| (ends(ui, **i)[0].y - ends(ui, **i)[1].y).abs() < 1.0).unwrap();
    let wall = level(ui);
    let home = ends(ui, wall);

    // 選んでいない壁の上から始めると、動かさずに範囲選択になる
    let (a, b) = (plan(ui, 3000.0, 0.0), plan(ui, 3000.0, 3000.0));
    ui.drag(a, b, PointerButton::Primary)?;
    ensure!(ends(ui, wall) == home, "選んでいない壁が動いた");
    // 選んだ壁は、横へずれずに通り芯まで動く
    click(ui, a)?;
    ensure!(ui.app().selected.contains(&wall) && ui.app().selected.len() == 1, "壁を選べない");
    let b = plan(ui, 3060.0, 5960.0);
    ui.hold(a, b)?;
    ui.save(&out.join("28-carry.png"))?;
    ensure!(ends(ui, wall) == home, "離す前に動いた");
    ui.release()?;
    let up = |v: &[DVec2], d: DVec2| v.iter().map(|p| *p + d).collect::<Vec<_>>();
    ensure!(ends(ui, wall) == up(&home, DVec2::new(0.0, 6000.0)), "壁が通り芯まで動かない: {:?}", ends(ui, wall));
    // 離した直後に打った数字で、距離を直せる。1 から 5 も道具の切り替えにしない。
    ui.text("15")?;
    ui.key(Key::Num1)?;
    ui.text("20")?;
    ui.save(&out.join("29-nudge.png"))?;
    ui.key(Key::Enter)?;
    ensure!(ui.app().tool == Tool::Select && ends(ui, wall) == up(&home, DVec2::new(0.0, 1520.0)), "距離を直せない: {:?}", ends(ui, wall));
    // 続けて直せる。消し過ぎても部材は消えない。
    ui.text("9")?;
    ui.key(Key::Backspace)?;
    ui.key(Key::Backspace)?;
    ensure!(ui.app().doc.data.elements.len() == 2, "数字を消したら部材が消えた");
    ui.text("300,910")?;
    ui.key(Key::Enter)?;
    ensure!(ends(ui, wall) == up(&home, DVec2::new(300.0, 910.0)), "横と縦で直せない: {:?}", ends(ui, wall));
    // 直した分も含めて、1回で元に戻る
    ui.app().run(Action::Undo);
    ensure!(ends(ui, wall) == home, "1回で元に戻らない: {:?}", ends(ui, wall));

    // つかんでいる間に打った数字は、離したときの距離になる
    ui.app().selected = [wall].into();
    ui.step(vec![])?;
    ui.hold(a, b)?;
    ui.text("2730")?;
    ui.release()?;
    ensure!(ends(ui, wall) == up(&home, DVec2::new(0.0, 2730.0)) && ui.app().input.typed.is_empty(), "動かしている間に打った距離にならない: {:?}", ends(ui, wall));
    ui.app().run(Action::Undo);
    // Esc で元の位置に戻る
    ui.app().selected = [wall].into();
    ui.step(vec![])?;
    ui.hold(a, b)?;
    ui.key(Key::Escape)?;
    ui.release()?;
    ensure!(ends(ui, wall) == home && ui.app().selected.contains(&wall), "Esc で移動をやめられない");
    // Shift を押している間は、縦か横にだけ動く
    let slant = plan(ui, 3700.0, 2520.0);
    ui.modifiers = Modifiers::SHIFT;
    ui.hold(a, slant)?;
    ui.release()?;
    ui.modifiers = Modifiers::NONE;
    let d = ends(ui, wall)[0] - home[0];
    ensure!(d.x == 0.0 && d.y > 2000.0, "Shift で向きが固定されない: {d}");
    ui.app().run(Action::Undo);

    // Option を押して離すと、元を残して複写し、写しを選ぶ。複写の距離も直せる。
    ui.app().selected = [wall].into();
    ui.step(vec![])?;
    ui.modifiers = Modifiers::ALT;
    ui.hold(a, b)?;
    ui.release()?;
    ui.modifiers = Modifiers::NONE;
    let copy = |ui: &mut Headless| ui.app().selected.iter().copied().collect::<Vec<Id>>();
    let new = copy(ui);
    ensure!(ui.app().doc.data.elements.len() == 3 && new.len() == 1 && new[0] != wall && ends(ui, wall) == home, "複写できない");
    ui.text("1820")?;
    ui.key(Key::Enter)?;
    let new = copy(ui);
    ensure!(ui.app().doc.data.elements.len() == 3 && ends(ui, new[0]) == up(&home, DVec2::new(0.0, 1820.0)), "複写の距離を直せない");
    // ほかの部材を選んだ後は、数字を距離として受け取らない
    click(ui, a)?;
    ui.text("9")?;
    ensure!(ui.app().input.typed.is_empty(), "選び直した後も数字を受け取る");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.elements.len() == 2, "複写を1回で取り消せない");

    // 端をつかむと、端だけが動く
    ui.app().selected = [wall].into();
    ui.step(vec![])?;
    let (a, b) = (plan(ui, 6000.0, 0.0), plan(ui, 6000.0, 6000.0));
    ui.drag(a, b, PointerButton::Primary)?;
    ensure!(ends(ui, wall) == vec![home[0], DVec2::new(6000.0, 6000.0)], "端点だけを動かせない: {:?}", ends(ui, wall));
    ui.app().run(Action::Undo);

    // 平面で寄って、戻る
    let a = plan(ui, 3000.0, 0.0);
    ui.hover(a[0], a[1])?;
    let cam = ui.app().panes[0].cam;
    ui.smart_tap()?;
    ensure!(ui.app().panes[0].cam.ortho < cam.ortho * 0.9, "指した部材に寄らない");
    ui.smart_tap()?;
    ensure!(ui.app().panes[0].cam == cam, "元の視点に戻らない");

    // 3D：2本指では選んだ部材を中心に回り、3本指では平行に動く。部材は動かない。
    ui.app().selected = [wall].into();
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    let c = ui.app().screen(1).rect.center();
    ui.hover(c.x + 80.0, c.y)?;
    let mid = {
        let e = &ui.app().doc.data.elements[&wall];
        (e.points()[0].xy() + e.points()[1].xy()) / 2000.0
    };
    let away = |cam: &crate::camera::Camera| cam.eye.truncate().as_dvec2().distance(mid);
    let cam = ui.app().panes[1].cam;
    ui.swipe(120.0, 0.0)?;
    let now = ui.app().panes[1].cam;
    ensure!((now.yaw - cam.yaw).abs() > 0.5 && (away(&now) - away(&cam)).abs() < 0.01, "選んだ部材を中心に回らない: {} → {}", away(&cam), away(&now));
    ui.drag([c.x, c.y], [c.x + 90.0, c.y - 40.0], PointerButton::Primary)?;
    let slid = ui.app().panes[1].cam;
    ensure!(slid.yaw == now.yaw && slid.pitch == now.pitch && slid.eye.distance(now.eye) > 0.5, "3本指で平行に動かない");
    ui.modifiers = Modifiers::ALT;
    ui.swipe(80.0, 0.0)?;
    ui.modifiers = Modifiers::NONE;
    let turned = ui.app().panes[1].cam;
    ensure!(turned.eye == slid.eye && turned.yaw != slid.yaw, "Option＋2本指で見回せない");
    let p = space(ui, DVec3::new(mid.x * 1000.0, mid.y * 1000.0, 1000.0));
    ui.drag(p, [p[0] + 60.0, p[1]], PointerButton::Primary)?;
    ensure!(ends(ui, wall) == home, "3Dで部材が動いた");

    // マウス用にすると、前の割り当てに戻る
    let file = dir.join("settings/settings.txt");
    ui.app().remember(Some(file.clone()));
    ensure!(ui.app().control.speed == Speed::Fast, "速さの初めの値が違う");
    ui.app().run(Action::Speed(Speed::Faster));
    ui.app().remember(Some(file.clone()));
    ensure!(ui.app().control.speed == Speed::Faster, "選んだ速さが保存されない");
    ui.app().control.speed = Speed::Even;
    ui.app().run(Action::Hand(Hand::Mouse));
    let cam = ui.app().panes[1].cam;
    ui.drag([c.x, c.y], [c.x + 90.0, c.y], PointerButton::Primary)?;
    let now = ui.app().panes[1].cam;
    ensure!(now.yaw != cam.yaw, "マウス用の左ドラッグで回らない");
    ui.swipe(0.0, 60.0)?;
    let near = ui.app().panes[1].cam;
    ensure!(near.yaw == now.yaw && near.eye.distance(now.eye) > 0.1, "マウス用のスクロールで拡大しない");
    ui.app().run(Action::Layout(Layout::Plan));
    ui.app().selected = [wall].into();
    ui.settle()?;
    let (a, b) = (plan(ui, 3000.0, 0.0), plan(ui, 3000.0, 3000.0));
    ui.drag(a, b, PointerButton::Primary)?;
    ensure!(ends(ui, wall) == home, "マウス用で、壁の途中からのドラッグが移動になる");
    // 設定は次に開いたときも残る
    ui.app().control.hand = Hand::Trackpad;
    ui.app().remember(Some(file));
    ui.app().control.speed = Speed::Even;
    ensure!(ui.app().control.hand == Hand::Mouse, "操作の設定が残らない");
    // 画面の動きの設定を変えても、操作の設定は消えない。逆も同じ。
    let file = dir.join("settings/settings.txt");
    ui.app().run(Action::Pace(Pace::Half));
    ui.app().remember(Some(file.clone()));
    ui.app().control.speed = Speed::Even;
    ensure!((ui.app().control.hand, ui.app().control.pace) == (Hand::Mouse, Pace::Half), "画面の動きの設定が残らない");
    ui.app().run(Action::Hand(Hand::Trackpad));
    ui.app().remember(Some(file));
    ui.app().control.speed = Speed::Even;
    ensure!((ui.app().control.hand, ui.app().control.pace) == (Hand::Trackpad, Pace::Half), "操作を変えると、画面の動きの設定が消える");
    ui.app().run(Action::Pace(Pace::Auto));
    ui.app().remember(None);
    ui.app().control.speed = Speed::Even;
    batched(ui, wall)?;
    // 低いウィンドウでも、「表示」のメニューをスクロールして、いちばん下の設定を選べる
    let mut low = Headless::new(&dir.join("low.lbim"), 1100.0, 500.0, 1.0)?;
    low.settle()?;
    let p = low.find("表示", 0)?.center();
    low.click(p.x, p.y)?;
    low.hover(p.x + 40.0, 300.0)?;
    low.swipe(0.0, -900.0)?;
    low.settle()?;
    low.save(&out.join("32-low-menu.png"))?;
    let p = low.find("常に省電力", 0)?.center();
    ensure!(p.y < 500.0, "メニューの下の項目が画面の外にある: {p:?}");
    low.click(p.x, p.y)?;
    ensure!(low.app().control.pace == Pace::Half, "低いウィンドウで、画面の動きを選べない");
    println!("トラックパッドの試験: 成功");
    Ok(())
}

/// ほかのタブを見ている間も、レンダリングが続くこと
fn background(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    use std::time::{Duration, Instant};
    type State = Option<(Instant, u32)>;
    let state = |ui: &mut Headless| -> State { ui.app().windows.studio.as_ref()?.render.as_ref().map(|r| (r.started, r.done())) };
    let run = |ui: &mut Headless, ms: u64| -> Result<()> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            ui.step(vec![])?;
        }
        Ok(())
    };
    // 同じ計算のまま、標本が増えるまで待つ
    let grows = |ui: &mut Headless, name: &str| -> Result<()> {
        let from = state(ui);
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            ui.step(vec![])?;
            let now = state(ui);
            ensure!(now.map(|n| n.0) == from.map(|n| n.0), "{name}：計算が作り直された");
            if now.map(|n| n.1) > from.map(|n| n.1.max(1) + 1) {
                return Ok(());
            }
        }
        anyhow::bail!("{name}：計算が進まない {from:?} → {:?}", state(ui))
    };
    // 横に長いので、3Dのタブを開くと全体表示の視点が変わる建物
    ui.app().open(&dir.join("background.lbim"), Some(Template::Museum))?;
    ui.app().run(Action::Render);
    ui.app().windows.studio.as_mut().unwrap().settings.samples = 100_000;
    // 形状は別のスレッドで準備するので、計算が始まるまで待つ
    let t = Instant::now();
    while state(ui).is_none() && t.elapsed() < Duration::from_secs(20) {
        ui.step(vec![])?;
    }
    run(ui, 400)?;
    let (own, first) = (ui.app().panes[1].cam, state(ui).map(|s| s.0));
    ensure!(first.is_some(), "レンダリングが始まらない");
    for (name, a) in [("平面", Action::Layout(Layout::Plan)), ("3D", Action::Layout(Layout::Space)), ("図面", Action::Drawings), ("表", Action::Tables)] {
        ui.app().run(a);
        grows(ui, name)?;
        ui.app().run(Action::Render);
        run(ui, 400)?;
        ensure!(state(ui).map(|s| s.0) == first && ui.app().panes[1].cam == own, "{name}から戻ると、計算がやり直しになる");
    }
    // 3Dで視点、隠す分類、範囲を変え、視点を保存しても、計算は続く
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    let c = ui.app().screen(1).rect.center();
    ui.hover(c.x, c.y)?;
    ui.swipe(90.0, 20.0)?;
    ui.app().run(Action::Range(crate::app::Range::Cut));
    ui.app().hidden = 1 << Role::Roof as u32;
    ui.app().run(Action::LevelUp);
    ui.app().run(Action::SaveView);
    let space = ui.app().panes[1].cam;
    grows(ui, "3Dの視点を変えた後")?;
    ui.save(&out.join("31-background.png"))?;
    ui.app().run(Action::Render);
    run(ui, 400)?;
    ensure!(state(ui).map(|s| s.0) == first && ui.app().panes[1].cam == own && ui.app().hidden == 0, "3Dの視点を変えると、計算がやり直しになる");
    ui.save(&out.join("32-sight.png"))?;
    // 戻って3Dを開くと、変えた視点が残っている
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ensure!(ui.app().panes[1].cam == space && ui.app().hidden != 0, "3Dの視点が残らない");
    // ボタンを押したときだけ、3Dの視点で作り直す
    ui.app().run(Action::Render);
    ui.step(vec![])?;
    ui.step(vec![])?;
    let b = ui.find("3Dの視点で作り直す", 0)?.center();
    ui.click(b.x, b.y)?;
    run(ui, 600)?;
    let second = state(ui).map(|s| s.0);
    ensure!(ui.app().panes[1].cam == space && second.is_some() && second != first, "3Dの視点で作り直せない");
    // 画像の上で視点を動かすと作り直し、3Dには、ボタンを押したときだけ移る
    let c = ui.app().screen(1).rect.center();
    ui.hover(c.x, c.y)?;
    ui.swipe(-60.0, 0.0)?;
    run(ui, 600)?;
    let turned = ui.app().panes[1].cam;
    ensure!(turned != space && state(ui).map(|s| s.0) != second, "画像の上で視点を変えられない");
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ensure!(ui.app().panes[1].cam == space, "画像の視点が、3Dに移ってしまう");
    ui.app().run(Action::Render);
    ui.step(vec![])?;
    ui.step(vec![])?;
    let b = ui.find("3Dをこの視点にする", 0)?.center();
    ui.click(b.x, b.y)?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ensure!(ui.app().panes[1].cam == turned, "画像の視点を3Dに移せない");

    // 計算しながら平面を操作したときの速さ
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    let c = ui.app().screen(0).rect.center();
    let frames = |ui: &mut Headless| -> Result<(f32, f32)> {
        let mut v = vec![];
        for i in 0..150 {
            let t = Instant::now();
            ui.hover(c.x + (i % 50) as f32 * 3.0, c.y)?;
            v.push(t.elapsed().as_secs_f32() * 1e3);
        }
        v.sort_by(f32::total_cmp);
        Ok((v[75], v[142]))
    };
    let with = frames(ui)?;
    // 標本を減らすと計算し終わる。離れている間に終わっても、画像は最後の状態になる。
    ui.app().windows.studio.as_mut().unwrap().render.as_ref().unwrap().limit(1);
    finish_render(ui).context("ほかのタブを見ている間")?;
    let without = frames(ui)?;
    println!("平面を操作するときの1フレーム（中央値、95%）: 計算中 {:.1} {:.1}ms  計算なし {:.1} {:.1}ms", with.0, with.1, without.0, without.1);

    // 建物を変えると古い画像を破棄し、戻ったときに同じ視点で作り直す
    ui.app().run(Action::SelectAll);
    ui.app().run(Action::Rotate);
    ui.step(vec![])?;
    ensure!(state(ui).is_none(), "古くなった計算が残る");
    ui.app().run(Action::Render);
    run(ui, 600)?;
    ensure!(state(ui).is_some() && ui.app().panes[1].cam == turned, "建物を変えた後に作り直せない");
    // レンダリングを開いたまま別の建物を開くと、前の建物の視点は残らない
    ui.app().open(&dir.join("background-2.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ensure!(ui.app().panes[1].cam != turned && ui.app().hidden == 0, "前の建物の視点が残る");
    println!("レンダリングを続ける試験: 成功");
    Ok(())
}

/// レンダリングとタブの切り替えの試験だけを動かす
pub fn run_background(out: &Path) -> Result<()> {
    let dir = out.join("background-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut ui = Headless::new(&dir.join("start.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    background(&mut ui, &dir, out)
}

/// 見る画面の試験だけを動かす
pub fn run_viewer(out: &Path) -> Result<()> {
    let dir = out.join("viewer-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    viewer(&dir, out)
}

/// IFC を開いて見る：色、視点の候補、高画質の表示、材料の変更、部材の情報、周辺
fn viewer(dir: &Path, out: &Path) -> Result<()> {
    use crate::samples::around::Around;
    // 平屋の見本を書き出し、見るために開く
    let mut doc = crate::doc::Doc::open(&dir.join("view-home.lbim"))?;
    crate::build::create(&mut doc, Template::Home);
    let site = crate::doc::Site { latitude: Some(35.68), longitude: Some(139.76), source: "3D都市モデル（試験用の出典）を加工して作成".into(), note: "角地。前面道路は幅員 6m".into(), ..Default::default() };
    let id = doc.new_id();
    doc.commit("敷地", vec![(id, Some(crate::doc::Item::Site(site)))]);
    let mut m = crate::derive::Model::default();
    m.rebuild(&doc.data, &mut Default::default());
    let ifc = dir.join("view-home.ifc");
    crate::export::write_ifc(&ifc, &doc.data, &m, "view-home", doc.uid)?;
    let mut ui = Headless::new(&dir.join("start.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    let i = crate::ifc_read::load(&ifc, How::View, &Default::default())?;
    ui.app().open_ifc(&dir.join("viewed.lbim"), i, How::View)?;
    // 視点の候補は別のスレッドで選び、選び終えたら最初の候補に移る
    ensure!(ui.app().working(), "視点の候補を選び始めない");
    ui.settle()?;
    let first = ui.app().doc.data.scenes.values().next().context("視点の候補がない")?.eye;
    ensure!(ui.app().panes[1].cam.eye == glam::Vec3::from(first), "最初の候補の視点に移らない");
    ui.app().windows.report = None;
    let (scenes, paints) = (ui.app().doc.data.scenes.len(), ui.app().doc.data.paints.len());
    ensure!(ui.app().viewer.on && ui.app().layout == Layout::Space && scenes >= 5 && paints > 20, "見る画面にならない: 視点 {scenes} 材料 {paints}");
    let names: Vec<String> = ui.app().doc.data.scenes.values().map(|s| s.name.clone()).collect();
    // 視点を止めておくと、高画質の表示に替わる
    let wait = |ui: &mut Headless, n: u32| -> Result<f32> {
        let t = std::time::Instant::now();
        // ほかの処理がGPUを使っていると遅くなるので、かかった時間ではなく、進んでいるかで判定する
        let mut last = (None, t);
        while ui.app().live_done().is_none_or(|d| d < n) {
            let now = ui.app().live_done();
            if now != last.0 {
                last = (now, std::time::Instant::now());
            }
            ensure!(last.1.elapsed().as_secs() < 30, "高画質の表示が進まない: {now:?}");
            ui.step(vec![])?;
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        for _ in 0..30 {
            ui.step(vec![])?;
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        Ok(t.elapsed().as_secs_f32())
    };
    ui.settle()?;
    let first = std::time::Instant::now();
    while ui.app().live_done().is_none_or(|d| d < 6) && first.elapsed().as_secs() < 40 {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    let time = first.elapsed().as_secs_f32();
    wait(&mut ui, 60)?;
    ui.save(&out.join("40-viewer.png"))?;
    // 動かすと計算をやめ、止めるとまた始める
    let before = ui.app().panes[1].cam;
    ui.hover(500.0, 400.0)?;
    ui.swipe(60.0, 10.0)?;
    let (moved, done) = (ui.app().panes[1].cam != before, ui.app().live_done());
    ensure!(moved && done.is_none_or(|d| d < 30), "視点を動かしても、前の計算が続いている: {moved} {done:?}");
    let t = std::time::Instant::now();
    while ui.app().live_done().is_none_or(|d| d < 6) && t.elapsed().as_secs() < 40 {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    let again = t.elapsed().as_secs_f32();
    // 建物の上をクリックすると、IFC の情報が出る
    ui.app().look_from_name(&names[0]);
    ui.settle()?;
    ui.click(560.0, 430.0)?;
    ui.settle()?;
    ensure!(ui.app().selected.len() == 1 && ui.find("IFCの部材", 0).is_ok(), "部材の情報が出ない: {} 個", ui.app().selected.len());
    ui.save(&out.join("41-viewer-facts.png"))?;
    ui.key(Key::Escape)?;
    // 材料の仕上げを変えると、形を作り直さずに色が変わる
    let (id, p) = ui.app().doc.data.paints.iter().find(|p| p.1.name.contains("焼杉")).map(|p| (*p.0, p.1.clone())).context("焼杉がない")?;
    let shapes = ui.app().model.shape_count();
    ui.app().set_paint(id, crate::paint::Paint { choice: 3, tint: None, ..p.clone() });
    let row = ui.app().engine.scene.looks[p.slot as usize];
    ensure!(row.pattern == crate::palette::Pattern::Brick as u32 && ui.app().model.shape_count() == shapes, "仕上げが変わらない");
    // ガラスに変えると番号の範囲が移り、元に戻すと戻る
    ui.app().set_paint(id, crate::paint::Paint { choice: crate::paint::GLASS, tint: None, ..p.clone() });
    ensure!(ui.app().doc.data.paints[&id].clear(), "ガラスにならない");
    ui.app().run(Action::Undo);
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.paints[&id] == p, "元に戻らない");
    // 出典と説明が、敷地の欄に出る
    reveal(&mut ui, "北の向き")?;
    ensure!(ui.find("出典", 0).is_ok() && ui.find("IFC にあった敷地の説明", 0).is_ok(), "出典が出ない");
    ui.save(&out.join("41-viewer-site.png"))?;
    carried_finishes(&mut ui, dir, out, &ifc, id, &p)?;
    // 周辺を置いて、消す
    let n = ui.app().doc.data.elements.len();
    for (k, (kind, name, _)) in Around::ALL.into_iter().enumerate() {
        ui.app().put_around(kind);
        ensure!(ui.app().doc.data.elements.len() > n + 30, "{name}が置かれない");
        ui.app().run(Action::SuggestViews);
        ui.settle()?;
        ui.app().look_from_name(&names[0]);
        ui.settle()?;
        wait(&mut ui, 40)?;
        ui.save(&out.join(format!("4{}-around.png", k + 2)))?;
    }
    let gone = crate::samples::around::clear(&ui.app().doc.data);
    ui.app().commit("周辺を消す", gone);
    ensure!(ui.app().doc.data.elements.len() == n, "周辺が残っている");
    println!("見る画面の試験: 視点 {scenes}（{}）  材料 {paints}  高画質の画像が出るまで {time:.1}秒、視点を変えた後 {again:.1}秒  メモリ {:.0}MB", names.join("、"), crate::bench::mb(crate::bench::footprint().0));
    Ok(())
}

/// 右の欄をスクロールし、その文字を見える所に出す。画面の外の文字は探せないので、上の端まで戻してから、少しずつ下へ進める。
fn reveal(ui: &mut Headless, text: &str) -> Result<()> {
    ui.hover(1200.0, 500.0)?;
    (0..20).try_for_each(|_| ui.swipe(0.0, 600.0))?;
    ui.settle()?;
    for _ in 0..80 {
        if ui.find(text, 0).is_ok_and(|r| r.bottom() < 760.0) {
            break;
        }
        ui.swipe(0.0, -100.0)?;
        ui.settle()?;
    }
    Ok(())
}

/// 選び直した仕上げを、同じ IFC には自動で、ほかの建物には選んだときだけ引き継ぐ
fn carried_finishes(ui: &mut Headless, dir: &Path, out: &Path, ifc: &Path, id: Id, p: &crate::paint::Paint) -> Result<()> {
    use crate::paint::Rules;
    // 別のプロジェクトの、同じ名前の材料を持つ IFC
    let mut doc = crate::doc::Doc::open(&dir.join("view-other.lbim"))?;
    crate::build::create(&mut doc, Template::Home);
    let mut m = crate::derive::Model::default();
    m.rebuild(&doc.data, &mut Default::default());
    let other = dir.join("view-other.ifc");
    crate::export::write_ifc(&other, &doc.data, &m, "view-other", doc.uid ^ 0x5555)?;
    let rules = dir.join("rules/finishes.json");
    let read = |file: &Path, name: &str| -> Result<(u8, Option<[u8; 3]>)> {
        let to = dir.join(format!("rules-{name}.lbim"));
        let mut doc = crate::doc::Doc::open(&to)?;
        crate::build::create(&mut doc, Template::Blank);
        let i = crate::ifc_read::load(file, How::View, &Rules::load(Some(&rules)))?;
        let items = i.items(&mut doc);
        doc.commit("読み込み", items);
        doc.data.paints.values().find(|q| (&q.name, q.rgb) == (&p.name, p.rgb)).map(|q| (q.choice, q.tint)).context("同じ材料がない")
    };
    // 右の欄をスクロールし、見える所に出してから押す
    let press = |ui: &mut Headless, text: &str| -> Result<()> {
        reveal(ui, text)?;
        let c = ui.find(text, 0)?.center();
        ui.click(c.x, c.y)?;
        ui.settle()
    };
    ui.app().control.settings = Some(dir.join("rules/settings.txt"));
    let red = Some([180, 60, 40]);
    ui.app().set_paint(id, crate::paint::Paint { choice: 3, tint: red, ..p.clone() });
    let (same, far) = (read(ifc, "1")?, read(&other, "2")?);
    ensure!(same == (3, red) && far == (p.choice, p.tint), "仕上げの引き継ぎが違う: 同じ IFC {same:?}、ほかの建物 {far:?}");
    // 材料の欄で「ほかの建物にも使う」を選ぶ。初めは、色を引き継がない。
    ui.app().open_paint(Some(id));
    ui.settle()?;
    press(ui, "ほかの建物にも使う")?;
    ui.settle()?;
    ui.save(&out.join("41-viewer-share.png"))?;
    let far = read(&other, "3")?;
    ensure!(far == (3, p.rgb), "仕上げだけを引き継がない: {far:?}");
    press(ui, "色も合わせる")?;
    let far = read(&other, "4")?;
    ensure!(far == (3, red), "色まで引き継がない: {far:?}");
    // 引き継ぐと決めた材料は、選び直すと、ほかの建物の分も変わる
    ui.app().set_paint(id, crate::paint::Paint { choice: 5, tint: red, ..p.clone() });
    let far = read(&other, "5")?;
    ensure!(far == (5, red), "選び直した仕上げを引き継がない: {far:?}");
    press(ui, "ほかの建物にも使う")?;
    let far = read(&other, "6")?;
    ensure!(far == (p.choice, p.tint), "引き継ぎをやめられない: {far:?}");
    ui.app().control.settings = None;
    ui.app().open_paint(None);
    (0..2).for_each(|_| ui.app().run(Action::Undo));
    ensure!(ui.app().doc.data.paints[&id] == *p, "仕上げが元に戻らない");
    Ok(())
}

/// glTF の部品を加え、置き、人を置き換える試験だけを動かす
pub fn run_models(out: &Path) -> Result<()> {
    let dir = out.join("models-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    models(&dir, out)
}

fn models(dir: &Path, out: &Path) -> Result<()> {
    use crate::asset::Content;
    let glb = dir.join("board.glb");
    std::fs::write(&glb, crate::gltf::board())?;
    let mut ui = Headless::new(&dir.join("models.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    // 読み込むと、大きさと姿勢を決める画面が出る
    ui.app().load_model(glb);
    let wait = |ui: &mut Headless, done: &dyn Fn(&mut Headless) -> bool| -> Result<()> {
        let t = std::time::Instant::now();
        while !done(ui) {
            ensure!(t.elapsed().as_secs() < 20, "3Dモデルの読み込みが終わらない");
            ui.step(vec![])?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        ui.settle()
    };
    wait(&mut ui, &|ui| ui.find("加える", 0).is_ok())?;
    ui.save(&out.join("50-model-ask.png"))?;
    let c = ui.find("加える", 0)?.center();
    ui.click(c.x, c.y)?;
    wait(&mut ui, &|ui| ui.app().doc.data.types.values().any(|t| t.model.is_some()))?;
    // 続けて、平面でクリックした所に置く
    let n = ui.app().doc.data.elements.len();
    let p = plan(&mut ui, 3000.0, 3000.0);
    ui.click(p[0], p[1])?;
    ensure!(ui.app().doc.data.elements.len() == n + 1, "モデルを置けない");
    let d = &ui.app().doc.data;
    let (id, e) = d.elements.iter().max_by_key(|e| *e.0).context("部材がない")?;
    let (id, z) = (*id, if let Body::Mesh { at, .. } = &e.body { at.dz } else { 0.0 });
    ensure!((z - 1000.0).abs() < 1.0, "足もとが床に着いていない: 中心の高さ {z}");
    let (paints, images) = (d.paints.len(), d.assets.values().filter(|a| matches!(a.content, Content::Texture(_))).count());
    ensure!((paints, images) == (1, 1), "材料 {paints} 画像 {images}");
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.save(&out.join("51-model.png"))?;
    // 開き直しても残っている
    ui.key(Key::Escape)?;
    let path = ui.app().doc.path.clone();
    ui.app().doc.copy_to(&dir.join("copy.lbim"))?;
    let back = crate::doc::Doc::view(&dir.join("copy.lbim"))?;
    ensure!(back.data.elements.get(&id) == ui.app().doc.data.elements.get(&id) && back.data.assets == ui.app().doc.data.assets, "保存した内容が違う: {}", path.display());
    // 部品の人を置き、まとめて置き換えて、元に戻す
    let mut m = crate::build::Builder::new(&mut ui.app().doc);
    let types = m.doc.data.types.clone();
    let who: Vec<Id> = types.iter().filter(|t| t.1.name.starts_with("人物")).map(|t| *t.0).collect();
    for (i, t) in who.iter().enumerate() {
        m.object(*t, DVec3::new(i as f64 * 1000.0, 7000.0, 0.0), 30.0);
    }
    let items = std::mem::take(&mut m.items);
    ui.app().commit("人を置く", items);
    let bytes = crate::gltf::board();
    let model = crate::gltf::read(&bytes)?;
    let ready = model.make(&model.pose(Some((0, 0.3)))?, Some(1650.0))?;
    let ty = ui.app().add_model("人の代わり", ready, true)?;
    let swapped = ui.app().doc.data.elements.values().filter(|e| e.ty == ty).count();
    ensure!(!who.is_empty() && swapped == who.len(), "置き換えた数が違う: {swapped} / {}", who.len());
    // もう1種を加えると、順番に割り当てられ、足もとの高さは変わらない。初めに置いた高さ2mの板も、人の大きさなので数に入る。
    let ready = model.make(&model.pose(None)?, Some(1800.0))?;
    let other = ui.app().add_model("もう1人", ready, false)?;
    ui.key(Key::Escape)?;
    let n = ui.app().mix_people();
    let d = &ui.app().doc.data;
    let share = d.elements.values().filter(|e| e.ty == other).count();
    let feet = d.elements.values().filter(|e| e.ty == other || e.ty == ty).all(|e| {
        let (Body::Mesh { at, .. }, crate::doc::Section::Block { h, .. }) = (&e.body, d.types[&e.ty].section) else { return false };
        (at.dz - h / 2.0).abs() < 0.1
    });
    ensure!(n == swapped + 1 && share == n / 3 && feet, "割り当てが違う: {n}人のうち {share}人  足もと {feet}");
    for _ in 0..3 {
        ui.app().run(Action::Undo);
    }
    ensure!(ui.app().doc.data.elements.values().filter(|e| who.contains(&e.ty)).count() == who.len(), "元に戻らない");
    println!("3Dモデルの試験: 成功（人 {swapped}人を置き換え）");
    Ok(())
}

/// glTF のモデルを1つ置いた建物を作る。into があれば、その建物にいる人をすべてモデルに置き換える。
pub fn model(file: &Path, out: &Path, height: Option<f64>, motion: Option<(usize, f32)>, into: Option<&Path>) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let t = std::time::Instant::now();
    let m = crate::gltf::open(file)?;
    let p = m.pose(motion)?;
    println!("三角形 {}  大きさ {:.2} m  動き {:?}", p.triangles(), p.size(), m.moves);
    let r = m.make(&p, Some(height.unwrap_or_else(|| crate::app::guess(p.size().as_dvec3() * 1000.0))))?;
    println!("材料 {}  画像 {}  画面用の三角形 {}  {:.2}秒", r.paints.len(), r.images.len(), r.shape.coarse.as_ref().map_or(r.shape.idx.len(), |c| c.idx.len()) / 3, t.elapsed().as_secs_f32());
    let mut ui = Headless::new(out, 1320.0, 820.0, 1.0)?;
    if let Some(b) = into {
        ui.app().open(b, None)?;
        let n = ui.app().doc.data.elements.len();
        let ty = ui.app().add_model(&m.name, r, true)?;
        let count = ui.app().doc.data.elements.values().filter(|e| e.ty == ty).count();
        println!("{n} 部材のうち、{count}人を置き換え");
        return Ok(());
    }
    ui.app().open(&out.with_extension("model.lbim"), Some(Template::Empty))?;
    let h = r.size[2];
    let ty = ui.app().add_model(&m.name, r, false)?;
    let app = ui.app();
    let model = app.doc.data.types[&ty].model.context("モデルがない")?;
    let id = app.doc.new_id();
    let at = app.doc.data.point_at(DVec3::ZERO);
    let gone: Vec<_> = app.doc.data.grids.keys().map(|g| (*g, None)).collect();
    app.commit("置く", gone);
    app.commit("置く", vec![(id, Some(crate::doc::Item::Element(crate::doc::Element { ty, body: crate::app::standing(&at, 0.0, false, model, h) })))]);
    println!("{}", out.with_extension("model.lbim").display());
    Ok(())
}

/// 建物を開き、3Dで視点を動かしたときの、1コマの時間を測る
pub fn navigate(file: &Path) -> Result<()> {
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
    ui.app().viewer.fine = false;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ui.app().run(Action::Fit);
    ui.settle()?;
    println!("{} 部材", ui.app().doc.data.elements.len());
    let c = ui.app().screen(1).rect.center();
    ui.hover(c.x, c.y)?;
    let measure = |ui: &mut Headless, name: &str, f: &mut dyn FnMut(&mut Headless, usize) -> Result<usize>| -> Result<()> {
        let mut v = vec![];
        for i in 0..40 {
            let t = std::time::Instant::now();
            let frames = f(ui, i)?;
            v.push(t.elapsed().as_secs_f32() * 1e3 / frames as f32);
        }
        v.sort_by(f32::total_cmp);
        println!("{name}: 中央値 {:.1}ms  最大 {:.1}ms", v[20], v[39]);
        Ok(())
    };
    measure(&mut ui, "拡大", &mut |ui, i| { ui.pinch(if i < 20 { 1.08 } else { 1.0 / 1.08 })?; Ok(1) })?;
    // 1回の2本指の操作は、9コマに分けて進む
    measure(&mut ui, "回転", &mut |ui, i| { ui.swipe(if i % 2 == 0 { 60.0 } else { -60.0 }, 0.0)?; Ok(9) })?;
    measure(&mut ui, "カーソルを動かす", &mut |ui, i| { ui.hover(c.x + (i % 8) as f32 * 20.0, c.y)?; Ok(1) })?;
    // 動かしている間は粗く描くので、止めた後に、初めからその視点で描いた場合と同じ細かさに戻るかを比べる
    ui.pinch(1.2)?;
    let moving = ui.app().panes[1].stats;
    ui.settle()?;
    let (cam, moved) = (ui.app().panes[1].cam, ui.app().panes[1].stats);
    drop(ui);
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
    ui.app().viewer.fine = false;
    ui.app().run(Action::Layout(Layout::Space));
    ui.step(vec![])?;
    ui.app().panes[1].cam = cam;
    ui.settle()?;
    let fresh = ui.app().panes[1].stats;
    println!("詳しく描く三角形の組と、詳しく描く大きさの境目: 動かしている間 {} {:.1}px  止めた後 {} {:.1}px  初めからその視点 {} {:.1}px", moving.clusters, moving.detail_px, moved.clusters, moved.detail_px, fresh.clusters, fresh.detail_px);
    Ok(())
}

/// 時間のかかる操作を1つずつ行い、画面の処理が止まった時間の最長と、結果が出るまでの時間を測る
pub fn waits(file: &Path) -> Result<()> {
    use std::time::Instant;
    let t = Instant::now();
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
    println!("| 操作 | 画面が止まった最長の時間 ms | 結果が出るまで ms | メモリ MB | それまでの最大 MB |\n|---|---|---|---|---|\n| 建物を開く | − | {:.0} | | |", t.elapsed().as_secs_f32() * 1e3);
    ui.app().viewer.fine = false;
    let mut measure = |name: &str, start: &mut dyn FnMut(&mut Headless), done: &dyn Fn(&mut Headless) -> bool| -> Result<()> {
        ui.settle()?;
        let from = Instant::now();
        start(&mut ui);
        ui.step(vec![])?;
        let mut worst = from.elapsed();
        while !done(&mut ui) {
            ensure!(from.elapsed().as_secs() < 60, "{name}：結果が出ない");
            std::thread::sleep(std::time::Duration::from_millis(4));
            let t = Instant::now();
            ui.step(vec![])?;
            worst = worst.max(t.elapsed());
        }
        let (now, most) = crate::bench::footprint();
        println!("| {name} | {:.0} | {:.0} | {:.0} | {:.0} |", worst.as_secs_f32() * 1e3, from.elapsed().as_secs_f32() * 1e3, crate::bench::mb(now), crate::bench::mb(most));
        Ok(())
    };
    let shown = |ui: &mut Headless| ui.app().live_done().is_some_and(|d| d >= 6);
    measure("3Dの画面にする", &mut |ui| ui.app().run(Action::Layout(Layout::Space)), &|ui| !ui.app().panes[1].busy())?;
    measure("高画質の表示にする", &mut |ui| ui.app().viewer.fine = true, &shown)?;
    measure("分類を1つ隠す", &mut |ui| ui.app().hidden = 1 << Role::Object as u32, &shown)?;
    measure("隠した分類を戻す", &mut |ui| ui.app().hidden = 0, &shown)?;
    let idle = |ui: &mut Headless| !ui.app().working();
    measure("視点の候補を選ぶ", &mut |ui| ui.app().run(Action::SuggestViews), &idle)?;
    measure("平面図を下見する", &mut |ui| ui.app().run(Action::Drawings), &|ui| ui.app().sheet_page().is_some())?;
    measure("数量表を開く", &mut |ui| ui.app().run(Action::Quantities), &idle)?;
    measure("数量表を開き直す", &mut |ui| { ui.app().run(Action::Layout(Layout::Plan)); ui.app().run(Action::Quantities) }, &idle)?;
    let ifc = std::env::temp_dir().join(format!("light-bim-waits-{}.ifc", std::process::id()));
    measure("IFCを書き出す", &mut |ui| ui.app().export_ifc(ifc.clone()), &|ui| !ui.app().exporting_ifc())?;
    let _ = std::fs::remove_file(&ifc);
    Ok(())
}

/// 指の操作の試験だけを動かす
pub fn run_trackpad(out: &Path) -> Result<()> {
    let dir = out.join("trackpad-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut ui = Headless::new(&dir.join("start.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    trackpad(&mut ui, &dir, out)
}

/// 取り込んだ壁に、画面の操作で開口をあける
fn solids(dir: &Path, out: &Path) -> Result<()> {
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
fn leaning(dir: &Path, out: &Path) -> Result<()> {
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

/// 傾いた壁の試験だけを動かす
pub fn run_leaning(out: &Path) -> Result<()> {
    let dir = out.join("lean-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    leaning(&dir, out)
}

pub fn run_solids(out: &Path) -> Result<()> {
    let dir = out.join("files");
    std::fs::create_dir_all(&dir)?;
    let _ = std::fs::remove_file(dir.join("solid.lbim"));
    solids(&dir, out)
}

/// グループと視点の試験だけを動かす
pub fn run_grouping(out: &Path) -> Result<()> {
    let dir = out.join("group-only");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut ui = Headless::new(&dir.join("start.lbim"), 1320.0, 820.0, 2.0)?;
    ui.key(Key::Escape)?;
    grouping(&mut ui, &dir, out)
}

/// 下図、DXF、IFC の受け渡し
fn exchange(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    // 見本の住宅の平面図を、PDF と DXF にする
    let doc = crate::doc::Doc::view(&dir.join("home.lbim"))?;
    let mut model = crate::derive::Model::default();
    model.rebuild(&doc.data, &mut Default::default());
    let level = doc.data.sorted_levels()[1].0;
    let set = crate::sheet::Settings { building: "見本".into(), date: "2026-01-01".into(), paper: crate::sheet::PAPERS[0], scale: 50.0 };
    let pages = crate::export::pages(&doc.data, &model, &[crate::sheet::Sheet::Plan(level)], &set, |_| true);
    crate::export::write_pdf(&dir.join("plan.pdf"), &pages)?;
    crate::export::write_dxf(dir, "plan", &pages)?;
    crate::export::write_ifc(&dir.join("home.ifc"), &doc.data, &model, "home", doc.uid)?;
    let dxf = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "dxf")).unwrap();

    ui.app().open(&dir.join("trace.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    // DXF：書き出した図面の座標は建物と同じなので、そのまま重なる
    ui.app().load_underlay(dxf, 0, 1.0);
    wait(ui)?;
    ensure!(ui.app().doc.data.underlays.len() == 1, "DXFを読み込めない");
    ui.key(Key::Escape)?;
    ui.key(Key::K)?;
    ui.step(vec![])?;
    // 線の端の近くでは、下図の端点に合う。間仕切り（x = 6370、厚さ100）と南の外壁の内側の面の角。
    // 部屋の側には幅木の線があるので、壁の側から近づける。
    let p = plan(ui, 6420.0, 75.0);
    ui.hover(p[0] - 1.0, p[1] + 1.0)?;
    let s = ui.app().input.snap.clone().ok_or_else(|| anyhow::anyhow!("スナップしない"))?;
    ensure!(s.label.contains("下図") && s.p.distance(DVec3::new(6420.0, 75.0, 0.0)) < 1.0, "下図の線に合わない: {} {}", s.label, s.p);
    ui.save(&out.join("24-dxf.png"))?;
    ui.key(Key::Escape)?;
    let id = *ui.app().doc.data.underlays.keys().next().unwrap();
    ui.app().commit("下図を削除", vec![(id, None)]);

    // 別のスレッドの読み込みが結果を返さずに終わっても、読み込み中のままにならない
    ui.app().lose_job();
    ui.step(vec![])?;
    ensure!(ui.app().under.busy().is_none(), "失敗した読み込みが終わらない");

    // PDF：縮尺 1/50 として読み込み、わざと狂わせてから2点の長さで合わせる
    ui.app().load_underlay(dir.join("plan.pdf"), 0, 100.0);
    wait(ui)?;
    let (id, u) = ui.app().doc.data.underlays.iter().next().map(|u| (*u.0, u.1.clone())).ok_or_else(|| anyhow::anyhow!("PDFを読み込めない"))?;
    ui.app().run(Action::Fit);
    ui.settle()?;
    ui.app().under.moving = false;
    clicks(ui, &[(0.0, 0.0), (6000.0, 0.0)])?;
    ui.text("3000")?;
    ui.key(Key::Enter)?;
    let v = ui.app().doc.data.underlays[&id].clone();
    ensure!((v.scale / u.scale - 0.5).abs() < 0.01, "縮尺を合わせられない: {} → {}", u.scale, v.scale);
    // 位置：下図の点を、通り芯の交点へ動かす
    ui.app().under.moving = true;
    clicks(ui, &[(0.0, 0.0), (6000.0, 6000.0)])?;
    let w = ui.app().doc.data.underlays[&id].clone();
    ensure!((w.at[0] - v.at[0] - 6000.0).abs() < 1.0 && (w.at[1] - v.at[1] - 6000.0).abs() < 1.0, "位置を合わせられない");
    ui.save(&out.join("25-pdf.png"))?;
    // 開き直しても残っている
    let size = ui.app().doc.data.assets.len();
    ensure!(crate::doc::Doc::open(&dir.join("trace.lbim")).is_err(), "編集中のファイルを、もう1つ開けてしまう");

    // IFC：書き出した住宅を読み込む
    let i = crate::ifc_read::load(&dir.join("home.ifc"), How::Edit, &Default::default())?;
    ui.app().open_ifc(&dir.join("from-ifc.lbim"), i, How::Edit)?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.app().run(Action::Fit);
    ui.save(&out.join("26-ifc.png"))?;
    let (d, n) = (&ui.app().doc.data, doc.data.elements.len());
    ensure!(d.elements.len() == n && d.rooms.len() == doc.data.rooms.len(), "IFCの部材数: {} / {n}", d.elements.len());
    println!("受け渡しの試験: 素材 {size}  IFCから {n} 部材");
    ui.app().windows.report = None;
    Ok(())
}

/// IFC を読み込んで、新しい建物のファイルにする
pub fn import(file: &Path, out: &Path, how: How) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let t = std::time::Instant::now();
    let i = crate::ifc_read::load(file, how, &Default::default())?;
    let read = t.elapsed().as_secs_f32();
    i.report.iter().for_each(|l| println!("{l}"));
    let mut doc = crate::doc::Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    let items = i.items(&mut doc);
    doc.commit("IFCを読み込み", items);
    println!("{} 部材  読み込み {read:.2}秒  最大メモリ {:.0}MB", doc.data.elements.len(), crate::bench::mb(crate::bench::footprint().1));
    Ok(())
}

/// 見本の建物をファイルに作る。name は一覧の名前の一部。
pub fn sample(name: &str, path: &Path) -> Result<()> {
    let list = Template::ALL.iter().map(|t| t.0).chain(Template::FRAMES.iter().map(|t| t.0));
    let t = list.into_iter().find(|t| t.title().contains(name)).ok_or_else(|| anyhow::anyhow!("「{name}」という見本はない"))?;
    let time = std::time::Instant::now();
    let mut doc = crate::doc::Doc::open(path)?;
    crate::build::create(&mut doc, t);
    let mut model = crate::derive::Model::default();
    model.rebuild(&doc.data, &mut Default::default());
    let w = model.check(&doc.data);
    println!("{}: {} 部材  形状 {}  点検 {}件  {:.2}秒", t.title(), doc.data.elements.len(), model.shape_count(), w.len(), time.elapsed().as_secs_f32());
    for (_, text) in w.iter().take(12) {
        println!("  {text}");
    }
    Ok(())
}

/// すべての仕上げの壁を並べ、後ろに屋根の仕上げを並べた見本を作る
pub fn finishes(path: &Path) -> Result<()> {
    use crate::doc::{Doc, FINISHES, Item, Material, Section, Type};
    use glam::DVec2;
    let mut doc = Doc::open(path)?;
    crate::build::create(&mut doc, Template::Empty);
    let grids: Vec<_> = doc.data.grids.keys().map(|i| (*i, None)).collect();
    doc.commit("通り芯を消す", grids);
    let types: Vec<Id> = FINISHES.iter().enumerate().map(|(i, n)| {
        let id = doc.new_id();
        let roof = matches!(i + 1, 23..=28);
        let t = Type { name: (*n).into(), role: if roof { Role::Roof } else { Role::Wall }, material: Material::Panel, section: Section::Plate { t: 100.0 }, finish: i as u8 + 1, ..Default::default() };
        doc.commit("符号", vec![(id, Some(Item::Type(t)))]);
        id
    }).collect();
    let mut b = crate::build::Builder::new(&mut doc);
    for (i, ty) in types.iter().enumerate() {
        let (x, y) = ((i % 10) as f64 * 1700.0, (i / 10) as f64 * 3200.0);
        if matches!(i + 1, 23..=28) {
            b.slab(*ty, DVec3::new(x, y, 300.0), crate::build::corners(DVec2::new(x, y), DVec2::new(x + 1500.0, y + 1700.0)), DVec2::new(0.0, 0.7));
        } else {
            b.wall(*ty, DVec3::new(x, y, i as f64 / 10.0 % 1.0), DVec2::new(x + 1500.0, y), 1700.0, vec![]);
        }
    }
    let items = b.items;
    doc.commit("仕上げの見本", items);
    Ok(())
}

/// 部品、建具、断面を並べた見本を作る（見た目の確認用）。only があれば、名前にその言葉を含む部品だけを並べる。
pub fn catalog(path: &Path, only: Option<&str>) -> Result<()> {
    use crate::doc::{Doc, Section};
    let mut doc = Doc::open(path)?;
    crate::build::create(&mut doc, Template::Empty);
    let grids: Vec<_> = doc.data.grids.keys().map(|i| (*i, None)).collect();
    doc.commit("通り芯を消す", grids);
    let ty = crate::build::type_ids(&doc.data);
    let types = doc.data.types.clone();
    let mut b = crate::build::Builder::new(&mut doc);
    let (mut x, mut y, mut deep) = (0.0, 0.0, 0.0f64);
    for p in crate::parts::PARTS.iter().filter(|p| only.is_none_or(|o| o.split(',').any(|w| p.name.contains(w)))) {
        let (w, d) = (p.size[0], p.size[1]);
        if x + w > 26_000.0 {
            (x, y, deep) = (0.0, y + deep + 1200.0, 0.0);
        }
        b.object(ty[p.name], DVec3::new(x + w / 2.0, y + d / 2.0, if p.lift > 0.0 { 300.0 } else { 0.0 }), 0.0);
        x += w + 500.0;
        deep = deep.max(d);
    }
    if only.is_some() {
        let items = b.items;
        doc.commit("部品の見本", items);
        return Ok(());
    }
    // 建具：種類ごとに1つ。枠の色とガラスを順に変える
    let holes = crate::doc::Fill::ALL.iter().skip(1).enumerate().map(|(n, (fill, _))| {
        let tall = !fill.is_window();
        crate::doc::Opening { at: 400.0 + n as f64 * 2100.0, sill: if tall { 0.0 } else { 700.0 }, w: 1700.0, h: if tall { 2100.0 } else { 1300.0 }, fill: *fill, flip: crate::doc::set_fitting_look(0, n % 5, n % 3) }
    }).collect();
    b.wall(ty["外壁 サイディング"], DVec3::new(0.0, -9000.0, 0.0), glam::DVec2::new(25_800.0, -9000.0), 2700.0, holes);
    // 線材の断面
    (x, y) = (0.0, y + deep + 1500.0);
    for t in types.values().filter(|t| !matches!(t.section, Section::Plate { .. } | Section::Block { .. })) {
        b.member(ty[&t.name], DVec3::new(x, y, 900.0), DVec3::new(x, y + 1500.0, 900.0));
        x += t.section.size().0 + 250.0;
        if x > 26_000.0 {
            (x, y) = (0.0, y + 2500.0);
        }
    }
    let items = b.items;
    doc.commit("部品の見本", items);
    Ok(())
}

/// 建物を開いた画面を画像にする。press に / で区切って書いた文字を、順に押してから撮る。
/// 同じ文字がいくつもあるときは「文字#2」のように上からの番号（0から数える）を、文字のない場所は「@0.5,0.5」のように画面の割合を書く。
pub fn shot(file: &Path, out: &Path, press: &str) -> Result<()> {
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
    ui.settle()?;
    for s in press.split('/').filter(|s| !s.is_empty()) {
        if let Some((x, y)) = s.strip_prefix('@').and_then(|p| p.split_once(',')) {
            ui.click(x.parse::<f32>()? * 1320.0, y.parse::<f32>()? * 820.0)?;
        } else {
            let (text, n) = s.split_once('#').map_or((s, 0), |(t, n)| (t, n.parse().unwrap_or(0)));
            let c = ui.find(text, n)?.center();
            ui.click(c.x, c.y)?;
        }
        ui.settle()?;
    }
    ui.save(out)?;
    for p in &ui.app().panes {
        println!("{:?}", p.stats);
    }
    Ok(())
}

/// 壁の底と基礎の上面が同じ高さでも、部材を置いた順番によらず、平面に切り口が塗られること
fn cut_faces(dir: &Path) -> Result<()> {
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

/// 画面を開かずにレンダリングする。--view は視点の位置（m）と、向き（+x を0とする反時計回りの度、仰角の度）。
pub fn render(file: &Path, out: &Path, args: &[String]) -> Result<()> {
    use crate::render::{Render, Settings, Stock};
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
    let num = |k: &str, d: f64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let doc = crate::doc::Doc::view(file)?;
    let (mut model, mut scene) = (crate::derive::Model::default(), crate::scene::Scene::default());
    model.rebuild(&doc.data, &mut scene);
    let saved = get("--scene").map(|n| doc.data.scenes.values().find(|s| s.name == n).ok_or_else(|| anyhow::anyhow!("「{n}」という視点はない"))).transpose()?;
    let v: Vec<f32> = get("--view").unwrap_or("-9,-13,2,55,2").split(',').filter_map(|v| v.parse().ok()).collect();
    ensure!(v.len() == 5, "--view は5つの数で指定する");
    let cam = crate::camera::Camera { eye: glam::Vec3::new(v[0], v[1], v[2]), yaw: v[3].to_radians(), pitch: v[4].to_radians(), ortho: 0.0, shift: 0.0 };
    let cam = saved.map_or(cam, |s| crate::camera::Camera { eye: s.eye.into(), yaw: s.yaw, pitch: s.pitch, ortho: 0.0, shift: 0.0 });
    let base = saved.and_then(|s| s.shot.clone());
    let set = Settings {
        width: num("--width", 1280.0) as u32, height: num("--height", 720.0) as u32, samples: num("--samples", 128.0) as u32,
        month: num("--month", 4.0) as u32, day: num("--day", 20.0) as u32, hour: num("--hour", 10.0), lens: num("--lens", 22.0) as f32, town: num("--town", 0.0) as u32,
        exposure: num("--exposure", 0.0) as f32, blur: num("--blur", 0.0) as f32, focus: num("--focus", 0.0) as f32, glow: num("--glow", 0.3) as f32, dusk: Some(get("--dusk") == Some("1")), haze: num("--haze", 1.0), vivid: num("--vivid", 1.0) as f32, white: get("--white") == Some("1"), clouds: num("--clouds", 0.45) as f32, denoise: get("--denoise") != Some("0"), ..Default::default()
    };
    let mut set = base.map_or(set.clone(), |b| Settings { samples: set.samples, width: num("--width", b.width as f64) as u32, height: num("--height", b.height as f64) as u32, hour: num("--hour", b.hour), ..b });
    if set.focus <= 0.0 && set.blur > 0.0 {
        set.focus = crate::render::center_distance(&scene, &model, &crate::engine::Look::new(cam));
    }
    let ground = doc.data.sorted_levels().first().map_or(0.0, |l| l.1.z / 1000.0) as f32 - 0.02;
    let gpu = crate::engine::Gpu::headless()?;
    let t = std::time::Instant::now();
    let hidden = num("--hidden", saved.map_or(0, |s| s.hidden) as f64) as u32;
    let world = Stock::new(&scene, &model, hidden, crate::engine::NO_CLIP, ground, num("--town", 0.0) as u32).send(&gpu, None)?;
    println!("形状の準備 {:.2}秒  三角形 {}  {:.1}MB", t.elapsed().as_secs_f32(), world.triangles(), world.bytes() as f64 / 1e6);
    let mut r = Render::new(&gpu, &world, &cam, &set);
    r.run(&gpu)?;
    let rays = set.width as f64 * set.height as f64 * r.done as f64 / 1e6;
    println!("{}×{}  標本 {}  {:.2}秒  {:.1}百万経路/秒  最大メモリ {:.0}MB", set.width, set.height, r.done, r.seconds, rays / r.seconds as f64, crate::bench::mb(crate::bench::footprint().1));
    crate::bench::save(&gpu, &r.texture, out)
}
