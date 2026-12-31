//! IFC の、形以外の情報を読む：材料と層、敷地の位置と真北、部材に付いた性能や寸法の情報。

use crate::asset::Fact;
use crate::doc::Site;
use crate::ifc_geom::{Reader, Skin};
use crate::paint::{self, Choice};
use crate::step::{File, Ref, Row, Val};
use rayon::prelude::*;
use std::collections::HashMap;

/// 部材の材料
#[derive(Clone, Debug, Default)]
pub struct Stuff {
    /// 層か、部分の材料
    pub parts: Vec<Part>,
    /// 厚さの方向に重なる層か
    pub layered: bool,
    /// 層を並べる向きが、部材の座標の軸と逆か
    pub reversed: bool,
}

/// 材料の層か、断面を作る材料の1つ
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub name: String,
    pub skin: Option<u32>,
    /// mm
    pub thick: f64,
}

/// 画面での見た目を決める値の組。同じ組は、1つのペイントにまとめる。
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub name: String,
    pub rgb: Option<[u8; 3]>,
    pub choice: Choice,
}

impl Stuff {
    /// すべての材料の名前。構造の材料（木か、コンクリートかなど）を判断するのに使う。
    pub fn name(&self) -> String {
        self.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// 形に付いた色 own と、この材料から決まる見た目：(外側か上の面, 内側か下の面)
    /// flip は、層の初めが外側にあるか。
    pub fn keys(&self, own: Option<u32>, skins: &[Skin], flip: bool) -> (Option<Key>, Option<Key>) {
        let skin = |k: Option<u32>| k.and_then(|k| skins.get(k as usize));
        let one = |p: Option<&Part>| key(skin(own.or(p.and_then(|p| p.skin))), p.map_or("", |p| &p.name));
        match &self.parts[..] {
            [p] => (one(Some(p)), None),
            [first, .., last] if self.layered => {
                let (out, inside) = if flip != self.reversed { (first, last) } else { (last, first) };
                let (a, b) = (one(Some(out)), one(Some(inside)));
                let same = matches!((&a, &b), (Some(a), Some(b)) if (a.rgb, a.choice) == (b.rgb, b.choice));
                (a, b.filter(|_| !same))
            }
            // どの部分がどの材料か分からないときは、形に付いた色だけを使う
            list => (key(skin(own.or_else(|| list.iter().find_map(|p| p.skin))), ""), None),
        }
    }
}

/// 色と材料の名前から、見た目を決める。手がかりがなければ None。
fn key(skin: Option<&Skin>, material: &str) -> Option<Key> {
    let style = skin.map_or("", |s| s.name.as_str());
    let choice = paint::guess(style).or_else(|| paint::guess(material));
    if skin.is_none() && choice.is_none() {
        return None;
    }
    let choice = match choice {
        Some(c) if paint::is_glass(c) => c,
        _ if skin.is_some_and(|s| s.clear > 0.3) => paint::GLASS,
        c => c.unwrap_or(paint::PLAIN),
    };
    let name = match (style, material) {
        ("", m) => m.to_owned(),
        (s, m) if s.contains(m) => s.to_owned(),
        (s, m) if m.contains(s) => m.to_owned(),
        (s, m) => format!("{m}／{s}"),
    };
    let rgb = skin.map(|s| s.rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    Some(Key { name: if name.is_empty() { "名前なし".into() } else { name }, rgb, choice })
}

/// 部材か型 → 材料
pub fn materials(file: &File, g: &Reader) -> HashMap<Ref, Stuff> {
    let skins = g.material_skins();
    let mut out = HashMap::new();
    for r in file.of("IFCRELASSOCIATESMATERIAL").iter().filter_map(|r| file.row(*r)) {
        if let Some(m) = r.link(5) {
            let mut s = Stuff::default();
            gather(file, g, &skins, m, 0.0, 0, &mut s);
            out.extend(r.at(4).links().into_iter().map(|e| (e, s.clone())));
        }
    }
    out
}

/// 材料の指定 id をたどり、材料の名前、見た目、層の厚さを out に集める。層や断面を通して間接に指定されることが多い。
fn gather(file: &File, g: &Reader, skins: &HashMap<Ref, u32>, id: Ref, thick: f64, depth: usize, out: &mut Stuff) {
    let Some(r) = file.row(id).filter(|_| depth < 6) else { return };
    let next = |id: Option<Ref>, thick: f64, out: &mut Stuff| {
        if let Some(id) = id {
            gather(file, g, skins, id, thick, depth + 1, out);
        }
    };
    match r.name.as_str() {
        "IFCMATERIAL" => out.parts.push(Part { name: r.text(0).unwrap_or("").to_owned(), skin: skins.get(&id).copied(), thick }),
        "IFCMATERIALLAYERSETUSAGE" => {
            out.reversed = r.text(2) == Some("NEGATIVE");
            next(r.link(0), 0.0, out);
        }
        "IFCMATERIALLAYERSET" => {
            out.layered = true;
            r.at(0).links().into_iter().for_each(|l| next(Some(l), 0.0, out));
        }
        "IFCMATERIALLAYER" | "IFCMATERIALLAYERWITHOFFSETS" => next(r.link(0), r.num(1).unwrap_or(0.0) * g.unit, out),
        "IFCMATERIALPROFILESETUSAGE" | "IFCMATERIALPROFILESETUSAGETAPERING" => next(r.link(0), 0.0, out),
        "IFCMATERIALPROFILE" | "IFCMATERIALCONSTITUENT" => next(r.link(2), 0.0, out),
        // 集まり。IFCMATERIALLIST は初め、ほかは3番目に並びがある
        _ => (0..3).flat_map(|k| r.at(k).links()).for_each(|l| next(Some(l), 0.0, out)),
    }
}

/// 度、分、秒、100万分の1秒の並びを、度に直す
fn degrees(v: &Val) -> Option<f64> {
    let v = v.nums();
    let d = v.iter().zip([1.0, 60.0, 3600.0, 3.6e9]).map(|(v, k)| v / k).sum::<f64>();
    (!v.is_empty() && d.is_finite()).then_some((d * 1e6).round() / 1e6)
}

/// 出典を入れる属性の組と、属性の名前。敷地の説明だけでは、出典かどうかを見分けられないため、別に書く。
pub const SOURCE: (&str, &str) = ("LightBIM_DataSource", "出典");

/// この組で書かれた出典
fn source(file: &File) -> Option<String> {
    let set = file.of("IFCPROPERTYSET").iter().filter_map(|i| file.row(*i)).find(|r| r.text(2) == Some(SOURCE.0))?;
    let v = set.at(4).links().into_iter().filter_map(|i| file.row(i)).find(|r| r.text(0) == Some(SOURCE.1))?;
    v.text(2).map(str::to_owned)
}

/// 敷地の位置と真北、説明、出典
pub fn site(file: &File) -> Site {
    let s = file.of("IFCSITE").first().and_then(|i| file.row(*i));
    let at = |k: usize, limit: f64| s.as_ref().and_then(|s| degrees(s.at(k))).filter(|d| d.abs() <= limit);
    let (latitude, longitude) = (at(9, 90.0), at(10, 180.0));
    // 緯度と経度がどちらも 0 なのは、設定していないファイルとみなす
    let known = !matches!((latitude, longitude), (Some(a), Some(b)) if a == 0.0 && b == 0.0);
    let north = file.of("IFCGEOMETRICREPRESENTATIONCONTEXT").iter().filter_map(|i| file.row(*i)).find_map(|c| {
        let v = file.row(c.link(5)?)?.at(0).nums();
        let (x, y) = (*v.first()?, *v.get(1)?);
        (x != 0.0 || y != 0.0).then(|| -x.atan2(y).to_degrees())
    });
    let north = north.map_or(0.0, |n| (n * 1e3).round() / 1e3 + 0.0);
    let source = source(file).unwrap_or_default();
    // 出典と同じ説明は、書き出したときに写したもの
    let note = s.as_ref().and_then(|s| s.text(3)).filter(|n| *n != source).unwrap_or("").to_owned();
    let project = file.of("IFCPROJECT").first().and_then(|i| file.row(*i)).and_then(|r| r.text(0).map(str::to_owned)).unwrap_or_default();
    Site { latitude: latitude.filter(|_| known), longitude: longitude.filter(|_| known), north, source, note, file: String::new(), project }
}

/// 値を、単位を付けた文字にする
fn show(v: &Val, unit: f64) -> String {
    let round = |v: f64| {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    match v {
        Val::Num(v) => round(*v),
        Val::Text(s) => s.clone(),
        Val::Enum(s) => match s.as_str() {
            "T" => "はい".into(),
            "F" => "いいえ".into(),
            "U" => "不明".into(),
            s => s.into(),
        },
        Val::Typed(k, a) => {
            let Some(a) = a.first() else { return String::new() };
            let (scale, mark) = match k.as_str() {
                "IFCLENGTHMEASURE" | "IFCPOSITIVELENGTHMEASURE" | "IFCNONNEGATIVELENGTHMEASURE" => (unit, " mm"),
                "IFCAREAMEASURE" => (1.0, " m²"),
                "IFCVOLUMEMEASURE" => (1.0, " m³"),
                "IFCTHERMALTRANSMITTANCEMEASURE" => (1.0, " W/(m²·K)"),
                "IFCMASSMEASURE" => (1.0, " kg"),
                _ => (1.0, ""),
            };
            a.num().map_or_else(|| show(a, unit), |v| round(v * scale) + mark)
        }
        Val::List(l) => l.iter().map(|v| show(v, unit)).collect::<Vec<_>>().join("、"),
        Val::Ref(_) | Val::Null => String::new(),
    }
}

/// 性能や寸法の組（IFCPROPERTYSET と IFCELEMENTQUANTITY）を読む
fn set(file: &File, unit: f64, r: &Row) -> Option<Fact> {
    let list = match r.name.as_str() {
        "IFCPROPERTYSET" => r.at(4).links(),
        "IFCELEMENTQUANTITY" => r.at(5).links(),
        _ => return None,
    };
    let rows = list.into_iter().filter_map(|i| file.row(i)).filter_map(|p| {
        let name = p.text(0)?.to_owned();
        let value = match p.name.as_str() {
            "IFCPROPERTYSINGLEVALUE" | "IFCPROPERTYENUMERATEDVALUE" | "IFCPROPERTYLISTVALUE" => show(p.at(2), unit),
            "IFCQUANTITYLENGTH" => show(&Val::Num(p.num(3)? * unit), unit) + " mm",
            "IFCQUANTITYAREA" => show(p.at(3), unit) + " m²",
            "IFCQUANTITYVOLUME" => show(p.at(3), unit) + " m³",
            "IFCQUANTITYWEIGHT" => show(p.at(3), unit) + " kg",
            "IFCQUANTITYCOUNT" => show(p.at(3), unit),
            _ => return None,
        };
        (!value.is_empty()).then_some((name, value))
    });
    let rows: Vec<_> = rows.collect();
    (!rows.is_empty()).then(|| (r.text(2).unwrap_or("情報").to_owned(), rows))
}

/// 部材に付いた情報
pub struct Told {
    pub facts: Vec<Fact>,
    /// 部材か型 → facts の番号
    of: HashMap<Ref, Vec<u32>>,
}

impl Told {
    /// 性能や寸法の組をすべて読み、部材と型のどれに付いているかを調べる
    pub fn new(file: &File, unit: f64) -> Told {
        let ids: Vec<Ref> = ["IFCPROPERTYSET", "IFCELEMENTQUANTITY"].iter().flat_map(|k| file.of(k)).copied().collect();
        let read: Vec<(Ref, Fact)> = ids.par_iter().filter_map(|i| Some((*i, set(file, unit, &file.row(*i)?)?))).collect();
        let place: HashMap<Ref, u32> = read.iter().enumerate().map(|(k, r)| (r.0, k as u32)).collect();
        let mut of: HashMap<Ref, Vec<u32>> = HashMap::new();
        for r in file.of("IFCRELDEFINESBYPROPERTIES").iter().filter_map(|r| file.row(*r)) {
            if let Some(k) = r.link(5).and_then(|s| place.get(&s)) {
                r.at(4).links().into_iter().for_each(|e| of.entry(e).or_default().push(*k));
            }
        }
        // 型に付いた情報は、型の行が直接持つ
        for t in file.of("IFCRELDEFINESBYTYPE").iter().filter_map(|r| file.row(*r)?.link(5)) {
            if of.contains_key(&t) {
                continue;
            }
            let list: Vec<u32> = file.row(t).map_or(vec![], |r| r.at(5).links()).iter().filter_map(|s| place.get(s).copied()).collect();
            of.insert(t, list);
        }
        Told { facts: read.into_iter().map(|r| r.1).collect(), of }
    }

    fn put(&mut self, f: Fact) -> u32 {
        self.facts.push(f);
        self.facts.len() as u32 - 1
    }

    /// 部材1つの情報の番号。名前と材料を先に置く。
    pub fn gather(&mut self, id: Ref, row: &Row, label: &str, kind: Option<(Ref, &Row)>, stuff: Option<&Stuff>) -> Vec<u32> {
        let mut head = vec![("種類".to_owned(), format!("{label}（{}）", row.name))];
        for (n, v) in [("名前", row.text(2)), ("型", kind.and_then(|k| k.1.text(2)).or(row.text(4))), ("説明", row.text(3)), ("番号", row.text(7)), ("GlobalId", row.text(0))] {
            head.extend(v.map(|v| (n.to_owned(), v.to_owned())));
        }
        let mut out = vec![self.put(("IFCの部材".into(), head))];
        if let Some(s) = stuff.filter(|s| !s.parts.is_empty()) {
            let list = s.parts.iter().map(|p| (p.name.clone(), if p.thick > 0.0 { show(&Val::Num(p.thick), 1.0) + " mm" } else { String::new() })).collect();
            out.push(self.put(("材料".into(), list)));
        }
        out.extend(self.of.get(&id).into_iter().flatten());
        out.extend(kind.and_then(|k| self.of.get(&k.0)).into_iter().flatten());
        out
    }
}
