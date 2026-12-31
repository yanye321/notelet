//! 编辑器适配器：把 gpui-kit 的 `EditorState` 包成业务需要的最小接口。
//!
//! 偏移量一律是 UTF-8 字节偏移，与 `notelet-core` 的光标模型一致。

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{
    Copy, Cut, Editor, EditorState, InputEvent, MoveHome, Paste, RangeDecoration,
    RangeDecorationCollection, RangeDecorationStyle, RopeExt as _, SelectAll, SelectToStartOfLine,
    TabSize,
};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, App, AppContext as _, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Point, Render, SharedString, Styled as _, Subscription, Window, actions, anchored, deferred,
    div, px,
};
use notelet_core::editing::{self, LineEdit};
use notelet_core::session::CaretState;

actions!(
    notelet_editor,
    [
        ToggleLineComment,
        MoveLineUp,
        MoveLineDown,
        CopyLineUp,
        CopyLineDown,
        DeleteLine,
        JoinLines,
        InsertLineBelow,
        InsertLineAbove,
        SelectLine,
        JumpToBracket,
        SelectNextOccurrence,
        SelectAllOccurrences,
    ]
);

/// 编辑器外层的键位上下文。行级命令的快捷键绑在 `NoteletEditor > Input` 上，
/// 与 gpui-kit 编辑器自己的 `Input` 键位同一深度，后注册的优先，所以能覆盖同键的默认绑定。
pub const EDITOR_KEY_CONTEXT: &str = "NoteletEditor > Input";

/// 编辑器发出的事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// 文本被用户或程序修改。
    Changed,
    /// 主光标或选区变了，见 [`TextEditor::cursor`]。
    CursorMoved,
    /// 用户滚动了视图，见 [`TextEditor::top_row`]。程序调用 [`TextEditor::scroll_to_row`] 不发。
    Scrolled,
}

/// 主光标的位置与选区大小，供状态栏显示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CursorInfo {
    /// 行号，从 1 开始。
    pub line: usize,
    /// 列号，从 1 开始，按字符计。
    pub column: usize,
    /// 所有选区合计选中的字符数。
    pub selected_chars: usize,
    /// 选区（光标）个数。
    pub selections: usize,
}

/// 右键菜单里附加的一项。
pub struct MenuItem {
    pub label: SharedString,
    pub action: Box<dyn Action>,
    /// 没有选区时置灰。
    pub requires_selection: bool,
}

/// 右键菜单开头的基本编辑项的文案，由调用方按界面语言给出。
#[derive(Debug, Clone, Default)]
pub struct EditMenuLabels {
    pub cut: SharedString,
    pub copy: SharedString,
    pub paste: SharedString,
    pub select_all: SharedString,
}

/// 右键菜单里附加的一个子菜单，排在基本编辑项之后。
pub struct MenuGroup {
    pub label: SharedString,
    pub items: Vec<MenuItem>,
}

impl Clone for MenuItem {
    fn clone(&self) -> Self {
        Self {
            label: self.label.clone(),
            action: self.action.boxed_clone(),
            requires_selection: self.requires_selection,
        }
    }
}

impl Clone for MenuGroup {
    fn clone(&self) -> Self {
        Self {
            label: self.label.clone(),
            items: self.items.clone(),
        }
    }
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
    menu_groups: Vec<MenuGroup>,
    edit_labels: EditMenuLabels,
    cursor: CursorInfo,
    /// 上次报告过的纵向滚动偏移，用来判断是否真的滚动了。
    scroll_y: f64,
    /// 程序要求的滚动还没应用时：（要求前的偏移，目标偏移）。
    pending_scroll: Option<(f64, f64)>,
    /// 光标旁配对括号的方框。
    brackets: RangeDecorationCollection,
    /// 查找的全部匹配，由应用的查找栏设置。
    search_matches: RangeDecorationCollection,
    /// 与选中文字相同的其他文字，见 [`Self::update_selection_matches`]。
    selection_matches: RangeDecorationCollection,
    selection_highlight: bool,
    /// 文本改过，括号方框要重新算。
    brackets_stale: bool,
    /// 智能 Home，见 [`Self::on_home`]。
    smart_home: bool,
    /// 开着的右键菜单（gpui-kit 画的那种）与它的位置；关掉时为 `None`。见 [`Self::show_context_menu`]。
    context_menu: Option<(Entity<PopupMenu>, Point<Pixels>, Subscription)>,
    _subscriptions: [Subscription; 2],
}

/// 新建编辑器的选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorOptions {
    /// tree-sitter 语言名，如 `json`、`plain`。
    pub language: String,
    pub soft_wrap: bool,
    pub show_whitespace: bool,
    /// 在以换行结尾的行末画一个 `↵`。
    pub show_line_breaks: bool,
    /// 左侧的行号栏。
    pub line_numbers: bool,
    pub tab_size: u8,
    /// 按 Tab 键插入空格；否则插入制表符 `\t`。
    pub tab_inserts_spaces: bool,
    /// 自动配对括号与引号，规则见 [`crate::register_editing_rules`]。
    pub auto_close: bool,
    /// 智能 Home：先到首个非空白字符，再到行首。
    pub smart_home: bool,
    /// 选中一段文字后高亮标签里相同的文字，限制见 [`SELECTION_HIGHLIGHT_MAX_CHARS`]。
    pub selection_highlight: bool,
}

impl Default for EditorOptions {
    fn default() -> Self {
        Self {
            language: "plain".to_string(),
            soft_wrap: false,
            show_whitespace: false,
            show_line_breaks: false,
            line_numbers: true,
            auto_close: true,
            smart_home: true,
            selection_highlight: true,
            tab_size: 4,
            tab_inserts_spaces: false,
        }
    }
}

/// 高亮相同文字的选区最多这么多个字符，且不能跨行（与 Zed、VS Code 一致）。
const SELECTION_HIGHLIGHT_MAX_CHARS: usize = 200;
/// 文档超过这么多字节就不高亮，免得每次选区变化都扫一遍大文件。
const SELECTION_HIGHLIGHT_MAX_DOC_BYTES: usize = 1 << 20;
/// 最多标出这么多处。
const SELECTION_HIGHLIGHT_MAX_MATCHES: usize = 2000;

