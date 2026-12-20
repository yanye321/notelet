//! 设置页：覆盖编辑区显示，和两标签对比一样不进会话。左侧分页，改动立即生效并写回 `settings.json`；
//! 页头保留「以 JSON 编辑」的入口。
//!
//! 设置页随主视图每次重绘重建，字段读的是构建时拷贝的设置快照，不在渲染中途读主视图实体。
//! 字段的写回调只拿得到 `App`，所以推迟到当前事件处理完，再经窗口句柄更新主视图，避免重入。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::setting::{
    NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage,
    Settings as SettingsView,
};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Action, AnyWindowHandle, App, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, SharedString, Styled as _, WeakEntity, Window, div, px,
};
use notelet_core::settings::{CloseAction, Settings, TabDoubleClick, Theme as ThemeSetting};
use notelet_shell::actions::{
    CopyLineDown, CopyLineUp, DeleteLine, MoveLineDown, MoveLineUp, Redo, Replace, Search,
    SelectAllOccurrences, SelectNextOccurrence, ToggleLineComment, Undo,
};
use notelet_shell::binding_label;

use super::{
    CloseTab, CommandPalette, NewTab, NextTab, OpenFile, OpenSettings, PreviousTab,
    ReopenClosedTab, SaveFile, SaveFileAs, Workbench,
};

/// 写回一项设置：在主视图上执行，拿得到窗口（软换行等要逐个更新编辑器）。
type Apply<T> = fn(&mut Workbench, T, &mut Window, &mut Context<Workbench>);

/// 生成字段的写回调：推迟到当前事件处理完，再经窗口句柄更新主视图。
fn setter<T: 'static>(
    entity: WeakEntity<Workbench>,
    window: AnyWindowHandle,
    apply: Apply<T>,
) -> impl Fn(T, &mut App) + 'static {
    move |value, cx| {
        let entity = entity.clone();
        cx.defer(move |cx| {
            let updated = window.update(cx, |_, window, cx| {
                entity.update(cx, |this, cx| apply(this, value, window, cx))
            });
            if !matches!(updated, Ok(Ok(()))) {
                log::warn!("applying a setting: the window or workbench is gone");
            }
        });
    }
}

/// 字号与制表符宽度的取值范围。
const FONT_SIZE_RANGE: (f64, f64) = (8.0, 48.0);
const TAB_SIZE_RANGE: (f64, f64) = (1.0, 16.0);
const AUTOSAVE_RANGE: (f64, f64) = (100.0, 10_000.0);
/// 0 表示永久保留。
const CLOSED_DRAFT_DAYS_RANGE: (f64, f64) = (0.0, 365.0);

