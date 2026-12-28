//! 查找替换栏：取代 gpui-kit 编辑器自带的查找面板（只能按字面匹配），支持扩展转义与正则。
//!
//! 浮在编辑区右上角。匹配逻辑在 `notelet_core::search`，这里只管输入、导航、高亮与写回。
//! 查找词改动后选中离光标最近的匹配；文档改动后只刷新匹配，不移动光标。

use std::ops::Range;
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, div, px,
};
use notelet_core::i18n::t_args;
use notelet_core::large;
use notelet_core::search::{
    LineHit, SearchError, SearchMode, SearchOptions, SearchQuery, line_hits,
};
use notelet_core::session::TabId;
use notelet_shell::Edit;

use super::{Workbench, style};

/// 最多标出这么多个匹配，再多只显示「N+」。
const MATCH_LIMIT: usize = 10_000;
/// 「在所有标签中查找」每个标签最多列出这么多处。
const ALL_TABS_PER_TAB: usize = 200;
/// 「在所有标签中查找」最多列出这么多处。
const ALL_TABS_LIMIT: usize = 1_000;
/// 查找栏的键位上下文，「选中全部匹配」的快捷键绑在这里。
pub(crate) const FIND_KEY_CONTEXT: &str = "FindBar";
/// 输入查找词、编辑文档后多久重新查找。
const REFRESH_DELAY: Duration = Duration::from_millis(120);

/// 一个标签里的全部匹配。
pub(super) struct TabHits {
    pub(super) id: TabId,
    title: String,
    pub(super) hits: Vec<LineHit>,
}

/// 查找栏的状态。关闭后保留，下次打开时查找词和选项还在。
pub(super) struct FindBar {
    pub(super) open: bool,
    replace_mode: bool,
    /// 第三行（扩展、所有标签、仅选区等）是否展开；用户手动开关。
    show_options: bool,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    pub(super) options: SearchOptions,
    /// 「仅在选区内」：打开开关时的选区。
    in_selection: Option<Range<usize>>,
    pub(super) matches: Vec<Range<usize>>,
    truncated: bool,
    current: Option<usize>,
    error: Option<SharedString>,
    refresh_task: Option<Task<()>>,
    /// 「在所有标签中查找」：结果列在查找栏下面，点一条跳到那个标签。
    all_tabs: bool,
    pub(super) all_hits: Vec<TabHits>,
    all_truncated: bool,
    _subscriptions: [Subscription; 2],
}

impl Workbench {
    /// 打开查找栏（`replace` 时带替换一行），选中的单行文字作为查找词。
    pub(super) fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_open() || self.compare.is_some() {
            return;
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };

        if self.find.is_none() {
            self.find = Some(self.new_find_bar(window, cx));
        }
        let selected = editor
            .read(cx)
            .selections(cx)
            .first()
            .filter(|range| !range.is_empty() && range.len() <= 200)
            .map(|range| editor.read(cx).text_in(range.clone(), cx))
            .filter(|text| !text.contains('\n'));
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.open = true;
        find.replace_mode = replace;
        let query = find.query.clone();
        let replacement = find.replacement.clone();

