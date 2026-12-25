#!/bin/sh
# Swift の画面をビルドする。使い方：sh scripts/swift.sh 出力先のフォルダ [Rust の本体（.dylib）] [swiftc への追加の引数]
# 出力先に、起動用のアプリが読む liblight_bim.dylib（Swift の画面）と、libLightBIM_core.dylib（Rust の本体）を置く。
set -eu
cd "$(dirname "$0")/.."
out=$1
core=${2:-target/release/liblight_bim.dylib}
[ $# -gt 2 ] && shift 2 || shift $#
mkdir -p "$out"
cp "$core" "$out/libLightBIM_core.dylib"
install_name_tool -id @loader_path/libLightBIM_core.dylib "$out/libLightBIM_core.dylib" 2>/dev/null
codesign --force --sign - "$out/libLightBIM_core.dylib" 2>/dev/null
swiftc -O -whole-module-optimization -swift-version 5 -target arm64-apple-macos27.0 -emit-library -module-name LightBIM \
  -import-objc-header native/light_bim.h "$@" native/*.swift "$out/libLightBIM_core.dylib" \
  -Xlinker -install_name -Xlinker @loader_path/liblight_bim.dylib -o "$out/liblight_bim.dylib"
