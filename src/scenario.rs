//! 画面に出さずに、実際のクリックとキー入力で編集操作を試す。結果の画像も残す。

use crate::app::{Action, Headless, Layout};
use crate::build::{RoofKind, Template, Twist};
use crate::doc::{Body, Role};
use anyhow::{Result, ensure};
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

pub fn run(out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let dir = out.join("files");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    cut_faces(&dir)?;
    let mut ui = Headless::new(&dir.join("edit.lbim"), 1320.0, 820.0, 2.0)?;
    ui.settle()?;
    ui.save(&out.join("01-new.png"))?;
    ui.key(Key::Escape)?;
    ui.settle()?;

    // 柱：通り芯の交点の近くをクリックすると、交点に立つ
    ui.key(Key::C)?;
    let p = plan(&mut ui, 0.0, 0.0);
    ui.click(p[0] + 5.0, p[1] - 4.0)?;
    ensure!(count(&mut ui, Role::Column) == 1, "柱が置かれない");
    let e = ui.app().doc.data.elements.values().next().unwrap().clone();
    ensure!(e.points()[0].xy() == glam::DVec2::ZERO, "通り芯に吸着しない: {:?}", e.points()[0]);

    // 一括配置：すでにある1本は重ならない
    ui.app().run(Action::GridColumns);
    ensure!(count(&mut ui, Role::Column) == 12, "柱の一括配置: {}", count(&mut ui, Role::Column));

    // 梁：始点をクリックし、右へ向けて数値を打つ
    ui.key(Key::B)?;
    ui.app().opt.upper = true;
    let (a, b) = (plan(&mut ui, 0.0, 0.0), plan(&mut ui, 4000.0, 100.0));
    click(&mut ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.text("6000")?;
    ui.save(&out.join("02-beam.png"))?;
    ui.key(Key::Enter)?;
    let d = &ui.app().doc.data;
    let beam = d.elements.values().find(|e| d.types[&e.ty].role == Role::Girder).cloned();
    let Some(Body::Member { a, b, .. }) = beam.map(|b| b.body) else { anyhow::bail!("梁が置かれない") };
    ensure!((b.x - a.x, b.y - a.y, d.z(&b)) == (6000.0, 0.0, 3500.0), "梁の位置: {a:?} {b:?}");
    // 続けて次の梁を描ける。Esc で終える。
    let c = plan(&mut ui, 6000.0, 6000.0);
    click(&mut ui, c)?;
    ui.key(Key::Escape)?;
    ensure!(count(&mut ui, Role::Girder) == 2, "続けて描けない");
    ui.app().run(Action::GridBeams);
    ensure!(count(&mut ui, Role::Girder) == 17, "梁の一括配置: {}", count(&mut ui, Role::Girder));

    // 壁と開口
    ui.key(Key::K)?;
    let (a, b) = (plan(&mut ui, 0.0, 0.0), plan(&mut ui, 0.0, 6000.0));
    click(&mut ui, a)?;
    click(&mut ui, b)?;
    ui.key(Key::Escape)?;
    ui.key(Key::O)?;
    let p = plan(&mut ui, 0.0, 3000.0);
    click(&mut ui, p)?;
    let d = &ui.app().doc.data;
    let holes: usize = d.elements.values().map(|e| if let Body::Wall { openings, .. } = &e.body { openings.len() } else { 0 }).sum();
    ensure!(holes == 1, "開口があかない");

    // 床：長方形
    ui.key(Key::F)?;
    let (a, b) = (plan(&mut ui, 0.0, 0.0), plan(&mut ui, 18000.0, 12000.0));
    click(&mut ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.save(&out.join("03-slab.png"))?;
    click(&mut ui, b)?;
    ensure!(count(&mut ui, Role::Floor) == 1, "床が張れない");

    // 多角形の床。最初の点に戻って閉じる。
    ui.app().run(Action::LevelUp);
    ui.app().opt.shape = crate::app::Shape::Polygon;
    for (x, y) in [(0.0, 0.0), (12000.0, 0.0), (18000.0, 6000.0), (0.0, 12000.0), (0.0, 0.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ensure!(count(&mut ui, Role::Floor) == 2, "多角形の床が閉じない");
    ui.app().run(Action::LevelDown);

    // 範囲選択 → 上の階へ複写 → 元に戻す → やり直す
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    let (a, b) = (plan(&mut ui, -2500.0, 14500.0), plan(&mut ui, 20500.0, -2500.0));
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
    let (a, b) = (space(&mut ui, DVec3::new(18000.0, 0.0, 0.0)), space(&mut ui, DVec3::new(18000.0, 6000.0, 7000.0)));
    click(&mut ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.save(&out.join("05-brace.png"))?;
    click(&mut ui, b)?;
    let d = &ui.app().doc.data;
    let brace = d.elements.values().find(|e| d.types[&e.ty].role == Role::Brace).cloned();
    let Some(Body::Member { a, b, .. }) = brace.map(|b| b.body) else { anyhow::bail!("斜材が置かれない") };
    ensure!((d.z(&a), d.z(&b)) == (0.0, 7000.0), "3Dのスナップ: {a:?} {b:?}");

    // 3D：部材をクリックして選び、削除する
    ui.key(Key::V)?;
    let before = ui.app().doc.data.elements.len();
    let p = space(&mut ui, DVec3::new(0.0, 0.0, 5000.0));
    click(&mut ui, p)?;
    ensure!(ui.app().selected.len() == 1, "3Dで選べない");
    ui.save(&out.join("06-selected.png"))?;

    // 右の欄で「せい」を打ち替えると、同じ符号の柱すべてが変わる
    let c1 = *ui.app().selected.iter().next().unwrap();
    let ty = ui.app().doc.data.elements[&c1].ty;
    let height = |ui: &mut Headless| ui.app().doc.data.types[&ty].section.size().1;
    ui.click(1178.0, 637.0)?;
    ui.modifiers = Modifiers::COMMAND;
    ui.key(Key::A)?;
    ui.modifiers = Modifiers::NONE;
    ui.text("500*2")?;
    ensure!(ui.app().selected.len() == 1, "欄に打った文字が図面の操作になった");
    ui.key(Key::Enter)?;
    ui.step(vec![])?;
    ensure!(height(&mut ui) == 1000.0, "断面を変えられない: {}", height(&mut ui));
    ui.save(&out.join("06b-section.png"))?;
    ui.app().run(Action::Undo);
    ensure!(height(&mut ui) == 800.0, "断面の変更を1回で戻せない");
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

    // 開き直しても同じ内容で、続けて元に戻せる
    let saved = ui.app().doc.data.elements.clone();
    drop(ui);
    let mut ui = Headless::new(&dir.join("edit.lbim"), 1320.0, 820.0, 2.0)?;
    ensure!(ui.app().doc.data.elements == saved, "保存した内容と違う");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.elements.len() == before, "開き直した後に元へ戻せない");

    // 空の建物に、割付・移動・小屋組を試す
    ui.app().open(&dir.join("tools.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.key(Key::R)?;
    ui.app().opt.pitch = 1000.0;
    for (x, y) in [(0.0, 0.0), (6000.0, 0.0), (0.0, 6000.0), (6000.0, 6000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ensure!(count(&mut ui, Role::Beam) == 7, "割付: {}", count(&mut ui, Role::Beam));
    ui.key(Key::V)?;
    ui.app().run(Action::SelectAll);
    ui.key(Key::G)?;
    let (a, b) = (plan(&mut ui, 0.0, 0.0), plan(&mut ui, 3000.0, 0.0));
    click(&mut ui, a)?;
    ui.hover(b[0], b[1])?;
    ui.text("１２０００")?;
    ui.key(Key::Enter)?;
    let xs = ui.app().doc.data.elements.values().map(|e| e.points()[0].x).fold(f64::MAX, f64::min);
    ensure!(xs == 12_000.0, "全角の数字で12m動かせない: {xs}");
    ui.key(Key::Y)?;
    ui.app().opt.roof = RoofKind::Shed;
    for (x, y) in [(0.0, 0.0), (6000.0, 6000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ensure!(count(&mut ui, Role::Rafter) > 10 && count(&mut ui, Role::Roof) == 1, "小屋組ができない");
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
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    let p = plan(&mut ui, 6000.0, -2500.0);
    ui.hover(p[0], p[1])?;
    ui.text("3000")?;
    ui.save(&out.join("11-arc.png"))?;
    ui.key(Key::Enter)?;
    ui.key(Key::Escape)?;
    let wall = ui.app().doc.data.elements.values().find_map(|e| if let Body::Wall { bulge, .. } = e.body { Some(bulge) } else { None });
    ensure!(wall.is_some_and(|b| (b - 0.5).abs() < 1e-9), "矢高3mの円弧にならない: {wall:?}");
    ui.key(Key::O)?;
    let p = plan(&mut ui, 6000.0, -3000.0);
    click(&mut ui, p)?;
    let hole = ui.app().doc.data.elements.values().find_map(|e| if let Body::Wall { openings, .. } = &e.body { openings.first().copied() } else { None });
    ensure!(hole.is_some_and(|o| o.fill == crate::doc::Fill::Sliding), "円弧の壁に窓が入らない");
    ui.key(Key::L)?;
    for (x, y) in [(0.0, 12000.0), (12000.0, 12000.0), (6000.0, 15000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ui.key(Key::Escape)?;
    ensure!(count(&mut ui, Role::Curtain) == 1, "カーテンウォールが置けない");
    ui.app().opt.arc = false;
    ui.key(Key::F)?;
    ui.app().opt.shape = crate::app::Shape::Circle;
    for (x, y) in [(6000.0, 6000.0), (12000.0, 6000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    // 多角形の床の1辺を円弧にする
    ui.app().run(Action::LevelUp);
    ui.app().opt.shape = crate::app::Shape::Polygon;
    for (x, y) in [(0.0, 0.0), (0.0, 12000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ui.app().opt.arc = true;
    for (x, y) in [(12000.0, 12000.0), (6000.0, 15000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ui.app().opt.arc = false;
    for (x, y) in [(12000.0, 0.0), (0.0, 0.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    let corners = ui.app().doc.data.elements.values().filter_map(|e| if let Body::Slab { outline, .. } = &e.body { Some(outline.len()) } else { None }).collect::<Vec<_>>();
    ensure!(corners.len() == 2 && corners.iter().all(|n| *n > 12), "曲線の床: {corners:?}");
    // L字の寄棟
    ui.app().run(Action::LevelUp);
    ui.key(Key::Y)?;
    (ui.app().opt.roof, ui.app().opt.roof_polygon) = (RoofKind::Hip, true);
    for (x, y) in [(0.0, 0.0), (12000.0, 0.0), (12000.0, 6000.0), (6000.0, 6000.0), (6000.0, 12000.0), (0.0, 12000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ui.save(&out.join("12-hip-draft.png"))?;
    ui.key(Key::Enter)?;
    ensure!(count(&mut ui, Role::Roof) == 6, "L字の寄棟: {}面", count(&mut ui, Role::Roof));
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
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    ensure!(count(&mut ui, Role::Girder) == 11, "ヴォールトの梁: {}", count(&mut ui, Role::Girder));
    ui.key(Key::Escape)?;
    ui.save(&out.join("14-vault.png"))?;

    // 寸法を書き込み、図面を下見してPDFに書き出す
    ui.app().open(&dir.join("sheet.lbim"), Some(Template::Concrete))?;
    ui.settle()?;
    ui.key(Key::M)?;
    // X1・Y1 から X2・Y2 を、下に引き出して測ると横の長さになる
    for (x, y) in [(0.0, 0.0), (6500.0, 7500.0), (3000.0, -3000.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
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

    for (t, name) in [(Template::House, "house"), (Template::Concrete, "concrete"), (Template::Tower, "tower"), (Template::Twisted, "twisted"), (Template::Home, "home")] {
        ui.app().open(&dir.join(format!("{name}.lbim")), Some(t))?;
        ui.save(&out.join(format!("10-{name}.png")))?;
        let app = ui.app();
        let w = app.model.check(&app.doc.data).len();
        println!("{name}: {} 部材  形状 {}  点検 {w}件", ui.app().doc.data.elements.len(), ui.app().model.shape_count());
    }
    // 部品：壁の近くに置くと、背面が壁に付く
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ui.key(Key::N)?;
    let ty = crate::build::type_ids(&ui.app().doc.data);
    ui.app().set_type(crate::app::Tool::Object, ty["本棚"]);
    let before: std::collections::HashSet<_> = ui.app().doc.data.elements.keys().copied().collect();
    let p = plan(&mut ui, 9400.0, 2900.0);
    click(&mut ui, p)?;
    let placed = ui.app().doc.data.elements.iter().find(|e| !before.contains(e.0)).map(|e| (*e.0, e.1.body.clone()));
    let Some((shelf, Body::Object { at, angle, .. })) = placed else { anyhow::bail!("部品が置けない") };
    // 東の外壁（芯 x = 10010、厚さ150）の内側の面に、奥行き300の本棚の背面が付く
    ensure!((at.x - (10_010.0 - 75.0 - 150.0)).abs() < 1.0 && (angle - 270.0).abs() < 1e-6, "壁に沿わない: {} {angle}", at.x);
    // 選択すると出る点をドラッグして動かす
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().selected = [shelf].into();
    ui.step(vec![])?;
    let (a, b) = (plan(&mut ui, at.x, at.y), plan(&mut ui, 8000.0, 2000.0));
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
    for (x, y) in [(0.0, 0.0), (3640.0, 3640.0)] {
        let p = plan(&mut ui, x, y);
        click(&mut ui, p)?;
    }
    let area = ui.app().doc.data.rooms.values().last().map_or(0.0, |r| r.area());
    ensure!(ui.app().doc.data.rooms.len() == rooms + 1 && (area - 13.2496).abs() < 1e-6, "部屋: {area}");
    ui.app().run(Action::Undo);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.save(&out.join("17-parts.png"))?;
    // レンダリング：下書きの品質で最後まで進める
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(12.5, -11.0, 1.6), yaw: 118f32.to_radians(), pitch: 0.07, ortho: 0.0 };
    ui.app().run(Action::Render);
    if let Some(s) = &mut ui.app().windows.studio {
        s.settings.samples = 32;
    }
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut times = vec![];
    while !ui.app().windows.studio.as_ref().is_some_and(|s| s.finished()) && std::time::Instant::now() < limit {
        let t = std::time::Instant::now();
        ui.step(vec![])?;
        times.push(t.elapsed().as_secs_f32() * 1e3);
    }
    times.sort_by(f32::total_cmp);
    if let Some(last) = times.len().checked_sub(1) {
        println!("レンダリング中の1フレーム: 中央値 {:.1}ms  95% {:.1}ms", times[last / 2], times[last * 95 / 100]);
    }
    ensure!(ui.app().windows.studio.as_ref().is_some_and(|s| s.finished()), "レンダリングが終わらない");
    ui.save(&out.join("18-render.png"))?;

    println!("操作の確認はすべて成功  画像: {}", out.display());
    Ok(())
}

/// 高さ100mの見本と、それを並べて増やしたモデルで、操作ごとの時間を測る
pub fn bench(out: &Path, limit: usize) -> Result<()> {
    use crate::doc::{Item, Level};
    use crate::memory::{footprint, mb};
    use std::time::Instant;
    let dir = out.join("bench");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    println!("| 部材 | 操作 | 中央値 ms | 95% ms | 最大 ms |\n|---|---|---|---|---|");
    for (template, copies) in [(Template::Twisted, 1), (Template::Tower, 1), (Template::Tower, 30)].into_iter().take(limit) {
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
        println!("| {n} | メモリ {:.0}MB |", mb(footprint().0));
        ui.save(&out.join(format!("20-bench-{template:?}-{copies}.png")))?;
    }
    Ok(())
}

/// ファイルを開いた直後の画面を画像にする
pub fn shot(file: &Path, out: &Path) -> Result<()> {
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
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
        let p = plan(&mut ui, 7500.0, 6000.0);
        let rgb = ui.pixel(p[0] as u32, p[1] as u32)?;
        let floor = plan(&mut ui, 7500.0, 5000.0);
        let base = ui.pixel(floor[0] as u32, floor[1] as u32)?;
        ensure!(rgb[0] < 80 && base[0] > 100, "切り口が塗られない（壁が先: {wall_first}）: 壁 {rgb:?} 基礎 {base:?}");
    }
    Ok(())
}

/// 画面を開かずにレンダリングする。--view は視点の位置（m）と、向き（+x を0とする反時計回りの度、仰角の度）。
pub fn render(file: &Path, out: &Path, args: &[String]) -> Result<()> {
    use crate::render::{Render, Settings, World};
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
    let num = |k: &str, d: f64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let doc = crate::doc::Doc::open(file)?;
    let (mut model, mut scene) = (crate::derive::Model::default(), crate::scene::Scene::default());
    model.rebuild(&doc.data, &mut scene);
    let v: Vec<f32> = get("--view").unwrap_or("-9,-13,2,55,2").split(',').filter_map(|v| v.parse().ok()).collect();
    ensure!(v.len() == 5, "--view は5つの数で指定する");
    let cam = crate::camera::Camera { eye: glam::Vec3::new(v[0], v[1], v[2]), yaw: v[3].to_radians(), pitch: v[4].to_radians(), ortho: 0.0 };
    let set = Settings {
        width: num("--width", 1280.0) as u32, height: num("--height", 720.0) as u32, samples: num("--samples", 128.0) as u32,
        month: num("--month", 4.0) as u32, day: num("--day", 20.0) as u32, hour: num("--hour", 10.0), lens: num("--lens", 22.0) as f32,
        exposure: num("--exposure", 0.0) as f32, white: get("--white") == Some("1"), denoise: get("--denoise") != Some("0"), ..Default::default()
    };
    let ground = doc.data.sorted_levels().first().map_or(0.0, |l| l.1.z / 1000.0) as f32 - 0.02;
    let t = std::time::Instant::now();
    let world = World::new(&scene, &model, 0, crate::engine::NO_CLIP, ground)?;
    println!("形状の準備 {:.2}秒  三角形 {}  {:.1}MB", t.elapsed().as_secs_f32(), world.triangles(), world.bytes() as f64 / 1e6);
    let gpu = crate::engine::Gpu::headless()?;
    let mut r = Render::new(&gpu, &world, &cam, &set);
    r.run(&gpu)?;
    let rays = set.width as f64 * set.height as f64 * r.done as f64 / 1e6;
    println!("{}×{}  標本 {}  {:.2}秒  {:.1}百万経路/秒  最大メモリ {:.0}MB", set.width, set.height, r.done, r.seconds, rays / r.seconds as f64, crate::memory::mb(crate::memory::footprint().1));
    crate::bench::save(&gpu, &r.texture, out)
}
