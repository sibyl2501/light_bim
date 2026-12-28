//! 部材の動きの再生

use super::*;
use crate::doc::{Item, Motion, Pose};

/// 部材に動きを付けて再生する。動いた位置は3Dとレンダリングに反映し、平面では元の位置に戻る。
pub(super) fn motion(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("motion.lbim"), Some(Template::Home))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ui.app().run(Action::Play);
    ensure!(!ui.app().play.running, "動く部材がないのに再生が始まる");
    // 屋根を、4秒で3m持ち上げる
    let d = &ui.app().doc.data;
    let members: Vec<Id> = d.elements.iter().filter(|(_, e)| matches!(d.types[&e.ty].role, Role::Roof | Role::Rafter)).map(|e| *e.0).collect();
    ensure!(!members.is_empty(), "見本に屋根がない");
    let roof = members[0];
    let id = ui.app().doc.new_id();
    let poses = vec![Pose::default(), Pose { at: 4.0, shift: [0.0, 0.0, 3000.0] }];
    ui.app().commit("動きを付ける", vec![(id, Some(Item::Motion(Motion { name: "屋根".into(), members, poses })))]);
    ui.settle()?;
    ui.save(&out.join("40-motion-start.png"))?;
    let z = |ui: &mut Headless| {
        let s = &ui.app().engine.scene;
        (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).find(|k| s.ids[*k] == roof).map_or(f32::NAN, |k| s.instances[k].center[2])
    };
    let base = z(ui);
    ui.app().run(Action::Play);
    for _ in 0..120 {
        ui.step(vec![])?;
    }
    ensure!(ui.app().play.running && (z(ui) - base - 1.5).abs() < 0.1, "2秒後に半分の高さにならない: {}", z(ui) - base);
    for _ in 0..150 {
        ui.step(vec![])?;
    }
    let (time, up) = (ui.app().play.time, z(ui) - base);
    ensure!(!ui.app().play.running && time == 4.0 && (up - 3.0).abs() < 1e-3, "終わりで止まらない: {time} {up}");
    ui.settle()?;
    ui.save(&out.join("41-motion-end.png"))?;
    // 平面と作図では元の位置に戻し、3Dに戻ると、見ていた時刻の位置になる
    ui.app().run(Action::Layout(Layout::Plan));
    ui.settle()?;
    ensure!(z(ui) == base, "平面で元の位置に戻らない");
    ui.app().run(Action::Layout(Layout::Space));
    ui.settle()?;
    ensure!((z(ui) - base - 3.0).abs() < 1e-3, "3Dに戻っても、見ていた時刻の位置にならない");
    ui.app().run(Action::Undo);
    ui.settle()?;
    ensure!(z(ui) == base && ui.app().span().is_none(), "動きを元に戻せない");
    ui.app().run(Action::Redo);
    ui.app().seek(1.0);
    ui.settle()?;
    ensure!((z(ui) - base - 3.0 * 0.15625).abs() < 1e-3, "つまみの時刻の位置にならない: {}", z(ui) - base);
    // レンダリングも、見ている時刻の位置で計算する
    ui.app().seek(4.0);
    ui.app().run(Action::Render);
    if let Some(s) = &mut ui.app().windows.studio {
        s.settings.samples = 16;
    }
    finish_render(ui)?;
    ui.save(&out.join("42-motion-render.png"))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.app().play();
    for _ in 0..30 {
        ui.step(vec![])?;
    }
    ensure!(ui.app().render_done() == 16, "再生すると、できたレンダリングの画像が消える");
    ui.app().seek(0.0);
    Ok(())
}
