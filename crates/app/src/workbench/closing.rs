//! 关闭窗口：按设置直接退出、隐藏到托盘，或弹窗询问（可勾选「记住选择」写回设置）。
//!
//! macOS 上没有托盘，「隐藏到托盘」换成「保留在程序坞」：隐藏整个应用，点程序坞图标、⌘Tab 切回来或再次启动
//! 都会恢复窗口，与 macOS 关窗不退出的习惯一致。设置里存的仍是同一个值（`CloseAction::Tray`）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{Context, ParentElement as _, SharedString, Styled as _, Window, div, px};
use notelet_core::settings::CloseAction;

use super::{Quit, Workbench};

impl Workbench {
    /// 用户关闭窗口时调用，返回是否真的关闭。先把草稿写盘，再按「关闭窗口时」的设置处理。
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.flush_now(window, cx);
        match self.settings.close_action {
            CloseAction::Quit => true,
            CloseAction::Tray => {
                self.hide_to_tray(window, cx);
                false
            }
            CloseAction::Ask => {
                self.prompt_close(window, cx);
                false
            }
        }
    }

    /// 关掉最后一个标签后关闭窗口：与点窗口的关闭按钮一样，按「关闭窗口时」的设置处理。
    pub(super) fn close_window_by_setting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_now(window, cx);
        match self.settings.close_action {
            CloseAction::Quit => self.on_quit(&Quit, window, cx),
            CloseAction::Tray => self.hide_to_tray(window, cx),
            CloseAction::Ask => self.prompt_close(window, cx),
        }
    }

    /// 隐藏到托盘；托盘图标建不出来时退而最小化，窗口不至于找不回来。macOS 上隐藏整个应用，留在程序坞。
    pub(super) fn hide_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            // gpui 的测试平台没有实现 hide（直接 panic），测试里只验证走到了这一支。
            #[cfg(not(test))]
            cx.hide();
            return;
        }

        self.ensure_tray(window, cx);
        if self.tray.is_some() {
            crate::tray::hide_window(window);
        } else {
            window.minimize_window();
        }
    }

    /// 询问退出还是隐藏到托盘。
    ///
    /// 窗口最小化时（如在任务栏上右键关闭）询问框画在看不见的窗口里，看起来像没反应；先把窗口还原并带到前台。
    fn prompt_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::tray::show_window(window);
        // 别的对话框（重命名、命令面板）开着时先关掉，免得叠在一起。
        window.close_all_dialogs(cx);
        self.close_remember = false;

        let entity = cx.entity();
        let title = self.t("close.title");
        let message = self.t(close_key("close.message"));
        let remember_label = self.t("close.remember");
        let remember_hint = self.t("close.remember_hint");
        let tray_label = self.t(close_key("close.tray"));
        let quit_label = self.t("close.quit");
        window.open_dialog(cx, move |dialog, _, cx| {
            let remember = entity.read(cx).close_remember;
            let toggle = entity.clone();
            let to_tray = entity.clone();
            let to_quit = entity.clone();
            let muted = cx.theme().muted_foreground;
            dialog
                .w(px(400.))
                .title(SharedString::from(title.clone()))
                .child(
                    v_flex().gap_3().child(message.clone()).child(
                        v_flex()
                            .gap_1()
                            .child(
                                Checkbox::new("close-remember")
                                    .label(remember_label.clone())
                                    .checked(remember)
                                    .on_click(move |checked, window, cx| {
                                        let checked = *checked;
                                        toggle.update(cx, |this, cx| {
                                            this.close_remember = checked;
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }),
                            )
                            .child(
                                div()
                                    .pl(px(24.))
                                    .text_xs()
                                    .text_color(muted)
                                    .child(remember_hint.clone()),
                            ),
                    ),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("close-quit")
                                .label(quit_label.clone())
                                .on_click(move |_, window, cx| {
                                    to_quit.update(cx, |this, cx| {
                                        this.finish_close(CloseAction::Quit, window, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("close-tray")
                                .primary()
                                .label(tray_label.clone())
                                .on_click(move |_, window, cx| {
                                    to_tray.update(cx, |this, cx| {
                                        this.finish_close(CloseAction::Tray, window, cx);
                                    });
                                }),
                        ),
                )
        });
    }

    /// 关闭询问框里选了一项。勾选了「记住选择」时写进设置，以后不再询问。
    pub(super) fn finish_close(
        &mut self,
        action: CloseAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.close_dialog(cx);
        if self.close_remember {
            self.change_settings(window, cx, |s| s.close_action = action);
        }
        match action {
            CloseAction::Tray => self.hide_to_tray(window, cx),
            CloseAction::Quit => self.on_quit(&Quit, window, cx),
            CloseAction::Ask => {}
        }
    }
}

/// 「隐藏到托盘」相关的词条在 macOS 上换成「保留在程序坞」的版本（键名加 `_macos`）。
pub(super) fn close_key(key: &'static str) -> &'static str {
    if !cfg!(target_os = "macos") {
        return key;
    }

    match key {
        "close.message" => "close.message_macos",
        "close.tray" => "close.tray_macos",
        "settings.close_action_hint" => "settings.close_action_hint_macos",
        _ => key,
    }
}
