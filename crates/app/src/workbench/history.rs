//! 「历史」页：打开过的文件与关闭了的草稿，和设置页一样是标签条最后的特殊标签，不进会话。
//!
//! 文件来自 `Session::recent_files`（打开过就记，按路径去重）；草稿来自「最近关闭」。
//! 按今天 / 昨天 / 更早分组，可以筛选、搜索、重新打开、删除与清空。
//!
//! 多选：点行首的复选框、按住 Ctrl（macOS 上是 ⌘）点行，或按住 Shift 点出一段。有选中项时
//! 点行只切换选中，页头换成「打开 / 删除 / 取消选择」。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use chrono::{DateTime, Local, Utc};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use notelet_core::session::{TabId, TabKind};

use super::{Workbench, language_for};

/// 「历史」页的搜索框与筛选。
pub(super) struct HistoryView {
    search: Entity<InputState>,
    filter: HistoryFilter,
    /// 打开页面时已经不存在的文件；不在每次重绘时查磁盘。
    missing: HashSet<PathBuf>,
    /// 选中的项。
    pub(super) selected: Vec<HistoryKey>,
    /// Shift 点选的起点：上一次单独点选的那一行在列表里的位置。
    anchor: Option<usize>,
    _subscription: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HistoryFilter {
    All,
    Files,
    Drafts,
}

/// 历史里的一项指向什么。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum HistoryKey {
    File(PathBuf),
    Draft(TabId),
}

/// 一行的状态。
struct RowState {
    /// 文件正开着。
    is_open: bool,
    selected: bool,
    /// 有选中项：点行只切换选中，复选框一直显示。
    selecting: bool,
}

/// 列表里的一行。
pub(super) struct HistoryEntry {
    pub(super) key: HistoryKey,
    language: String,
    pub(super) title: String,
    detail: String,
    time: DateTime<Utc>,
    missing: bool,
}

