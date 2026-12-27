//! IFC を開いて見る画面

use super::*;

/// IFC を開いて見る：色、視点の候補、高画質の表示、材料の変更、部材の情報、周辺
pub(super) fn viewer(dir: &Path, out: &Path) -> Result<()> {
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
    plain_space(&mut ui, out)?;
    // リアルな表示にして視点を止めておくと、高画質の計算が始まる
    ui.app().toggle_fine();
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

/// 初めの3Dは簡単な陰影で描き、高画質の計算をしない。影は切り替えられ、消すと元の画像に戻る。
fn plain_space(ui: &mut Headless, out: &Path) -> Result<()> {
    let look = |ui: &mut Headless, file: &str| {
        ui.save(&out.join(file))?;
        ui.pixels()
    };
    ensure!(!ui.app().viewer.fine && !ui.app().viewer.shade, "初めから、影かリアルな表示が選ばれている");
    let plain = look(ui, "40-viewer-plain.png")?;
    ui.app().toggle_shade();
    let shade = look(ui, "40-viewer-shade.png")?;
    ui.app().toggle_shade();
    let back = look(ui, "40-viewer-plain.png")?;
    ensure!(ui.app().live_done().is_none(), "リアルな表示を選んでいないのに、高画質の計算をしている");
    // 影の付いた所は暗くなり、消すと元に戻る
    let darker = plain.iter().zip(&shade).filter(|(a, b)| **a > **b + 20).count();
    let changed = plain.iter().zip(&back).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    ensure!(darker > plain.len() / 200 && changed < plain.len() / 2000, "影の切り替えが画像に表れない: 暗くなった値 {darker}、戻らない値 {changed}、全体 {}", plain.len());
    Ok(())
}

/// 右の欄をスクロールし、その文字を見える所に出す。画面の外の文字は探せないので、上の端まで戻してから、少しずつ下へ進める。
pub(super) fn reveal(ui: &mut Headless, text: &str) -> Result<()> {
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
pub(super) fn carried_finishes(ui: &mut Headless, dir: &Path, out: &Path, ifc: &Path, id: Id, p: &crate::paint::Paint) -> Result<()> {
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
