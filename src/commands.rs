//! 画面を開かずに行うコマンド：読み込み、見本や一覧の作成、画像の作成

use crate::app::{Action, Headless, Layout};
use crate::build::Template;
use crate::doc::{Id, Role};
use crate::ifc_read::How;
use anyhow::{Context, Result, ensure};
use glam::DVec3;
use std::path::Path;

/// glTF のモデルを1つ置いた建物を作る。into があれば、その建物にいる人をすべてモデルに置き換える。
pub fn model(file: &Path, out: &Path, height: Option<f64>, motion: Option<(usize, f32)>, into: Option<&Path>) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let t = std::time::Instant::now();
    let m = crate::gltf::open(file)?;
    let p = m.pose(motion)?;
    println!("三角形 {}  大きさ {:.2} m  動き {:?}", p.triangles(), p.size(), m.moves);
    let r = m.make(&p, Some(height.unwrap_or_else(|| crate::app::guess(p.size().as_dvec3() * 1000.0))))?;
    println!("材料 {}  画像 {}  画面用の三角形 {}  {:.2}秒", r.paints.len(), r.images.len(), r.shape.coarse.as_ref().map_or(r.shape.idx.len(), |c| c.idx.len()) / 3, t.elapsed().as_secs_f32());
    let mut ui = Headless::new(out, 1320.0, 820.0, 1.0)?;
    if let Some(b) = into {
        ui.app().open(b, None)?;
        let n = ui.app().doc.data.elements.len();
        let ty = ui.app().add_model(&m.name, r, true)?;
        let count = ui.app().doc.data.elements.values().filter(|e| e.ty == ty).count();
        println!("{n} 部材のうち、{count}人を置き換え");
        return Ok(());
    }
    ui.app().open(&out.with_extension("model.lbim"), Some(Template::Empty))?;
    let h = r.size[2];
    let ty = ui.app().add_model(&m.name, r, false)?;
    let app = ui.app();
    let model = app.doc.data.types[&ty].model.context("モデルがない")?;
    let id = app.doc.new_id();
    let at = app.doc.data.point_at(DVec3::ZERO);
    let gone: Vec<_> = app.doc.data.grids.keys().map(|g| (*g, None)).collect();
    app.commit("置く", gone);
    app.commit("置く", vec![(id, Some(crate::doc::Item::Element(crate::doc::Element { ty, body: crate::app::standing(&at, 0.0, false, model, h) })))]);
    println!("{}", out.with_extension("model.lbim").display());
    Ok(())
}

/// IFC を読み込んで、新しい建物のファイルにする
pub fn import(file: &Path, out: &Path, how: How) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let t = std::time::Instant::now();
    let i = crate::ifc_read::load(file, how, &Default::default())?;
    let read = t.elapsed().as_secs_f32();
    i.report.iter().for_each(|l| println!("{l}"));
    let mut doc = crate::doc::Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    let items = i.items(&mut doc);
    doc.commit("IFCを読み込み", items);
    println!("{} 部材  読み込み {read:.2}秒  最大メモリ {:.0}MB", doc.data.elements.len(), crate::bench::mb(crate::bench::footprint().1));
    Ok(())
}

/// 見本の建物をファイルに作る。name は一覧の名前の一部。
pub fn sample(name: &str, path: &Path) -> Result<()> {
    let list = Template::ALL.iter().map(|t| t.0).chain(Template::FRAMES.iter().map(|t| t.0));
    let t = list.into_iter().find(|t| t.title().contains(name)).ok_or_else(|| anyhow::anyhow!("「{name}」という見本はない"))?;
    let time = std::time::Instant::now();
    let mut doc = crate::doc::Doc::open(path)?;
    crate::build::create(&mut doc, t);
    let mut model = crate::derive::Model::default();
    model.rebuild(&doc.data, &mut Default::default());
    let w = model.check(&doc.data);
    println!("{}: {} 部材  形状 {}  点検 {}件  {:.2}秒", t.title(), doc.data.elements.len(), model.shape_count(), w.len(), time.elapsed().as_secs_f32());
    for (_, text) in w.iter().take(12) {
        println!("  {text}");
    }
    Ok(())
}

