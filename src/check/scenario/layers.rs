//! レイヤーをまとめて切り替えるボタン

use super::*;

/// すべて表示しているときは「すべて非表示」、1つでも隠しているときは「すべて表示」のボタンになる
pub(super) fn layers(ui: &mut Headless, dir: &Path, out: &Path) -> Result<()> {
    ui.app().open(&dir.join("layers.lbim"), Some(Template::Home))?;
    ui.app().run(Action::Layout(Layout::Space));
    ui.app().run(Action::ShowAll);
    ui.settle()?;
    let hidden = |ui: &mut Headless| {
        let types: Vec<Id> = ui.app().doc.data.elements.values().map(|e| e.ty).collect();
        (types.iter().filter(|t| ui.app().hides(**t)).count(), types.len())
    };
    ensure!(hidden(ui).0 == 0, "初めから隠れている部材がある");
    let all: Vec<Id> = ui.app().doc.data.elements.keys().copied().collect();
    ui.app().selected.extend(all);
    ui.app().every_layer(false);
    ui.settle()?;
    ui.save(&out.join("43-layers-none.png"))?;
    let (n, of) = hidden(ui);
    ensure!(n == of && ui.app().selected.is_empty(), "すべて隠した後に、{of}個のうち{}個が残る", of - n);
    // 1つの分類だけ表示しても、残りは隠れたまま
    let bit = 1u32 << Role::Wall as u32;
    let rest = ui.app().hidden & !bit;
    ui.app().set_layers(rest, Default::default());
    let n = hidden(ui).0;
    ensure!(n > 0 && n < of, "壁だけの表示にならない: {n}/{of}");
    ui.app().every_layer(true);
    ui.settle()?;
    ensure!(hidden(ui).0 == 0, "すべて表示しても、隠れたままの部材がある");
    Ok(())
}
