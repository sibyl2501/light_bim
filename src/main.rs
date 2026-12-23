mod bench;
mod camera;
mod engine;
mod geometry;
mod memory;
mod model;
mod occlusion;
mod pool;
mod store;
mod streamer;
mod viewer;

use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::time::Instant;

const USAGE: &str = "使い方: light-bim <コマンド> [設定]
  generate   検証用モデルを作る      --elements 1000000  --unique 5（固有形状の割合 %）
  bench      メモリと描画時間を測る  --geometry-mb 256  --samples 4  --occlusion 1  --target-clusters 40000  --out target/bench
  naive      単純な方式と比べる      --sample 50000
  view       ウィンドウで見る        --geometry-mb 256  --samples 4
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

fn main() -> Result<()> {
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
            store::create(&db, n, unique as u32)?;
            println!("{n} 部材を {:.1}秒で作成  {}  {:.0}MB",
                t.elapsed().as_secs_f32(), db.display(), memory::mb(std::fs::metadata(&db)?.len()));
            Ok(())
        }
        Some("bench") => bench::run(&db, &cfg, &PathBuf::from(args.text("--out").unwrap_or("target/bench"))),
        Some("naive") => bench::naive(&db, args.number("--sample", 50_000)?),
        Some("view") => viewer::run(db, cfg),
        // .app から開いたときは引数が付かない
        None if std::env::current_exe()?.to_string_lossy().contains(".app/Contents/MacOS") => viewer::run(db, cfg),
        _ => bail!("{USAGE}"),
    }
}
