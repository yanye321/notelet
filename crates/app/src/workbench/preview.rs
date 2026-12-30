//! Markdown 预览与语言选择。
//!
//! Markdown 标签有三种显示方式：编辑、分屏、预览，存在标签的 `preview` 字段里，重启后恢复。
//! 预览只为活动标签创建，切回编辑或切走标签即释放；编辑后 300 ms 防抖重新解析。
//! 只显示预览时焦点放在预览上，键盘输入不会落到看不见的编辑器里。

use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex, h_resizable, resizable_panel,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use notelet_core::session::PreviewMode;
use notelet_core::session::TabId;
use notelet_shell::{
    Edit, MarkdownPreview, MarkdownPreviewEvent, NetworkConfig, PreviewMenuLabels, TextEditor,
};

use super::{ChangeLanguage, CyclePreview, SetLanguage, SetPreview, Workbench};

/// 分屏时编辑器与预览各自最窄的宽度。
const SPLIT_MIN_WIDTH: f32 = 200.;

/// 编辑后重新解析预览的防抖时间。
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(300);
/// 一边带动滚动后，这么久之内另一边报的滚动当作同步的回声，不反过来同步。
const SCROLL_ECHO: Duration = Duration::from_millis(200);

/// 分屏时带动滚动的一边。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScrollDriver {
    Editor,
    Preview,
}

/// 语言选择里列出的语言，与 tree-sitter feature 对应。
pub(crate) const LANGUAGES: [&str; 26] = [
    "plain",
    "markdown",
    "json",
    "yaml",
    "toml",
    "ini",
    "sql",
    "bash",
    "powershell",
    "batch",
    "python",
    "go",
    "rust",
    "javascript",
    "typescript",
    "java",
    "c",
    "cpp",
    "php",
    "lua",
    "html",
    "xml",
    "css",
    "make",
    "cmake",
    "diff",
];

impl Workbench {
    /// 标签能否预览：Markdown，且不在大文件模式。
    pub(super) fn can_preview(&self, id: TabId) -> bool {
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
        self.hide_pages();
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
            self.apply_preview_base_dir(cx);
            self.apply_preview_network(cx);
            return;
        }

