//! 主视图：编辑器加一行状态栏。文本处理算子从右键菜单触发。

use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Action, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, px,
};
use notelet_core::i18n;
use notelet_core::textops::{OpInput, OpOutput, OpParams, OpScope, SystemEnv, TextOp, registry};
use notelet_shell::{Edit, MenuItem, TextEditor};

/// 执行一个文本处理算子，`id` 对应 [`TextOp::id`]。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct RunTextOp {
    pub id: &'static str,
}

pub struct Workbench {
    locale: &'static str,
    editor: Entity<TextEditor>,
    ops: Vec<Box<dyn TextOp>>,
    status: SharedString,
}

impl Workbench {
    /// `initial` 为启动时要显示的文本，或打开失败时的错误（词条键与路径）。
    pub fn new(
        locale: &'static str,
        language: &str,
        initial: Result<String, (&'static str, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (text, status) = match initial {
            Ok(text) => (text, SharedString::default()),
            Err((key, path)) => (
                String::new(),
                i18n::t_args(locale, key, &[("path", path)]).into(),
            ),
        };

        let ops = registry();
        let items = ops
            .iter()
            .map(|op| MenuItem {
                label: i18n::t(locale, op.label_key()).into(),
                action: Box::new(RunTextOp { id: op.id() }),
            })
            .collect();
        let editor = cx.new(|cx| {
            let mut editor = TextEditor::new(language, &text, window, cx);
            editor.set_menu_items(items);
            editor
        });

        Self {
            locale,
            editor,
            ops,
            status,
        }
    }

    pub fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    pub fn editor(&self) -> &Entity<TextEditor> {
        &self.editor
    }

    fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = text.into();
        cx.notify();
    }

    /// 按算子的 [`OpScope`] 决定一个选区对应的输入范围；`None` 表示该算子此时不可用。
    fn input_range(
        &self,
        scope: OpScope,
        selection: Range<usize>,
        cx: &Context<Self>,
    ) -> Option<Range<usize>> {
        if !selection.is_empty() {
            return Some(selection);
        }

        let editor = self.editor.read(cx);
        match scope {
            OpScope::Selection => None,
            OpScope::Line => Some(editor.line_range_at(selection.start, cx)),
            OpScope::Document => Some(0..editor.len(cx)),
            OpScope::Cursor => Some(selection),
        }
    }

    /// 选中 → 处理 → 写回并重新选中。多个选区时每个选区独立执行；`Report` 只取主选区。
    fn run_op(&mut self, action: &RunTextOp, window: &mut Window, cx: &mut Context<Self>) {
        let Some(op) = self.ops.iter().find(|op| op.id() == action.id) else {
            return;
        };
        let scope = op.scope();
        let selections = self.editor.read(cx).selections(cx);

        let mut edits = Vec::new();
        let mut report = None;
        for (index, selection) in selections.into_iter().enumerate() {
            let Some(range) = self.input_range(scope, selection, cx) else {
                if index == 0 {
                    let message = i18n::t(self.locale, "error.selection_required");
                    self.set_status(message, cx);
                    return;
                }
                continue;
            };
            let text = match scope {
                OpScope::Cursor => String::new(),
                _ => self.editor.read(cx).text_in(range.clone(), cx),
            };

            let params = OpParams::default();
            let input = OpInput {
                text: &text,
                params: &params,
                env: &SystemEnv,
            };
            let output = match op.apply(input) {
                Ok(output) => output,
                Err(error) => {
                    let message = i18n::t_args(self.locale, error.key, &error.args);
                    self.set_status(message, cx);
                    return;
                }
            };

            match output {
                OpOutput::Replace { text, selection } => {
                    let selection = selection.unwrap_or(0..text.len());
                    edits.push(Edit {
                        range,
                        text,
                        selection,
                    });
                }
                OpOutput::Insert { text } => {
                    let len = text.len();
                    edits.push(Edit {
                        range: range.end..range.end,
                        text,
                        selection: 0..len,
                    });
                }
                OpOutput::Report { items } => {
                    if index == 0 {
                        report = Some(items);
                    }
                }
                OpOutput::NewTab { .. } => {
                    // TODO(M1)：多标签就绪后在新标签中打开。
                    let message = i18n::t(self.locale, "error.new_tab_unavailable");
                    self.set_status(message, cx);
                    return;
                }
            }
        }

        if let Some(items) = report {
            let line = items
                .iter()
                .map(|item| format!("{}: {}", i18n::t(self.locale, item.key), item.value))
                .collect::<Vec<_>>()
                .join("  ·  ");
            self.set_status(line, cx);
        } else {
            self.set_status(SharedString::default(), cx);
        }

        self.editor
            .update(cx, |editor, cx| editor.apply_edits(edits, window, cx));
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_bar = div()
            .h(px(24.))
            .px_2()
            .flex()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .border_t_1()
            .border_color(theme.border)
            .child(self.status.clone());

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::run_op))
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .child(status_bar)
    }
}
