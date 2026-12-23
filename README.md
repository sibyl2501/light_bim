# light-bim

大規模なモデルを少ないメモリで扱うBIMの試作。Rust と wgpu で書いている。

部材のパラメータだけを元データとしてディスク（SQLite）に置き、3D形状は必要なときに作って破棄できるキャッシュとして扱う。
現在は開発の第1段階で、100万部材を表示したときのメモリと描画時間を検証している。編集機能はまだない。

- 設計案：[docs/design.md](docs/design.md)
- 検証1の結果：[docs/verification-1.md](docs/verification-1.md)

## 使い方

```bash
cargo run --release -- generate   # 検証用の100万部材を作る（約260MB）
```

```bash
cargo run --release -- view       # ウィンドウで見る
```

```bash
cargo run --release -- bench      # メモリと描画時間を測る（画像は target/bench）
```

```bash
scripts/bundle.sh                 # ダブルクリックで開ける target/LightBIM.app を作る
```

モデルは `~/Library/Caches/light-bim/` に保存する。設定の一覧は、引数を付けずに実行すると表示される。

## ソースの構成

| ファイル | 内容 |
|---|---|
| `geometry.rs` | パラメータからの形状生成、クラスタへの分割と量子化 |
| `model.rs` | 検証用の建物群の生成、部材の索引（`Instance`） |
| `store.rs` | SQLite への保存と読み込み |
| `pool.rs` | 上限付きの形状キャッシュ（長く使っていない形状から破棄） |
| `streamer.rs` | 別スレッドでの形状生成 |
| `occlusion.rs` | 隠れた部材の判定 |
| `engine.rs`、`shader.wgsl` | 1フレームの処理と描画 |
| `bench.rs`、`viewer.rs` | 計測、確認用のウィンドウ |