/// すべての仕上げの壁を並べ、後ろに屋根の仕上げを並べた見本を作る
pub fn finishes(path: &Path) -> Result<()> {
    use crate::doc::{Doc, FINISHES, Item, Material, Section, Type};
    use glam::DVec2;
    let mut doc = Doc::open(path)?;
    crate::build::create(&mut doc, Template::Empty);
    let grids: Vec<_> = doc.data.grids.keys().map(|i| (*i, None)).collect();
    doc.commit("通り芯を消す", grids);
    let types: Vec<Id> = FINISHES.iter().enumerate().map(|(i, n)| {
        let id = doc.new_id();
        let roof = matches!(i + 1, 23..=28);
        let t = Type { name: (*n).into(), role: if roof { Role::Roof } else { Role::Wall }, material: Material::Panel, section: Section::Plate { t: 100.0 }, finish: i as u8 + 1, ..Default::default() };
        doc.commit("符号", vec![(id, Some(Item::Type(t)))]);
        id
    }).collect();
    let mut b = crate::build::Builder::new(&mut doc);
    for (i, ty) in types.iter().enumerate() {
        let (x, y) = ((i % 10) as f64 * 1700.0, (i / 10) as f64 * 3200.0);
        if matches!(i + 1, 23..=28) {
            b.slab(*ty, DVec3::new(x, y, 300.0), crate::build::corners(DVec2::new(x, y), DVec2::new(x + 1500.0, y + 1700.0)), DVec2::new(0.0, 0.7));
        } else {
            b.wall(*ty, DVec3::new(x, y, i as f64 / 10.0 % 1.0), DVec2::new(x + 1500.0, y), 1700.0, vec![]);
        }
    }
    let items = b.items;
    doc.commit("仕上げの見本", items);
    Ok(())
}

/// 部品、建具、断面を並べた見本を作る（見た目の確認用）。only があれば、名前にその言葉を含む部品だけを並べる。
pub fn catalog(path: &Path, only: Option<&str>) -> Result<()> {
    use crate::doc::{Doc, Section};
    let mut doc = Doc::open(path)?;
    crate::build::create(&mut doc, Template::Empty);
    let grids: Vec<_> = doc.data.grids.keys().map(|i| (*i, None)).collect();
    doc.commit("通り芯を消す", grids);
    let ty = crate::build::type_ids(&doc.data);
    let types = doc.data.types.clone();
    let mut b = crate::build::Builder::new(&mut doc);
    let (mut x, mut y, mut deep) = (0.0, 0.0, 0.0f64);
    for p in crate::parts::PARTS.iter().filter(|p| only.is_none_or(|o| o.split(',').any(|w| p.name.contains(w)))) {
        let (w, d) = (p.size[0], p.size[1]);
        if x + w > 26_000.0 {
            (x, y, deep) = (0.0, y + deep + 1200.0, 0.0);
        }
        b.object(ty[p.name], DVec3::new(x + w / 2.0, y + d / 2.0, if p.lift > 0.0 { 300.0 } else { 0.0 }), 0.0);
        x += w + 500.0;
        deep = deep.max(d);
    }
    if only.is_some() {
        let items = b.items;
        doc.commit("部品の見本", items);
        return Ok(());
    }
    // 建具：種類ごとに1つ。枠の色とガラスを順に変える
    let holes = crate::doc::Fill::ALL.iter().skip(1).enumerate().map(|(n, (fill, _))| {
        let tall = !fill.is_window();
        crate::doc::Opening { at: 400.0 + n as f64 * 2100.0, sill: if tall { 0.0 } else { 700.0 }, w: 1700.0, h: if tall { 2100.0 } else { 1300.0 }, fill: *fill, flip: crate::doc::set_fitting_look(0, n % 5, n % 3) }
    }).collect();
    b.wall(ty["外壁 サイディング"], DVec3::new(0.0, -9000.0, 0.0), glam::DVec2::new(25_800.0, -9000.0), 2700.0, holes);
    // 線材の断面
    (x, y) = (0.0, y + deep + 1500.0);
    for t in types.values().filter(|t| !matches!(t.section, Section::Plate { .. } | Section::Block { .. })) {
        b.member(ty[&t.name], DVec3::new(x, y, 900.0), DVec3::new(x, y + 1500.0, 900.0));
        x += t.section.size().0 + 250.0;
        if x > 26_000.0 {
            (x, y) = (0.0, y + 2500.0);
        }
    }
    let items = b.items;
    doc.commit("部品の見本", items);
    Ok(())
}

