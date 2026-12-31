//! 3D都市モデル（CityGML 2.0、PLATEAU の仕様）から、建物と道路の面を読む。
//! 1つのファイルが100MBを超えるので、全体をメモリに置かず、先頭から順に読みながら必要な面だけを残す。

use crate::city::Frame;
use anyhow::{Result, bail};
use flate2::read::GzDecoder;
use glam::{DVec2, DVec3};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

/// 外周と穴。長さは m。
pub type Rings = Vec<Vec<DVec3>>;

/// 建物の面の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Wall,
    Roof,
    Ground,
    /// 種類の書かれていない面（箱の形だけの建物、庇など）
    Other,
}

/// 建物の面1枚
#[derive(Clone, Debug)]
pub struct Face {
    pub side: Side,
    pub rings: Rings,
}

/// 3D都市モデルの建物1棟
#[derive(Clone, Debug, Default)]
pub struct Building {
    pub name: String,
    /// 地上の階数。分からなければ 0。
    pub storeys: u32,
    /// 用途の番号（codelists/Building_usage）。分からなければ 0。
    pub usage: u16,
    /// いちばん詳しい面（詳細度1〜3のどれか）
    pub faces: Vec<Face>,
    /// 真上から見た輪郭
    pub outline: Vec<DVec3>,
}

impl Building {
    /// 真上から見た輪郭。輪郭のないデータでは、最初の面で代える。
    pub fn footprint(&self) -> Vec<DVec2> {
        let r = if self.outline.len() >= 3 { &self.outline } else { &self.faces[0].rings[0] };
        r.iter().map(|p| p.truncate()).collect()
    }
}

/// 道路の面の使い方：車道、交差点、歩道など
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Use {
    Carriage,
    Crossing,
    Walk,
    /// 分離帯と交通島
    Island,
}

/// 道路の面1枚
#[derive(Clone, Debug)]
pub struct Paved {
    pub of: Use,
    /// 詳細度。3 なら高さが入っている。2 では高さが 0 なので、地面に沿わせる。
    pub lod: u8,
    pub rings: Rings,
}

/// タグの始まりか終わり。名前は、接頭辞（gml: など）を除いたもの。
enum Tag<'a> {
    Open(&'a str),
    /// 名前と、直前の文字
    Close(&'a str, &'a str),
}

/// XML を先頭から読み、タグごとに f を呼ぶ
fn scan(mut r: impl BufRead, mut f: impl FnMut(Tag)) -> Result<()> {
    let (mut text, mut tag) = (vec![], vec![]);
    loop {
        text.clear();
        tag.clear();
        if r.read_until(b'<', &mut text)? == 0 || text.pop() != Some(b'<') {
            return Ok(());
        }
        loop {
            if r.read_until(b'>', &mut tag)? == 0 || tag.last() != Some(&b'>') {
                bail!("XML が途中で終わっている");
            }
            // 注釈の中と、引用符の中の > では終わらない
            let done = if tag.starts_with(b"!--") { tag.len() >= 6 && tag.ends_with(b"-->") } else { tag.iter().filter(|c| **c == b'"').count() % 2 == 0 };
            if done {
                break;
            }
        }
        tag.pop();
        if matches!(tag.first(), Some(b'!' | b'?')) {
            continue;
        }
        let whole = std::str::from_utf8(&tag)?;
        let empty = whole.ends_with('/');
        let (close, body) = whole.strip_prefix('/').map_or((false, whole), |b| (true, b));
        let name = body.split([' ', '\t', '\r', '\n', '/']).next().unwrap_or("");
        let name = name.rsplit(':').next().unwrap_or(name);
        if !close {
            f(Tag::Open(name));
        }
        if close || empty {
            f(Tag::Close(name, if close { std::str::from_utf8(&text)?.trim() } else { "" }));
        }
    }
}

/// 読んでいる途中の状態。タグの深さを記録しておき、同じ深さで閉じたら元に戻す。
#[derive(Default)]
struct State {
    depth: usize,
    /// 面を集めている詳細度と、そのタグの深さ
    lod: Option<(u8, usize)>,
    side: Option<(Side, usize)>,
    /// 建物の本体のタグの深さ
    body: Option<usize>,
    area: Option<usize>,
    of: Option<Use>,
    name: String,
    storeys: u32,
    usage: u16,
    rings: Option<Rings>,
    faces: Vec<(u8, Face)>,
    paved: Vec<Paved>,
    road: bool,
}