        query.update(cx, |input, cx| {
            if let Some(selected) = selected {
                input.set_value(selected, window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        if replace && !query.read(cx).value().is_empty() {
            replacement.update(cx, |input, cx| input.focus(window, cx));
        }
        self.refresh_find(true, cx);
    }

    fn new_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder(self.t("find.placeholder")));
        let replacement = cx
            .new(|cx| InputState::new(window, cx).placeholder(self.t("find.replace_placeholder")));
        let on_query = cx.subscribe_in(
            &query,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.schedule_find_refresh(true, cx),
                InputEvent::PressEnter { shift, .. } => this.find_step(!shift, window, cx),
                _ => {}
            },
        );
        let on_replacement = cx.subscribe_in(
            &replacement,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.replace_current(window, cx);
                }
            },
        );
        FindBar {
            open: false,
            replace_mode: false,
            show_options: false,
            query,
            replacement,
            options: SearchOptions::default(),
            in_selection: None,
            matches: Vec::new(),
            truncated: false,
            current: None,
            error: None,
            refresh_task: None,
            all_tabs: false,
            all_hits: Vec::new(),
            all_truncated: false,
            _subscriptions: [on_query, on_replacement],
        }
    }

    /// 关闭查找栏，清掉高亮，焦点交还编辑区。
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if !find.open {
            return;
        }
        find.open = false;
        find.matches.clear();
        find.current = None;
        find.refresh_task = None;
        self.clear_find_highlights(cx);
        self.focus_content(window, cx);
        cx.notify();
    }

    pub(super) fn find_is_open(&self) -> bool {
        self.find.as_ref().is_some_and(|find| find.open)
    }

    fn clear_find_highlights(&mut self, cx: &mut Context<Self>) {
        let color = style::find_match_color(cx);
        if let Some(id) = self.find_decorated.take()
            && let Some(editor) = self.editors.get(&id).cloned()
        {
            editor.update(cx, |editor, cx| editor.set_search_matches(&[], color, cx));
        }
    }

    /// 文档改动或切换标签后重新查找；查找栏没开时什么都不做。
    pub(super) fn schedule_find_refresh(&mut self, select: bool, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        find.refresh_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFRESH_DELAY).await;
            this.update(cx, |this, cx| this.refresh_find(select, cx))
                .ok();
        }));
    }

    /// 按当前查找词与选项找出全部匹配并高亮。`select` 时选中光标处或之后最近的匹配。
    pub(super) fn refresh_find(&mut self, select: bool, cx: &mut Context<Self>) {
        let Some(id) = self.session.active else {
            return;
        };
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };
        if !self.find_is_open() {
            return;
        }
        if self.find_decorated != Some(id) {
            self.clear_find_highlights(cx);
        }

        let text = editor.read(cx).text(cx);
        let cursor = editor
            .read(cx)
            .selections(cx)
            .first()
            .map_or(0, |range| range.start);
        let invalid_regex = self.t("find.invalid_regex");
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.refresh_task = None;
        let pattern = find.query.read(cx).value().to_string();
        let within = find.in_selection.clone().unwrap_or(0..text.len());
        find.error = None;
        find.matches = match SearchQuery::new(&pattern, find.options) {
            Ok(query) => query.find_all(&text, within, MATCH_LIMIT + 1),
            Err(SearchError::Empty) => Vec::new(),
            Err(SearchError::InvalidRegex(detail)) => {
                find.error = Some(format!("{invalid_regex}：{detail}").into());
                Vec::new()
            }
        };
        find.truncated = find.matches.len() > MATCH_LIMIT;
        find.matches.truncate(MATCH_LIMIT);
        find.current = find
            .matches
            .iter()
            .position(|range| range.start >= cursor)
            .or((!find.matches.is_empty()).then_some(0));

        let matches = find.matches.clone();
        let target = select
            .then(|| {
                find.current
                    .and_then(|index| find.matches.get(index).cloned())
            })
            .flatten();
        let color = style::find_match_color(cx);
        editor.update(cx, |editor, cx| {
            editor.set_search_matches(&matches, color, cx);
            if let Some(target) = target {
                editor.select_range(target, cx);
            }
        });
        self.find_decorated = Some(id);
        self.refresh_find_all(cx);
        cx.notify();
    }

    /// 在所有标签里找：没打开编辑器的标签从草稿或磁盘读取正文；超过大文件阈值的标签跳过。
    fn refresh_find_all(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        find.all_hits.clear();
        find.all_truncated = false;
        if !find.all_tabs {
            return;
        }
        let Ok(query) = SearchQuery::new(&find.query.read(cx).value(), find.options) else {
            return;
        };

        let tabs: Vec<TabId> = self.session.tabs.iter().map(|tab| tab.id).collect();
        let mut groups = Vec::new();
        let mut total = 0;
        let mut truncated = false;
        for id in tabs {
            if total >= ALL_TABS_LIMIT {
                truncated = true;
                break;
            }
            let text = match self.editors.get(&id) {
                Some(editor) => editor.read(cx).text(cx),
                None => self.load_text(id, cx),
            };
            if large::is_large(&text) {
                continue;
            }
            let limit = ALL_TABS_PER_TAB.min(ALL_TABS_LIMIT - total);
            let matches = query.find_all(&text, 0..text.len(), limit + 1);
            if matches.is_empty() {
                continue;
            }
            truncated |= matches.len() > limit;
            let matches = &matches[..matches.len().min(limit)];
            total += matches.len();
            let Some(tab) = self.tab(id) else {
                continue;
            };
            groups.push(TabHits {
                id,
                title: self.display_title(tab),
                hits: line_hits(&text, matches),
            });
        }

        if let Some(find) = self.find.as_mut() {
            find.all_hits = groups;
            find.all_truncated = truncated;
        }
    }

    /// 打开查找栏并切到「在所有标签中查找」。
    pub(super) fn open_find_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(false, window, cx);
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        find.all_tabs = true;
        self.refresh_find_all(cx);
        cx.notify();
    }

    pub(super) fn toggle_find_all_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.all_tabs = !find.all_tabs;
        self.refresh_find_all(cx);
        cx.notify();
    }

    /// 点了「在所有标签中查找」里的一条：切到那个标签并选中匹配。
    pub(super) fn open_find_hit(
        &mut self,
        id: TabId,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate(id, window, cx);
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.select_range(range, cx));
        cx.notify();
    }

    /// 下一个（`forward`）或上一个匹配，从当前选区算起，到头后绕回。
    pub(super) fn find_step(&mut self, forward: bool, _: &mut Window, cx: &mut Context<Self>) {
        // 还在等防抖时先把匹配算出来。
        if self
            .find
            .as_ref()
            .is_some_and(|find| find.refresh_task.is_some())
        {
            self.refresh_find(false, cx);
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let selection = editor
            .read(cx)
            .selections(cx)
            .first()
            .cloned()
            .unwrap_or(0..0);
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if find.matches.is_empty() {
            return;
        }

        let index = if forward {
            find.matches
                .iter()
                .position(|range| {
                    range.start > selection.start
                        || (range.start == selection.start && range.end > selection.end)
                })
                .unwrap_or(0)
        } else {
            find.matches
                .iter()
                .rposition(|range| range.start < selection.start)
                .unwrap_or(find.matches.len() - 1)
        };
        find.current = Some(index);
        let target = find.matches[index].clone();
        editor.update(cx, |editor, cx| editor.select_range(target, cx));
        cx.notify();
    }

    /// 把当前标签的全部匹配变成多个选区（主选区是当前匹配），焦点回到编辑区。查找栏保持打开。
    pub(super) fn select_all_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .find
            .as_ref()
            .is_some_and(|find| find.refresh_task.is_some())
        {
            self.refresh_find(false, cx);
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(find) = self.find.as_ref().filter(|find| find.open) else {
            return;
        };
        if find.matches.is_empty() {
            return;
        }

        let mut ranges = find.matches.clone();
        if let Some(current) = find.current.filter(|&index| index < ranges.len()) {
            let primary = ranges.remove(current);
            ranges.insert(0, primary);
        }
        editor.update(cx, |editor, cx| editor.select_ranges(ranges, cx));
        self.focus_content(window, cx);
        cx.notify();
    }

    /// 替换当前选中的匹配，然后跳到下一个；选中的不是匹配时只跳到下一个。
    pub(super) fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(find) = self.find.as_ref() else {
            return;
        };
        let selection = editor
            .read(cx)
            .selections(cx)
            .first()
            .cloned()
            .unwrap_or(0..0);
        let pattern = find.query.read(cx).value().to_string();
        let replacement = find.replacement.read(cx).value().to_string();
        let Ok(query) = SearchQuery::new(&pattern, find.options) else {
            return;
        };

        if find.matches.contains(&selection) {
            let text = editor.read(cx).text(cx);
            let replaced = query.replacement_for(&text, selection.clone(), &replacement);
            let len = replaced.len();
            editor.update(cx, |editor, cx| {
                editor.apply_edits(
                    vec![Edit {
                        range: selection,
                        text: replaced,
                        selection: len..len,
                    }],
                    window,
                    cx,
                )
            });
            self.refresh_find(false, cx);
        }
        self.find_step(true, window, cx);
    }

    /// 替换全部匹配，整段一次写回，撤销是一步。
    pub(super) fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let pattern = find.query.read(cx).value().to_string();
        let replacement = find.replacement.read(cx).value().to_string();
        let Ok(query) = SearchQuery::new(&pattern, find.options) else {
            return;
        };
        let text = editor.read(cx).text(cx);
        let within = find.in_selection.clone().unwrap_or(0..text.len());
        let Some((range, replaced, count)) = query.replace_all(&text, within, &replacement) else {
            return;
        };

        // 「仅在选区内」的范围跟着这次替换伸缩。
        if let Some(scope) = find.in_selection.as_mut() {
            let delta = replaced.len() as isize - range.len() as isize;
            scope.end = (scope.end as isize + delta).max(scope.start as isize) as usize;
        }
        editor.update(cx, |editor, cx| {
            editor.apply_edits(
                vec![Edit {
                    range,
                    text: replaced,
                    selection: 0..0,
                }],
                window,
                cx,
            )
        });
        let message = notelet_core::i18n::t_args(
            self.locale,
            "find.replaced",
            &[("count", count.to_string())],
        );
        self.set_status(message, cx);
        self.refresh_find(false, cx);
    }

    fn toggle_find_option(
        &mut self,
        change: impl FnOnce(&mut SearchOptions),
        cx: &mut Context<Self>,
    ) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        change(&mut find.options);
        self.refresh_find(true, cx);
    }

    fn toggle_in_selection(&mut self, cx: &mut Context<Self>) {
        let selection = self
            .active_editor()
            .and_then(|editor| editor.read(cx).selections(cx).first().cloned())
            .filter(|range| !range.is_empty());
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.in_selection = match find.in_selection {
            Some(_) => None,
            None => selection,
        };
        self.refresh_find(false, cx);
    }

    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.find.as_ref().filter(|find| find.open)?;
        let theme = cx.theme();
        let (border, popover, muted, danger, accent) = (
            theme.border,
            theme.popover,
            theme.muted_foreground,
            theme.danger,
            theme.primary,
        );
        let t = |key: &str| SharedString::from(self.t(key));

        let count: SharedString = if find.query.read(cx).value().is_empty() {
            SharedString::default()
        } else if find.matches.is_empty() {
            t("find.no_results")
        } else {
            let total = if find.truncated {
                format!("{}+", MATCH_LIMIT)
            } else {
                find.matches.len().to_string()
            };
            let current = find.current.map_or(0, |index| index + 1);
            format!("{current} / {total}").into()
        };

        let options = find.options;
        let toggle = |id: &'static str, label: Toggle, selected: bool, tooltip: &str| {
            let button = Button::new(id)
                .ghost()
                .xsmall()
                .selected(selected)
                .tooltip(t(tooltip));
            match label {
                Toggle::Icon(icon) => button.icon(Icon::new(icon)),
                Toggle::Text(text) => button.label(text),
            }
        };
        let icon_button = |id: &'static str, icon: Lucide, tooltip: &str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(t(tooltip))
        };

        let mode_toggle = |mode: SearchMode| {
            cx.listener(move |this: &mut Self, _, _, cx| {
                this.toggle_find_option(
                    |options| {
                        options.mode = if options.mode == mode {
                            SearchMode::Normal
                        } else {
                            mode
                        }
                    },
                    cx,
                )
            })
        };

        // 输入框右端：匹配计数，再是区分大小写、全词、正则三个开关。
        let query_suffix = h_flex()
            .gap_0p5()
            .items_center()
            .child(
                div()
                    .mr_1()
                    .text_xs()
                    .text_color(muted)
                    .whitespace_nowrap()
                    .child(count),
            )
            .child(
                toggle(
                    "find-case",
                    Toggle::Icon(Lucide::CaseSensitive),
                    options.case_sensitive,
                    "find.case_sensitive",
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_find_option(|o| o.case_sensitive = !o.case_sensitive, cx)
                })),
            )
            .child(
                toggle(
                    "find-word",
                    Toggle::Icon(Lucide::WholeWord),
                    options.whole_word,
                    "find.whole_word",
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_find_option(|o| o.whole_word = !o.whole_word, cx)
                })),
            )
            .child(
                toggle(
                    "find-regex",
                    Toggle::Icon(Lucide::Regex),
                    options.mode == SearchMode::Regex,
                    "find.regex",
                )
                .on_click(mode_toggle(SearchMode::Regex)),
            );

        // 第三行收起时，里面有开着的选项就在「更多选项」上加个点，免得忘了。
        let hidden_active = options.mode == SearchMode::Extended
            || (options.mode == SearchMode::Regex && options.dot_matches_newline)
            || find.all_tabs
            || find.in_selection.is_some();
        let more = div()
            .relative()
            .child(
                icon_button("find-more", Lucide::Ellipsis, "find.more_options")
                    .selected(find.show_options)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(find) = this.find.as_mut() {
                            find.show_options = !find.show_options;
                            cx.notify();
                        }
                    })),
            )
            .when(!find.show_options && hidden_active, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(accent),
                )
            });

        let no_matches = find.matches.is_empty();
        let search_row = h_flex()
            .gap_1()
            .items_center()
            .child(
                Button::new("find-toggle-replace")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(if find.replace_mode {
                        Lucide::ChevronDown
                    } else {
                        Lucide::ChevronRight
                    }))
                    .tooltip(t("command.replace"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(find) = this.find.as_mut() {
                            find.replace_mode = !find.replace_mode;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&find.query).small().suffix(query_suffix)),
            )
            .child(
                icon_button("find-prev", Lucide::ArrowUp, "find.previous")
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| this.find_step(false, window, cx))),
            )
            .child(
                icon_button("find-next", Lucide::ArrowDown, "find.next")
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| this.find_step(true, window, cx))),
            )
            .child(
                Button::new("find-select-all")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Lucide::TextCursorInput))
                    .tooltip_with_action(
                        t("command.select_all_matches"),
                        &super::SelectAllMatches,
                        Some(FIND_KEY_CONTEXT),
                    )
                    .disabled(no_matches)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.select_all_matches(window, cx)),
                    ),
            )
            .child(more)
            .child(
                Button::new("find-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Close))
                    .tooltip(t("find.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );

        // 替换输入框与查找输入框左端对齐，右边是替换、全部替换。
        let replace_row = find.replace_mode.then(|| {
            h_flex()
                .gap_1()
                .items_center()
                .pl(px(26.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&find.replacement).small()),
                )
                .child(
                    icon_button("find-replace-one", Lucide::Replace, "find.replace_one")
                        .disabled(no_matches)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.replace_current(window, cx)),
                        ),
                )
                .child(
                    icon_button("find-replace-all", Lucide::ReplaceAll, "find.replace_all")
                        .disabled(no_matches)
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });

        // 不常用的选项，点「更多选项」才展开。
        let options_row = find.show_options.then(|| {
            h_flex()
                .gap_1()
                .items_center()
                .flex_wrap()
                .pl(px(26.))
                .child(
                    toggle(
                        "find-extended",
                        Toggle::Text("\\n"),
                        options.mode == SearchMode::Extended,
                        "find.extended",
                    )
                    .label(SharedString::from(format!(
                        "\\n {}",
                        self.t("find.extended_short")
                    )))
                    .on_click(mode_toggle(SearchMode::Extended)),
                )
                .children((options.mode == SearchMode::Regex).then(|| {
                    toggle(
                        "find-dot-all",
                        Toggle::Text(".\u{21b5}"),
                        options.dot_matches_newline,
                        "find.dot_matches_newline",
                    )
                    .label(t("find.dot_matches_newline"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_find_option(
                            |o| o.dot_matches_newline = !o.dot_matches_newline,
                            cx,
                        )
                    }))
                }))
                .child(
                    toggle(
                        "find-all-tabs",
                        Toggle::Icon(Lucide::Files),
                        find.all_tabs,
                        "find.all_tabs",
                    )
                    .label(t("find.all_tabs_short"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_find_all_tabs(cx))),
                )
                .child(
                    toggle(
                        "find-in-selection",
                        Toggle::Icon(Lucide::SquareDashedText),
                        find.in_selection.is_some(),
                        "find.in_selection",
                    )
                    .label(t("find.in_selection"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_in_selection(cx))),
                )
        });
        let panel = v_flex()
            .id("find-bar")
            .key_context(FIND_KEY_CONTEXT)
            .on_action(
                cx.listener(|this, _: &super::SelectAllMatches, window, cx| {
                    this.select_all_matches(window, cx)
                }),
            )
            .absolute()
            .top(px(8.))
            .right(px(style::SCROLLBAR_ALLOWANCE + 8.))
            .w(px(520.))
            .max_w_full()
            .p_1p5()
            .gap_1()
            .rounded(px(style::FLOAT_RADIUS))
            .border_1()
            .border_color(border)
            .bg(popover)
            .shadow_lg()
            .occlude()
            .child(search_row)
            .children(replace_row)
            .children(options_row)
            .children(self.render_find_all_results(find, cx))
            .children(
                find.error
                    .clone()
                    .map(|error| div().pl(px(26.)).text_xs().text_color(danger).child(error)),
            );
        Some(panel.into_any_element())
    }
}

