# M0 技术验证报告（Windows）

macOS 部分待补，统一在 Windows 之后处理。

## 1. 环境

| 项目 | 值 |
| --- | --- |
| 日期 | 2026-12-18 |
| 系统 | Windows 11 专业版 |
| CPU / GPU | AMD Ryzen 7 8745H（16 线程）/ Radeon 780M |
| 显示器 | 2560×1440，100 Hz |
| 工具链 | Rust 1.100.1 |
| 依赖 | gpui-kit 1.0.0；`gpui-pre` = gpui 0.3.0，`gpui-fast` = gpui-fast 0.1.23 |
| 构建 | release，`lto = "thin"`、`codegen-units = 1`、`strip = true`；对比时 `opt-level` 见第 4 节 |

测量脚本：`scripts/m0-data.ps1` 生成样例，`scripts/m0-bench.ps1` 测量，`scripts/m0-shot.ps1` 截图，`scripts/m0-ime.ps1` 检查输入法组合时的出帧。口径见[路线图](./roadmap.md)第 3 节。

样例文件：

| 文件 | 大小 | 行数 |
| --- | --- | --- |
| `log-10mb.log` 多行日志 | 10 MB | 9.7 万 |
| `json-min-10mb.json` 单行压缩 JSON | 10 MB | 1 |
| `json-pretty.json` 同一份 JSON 格式化后 | 17.7 MB | 132 万 |

## 2. 两个后端对比（`opt-level = "z"`）

| 项目 | gpui-pre | gpui-fast | 通过线 |
| --- | --- | --- | --- |
| 二进制大小 | 36.2 MB | 37.9 MB | — |
| 压缩后（zip，估算安装包） | 8.1 MB | ≈ 8 MB | < 20 MB |
| 冷启动首帧（10 次中位数） | 245 ms | **104 ms** | < 300 ms |
| 冷启动进程总耗时（含退出） | 300 ms | 164 ms | — |
| 空闲专用工作集（1 个空标签） | 22.8 MB | 23.0 MB | < 60 MB |
| 空闲 CPU：激活 | 0.029 % | **0.003 %** | ≈ 0 |
| 空闲 CPU：最小化 | 0.046 % | **0.003 %** | ≈ 0 |
| 空闲 CPU：可见但失焦 | 0.026 % | **0 %** | ≈ 0 |
| 10 MB 日志：打开（首帧） | 302 ms | 168 ms | — |
| 10 MB 日志：每帧绘制 | 0.96 ms | 1.22 ms | < 20 ms（≥ 50 fps） |
| 10 MB 日志：内存 | 48.7 MB | 51.1 MB | — |
| 10 MB 单行 JSON：打开 | 357 ms | 244 ms | 不卡死 |
| 10 MB 单行 JSON：每帧绘制 | 9.48 ms | 10.11 ms | < 20 ms |
| 10 MB 单行 JSON：内存 | 488 MB | 481 MB | — |
| 132 万行 JSON：打开 | 613 ms | 486 ms | — |
| 132 万行 JSON：每帧绘制 | 0.45 ms | 0.43 ms | < 20 ms |
| 132 万行 JSON：内存 | 636 MB | 640 MB | — |

说明：

- CPU 百分比占全部 16 个线程，0.03 % 约等于单核的 0.5 %。
- 「每帧绘制」是滚动一步后直接调用 `Window::draw` 的平均 CPU 耗时（布局 + 绘制），不含 GPU 提交，不受帧率限制影响，两个后端可以直接比较。
- 按平台节奏的滚动帧率（`scroll-fps`）没有可比数据：脚本启动的窗口拿不到前台，gpui-pre 被非激活限速在 30 fps；gpui-fast 按需出帧，测速用的「下一帧回调链」在首帧后不再触发。真实滚动手感需要人工确认（见第 6 节）。

## 3. 结论：选用 gpui-pre

最初按第 2 节的数据选了 gpui-fast，人工试用后改回 gpui-pre：

- **gpui-fast 输入后不刷新**（详见第 6 节）：在编辑器里打字，内容不显示，拖动窗口后才一次性刷出来。这是红线问题，gpui-fast 0.1.23 不可用。
- **gpui-pre 输入流畅**，人工确认中文输入法与 `Alt` 多光标快捷键正常。
- **gpui-pre 的代价**：
  - 冷启动首帧约 250 ms（gpui-fast 约 100 ms），仍在 300 ms 通过线内。
  - Windows 后端有一个 `VSyncProvider` 线程，每个刷新周期调用 `DwmFlush` 并对所有窗口发 `RedrawWindow`，空闲时也不停，100 Hz 显示器上每秒唤醒约 100 次。窗口没有变化时不重绘，所以实测 CPU 很低：`opt-level = 3` 时激活 / 最小化 / 失焦分别为 0.003 % / 0 % / 0.003 %，已到测量精度（Windows 的 CPU 时间按约 15.6 ms 计数，30 秒采样下一个计数约为 0.003 %）。`opt-level = "z"` 时测得约 0.03 %。这与「空闲时没有轮询」的要求不完全一致，M2 之后已打补丁解决，见第 7 节。
