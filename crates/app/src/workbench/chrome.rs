//! 窗口外框：自绘标题栏（菜单按钮、标签、主题按钮、窗口按钮）、工具栏、状态栏，以及标签的右键菜单与重命名。
//!
//! 标题栏整条是拖动区（Windows 上命中测试返回 `HTCAPTION`），所以里面可点的部分都包一层 `occlude()`，
//! 挡住拖动区，鼠标事件才会交给按钮和标签；标签右侧的空白不挡，可以拖动窗口、双击最大化。
//!
//! macOS 上菜单走系统菜单栏，标题栏不放菜单按钮，也不响应 Option 键；左侧红绿灯的位置由 `TitleBar` 留出。

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, TitleBar, WindowExt as _,
    h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, relative,
};
use notelet_core::editing;
use notelet_core::fileio::{FileEncoding, LineEnding};
use notelet_core::language::{LanguageKind, language_kind};
use notelet_core::session::TabId;
use notelet_core::session::{PreviewMode, Tab, TabKind};
use notelet_core::settings::{TabDoubleClick, TabMiddleClick, Theme as ThemeSetting};
use notelet_shell::CursorInfo;

use super::menus::fill_popup;
use super::motion::{TabBackground, TabKey};
use super::style;
use super::{CommandPalette, GoToLine, Workbench};

impl Workbench {
    // ----- 标题栏 -----

