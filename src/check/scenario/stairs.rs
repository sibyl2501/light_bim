//! 階段の段数を決める操作

use super::*;
use crate::build::StairShape;
use crate::doc::{Data, risers};

/// 階段の並びごとの段数（下から順）と、描かれた形の段の数
fn flights(ui: &mut Headless) -> Vec<(u32, u32)> {
    let d: &Data = &ui.app().doc.data;
    let mut list: Vec<(f64, u32, u32)> = d.elements.values().filter_map(|e| {
        let (a, b, steps) = match &e.body {
            Body::Stair { a, b, steps, .. } => (a, b, *steps),
            Body::Spiral { at, top, steps, .. } => (at, top, *steps),
            _ => return None,
        };
        Some((d.z(a), steps, risers(d.z(b) - d.z(a), steps)))
    }).collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    list.into_iter().map(|l| (l.1, l.2)).collect()
}

pub(super) fn stairs(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("stairs.lbim"), Some(Template::Empty))?;
    ui.app().run(Action::Layout(Layout::Split));
    ui.settle()?;
    ui.key(Key::T)?;
    // 1階の階高は3,500mmなので、自動なら直進は18段。折り返しは9段ずつになる。
    for (shape, steps, expect) in [
        (StairShape::Straight, 0, vec![(0, 18)]),
        (StairShape::Straight, 22, vec![(22, 22)]),
        (StairShape::Turn, 0, vec![(0, 9), (0, 9)]),
        (StairShape::Turn, 21, vec![(11, 11), (10, 10)]),
        (StairShape::Spiral, 16, vec![(16, 16)]),
    ] {
        (ui.app().opt.stair_shape, ui.app().opt.stair_steps) = (shape, steps);
        clicks(ui, &[(3000.0, 3000.0), (6000.0, 3000.0)])?;
        let now = flights(ui);
        ensure!(now == expect, "{shape:?} {steps}段の階段: {now:?}");
        ui.settle()?;
        ui.save(&out.join(format!("45-stairs-{shape:?}-{steps}.png")))?;
        ui.app().run(Action::Undo);
    }
    ui.app().opt.stair_steps = 0;

    // 描いた後に、右の欄で段数を決める。保存して開き直しても残る。
    ui.app().opt.stair_shape = StairShape::Straight;
    clicks(ui, &[(3000.0, 3000.0), (7500.0, 3000.0)])?;
    ui.key(Key::Escape)?;
    ui.key(Key::V)?;
    let id = ui.app().doc.data.elements.iter().find(|e| matches!(e.1.body, Body::Stair { .. })).map(|e| *e.0).context("階段がない")?;
    ui.app().selected = [id].into();
    let set = |ui: &mut Headless, item: &str, v: serde_json::Value| ui.app().page("tool", None, Some((item.into(), v)));
    set(ui, "部材/check:段数を自分で決める", true.into())?;
    ensure!(flights(ui) == [(18, 18)], "自動で決まっていた段数から始まらない: {:?}", flights(ui));
    set(ui, "部材/number:段数", 20.into())?;
    ensure!(flights(ui) == [(20, 20)], "段数を変えられない: {:?}", flights(ui));
    ui.settle()?;
    ui.save(&out.join("45b-stairs-edit.png"))?;
    ui.app().open(&dir.join("stairs-other.lbim"), Some(Template::Empty))?;
    ui.app().open(&dir.join("stairs.lbim"), None)?;
    ensure!(flights(ui) == [(20, 20)], "開き直すと段数が変わる: {:?}", flights(ui));
    Ok(())
}
