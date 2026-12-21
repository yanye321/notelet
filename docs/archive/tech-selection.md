# 技术选型

> 归档文档：记录项目早期（v0.1 之前）的技术选型与实测数据，不再随版本更新。需要重新评估 GPUI 后端、升级 gpui-kit 或排查性能退化时再参考。

## 1. 候选路线

| 维度 | Go + Viva | Rust + GPUI Kit |
| --- | --- | --- |
| 项目状态 | v0.7.1，Apache-2.0 | gpui-kit 1.0.0（2026-12-14），Apache-2.0；由 gpui-base + gpui-component（+ gpui-shell）组成，底层是 Zed 的 GPUI（gpui 0.3.0） |
| 渲染 | macOS Metal、Windows Direct3D 11、Linux Vulkan，无 GPU 时 CPU 回退 | GPUI：Metal / Direct3D 11；可选 `gpui-pre`（官方 GPUI）与 `gpui-fast`（Longbridge 的优化分支）两个后端，见第 3 节 |
| 空闲策略 | 事件驱动：空闲不跑帧循环、无定时器、无轮询 | 按需绘制；窗口隐藏后的 CPU 需实测 |
| 包体 | hello world 约 6 MiB | 待实测；语法库与内置资源会增加体积 |
| 代码编辑器组件 | 没有现成组件；多光标、选区、撤销、输入法需自研 | 内置 Editor：Rope 存储、tree-sitter 高亮、行号、折叠、多光标、列选择、查找替换、装饰、并排 Diff 示例；选区接口用 UTF-8 字节偏移 |
| Markdown 渲染 | 有 markdown 包，能力待核实 | 内置 TextView：Markdown / 简单 HTML、表格、代码块、可选择复制 |
| 中文输入法 | 官方宣称支持在光标处组合 | 需实测 |
| 工程配套 | headless UI 测试、热重载、打包、签名更新 | cargo 生态；headless UI 集成测试（`test-support`） |
| 主要风险 | 自研编辑器控件工作量大，细节质量难保证 | 1.0 刚发布，0.x 阶段 3 个月发了 20 个版本，API 仍可能频繁变动，需锁定版本 |

## 2. 结论

**采用 Rust + GPUI Kit。**

决定性的理由：这个产品最难、最影响手感的部分——多光标编辑、列选择、增量高亮、搜索替换、输入法、Markdown 渲染——GPUI Kit 已经提供。Go + Viva 能换来更小的内存和更快的编译，但代价是从零实现整个编辑器控件，而且极易在细节上做得不如人意。

对冲方式：

- 内核 `notelet-core` 不依赖任何 UI 框架，编辑器与 Markdown 预览经 `notelet-shell` 适配层隔离（见[架构设计](../architecture.md)）。
- 这层隔离只在 **Rust UI 框架之间**有效：换成另一个 Rust UI 框架时 core 不动；换成 Go 等其它语言时 core 需要重写。

## 3. GPUI 后端

gpui-kit 通过 feature 选择 GPUI 后端，应用代码的导入路径不变：

| feature | 后端 | 说明 |
| --- | --- | --- |
| `gpui-pre`（默认） | gpui 0.3.0 | Zed 官方发布的独立 GPUI |
| `gpui-fast` | gpui-fast 0.1.x | Longbridge 维护的分支，带渲染与布局优化 |

性能是本项目的首要指标，M0 两个后端都跑了一遍验证门。

**结论（Windows，2026-12-18）：选用 `gpui-pre`**，数据见 [M0 验证报告](./m0-report.md)：

- gpui-fast 的冷启动（约 100 ms 对 250 ms）和空闲 CPU 更好，但 0.1.23 在 Windows 上输入后不刷新，要拖动窗口才显示，属于红线问题，暂不可用。
- gpui-pre 输入流畅，冷启动在通过线内。它的 Windows 后端原本空闲时也每个刷新周期唤醒一次，已在 `vendor/gpui_platform_windows` 打补丁改为按需出帧（见 `vendor/README.md`）。