impl Workbench {
    pub(super) fn open_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_names.is_none() {
            // 枚举系统字体要扫一遍字体目录，只在第一次打开设置页时做。
            let mut names: Vec<String> = cx
                .text_system()
                .all_font_names()
                .into_iter()
                .filter(|name| !name.starts_with('.'))
                .collect();
            names.sort_by_key(|name| name.to_lowercase());
            names.dedup();
            self.font_names = Some(std::rc::Rc::new(
                names.into_iter().map(SharedString::from).collect(),
            ));
        }
        if !self.settings_open {
            self.note_tab_switch();
        }
        self.compare = None;
        self.settings_open = true;
        self.settings_tab = true;
        // 设置标签排在会话标签后面。
        self.tab_scroll.scroll_to_item(self.session.tabs.len());
        self.settings_focus.focus(window, cx);
        cx.notify();
    }

    /// 关掉设置标签。设置页正显示着就回到原来的标签。
    pub(super) fn close_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_tab && !self.settings_open {
            return;
        }

        let was_open = self.settings_open;
        self.settings_tab = false;
        self.settings_open = false;
        if was_open {
            self.note_tab_switch();
            self.focus_content(window, cx);
        }
        cx.notify();
    }

    fn on_settings_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_settings_page(window, cx);
        }
    }

    pub(super) fn render_settings_page(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let json_entity = entity.clone();
        let close_entity = entity.clone();
        let header = h_flex()
            .h(px(40.))
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(self.t("settings.title")),
            )
            .child(
                Button::new("settings-json")
                    .ghost()
                    .small()
                    .label(self.t("settings.edit_json"))
                    .on_click(move |_, window, cx| {
                        json_entity.update(cx, |this, cx| {
                            this.settings_open = false;
                            this.open_settings_file(window, cx);
                        });
                    }),
            )
            .child(
                Button::new("settings-close")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .tooltip(SharedString::from(self.t("settings.close")))
                    .on_click(move |_, window, cx| {
                        close_entity.update(cx, |this, cx| this.close_settings_page(window, cx));
                    }),
            );

        let pages = self.setting_pages(window, cx);
        v_flex()
            .size_full()
            .track_focus(&self.settings_focus)
            .on_key_down(cx.listener(Self::on_settings_key_down))
            .child(header)
            .child(
                div().flex_1().min_h_0().child(
                    SettingsView::new("settings")
                        .searchable(false)
                        .sidebar_width(px(200.))
                        .pages(pages),
                ),
            )
    }

    fn setting_pages(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<SettingPage> {
        let entity = cx.entity().downgrade();
        let handle = window.window_handle();
        let s = self.settings.clone();
        let t = |key: &str| SharedString::from(self.t(key));
        let defaults = Settings::default();

        let switch = |title: &str, value: bool, default: bool, apply: Apply<bool>| {
            SettingItem::new(
                t(title),
                SettingField::switch(move |_| value, setter(entity.clone(), handle, apply))
                    .default_value(default),
            )
        };
        let number = |title: &str,
                      value: f64,
                      default: f64,
                      (min, max): (f64, f64),
                      step: f64,
                      apply: Apply<f64>| {
            SettingItem::new(
                t(title),
                SettingField::number_input(
                    NumberFieldOptions { min, max, step },
                    move |_| value,
                    setter(entity.clone(), handle, apply),
                )
                .default_value(default),
            )
        };

        let theme_value: SharedString = match s.theme {
            ThemeSetting::System => "system",
            ThemeSetting::Light => "light",
            ThemeSetting::Dark => "dark",
        }
        .into();
        let theme = SettingItem::new(
            t("settings.theme"),
            SettingField::dropdown(
                vec![
                    ("system".into(), t("theme.system")),
                    ("light".into(), t("theme.light")),
                    ("dark".into(), t("theme.dark")),
                ],
                move |_| theme_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let theme = match value.as_ref() {
                            "light" => ThemeSetting::Light,
                            "dark" => ThemeSetting::Dark,
                            _ => ThemeSetting::System,
                        };
                        this.set_theme(theme, window, cx);
                    },
                ),
            )
            .default_value(SharedString::from("system")),
        );
        let double_click_value: SharedString = match s.tab_double_click {
            TabDoubleClick::Rename => "rename",
            TabDoubleClick::Close => "close",
        }
        .into();
        let tab_double_click = SettingItem::new(
            t("settings.tab_double_click"),
            SettingField::dropdown(
                vec![
                    ("rename".into(), t("command.rename_tab")),
                    ("close".into(), t("command.close_tab")),
                ],
                move |_| double_click_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let action = match value.as_ref() {
                            "close" => TabDoubleClick::Close,
                            _ => TabDoubleClick::Rename,
                        };
                        this.change_settings(window, cx, |s| s.tab_double_click = action);
                    },
                ),
            )
            .default_value(SharedString::from("rename")),
        );
        let close_value: SharedString = match s.close_action {
            CloseAction::Ask => "ask",
            CloseAction::Tray => "tray",
            CloseAction::Quit => "quit",
        }
        .into();
        let close_action = SettingItem::new(
            t("settings.close_action"),
            SettingField::dropdown(
                vec![
                    ("ask".into(), t("close.ask")),
                    ("tray".into(), t("close.tray")),
                    ("quit".into(), t("close.quit")),
                ],
                move |_| close_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let action = match value.as_ref() {
                            "tray" => CloseAction::Tray,
                            "quit" => CloseAction::Quit,
                            _ => CloseAction::Ask,
                        };
                        this.change_settings(window, cx, |s| s.close_action = action);
                    },
                ),
            )
            .default_value(SharedString::from("ask")),
        )
        .description(t("settings.close_action_hint"));
        let fonts = self.font_names.clone().unwrap_or_default();
        let font_options = |current: &str, default_label: SharedString| {
            let mut options: Vec<(SharedString, SharedString)> = vec![("".into(), default_label)];
            // 设置里写的字体本机没装时也列出来，免得下拉框显示成空白。
            if !current.is_empty() && !fonts.iter().any(|font| font.as_ref() == current) {
                options.push((current.to_string().into(), current.to_string().into()));
            }
            options.extend(fonts.iter().map(|font| (font.clone(), font.clone())));
            options
        };
        let ui_font_value: SharedString = s.ui_font_family.clone().into();
        let ui_font = SettingItem::new(
            t("settings.ui_font"),
            SettingField::scrollable_dropdown(
                font_options(&s.ui_font_family, t("settings.font_system")),
                move |_| ui_font_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        this.change_settings(window, cx, |s| s.ui_font_family = value.to_string());
                    },
                ),
            )
            .default_value(SharedString::default()),
        )
        .description(t("settings.ui_font_hint"));
        let mono_font_value: SharedString = s.font_family.clone().into();
        let font = SettingItem::new(
            t("settings.font_family"),
            SettingField::scrollable_dropdown(
                font_options(&s.font_family, t("settings.font_system_mono")),
                move |_| mono_font_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        this.change_settings(window, cx, |s| s.font_family = value.to_string());
                    },
                ),
            )
            .default_value(SharedString::default()),
        )
        .description(t("settings.font_family_hint"));
        let locale_value: SharedString = s.locale.clone().into();
        let locale = SettingItem::new(
            t("settings.locale"),
            SettingField::dropdown(
                vec![
                    ("".into(), t("settings.locale_system")),
                    ("zh-CN".into(), t("settings.locale_zh")),
                    ("en-US".into(), t("settings.locale_en")),
                ],
                move |_| locale_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        this.change_settings(window, cx, |s| s.locale = value.to_string());
                    },
                ),
            )
            .default_value(SharedString::default()),
        )
        .description(t("settings.restart_required"));

        let appearance = SettingPage::new(t("settings.page_appearance"))
            .icon(Icon::new(gpui_kit::assets::IconName::SunMoon))
            .group(
                SettingGroup::new()
                    .item(theme)
                    .item(ui_font)
                    .item(font)
                    .item(number(
                        "settings.font_size",
                        f64::from(s.font_size),
                        f64::from(defaults.font_size),
                        FONT_SIZE_RANGE,
                        1.0,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.font_size = value as f32);
                        },
                    ))
                    .item(locale),
            )
            .group(
                SettingGroup::new()
                    .title(t("settings.group_layout"))
                    .item(switch(
                        "command.toggle_toolbar",
                        s.show_toolbar,
                        defaults.show_toolbar,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_toolbar = value);
                        },
                    ))
                    .item(
                        switch(
                            "settings.menu_bar_pinned",
                            s.show_menu_bar,
                            defaults.show_menu_bar,
                            |this, value, window, cx| {
                                this.menu_bar_open = false;
                                this.change_settings(window, cx, |s| s.show_menu_bar = value);
                            },
                        )
                        .description(t("settings.menu_bar_hint")),
                    )
                    .item(switch(
                        "command.toggle_status_bar",
                        s.show_status_bar,
                        defaults.show_status_bar,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_status_bar = value);
                        },
                    ))
                    .item(tab_double_click)
                    .item(
                        switch(
                            "settings.reduce_motion",
                            s.reduce_motion,
                            defaults.reduce_motion,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.reduce_motion = value);
                            },
                        )
                        .description(t("settings.reduce_motion_hint")),
                    )
                    // TODO(macOS)：托盘（菜单栏图标）还没实现，macOS 上关闭窗口总是退出，不显示这一项。
                    .items(cfg!(target_os = "windows").then_some(close_action)),
            );

        let editor = SettingPage::new(t("settings.page_editor"))
            .icon(Icon::new(gpui_kit::assets::IconName::Pencil))
            .group(
                SettingGroup::new()
                    .item(switch(
                        "command.toggle_soft_wrap",
                        s.soft_wrap,
                        defaults.soft_wrap,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.soft_wrap = value);
                        },
                    ))
                    .item(switch(
                        "command.toggle_whitespace",
                        s.show_whitespace,
                        defaults.show_whitespace,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_whitespace = value);
                        },
                    ))
                    .item(
                        number(
                            "settings.tab_size",
                            f64::from(s.tab_size),
                            f64::from(defaults.tab_size),
                            TAB_SIZE_RANGE,
                            1.0,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.tab_size = value as u8);
                            },
                        )
                        .description(t("settings.new_tabs_only")),
                    ),
            );

        let data_root = self.data.root().display().to_string();
        let open_entity = entity.clone();
        let storage = SettingPage::new(t("settings.page_storage"))
            .icon(Icon::new(IconName::Folder))
            .group(
                SettingGroup::new()
                    .item(
                        switch(
                            "settings.persist_drafts",
                            s.persist_drafts,
                            defaults.persist_drafts,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.persist_drafts = value);
                            },
                        )
                        .description(t("settings.persist_drafts_hint")),
                    )
                    .item(number(
                        "settings.autosave_ms",
                        s.autosave_ms as f64,
                        defaults.autosave_ms as f64,
                        AUTOSAVE_RANGE,
                        100.0,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.autosave_ms = value as u64);
                        },
                    ))
                    .item(
                        number(
                            "settings.closed_draft_days",
                            f64::from(s.closed_draft_days),
                            f64::from(defaults.closed_draft_days),
                            CLOSED_DRAFT_DAYS_RANGE,
                            1.0,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| {
                                    s.closed_draft_days = value as u32;
                                });
                            },
                        )
                        .description(t("settings.closed_draft_days_hint")),
                    )
                    .item(
                        SettingItem::new(
                            t("settings.data_dir"),
                            SettingField::render(move |_, _, _| {
                                let entity = open_entity.clone();
                                Button::new("open-data-dir")
                                    .small()
                                    .icon(Icon::new(gpui_kit::assets::IconName::FolderOpen))
                                    .on_click(move |_, _, cx| {
                                        if let Some(this) = entity.upgrade() {
                                            cx.open_with_system(this.read(cx).data.root());
                                        }
                                    })
                            }),
                        )
                        .description(SharedString::from(data_root)),
                    ),
            );

        let shortcuts = self.shortcut_rows();
        let keys = SettingPage::new(t("settings.page_shortcuts"))
            .icon(Icon::new(gpui_kit::assets::IconName::Keyboard))
            .resettable(false)
            .group(
                SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
                    let muted = cx.theme().muted_foreground;
                    v_flex()
                        .w_full()
                        .gap_2()
                        .children(shortcuts.iter().map(|(label, action)| {
                            // 直接查键位表：编辑器的快捷键绑在编辑器的键位上下文里，设置页打开时
                            // 编辑器不在界面上，按焦点去查会查不到。后注册的绑定优先。
                            let kbd = shortcut_text(action.as_ref(), cx).map(Kbd::label);
                            h_flex()
                                .w_full()
                                .justify_between()
                                .child(label.clone())
                                .child(match kbd {
                                    Some(kbd) => kbd.into_any_element(),
                                    None => div().text_color(muted).child("—").into_any_element(),
                                })
                        }))
                })),
            );

        let version = notelet_core::i18n::t_args(
            self.locale,
            "about.version",
            &[("version", env!("CARGO_PKG_VERSION").to_string())],
        );
        let name = self.t("app.name");
        let tagline = self.t("app.tagline");
        let about = SettingPage::new(t("settings.page_about"))
            .icon(Icon::new(gpui_kit::assets::IconName::Info))
            .resettable(false)
            .group(
                SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(name.clone()),
                        )
                        .child(tagline.clone())
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(version.clone()),
                        )
                })),
            );

        vec![appearance, editor, storage, keys, about]
    }

    /// 快捷键页列出的命令。快捷键本身从键位表里查，不在这里重复写。
    fn shortcut_rows(&self) -> std::rc::Rc<Vec<(SharedString, Box<dyn Action>)>> {
        let row = |key: &str, action: Box<dyn Action>| (SharedString::from(self.t(key)), action);
        std::rc::Rc::new(vec![
            row("command.new_tab", Box::new(NewTab)),
            row("command.close_tab", Box::new(CloseTab)),
            row("command.reopen_tab", Box::new(ReopenClosedTab)),
            row("command.next_tab", Box::new(NextTab)),
            row("command.previous_tab", Box::new(PreviousTab)),
            row("command.open_file", Box::new(OpenFile)),
            row("command.save", Box::new(SaveFile)),
            row("command.save_as", Box::new(SaveFileAs)),
            row("command.palette", Box::new(CommandPalette)),
            row("command.cycle_preview", Box::new(super::CyclePreview)),
            row("command.toggle_mini", Box::new(super::ToggleMini)),
            row("command.settings", Box::new(OpenSettings)),
            row("command.undo", Box::new(Undo)),
            row("command.redo", Box::new(Redo)),
            row("command.find", Box::new(Search)),
            row("command.replace", Box::new(Replace)),
            row("command.go_to_line", Box::new(super::GoToLine)),
            row("command.toggle_comment", Box::new(ToggleLineComment)),
            row("command.move_line_up", Box::new(MoveLineUp)),
            row("command.move_line_down", Box::new(MoveLineDown)),
            row("command.copy_line_up", Box::new(CopyLineUp)),
            row("command.copy_line_down", Box::new(CopyLineDown)),
            row("command.delete_line", Box::new(DeleteLine)),
            row(
                "command.select_next_occurrence",
                Box::new(SelectNextOccurrence),
            ),
            row(
                "command.select_all_occurrences",
                Box::new(SelectAllOccurrences),
            ),
        ])
    }
}

/// 命令的快捷键文字，如 `Ctrl+Shift+P / F1`；没有绑定时为 `None`。
///
/// 直接查键位表，不按焦点查：编辑器的快捷键绑在编辑器的键位上下文里，设置页打开时编辑器不在界面上，
/// 按焦点去查会查不到。多个绑定按注册顺序列出，去掉重复的。
pub(super) fn shortcut_text(action: &dyn Action, cx: &App) -> Option<String> {
    let mut labels: Vec<String> = Vec::new();
    for binding in cx.key_bindings().borrow().bindings_for_action(action) {
        let label = binding_label(binding);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    (!labels.is_empty()).then(|| labels.join(" / "))
}
