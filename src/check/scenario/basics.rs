//! 作図、曲線、図面、部品、編集の基本の操作

use super::*;

/// 柱、梁、壁、床を描き、複写、元に戻す操作、3Dでの操作、符号の変更を試す。戻り値は、最後の操作の前の部材の数。
pub(super) fn frame(ui: &mut Headless, out: &Path) -> Result<usize> {
    columns(ui)?;

    beams_and_walls(ui, out)?;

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

    copy_up(ui, out)?;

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
    set(ui, "tool", "せい", 0, "500*2".into())?;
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
    let list = ui.command(json!({ "do": "catalog" }))?;
    let found = list["actions"].as_array().into_iter().flatten().find(|a| a["alias"].as_str().is_some_and(|t| t.contains("てんけん")));
    let id = found.and_then(|a| a["id"].as_str()).context("ひらがなで点検を探せない")?.to_owned();
    act(ui, &id)?;
    ensure!(!rows(ui, "checks")?.is_empty(), "点検の結果が出ない");
    ui.command(json!({ "do": "dismiss", "name": "checks" }))?;
    Ok(before)
}

/// 柱を1本ずつ、または一括で置く。`opt.post` は、階の高さからの下端と上端のずれ（mm）で、置いた柱の高さになる。
fn columns(ui: &mut Headless) -> Result<()> {
    // 柱：通り芯の交点の近くをクリックすると、交点に立つ
    ui.key(Key::C)?;
    let p = plan(ui, 0.0, 0.0);
    ui.click(p[0] + 5.0, p[1] - 4.0)?;
    ensure!(count(ui, Role::Column) == 1, "柱が置かれない");
    let e = ui.app().doc.data.elements.values().next().unwrap().clone();
    ensure!(e.points()[0].xy() == glam::DVec2::ZERO, "通り芯に吸着しない: {:?}", e.points()[0]);

    // 上下端のずれ：階を基準にしたまま、下端を50mm上げ、上端を200mm下げる
    ui.app().opt.post = [50.0, -200.0];
    let p = plan(ui, 3000.0, 3000.0);
    click(ui, p)?;
    let d = &ui.app().doc.data;
    let post = d.elements.values().find(|e| e.points()[0].xy() == glam::DVec2::splat(3000.0)).cloned().context("ずれを付けた柱が置かれない")?;
    let [a, b] = post.points()[..] else { bail!("柱に上下端がない") };
    ensure!((a.dz, b.dz) == (50.0, -200.0) && Some(b.level) == d.level_above(a.level, 1), "柱の上下端: {a:?} {b:?}");
    // 上端が下端より低くなるときは置かない
    ui.app().opt.post = [0.0, -4000.0];
    let p = plan(ui, 9000.0, 3000.0);
    click(ui, p)?;
    ensure!(count(ui, Role::Column) == 2, "上下が逆の柱が置かれた");
    ui.app().run(Action::GridColumns);
    ensure!(count(ui, Role::Column) == 2, "上下が逆の柱が一括で置かれた");
    ui.app().run(Action::Undo);
    ensure!(count(ui, Role::Column) == 1, "柱を元に戻せない");

    // ずれを付けて一括で配置しても、すでにある柱とは重ならない
    ui.app().opt.post = [0.0, 100.0];
    ui.app().run(Action::GridColumns);
    ensure!(count(ui, Role::Column) == 12, "ずれを付けた柱の一括配置: {}", count(ui, Role::Column));
    ui.app().run(Action::Undo);
    ui.app().opt.post = [0.0; 2];

    // 一括配置：すでにある1本は重ならない
    ui.app().run(Action::GridColumns);
    ensure!(count(ui, Role::Column) == 12, "柱の一括配置: {}", count(ui, Role::Column));
    Ok(())
}

/// 梁は、方向を指して長さを打つ。壁には開口をあける。
fn beams_and_walls(ui: &mut Headless, out: &Path) -> Result<()> {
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
    Ok(())
}

/// 範囲選択した部材を上の階へ複写し、元に戻して、やり直す
fn copy_up(ui: &mut Headless, out: &Path) -> Result<()> {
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
    Ok(())
}

/// 割付、小屋組、円弧、多角形の床、寄棟、ヴォールト
pub(super) fn curves(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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

    curved_parts(ui, dir, out)?;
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

/// 円弧の壁と梁、円い床、カーテンウォール、L字の寄棟。`opt.arc` がオンの間は、3点目で円弧の膨らみが決まる。
fn curved_parts(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
    Ok(())
}

/// 表示している表の行
fn table(ui: &mut Headless) -> Result<Vec<Value>> {
    let t = ui.command(json!({ "do": "rows" }))?;
    t["rows"].as_array().cloned().with_context(|| format!("表ができていない: {t}"))
}

/// 寸法の書き込みと図面。躯体だけの見本も開いてみる。
pub(super) fn sheets(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
    ensure!(table(ui)?.is_empty(), "編集した後の数量表が古い");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while ui.app().exporting_ifc() && std::time::Instant::now() < limit {
        ui.step(vec![])?;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ensure!(std::fs::read_to_string(&ifc)?.contains("IFCCOLUMN"), "IFC に、書き出しを始めたときの柱がない");
    ui.app().run(Action::Undo);
    ui.settle()?;
    ensure!(!table(ui)?.is_empty(), "元に戻した後の数量表が古い");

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
pub(super) fn parts(ui: &mut Headless, out: &Path) -> Result<()> {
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
    ui.command(json!({ "do": "run", "name": "Copy" }))?;
    let n = ui.app().doc.data.elements.len();
    ui.app().run(Action::LevelUp);
    ui.command(json!({ "do": "run", "name": "Paste" }))?;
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

/// 線の編集、部屋の自動認識、床の穴、屋根に合わせた壁、層
pub(super) fn editing(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
    rooms_follow(ui, out)?;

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

    gables(ui, out)?;
    // 表
    ui.app().run(Action::Tables);
    ui.save(&out.join("23-tables.png"))?;
    let app = ui.app();
    let warnings = app.model.check(&app.doc.data);
    println!("編集の試験: {} 部材  点検 {}件", ui.app().doc.data.elements.len(), warnings.len());
    Ok(())
}

/// 壁に囲まれた部屋を作り、壁を動かすと、部屋の輪郭と面積も一緒に変わること
fn rooms_follow(ui: &mut Headless, out: &Path) -> Result<()> {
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
    Ok(())
}

/// 切妻屋根の妻壁が屋根まで延び、勾配を変えると作り直されること。壁に層を付けた見た目の画像も残す。
fn gables(ui: &mut Headless, out: &Path) -> Result<()> {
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
    Ok(())
}
