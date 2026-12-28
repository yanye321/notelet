# AGENTS.md

> 本文件是本项目 AI 编码工具的**单一真相源**。其它工具入口若存在，只应引用本文件，不要重复维护规则。

Notelet 是「片段暂存区」，对标 Notepad、Notepad++ 这类多标签轻量记事本：存放近期会反复查看、编辑的配置、SQL、URL / 脚本片段和 AI 临时会话内容；稳定后移入知识库，过期直接删除。粘贴、处理、看一眼、关掉。没有工作区，没有文件树。

## 工作方式

- 默认用中文沟通；代码标识符、命令和模型名保持原文。注释与文档以中文为主。
- 规则冲突时以本文件为准；本文件没写的，按 `docs/` 里的需求、架构与路线图执行。

## 产品红线

- **打开不用等，关掉不可惜，忘了关也不碍事**：点开即可输入；空闲时 CPU ≈ 0、内存尽量小。任何会让启动变慢或后台空转的改动都要先说明理由。
- **没有工作区**：不引入项目、文件夹、文件树、会话工作区之类的概念。标签就是草稿。
- **草稿是第一等公民**：内容、光标和滚动位置在重启后必须恢复；保存为文件只是附加能力。
- **不做**：LSP、代码补全、终端、Git、插件系统、远程编辑、云同步、遥测。
- **不引入 WebView**：gpui-wry、wry 和系统 WebView 控件都不用。Markdown 预览必须原生渲染。

## 快速原则

- **内核 / 外壳分离**：`notelet-core` 不依赖 gpui 或任何 UI 库；UI 只做事件转发和绘制。依赖方向只能是 `app → shell → core`。
- **编辑器控件是外购件**：编辑器（Editor）与 Markdown 预览（TextView）只能通过 `notelet-shell` 的适配器使用，业务代码不直接依赖其内部类型；`app` 可以直接用 gpui-kit 的窗口、菜单、按钮等通用组件。适配器先写成具体类型，不预先抽 trait。
- **文本操作可链式**：每个算子输入选中的文本，输出替换文本与新选区（或插入 / 展示 / 新标签）；处理后重新选中结果，撤销栈合并为一步。算子是纯函数，时间与随机数由调用方注入。
- **仅支持 Windows + macOS**：不要新增 Linux 代码、依赖、构建产物或文档承诺。
- **中英文同步**：任何用户可见文案必须同时补齐 `zh-CN` 与 `en-US` 词条，不允许只写一种语言。
- **尊重 dirty worktree**：不要回滚或覆盖非本轮改动；需要动到已修改文件时先读清楚。提交时只 `git add` 本轮改过的路径，不用 `git add -A`；设计过程稿放 `.kiro/creative-design/`，不进版本库。
- **提交与分支策略**：直接在 `main` 上提交并推送到 GitHub 的 `origin`，不新建工作分支；提交信息用单行 Conventional Commits（`feat:`、`fix:`、`refactor:`、`docs:`、`ci:`、`chore:`）。推送前本地跑完「完成定义」里的检查，CI 失败要先修。
- 不做超出当前需求的抽象、兼容垫片或提前优化；遇到真实复杂度再抽象。

## 技术栈

| 维度 | 选型 |
| --- | --- |
| 语言 | Rust，2024 edition |
| UI | GPUI Kit 1.x（gpui-base + gpui-component）：Rust 原生、GPU 绘制、无 WebView；GPUI 后端用 `gpui-pre`（M0 选定；`gpui-fast` 因 Windows 上输入后不刷新暂不可用） |
| 持久化 | `session.json`（元数据）+ `drafts/<id>.txt`（正文），原子写（`notelet-core::fileio`） |
| 构建 | cargo workspace，`resolver = "3"` |
| 质量 | rustfmt、clippy、cargo test |

## 目录约定

```text
crates/
  core/              # 内核：不依赖任何 UI 框架
    src/textops/     # 文本处理算子：纯函数，可链式
    src/session.rs   # 标签 / 草稿 / 会话模型
    src/settings.rs  # 设置模型
    src/fileio.rs    # 原子写与文件读取
    src/i18n.rs      # 词条加载与查找
    locales/         # zh-CN.json、en-US.json，键集合必须一致
    src/editing.rs   # IDE 行命令：纯函数
    src/instance.rs  # 单实例：本机端口 + 令牌
    src/store.rs     # 数据目录：会话、草稿、设置、实例锁
  shell/             # gpui-kit 适配层：编辑器控件、Markdown 预览、补充的语法（languages.rs，INI 与 XML）。业务只经这里使用这两个控件
  app/               # 应用外壳：启动流程、键位表（keymap.rs）、托盘（tray.rs）、窗口操作（window_ops.rs）、资源管理器右键菜单（explorer_menu.rs）、文件关联（file_assoc.rs）
    src/workbench/   # 主视图：标题栏与标签、工具栏、状态信息、菜单、命令面板、设置页、对比、预览、小窗、关闭询问
vendor/              # 打了补丁的上游 crate，经 [patch.crates-io] 使用：gpui_platform_windows（空闲时不出帧）、gpui-base（不换行时不逐行建换行记录）；升级 gpui-kit 时要把补丁重新应用到新版本，说明见 vendor/README.md
scripts/             # 验证脚本：idle-wakeups.ps1（空闲唤醒）、m0-*.ps1（M0 基线）；打包脚本：bundle-macos.sh（.app 与 .dmg）
.github/workflows/   # GitHub Actions CI
docs/                # 需求、架构、路线图、国际化、平台策略；archive/ 是早期选型与 M0 实测，不再更新
assets/
  brand/             # 品牌源文件：SVG 母版与生成脚本 build.py（规格见其中的 README.md）
  icons/             # build.py 导出的 ico / icns / png，不手改；Windows 图标由 crates/app/build.rs 编进 exe
```

