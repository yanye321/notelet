//! 性能验证用的测速（`scripts/m0-bench.ps1`），只在设置了对应环境变量时运行。
//!
//! - `NOTELET_BENCH=1`：首帧绘制后向标准输出打印 `first-frame-ms=<毫秒>`；
//! - `NOTELET_BENCH_EXIT=1`：同上，打印后立即退出，便于脚本重复测量冷启动；
//! - `NOTELET_BENCH_SCROLL=<帧数>`：首帧后先直接重复绘制并打印 `draw-ms=<毫秒>`，
//!   再按平台节奏每帧滚动一次，结束时打印 `scroll-fps=<帧率>`。多行文本纵向滚动，单行文本横向滚动；
//! - `NOTELET_BENCH_VIEW=settings`：启动后直接打开设置页，供截图脚本检查布局，`=settings:1` 先显示第 2 页。`=history` 打开「历史」页，`=mini` 时进入小窗模式。

use std::time::Instant;

use gpui_kit::{App, Entity, Window};
use notelet_shell::TextEditor;

/// 从环境变量读取的测速设置。
#[derive(Debug, Clone, Copy, Default)]
pub struct Bench {
    pub first_frame: bool,
    pub exit: bool,
    pub scroll_frames: Option<u32>,
    /// 启动后直接打开设置页，并先显示第几页（`settings:N`，默认 0）。
    pub open_settings: bool,
    pub settings_page: usize,
    /// 启动后进入小窗模式。
    pub open_mini: bool,
    /// 启动后直接打开「历史」页。
    pub open_history: bool,
    /// 启动后放大（正）或缩小（负）几档，NOTELET_BENCH_ZOOM=5。
    pub zoom_steps: i32,
}

impl Bench {
    pub fn from_env() -> Self {
        let flag = |name: &str| std::env::var_os(name).is_some_and(|value| value == "1");
        let exit = flag("NOTELET_BENCH_EXIT");
        let view = std::env::var("NOTELET_BENCH_VIEW").ok();
        let scroll_frames = std::env::var("NOTELET_BENCH_SCROLL")
            .ok()
            .and_then(|value| value.parse::<u32>().ok());

        Self {
            first_frame: flag("NOTELET_BENCH") || exit || scroll_frames.is_some(),
            exit,
            scroll_frames,
            open_settings: view
                .as_deref()
                .is_some_and(|view| view.starts_with("settings")),
            settings_page: view
                .as_deref()
                .and_then(|view| view.strip_prefix("settings:"))
                .and_then(|page| page.parse().ok())
                .unwrap_or(0),
            open_mini: std::env::var("NOTELET_BENCH_VIEW").as_deref() == Ok("mini"),
            open_history: std::env::var("NOTELET_BENCH_VIEW").as_deref() == Ok("history"),
            zoom_steps: std::env::var("NOTELET_BENCH_ZOOM")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0),
        }
    }

    /// 首帧后执行测速。
    pub fn start(self, started: Instant, editor: Option<Entity<TextEditor>>, window: &mut Window) {
        if !self.first_frame {
            return;
        }

        window.on_next_frame(move |window, cx| {
            println!("first-frame-ms={}", started.elapsed().as_millis());
            if self.exit {
                cx.quit();
                return;
            }
            if let (Some(frames), Some(editor)) = (self.scroll_frames, editor) {
                start_at(&editor, window, cx);
                draw(&editor, frames, window, cx);
                scroll(editor, frames, frames, Instant::now(), window);
            }
        });
    }
}

/// NOTELET_BENCH_ROW=<行> 先滚到第几行，NOTELET_BENCH_CURSOR=1 时光标也放到那里，用来比较文档深处的绘制耗时。
fn start_at(editor: &Entity<TextEditor>, window: &mut Window, cx: &mut App) {
    let Some(row) = std::env::var("NOTELET_BENCH_ROW")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    else {
        return;
    };
    editor.update(cx, |editor, cx| {
        if std::env::var_os("NOTELET_BENCH_CURSOR").is_some() {
            editor.go_to(row, 0, window, cx);
        }
        editor.scroll_to_row(row as f64, cx);
    });
    window.draw(cx).clear(cx);
}

/// 每帧滚动一步：多行文本纵向，单行文本横向。
fn scroll_step(editor: &Entity<TextEditor>, cx: &mut App) {
    editor.update(cx, |editor, cx| {
        if editor.line_count(cx) > 1 {
            editor.scroll_by(0., 40., cx);
        } else {
            editor.scroll_by(200., 0., cx);
        }
    });
}

/// 直接重复绘制：滚动后立即 `draw`，打印每帧布局与绘制的平均 CPU 耗时 `draw-ms`。
/// 不经过平台的帧调度，所以不受帧率限制与垂直同步影响，两个后端可以直接比较。
fn draw(editor: &Entity<TextEditor>, frames: u32, window: &mut Window, cx: &mut App) {
    let frames = frames.max(1);
    let started = Instant::now();
    for _ in 0..frames {
        scroll_step(editor, cx);
        window.draw(cx).clear(cx);
    }
    let draw_ms = started.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
    println!("draw-ms={draw_ms:.2}");
}

/// 按平台节奏出帧：每帧滚动一次并请求下一帧，`total` 帧后打印 `scroll-fps`。
/// 实际帧率受窗口是否在前台、显示器刷新率与后端的帧调度影响。
fn scroll(
    editor: Entity<TextEditor>,
    total: u32,
    remaining: u32,
    started: Instant,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        if remaining == 0 {
            let fps = f64::from(total) / started.elapsed().as_secs_f64();
            println!("scroll-fps={fps:.1}");
            return;
        }

        scroll_step(&editor, cx);
        scroll(editor, total, remaining - 1, started, window);
        window.refresh();
    });
}
