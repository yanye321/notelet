//! Markdown 预览与语言选择。
//!
//! Markdown 标签有三种显示方式：编辑、分屏、预览，存在标签的 `preview` 字段里，重启后恢复。
//! 预览只为活动标签创建，切回编辑或切走标签即释放；编辑后 300 ms 防抖重新解析。
//! 只显示预览时焦点放在预览上，键盘输入不会落到看不见的编辑器里。

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use notelet_core::session::PreviewMode;
use notelet_shell::{Edit, MarkdownPreview, MarkdownPreviewEvent};
use uuid::Uuid;

use super::{ChangeLanguage, CyclePreview, SetLanguage, SetPreview, Workbench};

/// 编辑后重新解析预览的防抖时间。
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(300);

/// 语言选择里列出的语言，与 tree-sitter feature 对应。
pub(super) const LANGUAGES: [&str; 15] = [
    "plain",
    "markdown",
    "json",
    "yaml",
    "toml",
    "sql",
    "bash",
    "python",
    "go",
    "rust",
    "javascript",
    "typescript",
    "java",
    "html",
    "css",
];

impl Workbench {
    /// 标签能否预览：Markdown，且不在大文件模式。
    pub(super) fn can_preview(&self, id: Uuid) -> bool {
        !self.large.contains(&id) && self.tab(id).is_some_and(|tab| tab.language == "markdown")
    }

    /// 活动标签实际的显示方式；不能预览的标签总是编辑。
    pub(super) fn preview_mode(&self) -> PreviewMode {
        let Some(tab) = self.session.active_tab() else {
            return PreviewMode::Edit;
        };
        if self.can_preview(tab.id) {
            tab.preview
        } else {
            PreviewMode::Edit
        }
    }

    pub(super) fn set_preview_mode(
        &mut self,
        mode: PreviewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.session.active else {
            return;
        };
        if !self.can_preview(id) {
            let message = self.t("status.preview_markdown_only");
            self.set_status(message, cx);
            return;
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.preview = mode;
        }

        self.compare = None;
        self.settings_open = false;
        self.sync_preview(cx);
        self.focus_content(window, cx);
        self.refresh_menus(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// 按活动标签的显示方式创建或释放预览。
    pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let wanted = self
            .session
            .active
            .filter(|_| self.preview_mode().shows_preview());
        let Some(id) = wanted else {
            self.preview = None;
            self.preview_subscription = None;
            self.preview_task = None;
            return;
        };
        if self
            .preview
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            return;
        }

        let text = self
            .editors
            .get(&id)
            .map(|editor| editor.read(cx).text(cx))
            .unwrap_or_default();
        let preview = cx.new(|cx| MarkdownPreview::new(&text, cx));
        let subscription = cx.subscribe(&preview, move |this, _, event, cx| match event {
            MarkdownPreviewEvent::Scrolled(offset) => {
                if let Some(editor) = this.editors.get(&id) {
                    let offset = *offset;
                    editor.update(cx, |editor, cx| editor.scroll_to_offset(offset, cx));
                }
            }
            MarkdownPreviewEvent::TaskToggled { marker, checked } => {
                this.toggle_task(id, marker.clone(), *checked, cx);
            }
        });
        self.preview = Some((id, preview));
        self.preview_subscription = Some(subscription);
    }

    /// 编辑器滚动后，分屏的预览跟着把同一块滚到顶部。
    pub(super) fn sync_preview_scroll(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.preview_mode() != PreviewMode::Split {
            return;
        }
        let Some((current, preview)) = &self.preview else {
            return;
        };
        if *current != id {
            return;
        }
        let Some(editor) = self.editors.get(&id) else {
            return;
        };
        let offset = editor.read(cx).top_offset(cx);
        preview.read(cx).scroll_to_source(offset, cx);
    }

    /// 在预览里点了任务框：改写原文里的 `[ ]` / `[x]`，光标不动，预览立即刷新。
    pub(super) fn toggle_task(
        &mut self,
        id: Uuid,
        marker: std::ops::Range<usize>,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };
        let old = editor.read(cx).text_in(marker.clone(), cx);
        let mark = if checked { "x" } else { " " };
        let (range, text) = match old.as_str() {
            "[ ]" | "[x]" | "[X]" => (marker, format!("[{mark}]")),
            " " | "x" | "X" => (marker, mark.to_string()),
            _ => {
                log::warn!("task marker {marker:?} is {old:?}, not a checkbox");
                return;
            }
        };