    pub(super) fn render_title_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let menu = (!cfg!(target_os = "macos")).then(|| self.render_menu_area(window, cx));
        let tabs = self.render_tab_bar(window, cx);
        let entity = cx.entity();
        let new_tab = Button::new("new-tab")
            .icon(IconName::Plus)
            .ghost()
            .small()
            .tooltip(SharedString::from(self.t("tab.new")))
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| this.new_draft(None, window, cx));
            });
        // 标题栏两侧的按钮与标签垂直居中对齐。
        let slot = |element: AnyElement| {
            h_flex()
                .occlude()
                .h(px(style::TAB_HEIGHT))
                .flex_none()
                .items_center()
                .child(element)
        };

        // 右侧的小窗与主题按钮和系统的最小化 / 最大化 / 关闭按钮在同一条水平中线上：它们按整条标题栏高度居中，
        // 不能像标签那样贴底，否则会低 (TITLE_BAR_HEIGHT - TAB_HEIGHT) / 2。
        let centered = |element: AnyElement| {
            h_flex()
                .occlude()
                .h(px(style::TITLE_BAR_HEIGHT))
                .flex_none()
                .items_center()
                .child(element)
        };

        // TitleBar 的内容条按内容撑宽，标签一多就把窗口按钮挤出窗口。内容放进绝对定位的一层，
        // 不参与内容条的尺寸计算，宽度跟随标题栏，标签条才会在放不下时滚动。
        TitleBar::new()
            .h(px(style::TITLE_BAR_HEIGHT))
            .border_b_0()
            .child(
                div().size_full().relative().child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .items_end()
                        .gap_1()
                        .children(menu.map(slot))
                        .child(
                            h_flex()
                                .occlude()
                                .h_full()
                                .items_end()
                                .min_w_0()
                                .flex_shrink(1.)
                                .child(tabs),
                        )
                        .child(slot(new_tab.into_any_element()))
                        // 空白处不挡拖动区：拖动窗口、双击最大化。
                        .child(div().flex_1().h_full().min_w(px(48.)))
                        .child(centered(self.render_mini_button(cx)))
                        .child(centered(self.render_theme_button(cx).into_any_element()).pr_1()),
                ),
            )
    }
    /// 菜单区：默认是一个菜单按钮；设置为常驻或按 Alt 时展开为菜单栏。
    fn render_menu_area(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.settings.show_menu_bar || self.menu_bar_open {
            let entity = cx.entity();
            return div()
                .on_mouse_down_out(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.close_menu_bar(cx));
                })
                .child(self.menu_bar.clone())
                .into_any_element();
        }

        let specs = Rc::new(self.menu_specs());
        // 命令发给渲染时有焦点的元素（编辑器、设置页、预览或主视图），和菜单栏一致。
        // 在打开菜单时再取会取到菜单按钮自己，编辑器的复制、粘贴就收不到了。
        let focus = window
            .focused(cx)
            .unwrap_or_else(|| self.root_focus.clone());
        Button::new("app-menu")
            .icon(Icon::new(Lucide::Menu))
            .ghost()
            .small()
            .tooltip(SharedString::from(self.t("menu.app")))
            .dropdown_menu(move |menu, window, cx| {
                let mut menu = menu.action_context(focus.clone());
                for spec in specs.iter() {
                    let entries = spec.entries.clone();
                    menu = menu.submenu(spec.label.clone(), window, cx, move |menu, window, cx| {
                        fill_popup(menu, &entries, window, cx)
                    });
                }
                menu
            })
            .into_any_element()
    }

    fn render_theme_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, key) = match self.settings.theme {
            ThemeSetting::System => (Lucide::SunMoon, "theme.system"),
            ThemeSetting::Light => (Lucide::Sun, "theme.light"),
            ThemeSetting::Dark => (Lucide::Moon, "theme.dark"),
        };
        let tooltip = i18n_args(self, "theme.button_tooltip", &[("theme", self.t(key))]);
        let entity = cx.entity();
        Button::new("theme")
            .icon(Icon::new(icon))
            .ghost()
            .small()
            .tooltip(SharedString::from(tooltip))
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| this.cycle_theme(window, cx));
            })
    }

    /// 标签条：活动标签用纸面色并与下方连成一片，其余标签透明，之间用细竖线分隔，悬停时显出淡底色。
    /// 放不下时横向滚动，右端出现下拉按钮列出全部标签。
    fn render_tab_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (surface, foreground, muted, border) = (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.border,
        );
        let chrome = theme.title_bar;
        let drop_target = theme.drop_target;
        let hover = style::hover_background();
        let close_label: SharedString = self.t("tab.close").into();
        let labels = Rc::new(TabMenuLabels::new(self));
        let entity = cx.entity();
        let count = self.session.tabs.len();
        // 设置页显示时，设置标签是活动标签，会话里的标签都不算活动。
        let active_index = self
            .session
            .active
            .filter(|_| !self.page_open())
            .and_then(|id| self.session.tabs.iter().position(|tab| tab.id == id));

        let motion = self.tab_motion();
        // 新标签展开时宽度逐帧变大，切换时那一次滚动是按零宽算的，展开期间每帧重新滚到它。
        if let Some(index) = active_index
            && motion.is_entering(self.session.tabs[index].created_at)
        {
            self.tab_scroll.scroll_to_item(index);
        }
        let tabs: Vec<AnyElement> = self
            .session
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let id = tab.id;
                let active = active_index == Some(index);
                let dirty = matches!(tab.kind, TabKind::File { dirty: true, .. });
                let title: SharedString = self.display_title(tab).into();
                let detail: SharedString = self.tab_tooltip_detail(tab).into();
                // 大文件模式不高亮，按纯文本显示图标，和状态信息里的语言一致。
                let language = if self.large.contains(&id) {
                    "plain"
                } else {
                    tab.language.as_str()
                };
                let icon = Icon::new(language_icon(language))
                    .size(px(style::TAB_ICON_SIZE))
                    .flex_none();
                let group = SharedString::from(format!("tab-{index}"));
                // 活动标签和它左边的标签不画分隔线，活动标签两侧本来就有色差。设置标签排在最后。
                let next_active = if index + 1 < count {
                    active_index == Some(index + 1)
                } else {
                    self.page_tabs()
                        .first()
                        .is_some_and(|key| self.is_page_active(*key))
                };
                let has_next = index + 1 < count || !self.page_tabs().is_empty();
                let separator = !active && !next_active && has_next;
                let menu = TabMenu {
                    id,
                    is_last: index + 1 == count,
                    is_only: count == 1,
                    is_active: active,
                    has_path: self.tab_path(tab).is_some(),
                    dirty_file: matches!(tab.kind, TabKind::File { dirty: true, .. }),
                    favorite: tab.file_path().map(|path| self.session.is_favorite(path)),
                    discard: match tab.kind {
                        TabKind::Draft => Some(labels.delete_draft.clone()),
                        TabKind::File { dirty: true, .. } => Some(labels.discard_changes.clone()),
                        TabKind::File { dirty: false, .. } => None,
                    },
                    labels: labels.clone(),
                };

                let close_entity = entity.clone();
                let close = div()
                    .id(("close-tab", index))
                    .size(px(18.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_color(muted)
                    .hover(move |style| style.bg(hover).text_color(foreground))
                    .when(!active, |close| {
                        close
                            .invisible()
                            .group_hover(group.clone(), |style| style.visible())
                    })
                    .tooltip({
                        let label = close_label.clone();
                        move |window, cx| Tooltip::new(label.clone()).build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |event, window, cx| {
                        cx.stop_propagation();
                        // Shift + 点关闭按钮：关闭并丢弃草稿或未保存的修改。
                        let discard = event.modifiers().shift;
                        close_entity.update(cx, |this, cx| {
                            if discard {
                                this.close_discarding(id, window, cx);
                            } else {
                                this.close(id, window, cx);
                            }
                        });
                    })
                    .child(Icon::new(IconName::Close).size(px(12.)));
                // 文件有未保存的修改时显示圆点，悬停时换成关闭按钮。
                let dirty_dot = dirty.then(|| {
                    div()
                        .absolute()
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .group_hover(group.clone(), |style| style.invisible())
                        .child(
                            div()
                                .size(px(7.))
                                .rounded_full()
                                .bg(foreground.opacity(0.55)),
                        )
                });
                let close_slot = div()
                    .relative()
                    .size(px(18.))
                    .flex_none()
                    .children(dirty_dot)
                    .child(if dirty {
                        close
                            .invisible()
                            .group_hover(group.clone(), |s| s.visible())
                    } else {
                        close
                    });

                let click_entity = entity.clone();
                let drop_entity = entity.clone();
                let middle_entity = entity.clone();
                let menu_entity = entity.clone();
                let dragged = DraggedTab {
                    id,
                    title: title.clone(),
                };
                let hover_entity = entity.clone();
                let tab_element = div()
                    .id(("tab", index))
                    .group(group.clone())
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(px(style::TAB_HEIGHT))
                    .min_w(px(style::TAB_MIN_WIDTH))
                    .max_w(px(style::TAB_MAX_WIDTH))
                    .pl(px(12.))
                    .pr(px(7.))
                    .rounded_t(px(style::TAB_RADIUS))
                    .text_size(px(13.))
                    .when(active, |tab| tab.text_color(foreground))
                    .when(!active, |tab| {
                        tab.text_color(muted)
                            .hover(move |style| style.text_color(foreground))
                    })
                    // 背景单独一层，切换与悬停时淡入淡出；文字画在它上面。
                    .child(motion.background(TabBackground {
                        id: TabKey::Tab(id),
                        active,
                        surface,
                        chrome,
                        hover,
                    }))
                    .children(separator.then(|| {
                        div()
                            .absolute()
                            .right_0()
                            .top(px(8.))
                            .bottom(px(8.))
                            .w(px(1.))
                            .bg(border)
                            .group_hover(group.clone(), |style| style.invisible())
                    }))
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title.clone()),
                    )
                    .child(close_slot)
                    .tooltip(move |window, cx| {
                        let (title, detail) = (title.clone(), detail.clone());
                        Tooltip::element(move |_, cx| {
                            gpui_kit::component::v_flex()
                                .max_w(px(480.))
                                .gap_0p5()
                                .child(title.clone())
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(detail.clone()),
                                )
                        })
                        .build(window, cx)
                    })
                    .on_click(move |event, window, cx| {
                        click_entity.update(cx, |this, cx| {
                            if event.click_count() == 2 {
                                match this.settings.tab_double_click {
                                    TabDoubleClick::Rename => this.prompt_rename(id, window, cx),
                                    TabDoubleClick::Close => this.close(id, window, cx),
                                }
                            } else {
                                this.activate_index(index, window, cx);
                            }
                        });
                    })
                    // 中键关闭，和浏览器一致；设置可改成关闭并丢弃，Shift + 中键反过来。
                    .on_mouse_down(MouseButton::Middle, move |event, window, cx| {
                        cx.stop_propagation();
                        let shift = event.modifiers.shift;
                        middle_entity.update(cx, |this, cx| {
                            if this.middle_click_discards(id, shift) {
                                this.close_discarding(id, window, cx);
                            } else {
                                this.close(id, window, cx);
                            }
                        });
                    })
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .drag_over::<DraggedTab>(move |style, _, _, _| style.bg(drop_target))
                    .on_drop(move |dragged: &DraggedTab, _, cx| {
                        drop_entity.update(cx, |this, cx| this.move_tab(dragged.id, index, cx));
                    })
                    .on_hover(move |hovered, _, cx| {
                        hover_entity.update(cx, |this, cx| {
                            this.set_tab_hover(TabKey::Tab(id), *hovered, cx)
                        });
                    })
                    .context_menu(move |popup, _, _| menu.build(popup, &menu_entity));
                motion.enter(id, tab.created_at, tab_element)
            })
            .chain(
                self.page_tabs()
                    .into_iter()
                    .map(|key| self.render_page_tab(key, cx)),
            )
            .collect();

        // 放不下时才显示下拉按钮。是否放得下要等布局之后才知道：布局结果变了就下一帧再画一次。
        let overflow = self.tab_scroll.max_offset().x > px(0.);
        let measured = self.tab_scroll.clone();
        let weak = cx.entity().downgrade();
        let strip = div()
            .on_children_prepainted(move |_, window, _| {
                if (measured.max_offset().x > px(0.)) != overflow {
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        weak.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            })
            .id("tab-strip")
            .h_full()
            .min_w_0()
            .flex()
            .items_end()
            // 留出活动标签两侧外翻圆角的位置，免得被滚动区裁掉。
            .px(px(style::TAB_FLARE))
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .children(tabs);
        let _ = window;

        h_flex()
            .h_full()
            .min_w_0()
            .items_end()
            .child(strip)
            .children(overflow.then(|| self.render_tab_overflow(cx)))
    }

    /// 标签条最后的特殊标签（「历史」、设置），按这个顺序排。
    pub(super) fn page_tabs(&self) -> Vec<TabKey> {
        [
            (self.history_tab, TabKey::History),
            (self.settings_tab, TabKey::Settings),
        ]
        .into_iter()
        .filter_map(|(shown, key)| shown.then_some(key))
        .collect()
    }

    fn is_page_active(&self, key: TabKey) -> bool {
        match key {
            TabKey::Settings => self.settings_open,
            TabKey::History => self.history_open,
            TabKey::Tab(_) => false,
        }
    }

    /// 设置页、「历史」页的标签：排在标签条最后，不进会话，不能拖动；关闭即关闭这一页。
    fn render_page_tab(&self, key: TabKey, cx: &Context<Self>) -> AnyElement {
        type PageAction = fn(&mut Workbench, &mut Window, &mut Context<Workbench>);
        let (open, close_page, icon, title_key): (PageAction, PageAction, Icon, &str) = match key {
            TabKey::History => (
                Workbench::open_history_page,
                Workbench::close_history_page,
                Icon::new(Lucide::Clock),
                "history.title",
            ),
            _ => (
                Workbench::open_settings_page,
                Workbench::close_settings_page,
                Icon::new(IconName::Settings),
                "settings.title",
            ),
        };
        let theme = cx.theme();
        let (surface, foreground, muted, chrome) = (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.title_bar,
        );
        let hover = style::hover_background();
        let active = self.is_page_active(key);
        let group = SharedString::from(format!("tab-{key}"));
        let close_label: SharedString = self.t("tab.close").into();
        let title: SharedString = self.t(title_key).into();
        let (click, close_entity, middle) = (cx.entity(), cx.entity(), cx.entity());

        let close = div()
            .id(SharedString::from(format!("close-{key}-tab")))
            .size(px(18.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_color(muted)
            .hover(move |style| style.bg(hover).text_color(foreground))
            .when(!active, |close| {
                close
                    .invisible()
                    .group_hover(group.clone(), |style| style.visible())
            })
            .tooltip(move |window, cx| Tooltip::new(close_label.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                close_entity.update(cx, |this, cx| close_page(this, window, cx));
            })
            .child(Icon::new(IconName::Close).size(px(12.)));

        div()
            .id(SharedString::from(format!("tab-{key}")))
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(style::TAB_HEIGHT))
            .min_w(px(style::TAB_MIN_WIDTH))
            .max_w(px(style::TAB_MAX_WIDTH))
            .pl(px(12.))
            .pr(px(7.))
            .rounded_t(px(style::TAB_RADIUS))
            .text_size(px(13.))
            .when(active, |tab| tab.text_color(foreground))
            .when(!active, |tab| {
                tab.text_color(muted)
                    .hover(move |style| style.text_color(foreground))
            })
            .child(self.tab_motion().background(TabBackground {
                id: key,
                active,
                surface,
                chrome,
                hover,
            }))
            .child(icon.size(px(style::TAB_ICON_SIZE)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title),
            )
            .child(close)
            .on_click(move |_, window, cx| {
                click.update(cx, |this, cx| open(this, window, cx));
            })
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                cx.stop_propagation();
                middle.update(cx, |this, cx| close_page(this, window, cx));
            })
            .on_hover({
                let entity = cx.entity();
                move |hovered, _, cx| {
                    entity.update(cx, |this, cx| this.set_tab_hover(key, *hovered, cx));
                }
            })
            .into_any_element()
    }

    /// 标签放不下时右端的下拉按钮，列出全部标签。
    fn render_tab_overflow(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let active = self.session.active;
        let tabs: Vec<(usize, SharedString, bool)> = self
            .session
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                (
                    index,
                    self.display_title(tab).into(),
                    Some(tab.id) == active,
                )
            })
            .collect();
        h_flex()
            .h(px(style::TAB_HEIGHT))
            .flex_none()
            .items_center()
            .child(
                Button::new("tab-overflow")
                    .icon(IconName::ChevronDown)
                    .ghost()
                    .small()
                    .tooltip(SharedString::from(self.t("tab.all_tabs")))
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.scrollable(true);
                        for (index, title, checked) in &tabs {
                            let entity = entity.clone();
                            let index = *index;
                            menu = menu.item(
                                PopupMenuItem::new(title.clone())
                                    .checked(*checked)
                                    .on_click(move |_, window, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.activate_index(index, window, cx);
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
    }
    /// 把标签拖到第 `to` 个标签上：往右拖落在它之后，往左拖落在它之前。
    pub(super) fn move_tab(&mut self, id: TabId, to: usize, cx: &mut Context<Self>) {
        if !self.session.move_tab(id, to) {
            return;
        }
        if let Some(index) = self.session.tabs.iter().position(|tab| tab.id == id) {
            self.tab_scroll.scroll_to_item(index);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    // ----- 菜单栏的 Alt 开关 -----

    /// 只按下 Alt 再松开（中间没有按别的键、没有点鼠标）时临时展开或收起菜单栏，和 Windows 应用的习惯一致。
    /// macOS 用系统菜单栏，Option 键不做这件事。
    pub(super) fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cfg!(target_os = "macos") {
            return;
        }

        if event.modifiers == Modifiers::alt() {
            let simulated = self
                .alt_ignored_until
                .is_some_and(|until| std::time::Instant::now() < until);
            self.alt_armed = !simulated;
            return;
        }

        let released_alone = self.alt_armed && event.modifiers == Modifiers::default();
        self.alt_armed = false;
        if released_alone && !self.settings.show_menu_bar {
            self.menu_bar_open = !self.menu_bar_open;
            cx.notify();
        }
    }

    pub(super) fn on_any_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.alt_armed = false;
        if event.keystroke.key == "escape" {
            self.close_menu_bar(cx);
            // 结果浮窗开着时 Esc 只关它，不再交给编辑器（如取消多光标）。
            if self.time_tool.is_some() {
                self.dismiss_time_tool(window, cx);
                cx.stop_propagation();
            } else if self.line_tool.is_some() {
                self.dismiss_line_tool(window, cx);
                cx.stop_propagation();
            } else if self.report.is_some() {
                self.dismiss_report(window, cx);
                cx.stop_propagation();
            } else if self.find_is_open() {
                self.close_find(window, cx);
                cx.stop_propagation();
            }
        }
    }

    pub(super) fn on_any_mouse_down(
        &mut self,
        _: &MouseDownEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.alt_armed = false;
    }

    fn close_menu_bar(&mut self, cx: &mut Context<Self>) {
        if self.menu_bar_open {
            self.menu_bar_open = false;
            cx.notify();
        }
    }

    // ----- 工具栏 -----

    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        // 发命令的按钮：先把焦点还给编辑器，再按快捷键同样的路径派发；提示里带上快捷键。
        let button = |id: SharedString, tool: super::toolbar::Tool| {
            let mut tooltip = self.t(tool.label_key);
            if let Some(shortcut) = super::settings_page::shortcut_text(tool.action.as_ref(), cx) {
                tooltip.push_str(&format!(" ({shortcut})"));
            }
            let selected = tool.toggled.is_some_and(|toggled| toggled(&self.settings));
            let entity = entity.clone();
            let action = tool.action;
            Button::new(id)
                .icon(Icon::new(tool.icon))
                .ghost()
                .w(px(style::TOOL_BUTTON_WIDTH))
                .h(px(style::TOOL_BUTTON_HEIGHT))
                .tooltip(SharedString::from(tooltip))
                .selected(selected)
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| this.focus_content(window, cx));
                    window.dispatch_action(action.boxed_clone(), cx);
                })
        };
        let separator = || div().w(px(1.)).h(px(18.)).mx_2().bg(cx.theme().border);
        let slots = super::toolbar::slots(&self.settings.toolbar, &self.ops, &self.settings.tools);
        let items: Vec<AnyElement> = slots
            .into_iter()
            .enumerate()
            .map(|(index, slot)| match slot {
                super::toolbar::Slot::Tool(tool) => {
                    let id = SharedString::from(format!("tb-{index}-{}", tool.id));
                    button(id, tool).into_any_element()
                }
                super::toolbar::Slot::Separator => separator().into_any_element(),
            })
            .collect();

        let palette_entity = entity.clone();
        let menu_entity = entity.clone();
        let menu_labels = [
            SharedString::from(self.t("toolbar.edit")),
            SharedString::from(self.t("toolbar.reset")),
            SharedString::from(self.t("toolbar.hide")),
        ];
        h_flex()
            .id("toolbar")
            .h(px(style::TOOLBAR_HEIGHT))
            .px_3()
            .gap(px(2.))
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border)
            // 右键：编辑工具栏（打开设置并滚到工具栏按钮）、恢复默认按钮、隐藏工具栏。
            .context_menu(move |menu, _, _| {
                let [edit, reset, hide] = menu_labels.clone();
                let (edit_entity, reset_entity, hide_entity) = (
                    menu_entity.clone(),
                    menu_entity.clone(),
                    menu_entity.clone(),
                );
                menu.item(PopupMenuItem::new(edit).on_click(move |_, window, cx| {
                    edit_entity.update(cx, |this, cx| this.edit_toolbar(window, cx));
                }))
                .item(PopupMenuItem::new(reset).on_click(move |_, window, cx| {
                    reset_entity.update(cx, |this, cx| {
                        this.change_settings(window, cx, |s| {
                            s.toolbar = notelet_core::settings::Settings::default().toolbar
                        })
                    });
                }))
                .separator()
                .item(PopupMenuItem::new(hide).on_click(move |_, window, cx| {
                    hide_entity.update(cx, |this, cx| {
                        this.change_settings(window, cx, |s| s.show_toolbar = false)
                    });
                }))
            })
            .children(items)
            .child(div().flex_1())
            .child(
                Button::new("tb-palette")
                    .icon(Icon::new(Lucide::Ellipsis))
                    .ghost()
                    .w(px(style::TOOL_BUTTON_WIDTH))
                    .h(px(style::TOOL_BUTTON_HEIGHT))
                    .tooltip(SharedString::from(self.t("command.palette")))
                    .on_click(move |_, window, cx| {
                        palette_entity.update(cx, |this, cx| {
                            this.on_command_palette(&CommandPalette, window, cx)
                        });
                    }),
            )
    }
    // ----- 状态栏 -----

    /// 状态信息浮在编辑区右下角：行列号（点开转到行）、Markdown 预览切换、语言、换行符、编码。
    /// 消息（如「已保存」）浮在左下角，几秒后自动消失。设置页与对比视图里不显示右下角的控件。
    pub(super) fn render_status_overlay(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        let theme = cx.theme();
        let (border, popover, muted) = (theme.border, theme.popover, theme.muted_foreground);
        let pill = move || {
            h_flex()
                .absolute()
                .bottom(px(style::FLOAT_INSET))
                .h(px(style::FLOAT_HEIGHT))
                .px_1()
                .gap_0p5()
                .rounded(px(style::FLOAT_RADIUS))
                .border_1()
                .border_color(border)
                .bg(popover)
                .shadow_sm()
                .text_xs()
                .text_color(muted)
                .occlude()
        };

        if !self.status.is_empty() {
            overlays.push(
                pill()
                    .left(px(style::FLOAT_INSET))
                    .max_w(relative(0.6))
                    .px_2()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(self.status.clone()),
                    )
                    .into_any_element(),
            );
        }

        if !self.settings.show_status_bar
            || self.page_open()
            || self.compare.is_some()
            || self.mini.is_some()
        {
            return overlays;
        }
        let Some(tab) = self.session.active_tab().cloned() else {
            return overlays;
        };

        let mut items: Vec<AnyElement> = Vec::new();
        if let Some(cursor) = self.active_editor().map(|editor| editor.read(cx).cursor())
            && self.preview_mode() != PreviewMode::Preview
        {
            let entity = cx.entity();
            items.push(
                Button::new("status-cursor")
                    .ghost()
                    .xsmall()
                    .label(self.cursor_text(cursor))
                    .tooltip(SharedString::from(self.t("command.go_to_line")))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.on_go_to_line(&GoToLine, window, cx));
                    })
                    .into_any_element(),
            );
        }
        if let Some(switch) = self.render_preview_switch(cx) {
            items.push(switch);
        }
        let language = if self.large.contains(&tab.id) {
            "plain"
        } else {
            tab.language.as_str()
        };
        let label = self.t(&format!("language.{language}")).into();
        items.push(self.render_language_button(label, cx).into_any_element());
        items.push(self.render_line_ending_button(&tab, cx).into_any_element());
        items.push(self.render_encoding_button(&tab, cx).into_any_element());
        items.push(self.render_zoom_button(cx));

        overlays.push(
            pill()
                // 让开编辑器右侧的滚动条。
                .right(px(style::FLOAT_INSET + style::SCROLLBAR_ALLOWANCE))
                .children(items)
                .into_any_element(),
        );
        overlays
    }
    /// 状态栏里的换行符，点开选 LF / CRLF，保存时生效。
    fn render_line_ending_button(
        &self,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let current = tab.line_ending();
        let label = |value: LineEnding| match value {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
        };
        let id = tab.id;
        let entity = cx.entity();
        let tooltip = SharedString::from(self.t("status.line_ending_tooltip"));
        Button::new("status-line-ending")
            .ghost()
            .xsmall()
            .label(label(current))
            .tooltip(tooltip)
            .dropdown_menu(move |mut menu, _, _| {
                for value in [LineEnding::Lf, LineEnding::CrLf] {
                    let entity = entity.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(value))
                            .checked(value == current)
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |this, cx| this.set_line_ending(id, value, cx));
                            }),
                    );
                }
                menu
            })
    }

    /// 状态栏里的编码：「用编码保存」改保存时的编码，「用编码重新打开」按所选编码重新读磁盘上的文件。
    fn render_encoding_button(
        &self,
        tab: &Tab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let current = tab.encoding();
        let id = tab.id;
        let is_file = tab.file_path().is_some();
        let entity = cx.entity();
        let tooltip = SharedString::from(self.t("status.encoding_tooltip"));
        let save_label = SharedString::from(self.t("status.encoding_save"));
        let reopen_label = SharedString::from(self.t("status.encoding_reopen"));
        Button::new("status-encoding")
            .ghost()
            .xsmall()
            .label(current.label())
            .tooltip(tooltip)
            .dropdown_menu(move |menu, window, cx| {
                let save_entity = entity.clone();
                let mut menu =
                    menu.submenu(save_label.clone(), window, cx, move |mut menu, _, _| {
                        for value in FileEncoding::ALL {
                            let entity = save_entity.clone();
                            menu = menu.item(
                                PopupMenuItem::new(value.label())
                                    .checked(value == current)
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.set_encoding(id, value, cx)
                                        });
                                    }),
                            );
                        }
                        menu
                    });
                if is_file {
                    let reopen_entity = entity.clone();
                    menu = menu.submenu(reopen_label.clone(), window, cx, move |mut menu, _, _| {
                        for value in FileEncoding::ALL {
                            let entity = reopen_entity.clone();
                            menu = menu.item(PopupMenuItem::new(value.label()).on_click(
                                move |_, window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.reopen_with_encoding(id, value, window, cx);
                                    });
                                },
                            ));
                        }
                        menu
                    });
                }
                menu
            })
    }

    pub(super) fn set_encoding(&mut self, id: TabId, value: FileEncoding, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.encoding() == value {
            return;
        }
        tab.set_encoding(value);
        tab.touch();
        self.schedule_save(cx);
        cx.notify();
    }

    /// 按所选编码重新读取磁盘上的文件。有未保存的修改时先确认，因为它们会被丢掉。
    pub(super) fn reopen_with_encoding(
        &mut self,
        id: TabId,
        value: FileEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        if !matches!(tab.kind, TabKind::File { dirty: true, .. }) {
            self.reload_from_disk(id, Some(value), false, window, cx);
            return;
        }

        let message = i18n_args(
            self,
            "status.encoding_reopen_message",
            &[
                ("name", self.display_title(tab)),
                ("encoding", value.label().to_string()),
            ],
        );
        self.confirm(
            self.t("status.encoding_reopen_title"),
            message,
            self.t("status.encoding_reopen_confirm"),
            move |this, window, cx| this.reload_from_disk(id, Some(value), false, window, cx),
            window,
            cx,
        );
    }

    pub(super) fn set_line_ending(&mut self, id: TabId, value: LineEnding, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.line_ending() == value {
            return;
        }
        tab.set_line_ending(value);
        tab.touch();
        self.schedule_save(cx);
        cx.notify();
    }

    /// 「行 12，列 5」，有选区时加上选中字符数，多光标时加上光标个数。
    fn cursor_text(&self, cursor: CursorInfo) -> String {
        let mut text = i18n_args(
            self,
            "status.cursor",
            &[
                ("line", cursor.line.to_string()),
                ("column", cursor.column.to_string()),
            ],
        );
        if cursor.selections > 1 {
            text.push_str("  ");
            text.push_str(&i18n_args(
                self,
                "status.cursors",
                &[("count", cursor.selections.to_string())],
            ));
        }
        if cursor.selected_chars > 0 {
            text.push_str("  ");
            text.push_str(&i18n_args(
                self,
                "status.selected",
                &[("count", cursor.selected_chars.to_string())],
            ));
        }
        text
    }

    // ----- 标签操作 -----

    /// 中键（或按住 Shift 的中键）点标签时是不是「关闭并丢弃」。设置里的「关闭并丢弃」只对草稿生效，
    /// 文件标签和关闭按钮一样，按「关闭有未保存修改的文件时」处理；Shift 总是做相反的那种关闭。
    pub(super) fn middle_click_discards(&self, id: TabId, shift: bool) -> bool {
        let is_draft = self.tab(id).is_some_and(|tab| tab.file_path().is_none());
        let by_setting = is_draft && self.settings.tab_middle_click == TabMiddleClick::CloseDiscard;
        by_setting != shift
    }

    /// 关闭除 `id` 以外的所有标签。
    pub(super) fn close_others(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let others: Vec<TabId> = self
            .session
            .tabs
            .iter()
            .map(|tab| tab.id)
            .filter(|other| *other != id)
            .collect();
        self.close_tabs(others, Some(id), window, cx);
    }

    /// 关闭 `id` 右侧的所有标签。
    pub(super) fn close_to_right(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.session.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let right: Vec<TabId> = self.session.tabs[index + 1..]
            .iter()
            .map(|tab| tab.id)
            .collect();
        self.close_tabs(right, Some(id), window, cx);
    }

    /// 「关闭并删除草稿」与「关闭并丢弃修改」：草稿连同草稿文件删掉，文件标签丢掉未保存的修改
    /// （磁盘上的文件不动），都不进「最近关闭」。没有可丢的内容时直接关，否则先确认。
    pub(super) fn close_discarding(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        // 标题、正文、确认按钮的词条键。
        let keys = match tab.kind {
            TabKind::File { dirty: false, .. } => None,
            TabKind::File { dirty: true, .. } => Some((
                "tab.discard_changes_title",
                "tab.discard_changes_message",
                "command.close_discard_changes",
            )),
            TabKind::Draft if self.is_blank_text(id, cx) => None,
            TabKind::Draft => Some((
                "tab.delete_draft_title",
                "tab.delete_draft_message",
                "command.close_delete_draft",
            )),
        };
        let Some((title_key, message_key, confirm_key)) = keys else {
            self.remove_tab(id, true, window, cx);
            return;
        };

        let message = i18n_args(self, message_key, &[("name", self.display_title(tab))]);
        let title = self.t(title_key);
        let confirm = self.t(confirm_key);
        let cancel = self.t("dialog.cancel");
        // 按钮的回调不在主视图的更新里，经实体更新。
        let entity = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let entity = entity.clone();
            dialog
                .w(px(380.))
                .title(title.clone())
                .child(message.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("discard-cancel")
                                .label(cancel.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("discard-confirm")
                                .danger()
                                .label(confirm.clone())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    entity.update(cx, |this, cx| {
                                        this.remove_tab(id, true, window, cx);
                                    });
                                }),
                        ),
                )
        });
    }

    /// 标签对应的磁盘文件：文件标签是它打开的文件，草稿是 `drafts/` 下的草稿文件；草稿不落盘时为 `None`。
    /// 标签悬停提示的第二行：文件标签是完整路径（有未保存的修改时注明），草稿注明是草稿。
    /// 标签名可能是起的别名，这一行让人知道它对应哪个文件。
    pub(super) fn tab_tooltip_detail(&self, tab: &Tab) -> String {
        match &tab.kind {
            TabKind::File { path, dirty, .. } => {
                let path = path.display().to_string();
                if self.missing_files.contains(&tab.id) {
                    i18n_args(self, "tab.tooltip_missing", &[("path", path)])
                } else if *dirty {
                    i18n_args(self, "tab.tooltip_unsaved", &[("path", path)])
                } else {
                    path
                }
            }
            TabKind::Draft => self.t("tab.tooltip_draft"),
        }
    }

    pub(super) fn tab_path(&self, tab: &Tab) -> Option<std::path::PathBuf> {
        if let Some(path) = tab.file_path() {
            return Some(path.to_path_buf());
        }
        (self.persist && self.settings.persist_drafts).then(|| self.data.draft_path(tab))
    }

    pub(super) fn copy_path(&mut self, id: TabId, _: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.tab(id).and_then(|tab| self.tab_path(tab)) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
    }

    /// 打开文件所在目录并选中文件。草稿先写盘；没写过盘的空草稿没有文件，只打开草稿目录。
    pub(super) fn reveal(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.tab(id).and_then(|tab| self.tab_path(tab)) else {
            return;
        };
        if self.tab(id).is_some_and(|tab| tab.file_path().is_none()) {
            self.flush_now(window, cx);
        }
        if path.exists() {
            cx.reveal_path(&path);
        } else if let Some(dir) = path.parent() {
            cx.open_with_system(dir);
        }
    }

    /// 弹出重命名对话框。名字留空即恢复默认名（文件名或「未命名 N」）。
    pub(super) fn prompt_rename(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let current = self.display_title(tab);
        // 文件标签的名字只是别名，说清楚不会改文件名。
        let hint = tab
            .file_path()
            .is_some()
            .then(|| SharedString::from(self.t("tab.rename_file_hint")));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(self.t("tab.rename_placeholder"))
                .default_value(current)
        });
        // 回车的回调已经在主视图的更新里，直接改；在里面再更新一次主视图会重入，gpui 直接 panic。
        cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let name = input.read(cx).value().to_string();
                    this.rename(id, name, cx);
                    window.close_dialog(cx);
                }
            },
        )
        .detach();
        // 按钮的回调不在主视图的更新里，经实体更新。
        let entity = cx.entity();
        let submit = Rc::new(
            move |input: &gpui_kit::Entity<InputState>,
                  window: &mut Window,
                  cx: &mut gpui_kit::App| {
                let name = input.read(cx).value().to_string();
                entity.update(cx, |this, cx| this.rename(id, name, cx));
                window.close_dialog(cx);
            },
        );

        let title = self.t("tab.rename_title");
        let ok = self.t("dialog.ok");
        let cancel = self.t("dialog.cancel");
        let dialog_input = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let ok_input = dialog_input.clone();
            let submit = submit.clone();
            let muted = cx.theme().muted_foreground;
            dialog
                .w(px(360.))
                .title(title.clone())
                .child(Input::new(&dialog_input))
                .children(
                    hint.clone()
                        .map(|hint| div().pt_2().text_xs().text_color(muted).child(hint)),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("rename-cancel")
                                .label(cancel.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("rename-ok")
                                .primary()
                                .label(ok.clone())
                                .on_click(move |_, window, cx| submit(&ok_input, window, cx)),
                        ),
                )
        });
        self.dialog_focus = Some(input.read(cx).focus_handle(cx));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    // ----- 转到行 -----

    pub(super) fn on_go_to_line(
        &mut self,
        _: &GoToLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_open() || self.compare.is_some() {
            return;
        }
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        // 仅预览时编辑器不在界面上，切到分屏才能看到光标。
        if self.preview_mode() == PreviewMode::Preview {
            self.set_preview_mode(PreviewMode::Split, window, cx);
        }

        let lines = editor.read(cx).line_count(cx);
        let placeholder = i18n_args(
            self,
            "tab.go_to_line_placeholder",
            &[("count", lines.to_string())],
        );
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        // 回车的回调已经在主视图的更新里，直接改，不再经实体更新（会重入）。
        cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    return;
                }
                let value = input.read(cx).value().to_string();
                let Some((row, column)) = editing::parse_line_target(&value) else {
                    return;
                };
                window.close_dialog(cx);
                if let Some(editor) = this.active_editor().cloned() {
                    editor.update(cx, |editor, cx| editor.go_to(row, column, window, cx));
                }
            },
        )
        .detach();

        let title = self.t("tab.go_to_line_title");
        let dialog_input = input.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(360.))
                .title(title.clone())
                .child(Input::new(&dialog_input))
        });
        self.dialog_focus = Some(input.read(cx).focus_handle(cx));
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn rename(&mut self, id: TabId, name: String, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        let default = self.tab(id).map(|tab| {
            let mut tab = tab.clone();
            tab.title.clear();
            self.display_title(&tab)
        });
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        // 改回默认名等于没起名字：以后文件改名或编号变化时跟着变。
        tab.title = if Some(&name) == default.as_ref() {
            String::new()
        } else {
            name
        };
        tab.touch();
        self.refresh_menus(cx);
        self.schedule_save(cx);
        cx.notify();
    }
}

