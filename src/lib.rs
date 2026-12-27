mod app;
mod asset;
mod bench;
mod build;
mod camera;
mod carve;
mod city;
mod derive;
mod doc;
mod drawing;
mod dxf;
mod edit;
mod engine;
mod export;
mod foliage;
mod geometry;
mod gltf;
mod group;
mod ids;
mod ifc;
mod ifc_geom;
mod ifc_info;
mod ifc_read;
mod joint;
mod layers;
mod model;
mod occlusion;
mod paint;
mod palette;
mod parts;
mod path;
mod pdf;
mod pick;
mod pool;
mod region;
mod render;
mod roof;
mod samples;
mod sash;
mod sights;
mod save;
mod scenario;
mod scene;
mod sheet;
mod step;
mod symbols;
mod tables;
mod text;
mod trim;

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
  osaka         公開データから梅田、中之島、その間のつながった街並みを組み立てる  --umeda <梅田のデータのフォルダ>  --nakanoshima <中之島のデータのフォルダ>  --out target/osaka.lbim
  urban-demo    道路と水辺の部品を並べた架空の街区を作る  --out target/urban.lbim
  navigate   3Dの視点を動かしたときの、1コマの時間を測る  --file <ファイル>
  waits      高画質の表示や図面などで、画面が止まる時間と、結果が出るまでの時間を測る  --file <ファイル>
  import     IFCを建物のファイルに直す  --file <IFC>  --out <ファイル>  --edit（窓とドアを、編集できる建具に直す）
  shot       建物を開いた画面を画像にする  --file <ファイル>  --out target/shot.png
  render     画面を開かずにレンダリングする --file <ファイル>  --view x,y,z,方位,仰角（m と度）か --scene <視点の名前>  --samples 128  --hour 18  --dusk 1（夜を暗く写す）  --town 2（街の外側。0 なし、1 低い街並み、2 高い街並み）
  ui-bench   高層ビルで編集の速さを測る
  sample     見本の建物を作る  --name 2階建ての住宅  --out target/sample.lbim
  catalog    部品をすべて並べた建物を作る  --out target/catalog.lbim
  finishes   仕上げをすべて並べた建物を作る  --out target/finishes.lbim
  work       決まった作業の命令の数を測り、記録より重くなっていないか確かめる  --file docs/work.tsv  --save（今の値を記録する）
  naive      単純な方式と比べる      --sample 50000
共通: --db <ファイル>（既定 ~/Library/Caches/light-bim/model.db）";

struct Args(Vec<String>);

impl Args {
    fn text(&self, name: &str) -> Option<&str> {
        let i = self.0.iter().position(|a| a == name)?;
        self.0.get(i + 1).map(String::as_str)
    }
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
    let cfg = engine::Config {
        geometry_mb: args.number("--geometry-mb", 256)? as u32,
        samples: args.number("--samples", 4)? as u32,
        occlusion: args.number("--occlusion", 1)? != 0,
        target_clusters: args.number("--target-clusters", 40_000)?,
        ..Default::default()
    };
    match args.0.first().map(String::as_str) {
        Some("generate") => {
            let (n, unique) = (args.number("--elements", 1_000_000)?, args.number("--unique", 5)?);
            let t = Instant::now();
            model::create(&db, n, unique as u32)?;
            println!("{n} 部材を {:.1}秒で作成  {}  {:.0}MB",
                t.elapsed().as_secs_f32(), db.display(), bench::mb(std::fs::metadata(&db)?.len()));
            Ok(())
        }
        Some("bench") => bench::run(&db, cfg, &PathBuf::from(args.text("--out").unwrap_or("target/bench"))),
        Some("ui-test") if args.text("--only") == Some("lean") => scenario::run_leaning(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("solid") => scenario::run_solids(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("group") => scenario::run_grouping(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("render") => scenario::run_background(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("models") => scenario::run_models(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("viewer") => scenario::run_viewer(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") if args.text("--only") == Some("trackpad") => scenario::run_trackpad(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("ui-test") => scenario::run(&PathBuf::from(args.text("--out").unwrap_or("target/ui"))),
        Some("export") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?;
            export::command(&file, &PathBuf::from(args.text("--out").unwrap_or("target/export")), !args.0.iter().any(|a| a == "--ifc-only"))
        }
        Some("import") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で IFC を指定する")?;
            let out = args.text("--out").map_or_else(|| file.with_extension("lbim"), PathBuf::from);
            let how = if args.0.iter().any(|a| a == "--edit") { ifc_read::How::Edit } else { ifc_read::How::View };
            scenario::import(&file, &out, how)
        }
        Some("model") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で glTF を指定する")?;
            let out = args.text("--out").map_or_else(|| file.with_extension("lbim"), PathBuf::from);
            let motion = args.text("--motion").and_then(|m| m.split_once(',')).and_then(|(a, t)| Some((a.parse().ok()?, t.parse().ok()?)));
            scenario::model(&file, &out, args.text("--height").and_then(|h| h.parse().ok()), motion, args.text("--into").map(Path::new))
        }
        Some("urban-demo") => city::urban_demo(Path::new(args.text("--out").unwrap_or("target/urban.lbim"))),
        Some(town @ ("kasumigaseki" | "umeda" | "nakanoshima")) => {
            let dir = args.text("--dir").map(PathBuf::from).context("--dir で、元のデータを入れたフォルダを指定する")?;
            let out = args.text("--out").map_or_else(|| PathBuf::from(format!("target/{town}.lbim")), PathBuf::from);
            match town {
                "umeda" => city::umeda(&dir, &out, args.text("--towers"), args.0.iter().any(|a| a == "--dxf")),
                "nakanoshima" => city::nakanoshima(&dir, &out),
                _ => city::kasumigaseki(&dir, &out),
            }
        }
        // 梅田と中之島は、元のデータのフォルダが別なので、2つとも指定する
        Some("osaka") => {
            let of = |k: &str| args.text(k).map(PathBuf::from).with_context(|| format!("{k} で、元のデータを入れたフォルダを指定する"));
            city::osaka(&of("--umeda")?, &of("--nakanoshima")?, Path::new(args.text("--out").unwrap_or("target/osaka.lbim")))
        }
        Some("catalog") => scenario::catalog(&PathBuf::from(args.text("--out").unwrap_or("target/catalog.lbim")), args.text("--only")),
        Some("sample") => scenario::sample(args.text("--name").unwrap_or("2階建ての住宅"), &PathBuf::from(args.text("--out").unwrap_or("target/sample.lbim"))),
        Some("finishes") => scenario::finishes(&PathBuf::from(args.text("--out").unwrap_or("target/finishes.lbim"))),
        Some("shot") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?;
            scenario::shot(&file, &PathBuf::from(args.text("--out").unwrap_or("target/shot.png")), args.text("--press").unwrap_or(""))
        }
        Some("render") => {
            let file = args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?;
            scenario::render(&file, &args.text("--out").map_or(PathBuf::from("target/render.png"), PathBuf::from), &args.0)
        }
        Some("window-test") => app::run(args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?, true),
        Some("ui-bench") => scenario::bench(&PathBuf::from(args.text("--out").unwrap_or("target/ui")), args.number("--skip", 0)?, args.number("--limit", 3)?),
        Some("navigate") => scenario::navigate(&args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?),
        Some("waits") => scenario::waits(&args.text("--file").map(PathBuf::from).context("--file で建物のファイルを指定する")?),
        Some("work") => bench::work(&PathBuf::from(args.text("--file").unwrap_or("docs/work.tsv")), args.0.iter().any(|a| a == "--save")),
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
