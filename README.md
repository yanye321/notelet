# Notelet

**用 Rust 写的轻量多标签记事本：打开就能用，界面现代、干净。** 原生 GPU 绘制，不用 WebView；关掉不丢草稿，粘贴、处理、看一眼、关掉。没有工作区，没有文件树。

简体中文 | [English](./README.en.md)

<img alt="Rust" src="https://img.shields.io/badge/Rust-100%25-b7410e?style=flat-square&logo=rust&logoColor=white" /> <img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-6e56cf?style=flat-square" /> <img alt="No WebView" src="https://img.shields.io/badge/WebView-none-2ea44f?style=flat-square" /> <img alt="Windows" src="https://img.shields.io/badge/Windows-priority-0078d4?style=flat-square&logo=windows&logoColor=white" /> <img alt="macOS" src="https://img.shields.io/badge/macOS-CI%20build-000000?style=flat-square&logo=apple&logoColor=white" /> <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" />

> 状态：最新发布 v0.9，以 Windows 为主要测试平台；macOS 版由 CI 打包，尚未在真机上完整验证。

## 下载

到 [Releases](https://github.com/yanye321/notelet/releases) 下载：

- **Windows（x64）**：`Notelet-<版本>-windows-x64.zip`，解压后运行 `Notelet.exe`。这是便携版：草稿、会话和设置都存在程序目录下的 `data/`，整个目录可以拷走；删掉 `portable` 文件后改存到 `%LOCALAPPDATA%\Notelet`。程序暂未签名，首次运行时 SmartScreen 若提示「Windows 已保护你的电脑」，点「更多信息 → 仍要运行」。
- **macOS（Apple Silicon）**：推荐用 Homebrew 安装，会自动去掉隔离标记，首次打开不会被拦：

  ```bash
  brew tap yanye321/tap
  brew trust yanye321/tap   # 新版 Homebrew 要先信任第三方 tap
  brew install --cask notelet
  ```

  升级用 `brew upgrade --cask notelet`。也可以手动下载预发布「Notelet <版本> (macOS)」里的 `Notelet-<版本>-macos-arm64.dmg`，把 Notelet 拖进「应用程序」。暂未用 Developer ID 签名与公证，手动安装首次打开会被拦下：到「系统设置 → 隐私与安全性」，在下方点「仍要打开」。

每个文件都附有 `.sha256` 校验值。

## 为什么做它

多数人用 Notepad++ 这类记事本，只是临时粘贴一段文本、改几行、看一眼：配置文件、SQL、URL 和脚本片段、AI 的临时会话内容。这类文本近期会反复查看、反复修改，但还没重要到要归档进知识库，更不值得为它打开 VS Code 这样的 IDE，等它启动、占几百兆内存。

可现有的轻量记事本界面偏旧，界面更现代的编辑器又大多基于 WebView 或浏览器内核，体积和内存都不轻。Notelet 想两边都要：**像传统记事本一样轻、一样快，同时有现代编辑器的美观**。所以只保留临时编辑用得到的功能（多标签、语法高亮、多光标、查找替换、文本处理、Markdown 预览），不做项目、文件树、插件和终端，把精力放在启动速度、内存占用，以及界面与交互的质量上。

**存放内容**：配置文件片段（JSON、YAML 等）、SQL 命令行语句、URL / 脚本片段、AI 临时会话内容。

**流转规则**：稳定后 → 移入知识库；过期无用 → 直接删除。Notelet 只管中间这一段「暂存」。

Notelet 的目标可以概括成一句话：**打开不用等，关掉不可惜，忘了关也不碍事。**

- **点开即可输入**：不选项目、不命名文件、没有启动页。
- **常驻几乎零负担**：空闲时不占 CPU，内存小到可以一直开着。
- **草稿自动保存**：重开时标签、内容、光标和滚动位置都在。

## 核心能力

| 能力 | 说明 |
| --- | --- |
| 多标签草稿 | 标签就是草稿，不绑定文件；重启后完整恢复 |
| 文本处理工具箱 | JSON 格式化、JSON / YAML / TOML / CSV 互转、JWT 解码、文本对比、URL / Base64、时间与时间戳、MD5 / SHA 哈希、去重排序……处理后保持选区，可以连续处理；只看不改的结果（时间戳换算、哈希、字数）显示在可选中、可复制的浮窗里 |
| 编辑核心 | 语法高亮优先覆盖配置文件（JSON、YAML、TOML、INI / conf 等）、脚本语言（Python、Shell、JavaScript 等）、SQL、Markdown；多光标、列选择；查找替换支持扩展转义（`\n`、`\t`、`\xHH`……）与正则，高亮全部匹配，全部替换一步撤销，`Ctrl+Shift+F` 可在所有已打开的标签里查找；注释、移动 / 复制 / 删除行、括号匹配等键位与 VS Code 一致，快捷键可在设置里改 |
| Markdown 预览 | 分屏或切换预览，原生渲染，不嵌入 WebView；随编辑区缩放；v0.4 起支持本地图片（相对路径按文件所在目录解析）与网络图片（默认关闭，缓存可自动清理）、`$…$` 数学公式与 Mermaid 流程图 / 时序图 |
| 文件 | 自动识别 UTF-8、UTF-16、GBK 编码，状态栏可切换编码或按所选编码重新打开，保存时按原编码写回；文件被其他程序改过时自动重新载入或询问，不用定时器 |
| 历史与收藏 | 打开过的文件与关闭了的草稿集中在一页，常用文件可以加入收藏，可筛选、搜索、多选后批量打开或删除 |
| 外观 | 四套配色（各有亮暗两版）、八个预设强调色、窗口材质（Windows 11 的 Mica、macOS 与 Windows 的磨砂） |
| 随手可用 | 单实例，再次启动唤起已有窗口；关窗可隐藏到托盘；小窗模式把窗口缩成置顶便签 |
| 轻量 | 单个原生程序，无 WebView，无额外运行时；空闲时 CPU 为 0 |

## 技术栈

- **Rust + [GPUI Kit](https://gpui-kit.com/)**：Rust 原生 UI 框架，由 GPU 直接绘制，不加载浏览器内核。
- **内核与外壳分离**：文本处理、会话、设置和文件 IO 位于不依赖 UI 框架的 `notelet-core`，可以单独测试；UI 层可整体替换。
- **平台**：Windows 为主要测试平台，同时提供 macOS 构建。
- **语言**：界面提供简体中文与 English，默认跟随系统语言。

## 仓库结构

```text
crates/
  core/      # 内核：文本处理算子、会话模型、设置、文件 IO、中英文词条（不依赖 UI）
  shell/     # gpui-kit 适配层：编辑器控件与 Markdown 预览，业务代码只经这里使用这两个控件
  app/       # 应用外壳：窗口、标签栏、菜单、命令面板、设置页、托盘、小窗、启动流程
vendor/      # 打了空闲唤醒补丁的 gpui Windows 平台层
assets/      # 品牌源文件与导出的图标
scripts/     # 验证脚本（空闲唤醒、性能基线）与 macOS 打包脚本
docs/        # 需求、架构、路线图、国际化与平台策略（早期选型与实测在 archive/）
```

## 开发

需要 Rust 工具链（版本见 `rust-toolchain.toml`）。

```bash
cargo run -p notelet-app                       # 运行
cargo fmt                                      # 格式化
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
scripts/bundle-macos.sh                        # macOS：打包 .app 与 .dmg（target/bundle/）
```

编码约定见 [AGENTS.md](./AGENTS.md)，它是所有编码工具（包括 AI）的单一规则来源。

## 文档

- [需求梳理](./docs/requirements.md)
- [技术选型（归档）](./docs/archive/tech-selection.md)
- [架构设计](./docs/architecture.md)
- [路线图与验证门](./docs/roadmap.md)
- [国际化策略](./docs/i18n.md)
- [平台支持策略](./docs/platforms.md)
- [更新记录](./CHANGELOG.md)
- [第三方声明](./THIRD-PARTY-NOTICES.md)

## 许可证

[Apache-2.0](./LICENSE)
