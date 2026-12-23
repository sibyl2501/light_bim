#!/bin/sh
# 確認用ウィンドウを、ダブルクリックで開けるMacアプリにまとめる（出力: target/LightBIM.app）
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app=target/LightBIM.app/Contents
mkdir -p "$app/MacOS"
cp target/release/light-bim "$app/MacOS/light-bim"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>light-bim</string>
  <key>CFBundleIdentifier</key><string>local.light-bim</string>
  <key>CFBundleName</key><string>LightBIM</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
# 一度開くとmacOSが付加情報を付け、再署名に失敗するので取り除く
xattr -cr target/LightBIM.app
codesign --force --sign - target/LightBIM.app
echo "target/LightBIM.app を作成"
