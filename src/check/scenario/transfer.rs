//! IFC と DXF の受け渡し

use super::*;

/// 下図、DXF、IFC の受け渡し
pub(super) fn exchange(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