**两者的关系**：都是 GPUI 的实现，gpui-kit 通过 feature 在两者之间切换，应用代码不变。gpui-pre 是 Zed 官方 GPUI 发布到 crates.io 的快照，Zed 自己在用，最成熟。gpui-fast 是 Longbridge 从 GPUI 分出的分支，改了渲染与布局（保留式渲染），Windows 上改为按需出帧，2026-10 才首发，版本 0.1.x。

**切回 gpui-fast 的条件**，三条同时满足才切，不因 issue 关闭就切：

1. 修复已随 gpui-fast 新版本发布，不只是合进主分支（[gpui-kit#4880](https://github.com/longbridge/gpui-kit/issues/4880)）。
2. Windows 与 macOS 都重跑 M0 验证门；输入法与普通打字必须人工确认，自动截图不可信（见 [M0 验证报告](./m0-report.md)第 6 节）。
3. macOS 上空闲 CPU 不比 gpui-pre 差。上游 [gpui-kit#4754](https://github.com/longbridge/gpui-kit/issues/4754)：macOS 上 gpui-fast 的空闲窗口仍按刷新率出帧，约 1.5–2 % CPU，gpui-pre 约 0.1 %。

切回的收益在 Windows：冷启动首帧约 100 ms 对 250 ms，空闲不再按刷新率唤醒。后者已经给 gpui-pre 打补丁解决，所以不急于切回。切换只需改 `crates/app/Cargo.toml` 的默认 feature 并重跑性能基线；每次升级 gpui-kit 时顺带用 gpui-fast 测一遍。

`gpui-fast` 保留为 `notelet-app` 的 feature，上游修复后重测。macOS 数据待补。feature 是叠加的：依赖图里任何一处开了 `gpui-pre`，它都会被编译进来；用 gpui-fast 对比时要确认依赖图里只剩一个后端（`cargo tree -i gpui -p notelet-app --no-default-features --features gpui-fast` 应报告找不到 `gpui` 包）。
## 4. 接入方式

- **只直接依赖 `gpui-kit`**，不在 `Cargo.toml` 里单独列 gpui、gpui-base、gpui-component。
- **钉版**：根 `Cargo.toml` 用 `gpui-kit = "=x.y.z"` 精确钉版。gpui-kit 对 gpui-base、gpui-component、gpui-fast 用的是 `^` 范围依赖，`=` 管不住它们，所以传递依赖由提交进仓库的 `Cargo.lock` 锁定，CI 一律带 `--locked`。升级只在专门的提交里做：一起更新 `gpui-kit` 版本与 `Cargo.lock`，然后重跑性能基线。`vendor/` 下的补丁 crate 钉在原版本号上，升级时要么把补丁移植到新版本，要么确认上游已修复后删掉。
- **关闭默认 feature**：gpui-kit 默认开启 `x11`、`web-threads`，与「不支持 Linux」冲突，也会增加体积。使用 `default-features = false`，显式开启：
  - 后端：`gpui-pre` 或 `gpui-fast`（二选一，见第 3 节）；
  - `component`；`assets`（内置图标与字体，体积需实测，必要时只取用到的部分）；
  - 语法高亮，对应需求中的 12 种语言：`tree-sitter-go`、`tree-sitter-python`、`tree-sitter-javascript`、`tree-sitter-typescript`、`tree-sitter-yaml`、`tree-sitter-toml`、`tree-sitter-sql`、`tree-sitter-bash`、`tree-sitter-markdown`、`tree-sitter-markdown-inline`、`tree-sitter-html`、`tree-sitter-css`、`tree-sitter-java`、`tree-sitter-rust`。JSON 随 `tree-sitter` 基础 feature 自带。
- **release profile**：`opt-level = 3`、`panic = "abort"`。M0 对比了 `3`、`"s"`、`"z"`：冷启动相同，`3` 的大文本绘制耗时约为 `"z"` 的一半。`panic = "abort"` 去掉 unwind 清理代码，exe 小约 8.7 MB。包体构成见 [M0 验证报告](./m0-report.md)第 9 节，分包调 `opt-level` 放到 M4。

## 5. 退路

M0 验证门（见[路线图](../roadmap.md)）不通过时，按下面的顺序处理，前一步解决不了再走下一步：

1. **换后端**：在 `gpui-pre` 与 `gpui-fast` 之间切换，重测。
2. **修上游**：向 gpui-kit / GPUI 提 issue；能定位的问题自己打补丁，用 `[patch]` 指向自己的分支，同时提 PR，合并后去掉补丁。
3. **降级需求**：例如大文件降级为「大文件模式」，或把对应能力推迟到后续版本，并在需求文档中记录。
4. **重新立项**：以上都不行，且命中下列任一条，才考虑换框架：
   - 空闲内存 > 150 MB，或冷启动 > 800 ms——「忘了关也不碍事」不成立；
   - 中文输入法在编辑器中无法正常组合输入；
   - 窗口最小化后 CPU 持续不为零；
   - 10 MB 文本滚动明显卡顿，且大文件模式也无法缓解。

   换框架的候选是 Go + Viva，代价必须写清楚：编辑器控件（多光标、选区、撤销、输入法）全部自研；`notelet-core` 是 Rust，需要用 Go 重写。

## 6. 配套依赖

| 领域 | 选择 | 说明 |
| --- | --- | --- |
| JSON 格式化 / 压缩 | 自写 token 级格式化器 | 只改空白，不经过 `serde_json::Value`：`Value` 会打乱 key 顺序、改写数字（`1.10` → `1.1`、大数丢精度）、静默丢弃重复 key，格式化工具不能改用户的数据 |
| JSON 校验 | `serde_json` | 只用来校验和取报错行列 |
| JWT 解码 | `base64` + `serde_json` | 只解码不验证，不引入 `jsonwebtoken`（会带进加密库） |
| URL / Base64 / HTML 实体 | `percent-encoding`、`base64`、`html-escape` | |
| 时间戳 | `chrono` | 本地时区与 UTC 同时显示；时钟由调用方注入，便于测试 |
| UUID / 随机串 | `uuid`（`v4`、`v7`）、`rand` | 随机源由调用方注入，便于测试 |
| 哈希（v0.2） | `sha2`、`md-5`、`sha1` | |
| Diff | `similar` | 行级差异与统一格式补丁 |
| 正则 | `regex` | 与编辑器共用 |
| 系统语言 | `sys-locale` | 只在启动时读一次 |
| 文件编码 | v0.5 起用 `encoding_rs` 支持 UTF-8 / UTF-16 / GBK / Big5 / Shift_JIS / Windows-1252 | 自动判断只在 UTF-8、UTF-16 BOM 与 GBK 之间选，其余由用户手动指定；解码遇到非法序列时报错，不用替换字符糊弄；保存时表示不了的字符拒绝写入 |
| Markdown | GPUI Kit TextView | 不引入 WebView |
| 持久化 | `serde` + `serde_json`；原子写（写临时文件后重命名） | 见 `notelet-core::fileio` |
| 打包 | Windows 便携 zip（安装包以后再做）；macOS `.app` 签名公证后打 `.dmg` | 见[平台支持策略](../platforms.md) |
| CI | GitHub Actions：Windows 与 macOS 上跑 fmt、clippy、test，两端都必须通过 | 工具链版本与 `rust-toolchain.toml` 一致 |

## 7. 排除的路线

- **Tauri / Wails**：开发最快，但依赖系统 WebView，冷启动与内存都上一个量级，「忘了关也不碍事」要打折扣。
- **Electron**：直接排除。
- **Fyne / Gio**：能做得极小，但要么默认外观一般，要么过于底层，「不丑」的成本很高。
- **Avalonia + AvaloniaEdit**：.NET 运行时体积大。
- **Qt / Scintilla**：体积和许可对开源小工具不友好。
