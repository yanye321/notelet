//! 「合并行…」「拆分行…」与「加前缀 / 后缀…」的参数浮窗。
//!
//! 浮在编辑区左下角：分隔符输入框、常用分隔符、选项，下面是结果预览。回车执行，Esc 或点外面关闭。
//! 执行时把参数存进设置（下次打开还在），再交给算子 `join_lines_custom` / `split_lines_custom`，
//! 所以原地替换、结果浮窗与撤销都和别的算子一样。算子本身在 `notelet_core::textops`。

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement as _, MouseButton, ParentElement as _, SharedString, Styled as _, Subscription,
    Window, div, px,
};
use notelet_core::textops::{
    AffixOptions, FilterOptions, JoinOptions, JoinQuote, JoinWrap, OpScope, SplitOptions, affix,
    filter, join, split,
};

use super::{Workbench, style};

/// 预览最多取输入的前这么多行。
const SAMPLE_LINES: usize = 20;
/// 预览最多取输入的前这么多字节。
const SAMPLE_BYTES: usize = 4096;
/// 过滤时命中行数按整个输入数，输入超过这么多字节就按预览样本数。
const COUNT_BYTES: usize = 1 << 20;
/// 预览最多显示这么多字符。
const PREVIEW_CHARS: usize = 160;
/// 预览最多显示这么多行。
const PREVIEW_ROWS: usize = 4;

/// 浮窗对应的算子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineToolKind {
    Join,
    Split,
    /// 加前缀 / 后缀：有两个输入框，第一个是前缀。
    Affix,
    /// 保留或删除含某文本的行：输入框是要找的文本。
    Filter,
}

/// 浮窗的状态。
pub(super) struct LineTool {
    kind: LineToolKind,
    /// 分隔符；加前缀 / 后缀时是前缀。
    input: Entity<InputState>,
    /// 后缀输入框，只有加前缀 / 后缀有。
    suffix_input: Option<Entity<InputState>>,
    pub(super) join: JoinOptions,
    pub(super) splitting: SplitOptions,
    pub(super) affixing: AffixOptions,
    pub(super) filtering: FilterOptions,
    /// 输入文本的开头一段，预览用。
    sample: String,
    /// 数命中行数用的文本，只有过滤用。
    counted: String,
    /// 刚复制过结果；参数一改就恢复。
    copied: bool,
    _subscriptions: Vec<Subscription>,
}

/// 合并的常用分隔符：显示名（`None` 取词条）与实际值。空串是直接拼接。
const JOIN_PRESETS: [(Option<&str>, &str); 7] = [
    (None, " "),
    (None, ""),
    (Some(","), ","),
    (Some(", "), ", "),
    (Some(";"), ";"),
    (Some("|"), "|"),
    (None, "\\t"),
];

/// 拆分的常用分隔符。第一项空串表示按空白拆。
const SPLIT_PRESETS: [(Option<&str>, &str); 5] = [
    (None, ""),
    (Some(","), ","),
    (Some(";"), ";"),
    (Some("|"), "|"),
    (None, "\\t"),
];

