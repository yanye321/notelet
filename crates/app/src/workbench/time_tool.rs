//! 「插入时间…」的格式浮窗。
//!
//! 浮在编辑区左下角：格式输入框（strftime 写法）、常用格式、此刻的预览。回车插入，Esc 或点外面关闭；
//! 也可以只复制不插入，或把当前格式设为「插入当前时间」的默认格式。插入时按浮窗里的格式调算子
//! `insert_now`，所以选中插入的内容、一步撤销都和别的算子一样。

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
use notelet_core::textops::{OpEnv as _, SystemEnv, format_local_time};

use super::{Workbench, style};

/// 常用格式：词条键与 strftime 格式串。
const PRESETS: [(&str, &str); 7] = [
    ("time_tool.iso", "%Y-%m-%dT%H:%M:%S%:z"),
    ("time_tool.datetime", "%Y-%m-%d %H:%M:%S"),
    ("time_tool.date", "%Y-%m-%d"),
    ("time_tool.time", "%H:%M:%S"),
    ("time_tool.compact", "%Y%m%d_%H%M%S"),
    ("time_tool.millis", "%Y-%m-%d %H:%M:%S%.3f"),
    ("time_tool.rfc2822", "%a, %d %b %Y %H:%M:%S %z"),
];

/// 浮窗的状态。
pub(super) struct TimeTool {
    input: Entity<InputState>,
    pub(super) format: String,
    /// 刚复制过；格式一改就恢复。
    copied: bool,
    _subscription: Subscription,
}

/// 按格式串格式化此刻的本地时间；格式串有误时返回 `None`。
fn format_now(pattern: &str) -> Option<String> {
    let env = SystemEnv;
    format_local_time(env.now().with_timezone(&env.local_offset()), pattern)
}

impl Workbench {
    /// 打开格式浮窗，格式初始是设置里的默认格式。
    pub(super) fn open_time_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_editor().is_none() {
            return;
        }
        self.close_report(cx);
        self.line_tool = None;

        let format = self.settings.time_format.clone();
        let placeholder = self.t("time_tool.placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |input, cx| input.set_value(format.clone(), window, cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = input.read(cx).value().to_string();
                    this.set_time_tool_format(value, cx);
                }
                InputEvent::PressEnter { .. } => this.apply_time_tool(window, cx),
                _ => {}
            },
        );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });

        self.time_tool = Some(TimeTool {
            input,
            format,
            copied: false,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn close_time_tool(&mut self, cx: &mut Context<Self>) {
        if self.time_tool.take().is_some() {
            cx.notify();
        }
    }

    /// 关闭浮窗，焦点交还编辑区。
    pub(super) fn dismiss_time_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.time_tool.is_some() {
            self.close_time_tool(cx);
            self.focus_content(window, cx);
        }
    }

    pub(super) fn set_time_tool_format(&mut self, value: String, cx: &mut Context<Self>) {
        if let Some(tool) = self.time_tool.as_mut() {
            tool.format = value;
            tool.copied = false;
            cx.notify();
        }
    }

    fn pick_time_format(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tool) = self.time_tool.as_ref() else {
            return;
        };
        let input = tool.input.clone();
        input.update(cx, |input, cx| {
            input.set_value(value.to_string(), window, cx)
        });
        self.set_time_tool_format(value.to_string(), cx);
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 格式有误时在状态栏提示并返回 `false`，浮窗保持打开。
    fn time_tool_format_ok(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tool) = self.time_tool.as_ref() else {
            return false;
        };
        if format_now(&tool.format).is_some() {
            return true;
        }
        let message = self.t("time_tool.invalid");
        self.set_status(message, cx);
        false
    }

    /// 复制此刻的时间，不插入，浮窗保持打开。
    pub(super) fn copy_time_tool_result(&mut self, cx: &mut Context<Self>) {
        if !self.time_tool_format_ok(cx) {
            return;
        }
        let Some(tool) = self.time_tool.as_mut() else {
            return;
        };
        let Some(text) = format_now(&tool.format) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        tool.copied = true;
        cx.notify();
    }

    /// 把当前格式设为「插入当前时间」的默认格式。
    pub(super) fn set_time_tool_default(&mut self, cx: &mut Context<Self>) {
        if !self.time_tool_format_ok(cx) {
            return;
        }
        let Some(format) = self.time_tool.as_ref().map(|tool| tool.format.clone()) else {
            return;
        };
        self.update_settings(cx, |settings| settings.time_format = format);
        let message = self.t("time_tool.default_saved");
        self.set_status(message, cx);
    }

    /// 按浮窗里的格式在光标处插入此刻的时间。
    pub(super) fn apply_time_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.time_tool_format_ok(cx) {
            return;
        }
        let Some(tool) = self.time_tool.take() else {
            return;
        };
        let format = tool.format.clone();
        drop(tool);

        self.set_status(String::new(), cx);
        self.focus_content(window, cx);
        self.run_op_with_time_format("insert_now", format, window, cx);
    }

    pub(super) fn render_time_tool(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tool = self.time_tool.as_ref()?;
        let theme = cx.theme();
        let (border, popover, muted, danger, mono) = (
            theme.border,
            theme.popover,
            theme.muted_foreground,
            theme.danger,
            theme.mono_font_family.clone(),
        );
        let t = |key: &str| SharedString::from(self.t(key));

        let preset_row = h_flex()
            .gap_1()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("time_tool.presets")),
            )
            .children(PRESETS.iter().enumerate().map(|(index, (key, value))| {
                let value = *value;
                Button::new(("time-tool-preset", index))
                    .ghost()
                    .xsmall()
                    .selected(tool.format == value)
                    .label(t(key))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_time_format(value, window, cx)
                    }))
            }));

        let preview = match format_now(&tool.format) {
            Some(text) => div()
                .text_sm()
                .font_family(mono)
                .child(SharedString::from(text)),
            None => div()
                .text_sm()
                .text_color(danger)
                .child(t("time_tool.invalid")),
        };

        let panel = v_flex()
            .id("time-tool")
            .absolute()
            .left(px(style::FLOAT_INSET))
            .bottom(px(style::FLOAT_INSET))
            .w(px(440.))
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
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_time_tool(cx)))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_sm().font_medium().child(t("time_tool.title")))
                    .child(
                        Button::new("time-tool-close")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Close))
                            .tooltip(t("report.close"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dismiss_time_tool(window, cx)
                            })),
                    ),
            )
            .child(Input::new(&tool.input).small())
            .child(preset_row)
            .child(div().text_xs().text_color(muted).child(t("time_tool.hint")))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("time_tool.preview")),
                    )
                    .child(preview),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        Button::new("time-tool-default")
                            .ghost()
                            .small()
                            .label(t("time_tool.set_default"))
                            .on_click(cx.listener(|this, _, _, cx| this.set_time_tool_default(cx))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("time-tool-copy")
                                    .small()
                                    .icon(Icon::new(if tool.copied {
                                        Lucide::Check
                                    } else {
                                        Lucide::Copy
                                    }))
                                    .label(t(if tool.copied {
                                        "report.copied"
                                    } else {
                                        "time_tool.copy"
                                    }))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.copy_time_tool_result(cx)
                                        }),
                                    ),
                            )
                            .child(
                                Button::new("time-tool-apply")
                                    .small()
                                    .primary()
                                    .label(t("time_tool.insert"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_time_tool(window, cx)
                                    })),
                            ),
                    ),
            );
        Some(panel.into_any_element())
    }
}
