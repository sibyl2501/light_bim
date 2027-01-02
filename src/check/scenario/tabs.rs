//! タブの切り替えと、仕上げや納まりの設定

use super::*;

/// タブの切り替え、道具のタイル、階の一覧、レンダリングの画像の上での視点の操作
pub(super) fn tabs(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    use crate::app::Tool;
    ui.app().open(&dir.join("tabs.lbim"), Some(Template::Concrete))?;
    // タブのボタンと同じ操作で切り替え、それぞれの画面の設定が並ぶこと
    for (tab, layout, page, inside) in [
        ("Drawings", Layout::Sheets, "sheets", "用紙"), ("Render", Layout::Render, "render", "日時と場所"),
        ("Layout(Space)", Layout::Space, "levels", "階高"), ("Layout(Split)", Layout::Split, "levels", "階高"), ("Layout(Plan)", Layout::Plan, "levels", "階高"),
    ] {
        act(ui, tab)?;
        ensure!(ui.app().layout == layout, "{tab} に切り替わらない: {:?}", ui.app().layout);
        ensure!(shows(ui, page, inside)?, "{tab} の設定に「{inside}」がない");
    }
    let last = ui.command(json!({ "do": "catalog" }))?["tables"].as_array().map_or(0, |t| t.len() - 1);
    ui.command(json!({ "do": "table", "n": last }))?;
    ui.settle()?;
    let list = ui.command(json!({ "do": "rows" }))?;
    ensure!(ui.app().layout == Layout::Tables && list["rows"].as_array().is_some_and(|r| !r.is_empty()), "表が出ない: {list}");
    act(ui, "Layout(Plan)")?;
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
    act(ui, "Tool(Wall)")?;
    // Tab を押した後も、1文字のキーで道具を切り替えられる
    ui.key(Key::Tab)?;
    ui.key(Key::C)?;
    ensure!(ui.app().tool == Tool::Column, "Tab を押すと、キーで道具を選べなくなる");
    ui.key(Key::K)?;
    ensure!(ui.app().tool == Tool::Wall, "タイルで道具を選べない");
    ui.key(Key::Escape)?;
    // 階の一覧で作業中の階を選び、階高を打ち替えると、上の階がまとめて動く
    let third = ui.app().doc.data.levels.iter().find(|l| l.1.name == "3F").map(|l| *l.0).context("3F がない")?;
    ui.command(json!({ "do": "level", "id": third }))?;
    let app = ui.app();
    ensure!(app.doc.data.levels[&app.level].name == "3F", "階を選べない");
    let z = |ui: &mut Headless, name: &str| ui.app().doc.data.levels.values().find(|l| l.name == name).map_or(0.0, |l| l.z);
    let (z3, z4, z5) = (z(ui, "3F"), z(ui, "4F"), z(ui, "5F"));
    // 階ごとの項目には、階の番号が付いている
    let row = rows(ui, "levels")?.into_iter().find(|r| r["id"] == format!("{third}/number:階高")).context("3F の階高の欄がない")?;
    change(ui, "levels", &row, "4200".into())?;
    let d = 4200.0 - (z4 - z3);
    ensure!(d != 0.0 && z(ui, "4F") == z4 + d && z(ui, "5F") == z5 + d, "階高を変えられない: {} {}", z(ui, "4F"), z(ui, "5F"));
    ui.app().run(Action::Undo);
    // 「全体表示」の後は、タブや並べ方が変わって大きさが変わっても、全体が入り続ける
    ui.app().run(Action::Fit);
    for l in [Layout::Plan, Layout::Split, Layout::Plan] {
        ui.app().run(Action::Layout(l));
        ui.settle()?;
        let (a, b) = (plan(ui, 0.0, 0.0), plan(ui, 26_000.0, 13_500.0));
        let r = ui.app().screen(0).rect;
        ensure!(r.contains(a.into()) && r.contains(b.into()), "{l:?} で全体が入らない: {a:?} {b:?} {r:?}");
    }
    paper(ui, out)?;
    // レンダリングの画像の上をドラッグすると視点が回り、部材は選ばれない
    ui.app().run(Action::Render);
    ui.settle()?;
    let (eye, c) = (ui.app().panes[1].cam.eye, ui.app().screen(1).rect.center());
    ui.drag([c.x, c.y], [c.x + 90.0, c.y - 20.0], PointerButton::Primary)?;
    ensure!(ui.app().panes[1].cam.eye.distance(eye) > 1.0 && ui.app().selected.is_empty(), "画像の上で視点が回らない");
    // 建物を変えると、ほかのタブにいる間に古い画像を破棄する
    start_render(ui, 100_000)?;
    let t = std::time::Instant::now();
    while ui.app().render_done() == 0 {
        ensure!(t.elapsed().as_secs() < 20, "レンダリングが始まらない");
        ui.step(vec![])?;
    }
    ui.app().run(Action::Layout(Layout::Plan));
    ui.app().run(Action::GridSlabs);
    ui.settle()?;
    ensure!(ui.app().windows.studio.as_ref().is_some_and(|s| s.render.is_none()), "古くなった画像が残る");
    walk_in(ui, dir, out)?;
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

/// 3Dでの拡大と見回し。拡大を続けると窓を通り抜けて部屋に入れ、遠くからは速く、地面の近くではゆっくり進むこと。
fn walk_in(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    // 拡大を続けると、窓を通り抜けて部屋の中に入れる
    ui.app().open(&dir.join("tabs-home.lbim"), Some(Template::Home))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    // 南の掃き出し窓の正面、4m手前に立つ
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(1.9, -4.0, 1.6), yaw: 90f32.to_radians(), pitch: 0.0, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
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
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(1.9, -600.0, 60.0), yaw: 90f32.to_radians(), pitch: 0.3, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
    ui.settle()?;
    ui.pinch(1.25)?;
    let far = ui.app().panes[1].cam.eye.y;
    ensure!((-500.0..-460.0).contains(&far), "遠くから近づくのが遅い: y = {far}");
    // 地面の近くで地平線を指しても、1回の操作で遠くまで移動しない
    ui.app().panes[1].cam = crate::camera::Camera { eye: glam::Vec3::new(60.0, 60.0, 1.6), yaw: 45f32.to_radians(), pitch: -0.001, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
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
    Ok(())
}

/// 仕上げと納まり：両面の塗り分け、色、天窓、幅木、床の束、杭
pub(super) fn finishing(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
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
    // 仕上げの一覧で内側の仕上げを選ぶと、素材の表の内側が変わる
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
    let list = ui.command(json!({ "do": "finishes" }))?;
    let wood = list["finishes"].as_array().into_iter().flatten().find(|f| f["name"] == "木板").context("仕上げの一覧に木板がない")?["id"].clone();
    ensure!(list["rows"].as_array().is_some_and(|r| r.len() == 1 && r[0]["id"] == wall && r[0]["two"] == true), "選んだ壁の仕上げが並ばない: {}", list["rows"]);
    ui.command(json!({ "do": "finish", "id": wall, "n": wood, "inner": true }))?;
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

/// 欄を縮めても建物が動かないことと、画像の大きさを変えたときに、その縦横の比で視点を作ること
fn paper(ui: &mut Headless, out: &Path) -> Result<()> {
    // 作図面の上に重なる欄：左、右、上、下と、開いたときの左、右
    let cover = |ui: &mut Headless, l: f32, r: f32| ui.command(json!({"do": "cover", "by": [l, r, 40.0, 0.0, 136.0, 216.0]}));
    for (l, pane) in [(Layout::Space, 1), (Layout::Plan, 0), (Layout::Split, 1)] {
        cover(ui, 136.0, 216.0)?;
        ui.app().run(Action::Layout(l));
        ui.app().run(Action::Fit);
        ui.settle()?;
        let (cam, rect) = (ui.app().panes[pane].cam, ui.app().screen(pane).rect);
        cover(ui, 0.0, 0.0)?;
        ui.settle()?;
        ensure!(ui.app().panes[pane].cam == cam && ui.app().screen(pane).rect == rect, "{l:?} で欄を縮めると、建物の位置が変わる");
        ui.app().run(Action::Fit);
        ui.settle()?;
        ensure!(ui.app().panes[pane].cam != cam, "{l:?} で欄を縮めて全体を表示しても、空いた幅を使わない");
    }
    ui.command(json!({"do": "cover", "by": [0, 0, 0, 0, 0, 0]}))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.app().run(Action::Fit);
    ui.settle()?;
    ui.app().run(Action::Render);
    ui.settle()?;
    // 全体が入る視点のままなら、どの縦横の比でも、建物の全体が画像に入る
    for (n, name) in [(1, "1920 × 1080"), (8, "A4 横"), (9, "A4 縦")] {
        set(ui, "render", "大きさ", 0, json!(n))?;
        ui.settle()?;
        let (lo, hi) = (glam::Vec3::ZERO, glam::Vec3::new(26.0, 13.5, 10.0));
        let s = ui.app().windows.studio.as_ref().unwrap().settings.clone();
        let cam = crate::camera::Camera { open: s.open(), ..ui.app().panes[1].cam };
        let most = (0..8).filter_map(|i| cam.project(lo + (hi - lo) * glam::Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32), s.aspect())).map(|p| p.0.abs().max_element()).fold(0.0, f32::max);
        ensure!((0.5..1.0).contains(&most), "{name} の画像に、建物の全体が入らないか、小さすぎる: {most}");
        ensure!(!shows(ui, "render", "3Dの視点に合わせる")?, "{name} で、3Dと違う視点だと表示される");
    }
    // 計算した後に大きさを変えたら、前の画像を引き伸ばさない
    ui.app().panes[1].cam.yaw += 0.1;
    set(ui, "render", "大きさ", 0, json!(0))?;
    start_render(ui, 32)?;
    finish_render(ui)?;
    ui.settle()?;
    let cam = ui.app().panes[1].cam;
    let shown = |ui: &mut Headless| ui.app().windows.studio.as_ref().is_some_and(|s| s.shown);
    ensure!(shown(ui), "計算した画像が表示されない");
    ui.save(&out.join("23-wide.png"))?;
    set(ui, "render", "大きさ", 0, json!(9))?;
    ui.settle()?;
    ensure!(!shown(ui), "大きさを A4 縦に変えると、前の画像が引き伸ばされる");
    ensure!(ui.app().panes[1].cam == cam, "動かした視点が、大きさを変えると失われる");
    ui.save(&out.join("23-a4-before.png"))?;
    set(ui, "render", "大きさ", 0, json!(5))?;
    start_render(ui, 32)?;
    finish_render(ui)?;
    ui.settle()?;
    ui.save(&out.join("23-tall.png"))?;
    set(ui, "render", "大きさ", 0, json!(0))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()
}
