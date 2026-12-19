//! Markdown 预览适配器：把 gpui-kit 的 `TextView` 包成业务需要的最小接口。原生渲染，不用 WebView。
//!
//! - 段落内的单个换行按硬换行显示（见 `notelet_core::markdown`），不要求行尾两个空格；
//! - 对外的偏移都是原文（编辑器里的文本）的字节偏移，内部换算到补过空格的预览源文本；
//! - 滚动同步按块对齐：预览的每一行列表项是一个顶层块（段落、标题、列表、表格、代码块）。
//!
//! 预览按需创建：只有切到分屏或预览时才建，切回编辑即释放。

use std::ops::Range;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ListOffset, ParentElement as _, Render, Styled as _, Task, Window, div, px,
};
use notelet_core::markdown::{HardBreaks, with_hard_breaks};

/// 预览发出的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownPreviewEvent {
    /// 用户滚动了预览；值是顶部那一块在原文里的起点。
    Scrolled(usize),
    /// 用户点了任务框：`marker` 是原文里的 `[ ]` / `[x]`，`checked` 是点击后的状态。
    TaskToggled { marker: Range<usize>, checked: bool },
}

/// Markdown 预览：只读，可选中复制。只显示预览时把焦点交给它（见 [`Focusable`]），
/// 键盘输入才不会落到看不见的编辑器上。
pub struct MarkdownPreview {
    state: Entity<TextViewState>,
    source: HardBreaks,
    /// 每个顶层块在预览源文本里的起点，升序。
    blocks: Vec<usize>,
    /// 任务框点击从渲染线程外的回调送来，在这里转成事件。
    task_tx: mpsc::UnboundedSender<(Range<usize>, bool)>,
    _task_rx: Task<()>,
}

impl EventEmitter<MarkdownPreviewEvent> for MarkdownPreview {}

impl MarkdownPreview {
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        let source = with_hard_breaks(text);
        let blocks = block_starts(&source.text);
        let state = cx.new(|cx| {
            TextViewState::markdown(&source.text, cx)
                .selectable(true)
                .scrollable(true)
        });

        // 列表的滚动回调在列表内部借用期间调用，推迟到之后再读滚动位置。
        let weak = cx.entity().downgrade();
        state
            .read(cx)
            .list_state()
            .set_scroll_handler(move |_, _, cx| {
                let weak = weak.clone();
                cx.defer(move |cx| {
                    weak.update(cx, |this, cx| {
                        if let Some(offset) = this.top_offset(cx) {
                            cx.emit(MarkdownPreviewEvent::Scrolled(offset));
                        }
                    })
                    .ok();
                });
            });

        let (task_tx, mut task_rx) = mpsc::unbounded::<(Range<usize>, bool)>();
        let task_rx = cx.spawn(async move |this, cx| {
            while let Some((marker, checked)) = task_rx.next().await {
                let alive = this.update(cx, |this, cx| {
                    let start = this.source.to_source(marker.start);
                    let end = this.source.to_source(marker.end);
                    cx.emit(MarkdownPreviewEvent::TaskToggled {
                        marker: start..end,
                        checked,
                    });
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        Self {
            state,
            source,
            blocks,
            task_tx,
            _task_rx: task_rx,
        }
    }

    /// 替换预览的 Markdown 源文本，重新解析。
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.source = with_hard_breaks(text);
        self.blocks = block_starts(&self.source.text);
        let source = self.source.text.clone();
        self.state
            .update(cx, |state, cx| state.set_text(&source, cx));
    }

    /// 把原文 `offset` 所在的块滚到顶部。
    pub fn scroll_to_source(&self, offset: usize, cx: &App) {
        let preview_offset = self.source.to_preview(offset);
        let block = self
            .blocks
            .partition_point(|&start| start <= preview_offset)
            .saturating_sub(1);
        let list = self.state.read(cx).list_state();
        if list.item_count() == 0 {
            return;
        }
        let item_ix = block.min(list.item_count() - 1);
        if list.logical_scroll_top().item_ix == item_ix {
            return;
        }
        list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }

    /// 顶部那一块在原文里的起点。
    fn top_offset(&self, cx: &App) -> Option<usize> {
        let item_ix = self
            .state
            .read(cx)
            .list_state()
            .logical_scroll_top()
            .item_ix;
        let start = self.blocks.get(item_ix).copied()?;
        Some(self.source.to_source(start))
    }
}

/// 顶层块在 `text` 里的起点。解析失败时只有一块。
fn block_starts(text: &str) -> Vec<usize> {
    let options = markdown::ParseOptions::gfm();
    let Ok(root) = markdown::to_mdast(text, &options) else {
        return vec![0];
    };
    let starts: Vec<usize> = root
        .children()
        .into_iter()
        .flatten()
        .filter_map(|node| node.position().map(|position| position.start.offset))
        .collect();
    if starts.is_empty() { vec![0] } else { starts }
}

impl Focusable for MarkdownPreview {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle().clone()
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let task_tx = self.task_tx.clone();
        // 容器限定高度并裁剪，预览在自己的列表里滚动，不会撑出去压住状态栏。
        div().size_full().min_h_0().overflow_hidden().child(
            TextView::new(&self.state)
                .scrollable(true)
                .selectable(true)
                .size_full()
                .px_6()
                .py_4()
                .on_task_toggle(move |event, _, _| {
                    // 预览已释放时发送失败，忽略即可。
                    let _ = task_tx.unbounded_send((event.marker_range(), event.checked()));
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::{MarkdownPreview, block_starts};

    #[gpui_kit::test]
    fn preview_text_can_be_replaced(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let preview = cx.new(|cx| MarkdownPreview::new("# a", cx));
        preview.update(cx, |preview, cx| preview.set_text("# b\n\n- [ ] task", cx));
        cx.run_until_parked();
    }

    #[test]
    fn blocks_start_at_each_top_level_node() {
        let text = "# 标题\n\n段落一\n段落二\n\n- a\n- b\n";
        let starts = block_starts(text);
        assert_eq!(starts.len(), 3);
        assert_eq!(&text[starts[1]..starts[1] + "段落一".len()], "段落一");
        assert_eq!(&text[starts[2]..starts[2] + 1], "-");
    }
}
