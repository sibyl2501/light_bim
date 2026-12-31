//! OpenStreetMap から、建物の輪郭と階数、樹木の位置を読む。Overpass API の「out body geom」で得た JSON を使う。

use crate::Frame;
use anyhow::{Context, Result};
use glam::DVec2;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// 地図の建物1棟
#[derive(Clone, Debug, Default)]
pub struct Building {
    pub name: String,
    /// 分からなければ 0
    pub storeys: u32,
    /// 測った高さ（m）。分からなければ None。
    pub height: Option<f64>,
    /// 外周は反時計回り、穴は時計回り。長さは m。
    pub outline: Vec<DVec2>,
    pub holes: Vec<Vec<DVec2>>,
}

impl Building {
    /// 高さ（m）。測っていなければ、階数から見積もる。
    pub fn tall(&self) -> f64 {
        self.height.unwrap_or(match self.storeys {
            0 => 7.0,
            n => 1.5 + n as f64 * 3.7,
        })
    }
}

/// 道路、線路、緑地、屋根などの線や輪郭。点なら、line は1点だけになる。
#[derive(Clone, Debug, Default)]
pub struct Way {
    pub tags: HashMap<String, String>,
    pub line: Vec<DVec2>,
}

impl Way {
    /// 値がなければ空の文字列
    pub fn tag(&self, k: &str) -> &str {
        self.tags.get(k).map_or("", |v| v)
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        self.tag(k).trim_end_matches('m').trim().parse().ok()
    }
    /// 重なりの順。地上は 0、デッキや高架は 1 以上、地下は負。
    pub fn layer(&self) -> f64 {
        self.num("layer").unwrap_or(0.0)
    }
    /// 閉じた線の輪郭（反時計回り）
    pub fn ring(&self) -> Option<Vec<DVec2>> {
        let (first, rest) = self.line.split_first()?;
        (rest.len() >= 3 && rest.last() == Some(first)).then(|| turned(rest.to_vec(), true))
    }
}

/// 地図から読み取ったもの
#[derive(Clone, Default)]
pub struct Map {
    pub buildings: Vec<Building>,
    pub trees: Vec<DVec2>,
    pub ways: Vec<Way>,
}

fn area(r: &[DVec2]) -> f64 {
    light_bim::roof::area(r)
}

fn turned(mut r: Vec<DVec2>, ccw: bool) -> Vec<DVec2> {
    if (area(&r) > 0.0) != ccw {
        r.reverse();
    }
    r
}

/// 端のつながる線をつなぎ、閉じた輪にする
fn chain(mut lines: Vec<Vec<DVec2>>) -> Vec<Vec<DVec2>> {
    let mut out = vec![];
    while let Some(mut r) = lines.pop() {
        while r.first() != r.last() {
            let end = r[r.len() - 1];
            let Some(i) = lines.iter().position(|l| l.first() == Some(&end) || l.last() == Some(&end)) else { break };
            let mut next = lines.swap_remove(i);
            if next.first() != Some(&end) {
                next.reverse();
            }
            r.extend(&next[1..]);
        }
        if r.len() > 3 && r.first() == r.last() {
            r.pop();
            out.push(r);
        }
    }
    out
}

/// 地図のデータを、樹木、線（道路など）、建物の輪郭に分けて読む
pub fn parse(text: &str, frame: &Frame) -> Result<Map> {
    parse_new(text, frame, &mut HashSet::new())
}