/// 恢复滚动位置时，等待首次布局完成的最多帧数。
const SCROLL_RESTORE_FRAMES: u32 = 10;

impl EventEmitter<TextEditorEvent> for TextEditor {}

impl TextEditor {
    /// 新建编辑器。
    pub fn new(
        options: &EditorOptions,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = SharedString::from(options.language.clone());
        let text = SharedString::from(text.to_string());
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(options.line_numbers)
                // 查找替换由应用自己做（支持扩展转义与正则），Ctrl+F / Ctrl+H 冒泡给应用。
                .searchable(false)
                .soft_wrap(options.soft_wrap)
                .show_whitespaces(options.show_whitespace)
                .show_line_breaks(options.show_line_breaks)
                .auto_close(options.auto_close)
                .tab_size(TabSize {
                    tab_size: usize::from(options.tab_size.max(1)),
                    hard_tabs: !options.tab_inserts_spaces,
                })
                .default_value(text)
        });
        let changed = cx.subscribe(&state, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.brackets_stale = true;
                cx.emit(TextEditorEvent::Changed);
            }
        });
        // 编辑器状态每次通知（包括光标闪烁）都会走到这里，只在光标信息真的变了时才发事件。
        let moved = cx.observe(&state, |this, state, cx| {
            let cursor = cursor_info(&state, cx);
            if cursor != this.cursor || this.brackets_stale {
                this.update_brackets(cx);
                this.update_selection_matches(cx);
            }
            if cursor != this.cursor {
                this.cursor = cursor;
                cx.emit(TextEditorEvent::CursorMoved);
            }
            this.report_scroll(cx);
        });
        let cursor = cursor_info(&state, cx);
        let (brackets, search_matches, selection_matches) = state.update(cx, |state, cx| {
            (
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_range_decorations_collection(Vec::new(), cx),
            )
        });

        Self {
            state,
            menu_groups: Vec::new(),
            edit_labels: EditMenuLabels::default(),
            cursor,
            scroll_y: 0.0,
            pending_scroll: None,
            brackets,
            search_matches,
            selection_matches,
            selection_highlight: options.selection_highlight,
            brackets_stale: false,
            smart_home: options.smart_home,
            context_menu: None,
            _subscriptions: [changed, moved],
        }
    }

    /// 主光标是空光标且旁边有括号时，给这对括号画上方框。
    fn update_brackets(&mut self, cx: &mut Context<Self>) {
        self.brackets_stale = false;
        let pair = {
            let state = self.state.read(cx);
            let rope = state.text();
            match state.selections().first() {
                Some((range, _)) if range.is_empty() => {
                    let offset = range.start;
                    let start = rope
                        .floor_char_boundary(offset.saturating_sub(editing::BRACKET_SCAN_LIMIT));
                    let end = rope
                        .ceil_char_boundary((offset + editing::BRACKET_SCAN_LIMIT).min(rope.len()));
                    let text = rope.slice(start..end).to_string();
                    editing::matching_bracket(&text, offset - start)
                        .map(|(open, close)| (open + start, close + start))
                }
                _ => None,
            }
        };

        let color = cx.theme().muted_foreground;
        let decorations = pair.map_or_else(Vec::new, |(open, close)| {
            [open, close]
                .into_iter()
                .map(|at| RangeDecoration::new(at..at + 1).with_color(color))
                .collect()
        });
        if self.brackets.get_ranges(cx).is_empty() && decorations.is_empty() {
            return;
        }
        self.brackets.set(decorations, cx);
    }

    /// 切换按 Tab 键插入空格还是制表符，对已打开的标签立即生效；不改已有文本。
    pub fn set_tab_inserts_spaces(&mut self, spaces: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let tab = state.indent_tab_size();
            state.set_tab_size(
                TabSize {
                    hard_tabs: !spaces,
                    ..tab
                },
                cx,
            );
        });
    }
    /// 开关「高亮相同文字」；关掉时清掉已有的高亮。
    pub fn set_selection_highlight(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.selection_highlight = enabled;
        self.update_selection_matches(cx);
    }

    /// 选区是单行、非空白、不超过 [`SELECTION_HIGHLIGHT_MAX_CHARS`] 个字符时，
    /// 给文档里其他相同的文字（区分大小写）画上底色。文档太大时不画。
    fn update_selection_matches(&mut self, cx: &mut Context<Self>) {
        let matches = self.selection_highlight_ranges(cx);
        if matches.is_empty() && self.selection_matches.get_ranges(cx).is_empty() {
            return;
        }

        let color = cx.theme().muted_foreground.opacity(0.4);
        let decorations = matches
            .into_iter()
            .map(|range| {
                RangeDecoration::new(range)
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(color)
            })
            .collect();
        self.selection_matches.set(decorations, cx);
    }

    fn selection_highlight_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        if !self.selection_highlight {
            return Vec::new();
        }
        let state = self.state.read(cx);
        let rope = state.text();
        let selections = state.selections();
        let [(range, _)] = selections.as_slice() else {
            return Vec::new();
        };
        if range.is_empty()
            || range.len() > SELECTION_HIGHLIGHT_MAX_CHARS * 4
            || rope.len() > SELECTION_HIGHLIGHT_MAX_DOC_BYTES
        {
            return Vec::new();
        }

        let selected = rope.slice(range.clone()).to_string();
        if selected.contains('\n')
            || selected.trim().is_empty()
            || selected.chars().count() > SELECTION_HIGHLIGHT_MAX_CHARS
        {
            return Vec::new();
        }

        rope.to_string()
            .match_indices(selected.as_str())
            .map(|(start, found)| start..start + found.len())
            .filter(|found| found != range)
            .take(SELECTION_HIGHLIGHT_MAX_MATCHES)
            .collect()
    }
    /// 主光标的位置与选区大小。
    pub fn cursor(&self) -> CursorInfo {
        self.cursor
    }

    /// 视图顶部所在的行，带小数：`12.5` 表示第 12 行（从 0 开始）滚过了一半。软换行时按显示行估算。
    pub fn top_row(&self, cx: &App) -> f64 {
        let state = self.state.read(cx);
        let Some(line_height) = state.line_height() else {
            return 0.0;
        };
        let line_height = f64::from(f32::from(line_height));
        if line_height <= 0.0 {
            return 0.0;
        }
        (-state.scroll_y_f64() / line_height).max(0.0)
    }

    /// `offset` 所在的行，从 0 开始。
    pub fn row_of(&self, offset: usize, cx: &App) -> usize {
        let rope = self.state.read(cx).text();
        rope.offset_to_point(offset.min(rope.len())).row
    }

    /// 把第 `row` 行（可带小数）滚到顶部，不发 [`TextEditorEvent::Scrolled`]。
    pub fn scroll_to_row(&mut self, row: f64, cx: &mut Context<Self>) {
        let Some(line_height) = self.state.read(cx).line_height() else {
            return;
        };
        self.scroll_to_y(-row.max(0.0) * f64::from(f32::from(line_height)), cx);
    }

    /// 最多能滚多远（像素）：内容高度减去视口高度，内容不足一屏时为 0。
    fn max_scroll(&self, cx: &App) -> f64 {
        let state = self.state.read(cx);
        let viewport = f64::from(f32::from(state.input_bounds().size.height));
        (state.content_height_f64() - viewport).max(0.0)
    }

    /// 已经滚到最底部（内容不足一屏时不算）。
    pub fn is_scrolled_to_end(&self, cx: &App) -> bool {
        let max = self.max_scroll(cx);
        max > 0.0 && -self.state.read(cx).scroll_y_f64() >= max - 1.0
    }

    /// 滚到最底部，不发 [`TextEditorEvent::Scrolled`]。
    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        let max = self.max_scroll(cx);
        self.scroll_to_y(-max, cx);
    }

    fn scroll_to_y(&mut self, y: f64, cx: &mut Context<Self>) {
        let y = y.clamp(-self.max_scroll(cx), 0.0);
        if (y - self.scroll_y).abs() < 0.5 {
            return;
        }
        // 编辑器在下一次绘制时才应用新的偏移，而 set_scroll_y_f64 立刻通知观察者；
        // 记下来，report_scroll 在偏移应用前读到的旧值不当作用户滚动。
        let from = self.state.read(cx).scroll_y_f64();
        self.pending_scroll = Some((from, y));
        self.scroll_y = y;
        self.state
            .update(cx, |state, cx| state.set_scroll_y_f64(y, cx));
    }
    /// 滚动偏移变了就发 [`TextEditorEvent::Scrolled`]。
    fn report_scroll(&mut self, cx: &mut Context<Self>) {
        let y = self.state.read(cx).scroll_y_f64();
        if let Some((from, target)) = self.pending_scroll {
            // 程序刚要求的滚动还没应用：不是用户滚的。
            if (y - from).abs() < 0.5 && (y - target).abs() >= 0.5 {
                return;
            }
            self.pending_scroll = None;
            if (y - target).abs() < 0.5 {
                self.scroll_y = y;
                return;
            }
        }
        if (y - self.scroll_y).abs() >= 0.5 {
            self.scroll_y = y;
            cx.emit(TextEditorEvent::Scrolled);
        }
    }

    /// 打开或关闭软换行。
    pub fn set_soft_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
    }

    /// 打开或关闭空白符显示。
    pub fn set_show_whitespace(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_show_whitespaces(show, window, cx));
    }

    /// 打开或关闭换行符显示。
    pub fn set_show_line_breaks(
        &mut self,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .update(cx, |state, cx| state.set_show_line_breaks(show, window, cx));
    }

    /// 显示或隐藏行号栏。
    pub fn set_line_numbers(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_line_number(show, window, cx));
    }

    /// 右键松开前（捕获阶段）调用：让这一次右键弹出 gpui-kit 画的菜单，而不是系统原生菜单。
    ///
    /// gpui-kit 的编辑器每次渲染都把右键菜单的回调设成弹原生菜单，原生菜单只能跟随亮暗，不跟配色。
    /// 编辑器在右键松开时才调用回调，这里在它之前把回调换成自己的；下一次渲染又被换回去，无害。
    /// macOS 仍用原生菜单，那里系统菜单是惯例。
    fn use_drawn_context_menu(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        self.state.update(cx, |state, _| {
            state.on_context_menu(Rc::new(move |_, _, position, window, cx| {
                weak.update(cx, |this, cx| this.show_context_menu(position, window, cx))
                    .ok();
            }))
        });
    }

    /// 在 `position` 弹出右键菜单：剪切、复制、粘贴、全选，再是各组算子。动作派发给编辑器，
    /// 和原生菜单一样经过编辑器与主视图的处理。
    fn show_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_selection = self
            .state
            .read(cx)
            .selections()
            .iter()
            .any(|(range, _)| !range.is_empty());
        let labels = self.edit_labels.clone();
        let groups = self.menu_groups.clone();
        let focus = self.state.read(cx).focus_handle(cx);
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            let mut menu = menu
                .action_context(focus.clone())
                .menu_with_disabled(labels.cut.clone(), Box::new(Cut), !has_selection)
                .menu_with_disabled(labels.copy.clone(), Box::new(Copy), !has_selection)
                .menu(labels.paste.clone(), Box::new(Paste))
                .menu(labels.select_all.clone(), Box::new(SelectAll));
            if !groups.is_empty() {
                menu = menu.separator();
            }
            for group in &groups {
                let items = group.items.clone();
                let focus = focus.clone();
                menu = menu.submenu(group.label.clone(), window, cx, move |menu, _, _| {
                    items
                        .iter()
                        .fold(menu.action_context(focus.clone()), |menu, entry| {
                            let disabled = entry.requires_selection && !has_selection;
                            menu.menu_with_disabled(
                                entry.label.clone(),
                                entry.action.boxed_clone(),
                                disabled,
                            )
                        })
                });
            }
            menu
        });
        let dismissed = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.context_menu = None;
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);
        self.context_menu = Some((menu, position, dismissed));
        cx.notify();
    }

    /// gpui-kit 画的右键菜单正开着（Windows）。
    pub fn is_context_menu_open(&self) -> bool {
        self.context_menu.is_some()
    }

    /// 打开或关闭智能 Home。
    pub fn set_smart_home(&mut self, enabled: bool) {
        self.smart_home = enabled;
    }

    /// 智能 Home（`select` 时是 Shift+Home）：光标在逻辑行的第一个视觉行上时，在首个非空白字符与
    /// 行首之间切换，并停止传播；其余情况（关着、某个光标在软换行的续行上）交给编辑器原有的
    /// Home，即到视觉行开头。多光标逐个处理。
    fn on_home(&mut self, select: bool, cx: &mut Context<Self>) {
        if !self.smart_home {
            return;
        }

        let carets = {
            let state = self.state.read(cx);
            let rope = state.text();
            let map = state.display_map();
            let mut carets = Vec::new();
            for (range, reversed) in state.selections() {
                let (anchor, head) = if reversed {
                    (range.end, range.start)
                } else {
                    (range.start, range.end)
                };
                let row = rope.offset_to_point(head).row;
                // 续行上的光标（含停在折行处的）交给原有的 Home，它知道光标画在哪一个视觉行。
                if map.offset_to_display_row(head, false) != map.buffer_line_to_display_row(row) {
                    return;
                }
                let start = rope.line_start_offset(row);
                let line = rope.slice_line(row).to_string();
                let line = line.trim_end_matches(['\n', '\r']);
                let target = start + editing::smart_home_column(line, head - start);
                carets.push((if select { anchor } else { target }, target));
            }
            carets
        };

        self.restore_carets(&carets, cx);
        cx.stop_propagation();
    }

    /// 打开或关闭括号与引号的自动配对。
    pub fn set_auto_close(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_auto_close(enabled, window, cx));
    }

    /// 切换语法高亮的语言。
    pub fn set_language(&mut self, language: &str, cx: &mut Context<Self>) {
        let language = SharedString::from(language.to_string());
        self.state
            .update(cx, |state, cx| state.set_highlighter(language, cx));
    }

    /// 当前语言名。
    pub fn language(&self, cx: &App) -> String {
        self.state.read(cx).language_name().to_string()
    }

    /// 所有光标，每项是 `(锚点, 光标)` 的字节偏移，主光标在前。
    pub fn carets(&self, cx: &App) -> Vec<(usize, usize)> {
        self.state
            .read(cx)
            .selections()
            .into_iter()
            .map(|(range, reversed)| {
                if reversed {
                    (range.end, range.start)
                } else {
                    (range.start, range.end)
                }
            })
            .collect()
    }

    /// 恢复光标，格式同 [`Self::carets`]。越界的偏移由编辑器裁剪。
    pub fn restore_carets(&mut self, carets: &[(usize, usize)], cx: &mut Context<Self>) {
        let selections: Vec<_> = carets
            .iter()
            .map(|&(anchor, offset)| {
                if offset < anchor {
                    (offset..anchor, true)
                } else {
                    (anchor..offset, false)
                }
            })
            .collect();
        self.state
            .update(cx, |state, cx| state.set_selections(selections, cx));
    }

    /// 首个可见行（显示行，从 0 开始）；首次布局前为 0。
    pub fn top_line(&self, cx: &App) -> usize {
        self.state
            .read(cx)
            .visible_row_range()
            .map_or(0, |rows| rows.start)
    }

    /// 把 `line` 滚动到顶部。行高要等首次布局后才知道，所以在之后的帧里执行。
    pub fn restore_top_line(&self, line: usize, window: &mut Window) {
        if line == 0 {
            return;
        }
        restore_top_line_after_layout(self.state.clone(), line, SCROLL_RESTORE_FRAMES, window);
    }

    /// 设置右键菜单：开头的基本编辑项与之后的附加子菜单。
    pub fn set_context_menu(&mut self, labels: EditMenuLabels, groups: Vec<MenuGroup>) {
        self.edit_labels = labels;
        self.menu_groups = groups;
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

    /// 取 `range` 内的文本。端点不在字符边界上时向前对齐到边界。
    pub fn text_in(&self, range: Range<usize>, cx: &App) -> String {
        let rope = self.state.read(cx).text();
        let mut end = range.end.min(rope.len());
        while !rope.is_char_boundary(end) {
            end -= 1;
        }
        let mut start = range.start.min(end);
        while !rope.is_char_boundary(start) {
            start -= 1;
        }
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

    /// 用底色标出查找的全部匹配；`ranges` 为空时清掉。范围随之后的编辑移动。
    pub fn set_search_matches(&mut self, ranges: &[Range<usize>], color: Hsla, cx: &mut App) {
        if ranges.is_empty() && self.search_matches.get_ranges(cx).is_empty() {
            return;
        }
        let decorations = ranges
            .iter()
            .map(|range| {
                // 空匹配（如正则 `^`）画不出底色，画成一个字符宽的框。
                let (range, style) = if range.is_empty() {
                    (range.start..range.start, RangeDecorationStyle::Frame)
                } else {
                    (range.clone(), RangeDecorationStyle::Fill)
                };
                RangeDecoration::new(range)
                    .with_style(style)
                    .with_color(color)
            })
            .collect();
        self.search_matches.set(decorations, cx);
    }

    /// 选中 `range` 并滚动到可见，不移动焦点。
    pub fn select_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }

    /// 一次选中多个范围（多光标），第一个是主选区；为空时不动。
    pub fn select_ranges(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let selections = ranges.into_iter().map(|range| (range, false)).collect();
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

    /// 把光标移到第 `row` 行第 `column` 个字符（都从 0 开始，越界时停在末行 / 行尾），并滚动到可见。
    pub fn go_to(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rope = self.state.read(cx).text();
        let row = row.min(rope.lines_len().saturating_sub(1));
        let start = rope.line_start_offset(row);
        let line = rope.slice(start..rope.line_end_offset(row)).to_string();
        let offset = start
            + line
                .char_indices()
                .nth(column)
                .map_or(line.len(), |(i, _)| i);

        self.state.update(cx, |state, cx| {
            state.set_selected_range(offset..offset, cx);
            state.focus(window, cx);
        });
    }

    /// 所有光标，主光标在前。
    fn caret_states(&self, cx: &App) -> Vec<CaretState> {
        self.carets(cx)
            .into_iter()
            .map(|(anchor, offset)| CaretState { anchor, offset })
            .collect()
    }

    /// 光标所在的所有行，以及上下各一行。行级命令只需要看这一段，不必复制全文。
    fn line_context(&self, carets: &[CaretState], cx: &App) -> std::ops::Range<usize> {
        let rope = self.state.read(cx).text();
        let low = carets
            .iter()
            .map(|caret| caret.anchor.min(caret.offset))
            .min()
            .unwrap_or(0);
        let high = carets
            .iter()
            .map(|caret| caret.anchor.max(caret.offset))
            .max()
            .unwrap_or(0);
        let first = rope.offset_to_point(low).row.saturating_sub(1);
        let last = (rope.offset_to_point(high).row + 1).min(rope.lines_len().saturating_sub(1));
        rope.line_start_offset(first)..rope.line_end_offset(last)
    }

    /// 执行一条行级命令：只把光标附近的几行交给 `command`，结果作为一次替换写回，撤销时一步还原。
    fn run_line_command(
        &mut self,
        command: impl FnOnce(&str, &[CaretState]) -> Option<LineEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let carets = self.caret_states(cx);
        let context = self.line_context(&carets, cx);
        let base = context.start;
        let text = self.text_in(context, cx);
        let local: Vec<CaretState> = carets
            .iter()
            .map(|caret| CaretState {
                anchor: caret.anchor - base,
                offset: caret.offset - base,
            })
            .collect();
        let Some(edit) = command(&text, &local) else {
            return;
        };

        let range = edit.range.start + base..edit.range.end + base;
        let selections = to_selections(&edit.carets, base);
        self.state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(edit.text, window, cx);
            state.set_selections(selections, cx);
        });
    }

    /// 执行一条只改光标的命令，`command` 拿到全文。
    fn run_select_command(
        &mut self,
        command: impl FnOnce(&str, &[CaretState]) -> Option<Vec<CaretState>>,
        cx: &mut Context<Self>,
    ) {
        let carets = self.caret_states(cx);
        let text = self.text(cx);
        let Some(carets) = command(&text, &carets) else {
            return;
        };
        let selections = to_selections(&carets, 0);
        self.state
            .update(cx, |state, cx| state.set_selections(selections, cx));
    }

    fn on_toggle_comment(
        &mut self,
        _: &ToggleLineComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(style) = editing::comment_style(&self.language(cx)) else {
            return;
        };
        self.run_line_command(
            |text, carets| editing::toggle_comment(text, carets, style),
            window,
            cx,
        );
    }

    fn on_move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(|t, c| editing::move_lines(t, c, false), window, cx);
    }

    fn on_move_line_down(&mut self, _: &MoveLineDown, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(|t, c| editing::move_lines(t, c, true), window, cx);
    }

    fn on_copy_line_up(&mut self, _: &CopyLineUp, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(|t, c| editing::copy_lines(t, c, false), window, cx);
    }

    fn on_copy_line_down(&mut self, _: &CopyLineDown, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(|t, c| editing::copy_lines(t, c, true), window, cx);
    }

    fn on_delete_line(&mut self, _: &DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(editing::delete_lines, window, cx);
    }

    fn on_join_lines(&mut self, _: &JoinLines, window: &mut Window, cx: &mut Context<Self>) {
        self.run_line_command(editing::join_lines, window, cx);
    }

    fn on_insert_line_below(
        &mut self,
        _: &InsertLineBelow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_line_command(|t, c| editing::insert_line(t, c, true), window, cx);
    }

    fn on_insert_line_above(
        &mut self,
        _: &InsertLineAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_line_command(|t, c| editing::insert_line(t, c, false), window, cx);
    }

    fn on_select_line(&mut self, _: &SelectLine, _: &mut Window, cx: &mut Context<Self>) {
        self.run_select_command(editing::select_lines, cx);
    }

    fn on_jump_to_bracket(&mut self, _: &JumpToBracket, _: &mut Window, cx: &mut Context<Self>) {
        self.run_select_command(editing::jump_to_matching_bracket, cx);
    }

    fn on_select_next(&mut self, _: &SelectNextOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        self.run_select_command(editing::select_next_occurrence, cx);
    }

    fn on_select_all_occurrences(
        &mut self,
        _: &SelectAllOccurrences,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_select_command(editing::select_all_occurrences, cx);
    }
}

