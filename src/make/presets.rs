//! 新しい建物に入れておく符号（部材の種類ごとの、材料、断面、仕上げ）の初期値と、古い建物に足りない符号の補い。

use crate::doc::*;

const RC: Material = Material::Concrete;
const WOOD: Material = Material::Timber;
const STEEL: Material = Material::Steel;
const PANEL: Material = Material::Panel;
const GLASS: Material = Material::Glass;

fn rect(b: f64, h: f64) -> Section {
    Section::Rect { b, h }
}
fn plate(t: f64) -> Section {
    Section::Plate { t }
}

/// 曲線や仕上げに使う符号
fn design_presets() -> Vec<Type> {
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    use Role::*;
    vec![
        t("CW1 アルミ", Curtain, GLASS, rect(50.0, 150.0), 0),
        t("CW2 太枠", Curtain, GLASS, rect(100.0, 250.0), 0),
        t("隅木・谷木", Rafter, WOOD, rect(105.0, 150.0), 0),
        t("アーチ梁", Girder, WOOD, rect(150.0, 360.0), 0),
        t("屋根シェル", Roof, RC, plate(120.0), 6),
        t("白い外壁", Wall, RC, plate(150.0), 1),
        t("れんが壁", Wall, RC, plate(210.0), 3),
        t("間仕切り", Wall, PANEL, plate(100.0), 1),
    ]
}

/// 内装、外構、家具や設備の符号
pub fn part_presets() -> Vec<Type> {
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    use Role::*;
    let mut v = vec![
        t("手すり", Railing, STEEL, rect(50.0, 1100.0), 0),
        t("天井", Ceiling, PANEL, plate(12.5), 1),
        t("フローリング", Floor, PANEL, plate(15.0), 4),
        t("タイル床", Floor, PANEL, plate(15.0), 7),
        t("板張りの外壁", Wall, WOOD, plate(160.0), 4),
        t("黒い屋根", Roof, STEEL, plate(60.0), 5),
        t("地盤 芝生", Site, PANEL, plate(150.0), 11),
        t("舗装", Site, RC, plate(120.0), 8),
        t("ウッドデッキ", Floor, WOOD, plate(40.0), 4),
    ];
    v.extend(crate::parts::PARTS.iter().filter(|p| !p.part.later()).map(part_type));
    v
}

/// 部品1種類の、初めの符号（標準の寸法と色）
pub(crate) fn part_type(p: &crate::parts::Info) -> Type {
    use crate::parts::Part;
    Type {
        name: p.name.into(),
        role: if p.part.urban() || matches!(p.group, 3 | 4) { Role::Site } else { Role::Object },
        material: PANEL,
        section: Section::Block { w: p.size[0], d: p.size[1], h: p.size[2] },
        part: Some(p.part),
        tint: match p.part {
            Part::GuidanceTile | Part::WarningTile => Some([242, 187, 28]),
            Part::Footbridge => Some([63, 99, 108]),
            Part::BridgePier | Part::QuayWall => Some([162, 160, 153]),
            Part::Carriageway => Some([74, 75, 78]),
            Part::Sidewalk => Some([168, 164, 156]),
            Part::GirderBridge | Part::ArchBridge => Some([104, 134, 146]),
            _ => None,
        },
        ..Default::default()
    }
}

/// あとから加えた部品：道路、橋、水辺、店舗、施設など。加えると前のバージョンで開けなくなるので、前からある建物には自動で加えない（save.rs の `version`）。
pub fn later_parts() -> impl Iterator<Item = &'static crate::parts::Info> {
    crate::parts::PARTS.iter().filter(|p| p.part.later())
}

pub fn missing_parts(data: &Data) -> Vec<Type> {
    later_parts().filter(|p| data.types.values().all(|t| t.part != Some(p.part))).map(part_type).collect()
}

/// 以前のバージョンで作った建物に足りない符号
pub fn missing_presets(data: &Data) -> Vec<Type> {
    let has = |r| data.types.values().any(|t| t.role == r);
    let mut v = if has(Role::Curtain) { vec![] } else { design_presets() };
    if !has(Role::Object) {
        v.extend(part_presets());
    } else {
        // 部品は後から増えたので、ないものだけを加える
        v.extend(part_presets().into_iter().filter(|t| t.part.is_some_and(|p| data.types.values().all(|o| o.part != Some(p)))));
    }
    if !has(Role::Trim) {
        v.extend(more_presets());
    }
    v
}

