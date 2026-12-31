//! Notelet 应用外壳：窗口、标签栏、状态栏与启动流程。
//!
//! 启动流程：读设置 → 获取实例锁 → 读会话并与草稿对账 → 打开窗口并恢复活动标签。
//! 数据目录默认在平台的用户数据目录下，可用环境变量 `NOTELET_DATA_DIR` 指定（测试与性能验证用）。
//! 测速相关的环境变量见 [`bench`]。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// gpui-kit 的派生宏通过 `gpui::` 路径引用框架，按 gpui-kit 文档把它别名为 `gpui`。
extern crate gpui_kit as gpui;

mod assets;
mod bench;
mod explorer_menu;
mod file_assoc;
mod keymap;
mod tray;
mod window_ops;
mod workbench;

use std::path::PathBuf;
use std::time::Instant;

use chrono::Utc;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, TitleBar};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, SharedString,
    Size, Styled as _, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    point, px,
};
use notelet_core::i18n;
use notelet_core::instance;
use notelet_core::session::{Session, WindowState};
use notelet_core::settings::Settings;
use notelet_core::store::{DataDir, StoreError};

use assets::AppAssets;
use bench::Bench;
use workbench::{
    OpenHistory, OpenSettings, Startup, ToggleMini, Workbench, ZoomIn, ZoomOut, apply_settings,
};

/// 数据目录，按优先级：环境变量 `NOTELET_DATA_DIR`；便携模式（程序目录下有 `portable`
/// 文件或 `data` 目录）；平台默认位置；都拿不到时用临时目录。
fn data_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTELET_DATA_DIR") {
        return PathBuf::from(dir);
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from));
    if let Some(root) = exe_dir.as_deref().and_then(DataDir::portable_root) {
        return root;
    }

    DataDir::default_root().unwrap_or_else(|| std::env::temp_dir().join("Notelet"))
}

/// release 版没有控制台，`panic = "abort"` 下 panic 后进程直接结束。把 panic 信息追加到数据目录的
/// `crash.log` 并留下标记，下次启动时提示一次，排查问题时有据可查。只写本机，不上传。
fn install_crash_log(data: DataDir) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        let entry = format!("{} {info}\n", Utc::now().to_rfc3339());
        if let Err(error) = data.record_crash(&entry) {
            eprintln!("writing {}: {error}", data.crash_log_path().display());
        }
    }));
}

/// 恢复上次的窗口大小与位置；没有记录位置时居中。
fn window_bounds(state: &WindowState, cx: &App) -> WindowBounds {
    let size = Size::new(px(state.width.max(320.)), px(state.height.max(240.)));
    let bounds = match (state.x, state.y) {
        (Some(x), Some(y)) => Bounds::new(point(px(x), px(y)), size),
        _ => Bounds::centered(None, size, cx),
    };

    if state.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

/// 读取会话。读失败时关闭持久化：照常编辑，但不覆盖读不出来的旧数据。
fn load_session(
    data: &DataDir,
    settings: &Settings,
    locale: &'static str,
) -> (Session, bool, Option<String>) {
    let mut loaded = match data.load_session() {
        Ok(loaded) => loaded,
        Err(error) => {
            log::error!("loading session from {}: {error}", data.root().display());
            let message = i18n::t_args(
                locale,
                "error.persist_unavailable",
                &[("path", data.root().display().to_string())],
            );
            return (Session::new_empty(), false, Some(message));
        }
    };

    if let Err(error) =
        data.purge_closed(&mut loaded.session, Utc::now(), settings.closed_draft_days)
    {
        log::warn!("purging closed tabs: {error}");
    }

    let status = if let Some(backup) = &loaded.broken_backup {
        Some(i18n::t_args(
            locale,
            "status.session_broken",
            &[("path", backup.display().to_string())],
        ))
    } else if loaded.recovered_orphans > 0 {
        Some(i18n::t_args(
            locale,
            "status.recovered",
            &[("count", loaded.recovered_orphans.to_string())],
        ))
    } else {
        None
    };
    (loaded.session, true, status)
}

/// 已有实例在运行时显示的小窗口。
struct AlreadyRunning {
    message: SharedString,
    ok: SharedString,
}

impl Render for AlreadyRunning {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .p_4()
            .gap_4()
            .flex()
            .flex_col()
            .justify_between()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.message.clone())
            .child(
                div().flex().justify_end().child(
                    Button::new("ok")
                        .primary()
                        .label(self.ok.clone())
                        .on_click(|_, _, cx| cx.quit()),
                ),
            )
    }
}

