#!/bin/sh
# 変更を取り込む前の確認：単体テスト、幾何カーネルの試験、画面操作の自動確認、処理の重さ。
# 画面操作の自動確認は数分かかるので、省くときは quick を付ける。
set -eu
cd "$(dirname "$0")/.."
cargo build --release
cargo test --release
(cd crates/kernel && cargo test --release)
target/release/light-bim work
[ "${1:-}" = quick ] || target/release/light-bim ui-test --out target/ui
echo "すべて成功"