/// 把光标换成编辑器的选区格式，偏移加上 `base`。
fn to_selections(carets: &[CaretState], base: usize) -> Vec<(Range<usize>, bool)> {
    carets
        .iter()
        .map(|caret| {
            let (anchor, offset) = (caret.anchor + base, caret.offset + base);
            if offset < anchor {
                (offset..anchor, true)
            } else {
                (anchor..offset, false)
            }
        })
        .collect()
}

/// 等到编辑器完成首次布局（知道行高）后，把 `line` 滚到顶部；最多等 `frames_left` 帧。
fn restore_top_line_after_layout(
    state: Entity<EditorState>,
    line: usize,
    frames_left: u32,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let line_height = state.read(cx).line_height();
        let Some(line_height) = line_height else {
            if frames_left > 0 {
                restore_top_line_after_layout(state, line, frames_left - 1, window);
                window.refresh();
            }
            return;
        };

        // 编辑器的纵向滚动偏移是非正数：向下滚动 n 像素记为 -n。
        let y = -(line as f64) * f64::from(f32::from(line_height));
        state.update(cx, |state, cx| state.set_scroll_y_f64(y, cx));
    });
}

impl Focusable for TextEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

/// 光标信息：主光标的行列，以及所有选区合计的字符数。
fn cursor_info(state: &Entity<EditorState>, cx: &App) -> CursorInfo {
    let state = state.read(cx);
    let rope = state.text();
    let selections = state.selections();
    let Some((primary, reversed)) = selections.first().cloned() else {
        return CursorInfo::default();
    };

    // 字符序号用 ropey 的 `byte_to_char_idx`（按块统计，O(log n)）。gpui-kit 的 `offset_to_char_index`
    // 从文档开头逐字符数，这里每次编辑器通知（包括滚动）都会调用，大文件里光标靠后时滚动会明显卡顿。
    let char_index = |offset: usize| rope.byte_to_char_idx(offset.min(rope.len()));
    let offset = if reversed { primary.start } else { primary.end };
    let row = rope.offset_to_point(offset).row;
    let line_start = rope.line_start_offset(row);
    let column = char_index(offset) - char_index(line_start);
    let selected_chars = selections
        .iter()
        .map(|(range, _)| char_index(range.end) - char_index(range.start))
        .sum();

    CursorInfo {
        line: row + 1,
        column: column + 1,
        selected_chars,
        selections: selections.len(),
    }
}