impl Workbench {
    pub(super) fn open_history_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.is_none() {
            let search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(self.t("history.search_placeholder"))
            });
            let subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.history = Some(HistoryView {
                search,
                filter: HistoryFilter::All,
                missing: HashSet::new(),
                selected: Vec::new(),
                anchor: None,
                _subscription: subscription,
            });
        }
        let missing = self
            .session
            .recent_files
            .iter()
            .filter(|recent| !recent.path.exists())
            .map(|recent| recent.path.clone())
            .collect();
        if let Some(history) = self.history.as_mut() {
            history.missing = missing;
        }

        if !self.history_open {
            self.note_tab_switch();
        }
        self.compare = None;
        self.settings_open = false;
        self.stop_shortcut_recording(cx);
        self.history_open = true;
        self.history_tab = true;
        self.tab_scroll.scroll_to_item(self.session.tabs.len());
        self.focus_history(window, cx);
        cx.notify();
    }

    /// 关掉「历史」标签。正显示着就回到原来的标签。
    pub(super) fn close_history_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.history_tab && !self.history_open {
            return;
        }
        let was_open = self.history_open;
        if was_open {
            self.note_tab_switch();
        }
        self.history_tab = false;
        self.history_open = false;
        if was_open {
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_history(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.history {
            Some(history) => history
                .search
                .update(cx, |input, cx| input.focus(window, cx)),
            None => self.history_focus.focus(window, cx),
        }
    }

    /// 全部历史，最近的在前，已按筛选与搜索词过滤。
    pub(super) fn history_entries(&self, cx: &gpui_kit::App) -> Vec<HistoryEntry> {
        let (filter, query, missing) = match &self.history {
            Some(history) => (
                history.filter,
                history.search.read(cx).value().trim().to_lowercase(),
                Some(&history.missing),
            ),
            None => (HistoryFilter::All, String::new(), None),
        };

        let mut entries = Vec::new();
        if filter != HistoryFilter::Drafts {
            entries.extend(self.session.recent_files.iter().map(|recent| {
                let name = recent
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| recent.path.display().to_string());
                HistoryEntry {
                    key: HistoryKey::File(recent.path.clone()),
                    language: language_for(&recent.path).to_string(),
                    title: name,
                    detail: recent.path.display().to_string(),
                    time: recent.used_at,
                    missing: missing.is_some_and(|missing| missing.contains(&recent.path)),
                }
            }));
        }
        if filter != HistoryFilter::Files {
            entries.extend(
                self.session
                    .recently_closed
                    .iter()
                    .filter(|closed| matches!(closed.tab.kind, TabKind::Draft))
                    .map(|closed| {
                        let tab = &closed.tab;
                        let mut untitled = tab.clone();
                        untitled.title.clear();
                        untitled.summary.clear();
                        let mut detail = self.display_title(&untitled);
                        if tab.chars > 0 {
                            detail.push_str(" · ");
                            detail.push_str(&notelet_core::i18n::t_args(
                                self.locale,
                                "history.chars",
                                &[("count", tab.chars.to_string())],
                            ));
                        }
                        HistoryEntry {
                            key: HistoryKey::Draft(tab.id),
                            language: tab.language.clone(),
                            title: self.display_title(tab),
                            detail,
                            time: closed.closed_at,
                            missing: false,
                        }
                    }),
            );
        }
        if !query.is_empty() {
            entries.retain(|entry| {
                entry.title.to_lowercase().contains(&query)
                    || entry.detail.to_lowercase().contains(&query)
            });
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.time));
        entries
    }

    /// 重新打开：开着的文件直接切过去；关闭时有未保存修改的文件从「最近关闭」恢复，修改还在。
    pub(super) fn reopen_history(
        &mut self,
        key: &HistoryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            HistoryKey::Draft(id) => self.reopen(*id, window, cx),
            HistoryKey::File(path) => {
                let closed = self
                    .session
                    .recently_closed
                    .iter()
                    .rev()
                    .find(|closed| closed.tab.file_path() == Some(path.as_path()))
                    .map(|closed| closed.tab.id);
                let is_open = self
                    .session
                    .tabs
                    .iter()
                    .any(|tab| tab.file_path() == Some(path.as_path()));
                match closed {
                    Some(id) if !is_open => self.reopen(id, window, cx),
                    _ => self.open_path(path, window, cx),
                }
            }
        }
    }

    /// 从历史里删掉一项。文件只是不再列出；草稿连同草稿文件删掉，要先确认。
    pub(super) fn delete_history(
        &mut self,
        key: HistoryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            HistoryKey::File(path) => {
                self.session.forget_recent_file(&path);
                self.history_changed(cx);
            }
            HistoryKey::Draft(id) => {
                let name = self
                    .session
                    .recently_closed
                    .iter()
                    .find(|closed| closed.tab.id == id)
                    .map(|closed| self.display_title(&closed.tab))
                    .unwrap_or_default();
                let message = notelet_core::i18n::t_args(
                    self.locale,
                    "tab.delete_draft_message",
                    &[("name", name)],
                );
                self.confirm(
                    self.t("tab.delete_draft_title"),
                    message,
                    self.t("history.delete"),
                    move |this, _, cx| {
                        if this.session.forget_closed(id).is_some() {
                            this.delete_closed_drafts(&[id], cx);
                        }
                        this.history_changed(cx);
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// 清空历史：文件列表清掉，关闭了的草稿连同草稿文件删掉。
    pub(super) fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm(
            self.t("history.clear_title"),
            self.t("history.clear_message"),
            self.t("history.clear"),
            |this, _, cx| {
                let ids: Vec<TabId> = this
                    .session
                    .recently_closed
                    .drain(..)
                    .map(|closed| closed.tab.id)
                    .collect();
                this.session.recent_files.clear();
                this.delete_closed_drafts(&ids, cx);
                this.history_changed(cx);
            },
            window,
            cx,
        );
    }

    fn history_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_menus(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// 删除已经移出「最近关闭」的标签的草稿文件。
    fn delete_closed_drafts(&mut self, ids: &[TabId], cx: &mut Context<Self>) {
        for id in ids {
            self.delete_draft_after_writes(*id, cx);
        }
    }

    /// 确认框：确认后执行 `run`。确认按钮是红色的，用于删除这类撤销不了的操作。
    pub(super) fn confirm(
        &mut self,
        title: String,
        message: String,
        confirm: String,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.t("dialog.cancel");
        let entity = cx.entity();
        let run = std::rc::Rc::new(run);
        window.open_dialog(cx, move |dialog, _, _| {
            let entity = entity.clone();
            let run = run.clone();
            dialog
                .w(px(380.))
                .title(SharedString::from(title.clone()))
                .child(SharedString::from(message.clone()))
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-cancel")
                                .label(cancel.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-ok")
                                .danger()
                                .label(confirm.clone())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let run = run.clone();
                                    entity.update(cx, |this, cx| run(this, window, cx));
                                }),
                        ),
                )
        });
    }

    /// 点了第 `index` 行（列表当前的顺序）：Shift 选一段，Ctrl / ⌘ 或已有选中项时切换这一行，
    /// 否则打开它。
    pub(super) fn click_history_row(
        &mut self,
        index: usize,
        toggle: bool,
        range: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = self.history_entries(cx);
        let Some(key) = entries.get(index).map(|entry| entry.key.clone()) else {
            return;
        };
        let Some(history) = self.history.as_mut() else {
            return;
        };

        if range && let Some(anchor) = history.anchor {
            let (from, to) = (anchor.min(index), anchor.max(index));
            for entry in entries.iter().take(to + 1).skip(from) {
                if !history.selected.contains(&entry.key) {
                    history.selected.push(entry.key.clone());
                }
            }
        } else if toggle || range || !history.selected.is_empty() {
            match history
                .selected
                .iter()
                .position(|selected| *selected == key)
            {
                Some(position) => {
                    history.selected.remove(position);
                }
                None => history.selected.push(key),
            }
            history.anchor = Some(index);
        } else {
            self.reopen_history(&key, window, cx);
            return;
        }
        cx.notify();
    }

    pub(super) fn clear_history_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(history) = self.history.as_mut() {
            history.selected.clear();
            history.anchor = None;
            cx.notify();
        }
    }

    /// 选中且还在列表里的项（筛选掉或删掉了的不算），按列表顺序。
    fn selected_history(&self, cx: &gpui_kit::App) -> Vec<HistoryKey> {
        let Some(history) = &self.history else {
            return Vec::new();
        };
        self.history_entries(cx)
            .into_iter()
            .map(|entry| entry.key)
            .filter(|key| history.selected.contains(key))
            .collect()
    }

    /// 打开选中的全部项，最后停在列表里最靠前（最近）的那一项上。
    pub(super) fn open_selected_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.selected_history(cx);
        self.clear_history_selection(cx);
        for key in keys.iter().rev() {
            self.reopen_history(key, window, cx);
        }
    }

    /// 删除选中的全部项。里面有草稿时先确认一次。
    pub(super) fn delete_selected_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.selected_history(cx);
        if keys.is_empty() {
            return;
        }
        let drafts = keys
            .iter()
            .filter(|key| matches!(key, HistoryKey::Draft(_)))
            .count();
        let remove = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let mut ids = Vec::new();
            for key in &keys {
                match key {
                    HistoryKey::File(path) => {
                        this.session.forget_recent_file(path);
                    }
                    HistoryKey::Draft(id) => {
                        if this.session.forget_closed(*id).is_some() {
                            ids.push(*id);
                        }
                    }
                }
            }
            this.delete_closed_drafts(&ids, cx);
            this.clear_history_selection(cx);
            this.history_changed(cx);
        };
        if drafts == 0 {
            remove(self, window, cx);
            return;
        }
        let message = notelet_core::i18n::t_args(
            self.locale,
            "history.delete_selected_message",
            &[("count", drafts.to_string())],
        );
        self.confirm(
            self.t("history.delete_selected_title"),
            message,
            self.t("history.delete"),
            remove,
            window,
            cx,
        );
    }

    fn set_history_filter(&mut self, filter: HistoryFilter, cx: &mut Context<Self>) {
        if let Some(history) = self.history.as_mut() {
            history.filter = filter;
            cx.notify();
        }
    }

    pub(super) fn render_history_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(history) = self.history.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (border, muted, background, hover, selection) = (
            theme.border,
            theme.muted_foreground,
            theme.background,
            super::style::hover_background(),
            theme.list_active,
        );
        let t = |key: &str| SharedString::from(self.t(key));

        let filter = history.filter;
        let filter_button = |id: &'static str, value: HistoryFilter, label: &str| {
            Button::new(id)
                .ghost()
                .small()
                .selected(filter == value)
                .label(t(label))
                .on_click(cx.listener(move |this, _, _, cx| this.set_history_filter(value, cx)))
        };
        let selected_count = self.selected_history(cx).len();
        let header = h_flex()
            .px_6()
            .py_3()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(div().text_lg().child(t("history.title")))
            .child(div().flex_1());
        let header = if selected_count > 0 {
            let count = notelet_core::i18n::t_args(
                self.locale,
                "history.selected",
                &[("count", selected_count.to_string())],
            );
            header
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(SharedString::from(count)),
                )
                .child(
                    Button::new("history-open-selected")
                        .small()
                        .label(t("history.open_selected"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_selected_history(window, cx)
                        })),
                )
                .child(
                    Button::new("history-delete-selected")
                        .small()
                        .danger()
                        .label(t("history.delete"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.delete_selected_history(window, cx)
                        })),
                )
                .child(
                    Button::new("history-clear-selection")
                        .ghost()
                        .small()
                        .label(t("history.clear_selection"))
                        .on_click(cx.listener(|this, _, _, cx| this.clear_history_selection(cx))),
                )
        } else {
            header
                .child(filter_button(
                    "history-all",
                    HistoryFilter::All,
                    "history.filter_all",
                ))
                .child(filter_button(
                    "history-files",
                    HistoryFilter::Files,
                    "history.filter_files",
                ))
                .child(filter_button(
                    "history-drafts",
                    HistoryFilter::Drafts,
                    "history.filter_drafts",
                ))
                .child(div().w(px(220.)).child(Input::new(&history.search).small()))
                .child(
                    Button::new("history-clear")
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Trash))
                        .label(t("history.clear"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.clear_history(window, cx)),
                        ),
                )
        };
        let entries = self.history_entries(cx);
        let today = Local::now().date_naive();
        let mut groups: Vec<(SharedString, Vec<AnyElement>)> = Vec::new();
        let open_paths: HashMap<PathBuf, ()> = self
            .session
            .tabs
            .iter()
            .filter_map(|tab| tab.file_path().map(|path| (path.to_path_buf(), ())))
            .collect();
        for (index, entry) in entries.into_iter().enumerate() {
            let local = entry.time.with_timezone(&Local);
            let days = (today - local.date_naive()).num_days();
            let group = match days {
                ..=0 => t("history.today"),
                1 => t("history.yesterday"),
                _ => t("history.earlier"),
            };
            if groups.last().is_none_or(|(name, _)| *name != group) {
                groups.push((group, Vec::new()));
            }
            let is_open =
                matches!(&entry.key, HistoryKey::File(path) if open_paths.contains_key(path));
            let state = RowState {
                is_open,
                selected: history.selected.contains(&entry.key),
                selecting: selected_count > 0,
            };
            let row = self.render_history_row(index, entry, state, (muted, hover, selection), cx);
            if let Some((_, rows)) = groups.last_mut() {
                rows.push(row);
            }
        }

        let body = if groups.is_empty() {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child(t("history.empty"))
                .into_any_element()
        } else {
            v_flex()
                .id("history-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_6()
                .py_3()
                .gap_4()
                .children(groups.into_iter().map(|(name, rows)| {
                    v_flex()
                        .gap_0p5()
                        .child(div().px_2().pb_1().text_xs().text_color(muted).child(name))
                        .children(rows)
                }))
                .into_any_element()
        };

        v_flex()
            .size_full()
            .bg(background)
            .track_focus(&self.history_focus)
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_history_row(
        &self,
        index: usize,
        entry: HistoryEntry,
        state: RowState,
        (muted, hover, selection): (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let RowState {
            is_open,
            selected,
            selecting,
        } = state;
        let group = SharedString::from(format!("history-row-{index}"));
        let exact = entry
            .time
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let relative = self.relative_time(entry.time);
        let mut detail = entry.detail.clone();
        if entry.missing {
            detail = format!("{detail} · {}", self.t("history.missing"));
        } else if is_open {
            detail = format!("{detail} · {}", self.t("history.open"));
        }
        let delete_key = entry.key.clone();
        let delete_label = SharedString::from(self.t("history.delete"));

        h_flex()
            .id(("history-row", index))
            .group(group.clone())
            .px_2()
            .py_1p5()
            .gap_3()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when(selected, |row| row.bg(selection))
            .when(entry.missing, |row| row.opacity(0.55))
            // 行首：平时是语言图标，悬停或多选时换成复选框。
            .child(
                div()
                    .relative()
                    .size(px(16.))
                    .flex_none()
                    .child(
                        div()
                            .when(selecting, |icon| icon.invisible())
                            .group_hover(group.clone(), |style| style.invisible())
                            .child(
                                Icon::new(super::chrome::language_icon(&entry.language))
                                    .size(px(16.))
                                    .text_color(muted),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .when(!selecting, |checkbox| {
                                checkbox
                                    .invisible()
                                    .group_hover(group.clone(), |style| style.visible())
                            })
                            .child(
                                Checkbox::new(("history-check", index))
                                    .checked(selected)
                                    .on_click({
                                        let entity = cx.entity();
                                        move |_, window, cx| {
                                            cx.stop_propagation();
                                            entity.update(cx, |this, cx| {
                                                this.click_history_row(
                                                    index, true, false, window, cx,
                                                )
                                            });
                                        }
                                    }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(entry.title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .id(("history-time", index))
                    .flex_none()
                    .text_xs()
                    .text_color(muted)
                    .tooltip(move |window, cx| Tooltip::new(exact.clone()).build(window, cx))
                    .child(relative),
            )
            .child(
                Button::new(("history-delete", index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Close))
                    .tooltip(delete_label)
                    .invisible()
                    .group_hover(group, |style| style.visible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete_history(delete_key.clone(), window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let modifiers = event.modifiers();
                // Ctrl（macOS 上是 ⌘）点行切换选中。
                let toggle = if cfg!(target_os = "macos") {
                    modifiers.platform
                } else {
                    modifiers.control
                };
                this.click_history_row(index, toggle, modifiers.shift, window, cx)
            }))
            .into_any_element()
    }

    /// 「刚刚」「5 分钟前」「3 小时前」；超过一天显示日期与时间。
    fn relative_time(&self, time: DateTime<Utc>) -> String {
        let elapsed = Utc::now() - time;
        let minutes = elapsed.num_minutes();
        let args = |n: i64| [("count", n.to_string())];
        match minutes {
            ..1 => self.t("history.just_now"),
            1..60 => notelet_core::i18n::t_args(self.locale, "history.minutes_ago", &args(minutes)),
            60..1440 => {
                notelet_core::i18n::t_args(self.locale, "history.hours_ago", &args(minutes / 60))
            }
            _ => time.with_timezone(&Local).format("%m-%d %H:%M").to_string(),
        }
    }
}
