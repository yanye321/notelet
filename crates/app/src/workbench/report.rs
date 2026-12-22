//! 结果浮窗：时间戳换算、字数统计、哈希这类只展示不改文本的结果，以及选中一部分时互转、Base64
//! 这类算子的结果文本。
//!
//! 浮在编辑区左下角。展示类结果每行「标签: 值」，值可以拖选（Ctrl+C 复制选中的部分），每行有复制按钮，
//! 有选区时还有替换原文按钮。结果文本可以滚动、拖选，下面是复制、替换原文与在新标签打开；
//! 太长时只显示开头，三个按钮用完整结果。不自动消失：按 Esc、点浮窗外面、切换标签或执行下一个算子时关闭。

use std::ops::Range;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{SelectableText, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, relative,
};
use notelet_core::textops::ReportItem;
use notelet_shell::{Edit, TextEditor};

use super::{SetLanguage, Workbench, style};

/// 结果文本最多显示这么多行，超出的只在复制、替换与新标签里用。
const RESULT_SHOWN_LINES: usize = 1000;
/// 结果文本最多显示这么多字节。
const RESULT_SHOWN_BYTES: usize = 64 * 1024;

/// 结果浮窗的内容。
pub(super) struct ReportPanel {
    /// 算子名，如「时间戳 / 时间互转」。
    title: SharedString,
    rows: Vec<ReportRow>,
    /// 结果文本；展示类结果时为 `None`。
    result: Option<ResultText>,
    /// 替换原文时写到哪里；没有选区时为 `None`，不显示替换按钮。
    target: Option<ReplaceTarget>,
    /// 刚复制过的那一行（结果文本是 `usize::MAX`），复制按钮换成对勾。
    copied: Option<usize>,
}

struct ReportRow {
    label: SharedString,
    value: SharedString,
}

struct ResultText {
    full: String,
    shown: SharedString,
    truncated: bool,
    /// 在新标签打开时的语言，如转成 YAML 的结果是 `yaml`。
    language: Option<&'static str>,
}

/// 算子的输入在哪个编辑器的哪一段，以及当时的原文。替换前核对原文，期间改过就不替换。
pub(super) struct ReplaceTarget {
    pub(super) editor: Entity<TextEditor>,
    pub(super) range: Range<usize>,
    pub(super) original: String,
}

/// 结果文本的复制按钮用的 `copied` 值，与行号区分开。
const RESULT_COPIED: usize = usize::MAX;

#[cfg(test)]
impl ReportPanel {
    pub(super) fn values(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.value.to_string()).collect()
    }

    pub(super) fn result_text(&self) -> Option<&str> {
        self.result.as_ref().map(|result| result.full.as_str())
    }

    pub(super) fn shown_text(&self) -> Option<&str> {
        self.result.as_ref().map(|result| result.shown.as_ref())
    }

    pub(super) fn can_replace(&self) -> bool {
        self.target.is_some()
    }
}