impl Workbench {
    /// 「在所有标签中查找」的结果：按标签分组，每条是行号加该行内容。
    fn render_find_all_results(
        &self,
        find: &FindBar,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !find.all_tabs || find.query.read(cx).value().is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (muted, accent, border) = (theme.muted_foreground, theme.accent, theme.border);

        let total: usize = find.all_hits.iter().map(|group| group.hits.len()).sum();
        let summary = if total == 0 {
            self.t("find.no_results")
        } else if find.all_truncated {
            t_args(
                self.locale,
                "find.all_truncated",
                &[("count", total.to_string())],
            )
        } else {
            t_args(
                self.locale,
                "find.all_summary",
                &[
                    ("count", total.to_string()),
                    ("tabs", find.all_hits.len().to_string()),
                ],
            )
        };

        let mut rows = Vec::new();
        for (group_index, group) in find.all_hits.iter().enumerate() {
            rows.push(
                div()
                    .px_1()
                    .pt_1()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(SharedString::from(format!(
                        "{} ({})",
                        group.title,
                        group.hits.len()
                    )))
                    .into_any_element(),
            );
            for (hit_index, hit) in group.hits.iter().enumerate() {
                let (id, range) = (group.id, hit.range.clone());
                rows.push(
                    h_flex()
                        .id(("find-hit", group_index * ALL_TABS_PER_TAB + hit_index))
                        .gap_2()
                        .px_1()
                        .py_0p5()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(move |style| style.bg(accent))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_find_hit(id, range.clone(), window, cx)
                        }))
                        .child(
                            div()
                                .w(px(40.))
                                .flex_none()
                                .text_xs()
                                .text_right()
                                .text_color(muted)
                                .child(hit.line.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_xs()
                                .whitespace_nowrap()
                                .child(SharedString::from(hit.preview.clone())),
                        )
                        .into_any_element(),
                );
            }
        }

        Some(
            v_flex()
                .gap_1()
                .pt_1()
                .border_t_1()
                .border_color(border)
                .child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(muted)
                        .child(SharedString::from(summary)),
                )
                .child(
                    v_flex()
                        .id("find-all-results")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .children(rows),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
impl Workbench {
    /// 测试用：填入查找词与替换串，并立即查找。
    pub(super) fn set_find_text(
        &mut self,
        query: &str,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(find) = self.find.as_ref() else {
            return;
        };
        let (query_input, replacement_input) = (find.query.clone(), find.replacement.clone());
        query_input.update(cx, |input, cx| {
            input.set_value(query.to_string(), window, cx)
        });
        replacement_input.update(cx, |input, cx| {
            input.set_value(replacement.to_string(), window, cx)
        });
        self.refresh_find(true, cx);
    }
}

/// 开关按钮上显示的内容。
enum Toggle {
    Icon(Lucide),
    Text(&'static str),
}
