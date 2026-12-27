# 平台支持策略

## 1. 范围

| 平台 | 状态 | 说明 |
| --- | --- | --- |
| Windows x64 | 优先支持 | 主要开发与验收平台；Direct3D 11 渲染 |
| Windows ARM64 | 尽力支持 | 提供构建，v0.1 不做验收 |
| macOS Apple Silicon | 优先支持 | Metal 渲染；安装包需签名并公证 |
| macOS Intel | 尽力支持 | 提供构建（Universal 或单独产物），v0.1 不做验收 |
| Linux | 暂不支持 | 不新增代码、依赖、构建产物或文档承诺 |

## 2. 构建与打包

| 平台 | 产物 | 说明 |
| --- | --- | --- |
| Windows | 便携版 zip（解压即用） | 程序目录带一个空的 `portable` 文件（或 `data` 目录），数据存到程序目录下的 `data/`；没有它时数据放在 `%LOCALAPPDATA%\Notelet`。安装包 v0.1 不做 |
| macOS | `.app` 打包为 `.dmg`，附到 GitHub Release | Developer ID 签名与公证需要 Apple Developer Program（不上 App Store 也要）。v0.1 先发 ad-hoc 签名版：用户首次打开被拦后，到「系统设置 → 隐私与安全性」点「仍要打开」（macOS 15 起右键「打开」不再能绕过），发布说明里写明 |

CI 用 GitHub Actions：Windows 与 macOS 上跑 fmt、clippy、test，两端都必须通过；推 `v*` tag 时由 `.github/workflows/release.yml` 构建 Windows 便携 zip（`scripts/package-windows.ps1`）与 macOS dmg（`scripts/bundle-macos.sh`），附校验值，两端分开发布、互不等待：Windows 建成 `vX.Y.Z` 的草稿 Release，macOS（ad-hoc 签名期间）建成 `vX.Y.Z-macos` 的草稿预发布，检查后各自手动发布。macOS 预发布发布后，`yanye321/homebrew-tap` 的定时 workflow（每天一次，也可手动触发）读到它，自动更新 cask 的版本与 sha256，不需要在本仓库配 token。分开是因为 GitHub 的 macOS arm64 runner 常因容量不足排不上队，不能让它挡住 Windows 版；有了 Developer ID 签名后再考虑合回一个 Release。本地用 `cargo run` 与 `cargo build --release`；macOS 用 `scripts/bundle-macos.sh` 打包 `.app` 与 `.dmg`，设了 `NOTELET_SIGN_IDENTITY`（Developer ID 证书）时正式签名，再设 `NOTELET_NOTARY_PROFILE` 时公证，都不设时 ad-hoc 签名。

## 3. 平台代码约定

- 平台特化代码用 `#[cfg(target_os = "windows")]` / `#[cfg(target_os = "macos")]` 隔离，放在独立模块，不散落在业务逻辑里。
- 新增能力两端同步实现；暂时只做一端的，显式标注 TODO 并写明原因。
- 不引入只在一端存在、且另一端没有替代的依赖。

## 4. 两端一致的行为

以下行为在两个平台上必须一致：

- 快捷键语义一致，修饰键按平台习惯映射（macOS 用 ⌘ / ⌥，Windows 用 Ctrl / Alt）。
- 草稿与会话文件格式一致，草稿正文换行符统一为 `\n`，路径按平台规则存储。
- 打开的文件保留原换行符（LF / CRLF），保存时还原。
- 单实例：再次启动时唤起已有窗口，把要打开的文件交给它；目前是单窗口。
- 文件拖入窗口即新建标签。
- 资源管理器右键菜单「用 Notelet 打开」只在 Windows 上有。
- 文件关联：Windows 在设置页按扩展名勾选与撤销，「设为默认」要在 Windows 设置里确认；macOS 由 Info.plist 声明，Notelet 出现在 Finder 的「打开方式」里，设成默认用「显示简介 → 打开方式 → 全部更改」。从 Finder 打开文件由系统发打开事件，不经命令行。
- 关闭窗口：询问 / 隐藏到托盘 / 直接退出。macOS 上没有托盘图标，第二项是「保留在程序坞」：隐藏应用，点程序坞图标、⌘Tab 或再次启动恢复窗口；⌘Q 退出。
- 任何方式退出（菜单、托盘、macOS 程序坞菜单、注销关机）都先把草稿写盘。

## 5. 验收

每个里程碑结束前，在 Windows x64 与 macOS Apple Silicon 上各做一次：冷启动、空闲内存、最小化后 CPU、中文输入法、10 MB 文本、多光标操作。测量口径见[路线图](./roadmap.md)第 3 节，数据记录在发布说明中。