- gpui-fast 保留为 feature，上游修复后重测。

gpui-pre，`opt-level = 3` 的完整数据：

| 项目 | 结果 |
| --- | --- |
| 二进制大小 | 43.8 MB |
| 冷启动首帧 / 进程总耗时 | 255 ms / 312 ms |
| 空闲专用工作集 | 28.5 MB |
| 空闲 CPU：激活 / 最小化 / 失焦 | 0.003 % / 0 % / 0.003 % |
| 10 MB 日志：打开 / 每帧绘制 / 内存 | 322 ms / 0.46 ms / 48.5 MB |
| 10 MB 单行 JSON：打开 / 每帧绘制 / 内存 | 496 ms / 5.98 ms / 488 MB |
| 132 万行 JSON：打开 / 每帧绘制 / 内存 | 470 ms / 0.27 ms / 636 MB |
## 4. `opt-level` 对比（在 gpui-fast 上测得）

| 项目 | `3` | `"s"` | `"z"` |
| --- | --- | --- | --- |
| 二进制大小 | 46.9 MB | 40.0 MB | 37.9 MB |
| 压缩后（zip） | 12.1 MB | 9.5 MB | 8.6 MB |
| 冷启动首帧 | 102 ms | 105 ms | 103 ms |
| 10 MB 日志：打开 / 每帧绘制 | 151 ms / 0.51 ms | 158 ms / 0.70 ms | 162 ms / 1.18 ms |
| 10 MB 单行 JSON：打开 / 每帧绘制 | 188 ms / 6.09 ms | 219 ms / 7.54 ms | 238 ms / 10.08 ms |
| 132 万行 JSON：打开 / 每帧绘制 | 332 ms / 0.24 ms | 359 ms / 0.33 ms | 495 ms / 0.44 ms |

**选用 `opt-level = 3`**：冷启动三者一样；大文本的打开与绘制耗时 `3` 最好，单行 10 MB 的每帧绘制从 10 ms 降到 6 ms，120 Hz 屏也够用。代价是压缩后包体多 3.5 MB，仍在 20 MB 预算内。换回 gpui-pre 后 `3` 的绘制耗时与之相当（见第 3 节）。

## 5. 其它验证项

| 项目 | 结果 | 说明 |
| --- | --- | --- |
| 程序化替换与撤销（单选区） | 通过 | 替换后重新选中结果，一次撤销恢复原文；见 `notelet-shell` 的测试 |
| 程序化替换与撤销（多选区） | 不完全通过 | gpui-kit 1.0 的多范围替换 `replace_text_in_ranges` 是 `pub(crate)`，只能逐个替换，每个选区各占一步撤销。需要上游公开该接口 |
| 中文字形 | 通过 | 中、日、韩文字与全角标点均正常显示，无方块，行高一致；截图 `scripts/m0-shot.ps1` |
| 语法高亮 | 通过 | 12 种语言的 tree-sitter feature 全部编译进包，体积在预算内 |
| 右键菜单接入算子 | 通过 | 算子名称走 `i18n`；gpui-component 内置的剪切 / 复制 / 粘贴用它自己的词条，语言代码是 `en` / `zh-CN`，启动时按界面语言设置 |

## 6. 人工确认（Windows）

| 项目 | 结果 |
| --- | --- |
| 中文输入法（微软拼音，gpui-pre） | 通过：输入流畅（去掉 gpui-fast 绕过代码后复测仍正常） |
| 多光标：`Alt` 相关快捷键（gpui-pre） | 通过 |
| 前台窗口下滚动三份大文本 | 通过：流畅 |
| 右键「文本处理」算子：结果保持选中，`Ctrl` + `Z` 一步撤销 | 通过 |

运行方式：`cargo run --release -p notelet-app -- <文件>`。

**gpui-fast 输入后不刷新**：在编辑器里打字（包括微软拼音中文模式），内容不显示；拖动标题栏触发系统重绘后，之前输入的内容一次性刷出来。说明文本已经改了，只是没有出帧。gpui-fast 0.1.23 的 Windows 后端按需出帧：窗口只在「由干净变脏」时唤醒一次出帧线程，初步判断是某些输入路径改动文本时没有唤醒或唤醒被吞掉。在应用里于每次文本变化后补发一次出帧请求，自动化测试看似修好，人工试用仍不刷新，已撤掉。

自动化的坑：用 `PrintWindow` 截图会影响 gpui-fast 的重绘，测试结论不可信；`scripts/m0-ime.ps1` 已改为直接读屏幕像素，但它会抢前台并模拟真实按键，只能在没人用这台机器时运行。
## 7. 发现的风险

- **大文件内存主要来自语法高亮**：同一份文件按 JSON 打开与按纯文本打开（gpui-fast，`opt-level = 3`；gpui-pre 下按 JSON 打开的内存与之相同）：

  | 文件 | 按 JSON（tree-sitter） | 按纯文本 |
  | --- | --- | --- |
  | 10 MB 单行 JSON | 481 MB | 45.5 MB |
  | 132 万行 JSON | 640 MB | 195 MB |

  大文件模式应在超过阈值时关闭 tree-sitter 高亮，M1 实现并复测。132 万行纯文本仍有约 195 MB，主要是行索引与渲染缓存，暂不处理。