/// 建物を開いた作図面を画像にする。press に / で区切って書いた操作を、順に行ってから撮る。
/// 操作は「3D」「平面」や「全体表示」のような機能の名前か、「@0.5,0.5」のような、クリックする場所の画面の割合で書く。
pub fn shot(file: &Path, out: &Path, press: &str) -> Result<()> {
    let mut ui = Headless::new(file, 1320.0, 820.0, 2.0)?;
    ui.settle()?;
    let tabs = [("平面", Layout::Plan), ("3D", Layout::Space), ("並べる", Layout::Split)].map(|(n, l)| (n, Action::Layout(l)));
    for s in press.split('/').filter(|s| !s.is_empty()) {
        if let Some((x, y)) = s.strip_prefix('@').and_then(|p| p.split_once(',')) {
            ui.click(x.parse::<f32>()? * 1320.0, y.parse::<f32>()? * 820.0)?;
        } else {
            let all = tabs.into_iter().chain(Action::ALL.iter().map(|a| (a.1, a.0)));
            let action = all.into_iter().find(|a| a.0 == s).with_context(|| format!("「{s}」という操作はない"))?.1;
            ui.app().run(action);
        }
        ui.settle()?;
    }
    ui.save(out)?;
    for p in &ui.app().panes {
        println!("{:?}", p.stats);
    }
    Ok(())
}

/// 3Dと同じ描き方で、画像を1枚作る。形状と影がそろうまで描いてから、1コマの時間を測る。
/// shadow なら影を付け、real ならリアルな表示にする。
#[allow(clippy::too_many_arguments)]
fn space(gpu: crate::engine::Gpu, (scene, mut model, data): (crate::scene::Scene, crate::derive::Model, &crate::doc::Data), cam: crate::camera::Camera, set: &crate::render::Settings, (ground, hidden): (f32, u32), (shadow, real): (bool, bool), out: &Path) -> Result<()> {
    use crate::daylight::Daylight;
    // シェーダーは表示する色をそのまま書くので、変換を挟まない形式にする
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let sources = (0..2).map(|_| model.source()).collect();
    // 置き場の大きさは、アプリと同じにする
    let cfg = crate::engine::Config { geometry_mb: 64, geometry_most: 192, ..Default::default() };
    let mut e = crate::engine::Engine::new(gpu, format, scene, model.shape_count() as u32, sources, cfg);
    let mut v = e.view();
    let target = e.gpu.target(set.width, set.height, format);
    let to = target.create_view(&Default::default());
    let (high, side) = set.sun();
    let look = crate::engine::Look { shadow: shadow.then(|| crate::render::sun::direction(high, side, set.north)), light: real.then(|| Daylight::new(set, ground)), hidden, ..crate::engine::Look::new(cam) };
    let start = std::time::Instant::now();
    loop {
        e.surround(&look, &model);
        if !e.dawning() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    println!("地面と街並みの用意 {:.0}ms", start.elapsed().as_secs_f32() * 1e3);
    let mut calm = 0;
    while calm < 3 && start.elapsed().as_secs() < 50 {
        let s = e.render(&mut v, &look, &to, set.width, set.height);
        e.gpu.wait()?;
        calm = if s.missing == 0 && !s.stale { calm + 1 } else { 0 };
    }
    println!("そろうまで {:.2}秒", start.elapsed().as_secs_f32());
    let mut times = vec![];
    let mut last = Default::default();
    for _ in 0..40 {
        let t = std::time::Instant::now();
        last = e.render(&mut v, &look, &to, set.width, set.height);
        e.gpu.wait()?;
        times.push(t.elapsed().as_secs_f32() * 1e3);
    }
    times.sort_by(f32::total_cmp);
    println!("{}×{}  1コマ {:.1}ms（最大 {:.1}ms）  {last:?}", set.width, set.height, times[20], times[39]);
    // 止まっている間に、画面の外の形状を用意する
    let (from, first) = (std::time::Instant::now(), last.ahead);
    while last.ahead > 0 && from.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        last.ahead = e.fetch(&mut v);
    }
    println!("画面の外の形状 {first}個を先に用意 {:.1}秒（残り {}）", from.elapsed().as_secs_f32(), last.ahead);
    // 部材を動かしながら描いたときの時間
    if let Some(end) = data.motions.values().map(crate::doc::Motion::end).reduce(f64::max) {
        let now = f32::from_bits(e.scene.moment) as f64;
        v.set_moving(true);
        let (mut times, mut before) = (vec![], None);
        for k in 0..240 {
            let t = std::time::Instant::now();
            model.advance(data, &mut e.scene, end * k as f64 / 240.0);
            last = e.render(&mut v, &look, &to, set.width, set.height);
            let sent = e.gpu.send([]);
            if let Some(index) = before.replace(sent) {
                e.gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: None })?;
            }
            times.push(t.elapsed().as_secs_f32() * 1e3);
        }
        times.sort_by(f32::total_cmp);
        println!("部材を動かしている間 1コマ {:.1}ms（遅い方の5% {:.1}ms）  箱の代用 {}", times[120], times[228], last.boxed);
        // 指定した時刻の位置に戻し、画像がそろうまで描く
        model.advance(data, &mut e.scene, now);
        v.set_moving(false);
        for _ in 0..60 {
            last = e.render(&mut v, &look, &to, set.width, set.height);
            e.gpu.wait()?;
        }
    }
    // 見回しながら描いたときの時間。解像度は、1コマの時間に合わせて変わる。
    v.set_moving(true);
    let mut before = None;
    let (mut times, mut gpu, mut boxed) = (vec![], vec![], vec![]);
    for k in 0..90 {
        let t = std::time::Instant::now();
        let turn = ((k as f32 * 0.07).sin() * 0.35, (k as f32 * 0.05).sin() * 0.5);
        let cam = crate::camera::Camera { yaw: cam.yaw + turn.0, eye: cam.eye + cam.axes().1 * turn.1, ..cam };
        last = e.render(&mut v, &crate::engine::Look { cam, ..look }, &to, set.width, set.height);
        // アプリと同じように、GPU が前のコマを描いている間に次のコマを用意する
        let sent = e.gpu.send([]);
        if let Some(index) = before.replace(sent) {
            e.gpu.device.poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: None })?;
        }
        times.push(t.elapsed().as_secs_f32() * 1e3);
        gpu.push(last.gpu_ms);
        boxed.push(last.boxed);
    }
    let (first, rest) = (times[..10].iter().copied().fold(0.0, f32::max), &mut times[30..]);
    let n = rest.len();
    rest.sort_by(f32::total_cmp);
    gpu[30..].sort_by(f32::total_cmp);
    println!("解像度 {:.0}%  形状がなく直方体で代用した部材 平均 {:.1}（最大 {}）  置き場 {}/{}（破棄 {}）", last.scale * 100.0, boxed.iter().sum::<usize>() as f32 / boxed.len() as f32, boxed.iter().max().unwrap_or(&0), e.pool.used(), e.pool.capacity(), e.pool.evicted);
    println!("動かしている間  1コマ {:.1}ms（95% {:.1}ms、最大 {:.1}ms、動かし始め {first:.1}ms）  GPU {:.1}ms  {last:?}", rest[n / 2], rest[n * 19 / 20], rest[n - 1], gpu[30..][n / 2]);
    dash(&mut e, &mut v, &look, &to, (set.width, set.height))?;
    crate::bench::save(&e.gpu, &target, out)
}