/// 取输入开头的一段做预览样本。
fn sample_of(text: &str) -> String {
    let mut end = text.len().min(SAMPLE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    head.split('\n')
        .take(SAMPLE_LINES)
        .collect::<Vec<_>>()
        .join("\n")
}

/// 预览文本：最多 [`PREVIEW_ROWS`] 行、[`PREVIEW_CHARS`] 个字符，超出的用省略号。
fn clip_preview(text: &str) -> String {
    let mut out = String::new();
    let mut rows = 1;
    for (chars, c) in text.chars().enumerate() {
        if c == '\n' {
            rows += 1;
            if rows > PREVIEW_ROWS {
                out.push('…');
                return out;
            }
        }
        if chars >= PREVIEW_CHARS {
            out.push('…');
            return out;
        }
        out.push(c);
    }
    out
}

impl Workbench {
    /// 打开参数浮窗；输入范围与算子一致（选区，没有选区时整篇）。
    pub(super) fn open_line_tool(
        &mut self,
        kind: LineToolKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.close_report(cx);
        self.time_tool = None;

        let selection = editor
            .read(cx)
            .selections(cx)
            .first()
            .cloned()
            .unwrap_or_default();
        let input = Self::input_range(editor.read(cx), OpScope::Document, selection, cx)
            .map(|range| editor.read(cx).text_in(range, cx))
            .unwrap_or_default();
        let sample = sample_of(&input);
        // 命中行数按整个输入数；太大时每敲一个字都重算太慢，退回按预览样本数。
        let counted = if kind == LineToolKind::Filter && input.len() <= COUNT_BYTES {
            input
        } else {
            sample.clone()
        };

        let placeholder = self.t(match kind {
            LineToolKind::Join => "line_tool.join_placeholder",
            LineToolKind::Split => "line_tool.split_placeholder",
            LineToolKind::Affix => "line_tool.prefix_placeholder",
            LineToolKind::Filter => "line_tool.filter_placeholder",
        });
        let first = match kind {
            LineToolKind::Join => self.settings.join.separator.clone(),
            LineToolKind::Split => self.settings.split.separator.clone(),
            LineToolKind::Affix => self.settings.affix.prefix.clone(),
            LineToolKind::Filter => self.settings.filter.pattern.clone(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |input, cx| input.set_value(first, window, cx));
        let mut subscriptions = vec![cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = input.read(cx).value().to_string();
                    this.set_line_tool_separator(value, cx);
                }
                InputEvent::PressEnter { .. } => this.apply_line_tool(window, cx),
                _ => {}
            },
        )];

        let suffix_input = (kind == LineToolKind::Affix).then(|| {
            let placeholder = self.t("line_tool.suffix_placeholder");
            let suffix = self.settings.affix.suffix.clone();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            input.update(cx, |input, cx| input.set_value(suffix, window, cx));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        this.change_line_tool(|tool| tool.affixing.suffix = value, cx);
                    }
                    InputEvent::PressEnter { .. } => this.apply_line_tool(window, cx),
                    _ => {}
                },
            ));
            input
        });

        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.line_tool = Some(LineTool {
            kind,
            input,
            suffix_input,
            join: self.settings.join.clone(),
            splitting: self.settings.split.clone(),
            affixing: self.settings.affix.clone(),
            filtering: self.settings.filter.clone(),
            sample,
            counted,
            copied: false,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }
    pub(super) fn close_line_tool(&mut self, cx: &mut Context<Self>) {
        if self.line_tool.take().is_some() {
            cx.notify();
        }
    }

    /// 关闭浮窗，焦点交还编辑区。
    pub(super) fn dismiss_line_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.line_tool.is_some() {
            self.close_line_tool(cx);
            self.focus_content(window, cx);
        }
    }

    fn set_line_tool_separator(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(tool) = self.line_tool.as_mut() else {
            return;
        };
        tool.copied = false;
        match tool.kind {
            LineToolKind::Join => tool.join.separator = value,
            LineToolKind::Split => tool.splitting.separator = value,
            LineToolKind::Affix => tool.affixing.prefix = value,
            LineToolKind::Filter => tool.filtering.pattern = value,
        }
        cx.notify();
    }

    /// 点常用分隔符：填进输入框。
    fn pick_line_tool_separator(
        &mut self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self.line_tool.as_ref() else {
            return;
        };
        let input = tool.input.clone();
        input.update(cx, |input, cx| {
            input.set_value(value.to_string(), window, cx)
        });
        self.set_line_tool_separator(value.to_string(), cx);
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn change_line_tool(
        &mut self,
        change: impl FnOnce(&mut LineTool),
        cx: &mut Context<Self>,
    ) {
        if let Some(tool) = self.line_tool.as_mut() {
            change(tool);
            tool.copied = false;
            cx.notify();
        }
    }

    /// 按当前参数处理整个输入，结果复制到剪贴板，不改原文，浮窗保持打开。
    pub(super) fn copy_line_tool_result(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.line_tool.as_ref() else {
            return;
        };
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let selection = editor
            .read(cx)
            .selections(cx)
            .first()
            .cloned()
            .unwrap_or_default();
        let Some(range) = Self::input_range(editor.read(cx), OpScope::Document, selection, cx)
        else {
            return;
        };
        let text = editor.read(cx).text_in(range, cx);
        let result = match tool.kind {
            LineToolKind::Split => split(&text, &tool.splitting)
                .map_err(|error| notelet_core::i18n::t_args(self.locale, error.key, &error.args)),
            LineToolKind::Join => Ok(join(&text, &tool.join)),
            LineToolKind::Affix => Ok(affix(&text, &tool.affixing)),
            LineToolKind::Filter => filter(&text, &tool.filtering)
                .map(|result| result.text)
                .map_err(|error| notelet_core::i18n::t_args(self.locale, error.key, &error.args)),
        };

        match result {
            Ok(result) => {
                cx.write_to_clipboard(ClipboardItem::new_string(result));
                self.change_line_tool(|_| {}, cx);
                if let Some(tool) = self.line_tool.as_mut() {
                    tool.copied = true;
                }
            }
            Err(message) => self.set_status(message, cx),
        }
    }
    /// 存下参数并执行算子。
    pub(super) fn apply_line_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tool) = self.line_tool.take() else {
            return;
        };
        let (join, splitting, affixing, filtering, id) = (
            tool.join.clone(),
            tool.splitting.clone(),
            tool.affixing.clone(),
            tool.filtering.clone(),
            match tool.kind {
                LineToolKind::Join => "join_lines_custom",
                LineToolKind::Split => "split_lines_custom",
                LineToolKind::Affix => "affix_lines_custom",
                LineToolKind::Filter => "filter_lines_custom",
            },
        );
        drop(tool);

        self.update_settings(cx, |settings| {
            settings.join = join;
            settings.split = splitting;
            settings.affix = affixing;
            settings.filter = filtering;
        });
        self.focus_content(window, cx);
        self.run_op_by_id(id, window, cx);
    }

    /// 按当前参数算出预览；正则写错时返回错误说明。
    fn line_tool_preview(&self, tool: &LineTool) -> Result<String, String> {
        match tool.kind {
            LineToolKind::Split => split(&tool.sample, &tool.splitting)
                .map_err(|error| notelet_core::i18n::t_args(self.locale, error.key, &error.args)),
            LineToolKind::Join => Ok(join(&tool.sample, &tool.join)),
            LineToolKind::Affix => Ok(affix(&tool.sample, &tool.affixing)),
            LineToolKind::Filter => filter(&tool.sample, &tool.filtering)
                .map(|result| result.text)
                .map_err(|error| notelet_core::i18n::t_args(self.locale, error.key, &error.args)),
        }
    }

    pub(super) fn render_line_tool(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tool = self.line_tool.as_ref()?;
        let theme = cx.theme();
        let (border, popover, muted, danger, mono) = (
            theme.border,
            theme.popover,
            theme.muted_foreground,
            theme.danger,
            theme.mono_font_family.clone(),
        );
        let t = |key: &str| SharedString::from(self.t(key));

        let (title, presets, separator) = match tool.kind {
            LineToolKind::Split => (
                t("line_tool.split_title"),
                SPLIT_PRESETS.as_slice(),
                tool.splitting.separator.as_str(),
            ),
            LineToolKind::Join => (
                t("line_tool.join_title"),
                JOIN_PRESETS.as_slice(),
                tool.join.separator.as_str(),
            ),
            LineToolKind::Affix => (t("line_tool.affix_title"), [].as_slice(), ""),
            LineToolKind::Filter => (t("line_tool.filter_title"), [].as_slice(), ""),
        };

        let preset_row = (!presets.is_empty()).then(|| {
            h_flex()
                .gap_1()
                .flex_wrap()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("line_tool.presets")),
                )
                .children(presets.iter().enumerate().map(|(index, (name, value))| {
                    let label = match (name, *value) {
                        (Some(name), _) => SharedString::from(*name),
                        (None, " ") => t("line_tool.space"),
                        (None, "") if tool.kind == LineToolKind::Join => t("line_tool.concat"),
                        (None, "") => t("line_tool.whitespace"),
                        (None, _) => t("line_tool.tab"),
                    };
                    let value = *value;
                    Button::new(("line-tool-preset", index))
                        .ghost()
                        .xsmall()
                        .selected(separator == value)
                        .label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_line_tool_separator(value, window, cx)
                        }))
                }))
        });

        let flag = |id: &'static str, label: &str, on: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .selected(on)
                .label(SharedString::from(label.to_string()))
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        if tool.kind == LineToolKind::Filter {
            let options = &tool.filtering;
            rows.push(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        flag(
                            "line-tool-keep",
                            &self.t("line_tool.filter_keep"),
                            options.keep,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(|tool| tool.filtering.keep = true, cx)
                        })),
                    )
                    .child(
                        flag(
                            "line-tool-delete",
                            &self.t("line_tool.filter_delete"),
                            !options.keep,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(|tool| tool.filtering.keep = false, cx)
                        })),
                    )
                    .child(
                        flag("line-tool-regex", &self.t("line_tool.regex"), options.regex)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_line_tool(
                                    |tool| tool.filtering.regex = !tool.filtering.regex,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        flag(
                            "line-tool-nocase",
                            &self.t("line_tool.ignore_case"),
                            options.ignore_case,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(
                                |tool| tool.filtering.ignore_case = !tool.filtering.ignore_case,
                                cx,
                            )
                        })),
                    )
                    .into_any_element(),
            );
        } else if tool.kind == LineToolKind::Affix {
            rows.push(
                h_flex()
                    .gap_1()
                    .child(
                        flag(
                            "line-tool-skip",
                            &self.t("line_tool.skip_lines"),
                            tool.affixing.skip_empty,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(
                                |tool| tool.affixing.skip_empty = !tool.affixing.skip_empty,
                                cx,
                            )
                        })),
                    )
                    .into_any_element(),
            );
        } else if tool.kind == LineToolKind::Split {
            let options = &tool.splitting;
            rows.push(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        flag("line-tool-regex", &self.t("line_tool.regex"), options.regex)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_line_tool(
                                    |tool| tool.splitting.regex = !tool.splitting.regex,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        flag(
                            "line-tool-trim",
                            &self.t("line_tool.trim_parts"),
                            options.trim,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(
                                |tool| tool.splitting.trim = !tool.splitting.trim,
                                cx,
                            )
                        })),
                    )
                    .child(
                        flag(
                            "line-tool-skip",
                            &self.t("line_tool.skip_parts"),
                            options.skip_empty,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(
                                |tool| tool.splitting.skip_empty = !tool.splitting.skip_empty,
                                cx,
                            )
                        })),
                    )
                    .into_any_element(),
            );
        } else {
            let options = &tool.join;
            rows.push(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        flag(
                            "line-tool-trim",
                            &self.t("line_tool.trim_lines"),
                            options.trim,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(|tool| tool.join.trim = !tool.join.trim, cx)
                        })),
                    )
                    .child(
                        flag(
                            "line-tool-skip",
                            &self.t("line_tool.skip_lines"),
                            options.skip_empty,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_line_tool(
                                |tool| tool.join.skip_empty = !tool.join.skip_empty,
                                cx,
                            )
                        })),
                    )
                    .into_any_element(),
            );

            let quotes = [
                (JoinQuote::None, t("line_tool.none")),
                (JoinQuote::Double, SharedString::from("\"\"")),
                (JoinQuote::Single, SharedString::from("''")),
            ];
            rows.push(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("line_tool.quote")),
                    )
                    .children(
                        quotes
                            .into_iter()
                            .enumerate()
                            .map(|(index, (quote, label))| {
                                Button::new(("line-tool-quote", index))
                                    .ghost()
                                    .xsmall()
                                    .selected(options.quote == quote)
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.change_line_tool(|tool| tool.join.quote = quote, cx)
                                    }))
                            }),
                    )
                    .child(
                        div()
                            .ml_2()
                            .text_xs()
                            .text_color(muted)
                            .child(t("line_tool.wrap")),
                    )
                    .children(
                        [
                            (JoinWrap::None, t("line_tool.none")),
                            (JoinWrap::Square, SharedString::from("[ ]")),
                            (JoinWrap::Paren, SharedString::from("( )")),
                            (JoinWrap::Brace, SharedString::from("{ }")),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (wrap, label))| {
                            Button::new(("line-tool-wrap", index))
                                .ghost()
                                .xsmall()
                                .selected(options.wrap == wrap)
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_line_tool(|tool| tool.join.wrap = wrap, cx)
                                }))
                        }),
                    )
                    .into_any_element(),
            );
        }

        let hits = (tool.kind == LineToolKind::Filter)
            .then(|| filter(&tool.counted, &tool.filtering).ok())
            .flatten()
            .filter(|_| !tool.filtering.pattern.is_empty())
            .map(|result| {
                div().text_xs().text_color(muted).child(SharedString::from(
                    notelet_core::i18n::t_args(
                        self.locale,
                        "line_tool.filter_hits",
                        &[
                            ("matched", result.matched.to_string()),
                            ("total", result.total.to_string()),
                        ],
                    ),
                ))
            });
        let preview = match self.line_tool_preview(tool) {
            Ok(text) => div()
                .text_xs()
                .font_family(mono)
                .child(SharedString::from(clip_preview(&text))),
            Err(message) => div()
                .text_xs()
                .text_color(danger)
                .child(SharedString::from(message)),
        };

        let panel = v_flex()
            .id("line-tool")
            .absolute()
            .left(px(style::FLOAT_INSET))
            .bottom(px(style::FLOAT_INSET))
            .w(px(420.))
            .max_w(gpui_kit::relative(0.8))
            .p_3()
            .gap_2()
            .rounded(px(style::FLOAT_RADIUS))
            .border_1()
            .border_color(border)
            .bg(popover)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_line_tool(cx)))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_medium().child(title))
                    .child(
                        Button::new("line-tool-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Close))
                            .tooltip(t("report.close"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dismiss_line_tool(window, cx)
                            })),
                    ),
            )
            .child(Input::new(&tool.input).small())
            .children(
                tool.suffix_input
                    .as_ref()
                    .map(|input| Input::new(input).small()),
            )
            .children(preset_row)
            .children(rows)
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("line_tool.preview")),
                    )
                    .child(preview)
                    .children(hits),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("line-tool-copy")
                            .small()
                            .icon(Icon::new(if tool.copied {
                                Lucide::Check
                            } else {
                                Lucide::Copy
                            }))
                            .label(t(if tool.copied {
                                "report.copied"
                            } else {
                                "line_tool.copy"
                            }))
                            .tooltip(t("line_tool.copy_tooltip"))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_line_tool_result(cx))),
                    )
                    .child(
                        Button::new("line-tool-apply")
                            .small()
                            .primary()
                            .label(t("line_tool.apply"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply_line_tool(window, cx)),
                            ),
                    ),
            );
        Some(panel.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{PREVIEW_CHARS, clip_preview, sample_of};

    #[test]
    fn sample_is_limited_in_lines_and_bytes() {
        let text = "ab\n".repeat(100);
        assert_eq!(sample_of(&text).lines().count(), 20);

        let wide = "中".repeat(5000);
        assert!(sample_of(&wide).len() <= 4096);
    }

    #[test]
    fn preview_is_clipped_by_chars_and_rows() {
        assert_eq!(clip_preview("a\nb"), "a\nb");
        assert!(clip_preview(&"x".repeat(PREVIEW_CHARS + 10)).ends_with('…'));
        assert_eq!(clip_preview("1\n2\n3\n4\n5\n6"), "1\n2\n3\n4…");
    }
}