/// 拖动中的标签，同时是跟着鼠标的预览。
#[derive(Clone)]
pub(super) struct DraggedTab {
    id: TabId,
    title: SharedString,
}

impl gpui_kit::Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_sm()
            .shadow_md()
            .child(self.title.clone())
    }
}

/// 活动标签底部一侧向外翻的圆角：外层是纸面色，里面一块圆角的底板色盖住，露出一道凹弧。
pub(super) fn tab_flare(
    left: bool,
    surface: gpui_kit::Hsla,
    chrome: gpui_kit::Hsla,
) -> impl IntoElement {
    let size = px(style::TAB_FLARE);
    let corner = div().size_full().bg(chrome);
    let corner = if left {
        corner.rounded_br(size)
    } else {
        corner.rounded_bl(size)
    };
    let flare = div()
        .absolute()
        .bottom_0()
        .size(size)
        .bg(surface)
        .child(corner);
    if left {
        flare.left(-size)
    } else {
        flare.right(-size)
    }
}

/// 一个标签的右键菜单。
struct TabMenu {
    id: TabId,
    is_last: bool,
    is_only: bool,
    is_active: bool,
    has_path: bool,
    /// 文件标签有未保存的修改：显示「与磁盘文件对比」。
    dirty_file: bool,
    /// 文件标签是否已收藏；草稿是 `None`，不显示收藏项。
    favorite: Option<bool>,
    /// 「关闭并删除草稿」或「关闭并丢弃修改」；没改过的文件标签没有可丢的，不显示。
    discard: Option<SharedString>,
    labels: Rc<TabMenuLabels>,
}