/// 最初から用意しておく符号
pub fn presets() -> Vec<Type> {
    let t = |name: &str, role, material, section| Type { name: name.into(), role, material, section, ..Default::default() };
    use Role::*;
    vec![
        t("通し柱", Column, WOOD, rect(120.0, 120.0)),
        t("管柱", Column, WOOD, rect(105.0, 105.0)),
        t("小屋束", Column, WOOD, rect(90.0, 90.0)),
        t("間柱", Stud, WOOD, rect(30.0, 105.0)),
        t("土台", Sill, WOOD, rect(120.0, 120.0)),
        t("胴差・桁", Girder, WOOD, rect(120.0, 240.0)),
        t("床梁", Beam, WOOD, rect(120.0, 210.0)),
        t("根太", Beam, WOOD, rect(45.0, 105.0)),
        t("筋かい", Brace, WOOD, rect(45.0, 90.0)),
        t("母屋", Purlin, WOOD, rect(90.0, 90.0)),
        t("棟木", Purlin, WOOD, rect(105.0, 105.0)),
        t("垂木", Rafter, WOOD, rect(45.0, 60.0)),
        t("丸太柱", Column, WOOD, Section::Round { d: 240.0, t: 0.0 }),
        t("構造用合板 床", Floor, PANEL, plate(24.0)),
        t("野地板", Roof, PANEL, plate(12.0)),
        t("耐力面材", Wall, PANEL, plate(9.0)),
        t("基礎立上り", Footing, RC, plate(150.0)),
        t("C1", Column, RC, rect(800.0, 800.0)),
        t("C2", Column, RC, rect(600.0, 600.0)),
        t("C3 円柱", Column, RC, Section::Round { d: 700.0, t: 0.0 }),
        t("G1", Girder, RC, rect(450.0, 800.0)),
        t("G2", Girder, RC, rect(350.0, 700.0)),
        t("B1", Beam, RC, rect(300.0, 600.0)),
        t("W18", Wall, RC, plate(180.0)),
        t("EW25", Wall, RC, plate(250.0)),
        t("S18", Floor, RC, plate(180.0)),
        t("ST15", Stair, RC, plate(150.0)),
        t("F1 独立基礎", Footing, RC, rect(2500.0, 2500.0)),
        t("FG1 基礎梁", Footing, RC, rect(400.0, 1200.0)),
        t("FS べた基礎", Footing, RC, plate(200.0)),
        t("SC1", Column, STEEL, Section::Tube { b: 500.0, h: 500.0, t: 22.0 }),
        t("SC2", Column, STEEL, Section::Tube { b: 350.0, h: 350.0, t: 16.0 }),
        t("SG1", Girder, STEEL, Section::H { h: 700.0, b: 300.0, tw: 13.0, tf: 24.0 }),
        t("SG2", Girder, STEEL, Section::H { h: 588.0, b: 300.0, tw: 12.0, tf: 20.0 }),
        t("SB1", Beam, STEEL, Section::H { h: 400.0, b: 200.0, tw: 8.0, tf: 13.0 }),
        t("SV1", Brace, STEEL, Section::H { h: 250.0, b: 250.0, tw: 9.0, tf: 14.0 }),
        t("SV2 鋼管", Brace, STEEL, Section::Round { d: 216.3, t: 8.2 }),
        t("DS 合成スラブ", Floor, RC, plate(150.0)),
    ]
    .into_iter()
    .chain(design_presets())
    .chain(part_presets())
    .chain(more_presets())
    .collect()
}

