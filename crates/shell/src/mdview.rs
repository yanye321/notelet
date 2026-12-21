//! Markdown 预览适配器：把 gpui-kit 的 `TextView` 包成业务需要的最小接口。原生渲染，不用 WebView。
//!
//! - 段落内的单个换行按硬换行显示（见 `notelet_core::markdown`），不要求行尾两个空格；
//! - 对外的偏移都是原文（编辑器里的文本）的字节偏移，内部换算到补过空格的预览源文本；
//! - 滚动同步按块对齐：预览的列表每一项是一个顶层块（段落、标题、列表、表格、代码块），
//!   块内按比例对齐，滚动是连续的，不会一块一块地跳。
//!
//! 预览按需创建：只有切到分屏或预览时才建，切回编辑即释放。

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::math::{BlockMathPlugin, InlineMathPlugin};
use crate::mermaid::MermaidPlugin;
use crate::netimg::{NetworkConfig, NetworkImages};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Image,
    ImageFormat, ImageSource, IntoElement, ListOffset, ParentElement as _, Render, Styled as _,
    Subscription, Task, Window, div, px,
};
use notelet_core::markdown::{HardBreaks, with_hard_breaks};
use notelet_core::md_image::{ImageTarget, resolve_image};

/// 预览发出的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownPreviewEvent {
    /// 用户滚动了预览，见 [`MarkdownPreview::top_block`]。程序调用 [`MarkdownPreview::scroll_to_block`] 不发。
    Scrolled,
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
    /// 正文缩放倍数，1.0 为默认大小。标题、列表、间距都按正文字号等比，代码块字号由主题的等宽字号决定。
    scale: f32,
    /// 当前文件所在目录，相对路径的图片按它解析。草稿为 None。
    base_dir: Option<PathBuf>,
    /// 解码过的 data: 图片，按地址缓存，免得每帧重新解码。
    data_images: DataImages,
    /// 网络图片的下载与缓存；设置里没打开时为 None，网络图片显示替代文字。
    network: Option<NetworkImages>,
    /// 网络图片下载完成的信号发到这里，转成重绘。
    net_tx: mpsc::UnboundedSender<()>,
    _net_rx: Task<()>,
    /// 上次看到的滚动位置，用来判断是否真的滚动了。
    last_top: ListOffset,
    /// 任务框点击从渲染线程外的回调送来，在这里转成事件。
    task_tx: mpsc::UnboundedSender<(Range<usize>, bool)>,
    _task_rx: Task<()>,
    _scrolled: Subscription,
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

        // 其它原因的重绘（如键盘翻页、文本更新后的重排）也比对一次滚动位置。
        let scrolled = cx.observe(&state, |this, _, cx| this.report_scroll(cx));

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

        let (net_tx, mut net_rx) = mpsc::unbounded::<()>();
        let net_rx = cx.spawn(async move |this, cx| {
            while net_rx.next().await.is_some() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });

        Self {
            state,
            source,
            blocks,
            scale: 1.,
            base_dir: None,
            data_images: DataImages::default(),
            network: None,
            net_tx,
            _net_rx: net_rx,
            last_top: ListOffset::default(),
            task_tx,
            _task_rx: task_rx,
            _scrolled: scrolled,
        }
    }

    /// 设置相对路径图片的基准目录（当前文件所在目录，草稿传 None）。
    pub fn set_base_dir(&mut self, dir: Option<&Path>, cx: &mut Context<Self>) {
        if self.base_dir.as_deref() == dir {
            return;
        }

        self.base_dir = dir.map(Path::to_path_buf);
        cx.notify();
    }

    /// 设置网络图片：None 表示不加载（预览不联网），Some 为缓存位置与清理上限。设置没变时什么也不做。
    pub fn set_network(&mut self, config: Option<NetworkConfig>, cx: &mut Context<Self>) {
        if self.network.as_ref().map(NetworkImages::config) == config.as_ref() {
            return;
        }

        self.network = config.map(|config| NetworkImages::new(config, self.net_tx.clone()));
        cx.notify();
    }

    /// 设置正文缩放倍数（1.0 为默认大小）。
    pub fn set_scale(&mut self, scale: f32, cx: &mut Context<Self>) {
        if scale == self.scale {
            return;
        }

        self.scale = scale;
        cx.notify();
    }

    /// 替换预览的 Markdown 源文本，重新解析。
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.source = with_hard_breaks(text);
        self.blocks = block_starts(&self.source.text);
        let source = self.source.text.clone();
        self.state
            .update(cx, |state, cx| state.set_text(&source, cx));
    }

    /// 滚动位置变了就发 [`MarkdownPreviewEvent::Scrolled`]。
    fn report_scroll(&mut self, cx: &mut Context<Self>) {
        let top = self.state.read(cx).list_state().logical_scroll_top();
        if top != self.last_top {
            self.last_top = top;
            cx.emit(MarkdownPreviewEvent::Scrolled);
        }
    }

    /// 每个顶层块在原文里的起点，升序。
    pub fn block_starts(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .map(|&start| self.source.to_source(start))
            .collect()
    }

    /// 顶部那一块的序号，以及已经滚过了它的几分之几（0 到 1）。
    pub fn top_block(&self, cx: &App) -> (usize, f64) {
        let list = self.state.read(cx).list_state();
        let top = list.logical_scroll_top();
        let height = list
            .bounds_for_item(top.item_ix)
            .map_or(0.0, |bounds| f64::from(f32::from(bounds.size.height)));
        let fraction = if height > 0.0 {
            (f64::from(f32::from(top.offset_in_item)) / height).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (top.item_ix, fraction)
    }

    /// 把第 `block` 块滚到顶部，再往下滚它高度的 `fraction`。不发 [`MarkdownPreviewEvent::Scrolled`]。
    pub fn scroll_to_block(&mut self, block: usize, fraction: f64, cx: &mut Context<Self>) {
        let list = self.state.read(cx).list_state().clone();
        let count = list.item_count();
        if count == 0 {
            return;
        }
        let item_ix = block.min(count - 1);
        // 还没排版过的块不知道高度，先滚到块首，下次同步时再细调。
        let height = list
            .bounds_for_item(item_ix)
            .map_or(0.0, |bounds| f64::from(f32::from(bounds.size.height)));
        let target = ListOffset {
            item_ix,
            offset_in_item: px((height * fraction.clamp(0.0, 1.0)) as f32),
        };
        if list.logical_scroll_top() == target {
            return;
        }
        list.scroll_to(target);
        self.last_top = list.logical_scroll_top();
        self.state.update(cx, |_, cx| cx.notify());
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

/// 解码过的 `data:` 图片缓存。解码失败也记下，不重复尝试。
type DataImages = Arc<Mutex<HashMap<String, Option<Arc<Image>>>>>;

/// 把文档里的图片地址换成 gpui 能加载的来源。网络图片与解析不了的地址指向一个不存在的文件，
/// 预览里显示为破图。
fn image_source(
    url: &str,
    base_dir: Option<&Path>,
    data_images: &DataImages,
    network: Option<&NetworkImages>,
) -> ImageSource {
    let broken = || ImageSource::from(PathBuf::new());
    match resolve_image(url, base_dir) {
        ImageTarget::Local(path) => ImageSource::from(path),
        ImageTarget::Data { extension, bytes } => {
            let Ok(mut cache) = data_images.lock() else {
                return broken();
            };
            let image = cache.entry(url.to_string()).or_insert_with(|| {
                let format = match extension.as_str() {
                    "png" => ImageFormat::Png,
                    "jpg" => ImageFormat::Jpeg,
                    "gif" => ImageFormat::Gif,
                    "webp" => ImageFormat::Webp,
                    "bmp" => ImageFormat::Bmp,
                    "svg" => ImageFormat::Svg,
                    _ => return None,
                };
                Some(Arc::new(Image::from_bytes(format, bytes)))
            });
            match image {
                Some(image) => ImageSource::Image(image.clone()),
                None => broken(),
            }
        }
        ImageTarget::Remote => network
            .and_then(|network| network.source(url))
            .unwrap_or_else(broken),
        ImageTarget::Unresolved => broken(),
    }
}

impl Focusable for MarkdownPreview {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle().clone()
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let task_tx = self.task_tx.clone();
        // TextView 自己处理滚轮，不经列表的滚动回调，也不通知谁，但滚动会让窗口重绘、本视图重新渲染，
        // 在这里比对滚动位置。
        self.report_scroll(cx);
        // 容器限定高度并裁剪，预览在自己的列表里滚动，不会撑出去压住状态栏。
        let scale = self.scale;
        let base_dir = self.base_dir.clone();
        let data_images = self.data_images.clone();
        let network = self.network.clone();
        let body = cx.theme().font_size;
        div()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .when(scale != 1., |this| this.text_size(body * scale))
            .child(
                TextView::new(&self.state)
                    .scrollable(true)
                    .selectable(true)
                    .size_full()
                    .px_6()
                    .py_4()
                    .plugin(InlineMathPlugin)
                    .plugin(BlockMathPlugin)
                    .plugin(MermaidPlugin)
                    .image_source(move |uri| {
                        image_source(
                            uri.as_ref(),
                            base_dir.as_deref(),
                            &data_images,
                            network.as_ref(),
                        )
                    })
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

    use super::{MarkdownPreview, MarkdownPreviewEvent, block_starts};

    #[gpui_kit::test]
    fn preview_text_can_be_replaced(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let preview = cx.new(|cx| MarkdownPreview::new("# a", cx));
        preview.update(cx, |preview, cx| preview.set_text("# b\n\n- [ ] task", cx));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn preview_scale_can_be_changed(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let preview = cx.new(|cx| MarkdownPreview::new("# a", cx));
        preview.update(cx, |preview, cx| preview.set_scale(1.5, cx));
        cx.run_until_parked();
        assert_eq!(preview.read_with(cx, |preview, _| preview.scale), 1.5);
    }

    #[gpui_kit::test]
    fn wheel_scrolling_reports_and_programmatic_scrolling_does_not(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TouchPhase, point, px};

        cx.update(gpui_kit::init);
        let text: String = (0..200).map(|i| format!("段落 {i}\n\n")).collect();
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (preview, cx) = cx.add_window_view(|_, cx| MarkdownPreview::new(&text, cx));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&preview, move |_, event: &MarkdownPreviewEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        cx.run_until_parked();

        cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-600.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(
            events.borrow().contains(&MarkdownPreviewEvent::Scrolled),
            "events: {:?}",
            events.borrow()
        );
        let (block, _) = cx.update(|_, cx| preview.read(cx).top_block(cx));
        assert!(block > 0, "滚动后顶部不是第一块");

        events.borrow_mut().clear();
        // 第一次滚到时第 3 块还没排版、不知道高度，只能到块首；排版后再同步一次就能对齐到块内。
        for _ in 0..2 {
            preview.update(cx, |preview, cx| preview.scroll_to_block(3, 0.5, cx));
            cx.run_until_parked();
        }
        assert!(events.borrow().is_empty(), "events: {:?}", events.borrow());
        let (block, fraction) = cx.update(|_, cx| preview.read(cx).top_block(cx));
        assert_eq!(block, 3);
        assert!((fraction - 0.5).abs() < 0.1, "fraction {fraction}");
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
