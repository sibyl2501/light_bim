//! glTF の3Dモデル

use super::*;

pub(super) fn models(dir: &Path, out: &Path) -> Result<()> {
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
