#!/bin/sh
# 変更を取り込む前の確認：clippy、Swift の画面のビルド、単体テスト、幾何カーネルの試験、画面操作の自動確認、処理の重さ。
# 画面操作の自動確認は数分かかるので、省くときは quick を付ける。
set -eu
cd "$(dirname "$0")/.."
cargo clippy --release --workspace --all-targets -- -D warnings
cargo build --release --workspace
sh scripts/swift.sh target/native "${CARGO_TARGET_DIR:-target}/release/liblight_bim.dylib"
cargo test --release --workspace
(cd crates/kernel && cargo test --release)
"${CARGO_TARGET_DIR:-target}/release/light-bim" work
[ "${1:-}" = quick ] || "${CARGO_TARGET_DIR:-target}/release/light-bim" ui-test --out target/ui
echo "すべて成功"
