mod app;
mod check;
mod city;
mod commands;
mod data;
mod exchange;
mod look;
mod make;
mod paper;
mod parts;
mod render;
mod samples;
mod solid;
mod view;

// どのフォルダにあっても、crate::doc のように短く書けるようにする
use data::{asset, doc, ids, save};
use make::{build, edit, group, trim};
use solid::{carve, derive, geometry, joint, path, reduce, region, roof, sash};
use look::{foliage, layers, paint, palette};
use view::{camera, clock, daylight, engine, occlusion, pick, pool, scene, shadow};
use paper::{drawing, sheet, symbols, tables};
use exchange::{dxf, export, gltf, ifc, ifc_geom, ifc_info, ifc_read, pdf, step, text};
use check::{bench, measure, model, scenario};

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "使い方: light-bim [コマンド] [設定]
  （なし）   egui の画面を開く。ふだん使う Swift の画面は、scripts/bundle.sh で作る LightBIM.app で開く  --file <ファイル>（既定は最後に使った建物）
  generate   検証用モデルを作る      --elements 1000000  --unique 5（固有形状の割合 %）
  bench      メモリと描画時間を測る  --geometry-mb 256  --samples 4  --occlusion 1  --target-clusters 40000  --out target/bench
  ui-test    画面に出さずに操作を試す  --out target/ui
  window-test  ウィンドウを開き、最小化中と3Dの回転中の、レンダリングの進み方と描き直しの回数を測る  --file <ファイル>
  export     図面のPDFとIFCを書き出す   --file <ファイル>  --out target/export  --ifc-only（図面を省き、IFC だけを書き出す）
  model      glTF のモデルを1つ置いた建物を作る  --file <glb>  --out <ファイル>  --height <mm>  --motion <番号>,<秒>  --into <建物>（いる人を置き換える）
  kasumigaseki  公開データから霞が関の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/kasumigaseki.lbim
  umeda         公開データから梅田の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/umeda.lbim
  nakanoshima   公開データから淀屋橋と中之島の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/nakanoshima.lbim
  osaka         公開データから梅田、中之島、その間のつながった街並みを組み立てる  --umeda <梅田のデータのフォルダ>  --nakanoshima <中之島のデータのフォルダ>  --roads <範囲の外の道路のデータのフォルダ（なくてもよい）>  --out target/osaka.lbim
  tokyo3        箱根の地形の上に、ビルが地下へ下がる架空の街（第3新東京市）を作る  --dir <標高タイルのフォルダ>  --out target/tokyo3.lbim
  urban-demo    道路と水辺の部品を並べた架空の街区を作る  --out target/urban.lbim
  navigate   3Dの視点を動かしたときの、1コマの時間を測る  --file <ファイル>
  motion     3Dの視点を動かし続け、1コマの時間を CPU と GPU に分けて測る  --file <ファイル>
  waits      高画質の表示や図面などで、画面が止まる時間と、結果が出るまでの時間を測る  --file <ファイル>
  import     IFCを建物のファイルに直す  --file <IFC>  --out <ファイル>  --edit（窓とドアを、編集できる建具に直す）
  shot       建物を開いた画面を画像にする  --file <ファイル>  --out target/shot.png
  render     画面を開かずにレンダリングする --file <ファイル>  --view x,y,z,方位,仰角（m と度）か --scene <視点の名前>  --samples 128  --hour 18  --dusk 1（夜を暗く写す）  --town 2（街の外側。0 なし、1 低い街並み、2 高い街並み）  --time 12（部材の動きの時刻、秒）  --space（3Dのタブと同じ描き方で描き、1コマの時間も測る。--shadow で影、--real でリアルな表示）
  ui-bench   高層ビルで編集の速さを測る
  sample     見本の建物を作る  --name 2階建ての住宅  --out target/sample.lbim
  catalog    部品をすべて並べた建物を作る  --out target/catalog.lbim
  finishes   仕上げをすべて並べた建物を作る  --out target/finishes.lbim
  work       決まった作業の命令の数を測り、記録より重くなっていないか確かめる  --file docs/work.tsv  --save（今の値を記録する）
  naive      単純な方式と比べる      --sample 50000
共通: --db <ファイル>（既定 ~/Library/Caches/light-bim/model.db）";

/// コマンドの引数。「--名前 値」の並びから値を探す。
struct Args(Vec<String>);

impl Args {
    /// name のすぐ後ろにある値。なければ None。
    fn text(&self, name: &str) -> Option<&str> {
        let i = self.0.iter().position(|a| a == name)?;
        self.0.get(i + 1).map(String::as_str)
    }
    /// 整数の値。指定がなければ default、整数として読めなければエラーにする。
    fn number(&self, name: &str, default: usize) -> Result<usize> {
        self.text(name).map_or(Ok(default), |v| v.parse().with_context(|| format!("{name} には整数を指定する")))
    }
}