/// 約2.6km先から素早く近づく動きを3回くり返して描き、形の用意が間に合わない部材の数を測る。最後のコマは、元の視点になる。
fn dash(e: &mut crate::engine::Engine, v: &mut crate::engine::View, look: &crate::engine::Look, to: &wgpu::TextureView, (w, h): (u32, u32)) -> Result<()> {
    const FRAMES: usize = 20;
    let back = look.cam.axes().0;
    let (mut boxed, mut absent, mut most) = (vec![], vec![], (0.0f32, 0.0f32));
    for k in (0..3).flat_map(|_| 0..FRAMES) {
        let from = std::time::Instant::now();
        let away = 2600.0 * 0.86f32.powi(k as i32) * (1.0 - k as f32 / (FRAMES - 1) as f32);
        let cam = crate::camera::Camera { eye: look.cam.eye - back * away + glam::Vec3::Z * away * 0.4, ..look.cam };
        let s = e.render(v, &crate::engine::Look { cam, ..*look }, to, w, h);
        e.gpu.wait()?;
        boxed.push(s.boxed);
        absent.push(s.absent);
        most = (most.0.max(s.boxed_px), most.1.max(s.absent_px));
        // 60Hz の画面と同じ間隔にする
        std::thread::sleep(std::time::Duration::from_micros(16_667).saturating_sub(from.elapsed()));
    }
    let of = |l: &[usize]| (l.iter().sum::<usize>() / l.len(), l.iter().copied().max().unwrap_or(0), l.iter().filter(|n| **n > 100).count());
    let (a, b) = (of(&boxed), of(&absent));
    println!("遠くから近づく間  直方体で代用 平均 {}（最大 {}、100個を超えたコマ {}、いちばん大きいもの 半径 {:.0} 画素）  描かなかった部材 平均 {}（最大 {}、いちばん大きいもの 半径 {:.0} 画素）", a.0, a.1, a.2, most.0, b.0, b.1, most.1);
    Ok(())
}

