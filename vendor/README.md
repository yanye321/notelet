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
