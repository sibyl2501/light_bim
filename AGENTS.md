# AGENTS.md

コーディングエージェント（Codex、Claude Code など）が、このリポジトリで作業するときの手引き。概要は [README.md](README.md)、操作の方法は [docs/usage.md](docs/usage.md)、処理の流れとファイルの分担は [docs/reading-guide.md](docs/reading-guide.md) にある。同じ内容はここに書かず、作業を誤りやすい点だけを書く。

## 概要

IFC の建物を見ることと、建物を組み立てることができる macOS 用の BIM。画面は Swift（`native/`）、処理と描画は Rust と wgpu（`src/`）で書いている。

| 場所 | 内容 | 注意 |
|---|---|---|
| `src/` | 本体。コマンドは `light-bim` | `crate::doc` のような短い名前は、`src/lib.rs` の先頭で読み込んでいる |
| `native/` | Swift の画面 | ビルドには macOS 27 の SDK が要る |
| `crates/city/` | 街並みを組み立てるコマンド `light-bim-city` | `cargo` に `--workspace` か `-p light-bim-city` を付けないと対象にならない |
| `crates/kernel/` | 幾何カーネル | 別のワークスペース。`--workspace` でも対象にならず、フォルダの中で `cargo` を実行する。外部のライブラリは加えない |

直す場所が分からないときは、[変えたいときに直す所](docs/reading-guide.md#変えたいときに直す所) を先に見る。

## 確認

変更を終える前に、次の一連の確認を行う。数分から十数分かかる。

```bash
sh scripts/check.sh
```

作業の途中では、変えた所に関係するものだけを実行する。

| 確かめること | コマンド |
|---|---|
| 書き方の指摘 | `cargo clippy --release --workspace --all-targets -- -D warnings` |
| 名前に「carve」を含む単体テスト | `cargo test --release --workspace carve` |
| 幾何カーネル | `cd crates/kernel && cargo test --release` |
| 画面操作の1題材 | `cargo run --release -- ui-test --only basics` |
| 処理の重さ | `cargo run --release -- work` |

- Rust の版は `rust-toolchain.toml` で固定している。手元と GitHub で同じ版を使うためで、ほかの変更のついでに上げない
- 題材の名前の一覧は、`src/check/scenario/mod.rs` の `--only` の処理にある
- `ui-test` は GPU を使う。画像が `target/ui` に残るので、見た目を変えたときは画像も見る
- `work` は、実行した命令の数が `docs/work.tsv` の記録より5%以上増えると失敗する。原因を調べずに `--save` で記録を更新しない
- GitHub の自動確認（`.github/workflows/check.yml`）は、Swift のビルド、`ui-test`、`work` を行わない。この3つは手元で確かめる

## 書き方

- `cargo fmt` をかけない。rustfmt の標準とは違う書き方でそろえてあり、かけるとほとんどのファイルが書き換わる。まわりのコードの改行に合わせる
- コメント、文書、画面の文言、エラーの文は日本語で書く。コメントには、コードを読めば分かることではなく、目的、単位、理由、描画や処理への影響を書く
- このコードは Rust の学習にも使う。あまり見ない文法を初めて使う所には、「Rust の文法：」で始まるコメントを付ける
- 単体テストは、対象と同じファイルの `mod tests` に書く
- ライブラリは、標準の機能や今あるもので済まないときだけ加える

## 間違えやすい点

- 単位：編集データ（`data/`、`make/`）は mm の `f64`、立体と表示（`solid/geometry.rs`、`view/`、`render/`、`parts/`）は m の `f32`。`solid/joint.rs` で変換する
- 保存形式：項目を足すときは `#[serde(default)]` を付けて、以前のファイルも読めるようにする。前のバージョンで読めなくなる変更では、`data/save.rs` の `FORMAT` を1つ上げ、`version` にもその内容を加える
- シェーダーと共有する構造体：Rust の `Setup` などと WGSL の同じ名前の構造体は、項目の順と大きさをそろえる
- Swift とつなぐ関数：`src/app/native.rs` の `lb_` で始まる関数を変えたら、`native/light_bim.h` と、呼び出している `native/Engine.swift`、`native/Canvas.swift` も直す
- 設定の項目とメニュー：項目の内容と処理は Rust、表示は Swift にある。設定の項目を足すだけなら Swift は直さない

## 使っている人のデータ

- `~/Documents/LightBIM` には、使っている人が作った建物がある。試験や確認に使わず、作ったファイルは `target/` に出力する
- `scripts/bundle.sh desktop` は、デスクトップのアプリを差し替える。頼まれたときだけ実行する。`desktop` を付けなければ `target/dist` に作るだけで済む
- 街並みの元データ（3D都市モデル、地図、写真）はリポジトリに入れない。取得は `scripts/sources.sh` で行い、利用条件は [docs/verification/36.md](docs/verification/36.md) に書く

## 文書とコミット

- 操作、メニュー、コマンドを変えたときは、[docs/usage.md](docs/usage.md) も直す
- ファイルを足す、移す、分けるときは、[ファイルの地図](docs/reading-guide.md#ファイルの地図) も直す
- 機能を加えたり速くしたりしたときは、`docs/verification/` に次の番号で記録を足し、一覧（`README.md`）にも加える。以前の記録の数値は書き換えない
- 速さや正しさは、測った値と条件を書く。測っていないことは、そう書く
- コミットの1行目は、変えた内容を日本語の1文で書く（例：「建物ごとの屋上の色を、空中写真から読む」）。本文には理由と主な変更を書く