        let text = self
            .editors
            .get(&id)
            .map(|editor| editor.read(cx).text(cx))
            .unwrap_or_default();
        let labels = self.preview_menu_labels();
        let preview = cx.new(|cx| {
            let mut preview = MarkdownPreview::new(&text, cx);
            preview.set_menu_labels(labels);
            preview
        });
        let subscription = cx.subscribe(&preview, move |this, _, event, cx| match event {
            MarkdownPreviewEvent::Scrolled => {
                if this.take_scroll_lead(ScrollDriver::Preview) {
                    this.sync_editor_scroll(id, cx);
                }
            }
            MarkdownPreviewEvent::TaskToggled { marker, checked } => {
                this.toggle_task(id, marker.clone(), *checked, cx);
            }
        });
        self.preview = Some((id, preview));
        self.preview_subscription = Some(subscription);
        self.apply_preview_zoom(cx);
        self.apply_preview_base_dir(cx);
        self.apply_preview_network(cx);
    }

    /// 预览右键菜单的文案。
    pub(super) fn preview_menu_labels(&self) -> PreviewMenuLabels {
        PreviewMenuLabels {
            copy: self.t("command.copy").into(),
            copy_markdown: self.t("command.copy_markdown").into(),
            select_all: self.t("command.select_all").into(),
        }
    }

    /// 把「加载网络图片」的设置交给预览：关闭时传 None，预览不联网。
    pub(super) fn apply_preview_network(&mut self, cx: &mut Context<Self>) {
        let Some((_, preview)) = &self.preview else {
            return;
        };
        let config = self.settings.network_images.then(|| NetworkConfig {
            dir: self.data.image_cache_dir(),
            max_bytes: u64::from(self.settings.image_cache_mb) * 1024 * 1024,
            max_age_days: self.settings.image_cache_days,
        });
        preview.update(cx, |preview, cx| preview.set_network(config, cx));
    }

    /// 把当前文件所在目录交给预览，相对路径的图片按它解析；另存为后目录会变，所以每次同步都调用。
    fn apply_preview_base_dir(&mut self, cx: &mut Context<Self>) {
        let Some((id, preview)) = &self.preview else {
            return;
        };
        let dir = self
            .tab(*id)
            .and_then(|tab| tab.file_path())
            .and_then(|path| path.parent());
        preview.update(cx, |preview, cx| preview.set_base_dir(dir, cx));
    }

    /// 分屏时的编辑器与预览，以及每个顶层块在编辑器里的起始行。不在分屏时为 `None`。
    fn split_pair(&self, id: TabId, cx: &Context<Self>) -> Option<SplitPair> {
        if self.preview_mode() != PreviewMode::Split {
            return None;
        }
        let (current, preview) = self.preview.as_ref()?;
        if *current != id {
            return None;
        }
        let editor = self.editors.get(&id)?;
        let rows = {
            let editor = editor.read(cx);
            preview
                .read(cx)
                .block_starts()
                .into_iter()
                .map(|offset| editor.row_of(offset, cx))
                .collect()
        };
        let total = editor.read(cx).line_count(cx);
        Some(SplitPair {
            editor: editor.clone(),
            preview: preview.clone(),
            rows,
            total,
        })
    }
    /// 一边滚动时记下由它带动；另一边因为被同步而报的滚动（如预览在最后一屏被夹到底）在
    /// [`SCROLL_ECHO`] 内不再反过来同步，否则会把刚滚的那一边拉回去，表现为回弹。
    /// 返回这次滚动要不要同步到另一边。只比较时间，不用定时器。
    pub(super) fn take_scroll_lead(&mut self, side: ScrollDriver) -> bool {
        let now = Instant::now();
        if let Some((driver, at)) = self.scroll_driver
            && driver != side
            && now.duration_since(at) < SCROLL_ECHO
        {
            return false;
        }
        self.scroll_driver = Some((side, now));
        true
    }
    /// 编辑器滚动后，分屏的预览跟着滚：顶部是同一块，块内滚过的比例也一样。
    pub(super) fn sync_preview_scroll(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(SplitPair {
            editor,
            preview,
            rows,
            total,
        }) = self.split_pair(id, cx)
        else {
            return;
        };
        // 编辑器滚到底时预览也滚到底：两边的总高度不成比例，按块对齐顶部的话到不了底。
        if editor.read(cx).is_scrolled_to_end(cx) {
            preview.update(cx, |preview, cx| preview.scroll_to_end(cx));
            return;
        }
        let top = editor.read(cx).top_row(cx);
        let (block, fraction) = block_at_row(&rows, total, top);
        preview.update(cx, |preview, cx| {
            preview.scroll_to_block(block, fraction, cx)
        });
    }

    /// 预览滚动后，编辑器跟着滚，换算方式与 [`Self::sync_preview_scroll`] 相反。
    pub(super) fn sync_editor_scroll(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(SplitPair {
            editor,
            preview,
            rows,
            total,
        }) = self.split_pair(id, cx)
        else {
            return;
        };
        // 预览滚到底时编辑器也滚到底，原因同上。
        if preview.read(cx).is_scrolled_to_end(cx) {
            editor.update(cx, |editor, cx| editor.scroll_to_end(cx));
            return;
        }
        let (block, fraction) = preview.read(cx).top_block(cx);
        let row = row_at_block(&rows, total, block, fraction);
        editor.update(cx, |editor, cx| editor.scroll_to_row(row, cx));
    }
    /// 在预览里点了任务框：改写原文里的 `[ ]` / `[x]`，光标不动，预览立即刷新。
    pub(super) fn toggle_task(
        &mut self,
        id: TabId,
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
    pub(super) fn schedule_preview_update(&mut self, id: TabId, cx: &mut Context<Self>) {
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
        // 对话框（重命名、转到行）的输入框有焦点时不抢。快速双击标签时，第二次松开鼠标会在对话框
        // 画出来之前落到标签上，激活标签又想把焦点给编辑器。
        if self
            .dialog_focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
        {
            return;
        }
        if self.settings_open {
            self.settings_focus.focus(window, cx);
            return;
        }
        if self.history_open {
            self.focus_history(window, cx);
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
        // 按住 Ctrl 滚动滚轮缩放：只拦编辑器上的滚轮，预览照常滚动。
        let wheel = self.render_zoom_wheel_layer(cx);
        match (self.preview_mode(), preview) {
            // 中间的分隔条可以拖动，调整编辑器与预览的宽度。
            (PreviewMode::Split, Some(preview)) => h_resizable("preview-split")
                .with_state(&self.preview_split)
                .child(
                    resizable_panel()
                        .size_range(px(SPLIT_MIN_WIDTH)..Pixels::MAX)
                        .child(
                            div()
                                .relative()
                                .size_full()
                                .children(editor)
                                .children(wheel),
                        ),
                )
                .child(
                    resizable_panel()
                        .size_range(px(SPLIT_MIN_WIDTH)..Pixels::MAX)
                        .child(div().size_full().child(preview)),
                )
                .into_any_element(),
            (PreviewMode::Preview, Some(preview)) => {
                div().size_full().child(preview).into_any_element()
            }
            _ => div()
                .relative()
                .size_full()
                .children(editor)
                .children(wheel)
                .into_any_element(),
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

        let markdown_preview = self.settings.markdown_preview;
        if let Some(tab) = self.tab_mut(id) {
            if action.language == "markdown" && tab.language != "markdown" {
                tab.preview = markdown_preview;
            }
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

/// 分屏同步用到的两边，以及每个顶层块在编辑器里的起始行与编辑器的总行数。
struct SplitPair {
    editor: Entity<TextEditor>,
    preview: Entity<MarkdownPreview>,
    rows: Vec<usize>,
    total: usize,
}

/// 第 `block` 块所占的行：从它的起始行到下一块的起始行（最后一块到文末）。
fn block_rows(rows: &[usize], total: usize, block: usize) -> (f64, f64) {
    let start = rows.get(block).copied().unwrap_or(0);
    let end = rows.get(block + 1).copied().unwrap_or(total).max(start + 1);
    (start as f64, end as f64)
}

/// 编辑器顶部的行（可带小数）落在哪一块，以及在块内的比例。
fn block_at_row(rows: &[usize], total: usize, top: f64) -> (usize, f64) {
    let block = rows
        .partition_point(|&row| row as f64 <= top)
        .saturating_sub(1);
    let (start, end) = block_rows(rows, total, block);
    (block, ((top - start) / (end - start)).clamp(0.0, 1.0))
}

/// 预览顶部的块与块内比例换算成编辑器的行。
fn row_at_block(rows: &[usize], total: usize, block: usize, fraction: f64) -> f64 {
    let (start, end) = block_rows(rows, total, block);
    start + fraction * (end - start)
}

#[cfg(test)]
mod tests {
    use super::{block_at_row, row_at_block};

    #[test]
    fn rows_and_blocks_convert_both_ways() {
        // 三块：第 0、4、10 行开始，共 20 行。
        let rows = [0, 4, 10];
        assert_eq!(block_at_row(&rows, 20, 0.0), (0, 0.0));
        assert_eq!(block_at_row(&rows, 20, 2.0), (0, 0.5));
        assert_eq!(block_at_row(&rows, 20, 7.0), (1, 0.5));
        assert_eq!(block_at_row(&rows, 20, 15.0), (2, 0.5));

        for top in [0.0, 1.5, 4.0, 9.9, 12.25] {
            let (block, fraction) = block_at_row(&rows, 20, top);
            let back = row_at_block(&rows, 20, block, fraction);
            assert!((back - top).abs() < 1e-9, "{top} -> {back}");
        }
    }
}
