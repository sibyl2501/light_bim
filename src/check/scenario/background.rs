//! ほかのタブやアプリに移っている間のレンダリング

use super::*;

/// ほかのタブを見ている間も、レンダリングが続くこと
pub(super) fn background(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
