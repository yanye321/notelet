#!/bin/bash
# 打包 macOS 版：release 构建 → Notelet.app → 签名 →（可选）公证 → .dmg。产物在 target/bundle/。
#
# 用法：scripts/bundle-macos.sh
#
# 环境变量（都可选）：
#   NOTELET_SIGN_IDENTITY   Developer ID 证书名，如 "Developer ID Application: Name (TEAMID)"。
#                           不设时 ad-hoc 签名：本机可用；别人下载后首次打开会被拦，要到「系统设置 → 隐私与安全性」
#                           点「仍要打开」（macOS 15 起右键「打开」不再能绕过）。
#   NOTELET_NOTARY_PROFILE  `xcrun notarytool store-credentials` 存的钥匙串配置名。设了就公证 .dmg 并装订票据；
#                           需要同时设 NOTELET_SIGN_IDENTITY。
set -euo pipefail

cd "$(dirname "$0")/.."

name="Notelet"
bundle_id="io.github.yanye321.notelet"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(uname -m)
out="target/bundle"
app="$out/$name.app"
dmg="$out/$name-$version-macos-$arch.dmg"

if [[ -n "${NOTELET_NOTARY_PROFILE:-}" && -z "${NOTELET_SIGN_IDENTITY:-}" ]]; then
    echo "NOTELET_NOTARY_PROFILE needs NOTELET_SIGN_IDENTITY: notarization requires a Developer ID signature" >&2
    exit 1
fi

cargo build --release --locked -p notelet-app

rm -rf "$app" "$dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/notelet "$app/Contents/MacOS/notelet"
cp assets/icons/macos/notelet.icns "$app/Contents/Resources/$name.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>$name</string>
    <key>CFBundleExecutable</key>
    <string>notelet</string>
    <key>CFBundleIconFile</key>
    <string>$name</string>
    <key>CFBundleIdentifier</key>
    <string>$bundle_id</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$name</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" > /dev/null

if [[ -n "${NOTELET_SIGN_IDENTITY:-}" ]]; then
    # 公证要求 hardened runtime 与可信时间戳。
    codesign --force --options runtime --timestamp --sign "$NOTELET_SIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

# .dmg 里放应用和一个指向「应用程序」的链接，打开后拖进去即可安装。
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname "$name" -srcfolder "$staging" -fs HFS+ -format UDZO "$dmg"

if [[ -n "${NOTELET_SIGN_IDENTITY:-}" ]]; then
    codesign --force --timestamp --sign "$NOTELET_SIGN_IDENTITY" "$dmg"
fi
if [[ -n "${NOTELET_NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$dmg" --keychain-profile "$NOTELET_NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg"
fi

echo "$app"
echo "$dmg ($(du -h "$dmg" | cut -f1))"