## 常用命令

```bash
cargo run -p notelet-app
cargo fmt
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
pwsh -File scripts/idle-wakeups.ps1 -Exe target/release/notelet.exe   # 改了渲染、动画、定时器后复测空闲唤醒
scripts/bundle-macos.sh                                               # macOS：打包 target/bundle/Notelet.app 与 .dmg
```

测试与性能脚本用环境变量 `NOTELET_DATA_DIR` 隔离数据目录，不要碰用户自己的草稿。

## 当前阶段：v0.9

v0.1 到 v0.9（含 v0.3.1）已发布（Windows 便携 zip；macOS dmg 由 CI 打包，暂为 ad-hoc 签名，macOS 真机适配推迟）。v0.6 做了收藏、JWT 解码、CSV 与 JSON 互转；v0.7 做了大文件内存（vendor `gpui-base`，不换行时不建逐行记录，已提上游 PR #5012）；v0.8 做了工具结果浮窗、括号自动配对统一规则、智能 Home，v0.9 做了代码配色、自定义工具栏、文件未保存修改每个文件一份，条目见 `docs/roadmap.md` 第 2.5–2.8 节。发布包预算 20 MB，加大依赖前先估体积。发布流程：改根 `Cargo.toml` 的版本号、把 `CHANGELOG.md` 的 `[Unreleased]` 改成版本段，打 `v*` tag 推送，`release.yml` 先建 Windows 的草稿 Release，macOS 的 dmg 构建完再追加进同一个草稿（macOS runner 排队只拖慢 dmg），确认草稿里有 dmg 后手动发布；发布后 `yanye321/homebrew-tap` 每天从该 Release 同步 cask（要立刻同步就在该仓库 Actions 页手动触发 Update cask）。
## Rust 约定

- 依赖版本只写主版本号，如 `"2"`；确需收窄时最多写到 minor。例外：`gpui-kit` 必须在根 `Cargo.toml` 用 `=` 精确钉版，且 `default-features = false`；不单独依赖 gpui、gpui-base、gpui-component、gpui-fast，它们由提交进仓库的 `Cargo.lock` 锁定。升级只在专门的提交中做（一起更新版本与 `Cargo.lock`），升级后重跑性能基线，并顺带用 `gpui-fast` 测一遍；切回 `gpui-fast` 的条件见 `docs/archive/tech-selection.md` 第 3 节。
- 错误处理用 `thiserror` 定义可恢复的错误类型。渲染与事件回调里不得 `panic!`、不得 `unwrap()`；可失败的路径返回 `Result` 并记录日志。
- 平台代码用 `#[cfg(target_os = "macos")]` / `#[cfg(target_os = "windows")]` 隔离；新增能力两端同步实现，或显式标注 TODO。
- 非显然函数上方写 `///` 文档注释；函数体内只解释隐藏约束、反直觉行为或规避原因，不写历史残留注释。
- 优先早返回，避免把主流程包进嵌套 `if`；变量声明、副作用、不同语义阶段和 `return` 前用空行分组。
- 用户可见文案一律走 `notelet-core::i18n`，不允许在代码里硬编码中文或英文字符串。算子的 `label_key` 必须在两份词条里同时存在，有测试保证。
- 已发布的草稿或设置格式变更必须保留向后兼容：新增字段加 `#[serde(default)]`，不直接覆盖已发布的数据契约。v0.1 发布前不需要兼容：会话、草稿、设置格式变了直接改，不写迁移代码，旧数据删掉重建。

## 完成定义

- `cargo fmt`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --locked --workspace` 全部通过。
- 新增的用户可见文案同时包含 `zh-CN` 与 `en-US`。
- Windows 与 macOS 两端都已考虑；暂时只做一端的要显式标注 TODO。
- 改 UI 后必须实际操作验证主路径与边界，不只靠类型检查。