/// 納まり、鋼材と木材の断面、杭、配管、仕上げの付いた床・壁・屋根の符号
fn more_presets() -> Vec<Type> {
    use Role::*;
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    let grade = |t: Type, g: &str| Type { grade: g.into(), ..t };
    // 例の層構成を持つ面材
    let layered = |name: &str, role, set: &str| {
        let n = crate::layers::SETS.iter().position(|s| s.0 == set).unwrap_or(0);
        let layers = crate::layers::set(n);
        let thick = (crate::layers::thickness(&layers) * 1000.0).round() / 1000.0;
        Type { layers, ..t(name, role, PANEL, plate(thick), 0) }
    };
    let h = |h: f64, b: f64, tw: f64, tf: f64| Section::H { h, b, tw, tf };
    vec![
        t("破風板", Trim, WOOD, rect(30.0, 180.0), 5),
        t("雨樋", Trim, STEEL, Section::Gutter { d: 105.0, t: 2.0 }, 5),
        t("縦樋", Trim, STEEL, Section::Round { d: 60.0, t: 2.0 }, 5),
        t("軒天", Trim, PANEL, plate(9.0), 1),
        t("幅木", Trim, WOOD, rect(9.0, 60.0), 1),
        t("廻り縁", Trim, WOOD, rect(20.0, 25.0), 1),
        t("天窓枠", Trim, STEEL, rect(45.0, 130.0), 5),
        t("床束", Trim, WOOD, rect(90.0, 90.0), 0),
        t("大引", Trim, WOOD, rect(90.0, 90.0), 0),
        t("天窓", Roof, GLASS, plate(24.0), 0),
        // 鉄骨、SRC、CFT
        grade(t("SB2", Beam, STEEL, h(300.0, 150.0, 6.5, 9.0), 0), "SS400"),
        grade(t("溝形鋼 梁", Beam, STEEL, Section::Channel { h: 200.0, b: 80.0, tw: 7.5, tf: 11.0 }, 0), "SS400"),
        grade(t("C形鋼 母屋", Purlin, STEEL, Section::Lip { h: 100.0, b: 50.0, c: 20.0, t: 2.3 }, 40), "SSC400"),
        grade(t("C形鋼 胴縁", Stud, STEEL, Section::Lip { h: 100.0, b: 50.0, c: 20.0, t: 1.6 }, 40), "SSC400"),
        grade(t("山形鋼 ブレース", Brace, STEEL, Section::Angle { h: 75.0, b: 75.0, t: 6.0 }, 0), "SS400"),
        grade(t("T形鋼", Brace, STEEL, Section::Tee { h: 100.0, b: 200.0, tw: 8.0, tf: 12.0 }, 0), "SS400"),
        Type { filled: true, ..grade(t("SC3 CFT", Column, STEEL, Section::Tube { b: 600.0, h: 600.0, t: 25.0 }, 0), "BCP325") },
        Type { core: Some(h(500.0, 300.0, 16.0, 25.0)), ..grade(t("C4 SRC", Column, RC, rect(900.0, 900.0), 0), "Fc36") },
        Type { core: Some(h(600.0, 250.0, 12.0, 25.0)), ..grade(t("G3 SRC", Girder, RC, rect(500.0, 900.0), 0), "Fc36") },
        // 杭
        grade(t("杭 場所打ち φ1200", Footing, RC, Section::Round { d: 1200.0, t: 0.0 }, 0), "Fc27"),
        t("杭 既製 φ600", Footing, RC, Section::Round { d: 600.0, t: 90.0 }, 0),
        t("杭 鋼管 φ318", Footing, STEEL, Section::Round { d: 318.5, t: 10.3 }, 0),
        // 大きな木造
        grade(t("集成材 柱", Column, WOOD, rect(240.0, 240.0), 0), "集成材 E95-F270"),
        grade(t("集成材 梁", Girder, WOOD, rect(180.0, 600.0), 0), "集成材 E105-F300"),
        grade(t("CLT 床", Floor, WOOD, plate(150.0), 0), "CLT Mx60-5-5"),
        grade(t("CLT 壁", Wall, WOOD, plate(120.0), 0), "CLT Mx60-3-3"),
        // 配管とダクト
        t("角ダクト", Pipe, STEEL, Section::Tube { b: 500.0, h: 300.0, t: 1.0 }, 40),
        t("丸ダクト", Pipe, STEEL, Section::Round { d: 250.0, t: 1.0 }, 40),
        t("排水管", Pipe, PANEL, Section::Round { d: 114.0, t: 6.0 }, 1),
        t("給水管", Pipe, STEEL, Section::Round { d: 34.0, t: 3.2 }, 39),
        t("ケーブルラック", Pipe, STEEL, Section::Channel { h: 400.0, b: 70.0, tw: 2.0, tf: 2.0 }, 40),
        // 仕上げの付いた面材
        layered("外壁 サイディング", Wall, "木造の外壁"),
        layered("外壁 塗り壁", Wall, "木造の外壁（塗り壁）"),
        layered("間仕切り 壁紙", Wall, "壁紙の間仕切り"),
        t("石積みの塀", Wall, RC, plate(200.0), 29),
        t("ブロック塀", Wall, RC, plate(120.0), 34),
        layered("畳の床", Floor, "畳の床"),
        layered("カーペットの床", Floor, "カーペットの床"),
        layered("石張りの床", Floor, "石張りの床"),
        layered("瓦屋根", Roof, "瓦屋根"),
        t("金属屋根", Roof, STEEL, plate(30.0), 23),
        t("スレート屋根", Roof, PANEL, plate(18.0), 28),
        t("折板屋根", Roof, STEEL, plate(90.0), 25),
        t("アスファルト舗装", Site, RC, plate(100.0), 33),
        t("ブロック舗装", Site, RC, plate(80.0), 34),
        t("砂利敷き", Site, RC, plate(60.0), 32),
        t("水盤", Site, PANEL, plate(100.0), 35),
    ]
}
