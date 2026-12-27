//! ファイルへの書き出し。画面とコマンドの両方から使う。

use crate::derive::Model;
use crate::doc::{Data, Doc};
use crate::pdf;
use crate::scene::Scene;
use crate::sheet::{Page, Settings, Sheet, compose};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::path::Path;

/// 今の日付と時刻（端末の時刻帯）
pub fn now() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    #[cfg(unix)]
    {
        let mut t: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&now, &mut t) };
        format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
    }
    #[cfg(not(unix))]
    {
        // 時刻帯が分からない環境では、協定世界時で書く
        let days = now as i64 / 86_400;
        let (z, sec) = (days + 719_468, now as i64 % 86_400);
        let era = z / 146_097;
        let doe = z % 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + (m <= 2) as i64;
        format!("{y}-{m:02}-{d:02}T{:02}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    }
}

pub fn today() -> String {
    now()[..10].to_owned()
}

pub fn write_ifc(path: &Path, data: &Data, model: &Model, name: &str, uid: u64) -> Result<()> {
    std::fs::write(path, crate::ifc::write(data, model, name, uid, &now())).with_context(|| format!("{} に書き込めない", path.display()))
}

/// 建物の名前（ファイル名）
pub fn name(path: &Path) -> String {
    path.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned())
}

/// 最初に選んでおく図面：各階の平面図と伏図、中央付近の断面図2枚、立面図4枚
pub fn standard(data: &Data) -> Vec<Sheet> {
    let levels = data.sorted_levels();
    let mut out: Vec<Sheet> = levels.iter().map(|l| Sheet::Plan(l.0)).collect();
    out.extend(levels.iter().map(|l| Sheet::Framing(l.0)));
    for along_y in [true, false] {
        let g = crate::build::grid_positions(data, along_y);
        if g.len() > 1 {
            // 柱と、スパンの中央に多い小梁を避けて切る
            let i = (g.len() - 1) / 2;
            out.push(Sheet::Section { along_y, at: (g[i] + (g[i + 1] - g[i]) * 0.35).round(), depth: (g[i + 1] - g[i]).round() });
        }
    }
    out.extend((0..4).map(Sheet::Elevation));
    out
}

/// 図面を順に作る。1枚ごとに done を呼び、false が返れば中止する。
pub fn pages(data: &Data, model: &Model, sheets: &[Sheet], set: &Settings, mut done: impl FnMut(usize) -> bool) -> Vec<Page> {
    // 1枚の計算の中で並列に処理する。枚数分を同時に計算すると、奥行きの画像でメモリを使いすぎる。
    let mut out = vec![];
    for (i, s) in sheets.iter().enumerate() {
        out.push(compose(data, model, *s, set, (i + 1, sheets.len())));
        if !done(i + 1) {
            break;
        }
    }
    out
}

/// 中身のある表。行が多ければ複数のページに分ける。
pub fn tables(data: &Data, model: &Model) -> Vec<Sheet> {
    crate::tables::KINDS
        .iter()
        .flat_map(|(k, _)| (0..k.table(data, model).rows.len().div_ceil(crate::sheet::ROWS)).map(|n| Sheet::Table(*k, n)))
        .collect()
}

/// 図面を1枚ずつ DXF に書き出す
pub fn write_dxf(dir: &Path, name: &str, pages: &[Page]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    pages.par_iter().enumerate().try_for_each(|(i, p)| {
        let title: String = p.title.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let path = dir.join(format!("{name}_{:02}_{title}.dxf", i + 1));
        std::fs::write(&path, crate::dxf::write(p)).with_context(|| format!("{} に書き込めない", path.display()))
    })
}

pub fn write_pdf(path: &Path, pages: &[Page]) -> Result<()> {
    let font = crate::text::japanese_font().context("日本語フォントが見つからない")?;
    std::fs::write(path, pdf::write(pages, &font)?).with_context(|| format!("{} に書き込めない", path.display()))
}

/// コマンドから、建物のファイルを IFC に書き出す。drawings なら、先に図面の PDF と DXF も作る。
pub fn command(file: &Path, out: &Path, drawings: bool) -> Result<()> {
    anyhow::ensure!(file.exists(), "{} がない", file.display());
    std::fs::create_dir_all(out)?;
    let doc = Doc::view(file)?;
    let mut model = Model::default();
    model.rebuild(&doc.data, &mut Scene::default());
    let name = name(file);
    if drawings {
        draw(&doc, &model, &name, out)?;
    }
    let t = std::time::Instant::now();
    let ifc = out.join(format!("{name}.ifc"));
    write_ifc(&ifc, &doc.data, &model, &name, doc.uid)?;
    println!("IFC {:.1}MB  {:.2}秒  最大メモリ {:.0}MB", crate::bench::mb(std::fs::metadata(&ifc)?.len()), t.elapsed().as_secs_f32(), crate::bench::mb(crate::bench::footprint().1));
    Ok(())
}

/// 図面を PDF と DXF に書き出し、一覧を表示する
fn draw(doc: &Doc, model: &Model, name: &str, out: &Path) -> Result<()> {
    let t = std::time::Instant::now();
    let set = Settings { building: name.to_owned(), date: today(), paper: crate::sheet::PAPERS[0], scale: 0.0 };
    let mut list = standard(&doc.data);
    list.extend(tables(&doc.data, model));
    let pages = pages(&doc.data, model, &list, &set, |n| {
        if std::env::var_os("LIGHTBIM_TIMES").is_some() {
            println!("{n} {:.2}", t.elapsed().as_secs_f32());
        }
        true
    });
    write_pdf(&out.join(format!("{name}.pdf")), &pages)?;
    write_dxf(&out.join("dxf"), name, &pages)?;
    println!("図面 {}枚  {:.2}秒  最大メモリ {:.0}MB", pages.len(), t.elapsed().as_secs_f32(), crate::bench::mb(crate::bench::footprint().1));
    for (i, p) in pages.iter().enumerate() {
        println!("  {:2} {} 1/{}", i + 1, p.title, p.scale);
    }
    Ok(())
}