/// 画面を開かずにレンダリングする。--space を付けると、3Dのタブと同じ描き方にする（--shadow で影を付け、--real でリアルな表示にする）。--view は視点の位置（m）と、向き（+x を0とする反時計回りの度、仰角の度）。--time は、部材の動きの時刻（秒）。
pub fn render(file: &Path, out: &Path, args: &[String]) -> Result<()> {
    use crate::render::{Render, Settings, Stock};
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).map(String::as_str);
    let num = |k: &str, d: f64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let doc = crate::doc::Doc::view(file)?;
    let (mut model, mut scene) = (crate::derive::Model::default(), crate::scene::Scene::default());
    model.rebuild(&doc.data, &mut scene);
    model.advance(&doc.data, &mut scene, num("--time", 0.0));
    let saved = get("--scene").map(|n| doc.data.scenes.values().find(|s| s.name == n).ok_or_else(|| anyhow::anyhow!("「{n}」という視点はない"))).transpose()?;
    let v: Vec<f32> = get("--view").unwrap_or("-9,-13,2,55,2").split(',').filter_map(|v| v.parse().ok()).collect();
    ensure!(v.len() == 5, "--view は5つの数で指定する");
    let cam = crate::camera::Camera { eye: glam::Vec3::new(v[0], v[1], v[2]), yaw: v[3].to_radians(), pitch: v[4].to_radians(), ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
    let cam = saved.map_or(cam, |s| crate::camera::Camera { eye: s.eye.into(), yaw: s.yaw, pitch: s.pitch, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN });
    let base = saved.and_then(|s| s.shot.clone());
    let set = Settings {
        width: num("--width", 1280.0) as u32, height: num("--height", 720.0) as u32, samples: num("--samples", 128.0) as u32,
        month: num("--month", 4.0) as u32, day: num("--day", 20.0) as u32, hour: num("--hour", 10.0), lens: num("--lens", 22.0) as f32, town: num("--town", 0.0) as u32,
        exposure: num("--exposure", 0.0) as f32, blur: num("--blur", 0.0) as f32, focus: num("--focus", 0.0) as f32, glow: num("--glow", 0.3) as f32, dusk: Some(get("--dusk") == Some("1")), haze: num("--haze", 1.0), vivid: num("--vivid", 1.0) as f32, white: get("--white") == Some("1"), clouds: num("--clouds", 0.45) as f32, denoise: get("--denoise") != Some("0"), ..Default::default()
    };
    let mut set = base.map_or(set.clone(), |b| Settings { samples: set.samples, width: num("--width", b.width as f64) as u32, height: num("--height", b.height as f64) as u32, hour: num("--hour", b.hour), town: num("--town", b.town as f64) as u32, ..b });
    if set.focus <= 0.0 && set.blur > 0.0 {
        set.focus = crate::render::center_distance(&scene, &model, &crate::engine::Look::new(cam));
    }
    let ground = doc.data.sorted_levels().first().map_or(0.0, |l| l.1.z / 1000.0) as f32 - 0.02;
    let hidden = num("--hidden", saved.map_or(0, |s| s.hidden) as f64) as u32;
    let mut gpu = crate::engine::Gpu::headless()?;
    // 今の方式と比べるときは、--rays soft で、自前の階層による当たり判定に替える
    gpu.rays &= get("--rays") != Some("soft");
    let on = |k: &str| args.iter().any(|a| a == k);
    if on("--space") {
        return space(gpu, (scene, model, &doc.data), cam, &set, (ground, hidden), (on("--shadow"), on("--real")), out);
    }
    let t = std::time::Instant::now();
    let world = Stock::new(&scene, &model, hidden, crate::engine::NO_CLIP, ground, set.town).send(&gpu, None)?;
    println!("当たり判定 {}", if gpu.rays { "専用の回路" } else { "自前の階層" });
    println!("形状の準備 {:.2}秒  三角形 {}  {:.1}MB", t.elapsed().as_secs_f32(), world.triangles(), world.bytes() as f64 / 1e6);
    let mut r = Render::new(&gpu, &world, &cam, &set);
    r.run(&gpu)?;
    let rays = set.width as f64 * set.height as f64 * r.done as f64 / 1e6;
    println!("{}×{}  標本 {}  {:.2}秒  {:.1}百万経路/秒  最大メモリ {:.0}MB", set.width, set.height, r.done, r.seconds, rays / r.seconds as f64, crate::bench::mb(crate::bench::footprint().1));
    crate::bench::save(&gpu, &r.texture, out)
}
