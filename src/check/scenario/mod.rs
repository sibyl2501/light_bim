//! 画面に出さずに、実際のクリックとキー入力で編集操作を試す。結果の画像も残す。
//!
//! 題材ごとにファイルを分け、このファイルには全体の流れと、どの題材でも使う操作を置く。

mod background;
mod basics;
mod grouping;
mod heights;
mod layers;
mod models;
mod motion;
mod solids;
mod stairs;
mod tabs;
mod trackpad;
mod transfer;
mod viewer;

use crate::app::{Action, Headless, Layout, Speed};
use crate::build::{RoofKind, Template, Twist};
use crate::doc::{Body, Id, Role};
use crate::ifc_read::How;
use anyhow::{Context, Result, bail, ensure};
use egui::{Key, Modifiers, PointerButton};
use glam::DVec3;
use serde_json::{Value, json};
use std::path::Path;
use background::background;
use basics::{curves, editing, frame, parts, sheets};
use grouping::grouping;
use heights::heights;
use layers::layers;
use models::models;
use motion::motion;
use solids::{cut_faces, leaning, solids};
use stairs::stairs;
use tabs::{finishing, tabs};
use trackpad::trackpad;
use transfer::exchange;
use viewer::viewer;

/// ファイル path を開いた作図面。通り芯の外側もクリックできるように、横長にしすぎない大きさにする。
fn canvas(path: &Path) -> Result<Headless> {
    Headless::new(path, 940.0, 754.0, 2.0)
}

/// 平面上の点（mm）を画面の位置に直す
pub fn plan(ui: &mut Headless, x: f64, y: f64) -> [f32; 2] {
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

// ---- Swift の画面の設定 ----
// 設定の欄は Swift が表示し、項目の内容と変更の処理は Rust にある（app/page.rs）。
// ここでは、Swift と同じ指示を送って、項目が並んでいることと、値を変えた結果を確かめる。

/// 画面 page に並ぶ項目。折りたたみの中の項目も、上から順に並べる。
fn rows(ui: &mut Headless, page: &str) -> Result<Vec<Value>> {
    fn flat(list: &Value, out: &mut Vec<Value>) {
        for r in list.as_array().into_iter().flatten() {
            out.push(r.clone());
            flat(&r["rows"], out);
        }
    }
    let mut out = vec![];
    flat(&ui.command(json!({ "do": "page", "name": page }))?["rows"], &mut out);
    Ok(out)
}

/// 画面 page に、文字 text の項目かボタンがあるか
fn shows(ui: &mut Headless, page: &str, text: &str) -> Result<bool> {
    Ok(rows(ui, page)?.iter().any(|r| r["label"] == text || r["kind"] == "buttons" && r["options"].as_array().is_some_and(|o| o.iter().any(|n| n == text))))
}

/// 画面 page の、label という項目の値を v にする。同じ名前の項目があるときは、上から n 番目（0から数える）を変える。
fn set(ui: &mut Headless, page: &str, label: &str, n: usize, v: Value) -> Result<()> {
    let row = rows(ui, page)?.into_iter().filter(|r| r["label"] == label && !r["value"].is_null()).nth(n).with_context(|| format!("{page} に「{label}」の欄がない"))?;
    change(ui, page, &row, v)
}

/// 画面 page のボタン name を押す
fn press(ui: &mut Headless, page: &str, name: &str) -> Result<()> {
    for r in rows(ui, page)? {
        let at = r["options"].as_array().filter(|_| r["kind"] == "buttons").and_then(|o| o.iter().position(|n| n == name));
        if at.is_some() || r["kind"] == "main" && r["label"] == name {
            return change(ui, page, &r, json!(at.unwrap_or(0)));
        }
    }
    bail!("{page} に「{name}」のボタンがない")
}

/// 項目 row を変えたことを伝える。選べない項目なら失敗する。
fn change(ui: &mut Headless, page: &str, row: &Value, v: Value) -> Result<()> {
    ensure!(row["off"] != true, "{page} の「{}」は、今は選べない", row["label"]);
    ui.command(json!({ "do": "page", "name": page, "event": [row["id"], v] }))?;
    ui.settle()
}

/// 名前で操作を実行する。name は Action の書き方（例：Layout(Plan)）。
fn act(ui: &mut Headless, name: &str) -> Result<()> {
    ui.command(json!({ "do": "run", "name": name }))?;
    ui.settle()
}

/// レンダリングの画面を開き、標本の数を決めて、開始のボタンを押す
fn start_render(ui: &mut Headless, samples: u32) -> Result<()> {
    act(ui, "Render")?;
    ui.app().windows.studio.as_mut().context("レンダリングの画面が開かない")?.settings.samples = samples;
    ui.step(vec![])?;
    ui.command(json!({ "do": "start" }))?;
    Ok(())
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
    let mut ui = basics(&dir, out)?;
    tabs(&mut ui, &dir, out)?;
    finishing(&mut ui, &dir, out)?;
    editing(&mut ui, &dir, out)?;
    background(&mut ui, &dir, out)?;
    trackpad(&mut ui, &dir, out)?;
    viewer(&dir, out)?;
    models(&dir, out)?;
    grouping(&mut ui, &dir, out)?;
    exchange(&mut ui, &dir, out)?;
    motion(&mut ui, &dir, out)?;
    layers(&mut ui, &dir, out)?;
    heights(&mut ui, &dir, out)?;
    stairs(&mut ui, &dir, out)?;
    println!("操作の確認はすべて成功  画像: {}", out.display());
    Ok(())
}

/// 新しい建物の作図から、レンダリングまでの基本の操作
fn basics(dir: &Path, out: &Path) -> Result<Headless> {
    let mut ui = canvas(&dir.join("edit.lbim"))?;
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
    let mut ui = canvas(&dir.join("edit.lbim"))?;
    ensure!(ui.app().doc.data.elements == saved, "保存した内容と違う");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.elements.len() == before, "開き直した後に元へ戻せない");

    curves(&mut ui, dir, out)?;
    sheets(&mut ui, dir, out)?;
    parts(&mut ui, out)?;
    quick_render(&mut ui, out)?;
    Ok(ui)
}

