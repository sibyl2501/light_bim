//! 画面の操作の速さと、結果が出るまでの時間を測る

use super::scenario::plan;
use crate::app::{Action, Headless, Layout};
use crate::build::Template;
use crate::bench::{footprint, mb};
use crate::doc::{Element, Id, Item, Level, Role};
use anyhow::{Result, ensure};
use egui::Key;
use std::path::Path;
use std::time::Instant;

/// 1つの操作を繰り返した時間 v（ms）から、中央値、95%、最大を、表の1行として出力する。n は建物の名前と部材の数。
fn report(n: &str, name: &str, mut v: Vec<f32>) {
    v.sort_by(f32::total_cmp);
    let at = |p: f32| v[((v.len() - 1) as f32 * p) as usize];
    println!("| {n} | {name} | {:.1} | {:.1} | {:.1} |", at(0.5), at(0.95), at(1.0));
}

/// 操作 f にかかった時間（ms）
fn timed(ui: &mut Headless, f: &mut dyn FnMut(&mut Headless) -> Result<()>) -> Result<f32> {
    let t = Instant::now();
    f(ui)?;
    Ok(t.elapsed().as_secs_f32() * 1e3)
}

/// 高さ100mの見本と、それを並べて増やしたモデルで、操作ごとの時間を測る
pub fn bench(out: &Path, skip: usize, limit: usize) -> Result<()> {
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
        time_pointing(&mut ui, &n)?;

        let columns: Vec<_> = {
            let d = &ui.app().doc.data;
            let mut c: Vec<_> = d.elements.iter().filter(|(_, e)| d.types[&e.ty].role == Role::Column).map(|(i, e)| (*i, e.clone())).collect();
            c.sort_by_key(|c| c.0);
            c
        };
        time_edits(&mut ui, &n, &columns)?;
        // 前のバージョンと比べられるように、ここまでの操作の後のメモリも記録する
        println!("| {n} | メモリ {:.0}MB |", mb(footprint().0));
        time_types(&mut ui, &n, &columns)?;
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
        report(&n, &format!("柱 {k} 本をつかんで動かす"), v);
        let v = vec![timed(&mut ui, &mut |ui| ui.release())?];
        report(&n, &format!("柱 {k} 本を置く"), v);
        let c = ui.app().screen(1).rect.center();
        ui.hover(c.x, c.y)?;
        let v = (0..20).map(|i| Ok(timed(&mut ui, &mut |ui| ui.swipe(if i % 2 == 0 { 90.0 } else { -90.0 }, 0.0))? / 9.0)).collect::<Result<_>>()?;
        report(&n, "2本指で3Dを回す（1フレーム平均）", v);
    }
    Ok(())
}

/// 視点を回す、カーソルを動かす、部材を指すときの時間。建物の内容は変えないので、描画とスナップの重さが表れる。
fn time_pointing(ui: &mut Headless, n: &str) -> Result<()> {
    let mut v = vec![];
    for i in 0..120 {
        let a = i as f32 * 0.05;
        v.push(timed(ui, &mut |ui| {
            let c = glam::Vec3::new(21.0, 12.0, 45.0);
            ui.app().panes[1].cam = crate::camera::Camera::look(c + glam::Vec3::new(a.cos() * 110.0, a.sin() * 110.0, 40.0), c);
            ui.step(vec![])
        })?);
    }
    report(n, "3Dの視点を回す（画面全体）", v);
    ui.key(Key::B)?;
    let p = plan(ui, 0.0, 0.0);
    ui.click(p[0], p[1])?;
    let v = (0..120).map(|i| timed(ui, &mut |ui| ui.hover(p[0] + i as f32 * 1.3, p[1] - i as f32 * 0.4))).collect::<Result<_>>()?;
    report(n, "梁を描きながらカーソルを動かす", v);
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    let s = ui.app().screen(1).rect;
    let v = (0..120).map(|i| timed(ui, &mut |ui| ui.hover(s.left() + 60.0 + i as f32 * 3.0, s.center().y))).collect::<Result<_>>()?;
    report(n, "3Dで部材を指す", v);
    Ok(())
}

/// 柱を動かす、元に戻す、階高を変えるときの時間。変わった部材と隣の部材の立体を求め直す重さ（derive.rs の update）が表れる。
fn time_edits(ui: &mut Headless, n: &str, columns: &[(Id, Element)]) -> Result<()> {
    let mut v = vec![];
    for i in 0..40 {
        let (id, mut e) = columns[i * 37 % columns.len()].clone();
        e.map_xy(|p| p + glam::DVec2::new(100.0, 0.0));
        v.push(timed(ui, &mut |ui| {
            ui.app().commit("柱を移動", vec![(id, Some(Item::Element(e.clone())))]);
            ui.step(vec![])
        })?);
    }
    report(n, "柱を1本動かして描き直す", v);
    let v = (0..40).map(|_| timed(ui, &mut |ui| { ui.app().run(Action::Undo); ui.step(vec![]) })).collect::<Result<_>>()?;
    report(n, "元に戻して描き直す", v);
    let mut v = vec![];
    for i in 0..8 {
        let levels: Vec<_> = ui.app().doc.data.sorted_levels().into_iter().map(|(i, l)| (i, l.clone())).collect();
        let d = if i % 2 == 0 { 200.0 } else { -200.0 };
        let items = levels[5..].iter().map(|(i, l)| (*i, Some(Item::Level(Level { z: l.z + d, ..l.clone() })))).collect();
        let mut items = Some(items);
        v.push(timed(ui, &mut |ui| {
            if let Some(i) = items.take() { ui.app().commit("階高を変更", i); }
            ui.step(vec![])
        })?);
    }
    report(n, "5階の階高を変える（上の全部材が動く）", v);
    Ok(())
}

