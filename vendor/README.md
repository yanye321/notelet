# vendor

这里放打了补丁的上游 crate，经根 `Cargo.toml` 的 `[patch.crates-io]` 替换 crates.io 上的同版本。不属于 workspace 成员，不跑本仓库的 fmt / clippy。

## gpui_platform_windows 0.3.0

- 来源：crates.io `gpui_platform_windows` 0.3.0（上游提交 `531fd5d`，`crates/gpui_platform_windows`），gpui-pre 后端的 Windows 平台层。
- 只拷了 `src/`、`Cargo.toml`（crates.io 规范化后的版本）和 `LICENSE-APACHE`。
- 改动：`gpui_platform_windows.patch`，相对原版 `src/` 生成。

### 为什么打补丁

原版的 `VSyncProvider` 线程（`platform.rs` 的 `begin_vsync_thread`）每次刷新都调用 `DwmFlush` 并对所有窗口 `RedrawWindow`，即使没有任何东西要画。100 Hz 屏上空闲时进程每秒约 140 次上下文切换，最小化也一样；打补丁后约 3 次（`scripts/idle-wakeups.ps1`）。

补丁实现了 gpui 核心已经提供的按需出帧接口：

- `WindowsWindow` 实现 `schedule_frame` 与 `frame_waker`，窗口变脏、有 next-frame 回调、有动画、需要 present 时都会调用，进而唤醒 vsync 线程。
- vsync 线程在最后一次帧需求后再跑 2 个 vsync，之后休眠，直到下一次帧需求。宽限期不能长：gpui-component 的光标每 500 ms 闪烁一次，宽限期一旦达到 500 ms，聚焦的窗口就永远不会休眠。
- 原来靠「每个 vsync 都失效」兜底的路径改为显式请求：重入时推迟的绘制；触控板手势（Direct Manipulation 是手动更新模式，只在 `draw_window` 里推进），在命中测试和手势 / 惯性进行中请求下一帧。
- 休眠期间每 1 s 醒一次，只检查窗口是否被 cloak / uncloak（切换虚拟桌面不发窗口消息）和设备是否丢失；窗口重新可见时补一帧。
- 平台停用（`detach_gpu`、`Drop`）时唤醒线程，让它尽快退出。

### 什么时候去掉

上游发布包含同类修复的 gpui_platform_windows 后，删掉本目录和 `[patch.crates-io]` 条目，重跑 `scripts/idle-wakeups.ps1` 与 `scripts/m0-bench.ps1`。

### 更新补丁

把原版 `src/` 拷到 `target/pristine/src`（原版在 `$CARGO_HOME/registry/src/index.crates.io-*/gpui_platform_windows-0.3.0/src`），然后：

```powershell
$d = git diff --no-index target/pristine/src vendor/gpui_platform_windows/src | Out-String
$d = $d.Replace("a/target/pristine/src/", "a/crates/gpui_platform_windows/src/").Replace("b/vendor/gpui_platform_windows/src/", "b/crates/gpui_platform_windows/src/")
[IO.File]::WriteAllText("vendor/gpui_platform_windows.patch", $d.Replace("`r`n", "`n"))
```

生成的路径相对上游仓库根目录，可以直接 `git apply`。

## gpui-base 1.0.0

- 来源：crates.io `gpui-base` 1.0.0（gpui-kit 的输入框与编辑器所在的 crate）。
- 只拷了 `src/`、`Cargo.toml`（去掉了 `[[test]]`、`[[bench]]`，对应的目录没拷）和 `LICENSE-APACHE`。
- 改动：`gpui-base.patch`，相对原版 `src/` 生成。改了这几处：`input/base/layout.rs`、`element.rs`、`state.rs` 与 `display_map/text_wrapper.rs` 加了 `show_line_breaks` / `set_show_line_breaks`，在以 `\n` 结尾的行（软换行时是最后一个显示行）末尾画 `↵`，颜色同空白符，可以和空白符分开开关（设置里的「显示换行符」，上游没有这个选项）；`input/editor/display_map/` 下的 `text_wrapper.rs`、`wrap_map.rs`、`display_map.rs`（见下）；`input/base/blink_cursor.rs` 等把光标宽度从常量 1 px 改成可设置的 `set_cursor_width`（设置里的「光标粗细」，上游没有这个选项）；`input/base/state.rs`、`tab_stops.rs`、`text_wrapper.rs` 改了列选择（Alt 拖动）：列按显示宽度算（中文等宽字符算 2 列，Tab 到下一个制表位），鼠标所在的列跟着指针下的字形走，够不到列块左边界的短行、空行跳过，可用 `set_column_selection_by_buffer_line` 改成按逻辑行、忽略软换行（设置里的「列选择忽略软换行」）。为此 `Cargo.toml` 加了 `unicode-width`（已在依赖树里）。

### 为什么打补丁

`TextWrapper` 给每一行建一个 `LineItem`（长度、缩进、换行区间、宽度区间）放进 SumTree，每行连同汇总约 95 字节，关闭软换行时也照建。130 万行的文件因此在 rope（约 19 MB）之外多占约 125 MB。Notelet 的大文件模式本来就关闭软换行，这些记录全是多余的。

补丁：不换行（`wrap_width` 为 `None`）时不建 `lines`，每个逻辑行就是一个显示行，行数、行号换算、显示点换算直接用 rope 的行索引回答；最长行（用于横向滚动宽度）记在 `PlainLines` 里：行按约 1024 行分块，每块记自己的最长行，编辑只重扫碰到的块（0.7.0 碰到最长行时整篇重扫，130 万行每次按键约 17 ms；改为分块后约 13 µs）。`line(row)` 改为返回 `Cow<LineItem>`，不换行时现做一个。打开软换行后照原样逐行建立。

实测（release，Windows，17 MB、132 万行 JSON）：编辑器堆内存从约 145 MB 降到约 20 MB。原版 `display_map` 的测试与补丁新增的 `unwrapped_rows_follow_edits_without_line_items`、`unwrapped_blocks_match_a_full_scan` 都通过。

### 什么时候去掉

上游合并同类改动后，删掉本目录和 `[patch.crates-io]` 里的 `gpui-base`，用 `NOTELET_MEM_FILE` 探针（见 `docs/roadmap.md` 第 2.6 节）与 `scripts/m0-bench.ps1` 复测。升级 gpui-kit 时要先把补丁应用到新版本上，应用不了就先不升级。

### 跑原版测试

`gpui-base` 不在 workspace 里，测试要拷到仓库外面跑（`text_view.rs` 的一个测试按上游仓库布局读 `../../../../README.md`）：

```powershell
$root = "$env:TEMP\gbt"; $crate = "$root\x\gpui-base"; $orig = "<registry>\gpui-base-1.0.0"
Copy-Item vendor\gpui-base\src "$crate\src" -Recurse
Copy-Item "$orig\Cargo.toml", "$orig\Cargo.lock", "$orig\README.md" $crate
Copy-Item "$orig\tests", "$orig\benches" $crate -Recurse; Copy-Item "$orig\README.md" $root
cargo test --manifest-path "$crate\Cargo.toml" --features test-support --lib -- display_map
```

### 更新补丁

```powershell
$d = git diff --no-index target/pristine-gpui-base/src vendor/gpui-base/src | Out-String
$d = $d.Replace("a/target/pristine-gpui-base/src/", "a/src/").Replace("b/vendor/gpui-base/src/", "b/src/")
[IO.File]::WriteAllText("vendor/gpui-base.patch", $d.Replace("`r`n", "`n"))
```