impl State {
    /// 始まりのタグを読んだときの処理
    fn open(&mut self, name: &str) {
        self.depth += 1;
        match name {
            "Building" if self.body.is_none() => self.body = Some(self.depth),
            "Road" => self.road = true,
            "TrafficArea" | "AuxiliaryTrafficArea" => (self.area, self.of) = (Some(self.depth), None),
            "WallSurface" => self.side = Some((Side::Wall, self.depth)),
            "RoofSurface" => self.side = Some((Side::Roof, self.depth)),
            "GroundSurface" => self.side = Some((Side::Ground, self.depth)),
            "Polygon" => self.rings = Some(vec![]),
            _ => {
                // lod2MultiSurface のように、名前の4文字目が詳細度を表す
                let n = name.strip_prefix("lod").and_then(|n| n.bytes().next()).filter(u8::is_ascii_digit);
                if let (Some(n), None) = (n, self.lod) {
                    self.lod = Some((n - b'0', self.depth));
                }
            }
        }
    }

    /// 終わりのタグを読んだときの処理。集めた座標や属性を、面や建物に加える。
    fn close(&mut self, name: &str, text: &str, frame: &Frame) {
        let d = self.depth;
        match name {
            "posList" => {
                if let Some(rings) = &mut self.rings {
                    let v: Vec<f64> = text.split_ascii_whitespace().filter_map(|n| n.parse().ok()).collect();
                    let mut ring: Vec<DVec3> = v.chunks_exact(3).map(|p| frame.plane(p[0], p[1]).extend(p[2])).collect();
                    // 終わりの点は、始まりの点の繰り返し
                    if ring.len() > 1 && ring.first() == ring.last() {
                        ring.pop();
                    }
                    rings.push(ring);
                }
            }
            "Polygon" => {
                let rings: Rings = self.rings.take().unwrap_or_default().into_iter().filter(|r| r.len() >= 3).collect();
                let Some((lod, _)) = self.lod.filter(|_| !rings.is_empty()) else { return self.leave() };
                match (self.area, self.of) {
                    (Some(_), Some(of)) => self.paved.push(Paved { of, lod, rings }),
                    (Some(_), None) => {}
                    _ => self.faces.push((lod, Face { side: self.side.map_or(Side::Other, |s| s.0), rings })),
                }
            }
            "name" if self.body == Some(d - 1) => self.name = text.into(),
            "storeysAboveGround" => self.storeys = text.parse().ok().filter(|n| *n < 200).unwrap_or(0),
            // 用途が2つ以上あれば、最初のものを使う
            "usage" if self.body == Some(d - 1) && self.usage == 0 => self.usage = text.parse().unwrap_or(0),
            "function" if self.area == Some(d - 1) => {
                self.of = match text {
                    "1000" => Some(Use::Carriage),
                    "1020" => Some(Use::Crossing),
                    "2000" => Some(Use::Walk),
                    "3000" => Some(Use::Island),
                    _ => None,
                }
            }
            _ => {}
        }
        self.leave();
    }

    fn leave(&mut self) {
        let d = self.depth;
        self.lod = self.lod.filter(|l| l.1 != d);
        self.side = self.side.filter(|s| s.1 != d);
        self.area = self.area.filter(|a| *a != d);
        self.depth = d.saturating_sub(1);
    }

    /// 1つの建物を読み終えた。いちばん詳しい面だけを残す。
    fn building(&mut self) -> Option<Building> {
        self.body.take()?;
        let faces = std::mem::take(&mut self.faces);
        let lod = faces.iter().map(|f| f.0).max().filter(|l| *l > 0)?;
        let outline = faces.iter().find(|f| f.0 == 0).map(|f| f.1.rings[0].clone()).unwrap_or_default();
        let faces = faces.into_iter().filter(|f| f.0 == lod).map(|f| f.1).collect();
        Some(Building { name: std::mem::take(&mut self.name), storeys: std::mem::take(&mut self.storeys), usage: std::mem::take(&mut self.usage), faces, outline })
    }

    /// 1つの道路を読み終えた。段差まで入った面があれば、それだけを使う。
    fn road(&mut self) -> Vec<Paved> {
        let list = std::mem::take(&mut self.paved);
        let lod = list.iter().map(|p| p.lod).max().unwrap_or(0);
        list.into_iter().filter(|p| p.lod == lod).collect()
    }
}

#[derive(Default)]
pub struct Model {
    pub buildings: Vec<Building>,
    pub roads: Vec<Paved>,
    /// 車道と歩道を分けていない、道路全体の輪郭（詳細度1）
    pub lots: Vec<Rings>,
}

/// 緯度と経度は frame で平面の位置に直す
pub fn parse(r: impl BufRead, frame: &Frame) -> Result<Model> {
    let (mut out, mut s) = (Model::default(), State::default());
    scan(r, |t| match t {
        Tag::Open(name) => s.open(name),
        Tag::Close(name, text) => {
            s.close(name, text, frame);
            if name == "cityObjectMember" {
                out.buildings.extend(s.building());
                out.roads.append(&mut s.road());
                if s.road {
                    out.lots.extend(s.faces.drain(..).filter(|f| f.0 == 1).map(|f| f.1.rings));
                }
                s = State { depth: s.depth, ..State::default() };
            }
        }
    })?;
    Ok(out)
}