/// コマンドの入り口。引数がなければ egui の画面を開く。
pub fn main() -> Result<()> {
    let args = Args(std::env::args().skip(1).collect());
    let db = match args.text("--db") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var("HOME")?).join("Library/Caches/light-bim/model.db"),
    };
    let geometry_mb = args.number("--geometry-mb", 256)? as u32;
    let cfg = engine::Config {
        geometry_mb,
        geometry_most: geometry_mb,
        samples: args.number("--samples", 4)? as u32,
        occlusion: args.number("--occlusion", 1)? != 0,
        target_clusters: args.number("--target-clusters", 40_000)?,
        ..Default::default()
    };
    // どのコマンドでも使う読み取り：建物のファイル、出力先、値のない印（--save など）の有無
    let file = || args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する");
    let out = |default: &str| PathBuf::from(args.text("--out").unwrap_or(default));
    let on = |name: &str| args.0.iter().any(|a| a == name);
    match args.0.first().map(String::as_str) {
        Some("generate") => {
            let (n, unique) = (args.number("--elements", 1_000_000)?, args.number("--unique", 5)?);
            let t = Instant::now();
            model::create(&db, n, unique as u32)?;
            println!("{n} 部材を {:.1}秒で作成  {}  {:.0}MB",
                t.elapsed().as_secs_f32(), db.display(), bench::mb(std::fs::metadata(&db)?.len()));
            Ok(())
        }
        Some("bench") => bench::run(&db, cfg, &out("target/bench")),
        Some("ui-test") => match args.text("--only") {
            Some(topic) => scenario::run_only(topic, &out("target/ui")),
            None => scenario::run(&out("target/ui")),
        },
        Some("export") => export::command(&file()?, &out("target/export"), !on("--ifc-only")),
        Some("import") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で IFC を指定する")?;
            let out = args.text("--out").map_or_else(|| file.with_extension("lbim"), PathBuf::from);
            let how = if on("--edit") { ifc_read::How::Edit } else { ifc_read::How::View };
            commands::import(&file, &out, how)
        }
        Some("model") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で glTF を指定する")?;
            let out = args.text("--out").map_or_else(|| file.with_extension("lbim"), PathBuf::from);
            let motion = args.text("--motion").and_then(|m| m.split_once(',')).and_then(|(a, t)| Some((a.parse().ok()?, t.parse().ok()?)));
            commands::model(&file, &out, args.text("--height").and_then(|h| h.parse().ok()), motion, args.text("--into").map(Path::new))
        }
        Some("urban-demo") => city::urban_demo(&out("target/urban.lbim")),
        // Rust の文法：名前 @ パターン は、パターンに合ったときに、その値を名前でも使えるようにする
        Some(town @ ("kasumigaseki" | "umeda" | "nakanoshima" | "tokyo3")) => {
            let dir = args.text("--dir").map(PathBuf::from).context("--dir で、元のデータを入れたフォルダを指定する")?;
            let out = args.text("--out").map_or_else(|| PathBuf::from(format!("target/{town}.lbim")), PathBuf::from);
            match town {
                "umeda" => city::umeda(&dir, &out, args.text("--towers"), on("--dxf")),
                "nakanoshima" => city::nakanoshima(&dir, &out),
                "tokyo3" => city::tokyo3(&dir, &out),
                _ => city::kasumigaseki(&dir, &out),
            }
        }
        // 梅田と中之島は、元のデータのフォルダが別なので、2つとも指定する
        Some("osaka") => {
            let of = |k: &str| args.text(k).map(PathBuf::from).with_context(|| format!("{k} で、元のデータを入れたフォルダを指定する"));
            city::osaka(&of("--umeda")?, &of("--nakanoshima")?, args.text("--roads").map(Path::new), &out("target/osaka.lbim"))
        }
        Some("catalog") => commands::catalog(&out("target/catalog.lbim"), args.text("--only")),
        Some("sample") => commands::sample(args.text("--name").unwrap_or("2階建ての住宅"), &out("target/sample.lbim")),
        Some("finishes") => commands::finishes(&out("target/finishes.lbim")),
        Some("shot") => commands::shot(&file()?, &out("target/shot.png"), args.text("--press").unwrap_or("")),
        Some("render") => commands::render(&file()?, &out("target/render.png"), &args.0),
        Some("window-test") => app::run(file()?, true),
        Some("ui-bench") => measure::bench(&out("target/ui"), args.number("--skip", 0)?, args.number("--limit", 3)?),
        Some("navigate") => measure::navigate(&file()?),
        Some("motion") => measure::motion(&file()?),
        Some("waits") => measure::waits(&file()?),
        Some("work") => bench::work(&PathBuf::from(args.text("--file").unwrap_or("docs/work.tsv")), on("--save")),
        Some("naive") => bench::naive(&db, args.number("--sample", 50_000)?),
        None | Some("--file") => {
            let file = args.text("--file").map(PathBuf::from).unwrap_or_else(latest);
            app::run(file, false)
        }
        _ => bail!("{USAGE}"),
    }
}

/// 最後に更新した建物。なければ新しいファイル。
fn latest() -> PathBuf {
    let dir = app::documents();
    let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path());
    files
        .filter(|p| p.extension().is_some_and(|e| e == "lbim"))
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        .unwrap_or_else(|| dir.join("建物.lbim"))
}

/// Swift の画面を使わずに、この本体だけを起動用のアプリ（scripts/launcher.c）から開くときに使う。
/// 標準の構成では、同じ名前の関数を native/Main.swift が持ち、起動用のアプリはそちらを呼ぶ。
#[unsafe(no_mangle)]
pub extern "C" fn light_bim_start() -> i32 {
    match main() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            1
        }
    }
}
