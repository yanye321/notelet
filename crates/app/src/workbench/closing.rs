//! 关闭窗口：按设置直接退出、隐藏到托盘，或弹窗询问（可勾选「记住选择」写回设置）。
//!
//! TODO(macOS)：托盘还没实现，macOS 上关闭窗口总是退出（M4 再按 macOS 习惯处理）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{Context, ParentElement as _, SharedString, Styled as _, Window, px};
use notelet_core::settings::CloseAction;

use super::{Quit, Workbench};

impl Workbench {
    /// 用户关闭窗口时调用，返回是否真的关闭。先把草稿写盘，再按「关闭窗口时」的设置处理。
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.flush_now(window, cx);
        if !cfg!(target_os = "windows") {
            return true;
        }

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

    /// 隐藏到托盘；托盘图标建不出来时退而最小化，窗口不至于找不回来。
    pub(super) fn hide_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_tray(window, cx);
        if self.tray.is_some() {
            crate::tray::hide_window(window);
        } else {
            window.minimize_window();
        }
    }

    /// 询问退出还是隐藏到托盘。
    fn prompt_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 别的对话框（重命名、命令面板）开着时先关掉，免得叠在一起。
        window.close_all_dialogs(cx);
        self.close_remember = false;

        let entity = cx.entity();
        let title = self.t("close.title");
        let message = self.t("close.message");
        let remember_label = self.t("close.remember");
        let tray_label = self.t("close.tray");
        let quit_label = self.t("close.quit");
        window.open_dialog(cx, move |dialog, _, cx| {
            let remember = entity.read(cx).close_remember;
            let toggle = entity.clone();
            let to_tray = entity.clone();
            let to_quit = entity.clone();
            dialog
                .w(px(400.))
                .title(SharedString::from(title.clone()))
                .child(
                    v_flex().gap_3().child(message.clone()).child(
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