/// 題材を1つだけ確かめる（ui-test --only）
pub fn run_only(topic: &str, out: &Path) -> Result<()> {
    let dir = out.join(format!("{topic}-only"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let start = || -> Result<Headless> {
        let mut ui = canvas(&dir.join("start.lbim"))?;
        ui.key(Key::Escape)?;
        Ok(ui)
    };
    match topic {
        "basics" => basics(&dir, out).map(drop),
        "tabs" => tabs(&mut start()?, &dir, out),
        "finish" => finishing(&mut start()?, &dir, out),
        "edit" => editing(&mut start()?, &dir, out),
        "exchange" => {
            crate::build::create(&mut crate::doc::Doc::open(&dir.join("home.lbim"))?, Template::Home);
            exchange(&mut start()?, &dir, out)
        }
        "solid" => solids(&dir, out),
        "lean" => leaning(&dir, out),
        "viewer" => viewer(&dir, out),
        "models" => models(&dir, out),
        "group" => grouping(&mut start()?, &dir, out),
        "render" => background(&mut start()?, &dir, out),
        "trackpad" => trackpad(&mut start()?, &dir, out),
        "motion" => motion(&mut start()?, &dir, out),
        "layers" => layers(&mut start()?, &dir, out),
        "heights" => heights(&mut start()?, &dir, out),
        "stairs" => stairs(&mut start()?, &dir, out),
        _ => bail!("--only には basics、tabs、finish、edit、exchange、solid、lean、viewer、models、group、render、trackpad、motion、layers、heights、stairs のどれかを指定する"),
    }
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
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(12.5, -11.0, 1.6), yaw: 118f32.to_radians(), pitch: 0.07, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
    // 開始を押すまでは計算しない
    ui.app().run(Action::Render);
    ui.settle()?;
    ensure!(ui.app().windows.studio.as_ref().is_some_and(|s| s.render.is_none()), "開始を押していないのに、計算が始まる");
    start_render(ui, 32)?;
    let mut times = finish_render(ui)?;
    times.sort_by(f32::total_cmp);
    if let Some(last) = times.len().checked_sub(1) {
        println!("レンダリング中の1フレーム: 中央値 {:.1}ms  95% {:.1}ms", times[last / 2], times[last * 95 / 100]);
    }
    ui.save(&out.join("18-render.png"))?;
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

/// 部材の両端（mm）
fn ends(ui: &mut Headless, id: Id) -> Vec<glam::DVec2> {
    ui.app().doc.data.elements[&id].points()[..2].iter().map(|p| p.xy()).collect()
}
