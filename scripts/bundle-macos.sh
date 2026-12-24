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
    <!-- 文件类型：出现在 Finder 的「打开方式」里，不抢默认（Alternate）。设成默认要用户在「显示简介 → 打开方式 → 全部更改」里选。
         扩展名与 Windows 的文件关联（crates/app/src/file_assoc.rs 的 EXTENSIONS）一致：只放文本类，不碰代码类。 -->
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Text document</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.plain-text</string>
                <string>public.log</string>
                <string>public.json</string>
                <string>public.xml</string>
                <string>public.yaml</string>
                <string>net.daringfireball.markdown</string>
                <string>public.comma-separated-values-text</string>
                <string>public.tab-separated-values-text</string>
                <string>$bundle_id.ini</string>
                <string>$bundle_id.conf</string>
                <string>$bundle_id.properties</string>
                <string>$bundle_id.env</string>
                <string>$bundle_id.toml</string>
                <string>$bundle_id.sql</string>
                <string>$bundle_id.jsonc</string>
                <string>$bundle_id.jsonl</string>
            </array>
        </dict>
    </array>
    <!-- 系统没有声明的扩展名，按纯文本声明；别的应用已经声明过时以系统里的为准。 -->
    <key>UTImportedTypeDeclarations</key>
    <array>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.ini</string>
            <key>UTTypeDescription</key>
            <string>INI file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>ini</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.conf</string>
            <key>UTTypeDescription</key>
            <string>Configuration file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>conf</string>
                    <string>cfg</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.properties</string>
            <key>UTTypeDescription</key>
            <string>Properties file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>properties</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.env</string>
            <key>UTTypeDescription</key>
            <string>Environment file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>env</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.toml</string>
            <key>UTTypeDescription</key>
            <string>TOML file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>toml</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.sql</string>
            <key>UTTypeDescription</key>
            <string>SQL file</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>sql</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.jsonc</string>
            <key>UTTypeDescription</key>
            <string>JSON with comments</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>jsonc</string>
                </array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key>
            <string>$bundle_id.jsonl</string>
            <key>UTTypeDescription</key>
            <string>JSON Lines</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.plain-text</string>
            </array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key>
                <array>
                    <string>jsonl</string>
                    <string>ndjson</string>
                </array>
            </dict>
        </dict>
    </array>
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