/// 结果文本里显示的开头：最多 [`RESULT_SHOWN_LINES`] 行、[`RESULT_SHOWN_BYTES`] 字节。
fn shown_prefix(text: &str) -> &str {
    let mut end = text.len().min(RESULT_SHOWN_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some((index, _)) = text[..end].match_indices('\n').nth(RESULT_SHOWN_LINES - 1) {
        end = index;
    }
    &text[..end]
}

impl Workbench {
    /// 显示展示类结果。所有项都没有值时（如「JSON 格式正确」）只是一句提示，走状态消息。
    /// `target` 不为空时每行多一个替换原文按钮。
    pub(super) fn show_report(
        &mut self,
        title: String,
        items: &[ReportItem],
        target: Option<ReplaceTarget>,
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
            result: None,
            target,
            copied: None,
        });
        cx.notify();
    }

    /// 显示结果文本，焦点移到浮窗：回车复制并关闭，Esc 关闭，都把焦点还给编辑区。
    pub(super) fn show_result(
        &mut self,
        title: String,
        text: String,
        language: Option<&'static str>,
        target: ReplaceTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = shown_prefix(&text);
        let truncated = shown.len() < text.len();
        let shown = SharedString::from(shown.to_string());
        self.report = Some(ReportPanel {
            title: title.into(),
            rows: Vec::new(),
            result: Some(ResultText {
                full: text,
                shown,
                truncated,
                language,
            }),
            target: Some(target),
            copied: None,
        });
        self.report_focus.focus(window, cx);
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

    pub(super) fn copy_result(&mut self, cx: &mut Context<Self>) {
        let Some(report) = self.report.as_mut() else {
            return;
        };
        let Some(result) = report.result.as_ref() else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(result.full.clone()));
        report.copied = Some(RESULT_COPIED);
        cx.notify();
    }

    /// 用一行的值（`row` 为 `None` 时用结果文本）替换原文，选中替换后的文本，一步撤销。
    /// 原文在浮窗打开后改过时不替换，在状态栏说明。
    pub(super) fn replace_from_report(
        &mut self,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(report) = self.report.as_ref() else {
            return;
        };
        let text = match row {
            Some(index) => report.rows.get(index).map(|row| row.value.to_string()),
            None => report.result.as_ref().map(|result| result.full.clone()),
        };
        let (Some(text), Some(target)) = (text, report.target.as_ref()) else {
            return;
        };
        let editor = target.editor.clone();
        let range = target.range.clone();
        if editor.read(cx).text_in(range.clone(), cx) != target.original {
            self.close_report(cx);
            let message = self.t("error.source_changed");
            self.set_status(message, cx);
            return;
        }

        self.close_report(cx);
        let selection = 0..text.len();
        editor.update(cx, |editor, cx| {
            editor.apply_edits(
                vec![Edit {
                    range,
                    text,
                    selection,
                }],
                window,
                cx,
            );
            editor.focus(window, cx);
        });
    }

    /// 结果文本在新草稿里打开，按算子声明的语言高亮。
    pub(super) fn open_result_in_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(result) = self.report.take().and_then(|report| report.result) else {
            return;
        };
        self.new_draft(Some(result.full), window, cx);
        if let Some(language) = result.language {
            self.on_set_language(&SetLanguage { language }, window, cx);
        }
        cx.notify();
    }

    fn on_report_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "enter" || event.keystroke.modifiers.modified() {
            return;
        }
        if self
            .report
            .as_ref()
            .is_some_and(|report| report.result.is_some())
        {
            self.copy_result(cx);
            self.dismiss_report(window, cx);
            cx.stop_propagation();
        }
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
        let replace_tooltip = SharedString::from(self.t("report.replace"));
        let close_tooltip = SharedString::from(self.t("report.close"));
        let can_replace = report.target.is_some();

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
                .when(can_replace, |row| {
                    row.child(
                        Button::new(("report-replace", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::Replace))
                            .tooltip(replace_tooltip.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.replace_from_report(Some(index), window, cx)
                            })),
                    )
                })
        });

        let result = report.result.as_ref().map(|result| {
            let copied = report.copied == Some(RESULT_COPIED);
            let body = div()
                .id("report-result")
                .flex_shrink(1.)
                .min_h_0()
                .overflow_y_scroll()
                .text_sm()
                .font_family(mono.clone())
                .child(SelectableText::new(
                    "report-result-text",
                    result.shown.clone(),
                ));
            let truncated = result.truncated.then(|| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(self.t("report.truncated"))
            });
            let copy_label = if copied {
                self.t("report.copied")
            } else {
                self.t("report.copy")
            };
            let actions = h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("report-result-copy")
                        .small()
                        .primary()
                        .icon(Icon::new(if copied { Lucide::Check } else { Lucide::Copy }))
                        .label(copy_label)
                        .on_click(cx.listener(|this, _, _, cx| this.copy_result(cx))),
                )
                .child(
                    Button::new("report-result-replace")
                        .small()
                        .icon(Icon::new(Lucide::Replace))
                        .label(self.t("report.replace"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.replace_from_report(None, window, cx)
                        })),
                )
                .child(
                    Button::new("report-result-tab")
                        .small()
                        .icon(Icon::new(Lucide::FilePlus))
                        .label(self.t("report.new_tab"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_result_in_new_tab(window, cx)
                        })),
                );
            (body, truncated, actions)
        });
        let (result_body, truncated, actions) = match result {
            Some((body, truncated, actions)) => (Some(body), truncated, Some(actions)),
            None => (None, None, None),
        };

        let panel = v_flex()
            .id("report-panel")
            .absolute()
            .left(px(style::FLOAT_INSET))
            .bottom(px(style::FLOAT_INSET))
            .min_w(px(300.))
            .max_w(relative(0.6))
            .max_h(relative(0.5))
            .p_3()
            .gap_2()
            .rounded(px(style::FLOAT_RADIUS))
            .border_1()
            .border_color(border)
            .bg(popover)
            .shadow_lg()
            .occlude()
            .track_focus(&self.report_focus)
            .on_key_down(cx.listener(Self::on_report_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.report_focus.focus(window, cx)),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_report(cx)))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .flex_none()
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
            .children(rows)
            .children(result_body)
            .children(truncated)
            .children(actions);
        Some(panel.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{RESULT_SHOWN_BYTES, RESULT_SHOWN_LINES, shown_prefix};

    #[test]
    fn short_results_are_shown_whole() {
        assert_eq!(shown_prefix("a: 1\nb: 2\n"), "a: 1\nb: 2\n");
    }

    #[test]
    fn long_results_are_cut_at_a_line_or_a_char_boundary() {
        let many_lines = "x\n".repeat(RESULT_SHOWN_LINES + 5);
        let shown = shown_prefix(&many_lines);
        assert_eq!(shown.lines().count(), RESULT_SHOWN_LINES);
        assert!(!shown.ends_with('\n'));

        let wide = "中".repeat(RESULT_SHOWN_BYTES);
        let shown = shown_prefix(&wide);
        assert!(shown.len() <= RESULT_SHOWN_BYTES && shown.len() > RESULT_SHOWN_BYTES - 3);
    }
}
