//! ファイルへの書き出し。画面とコマンドの両方から使う。

use crate::derive::Model;
use crate::doc::{Data, Doc};
use crate::pdf;
use crate::scene::Scene;
use crate::sheet::{Page, Settings, Sheet, compose};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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

/// IFC を書き出す。失敗したときは、同じ名前の元のファイルを変えない。
pub fn write_ifc(path: &Path, data: &Data, model: &Model, name: &str, uid: u64) -> Result<()> {
    let temp = part(path);
    let done = File::create(&temp).and_then(|mut f| crate::ifc::write(data, model, name, uid, &now(), &mut f)).and_then(|()| std::fs::rename(&temp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    done.with_context(|| format!("{} に書き込めない", path.display()))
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

/// 図面の DXF の名前
fn dxf_name(name: &str, i: usize, page: &Page) -> String {
    let title: String = page.title.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    format!("{name}_{:02}_{title}.dxf", i + 1)
}

/// path に書き込むファイルを作り、write で中身を書く
fn create(path: &Path, write: impl FnOnce(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
    let run = || -> Result<()> {
        let mut f = BufWriter::with_capacity(1 << 18, File::create(path)?);
        write(&mut f)?;
        Ok(f.flush()?)
    };
    run().with_context(|| format!("{} に書き込めない", path.display()))
}

/// 計算を終えた図面を、1枚ずつ DXF に書き出す
pub fn write_dxf(dir: &Path, name: &str, pages: &[Page]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    pages.par_iter().enumerate().try_for_each(|(i, p)| create(&dir.join(dxf_name(name, i, p)), |f| Ok(crate::dxf::write(p, f)?)))
}

/// 計算を終えた図面を、1つの PDF に書き出す
pub fn write_pdf(path: &Path, pages: &[Page]) -> Result<()> {
    let font = crate::text::japanese_font().context("日本語フォントが見つからない")?;
    create(path, |f| pdf::write(pages, font, f))
}

/// 図面の書き出し先。どちらか片方だけでもよい。
#[derive(Default)]
pub struct Target<'a> {
    pub pdf: Option<&'a Path>,
    /// 図面ごとのファイルを入れるフォルダ
    pub dxf: Option<&'a Path>,
}

/// 図面を書く途中の状態
struct Writing<'a> {
    pdf: Option<pdf::Writer<BufWriter<File>>>,
    /// 圧縮は終わったが、前のページを待っている図面
    waiting: BTreeMap<usize, pdf::Packed>,
    /// 次に PDF に書くページ
    next: usize,
    /// 図面の番号ごとの名前と縮尺
    made: BTreeMap<usize, (String, f64)>,
    /// 書き始めたファイルの、本来の名前
    files: &'a mut Vec<PathBuf>,
}

impl Writing<'_> {
    /// 圧縮を終えた図面を受け取り、順番の来たページを PDF に書く
    fn add(&mut self, i: usize, page: pdf::Packed) -> Result<()> {
        let Some(pdf) = &mut self.pdf else { return Ok(()) };
        self.waiting.insert(i, page);
        while let Some(p) = self.waiting.remove(&self.next) {
            pdf.page(&p)?;
            self.next += 1;
        }
        Ok(())
    }
}

/// 書いている間の名前。すべて終わってから、本来の名前に変える。
fn part(p: &Path) -> PathBuf {
    p.with_file_name(format!("{}.part", p.file_name().unwrap_or_default().to_string_lossy()))
}

/// 図面を1枚ずつ計算し、できたものから書き出す。戻り値は、図面の名前と縮尺。
///
/// 書き終えた図面はメモリから除くので、線が数百万本ある街並みでも、同時に持つのは3枚までで済む。
/// 1枚ごとに done を呼び、false が返れば中止する。中止や失敗のときは、同じ名前の元のファイルを変えない。
pub fn drawings(data: &Data, model: &Model, sheets: &[Sheet], set: &Settings, to: &Target, done: impl FnMut(usize) -> bool) -> Result<Vec<(String, f64)>> {
    let fresh = to.dxf.filter(|d| !d.exists());
    if let Some(d) = to.dxf {
        std::fs::create_dir_all(d)?;
    }
    let mut files = vec![];
    let r = write_parts(data, model, sheets, set, to, done, &mut files).and_then(|list| {
        files.iter().try_for_each(|p| std::fs::rename(part(p), p).with_context(|| format!("{} に書き込めない", p.display())))?;
        Ok(list)
    });
    if r.is_err() {
        // 途中まで書いたファイルと、新しく作ったフォルダを除く。フォルダは空のときだけ消える。
        files.iter().for_each(|p| drop(std::fs::remove_file(part(p))));
        fresh.into_iter().for_each(|d| drop(std::fs::remove_dir(d)));
    }
    r
}

/// drawings の計算と書き出し。書き始めたファイルの、本来の名前を files に加える。
fn write_parts(data: &Data, model: &Model, sheets: &[Sheet], set: &Settings, to: &Target, mut done: impl FnMut(usize) -> bool, files: &mut Vec<PathBuf>) -> Result<Vec<(String, f64)>> {
    let font = crate::text::japanese_font().context("日本語フォントが見つからない")?;
    let mut pdf = None;
    if let Some(p) = to.pdf {
        let f = File::create(part(p)).with_context(|| format!("{} に書き込めない", p.display()))?;
        files.push(p.to_path_buf());
        pdf = Some(pdf::Writer::new(BufWriter::with_capacity(1 << 18, f), sheets.len())?);
    }
    let writing = Mutex::new(Writing { pdf, waiting: BTreeMap::new(), next: 0, made: BTreeMap::new(), files });
    let lock = || writing.lock().unwrap_or_else(|e| e.into_inner());
    let one = |i: usize, page: Page| -> Result<()> {
        let path = to.dxf.map(|d| d.join(dxf_name(&set.building, i, &page)));
        lock().files.extend(path.clone());
        let (packed, dxf) = rayon::join(
            || to.pdf.map(|_| pdf::pack(&page, font)).transpose(),
            || path.map_or(Ok(()), |p| create(&part(&p), |f| Ok(crate::dxf::write(&page, f)?))),
        );
        dxf?;
        let packed = packed?;
        let mut w = lock();
        w.made.insert(i, (page.title, page.scale));
        packed.map_or(Ok(()), |p| w.add(i, p))
    };
    let mut stopped = false;
    // 次の図面を計算する間に、前の2枚を書く
    // Rust の文法：thread::scope の中で始めたスレッドは、scope を抜ける前に必ず終わる。そのため、外の変数（one など）を複製せずに借りて使える。
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, Page)>(0);
        let rx = Arc::new(Mutex::new(rx));
        let writers = [(); 2].map(|()| {
            let (rx, one) = (rx.clone(), &one);
            scope.spawn(move || -> Result<()> {
                loop {
                    let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((i, page)) = next else { return Ok(()) };
                    one(i, page)?;
                }
            })
        });
        drop(rx);
        for (i, s) in sheets.iter().enumerate() {
            // 1枚の計算の中で並列に処理する。枚数分を同時に計算すると、奥行きの画像でメモリを使いすぎる。
            let page = compose(data, model, *s, set, (i + 1, sheets.len()));
            // 書き出しに失敗して受け取り手がいなくなれば、残りは計算しない
            if tx.send((i, page)).is_err() {
                break;
            }
            if !done(i + 1) {
                stopped = true;
                break;
            }
        }
        drop(tx);
        writers.into_iter().try_for_each(|w| w.join().map_err(|_| anyhow::anyhow!("図面の書き出しの途中で問題が起きました"))?)
    })?;
    anyhow::ensure!(!stopped, "図面の書き出しを中止しました");
    let w = writing.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(pdf) = w.pdf {
        pdf.finish()?;
    }
    Ok(w.made.into_values().collect())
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
    let (pdf, dxf) = (out.join(format!("{name}.pdf")), out.join("dxf"));
    let made = drawings(&doc.data, model, &list, &set, &Target { pdf: Some(&pdf), dxf: Some(&dxf) }, |n| {
        if std::env::var_os("LIGHTBIM_TIMES").is_some() {
            println!("{n} {:.2}", t.elapsed().as_secs_f32());
        }
        true
    })?;
    println!("図面 {}枚  {:.2}秒  最大メモリ {:.0}MB", made.len(), t.elapsed().as_secs_f32(), crate::bench::mb(crate::bench::footprint().1));
    for (i, (title, scale)) in made.iter().enumerate() {
        println!("  {:2} {title} 1/{scale}", i + 1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};

    #[test]
    fn drawings_written_one_by_one_match_writing_all_at_once() {
        let dir = std::env::temp_dir().join(format!("light-bim-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut d = Doc::open(&dir.join("a.lbim")).unwrap();
        create(&mut d, Template::Concrete);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let set = Settings { building: "見本".into(), date: "2026-12-27".into(), paper: crate::sheet::PAPERS[0], scale: 0.0 };
        let mut sheets = standard(&d.data);
        sheets.extend(tables(&d.data, &m));
        let whole = pages(&d.data, &m, &sheets, &set, |_| true);
        write_pdf(&dir.join("whole.pdf"), &whole).unwrap();
        write_dxf(&dir.join("whole"), "見本", &whole).unwrap();

        let (pdf, dxf) = (dir.join("each.pdf"), dir.join("each"));
        let to = Target { pdf: Some(&pdf), dxf: Some(&dxf) };
        let made = drawings(&d.data, &m, &sheets, &set, &to, |_| true).unwrap();
        assert_eq!(made, whole.iter().map(|p| (p.title.clone(), p.scale)).collect::<Vec<_>>());
        let list = |dir: &Path| -> BTreeMap<String, Vec<u8>> {
            std::fs::read_dir(dir).unwrap().map(|f| f.unwrap()).map(|f| (f.file_name().into_string().unwrap(), std::fs::read(f.path()).unwrap())).collect()
        };
        let before = std::fs::read(&pdf).unwrap();
        assert!(before == std::fs::read(dir.join("whole.pdf")).unwrap(), "PDF の中身が違う");
        assert_eq!(list(&dxf).len(), sheets.len());
        assert!(list(&dxf) == list(&dir.join("whole")), "DXF の中身が違う");

        // 中止すると、元の PDF はそのまま残り、書きかけのファイルと新しいフォルダは残らない
        let fresh = dir.join("fresh");
        let to = Target { pdf: Some(&pdf), dxf: Some(&fresh) };
        assert!(drawings(&d.data, &m, &sheets[..4], &set, &to, |n| n < 3).is_err());
        assert!(std::fs::read(&pdf).unwrap() == before && !fresh.exists() && !part(&pdf).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
