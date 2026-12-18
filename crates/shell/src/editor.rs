//! 编辑器适配器：把 gpui-kit 的 `EditorState` 包成业务需要的最小接口。
//!
//! 偏移量一律是 UTF-8 字节偏移，与 `notelet-core` 的光标模型一致。

use std::ops::Range;

use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, RopeExt as _, TabSize, default_context_menu,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};

/// 编辑器发出的事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// 文本被用户或程序修改。
    Changed,
}

/// 右键菜单里附加的一项，排在内置的剪切 / 复制 / 粘贴之前。
pub struct MenuItem {
    pub label: SharedString,
    pub action: Box<dyn Action>,
}

/// 一次替换：把 `range` 换成 `text`，之后选中 `selection`（相对 `text` 的起点）。
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// 代码编辑器。业务代码只经这里读写文本与选区。
pub struct TextEditor {
    state: Entity<EditorState>,
    menu_items: Vec<MenuItem>,
    _subscription: Subscription,
}

impl EventEmitter<TextEditorEvent> for TextEditor {}

impl TextEditor {
    /// 新建编辑器。`language` 是 tree-sitter 语言名，如 `json`、`plain`。
    pub fn new(language: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = SharedString::from(language.to_string());
        let text = SharedString::from(text.to_string());
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .default_value(text)
        });
        // gpui-fast 0.1.23 在 Windows 上有一个出帧问题：输入法组合（WM_IME_COMPOSITION）改动文本后，
        // 窗口被标记为待重绘却没有唤醒平台出帧，界面要等到下一次别的输入才刷新。
        // 这里在每次文本变化后、当前事件处理结束时，显式请求下一帧。
        // TODO(upstream)：上游修复后删除。
        let subscription =
            cx.subscribe_in(&state, window, |_, _, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }

                cx.emit(TextEditorEvent::Changed);
                cx.spawn_in(window, async move |_, cx| {
                    cx.update(|window, _| {
                        window.refresh();
                        window.on_next_frame(|_, _| {});
                    })
                    .ok();
                })
                .detach();
            });

        Self {
            state,
            menu_items: Vec::new(),
            _subscription: subscription,
        }
    }

    /// 设置右键菜单的附加项。
    pub fn set_menu_items(&mut self, items: Vec<MenuItem>) {
        self.menu_items = items;
    }

    /// 全文。会复制整篇文本，只在需要时调用。
    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).text().to_string()
    }

    /// 全文的字节长度。
    pub fn len(&self, cx: &App) -> usize {
        self.state.read(cx).text().len()
    }

    /// 全文是否为空。
    pub fn is_empty(&self, cx: &App) -> bool {
        self.len(cx) == 0
    }

    /// 取 `range` 内的文本。
    pub fn text_in(&self, range: Range<usize>, cx: &App) -> String {
        let rope = self.state.read(cx).text();
        let end = range.end.min(rope.len());
        let start = range.start.min(end);
        rope.slice(start..end).to_string()
    }

    /// 所有选区，主选区在前，其余按文本顺序。
    pub fn selections(&self, cx: &App) -> Vec<Range<usize>> {
        self.state
            .read(cx)
            .selections()
            .into_iter()
            .map(|(range, _)| range)
            .collect()
    }

    /// `offset` 所在行的范围，不含行尾换行符。
    pub fn line_range_at(&self, offset: usize, cx: &App) -> Range<usize> {
        let rope = self.state.read(cx).text();
        let row = rope.offset_to_point(offset).row;
        rope.line_start_offset(row)..rope.line_end_offset(row)
    }

    /// 应用一组替换并重新选中结果。`edits` 的范围基于修改前的文档，互不重叠。
    ///
    /// gpui-kit 1.0 没有公开「一次替换多个范围」的接口，这里逐个替换：
    /// 单个选区时撤销是一步；多个选区时每个选区各占一步撤销。
    pub fn apply_edits(
        &mut self,
        mut edits: Vec<Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }

        // 从文档末尾往前替换，前面的范围不受影响。
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
        let mut selections = Vec::with_capacity(edits.len());
        let mut shift: isize = 0;
        self.state.update(cx, |state, cx| {
            for edit in edits.iter() {
                state.set_selected_range(edit.range.clone(), cx);
                state.replace(edit.text.clone(), window, cx);
            }
        });

        // 替换完成后，按修改后的文档计算每个新选区。edits 已按起点倒序，这里正序累计偏移。
        for edit in edits.iter().rev() {
            let start = (edit.range.start as isize + shift) as usize;
            selections.push((
                start + edit.selection.start..start + edit.selection.end,
                false,
            ));
            shift += edit.text.len() as isize - edit.range.len() as isize;
        }
        self.state
            .update(cx, |state, cx| state.set_selections(selections, cx));
    }

    /// 在主光标处插入文本并选中插入的内容。
    pub fn insert_at_cursor(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.state.read(cx).selected_range().start;
        let len = text.len();
        self.apply_edits(
            vec![Edit {
                range: cursor..cursor,
                text: text.to_string(),
                selection: 0..len,
            }],
            window,
            cx,
        );
    }

    /// 滚动视图，单位像素：`dx` 向右为正，`dy` 向下为正。用于性能验证。
    pub fn scroll_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if dy != 0.0 {
                state.scroll_by_y_f64(-f64::from(dy), cx);
            }
            if dx != 0.0 {
                let mut offset = state.scroll_offset();
                offset.x -= gpui_kit::px(dx);
                state.set_scroll_offset(offset, cx);
            }
            cx.notify();
        });
    }

    /// 全文行数。
    pub fn line_count(&self, cx: &App) -> usize {
        self.state.read(cx).text().lines_len()
    }

    /// 让编辑器获得焦点。
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.focus(window, cx));
    }
}