fn run_already_running(locale: &'static str) {
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::sync_system_appearance(None, cx);
            workbench::apply_palette(Default::default(), Default::default(), 1., cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();

            let bounds = Bounds::centered(None, Size::new(px(360.), px(140.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(i18n::t(locale, "app.name").into()),
                    ..Default::default()
                }),
                is_resizable: false,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |_, cx| {
                cx.new(|_| AlreadyRunning {
                    message: i18n::t(locale, "error.instance_running").into(),
                    ok: i18n::t(locale, "dialog.ok").into(),
                })
            })
            .detach_and_log_err(cx);
        });
}

fn main() {
    let started = Instant::now();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let bench = Bench::from_env();

    let data = DataDir::new(data_root());
    install_crash_log(data.clone());
    let settings = data.load_settings().unwrap_or_else(|error| {
        log::warn!("loading settings: {error}");
        Settings::default()
    });
    let system_locale = sys_locale::get_locale();
    let locale = i18n::resolve(&settings.locale, system_locale.as_deref());

    // 锁在进程整个生命周期内持有，由系统在退出时释放。
    let open = std::env::args_os().nth(1).map(PathBuf::from);
    let _lock = match data.lock() {
        Ok(lock) => Some(lock),
        Err(StoreError::AlreadyRunning) => {
            // 交给已有实例：它把窗口带到前台并打开文件。交不出去（对方没响应）时才提示。
            let request = instance::Request {
                open: open
                    .iter()
                    .filter_map(|path| std::path::absolute(path).ok())
                    .collect(),
            };
            match instance::send(&data, &request) {
                Ok(()) => return,
                Err(error) => log::warn!("handing over to the running instance: {error}"),
            }
            run_already_running(locale);
            return;
        }
        Err(error) => {
            log::error!("locking {}: {error}", data.root().display());
            None
        }
    };

    // 拿到锁才接收其它进程的请求，否则会覆盖正在运行的实例的连接信息。
    let (request_tx, request_rx) = futures::channel::mpsc::unbounded();
    #[cfg(target_os = "macos")]
    let open_tx = request_tx.clone();
    if _lock.is_some()
        && let Err(error) = instance::serve(&data, move |request| {
            request_tx.unbounded_send(request).ok();
        })
    {
        log::warn!("listening for other instances: {error}");
    }

    // 拿锁之后再取标记：交给已有实例的进程不该把标记吃掉。
    let crashed = data.take_crash_marker();
    let (session, persist, status) = load_session(&data, &settings, locale);
    let status = status.or_else(|| {
        crashed.then(|| {
            i18n::t_args(
                locale,
                "status.crashed",
                &[("path", data.crash_log_path().display().to_string())],
            )
        })
    });

    let application = gpui_kit::application().with_assets(AppAssets);
    // macOS：点程序坞图标时恢复窗口。应用被隐藏（关闭窗口时「保留在程序坞」）时系统会自己取消隐藏，
    // 这里再激活一次，最小化的窗口也能回来。
    application.on_reopen(|cx| {
        for window in cx.windows() {
            let activated = window.update(cx, |_, window, _| window.activate_window());
            if let Err(error) = activated {
                log::warn!("activating window on reopen: {error}");
            }
        }
    });
    // macOS：从 Finder 双击、「打开方式」或拖到程序坞图标打开文件时，路径不在命令行里，而是由系统发来；
    // 启动时与运行中都走这里。交给和其它实例的请求同一条通道：窗口建好后把窗口带到前台并打开文件。
    #[cfg(target_os = "macos")]
    application.on_open_urls(move |urls| {
        let open: Vec<PathBuf> = urls
            .iter()
            .filter_map(|url| instance::path_from_file_url(url))
            .collect();
        if !open.is_empty() {
            open_tx.unbounded_send(instance::Request { open }).ok();
        }
    });
    application.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        notelet_shell::register_languages();
        notelet_shell::register_editing_rules(&workbench::LANGUAGES, cx);
        // gpui-component 内置文案（剪切、复制、粘贴等）的语言代码用 `en` 而不是 `en-US`。
        gpui_kit::component::set_locale(if locale == "zh-CN" { "zh-CN" } else { "en" });
        apply_settings(&settings, None, cx);
        let invalid_shortcuts = keymap::install(&settings, cx);
        let status = status.or_else(|| {
            (!invalid_shortcuts.is_empty()).then(|| {
                i18n::t_args(
                    locale,
                    "status.shortcut_invalid",
                    &[("commands", invalid_shortcuts.join(", "))],
                )
            })
        });

        // 关掉最后一个窗口即退出。只有一个窗口，「保留在程序坞」与「隐藏到托盘」都不关窗口，见 workbench::closing。
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // 标题栏自绘（见 workbench::chrome）；系统标题栏隐藏，窗口标题仍用于任务栏。
        let base = TitleBar::window_options();
        let mut options = WindowOptions {
            window_bounds: Some(window_bounds(&session.window, cx)),
            // 小窗模式要能缩到便签大小。
            window_min_size: Some(Size::new(px(280.), px(200.))),
            titlebar: base.titlebar.map(|titlebar| TitlebarOptions {
                title: Some(i18n::t(locale, "app.name").into()),
                ..titlebar
            }),
            ..base
        };
        if bench.scroll_frames.is_some() {
            // 脚本启动的窗口通常拿不到前台；测速时取消非激活、省电与过热三种帧率限制，
            // 测的是渲染能力本身。
            options.inactive_frame_interval = None;
            options.low_power_frame_interval = None;
            options.thermal_frame_interval = None;
        }

        let startup = Startup {
            locale,
            data,
            persist,
            settings,
            session,
            open,
            status,
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| Workbench::new(startup, window, cx));
            view.update(cx, |view, cx| {
                view.focus_content(window, cx);
                view.listen_for_instances(request_rx, window, cx);
            });

            let workbench = view.clone();
            window.on_window_should_close(cx, move |window, cx| {
                workbench.update(cx, |workbench, cx| workbench.should_close(window, cx))
            });

            // 不经过「退出」命令的退出（macOS 程序坞菜单里的退出、注销、关机）也先把草稿写盘。
            let handle = window.window_handle();
            let workbench = view.downgrade();
            cx.on_app_quit(move |cx| {
                // 窗口已经关掉（Windows 上关窗即退出）时 should_close 已经写过盘，这里什么也不做。
                let flushed = handle
                    .update(cx, |_, window, cx| {
                        workbench.update(cx, |workbench, cx| workbench.flush_now(window, cx))
                    })
                    .and_then(|result| result);
                if let Err(error) = flushed {
                    log::debug!("writing drafts on quit: {error}");
                }
                async {}
            })
            .detach();

            if bench.open_settings {
                view.update(cx, |view, _| view.settings_start_page = bench.settings_page);
                window.dispatch_action(Box::new(OpenSettings), cx);
            }
            if bench.open_history {
                window.dispatch_action(Box::new(OpenHistory), cx);
            }
            for _ in 0..bench.zoom_steps.unsigned_abs() {
                if bench.zoom_steps > 0 {
                    window.dispatch_action(Box::new(ZoomIn), cx);
                } else {
                    window.dispatch_action(Box::new(ZoomOut), cx);
                }
            }
            if bench.open_mini {
                // 等窗口显示出来再切，SetWindowPos 才作用在可见的窗口上。
                let view = view.clone();
                window.on_next_frame(move |window, cx| {
                    view.update(cx, |view, cx| view.on_toggle_mini(&ToggleMini, window, cx));
                });
            }
            let editor = view.read(cx).editor().cloned();
            bench.start(started, editor, window);
            view
        })
        .detach_and_log_err(cx);
    });
}