/// 菜单项后面显示的快捷键。Windows 的原生菜单把制表符之后的文字右对齐显示为快捷键。
/// TODO(macOS)：NSMenu 用 keyEquivalent 显示快捷键，gpui-kit 的 `NativeMenu` 没有这个接口，要改上游；
/// 在那之前右键菜单里不显示（系统菜单栏里有）。
fn menu_label(label: &str, action: &dyn Action, window: &Window) -> SharedString {
    if cfg!(target_os = "macos") {
        return label.to_string().into();
    }

    let Some(binding) = window.highest_precedence_binding_for_action(action) else {
        return label.to_string().into();
    };
    format!("{label}\t{}", binding_label(&binding)).into()
}

/// 把一个快捷键写成 `Ctrl+Shift+P`（macOS 上 `⇧⌘P`）的形式，多段按键用空格隔开。
pub fn binding_label(binding: &gpui_kit::KeyBinding) -> String {
    let keys: Vec<String> = binding.keystrokes().iter().map(keystroke_text).collect();
    keys.join(" ")
}

/// 把一个按键写成 `Ctrl+Shift+P` 的形式；macOS 上按系统习惯写成 `⇧⌘P`：修饰键用符号、按 ⌃⌥⇧⌘ 排、不加分隔。
fn keystroke_text(keystroke: &gpui_kit::KeybindingKeystroke) -> String {
    let modifiers = keystroke.modifiers();
    let key = keystroke.key();

    if cfg!(target_os = "macos") {
        let mut text = String::new();
        for (on, symbol) in [
            (modifiers.control, '⌃'),
            (modifiers.alt, '⌥'),
            (modifiers.shift, '⇧'),
            (modifiers.platform, '⌘'),
        ] {
            if on {
                text.push(symbol);
            }
        }
        text.push_str(&macos_key_text(key));
        return text;
    }

    let mut parts = Vec::new();
    if modifiers.control {
        parts.push("Ctrl".to_string());
    }
    if modifiers.alt {
        parts.push("Alt".to_string());
    }
    if modifiers.shift {
        parts.push("Shift".to_string());
    }
    if modifiers.platform {
        parts.push("Win".to_string());
    }
    parts.push(capitalized(key));
    parts.join("+")
}