/// 柱の符号の仕上げと断面を変え、同じ符号の柱をすべて選んだときの時間
fn time_types(ui: &mut Headless, n: &str, columns: &[(Id, Element)]) -> Result<()> {
    let s = ui.app().screen(1).rect;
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
            timed(ui, &mut |ui| {
                if let Some(i) = items.take() { ui.app().commit("符号を変更", i); }
                ui.step(vec![])
            })
        }).collect::<Result<_>>()?;
        report(n, name, v);
    }
    ui.app().selected = [id].into();
    ui.app().run(Action::SelectSame);
    let picked = ui.app().selected.len();
    let v = (0..60).map(|i| timed(ui, &mut |ui| ui.hover(s.left() + 60.0 + i as f32 * 3.0, s.center().y + 20.0))).collect::<Result<_>>()?;
    report(n, &format!("柱 {picked} 本を選択してから、カーソルを動かす"), v);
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

/// 2408×1506画素の画面に3Dだけを表示して視点を動かし続け、1コマの時間を CPU と GPU に分けて測る。
/// CPU の処理と GPU の完了を順に待つので、2つを重ねて進められる実際の画面より、合計は長くなる。
pub fn motion(file: &Path) -> Result<()> {
    let wheel = |phase, x: f32, y: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point, delta: egui::vec2(x, y), phase, source: egui::MouseWheelSource::Trackpad, modifiers: Default::default(),
    };
    println!("| 表示 | 動かし方 | CPU 中央値 ms | CPU 95% | うち3Dの準備 | うち視野判定 | GPU 中央値 ms | GPU 95% | 解像度 % | 16.7ms を超えたコマ % |");
    println!("|---|---|---|---|---|---|---|---|---|---|");
    for (mode, shade, fine) in [("ふだん", false, false), ("影あり", true, false), ("リアル", false, true)] {
        let mut ui = Headless::new(file, 1204.0, 753.0, 2.0)?;
        (ui.app().viewer.shade, ui.app().viewer.fine) = (shade, fine);
        ui.app().run(Action::Layout(Layout::Space));
        ui.settle()?;
        ui.app().run(Action::Fit);
        ui.settle()?;
        let c = ui.app().screen(1).rect.center();
        ui.hover(c.x, c.y)?;
        for name in ["回転", "近づく", "近くで回転", "止めて再開"] {
            if name == "止めて再開" {
                // 高画質の計算が進んでいるところで動かし始める
                let from = std::time::Instant::now();
                while from.elapsed().as_secs_f32() < 2.5 {
                    ui.step(vec![])?;
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
            let frames = if name == "止めて再開" { 12 } else { 150 };
            let mut v: [Vec<f32>; 6] = Default::default();
            let spin = name != "近づく";
            if spin {
                ui.step(vec![wheel(egui::TouchPhase::Start, 0.0, 0.0)])?;
            }
            for _ in 0..frames {
                ui.step(vec![if spin { wheel(egui::TouchPhase::Move, 8.0, 0.0) } else { egui::Event::Zoom(1.012) }])?;
                let st = ui.app().panes[1].stats;
                for (list, x) in v.iter_mut().zip([ui.spent[0], st.cpu_ms, st.cull_ms, st.gpu_ms, st.scale * 100.0, ui.spent[1]]) {
                    list.push(x);
                }
            }
            if spin {
                ui.step(vec![wheel(egui::TouchPhase::End, 0.0, 0.0)])?;
            }
            let late = v[5].iter().filter(|x| **x > 1e3 / 60.0).count() * 100 / frames;
            v.iter_mut().for_each(|x| x.sort_by(f32::total_cmp));
            let at = |k: usize, p: usize| v[k][(frames - 1) * p / 100];
            println!("| {mode} | {name} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.0} | {late} |",
                at(0, 50), at(0, 95), at(1, 50), at(2, 50), at(3, 50), at(3, 95), at(4, 50));
        }
    }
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
    // 開始を押すまでは3Dを見せる
    measure("レンダリングの画面にする", &mut |ui| { ui.app().run(Action::Render) }, &|ui| !ui.app().panes[1].busy())?;
    measure("レンダリングを始める", &mut |ui| ui.app().start_render(), &|ui| ui.app().render_done() >= 1)?;
    measure("3Dの画面に戻る", &mut |ui| { ui.app().stop_render(); ui.app().run(Action::Layout(Layout::Space)) }, &shown)?;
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
