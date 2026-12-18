//! Notelet 应用外壳：窗口、标签栏、菜单、命令面板、状态栏与启动流程。
//!
//! M0 阶段只有一个编辑器窗口：右键菜单接入 `notelet_core::textops::registry()`，
//! 命令行参数可以打开一个文件，用于大文本验证。
//!
//! 性能验证用的环境变量：
//! - `NOTELET_BENCH=1`：首帧绘制后向标准输出打印 `first-frame-ms=<毫秒>`；
//! - `NOTELET_BENCH_EXIT=1`：同上，打印后立即退出，便于脚本重复测量冷启动；
//! - `NOTELET_BENCH_SCROLL=<帧数>`：首帧后先直接重复绘制并打印 `draw-ms=<毫秒>`，再按平台节奏每帧滚动一次，结束时打印 `scroll-fps=<帧率>`。
//!   多行文本纵向滚动，单行文本横向滚动。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// gpui-kit 的派生宏通过 `gpui::` 路径引用框架，按 gpui-kit 文档把它别名为 `gpui`。
extern crate gpui_kit as gpui;

mod workbench;

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::{
    App, AppContext as _, Bounds, Entity, Size, TaskExt as _, TitlebarOptions, Window,
    WindowBounds, WindowOptions, px,
};
use notelet_core::fileio::LineEnding;
use notelet_core::i18n;
use notelet_shell::TextEditor;

use workbench::Workbench;

/// 启动参数：可选的一个文件路径。
fn file_arg() -> Option<PathBuf> {
    std::env::args_os().nth(1).map(PathBuf::from)
}

fn env_flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| value == "1")
}

/// 读取启动时要打开的文件。失败时返回词条键与参数，由界面展示。
fn load_file(path: &PathBuf) -> Result<String, (&'static str, String)> {
    let display = path.display().to_string();
    let bytes = std::fs::read(path).map_err(|_| ("error.open_failed", display.clone()))?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| ("error.not_utf8", display))?;
    Ok(LineEnding::normalize(text))
}

/// 按扩展名推断语言；认不出时用纯文本。
fn language_for(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("json") => "json",
        Some("md" | "markdown") => "markdown",
        Some("rs") => "rust",
        Some("go") => "go",
        Some("py") => "python",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("ts") => "typescript",
        Some("yaml" | "yml") => "yaml",
        Some("toml") => "toml",
        Some("sql") => "sql",
        Some("sh" | "bash") => "bash",
        Some("html" | "htm") => "html",
        Some("css") => "css",
        Some("java") => "java",
        _ => "plain",
    }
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
fn bench_draw(editor: &Entity<TextEditor>, frames: u32, window: &mut Window, cx: &mut App) {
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
fn bench_scroll(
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
        bench_scroll(editor, total, remaining - 1, started, window);
        window.refresh();
    });
}
fn main() {
    let started = Instant::now();
    let bench = env_flag("NOTELET_BENCH") || env_flag("NOTELET_BENCH_EXIT");
    let bench_exit = env_flag("NOTELET_BENCH_EXIT");
    let bench_scroll_frames = std::env::var("NOTELET_BENCH_SCROLL")
        .ok()
        .and_then(|value| value.parse::<u32>().ok());

    let system_locale = sys_locale::get_locale();
    let locale = i18n::resolve("", system_locale.as_deref());

    let file = file_arg();
    let (language, initial) = match &file {
        Some(path) => (language_for(path), load_file(path)),
        None => ("plain", Ok(String::new())),
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            // gpui-component 内置文案（剪切、复制、粘贴等）的语言代码用 `en` 而不是 `en-US`。
            gpui_kit::component::set_locale(if locale == "zh-CN" { "zh-CN" } else { "en" });
            gpui_kit::component::Theme::sync_system_appearance(None, cx);

            // 关掉最后一个窗口即退出（Windows 习惯；macOS 上 M0 也这样处理）。
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, Size::new(px(960.), px(640.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(i18n::t(locale, "app.name").into()),
                    ..Default::default()
                }),
                // 脚本启动的窗口通常拿不到前台；测速时取消非激活、省电与过热三种帧率限制，
                // 测的是渲染能力本身。
                inactive_frame_interval: if bench_scroll_frames.is_some() {
                    None
                } else {
                    WindowOptions::default().inactive_frame_interval
                },
                low_power_frame_interval: if bench_scroll_frames.is_some() {
                    None
                } else {
                    WindowOptions::default().low_power_frame_interval
                },
                thermal_frame_interval: if bench_scroll_frames.is_some() {
                    None
                } else {
                    WindowOptions::default().thermal_frame_interval
                },
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                let view = cx.new(|cx| Workbench::new(locale, language, initial, window, cx));
                view.update(cx, |view, cx| view.focus_editor(window, cx));

                if bench || bench_scroll_frames.is_some() {
                    let editor = view.read(cx).editor().clone();
                    window.on_next_frame(move |window, cx| {
                        println!("first-frame-ms={}", started.elapsed().as_millis());
                        if bench_exit {
                            cx.quit();
                            return;
                        }
                        if let Some(frames) = bench_scroll_frames {
                            bench_draw(&editor, frames, window, cx);
                            bench_scroll(editor, frames, frames, Instant::now(), window);
                        }
                    });
                }
                view
            })
            .detach_and_log_err(cx);
        });
}