/// gzip で圧縮したファイルも、そのまま読める
pub fn load(path: &Path, frame: &Frame) -> Result<Model> {
    let mut f = File::open(path)?;
    let mut head = [0; 2];
    let n = f.read(&mut head)?;
    f.rewind()?;
    if n == 2 && head == [0x1f, 0x8b] { parse(BufReader::with_capacity(1 << 16, GzDecoder::new(BufReader::new(f))), frame) } else { parse(BufReader::with_capacity(1 << 16, f), frame) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 中心から北へ約111m、東へ約91mの範囲の四角形
    fn square(z: f64) -> String {
        let p = [(35.0, 139.0), (35.0, 139.001), (35.001, 139.001), (35.001, 139.0), (35.0, 139.0)];
        let list: Vec<String> = p.iter().map(|(a, b)| format!("{a} {b} {z}")).collect();
        format!("<gml:Polygon gml:id=\"a>b\"><gml:exterior><gml:LinearRing><gml:posList>{}</gml:posList></gml:LinearRing></gml:exterior></gml:Polygon>", list.join(" "))
    }

    fn read(body: &str) -> Model {
        let text = format!("<?xml version=\"1.0\"?><!-- a > b --><core:CityModel><core:cityObjectMember>{body}</core:cityObjectMember></core:CityModel>");
        parse(text.as_bytes(), &Frame { lat: 35.0, lon: 139.0 }).unwrap()
    }

    #[test]
    fn the_most_detailed_faces_are_kept() {
        let m = read(&format!(
            "<bldg:Building><gml:name>庁舎</gml:name><bldg:storeysAboveGround>18</bldg:storeysAboveGround>\
             <bldg:lod0RoofEdge>{}</bldg:lod0RoofEdge><bldg:lod1Solid>{}{}</bldg:lod1Solid><bldg:lod2Solid><gml:surfaceMember xlink:href=\"#a\"/></bldg:lod2Solid>\
             <bldg:boundedBy><bldg:RoofSurface><bldg:lod2MultiSurface>{}</bldg:lod2MultiSurface></bldg:RoofSurface></bldg:boundedBy>\
             <uro:address><gml:name>別の名前</gml:name></uro:address></bldg:Building>",
            square(0.0), square(3.0), square(9.0), square(12.0)
        ));
        let b = &m.buildings[0];
        assert_eq!((m.buildings.len(), b.name.as_str(), b.storeys, b.faces.len(), b.outline.len()), (1, "庁舎", 18, 1, 4));
        assert_eq!((b.faces[0].side, b.faces[0].rings[0][0].z), (Side::Roof, 12.0));
        let far = b.faces[0].rings[0][2];
        assert!((far.x - 91.29).abs() < 0.05 && (far.y - 110.95).abs() < 0.05, "{far}");
    }

    #[test]
    fn road_areas_are_sorted_by_use() {
        let area = |tag: &str, code: &str, lod: u8| format!("<tran:{tag}><tran:function>{code}</tran:function><tran:lod{lod}MultiSurface>{}</tran:lod{lod}MultiSurface></tran:{tag}>", square(5.0));
        let m = read(&format!("<tran:Road><tran:function>9020</tran:function>{}{}{}</tran:Road>", area("TrafficArea", "1000", 2), area("TrafficArea", "2000", 3), area("AuxiliaryTrafficArea", "3000", 3)));
        assert_eq!(m.roads.iter().map(|r| (r.of, r.lod)).collect::<Vec<_>>(), [(Use::Walk, 3), (Use::Island, 3)]);
        assert!(m.buildings.is_empty() && m.lots.is_empty());
        let m = read(&format!("<tran:Road><tran:lod1MultiSurface>{}</tran:lod1MultiSurface></tran:Road>", square(0.0)));
        assert_eq!((m.roads.len(), m.lots.len(), m.lots[0][0].len()), (0, 1, 4));
    }

    #[test]
    fn broken_files_are_reported() {
        let f = Frame { lat: 35.0, lon: 139.0 };
        assert!(parse("<a><b".as_bytes(), &f).is_err());
        assert!(parse("".as_bytes(), &f).unwrap().buildings.is_empty());
        // 数の足りない座標や、閉じる順番の違うタグでも止まらない
        assert!(read("<bldg:Building><bldg:lod1Solid><gml:Polygon><gml:posList>1 2</gml:posList></gml:Polygon></bldg:Building></x>").buildings.is_empty());
    }
}