/// macOS 菜单里的按键写法：方向键、回车等用符号，其余首字母大写。
fn macos_key_text(key: &str) -> String {
    let symbol = match key {
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        "enter" => "↩",
        "tab" => "⇥",
        "escape" => "⎋",
        "backspace" => "⌫",
        "delete" => "⌦",
        "home" => "↖",
        "end" => "↘",
        "pageup" => "⇞",
        "pagedown" => "⇟",
        _ => return capitalized(key),
    };
    symbol.to_string()
}

fn capitalized(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

impl Render for TextEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.menu_groups.clone();
        let labels = self.edit_labels.clone();
        // 只能拿弱引用：gpui-kit 把这个菜单回调存进编辑器状态里，强引用会形成环，
        // 关掉标签后整个编辑器状态（正文、换行与语法树）都释放不了。
        let state = self.state.downgrade();

        let editor = Editor::new(&self.state)
            .bordered(false)
            .h_full()
            .context_menu(move |menu: NativeMenu, window, cx| {
                let Some(state) = state.upgrade() else {
                    return menu;
                };
                let has_selection = state
                    .read(cx)
                    .selections()
                    .iter()
                    .any(|(range, _)| !range.is_empty());
                let item = |menu: NativeMenu, label: &str, action: Box<dyn Action>, disabled| {
                    let label = menu_label(label, action.as_ref(), window);
                    menu.menu_with_disabled(label, disabled, action)
                };

                // 不放 gpui-kit 默认菜单里的「转到定义」「代码操作」：Notelet 没有 LSP。
                let mut menu = item(menu, &labels.cut, Box::new(Cut), !has_selection);
                menu = item(menu, &labels.copy, Box::new(Copy), !has_selection);
                menu = item(menu, &labels.paste, Box::new(Paste), false);
                menu = item(menu, &labels.select_all, Box::new(SelectAll), false);
                if !groups.is_empty() {
                    menu = menu.separator();
                }
                for group in &groups {
                    let submenu = group
                        .items
                        .iter()
                        .fold(NativeMenu::new(), |submenu, entry| {
                            let disabled = entry.requires_selection && !has_selection;
                            item(submenu, &entry.label, entry.action.boxed_clone(), disabled)
                        });
                    menu = menu.submenu(group.label.clone(), submenu);
                }
                menu
            });

        // 滚轮滚动不一定让编辑器状态发通知，滚完的下一帧再读一次偏移。
        let weak = cx.entity().downgrade();
        div()
            .size_full()
            .key_context("NoteletEditor")
            .capture_action(cx.listener(|this, _: &MoveHome, _, cx| this.on_home(false, cx)))
            .capture_action(
                cx.listener(|this, _: &SelectToStartOfLine, _, cx| this.on_home(true, cx)),
            )
            .on_action(cx.listener(Self::on_toggle_comment))
            .on_action(cx.listener(Self::on_move_line_up))
            .on_action(cx.listener(Self::on_move_line_down))
            .on_action(cx.listener(Self::on_copy_line_up))
            .on_action(cx.listener(Self::on_copy_line_down))
            .on_action(cx.listener(Self::on_delete_line))
            .on_action(cx.listener(Self::on_join_lines))
            .on_action(cx.listener(Self::on_insert_line_below))
            .on_action(cx.listener(Self::on_insert_line_above))
            .on_action(cx.listener(Self::on_select_line))
            .on_action(cx.listener(Self::on_jump_to_bracket))
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_all_occurrences))
            .when(cfg!(target_os = "windows"), |this| {
                let weak = cx.entity().downgrade();
                this.capture_any_mouse_up(move |event, _, cx| {
                    if event.button == MouseButton::Right {
                        weak.update(cx, |this, cx| this.use_drawn_context_menu(cx))
                            .ok();
                    }
                })
            })
            .children(self.context_menu.as_ref().map(|(menu, position, _)| {
                deferred(
                    anchored()
                        .position(*position)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu.clone()),
                )
                .with_priority(1)
            }))
            .on_scroll(move |_, window, _| {
                let weak = weak.clone();
                window.on_next_frame(move |_, cx| {
                    weak.update(cx, |this, cx| this.report_scroll(cx)).ok();
                });
            })
            .child(editor)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::component::input::Undo;

    use super::{
        CopyLineDown, DeleteLine, EDITOR_KEY_CONTEXT, Edit, EditorOptions, InsertLineBelow,
        JumpToBracket, MoveLineUp, SelectLine, SelectNextOccurrence, TextEditor, ToggleLineComment,
    };

    #[test]
    fn shortcuts_are_written_the_platform_way() {
        let label = |keys: &'static str| {
            super::binding_label(&gpui_kit::KeyBinding::new(keys, MoveLineUp, None))
        };

        if cfg!(target_os = "macos") {
            assert_eq!(label("cmd-shift-p"), "⇧⌘P");
            assert_eq!(label("ctrl-alt-up"), "⌃⌥↑");
            assert_eq!(label("cmd-k cmd-s"), "⌘K ⌘S");
            assert_eq!(label("f1"), "F1");
        } else {
            assert_eq!(label("ctrl-shift-p"), "Ctrl+Shift+P");
            assert_eq!(label("ctrl-alt-up"), "Ctrl+Alt+Up");
            assert_eq!(label("ctrl-k ctrl-s"), "Ctrl+K Ctrl+S");
            assert_eq!(label("f1"), "F1");
        }
    }

    fn edit(range: std::ops::Range<usize>, text: &str) -> Edit {
        Edit {
            range,
            text: text.to_string(),
            selection: 0..text.len(),
        }
    }

    /// 只为挂一个编辑器、画出来、再拿掉。
    struct Holder {
        editor: Option<gpui_kit::Entity<TextEditor>>,
    }

    impl gpui_kit::Render for Holder {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::ParentElement as _;
            gpui_kit::div().children(self.editor.clone())
        }
    }

    /// 编辑器画过一次后，gpui-kit 把右键菜单的回调存进编辑器状态；回调要是强引用状态，
    /// 关掉标签后状态（正文、换行、语法树）就永远释放不了。
    #[gpui_kit::test]
    fn a_rendered_editor_is_freed_when_dropped(cx: &mut TestAppContext) {
        use gpui_kit::AppContext as _;

        cx.update(gpui_kit::init);
        let (holder, cx) = cx.add_window_view(|window, cx| {
            let editor =
                cx.new(|cx| TextEditor::new(&EditorOptions::default(), "{\"a\": 1}\n", window, cx));
            Holder {
                editor: Some(editor),
            }
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        let state = holder.read_with(cx, |holder, cx| {
            holder
                .editor
                .as_ref()
                .expect("editor")
                .read(cx)
                .state
                .downgrade()
        });
        holder.update(cx, |holder, cx| {
            holder.editor = None;
            cx.notify();
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(state.upgrade().is_none(), "编辑器状态没有释放");
    }

    #[gpui_kit::test]
    fn cursor_info_counts_characters_not_bytes(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "ab\n中文🎉x\n", window, cx)
        });

        // 第 2 行「文」之后到「x」之后：选中「🎉x」两个字符，光标在第 2 行第 5 列。
        let start = "ab\n中文".len();
        let end = "ab\n中文🎉x".len();
        editor.update(cx, |editor, cx| editor.select_range(start..end, cx));
        cx.run_until_parked();
        let cursor = editor.read_with(cx, |editor, _| editor.cursor());
        assert_eq!((cursor.line, cursor.column), (2, 5));
        assert_eq!(cursor.selected_chars, 2);
    }

    /// 按固定字节数取开头（标签摘要取前 4096 字节）时，端点可能落在多字节字符中间。
    #[gpui_kit::test]
    fn text_in_clips_ranges_to_char_boundaries(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "a中文🎉", window, cx)
        });

        let text_in = |range| editor.read_with(cx, |editor, cx| editor.text_in(range, cx));
        assert_eq!(text_in(0..2), "a");
        assert_eq!(text_in(2..5), "中");
        assert_eq!(text_in(4..9), "文");
        assert_eq!(text_in(0..4096), "a中文🎉");
    }

    #[gpui_kit::test]
    fn tab_key_inserts_a_tab_unless_spaces_are_chosen(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "", window, cx)
        });
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));

        cx.simulate_keystrokes("tab");
        assert_eq!(editor.read_with(cx, |editor, cx| editor.text(cx)), "\t");

        editor.update(cx, |editor, cx| editor.set_tab_inserts_spaces(true, cx));
        cx.simulate_keystrokes("tab");
        assert_eq!(editor.read_with(cx, |editor, cx| editor.text(cx)), "\t    ");
    }
    #[gpui_kit::test]
    fn selection_highlight_marks_other_copies_on_one_line_only(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let long = "x".repeat(super::SELECTION_HIGHLIGHT_MAX_CHARS + 1);
        let text = format!("ab x ab\nab\n{long} {long}");
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), &text, window, cx)
        });
        let marked = |editor: &gpui_kit::Entity<TextEditor>,
                      cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            editor.read_with(cx, |editor, cx| editor.selection_matches.get_ranges(cx))
        };

        editor.update(cx, |editor, cx| editor.select_range(0..2, cx));
        assert_eq!(marked(&editor, cx), vec![5..7, 8..10]);

        // 跨行、过长、空白都不标。
        editor.update(cx, |editor, cx| editor.select_range(0..10, cx));
        assert!(marked(&editor, cx).is_empty());
        let start = "ab x ab\nab\n".len();
        editor.update(cx, |editor, cx| {
            editor.select_range(start..start + long.len(), cx)
        });
        assert!(marked(&editor, cx).is_empty());
        editor.update(cx, |editor, cx| editor.select_range(2..3, cx));
        assert!(marked(&editor, cx).is_empty());

        // 关掉开关后清掉。
        editor.update(cx, |editor, cx| editor.select_range(0..2, cx));
        assert_eq!(marked(&editor, cx).len(), 2);
        editor.update(cx, |editor, cx| editor.set_selection_highlight(false, cx));
        assert!(marked(&editor, cx).is_empty());
    }
    #[gpui_kit::test]
    fn single_edit_reselects_and_undoes_in_one_step(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "x b\na y", window, cx)
        });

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
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "ab cd", window, cx)
        });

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

    #[gpui_kit::test]
    fn line_command_with_many_carets_undoes_in_one_step(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let options = EditorOptions {
            language: "rust".to_string(),
            ..EditorOptions::default()
        };
        let (editor, cx) =
            cx.add_window_view(|window, cx| TextEditor::new(&options, "a\nb\nc\nd", window, cx));

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(0, 0), (4, 4)], cx);
            });
        });
        cx.dispatch_action(ToggleLineComment);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "// a\nb\n// c\nd");
            assert_eq!(editor.carets(cx), vec![(3, 3), (10, 10)]);
        });

        cx.dispatch_action(Undo);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| assert_eq!(editor.text(cx), "a\nb\nc\nd"));
    }

    #[gpui_kit::test]
    fn quick_line_commands_edit_and_move_the_caret(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "  f(a)\nb", window, cx)
        });
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(3, 3)], cx);
            });
        });

        // 在下方插入行：沿用缩进，光标落在新行。
        cx.dispatch_action(InsertLineBelow);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "  f(a)\n  \nb");
            assert_eq!(editor.carets(cx), vec![(9, 9)]);
        });

        // 选中当前行，再按一次多选一行。
        cx.dispatch_action(SelectLine);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.carets(cx), vec![(7, 10)])
        });
        cx.dispatch_action(SelectLine);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.carets(cx), vec![(7, 11)])
        });

        // 跳到匹配的括号。
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(3, 3)], cx);
            });
        });
        cx.dispatch_action(JumpToBracket);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| assert_eq!(editor.carets(cx), vec![(6, 6)]));
    }
    #[gpui_kit::test]
    fn line_commands_only_see_nearby_lines(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "1\n2\n3\n4\n5", window, cx)
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(4, 4)], cx);
            });
        });
        cx.dispatch_action(MoveLineUp);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "1\n3\n2\n4\n5");
            assert_eq!(editor.carets(cx), vec![(2, 2)]);
        });

        cx.dispatch_action(DeleteLine);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| assert_eq!(editor.text(cx), "1\n2\n4\n5"));
    }

    #[gpui_kit::test]
    fn editor_bindings_override_default_input_bindings(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys([gpui_kit::KeyBinding::new(
                "shift-alt-down",
                CopyLineDown,
                Some(EDITOR_KEY_CONTEXT),
            )]);
        });
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "ab\ncd", window, cx)
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(1, 1)], cx);
            });
        });
        cx.simulate_keystrokes("shift-alt-down");
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.text(cx), "ab\nab\ncd");
            assert_eq!(editor.carets(cx), vec![(4, 4)]);
        });
    }

    #[gpui_kit::test]
    fn select_next_occurrence_adds_a_cursor(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "id idx id", window, cx)
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(1, 1)], cx);
            });
        });
        cx.dispatch_action(SelectNextOccurrence);
        cx.dispatch_action(SelectNextOccurrence);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let mut selections = editor.selections(cx);
            selections.sort_by_key(|range| range.start);
            assert_eq!(selections, vec![0..2, 7..9]);
        });
    }

    #[gpui_kit::test]
    fn matching_brackets_get_a_frame(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "f(a, b) x", window, cx)
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.restore_carets(&[(2, 2)], cx);
            });
        });
        cx.run_until_parked();
        let ranges = |cx: &mut gpui_kit::VisualTestContext| {
            editor.read_with(cx, |editor, cx| editor.brackets.get_ranges(cx))
        };
        assert_eq!(ranges(cx), vec![1..2, 6..7]);

        cx.update(|_, cx| editor.update(cx, |editor, cx| editor.restore_carets(&[(9, 9)], cx)));
        cx.run_until_parked();
        assert!(ranges(cx).is_empty());
    }

    #[gpui_kit::test]
    fn go_to_clamps_to_the_document(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TextEditor::new(&EditorOptions::default(), "ab\n中文x", window, cx)
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.go_to(1, 2, window, cx));
        });
        editor.read_with(cx, |editor, cx| assert_eq!(editor.carets(cx), vec![(9, 9)]));

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.go_to(9, 9, window, cx));
        });
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.carets(cx), vec![(10, 10)])
        });
    }
}