impl TabMenu {
    fn build(&self, menu: PopupMenu, entity: &gpui_kit::Entity<Workbench>) -> PopupMenu {
        let id = self.id;
        let labels = &self.labels;
        let item =
            |label: &SharedString,
             run: fn(&mut Workbench, TabId, &mut Window, &mut Context<Workbench>)| {
                let entity = entity.clone();
                PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| run(this, id, window, cx));
                })
            };

        let mut menu = menu
            .item(item(&labels.rename, Workbench::prompt_rename))
            .separator()
            .item(item(&labels.close, Workbench::close))
            .item(item(&labels.close_others, Workbench::close_others).disabled(self.is_only))
            .item(item(&labels.close_right, Workbench::close_to_right).disabled(self.is_last));
        if let Some(discard) = &self.discard {
            menu = menu.item(item(discard, Workbench::close_discarding));
        }
        if !self.is_active {
            menu = menu
                .separator()
                .item(item(&labels.compare, Workbench::compare_with));
        }
        if self.favorite.is_some() {
            menu = menu
                .separator()
                .item(
                    item(&labels.compare_disk, Workbench::compare_with_disk)
                        .disabled(!self.dirty_file),
                )
                .item(item(&labels.reload, Workbench::reload_file_tab));
        }
        if self.has_path {
            menu = menu
                .separator()
                .item(item(&labels.copy_path, Workbench::copy_path))
                .item(item(&labels.reveal, Workbench::reveal));
        }
        if let Some(favorite) = self.favorite {
            let label = if favorite {
                &labels.remove_favorite
            } else {
                &labels.add_favorite
            };
            menu = menu
                .separator()
                .item(item(label, Workbench::toggle_favorite));
        }
        menu
    }
}

