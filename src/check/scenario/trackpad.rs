//! トラックパッドの指の操作

use super::*;
use crate::app::{Hand, Pace, Tool};
use glam::DVec2;

/// 点の並び v を、d だけずらしたもの。動かした後の壁の両端と比べる。
fn up(v: &[DVec2], d: DVec2) -> Vec<DVec2> {
    v.iter().map(|p| *p + d).collect()
}

/// トラックパッドの指の操作
pub(super) fn trackpad(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("trackpad.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    plane_gestures(ui)?;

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

    move_wall(ui, out, wall, &home)?;

    copy_wall(ui, wall, &home)?;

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

    space_gestures(ui, wall, &home)?;

    kept_settings(ui, dir, wall, &home)?;
    batched(ui, wall)?;
    // 「表示」のメニューの項目と同じ操作で、画面の動きを選べる
    act(ui, "Pace(Half)")?;
    ensure!(ui.app().control.pace == Pace::Half, "画面の動きを選べない");
    act(ui, "Pace(Auto)")?;
    println!("トラックパッドの試験: 成功");
    Ok(())
}

/// 平面での2本指の移動、ピンチ、ホイールと、「拡大と移動の速さ」の設定。速さを上げると、同じ指の動きで画面が大きく動くこと。
fn plane_gestures(ui: &mut Headless) -> Result<()> {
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
    Ok(())
}

/// 選んだ壁を3本指で動かし、離した直後に打った数字で距離を直す。home は、動かす前の両端の位置（mm）。
fn move_wall(ui: &mut Headless, out: &Path, wall: Id, home: &[DVec2]) -> Result<()> {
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
    ensure!(ends(ui, wall) == up(home, DVec2::new(0.0, 6000.0)), "壁が通り芯まで動かない: {:?}", ends(ui, wall));
    // 離した直後に打った数字で、距離を直せる。1 から 5 も道具の切り替えにしない。
    ui.text("15")?;
    ui.key(Key::Num1)?;
    ui.text("20")?;
    ui.save(&out.join("29-nudge.png"))?;
    ui.key(Key::Enter)?;
    ensure!(ui.app().tool == Tool::Select && ends(ui, wall) == up(home, DVec2::new(0.0, 1520.0)), "距離を直せない: {:?}", ends(ui, wall));
    // 続けて直せる。消し過ぎても部材は消えない。
    ui.text("9")?;
    ui.key(Key::Backspace)?;
    ui.key(Key::Backspace)?;
    ensure!(ui.app().doc.data.elements.len() == 2, "数字を消したら部材が消えた");
    ui.text("300,910")?;
    ui.key(Key::Enter)?;
    ensure!(ends(ui, wall) == up(home, DVec2::new(300.0, 910.0)), "横と縦で直せない: {:?}", ends(ui, wall));
    // 直した分も含めて、1回で元に戻る
    ui.app().run(Action::Undo);
    ensure!(ends(ui, wall) == home, "1回で元に戻らない: {:?}", ends(ui, wall));
    Ok(())
}

/// 動かしている途中の数字の入力、Esc での取り消し、Shift での向きの固定と、Option を押しながらの複写
fn copy_wall(ui: &mut Headless, wall: Id, home: &[DVec2]) -> Result<()> {
    // 壁の途中の点と、そこから6m上の通り芯の近くの点
    let (a, b) = (plan(ui, 3000.0, 0.0), plan(ui, 3060.0, 5960.0));
    // つかんでいる間に打った数字は、離したときの距離になる
    ui.app().selected = [wall].into();
    ui.step(vec![])?;
    ui.hold(a, b)?;
    ui.text("2730")?;
    ui.release()?;
    ensure!(ends(ui, wall) == up(home, DVec2::new(0.0, 2730.0)) && ui.app().input.typed.is_empty(), "動かしている間に打った距離にならない: {:?}", ends(ui, wall));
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
    ensure!(ui.app().doc.data.elements.len() == 3 && ends(ui, new[0]) == up(home, DVec2::new(0.0, 1820.0)), "複写の距離を直せない");
    // ほかの部材を選んだ後は、数字を距離として受け取らない
    click(ui, a)?;
    ui.text("9")?;
    ensure!(ui.app().input.typed.is_empty(), "選び直した後も数字を受け取る");
    ui.app().run(Action::Undo);
    ensure!(ui.app().doc.data.elements.len() == 2, "複写を1回で取り消せない");
    Ok(())
}

/// 3Dでの指の操作。視点だけが変わり、部材は動かないこと。
fn space_gestures(ui: &mut Headless, wall: Id, home: &[DVec2]) -> Result<()> {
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
    Ok(())
}

/// マウス用の操作と、設定の保存。操作、速さ、画面の動き、3Dの影は、次に開いたときも前の値のままになること。
fn kept_settings(ui: &mut Headless, dir: &Path, wall: Id, home: &[DVec2]) -> Result<()> {
    let c = ui.app().screen(1).rect.center();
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
    ui.app().toggle_shade();
    ui.app().remember(Some(file));
    ensure!(ui.app().viewer.shade && !ui.app().viewer.fine, "3Dの影の設定が残らない");
    ui.app().toggle_shade();
    ui.app().control.speed = Speed::Even;
    ensure!((ui.app().control.hand, ui.app().control.pace) == (Hand::Trackpad, Pace::Half), "操作を変えると、画面の動きの設定が消える");
    ui.app().run(Action::Pace(Pace::Auto));
    ui.app().remember(None);
    ui.app().control.speed = Speed::Even;
    Ok(())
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