/// parse と同じ。範囲の重なるデータを続けて読むときに、seen にある（読み終えた）要素を除く。
pub fn parse_new(text: &str, frame: &Frame, seen: &mut HashSet<(String, u64)>) -> Result<Map> {
    let v: Value = serde_json::from_str(text)?;
    let point = |p: &Value| Some(frame.plane(p["lat"].as_f64()?, p["lon"].as_f64()?));
    let line = |v: &Value| -> Vec<DVec2> { v["geometry"].as_array().into_iter().flatten().filter_map(point).collect() };
    let mut out = Map::default();
    for e in v["elements"].as_array().context("OpenStreetMap のデータではない")? {
        if let (Some(kind), Some(id)) = (e["type"].as_str(), e["id"].as_u64())
            && !seen.insert((kind.into(), id))
        {
            continue;
        }
        let tag = |k: &str| e["tags"][k].as_str();
        let tags: HashMap<String, String> = e["tags"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect();
        if e["type"] == "node" {
            match tag("natural") {
                Some("tree") => out.trees.extend(point(e)),
                _ => out.ways.extend(point(e).map(|p| Way { tags, line: vec![p] })),
            }
            continue;
        }
        if e["type"] == "way" {
            out.ways.push(Way { tags, line: line(e) });
        } else {
            let outer = e["members"].as_array().into_iter().flatten().filter(|m| m["role"] == "outer").map(line).collect();
            out.ways.extend(chain(outer).into_iter().map(|mut r| {
                r.push(r[0]);
                Way { tags: tags.clone(), line: r }
            }));
        }
        // 柱だけの屋根は、箱にすると実際と違って見えるので使わない
        if tag("building").is_none_or(|b| b == "roof") {
            continue;
        }
        let (mut outer, mut inner) = (vec![], vec![]);
        if e["type"] == "way" {
            outer.push(line(e));
        }
        for m in e["members"].as_array().into_iter().flatten() {
            if m["role"] == "inner" { inner.push(line(m)) } else if m["role"] == "outer" { outer.push(line(m)) }
        }
        let holes = chain(inner);
        let height = tag("height").and_then(|h| h.trim_end_matches('m').trim().parse().ok());
        let storeys = tag("building:levels").and_then(|n| n.parse::<f64>().ok()).map_or(0, |n| n as u32);
        for ring in chain(outer) {
            let ring = turned(ring, true);
            let shape: Vec<[f64; 2]> = ring.iter().map(|p| (*p * 1000.0).into()).collect();
            let holes = holes.iter().filter(|h| light_bim::region::inside(h[0] * 1000.0, &shape)).map(|h| turned(h.clone(), false)).collect();
            out.buildings.push(Building { name: tag("name").unwrap_or("").into(), storeys, height, outline: ring, holes });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn courtyards_and_heights_are_read() {
        let p = |a: f64, b: f64| format!(r#"{{"lat":{},"lon":{}}}"#, 35.0 + a / 1e4, 139.0 + b / 1e4);
        let line = |v: &[(f64, f64)]| v.iter().map(|q| p(q.0, q.1)).collect::<Vec<_>>().join(",");
        // 外周は2本の線に分かれ、片方は逆向き
        let text = format!(
            r#"{{"elements":[{{"type":"node","lat":35.0,"lon":139.0,"tags":{{"natural":"tree"}}}},
            {{"type":"way","geometry":[{}],"tags":{{"building":"roof"}}}},
            {{"type":"relation","tags":{{"building":"public","building:levels":"5","height":"23.5 m","name":"本庁舎"}},"members":[
              {{"role":"outer","geometry":[{}]}},{{"role":"outer","geometry":[{}]}},{{"role":"inner","geometry":[{}]}}]}}]}}"#,
            line(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.0)]),
            line(&[(0.0, 0.0), (0.0, 9.0), (9.0, 9.0)]),
            line(&[(0.0, 0.0), (9.0, 0.0), (9.0, 9.0)]),
            line(&[(3.0, 3.0), (3.0, 6.0), (6.0, 6.0), (6.0, 3.0), (3.0, 3.0)]),
        );
        let m = parse(&text, &Frame { lat: 35.0, lon: 139.0 }).unwrap();
        assert_eq!((m.trees.len(), m.buildings.len()), (1, 1));
        // 屋根だけの建物も、輪郭は使える
        assert_eq!(m.ways.iter().map(|w| (w.tag("building"), w.ring().map(|r| r.len()))).collect::<Vec<_>>(), [("roof", Some(3)), ("public", Some(4))]);
        let b = &m.buildings[0];
        assert_eq!((b.name.as_str(), b.storeys, b.height, b.outline.len(), b.holes.len()), ("本庁舎", 5, Some(23.5), 4, 1));
        assert!(area(&b.outline) > 0.0 && area(&b.holes[0]) < 0.0);
        assert!(parse("[]", &Frame { lat: 0.0, lon: 0.0 }).is_err());
    }

    #[test]
    fn shared_elements_are_read_only_once() {
        let f = Frame { lat: 35.0, lon: 139.0 };
        let one = r#"{"elements":[{"type":"node","id":1,"lat":35.0,"lon":139.0,"tags":{"natural":"tree"}},{"type":"way","id":1,"tags":{"highway":"service"},"geometry":[{"lat":35.0,"lon":139.0},{"lat":35.001,"lon":139.0}]}]}"#;
        let mut seen = HashSet::new();
        let a = parse_new(one, &f, &mut seen).unwrap();
        let b = parse_new(one, &f, &mut seen).unwrap();
        assert_eq!((a.trees.len(), a.ways.len(), b.trees.len(), b.ways.len()), (1, 1, 0, 0));
    }
}