/// 标签右键菜单的文案。
struct TabMenuLabels {
    rename: SharedString,
    close: SharedString,
    close_others: SharedString,
    close_right: SharedString,
    delete_draft: SharedString,
    discard_changes: SharedString,
    compare: SharedString,
    compare_disk: SharedString,
    reload: SharedString,
    copy_path: SharedString,
    reveal: SharedString,
    add_favorite: SharedString,
    remove_favorite: SharedString,
}

impl TabMenuLabels {
    fn new(workbench: &Workbench) -> Self {
        let t = |key: &str| SharedString::from(workbench.t(key));
        Self {
            rename: t("command.rename_tab"),
            close: t("command.close_tab"),
            close_others: t("command.close_other_tabs"),
            close_right: t("command.close_tabs_to_right"),
            delete_draft: t("command.close_delete_draft"),
            discard_changes: t("command.close_discard_changes"),
            compare: t("command.compare_with_active"),
            compare_disk: t("command.compare_with_disk"),
            reload: t("command.reload_from_disk"),
            copy_path: t("command.copy_path"),
            reveal: t("command.reveal"),
            add_favorite: t("command.add_favorite"),
            remove_favorite: t("command.remove_favorite"),
        }
    }
}

fn i18n_args(workbench: &Workbench, key: &str, args: &[(&str, String)]) -> String {
    notelet_core::i18n::t_args(workbench.locale, key, args)
}

/// 标签名左侧的图标：按语言分类，认不出的语言是纯文本。
pub(super) fn language_icon(language: &str) -> Lucide {
    match language_kind(language) {
        LanguageKind::Text => Lucide::FileText,
        LanguageKind::Markdown => Lucide::FileType,
        LanguageKind::Json => Lucide::Braces,
        LanguageKind::Config => Lucide::FileCog,
        LanguageKind::Sql => Lucide::Database,
        LanguageKind::Shell => Lucide::FileTerminal,
        LanguageKind::Code => Lucide::FileCode,
    }
}
