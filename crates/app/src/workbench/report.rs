//! 结果浮窗：时间戳换算、字数统计、哈希这类只展示不改文本的结果。
//!
//! 浮在编辑区左下角，每行「标签: 值」，值可以拖选（Ctrl+C 复制选中的部分），每行有复制按钮。
//! 不自动消失：按 Esc、点浮窗外面、切换标签或执行下一个算子时关闭。

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{SelectableText, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, SharedString, Styled as _, Window, div, px, relative,
};
use notelet_core::textops::ReportItem;

use super::{Workbench, style};

/// 结果浮窗的内容。
pub(super) struct ReportPanel {
    /// 算子名，如「时间戳 / 时间互转」。
    title: SharedString,
    rows: Vec<ReportRow>,
    /// 刚复制过的那一行，复制按钮换成对勾。
    copied: Option<usize>,
}

struct ReportRow {
    label: SharedString,
    value: SharedString,
}

#[cfg(test)]
impl ReportPanel {
    pub(super) fn values(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.value.to_string()).collect()
    }
}

impl Workbench {
    /// 显示结果。所有项都没有值时（如「JSON 格式正确」）只是一句提示，走状态消息。
    pub(super) fn show_report(
        &mut self,
        title: String,
        items: &[ReportItem],
        cx: &mut Context<Self>,
    ) {
        if items.iter().all(|item| item.value.is_empty()) {
            let message = items
                .iter()
                .map(|item| self.t(item.key))
                .collect::<Vec<_>>()
                .join("  ·  ");
            self.set_status(message, cx);
            return;
        }

        let rows = items
            .iter()
            .map(|item| ReportRow {
                label: self.t(item.key).into(),
                value: item.value.clone().into(),
            })
            .collect();
        self.report = Some(ReportPanel {
            title: title.into(),
            rows,
            copied: None,
        });
        cx.notify();
    }

    pub(super) fn close_report(&mut self, cx: &mut Context<Self>) {
        if self.report.take().is_some() {
            cx.notify();
        }
    }

    /// 关闭浮窗；焦点在浮窗里时交还编辑区。
    pub(super) fn dismiss_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.report_focus.is_focused(window);
        self.close_report(cx);
        if focused {
            self.focus_content(window, cx);
        }
    }

    pub(super) fn copy_report_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(report) = self.report.as_mut() else {
            return;
        };
        let Some(row) = report.rows.get(index) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(row.value.to_string()));
        report.copied = Some(index);
        cx.notify();
    }

    pub(super) fn render_report(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let report = self.report.as_ref()?;
        let theme = cx.theme();
        let (border, popover, muted, mono) = (
            theme.border,
            theme.popover,
            theme.muted_foreground,
            theme.mono_font_family.clone(),
        );
        let copy_tooltip = SharedString::from(self.t("report.copy"));
        let close_tooltip = SharedString::from(self.t("report.close"));

        let rows = report.rows.iter().enumerate().map(|(index, row)| {
            let icon = if report.copied == Some(index) {
                Lucide::Check
            } else {
                Lucide::Copy
            };
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted)
                        .child(row.label.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_family(mono.clone())
                        .child(SelectableText::new(
                            ("report-value", index),
                            row.value.clone(),
                        )),
                )
                .child(
                    Button::new(("report-copy", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(icon))
                        .tooltip(copy_tooltip.clone())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.copy_report_row(index, cx)),
                        ),
                )
        });

        let panel = v_flex()
            .id("report-panel")
            .absolute()
            .left(px(style::FLOAT_INSET))
            .bottom(px(style::FLOAT_INSET))
            .min_w(px(300.))
            .max_w(relative(0.6))
            .p_3()
            .gap_2()
            .rounded(px(style::FLOAT_RADIUS))
            .border_1()
            .border_color(border)
            .bg(popover)
            .shadow_lg()
            .occlude()
            .track_focus(&self.report_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.report_focus.focus(window, cx)),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_report(cx)))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_medium().child(report.title.clone()))
                    .child(
                        Button::new("report-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Close))
                            .tooltip(close_tooltip)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.dismiss_report(window, cx)),
                            ),
                    ),
            )
            .children(rows);
        Some(panel.into_any_element())
    }
}