        let carets = editor.read(cx).carets(cx);
        let len = text.len();
        let updated = self.window_handle.update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                editor.apply_edits(
                    vec![Edit {
                        range,
                        text,
                        selection: 0..len,
                    }],
                    window,
                    cx,
                );
                // 替换前后长度相同，原来的光标位置仍然有效。
                editor.restore_carets(&carets, cx);
            });
        });
        if let Err(error) = updated {
            log::warn!("toggling a task: {error}");
            return;
        }

        if let Some((_, preview)) = &self.preview {
            let text = editor.read(cx).text(cx);
            preview.update(cx, |preview, cx| preview.set_text(&text, cx));
        }
    }

    /// 编辑后防抖刷新预览。
    pub(super) fn schedule_preview_update(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self
            .preview
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            return;
        }

        self.preview_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                let Some((current, preview)) = this.preview.clone() else {
                    return;
                };
                let Some(editor) = this.editors.get(&current) else {
                    return;
                };
                let text = editor.read(cx).text(cx);
                preview.update(cx, |preview, cx| preview.set_text(&text, cx));
            })
            .ok();
        }));
    }

    /// 把焦点交给当前显示的内容：设置页、对比视图、只显示的预览，否则给编辑器。
    /// 焦点落在没显示的元素上时，快捷键与菜单命令都会失效。
    pub fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_focus.focus(window, cx);
            return;
        }
        if self.compare.is_some() {
            self.root_focus.focus(window, cx);
            return;
        }
        if self.preview_mode() == PreviewMode::Preview
            && let Some((_, preview)) = &self.preview
        {
            let handle = gpui_kit::Focusable::focus_handle(preview.read(cx), cx);
            handle.focus(window, cx);
            return;
        }
        self.focus_editor(window, cx);
    }

    pub(super) fn on_cycle_preview(
        &mut self,
        _: &CyclePreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .session
            .active_tab()
            .map(|tab| tab.preview)
            .unwrap_or_default();
        self.set_preview_mode(current.next(), window, cx);
    }

    pub(super) fn on_set_preview(
        &mut self,
        action: &SetPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_preview_mode(action.mode, window, cx);
    }

    /// 编辑区：按显示方式排出编辑器与预览。
    pub(super) fn render_editor_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let editor = self.active_editor().cloned();
        let preview = self.preview.as_ref().map(|(_, preview)| preview.clone());
        match (self.preview_mode(), preview) {
            (PreviewMode::Split, Some(preview)) => h_flex()
                .size_full()
                .child(div().flex_1().min_w_0().h_full().children(editor))
                .child(div().w(px(1.)).h_full().bg(cx.theme().border))
                .child(div().flex_1().min_w_0().h_full().child(preview))
                .into_any_element(),
            (PreviewMode::Preview, Some(preview)) => {
                div().size_full().child(preview).into_any_element()
            }
            _ => div().size_full().children(editor).into_any_element(),
        }
    }

    /// 状态栏右侧的三态切换按钮，只对能预览的标签显示。
    pub(super) fn render_preview_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.session.active?;
        if !self.can_preview(id) {
            return None;
        }

        let current = self.preview_mode();
        let entity = cx.entity();
        let button = |key: &str, icon: gpui_kit::assets::IconName, mode: PreviewMode| {
            let entity = entity.clone();
            Button::new(SharedString::from(format!("preview-{key}")))
                .icon(Icon::new(icon))
                .ghost()
                .xsmall()
                .selected(current == mode)
                .tooltip(SharedString::from(self.t(key)))
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| this.set_preview_mode(mode, window, cx));
                })
        };
        Some(
            h_flex()
                .gap_0p5()
                .child(button(
                    "command.preview_edit",
                    gpui_kit::assets::IconName::Pencil,
                    PreviewMode::Edit,
                ))
                .child(button(
                    "command.preview_split",
                    gpui_kit::assets::IconName::Columns2,
                    PreviewMode::Split,
                ))
                .child(button(
                    "command.preview_only",
                    gpui_kit::assets::IconName::BookOpen,
                    PreviewMode::Preview,
                ))
                .into_any_element(),
        )
    }

    /// 状态栏里的语言名，点击选择语言。
    pub(super) fn render_language_button(
        &self,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let hover = cx.theme().muted;
        div()
            .id("status-language")
            .flex_shrink_0()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(label)
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| {
                    this.on_change_language(&ChangeLanguage, window, cx)
                });
            })
    }

    // ----- 语言 -----

    pub(super) fn on_set_language(
        &mut self,
        action: &SetLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.session.active else {
            return;
        };
        if self.large.contains(&id) {
            let message = self.t("status.large_file");
            self.set_status(message, cx);
            return;
        }

        if let Some(tab) = self.tab_mut(id) {
            tab.language = action.language.to_string();
        }
        if let Some(editor) = self.editors.get(&id) {
            editor.update(cx, |editor, cx| editor.set_language(action.language, cx));
        }
        self.sync_preview(cx);
        self.focus_content(window, cx);
        self.refresh_menus(cx);
        self.schedule_save(cx);
        cx.notify();
    }
}
