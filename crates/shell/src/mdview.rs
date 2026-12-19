//! Markdown 预览适配器：把 gpui-kit 的 `TextView` 包成业务需要的最小接口。原生渲染，不用 WebView。
//!
//! 预览按需创建：只有切到分屏或预览时才建，切回编辑即释放。

use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement as _,
    Render, Styled as _, Window, div,
};

/// Markdown 预览：只读，可选中复制。只显示预览时把焦点交给它（见 [`Focusable`]），
/// 键盘输入才不会落到看不见的编辑器上。
pub struct MarkdownPreview {
    state: Entity<TextViewState>,
}

impl MarkdownPreview {
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| {
            TextViewState::markdown(text, cx)
                .selectable(true)
                .scrollable(true)
        });
        Self { state }
    }

    /// 替换预览的 Markdown 源文本，重新解析。
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.set_text(text, cx));
    }
}

impl Focusable for MarkdownPreview {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle().clone()
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .px_6()
            .py_4()
            .child(TextView::new(&self.state).size_full())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::MarkdownPreview;

    #[gpui_kit::test]
    fn preview_text_can_be_replaced(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let preview = cx.new(|cx| MarkdownPreview::new("# a", cx));
        preview.update(cx, |preview, cx| preview.set_text("# b\n\n- [ ] task", cx));
        cx.run_until_parked();
    }
}