impl Focusable for TextEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for TextEditor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<(SharedString, Box<dyn Action>)> = self
            .menu_items
            .iter()
            .map(|item| (item.label.clone(), item.action.boxed_clone()))
            .collect();
        let state = self.state.clone();

        let editor = Editor::new(&self.state)
            .bordered(false)
            .h_full()
            .context_menu(move |menu: NativeMenu, _, cx| {
                let mut menu = menu;
                for (label, action) in &items {
                    menu = menu.menu(label.clone(), action.boxed_clone());
                }
                if !items.is_empty() {
                    menu = menu.separator();
                }
                default_context_menu(menu, state.read(cx).context_menu_capabilities())
            });

        div().size_full().child(editor)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::input::Undo;

    use super::{Edit, TextEditor};

    fn edit(range: std::ops::Range<usize>, text: &str) -> Edit {
        Edit {
            range,
            text: text.to_string(),
            selection: 0..text.len(),
        }
    }

    #[gpui_kit::test]
    fn single_edit_reselects_and_undoes_in_one_step(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) =
            cx.add_window_view(|window, cx| TextEditor::new("plain", "x b\na y", window, cx));

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.apply_edits(vec![edit(2..5, "B\nA")], window, cx);
            });
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "x B\nA y");
            assert_eq!(editor.selections(cx), vec![2..5]);
        });

        cx.dispatch_action(Undo);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| assert_eq!(editor.text(cx), "x b\na y"));
    }

    #[gpui_kit::test]
    fn multi_edit_shifts_later_selections(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) =
            cx.add_window_view(|window, cx| TextEditor::new("plain", "ab cd", window, cx));

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.apply_edits(vec![edit(0..2, "xxxx"), edit(3..5, "y")], window, cx);
            });
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "xxxx y");
            let mut selections = editor.selections(cx);
            selections.sort_by_key(|range| range.start);
            assert_eq!(selections, vec![0..4, 5..6]);
        });

        // gpui-kit 1.0 没有公开的多范围替换接口，每个范围各占一步撤销。
        cx.dispatch_action(Undo);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| assert_eq!(editor.text(cx), "ab y"));
    }
}