- **单行超长的绘制耗时**：10 MB 单行每帧约 6 ms（`opt-level = 3`），够用，但比多行文本高一个数量级。大文件模式下同时关闭软换行。
- **编辑器的行数说明**：`EditorState::new` 的文档注释写的是「约 5 万行」，实测 132 万行仍可打开和滚动。
- **多选区撤销**：见第 5 节，需要上游公开多范围替换接口。
- **gpui-pre 的空闲唤醒（已解决）**：见第 3 节。每秒约 100 次唤醒会妨碍 CPU 进入深度睡眠，影响笔记本续航。已用 `[patch.crates-io]` 替换 `gpui_platform_windows`（`vendor/gpui_platform_windows`，说明见 `vendor/README.md`）：平台层实现 gpui 核心已有的 `schedule_frame` / `frame_waker`，没有帧需求时 `VSyncProvider` 线程休眠，每秒只醒一次检查窗口是否被 cloak。`scripts/idle-wakeups.ps1` 实测（100 Hz 屏，空闲 15 秒）：进程每秒上下文切换从约 140 次降到约 3 次，激活 / 最小化 / 失焦三种状态一致。编辑器获得焦点时光标每 500 ms 闪烁一次，每次只出一帧。补丁后 M0 基线复测：冷启动首帧 228 ms，空闲专用工作集 25.6 MB，三份大文本的每帧绘制 0.24–0.62 ms，与补丁前一致。
- **gpui-fast 不可用**：见第 6 节，向上游报告，修复后重测。

## 8. 结论

Windows 上的验证门全部通过，继续使用 GPUI Kit，不触发退路：

- GPUI 后端选 **gpui-pre**；gpui-fast 保留为 feature，因输入后不刷新暂不可用；
- release 用 **`opt-level = 3`**；
- 大文件模式在 M1 实现：超过阈值关闭 tree-sitter 高亮与软换行；
- 已向上游报告：gpui-fast 输入后不刷新（[gpui-kit#4880](https://github.com/longbridge/gpui-kit/issues/4880)）；公开多范围替换以便一步撤销（[gpui-kit#4881](https://github.com/longbridge/gpui-kit/issues/4881)）。gpui-pre 的 `VSyncProvider` 空闲唤醒（[gpui-kit#3795](https://github.com/longbridge/gpui-kit/issues/3795) 涉及同一循环）已自行打补丁，见第 7 节。

## 9. 包体构成（M2 之后补测）

对照构建，Windows x64，gpui-pre；zip 为单个 exe 用 `Compress-Archive -CompressionLevel Optimal` 压缩：

| 构建 | exe | zip |
| --- | --- | --- |
| 当时的配置：`opt-level = 3`、thin LTO、unwind、14 个语法 feature | 46.3 MB | 12.1 MB |
| 去掉 SQL 语法 | 33.5 MB | 11.1 MB |
| 去掉全部语法 | 26.8 MB | 10.0 MB |
| 只加 `panic = "abort"` | 37.6 MB | 9.8 MB |
| `opt-level = "z"` + fat LTO + abort | 30.3 MB | 6.9 MB |
| 同上，去掉 SQL | 17.5 MB | 6.0 MB |
| 同上，去掉全部语法 | 11.1 MB | 5.0 MB |

- **SQL 语法（tree-sitter-sequel）单项约 12.8 MB**，但语法表压缩率高，安装包只多约 0.9 MB；exe 的页按需从文件映射，不计入专用内存。保留 SQL 高亮。
- **unwind 清理代码约 8.7 MB**：release 改为 `panic = "abort"`。UI 线程上的 panic 本来就会结束进程，草稿最多丢最后一次防抖间隔内的输入。
- **`opt-level`**：全局 `"z"` 会让 10 MB 单行文本的每帧绘制从约 6 ms 涨到约 10 ms（第 4 节）。分包调优（全局 `"z"`，gpui 与编辑器相关 crate 用 `3`）放到 M4 实测。
- 同为 gpui 的 KwikPaste（exe 19.5 MB）小，是因为没有 tree-sitter 语法、用 `"z"` + fat LTO + abort，与功能多少关系不大。

## 10. 大文件内存的来源（M2 之后分析）

内存随行数线性增长，132 万行约每行 120 字节（估算）。来源是 gpui-kit 编辑器的数据结构：全文常驻 Rope；软换行层给每行建一个 `LineItem`（长度、缩进、换行区间、宽度区间）放在 SumTree 里，关闭软换行也照建；整体替换（如格式化）的撤销记录保留原文。GPUI 本身只负责按行排版与绘制，不限制文档模型。

更低内存要换文档模型：mmap 原文件（映射页不计入专用内存）、稀疏行索引、只排版可见行、piece table 记录修改。这需要在 `notelet-shell` 自写大文件查看控件，选区、复制、查找、输入法都要自研，且草稿要改为引用原文件而不是复制一份。v0.1 不做，有 GB 级文件的需求时作为「大文件只读模式」单独立项。