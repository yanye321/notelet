//! 设置页：覆盖编辑区显示，和两标签对比一样不进会话。左侧分页，改动立即生效并写回 `settings.json`；
//! 页头保留「以 JSON 编辑」的入口。
//!
//! 设置页随主视图每次重绘重建，字段读的是构建时拷贝的设置快照，不在渲染中途读主视图实体。
//! 字段的写回调只拿得到 `App`，所以推迟到当前事件处理完，再经窗口句柄更新主视图，避免重入。

use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::link::Link;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::setting::{
    NumberFieldOptions, SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage,
    Settings as SettingsView, SettingsState,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, KeyDownEvent, Keystroke, Modifiers, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use notelet_core::settings::{
    AccentColor, CloseAction, CloseDirtyFile, CloseLastTab, CodeTheme, ColorTheme, Settings,
    TabDoubleClick, TabMiddleClick, Theme as ThemeSetting, WindowMaterial,
};
use notelet_core::textops::{
    OpEnv as _, SystemEnv, TIME_FORMAT_DATETIME, TIME_FORMAT_ISO, format_local_time,
};
use notelet_shell::binding_label;

use notelet_core::session::PreviewMode;

use super::Workbench;
use crate::explorer_menu::{self, MenuStatus};
use crate::file_assoc;
use crate::keymap;

fn color_theme_key(theme: ColorTheme) -> &'static str {
    match theme {
        ColorTheme::Blue => "color_theme.blue",
        ColorTheme::Teal => "color_theme.teal",
        ColorTheme::Paper => "color_theme.paper",
        ColorTheme::Graphite => "color_theme.graphite",
    }
}

fn material_key(material: WindowMaterial) -> &'static str {
    match material {
        WindowMaterial::None => "material.none",
        WindowMaterial::Mica => "material.mica",
        WindowMaterial::Frosted => "material.frosted",
    }
}

/// 改工具栏列表里第几项的操作。
type ToolbarEdit = fn(&mut Vec<String>, usize);

// 签名要与 ToolbarEdit 一致（移除要用 Vec），所以不改成切片。
#[allow(clippy::ptr_arg)]
fn toolbar_move_up(list: &mut Vec<String>, index: usize) {
    swap(list, index.wrapping_sub(1), index);
}

/// 交换两项；越界时什么也不做。
fn swap(list: &mut [String], a: usize, b: usize) {
    if a < list.len() && b < list.len() {
        list.swap(a, b);
    }
}

#[allow(clippy::ptr_arg)]
fn toolbar_move_down(list: &mut Vec<String>, index: usize) {
    swap(list, index, index + 1);
}

/// 把第 `from` 项拖到第 `to` 项的位置：往下拖落在它之后，往上拖落在它之前，和拖标签一样。
fn toolbar_move(list: &mut Vec<String>, from: usize, to: usize) {
    if from >= list.len() || to >= list.len() || from == to {
        return;
    }
    let item = list.remove(from);
    list.insert(to, item);
}

/// 设置页里拖动中的工具栏按钮，同时是跟着鼠标的预览。
#[derive(Clone)]
struct DraggedToolbarItem {
    index: usize,
    label: SharedString,
}

impl gpui_kit::Render for DraggedToolbarItem {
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
            .child(self.label.clone())
    }
}

fn toolbar_remove(list: &mut Vec<String>, index: usize) {
    if index < list.len() {
        list.remove(index);
    }
}

fn code_theme_key(theme: CodeTheme) -> &'static str {
    match theme {
        CodeTheme::FollowUi => "code_theme.follow_ui",
        CodeTheme::One => "code_theme.one",
        CodeTheme::Github => "code_theme.github",
        CodeTheme::Solarized => "code_theme.solarized",
        CodeTheme::Monokai => "code_theme.monokai",
        CodeTheme::Dracula => "code_theme.dracula",
        CodeTheme::Nord => "code_theme.nord",
    }
}

fn accent_key(accent: AccentColor) -> &'static str {
    match accent {
        AccentColor::Theme => "accent.theme",
        AccentColor::Blue => "accent.blue",
        AccentColor::Teal => "accent.teal",
        AccentColor::Green => "accent.green",
        AccentColor::Amber => "accent.amber",
        AccentColor::Red => "accent.red",
        AccentColor::Rose => "accent.rose",
        AccentColor::Purple => "accent.purple",
        AccentColor::Slate => "accent.slate",
    }
}

/// 源代码仓库地址，取自 `Cargo.toml` 的 `repository`。
const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// 「关于」的文字。设置页的关于页与「关于」对话框共用。
#[derive(Clone)]
pub(super) struct AboutText {
    name: SharedString,
    tagline: SharedString,
    description: SharedString,
    version: SharedString,
    /// 源代码仓库链接的文字。
    repository: SharedString,
    /// 发布页链接的文字。
    releases: SharedString,
}

impl AboutText {
    /// 名称（`with_name` 为假时省略，对话框标题里已经有了）、简介、说明、版本，最后一行并排放源代码与发布页链接。
    pub(super) fn render(&self, with_name: bool, cx: &App) -> gpui_kit::Div {
        let muted = cx.theme().muted_foreground;
        let releases_url = format!("{REPOSITORY_URL}/releases");

        v_flex()
            .gap_1()
            .when(with_name, |this| {
                this.child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(self.name.clone()),
                )
            })
            .child(self.tagline.clone())
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(self.description.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(self.version.clone()),
            )
            .child(
                h_flex()
                    .pt_1()
                    .gap_4()
                    .text_xs()
                    .child(
                        Link::new("about-repository")
                            .href(REPOSITORY_URL)
                            .child(self.repository.clone()),
                    )
                    .child(
                        Link::new("about-releases")
                            .href(releases_url)
                            .child(self.releases.clone()),
                    ),
            )
    }
}

impl Workbench {
    pub(super) fn about_text(&self) -> AboutText {
        let version = notelet_core::i18n::t_args(
            self.locale,
            "about.version",
            &[("version", env!("CARGO_PKG_VERSION").to_string())],
        );
        AboutText {
            name: self.t("app.name").into(),
            tagline: self.t("app.tagline").into(),
            description: self.t("about.description").into(),
            version: version.into(),
            repository: self.t("about.repository").into(),
            releases: self.t("about.releases").into(),
        }
    }
}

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
const CURSOR_WIDTH_RANGE: (f64, f64) = (1.0, 6.0);
const AUTOSAVE_RANGE: (f64, f64) = (100.0, 10_000.0);
/// 「外观」页排第几，见 `setting_pages` 末尾。
const PAGE_APPEARANCE: usize = 1;
/// 「工具栏按钮」列表的 id，工具栏右键「编辑工具栏」时滚到这里。
const TOOLBAR_ITEM_ID: &str = "settings-toolbar-buttons";
/// 设置页里「通用」与「快捷键」排第几，见 `setting_pages` 末尾。测试按它选页。
#[cfg(test)]
pub(super) const PAGE_GENERAL: usize = 0;
#[cfg(test)]
pub(super) const PAGE_SHORTCUTS: usize = 5;
#[cfg(test)]
pub(super) const PAGE_TOOLS: usize = 3;

/// 0 表示永久保留。
const CLOSED_DRAFT_DAYS_RANGE: (f64, f64) = (0.0, 365.0);
const IMAGE_CACHE_MB_RANGE: (f64, f64) = (10.0, 5000.0);
const IMAGE_CACHE_DAYS_RANGE: (f64, f64) = (1.0, 365.0);

/// 「检查更新」的进度与结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UpdateCheck {
    Idle,
    Checking,
    UpToDate,
    Available(notelet_core::update::Release),
    Failed,
}

type FontSelectState = SelectState<SearchableVec<SharedString>>;

/// 设置页里两个字体下拉的状态与事件订阅。
pub(super) struct FontSelects {
    ui: Entity<FontSelectState>,
    mono: Entity<FontSelectState>,
    _subscriptions: [Subscription; 2],
}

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
        self.create_tools_search(window, cx);
        self.create_font_selects(window, cx);
        if !self.settings_open {
            self.note_tab_switch();
        }
        self.compare = None;
        self.explorer_menu = explorer_menu::status();
        self.file_assoc = file_assoc::status();
        self.image_cache_bytes = notelet_core::imgcache::usage(&self.data.image_cache_dir());
        self.history_open = false;
        if self.settings_state.is_none() {
            let page_ix = self.settings_start_page;
            self.settings_state = Some(cx.new(|cx| {
                let mut state = SettingsState::new(window, cx);
                state.set_selected_index(
                    SelectIndex {
                        page_ix,
                        group_ix: None,
                    },
                    cx,
                );
                state
            }));
        }
        self.settings_open = true;
        self.settings_tab = true;
        // 设置标签排在会话标签后面。
        self.tab_scroll.scroll_to_item(self.session.tabs.len());
        self.settings_focus.focus(window, cx);
        self.sync_disk_menu(cx);
        cx.notify();
    }

    /// 创建界面字体与编辑器字体两个可输入过滤的下拉；已经有就不动。
    fn create_font_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_selects.is_some() {
            return;
        }

        let ui_family = self.settings.ui_font_family.clone();
        let mono_family = self.settings.font_family.clone();
        let (ui, ui_sub) = self.new_font_select(
            &ui_family,
            "settings.font_system",
            |s, v| s.ui_font_family = v,
            window,
            cx,
        );
        let (mono, mono_sub) = self.new_font_select(
            &mono_family,
            "settings.font_system_mono",
            |s, v| s.font_family = v,
            window,
            cx,
        );
        self.font_selects = Some(FontSelects {
            ui,
            mono,
            _subscriptions: [ui_sub, mono_sub],
        });
    }

    /// 第一项是「跟随系统」类的默认项（对应空字符串），其后是系统字体。
    fn new_font_select(
        &self,
        current: &str,
        default_key: &str,
        apply: fn(&mut Settings, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<FontSelectState>, Subscription) {
        let default_label = SharedString::from(self.t(default_key));
        let fonts = self.font_names.clone().unwrap_or_default();
        let mut items = vec![default_label.clone()];
        // 设置里写的字体本机没装时也列出来，免得下拉框显示成空白。
        if !current.is_empty() && !fonts.iter().any(|font| font.as_ref() == current) {
            items.push(current.to_string().into());
        }
        items.extend(fonts.iter().cloned());
        let selected = if current.is_empty() {
            0
        } else {
            items
                .iter()
                .position(|item| item.as_ref() == current)
                .unwrap_or(0)
        };

        let state = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(items),
                Some(IndexPath::new(selected)),
                window,
                cx,
            )
            .searchable(true)
        });
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };

                let family = if *value == default_label {
                    String::new()
                } else {
                    value.to_string()
                };
                this.change_settings(window, cx, |s| apply(s, family));
            },
        );

        (state, subscription)
    }
    /// 「工具」页的搜索框；已经有就不动。
    pub(super) fn create_tools_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tools_search.is_some() {
            return;
        }
        let placeholder = self.t("settings.tools_search_placeholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.tools_search = Some((search, subscription));
    }

    /// 打开设置页的「外观」页，滚到「工具栏按钮」并高亮。
    pub(super) fn edit_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_page(window, cx);
        if let Some(state) = &self.settings_state {
            state.update(cx, |state, cx| {
                state.set_selected_index(
                    SelectIndex {
                        page_ix: PAGE_APPEARANCE,
                        group_ix: None,
                    },
                    cx,
                );
                state.reveal_item(TOOLBAR_ITEM_ID, cx);
            });
        }
    }

    /// 关掉设置标签。设置页正显示着就回到原来的标签。
    pub(super) fn close_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_tab && !self.settings_open {
            return;
        }

        let was_open = self.settings_open;
        self.stop_shortcut_recording(cx);
        if was_open {
            self.note_tab_switch();
        }
        self.settings_tab = false;
        self.settings_open = false;
        self.settings_state = None;
        self.tools_search = None;
        self.font_selects = None;
        if was_open {
            self.focus_content(window, cx);
        }
        self.sync_disk_menu(cx);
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
        let view = SettingsView::new("settings")
            .searchable(false)
            .sidebar_width(px(200.))
            // 每个分组画成带边框的卡片，不同分组不再混在一起。
            .with_group_variant(GroupBoxVariant::Outline)
            .pages(pages);
        let view = match &self.settings_state {
            Some(state) => view.state(state),
            None => view.default_selected_index(SelectIndex {
                page_ix: self.settings_start_page,
                group_ix: None,
            }),
        };
        v_flex()
            .size_full()
            .track_focus(&self.settings_focus)
            .on_key_down(cx.listener(Self::on_settings_key_down))
            .child(header)
            .child(div().flex_1().min_h_0().child(view))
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
        let middle_value: SharedString = match s.tab_middle_click {
            TabMiddleClick::Close => "close",
            TabMiddleClick::CloseDiscard => "discard",
        }
        .into();
        let tab_middle_click = SettingItem::new(
            t("settings.tab_middle_click"),
            SettingField::dropdown(
                vec![
                    ("close".into(), t("command.close_tab")),
                    ("discard".into(), t("settings.tab_middle_click_discard")),
                ],
                move |_| middle_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let action = match value.as_ref() {
                            "discard" => TabMiddleClick::CloseDiscard,
                            _ => TabMiddleClick::Close,
                        };
                        this.change_settings(window, cx, |s| s.tab_middle_click = action);
                    },
                ),
            )
            .default_value(SharedString::from("close")),
        )
        .description(t("settings.tab_middle_click_hint"));
        let dirty_value: SharedString = match s.close_dirty_file {
            CloseDirtyFile::Ask => "ask",
            CloseDirtyFile::KeepDraft => "draft",
        }
        .into();
        let close_dirty_file = SettingItem::new(
            t("settings.close_dirty_file"),
            SettingField::dropdown(
                vec![
                    ("ask".into(), t("settings.close_dirty_file_ask")),
                    ("draft".into(), t("settings.close_dirty_file_draft")),
                ],
                move |_| dirty_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let action = match value.as_ref() {
                            "draft" => CloseDirtyFile::KeepDraft,
                            _ => CloseDirtyFile::Ask,
                        };
                        this.change_settings(window, cx, |s| s.close_dirty_file = action);
                    },
                ),
            )
            .default_value(SharedString::from("ask")),
        )
        .description(t("settings.close_dirty_file_hint"));
        let preview_value: SharedString = match s.markdown_preview {
            PreviewMode::Edit => "edit",
            PreviewMode::Split => "split",
            PreviewMode::Preview => "preview",
        }
        .into();
        let last_tab_value: SharedString = match s.close_last_tab {
            CloseLastTab::KeepBlank => "keep",
            CloseLastTab::CloseWindow => "close",
        }
        .into();
        let close_last_tab = SettingItem::new(
            t("settings.close_last_tab"),
            SettingField::dropdown(
                vec![
                    ("keep".into(), t("settings.close_last_tab_keep")),
                    ("close".into(), t("settings.close_last_tab_close")),
                ],
                move |_| last_tab_value.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let action = match value.as_ref() {
                            "close" => CloseLastTab::CloseWindow,
                            _ => CloseLastTab::KeepBlank,
                        };
                        this.change_settings(window, cx, |s| s.close_last_tab = action);
                    },
                ),
            )
            .default_value(SharedString::from("keep")),
        )
        .description(t("settings.close_last_tab_hint"));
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
                    ("tray".into(), t(super::closing::close_key("close.tray"))),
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
        .description(t(super::closing::close_key("settings.close_action_hint")));
        let font_field = |state: Option<Entity<FontSelectState>>| {
            SettingField::render(move |_, _, _| {
                div()
                    .w(px(240.))
                    .when_some(state.clone(), |this, state| this.child(Select::new(&state)))
            })
        };
        let ui_font = SettingItem::new(
            t("settings.ui_font"),
            font_field(self.font_selects.as_ref().map(|f| f.ui.clone())),
        )
        .description(t("settings.ui_font_hint"));
        let font = SettingItem::new(
            t("settings.font_family"),
            font_field(self.font_selects.as_ref().map(|f| f.mono.clone())),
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
        );

        // 通用：和外观、编辑无关的行为，以及与系统的集成。
        let general = SettingPage::new(t("settings.page_general"))
            .icon(Icon::new(IconName::Settings))
            .group(
                SettingGroup::new()
                    .item(locale)
                    .item(close_action)
                    .item(tab_double_click)
                    .item(tab_middle_click)
                    .item(close_dirty_file)
                    .item(close_last_tab),
            );
        // macOS 的「打开方式」由 .app 的 Info.plist 声明（见 scripts/bundle-macos.sh），设置页里没有这两项。
        let general = if cfg!(target_os = "windows") {
            general.group(
                self.explorer_menu_group(entity.clone())
                    .item(self.file_assoc_item(entity.clone())),
            )
        } else {
            general
        };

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
                    )),
            )
            .group(self.color_group(entity.clone(), handle, cx))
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
                    // macOS 用系统菜单栏，没有可折叠的菜单栏。
                    .items((!cfg!(target_os = "macos")).then(|| {
                        switch(
                            "settings.menu_bar_pinned",
                            s.show_menu_bar,
                            defaults.show_menu_bar,
                            |this, value, window, cx| {
                                this.menu_bar_open = false;
                                this.change_settings(window, cx, |s| s.show_menu_bar = value);
                            },
                        )
                        .description(t("settings.menu_bar_hint"))
                    }))
                    .item(switch(
                        "command.toggle_status_bar",
                        s.show_status_bar,
                        defaults.show_status_bar,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_status_bar = value);
                        },
                    ))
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
                    ),
            )
            .group(self.toolbar_group(entity.clone()));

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
                    .item(switch(
                        "command.toggle_line_breaks",
                        s.show_line_breaks,
                        defaults.show_line_breaks,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_line_breaks = value);
                        },
                    ))
                    .item(switch(
                        "settings.show_line_numbers",
                        s.show_line_numbers,
                        defaults.show_line_numbers,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.show_line_numbers = value);
                        },
                    ))
                    .item(
                        switch(
                            "settings.auto_close",
                            s.auto_close,
                            defaults.auto_close,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.auto_close = value);
                            },
                        )
                        .description(t("settings.auto_close_hint")),
                    )
                    .item(
                        switch(
                            "settings.smart_home",
                            s.smart_home,
                            defaults.smart_home,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.smart_home = value);
                            },
                        )
                        .description(t("settings.smart_home_hint")),
                    )
                    .item(
                        switch(
                            "settings.selection_highlight",
                            s.selection_highlight,
                            defaults.selection_highlight,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.selection_highlight = value);
                            },
                        )
                        .description(t("settings.selection_highlight_hint")),
                    )
                    .item(
                        switch(
                            "settings.column_selection_by_line",
                            s.column_selection_by_line,
                            defaults.column_selection_by_line,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| {
                                    s.column_selection_by_line = value
                                });
                            },
                        )
                        .description(t("settings.column_selection_by_line_hint")),
                    )
                    .item(
                        number(
                            "settings.cursor_width",
                            f64::from(s.cursor_width),
                            f64::from(defaults.cursor_width),
                            CURSOR_WIDTH_RANGE,
                            1.0,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.cursor_width = value as u8);
                            },
                        )
                        .description(t("settings.cursor_width_hint")),
                    )
                    .item(
                        switch(
                            "settings.tab_inserts_spaces",
                            s.tab_inserts_spaces,
                            defaults.tab_inserts_spaces,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.tab_inserts_spaces = value);
                            },
                        )
                        .description(t("settings.tab_inserts_spaces_hint")),
                    )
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
                    )
                    .item(
                        switch(
                            "settings.wheel_zoom",
                            s.wheel_zoom,
                            defaults.wheel_zoom,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.wheel_zoom = value);
                            },
                        )
                        .description(t("settings.wheel_zoom_hint")),
                    ),
            )
            .group(self.time_format_group(entity.clone(), handle))
            .group(
                SettingGroup::new()
                    .title(t("settings.group_markdown"))
                    .item(
                        SettingItem::new(
                            t("settings.markdown_preview"),
                            SettingField::dropdown(
                                vec![
                                    ("edit".into(), t("command.preview_edit")),
                                    ("split".into(), t("command.preview_split")),
                                    ("preview".into(), t("command.preview_only")),
                                ],
                                move |_| preview_value.clone(),
                                setter(
                                    entity.clone(),
                                    handle,
                                    |this, value: SharedString, window, cx| {
                                        let mode = match value.as_ref() {
                                            "edit" => PreviewMode::Edit,
                                            "preview" => PreviewMode::Preview,
                                            _ => PreviewMode::Split,
                                        };
                                        this.change_settings(window, cx, |s| {
                                            s.markdown_preview = mode
                                        });
                                    },
                                ),
                            )
                            .default_value(SharedString::from("split")),
                        )
                        .description(t("settings.markdown_preview_hint")),
                    )
                    .item(
                        switch(
                            "settings.network_images",
                            s.network_images,
                            defaults.network_images,
                            |this, value, window, cx| {
                                this.change_settings(window, cx, |s| s.network_images = value);
                            },
                        )
                        .description(t("settings.network_images_hint")),
                    )
                    .item(number(
                        "settings.image_cache_mb",
                        f64::from(s.image_cache_mb),
                        f64::from(defaults.image_cache_mb),
                        IMAGE_CACHE_MB_RANGE,
                        50.0,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.image_cache_mb = value as u32);
                        },
                    ))
                    .item(number(
                        "settings.image_cache_days",
                        f64::from(s.image_cache_days),
                        f64::from(defaults.image_cache_days),
                        IMAGE_CACHE_DAYS_RANGE,
                        1.0,
                        |this, value, window, cx| {
                            this.change_settings(window, cx, |s| s.image_cache_days = value as u32);
                        },
                    ))
                    .item(self.image_cache_item(entity.clone())),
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

        let keys = self.shortcuts_page(cx);
        let about_text = self.about_text();
        let about = SettingPage::new(t("settings.page_about"))
            .icon(Icon::new(gpui_kit::assets::IconName::Info))
            .resettable(false)
            .group(
                SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
                    about_text.render(true, cx)
                })),
            )
            .group(SettingGroup::new().item(self.update_check_item(entity.clone())));

        let tools = self.tools_page(entity.clone(), cx);

        vec![general, appearance, editor, tools, storage, keys, about]
    }

    /// 「检查更新」：按钮加结果说明；有新版本时多一个「打开发布页」。
    fn update_check_item(&self, entity: WeakEntity<Self>) -> SettingItem {
        let description = match &self.update_check {
            UpdateCheck::Idle => self.t("settings.update_check_hint"),
            UpdateCheck::Checking => self.t("settings.update_checking"),
            UpdateCheck::UpToDate => self.t("settings.update_up_to_date"),
            UpdateCheck::Available(release) => notelet_core::i18n::t_args(
                self.locale,
                "settings.update_available",
                &[("version", release.version.clone())],
            ),
            UpdateCheck::Failed => self.t("settings.update_failed"),
        };
        let checking = self.update_check == UpdateCheck::Checking;
        let release_url = match &self.update_check {
            UpdateCheck::Available(release) => Some(release.url.clone()),
            _ => None,
        };
        let check_label = SharedString::from(self.t("settings.update_check"));
        let open_label = SharedString::from(self.t("settings.update_open"));
        let field = SettingField::render(move |_, _, _| {
            let check_entity = entity.clone();
            let url = release_url.clone();
            h_flex()
                .gap_2()
                .when_some(url, |this, url| {
                    this.child(
                        Button::new("update-open")
                            .small()
                            .primary()
                            .label(open_label.clone())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
                .child(
                    Button::new("update-check")
                        .small()
                        .label(check_label.clone())
                        .disabled(checking)
                        .on_click(move |_, _, cx| {
                            check_entity
                                .update(cx, |this, cx| this.check_for_updates(cx))
                                .ok();
                        }),
                )
        });

        SettingItem::new(SharedString::from(self.t("settings.update_check")), field)
            .description(SharedString::from(description))
    }

    /// 在后台线程查最新正式版本，完成后更新「关于」页的显示。
    pub(super) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_check == UpdateCheck::Checking {
            return;
        }

        self.update_check = UpdateCheck::Checking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async { notelet_core::update::fetch_latest() })
                .await;
            this.update(cx, |this, cx| {
                this.update_check = match result {
                    Ok(release)
                        if notelet_core::update::is_newer(
                            &release.version,
                            env!("CARGO_PKG_VERSION"),
                        ) =>
                    {
                        UpdateCheck::Available(release)
                    }
                    Ok(_) => UpdateCheck::UpToDate,
                    Err(error) => {
                        log::warn!("checking for updates: {error}");
                        UpdateCheck::Failed
                    }
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 「清除图片缓存」按钮，说明里显示当前占用。
    fn image_cache_item(&self, entity: WeakEntity<Self>) -> SettingItem {
        let description = notelet_core::i18n::t_args(
            self.locale,
            "settings.image_cache_usage",
            &[("size", format_bytes(self.image_cache_bytes))],
        );
        let label = SharedString::from(self.t("settings.image_cache_clear"));
        let field = SettingField::render(move |_, _, _| {
            let entity = entity.clone();
            Button::new("image-cache-clear")
                .small()
                .label(label.clone())
                .on_click(move |_, _, cx| {
                    entity
                        .update(cx, |this, cx| this.clear_image_cache(cx))
                        .ok();
                })
        });

        SettingItem::new(
            SharedString::from(self.t("settings.image_cache_clear")),
            field,
        )
        .description(SharedString::from(description))
    }

    /// 清空网络图片缓存，并刷新占用显示。
    pub(super) fn clear_image_cache(&mut self, cx: &mut Context<Self>) {
        let dir = self.data.image_cache_dir();
        if let Err(error) = notelet_core::imgcache::clear(&dir) {
            log::warn!("clearing the image cache: {error}");
        }
        self.image_cache_bytes = notelet_core::imgcache::usage(&dir);
        let message = self.t("status.image_cache_cleared");
        self.set_status(message, cx);
        cx.notify();
    }

    /// 「系统集成」：资源管理器右键菜单的添加与删除，按注册表里的实际状态显示。
    /// 配色与强调色：色卡与色块，点一下立即生效。
    fn color_group(
        &self,
        entity: WeakEntity<Self>,
        handle: AnyWindowHandle,
        cx: &App,
    ) -> SettingGroup {
        let t = |key: &str| SharedString::from(self.t(key));
        let dark = cx.theme().mode.is_dark();
        let pick = |pair: (u32, u32)| -> gpui_kit::Hsla {
            gpui_kit::rgb(if dark { pair.1 } else { pair.0 }).into()
        };
        let current_theme = self.settings.color_theme;
        let current_accent = self.settings.accent;
        let ring = cx.theme().primary;
        let border = cx.theme().border;

        let themes: Vec<(
            ColorTheme,
            SharedString,
            gpui_kit::Hsla,
            gpui_kit::Hsla,
            gpui_kit::Hsla,
        )> = ColorTheme::ALL
            .iter()
            .map(|&theme| {
                let (chrome, surface) = super::style::preview_colors(theme, dark);
                let accent = pick(super::style::accent_pair(AccentColor::Theme, theme));
                (theme, t(color_theme_key(theme)), chrome, surface, accent)
            })
            .collect();
        let theme_entity = entity.clone();
        let theme_field = SettingField::render(move |_, _, _| {
            h_flex().gap_3().children(themes.iter().enumerate().map(
                |(index, (theme, label, chrome, surface, accent))| {
                    let theme = *theme;
                    let selected = theme == current_theme;
                    let entity = theme_entity.clone();
                    v_flex()
                        .id(("color-theme", index))
                        .gap_1()
                        .items_center()
                        .cursor_pointer()
                        .child(
                            v_flex()
                                .w(px(64.))
                                .h(px(42.))
                                .rounded_md()
                                .overflow_hidden()
                                .border_2()
                                .border_color(if selected { ring } else { border })
                                .child(div().h(px(12.)).bg(*chrome))
                                .child(
                                    div()
                                        .flex_1()
                                        .bg(*surface)
                                        .flex()
                                        .justify_end()
                                        .items_end()
                                        .p_1()
                                        .child(div().size(px(10.)).rounded_full().bg(*accent)),
                                ),
                        )
                        .child(div().text_xs().child(label.clone()))
                        .on_click(move |_, window, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.change_settings(window, cx, |s| s.color_theme = theme)
                                })
                                .ok();
                        })
                },
            ))
        });

        let accents: Vec<(AccentColor, SharedString, gpui_kit::Hsla)> = AccentColor::ALL
            .iter()
            .map(|&accent| {
                let color = pick(super::style::accent_pair(accent, current_theme));
                (accent, t(accent_key(accent)), color)
            })
            .collect();
        let accent_entity = entity.clone();
        let accent_field = SettingField::render(move |_, _, _| {
            h_flex().gap_2().children(accents.iter().enumerate().map(
                |(index, (accent, label, color))| {
                    let accent = *accent;
                    let selected = accent == current_accent;
                    let entity = accent_entity.clone();
                    let label = label.clone();
                    div()
                        .id(("accent", index))
                        .size(px(24.))
                        .rounded_full()
                        .p(px(2.))
                        .border_2()
                        .border_color(if selected {
                            *color
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .cursor_pointer()
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .bg(*color)
                                // 「跟随配色」画成空心，和具体的颜色区分开。
                                .when(accent == AccentColor::Theme, |dot| {
                                    dot.bg(gpui_kit::transparent_black())
                                        .border_2()
                                        .border_color(*color)
                                }),
                        )
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(label.clone())
                                .build(window, cx)
                        })
                        .on_click(move |_, window, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.change_settings(window, cx, |s| s.accent = accent)
                                })
                                .ok();
                        })
                },
            ))
        });

        let (_, surface) = super::style::preview_colors(current_theme, dark);
        let current_code = self.settings.code_theme;
        let codes: Vec<(CodeTheme, SharedString, [gpui_kit::Hsla; 4])> = CodeTheme::ALL
            .iter()
            .map(|&theme| {
                let colors = super::code_theme::swatch(theme, dark, surface);
                (theme, t(code_theme_key(theme)), colors)
            })
            .collect();
        let code_entity = entity.clone();
        let code_field = SettingField::render(move |_, _, _| {
            h_flex()
                .gap_3()
                .flex_wrap()
                .children(codes.iter().enumerate().map(
                    |(index, (theme, label, [background, keyword, string, function]))| {
                        let theme = *theme;
                        let selected = theme == current_code;
                        let entity = code_entity.clone();
                        // 三行「代码」：关键字 + 函数、字符串、关键字 + 字符串，长短不一。
                        let line = |first: gpui_kit::Hsla,
                                    first_w: f32,
                                    second: gpui_kit::Hsla,
                                    second_w: f32| {
                            h_flex()
                                .gap(px(3.))
                                .child(div().w(px(first_w)).h(px(4.)).rounded_sm().bg(first))
                                .child(div().w(px(second_w)).h(px(4.)).rounded_sm().bg(second))
                        };
                        v_flex()
                            .id(("code-theme", index))
                            .gap_1()
                            .items_center()
                            .cursor_pointer()
                            .child(
                                v_flex()
                                    .w(px(64.))
                                    .h(px(42.))
                                    .rounded_md()
                                    .overflow_hidden()
                                    .border_2()
                                    .border_color(if selected { ring } else { border })
                                    .bg(*background)
                                    .p(px(6.))
                                    .gap(px(4.))
                                    .child(line(*keyword, 12., *function, 22.))
                                    .child(line(*string, 30., *string, 0.))
                                    .child(line(*keyword, 10., *string, 18.)),
                            )
                            .child(div().text_xs().child(label.clone()))
                            .on_click(move |_, window, cx| {
                                entity
                                    .update(cx, |this, cx| {
                                        this.change_settings(window, cx, |s| s.code_theme = theme)
                                    })
                                    .ok();
                            })
                    },
                ))
        });

        let chosen = self.settings.material;
        let material_value: SharedString = material_key(chosen).into();
        let material_hint =
            if chosen != WindowMaterial::None && self.material == WindowMaterial::None {
                t("settings.material_unsupported")
            } else if cfg!(target_os = "macos") {
                t("settings.material_hint_macos")
            } else {
                t("settings.material_hint")
            };
        let material = SettingItem::new(
            t("settings.material"),
            SettingField::dropdown(
                super::material::choices()
                    .iter()
                    .map(|&material| (material_key(material).into(), t(material_key(material))))
                    .collect(),
                move |_| material_value.clone(),
                setter(entity, handle, |this, value: SharedString, window, cx| {
                    let material = super::material::choices()
                        .iter()
                        .copied()
                        .find(|&material| material_key(material) == value.as_ref())
                        .unwrap_or_default();
                    this.change_settings(window, cx, |s| s.material = material);
                }),
            )
            .default_value(SharedString::from("material.none")),
        )
        .description(material_hint);

        SettingGroup::new()
            .title(t("settings.group_colors"))
            .item(SettingItem::new(t("settings.color_theme"), theme_field))
            .item(
                SettingItem::new(t("settings.code_theme"), code_field)
                    .description(t("settings.code_theme_hint")),
            )
            .item(
                SettingItem::new(t("settings.accent"), accent_field)
                    .description(t(accent_key(current_accent))),
            )
            .item(material)
    }

    /// 「工具栏」：当前的按钮一行一个，可上移、下移、移除；下面是添加（命令、各类算子、分隔线）与恢复默认。
    fn toolbar_group(&self, entity: WeakEntity<Self>) -> SettingGroup {
        let t = |key: &str| SharedString::from(self.t(key));
        let ids = self.settings.toolbar.clone();
        let count = ids.len();
        // 每一行：图标与名称；分隔线画成一条短横线。认不出的 id 照样列出，方便移除。
        let rows: Vec<(Option<gpui_kit::assets::IconName>, SharedString)> = ids
            .iter()
            .map(|id| {
                if id == notelet_core::settings::TOOLBAR_SEPARATOR {
                    return (None, t("settings.toolbar_separator"));
                }
                match super::toolbar::tool(id, &self.ops, &self.settings.tools) {
                    Some(tool) => (Some(tool.icon), t(tool.label_key)),
                    None => (None, SharedString::from(id.clone())),
                }
            })
            .collect();
        let tooltips = [
            t("settings.toolbar_up"),
            t("settings.toolbar_down"),
            t("settings.toolbar_remove"),
        ];
        let empty = t("settings.toolbar_empty");

        let list_entity = entity.clone();
        let list = SettingItem::render(move |_, _, cx| {
            let muted = cx.theme().muted_foreground;
            let border = cx.theme().border;
            let edit = |entity: &WeakEntity<Workbench>, index: usize, change: ToolbarEdit| {
                let entity = entity.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    entity
                        .update(cx, |this, cx| {
                            this.change_settings(window, cx, |s| change(&mut s.toolbar, index))
                        })
                        .ok();
                }
            };
            let icon_button =
                |id: (&'static str, usize), icon: IconName, tooltip: &SharedString| {
                    Button::new(id)
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(icon))
                        .tooltip(tooltip.clone())
                };
            let drop_target = cx.theme().drop_target;
            v_flex()
                .w_full()
                .gap_0p5()
                .when(rows.is_empty(), |list| {
                    list.child(div().text_sm().text_color(muted).child(empty.clone()))
                })
                .children(rows.iter().enumerate().map(|(index, (icon, label))| {
                    let leading = match icon {
                        Some(icon) => Icon::new(*icon).into_any_element(),
                        None => div().w(px(14.)).h(px(1.)).bg(border).into_any_element(),
                    };
                    let dragged = DraggedToolbarItem {
                        index,
                        label: label.clone(),
                    };
                    let drop_entity = list_entity.clone();
                    h_flex()
                        .id(("toolbar-row", index))
                        .gap_2()
                        .px_1()
                        .rounded_md()
                        .items_center()
                        .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                        .drag_over::<DraggedToolbarItem>(move |style, _, _, _| {
                            style.bg(drop_target)
                        })
                        .on_drop(move |dragged: &DraggedToolbarItem, window, cx| {
                            let from = dragged.index;
                            drop_entity
                                .update(cx, |this, cx| {
                                    this.change_settings(window, cx, |s| {
                                        toolbar_move(&mut s.toolbar, from, index)
                                    })
                                })
                                .ok();
                        })
                        .child(
                            div().cursor_grab().text_color(muted).child(
                                Icon::new(gpui_kit::assets::IconName::GripVertical).xsmall(),
                            ),
                        )
                        .child(div().w(px(16.)).flex().justify_center().child(leading))
                        .child(div().flex_1().min_w_0().text_sm().child(label.clone()))
                        .child(
                            icon_button(("toolbar-up", index), IconName::ChevronUp, &tooltips[0])
                                .disabled(index == 0)
                                .on_click(edit(&list_entity, index, toolbar_move_up)),
                        )
                        .child(
                            icon_button(
                                ("toolbar-down", index),
                                IconName::ChevronDown,
                                &tooltips[1],
                            )
                            .disabled(index + 1 >= count)
                            .on_click(edit(
                                &list_entity,
                                index,
                                toolbar_move_down,
                            )),
                        )
                        .child(
                            icon_button(("toolbar-remove", index), IconName::Close, &tooltips[2])
                                .on_click(edit(&list_entity, index, toolbar_remove)),
                        )
                }))
        });

        // 「添加」菜单：每组一个子菜单，末尾是分隔线。点一项加到最后。
        let groups: Vec<(SharedString, Vec<(String, SharedString)>)> =
            super::toolbar::catalog(&self.ops, &self.settings.tools)
                .into_iter()
                .map(|(key, tools)| {
                    let tools = tools
                        .into_iter()
                        .map(|tool| (tool.id, t(tool.label_key)))
                        .collect();
                    (t(key), tools)
                })
                .collect();
        let separator_label = t("settings.toolbar_separator");
        let add_entity = entity.clone();
        let reset_entity = entity;
        let add_label = t("settings.toolbar_add");
        let reset_label = t("settings.toolbar_reset");
        let actions = SettingItem::render(move |_, _, _| {
            let groups = groups.clone();
            let separator_label = separator_label.clone();
            let add_entity = add_entity.clone();
            let reset_entity = reset_entity.clone();
            let push = move |entity: &WeakEntity<Workbench>, id: String| {
                let entity = entity.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    let id = id.clone();
                    entity
                        .update(cx, |this, cx| {
                            this.change_settings(window, cx, |s| s.toolbar.push(id))
                        })
                        .ok();
                }
            };
            h_flex()
                .gap_2()
                .child(
                    Button::new("toolbar-add")
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(add_label.clone())
                        .dropdown_menu(move |mut menu, window, cx| {
                            for (label, tools) in &groups {
                                let tools = tools.clone();
                                let entity = add_entity.clone();
                                menu = menu.submenu(
                                    label.clone(),
                                    window,
                                    cx,
                                    move |mut menu, _, _| {
                                        for (id, label) in &tools {
                                            menu = menu.item(
                                                PopupMenuItem::new(label.clone())
                                                    .on_click(push(&entity, id.clone())),
                                            );
                                        }
                                        menu
                                    },
                                );
                            }
                            menu.separator().item(
                                PopupMenuItem::new(separator_label.clone()).on_click(push(
                                    &add_entity,
                                    notelet_core::settings::TOOLBAR_SEPARATOR.to_string(),
                                )),
                            )
                        }),
                )
                .child(
                    Button::new("toolbar-reset")
                        .small()
                        .ghost()
                        .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
                        .label(reset_label.clone())
                        .on_click(move |_, window, cx| {
                            reset_entity
                                .update(cx, |this, cx| {
                                    this.change_settings(window, cx, |s| {
                                        s.toolbar = Settings::default().toolbar
                                    })
                                })
                                .ok();
                        }),
                )
        });

        SettingGroup::new()
            .title(t("settings.group_toolbar"))
            .description(t("settings.toolbar_hint"))
            .item(list.id(TOOLBAR_ITEM_ID))
            .item(actions)
    }

    /// 「插入当前时间」的格式：两种预设或自定义的 strftime 格式串，说明里给出现在插入的样子。
    fn time_format_group(&self, entity: WeakEntity<Self>, handle: AnyWindowHandle) -> SettingGroup {
        let t = |key: &str| SharedString::from(self.t(key));
        let pattern = self.settings.time_format.clone();
        let preset = match pattern.as_str() {
            _ if self.time_format_custom => "custom",
            TIME_FORMAT_ISO => "iso",
            TIME_FORMAT_DATETIME => "datetime",
            _ => "custom",
        };
        let custom = preset == "custom";
        let preset: SharedString = preset.into();

        let now = SystemEnv.now().with_timezone(&SystemEnv.local_offset());
        let example = match format_local_time(now, &pattern) {
            Some(example) => notelet_core::i18n::t_args(
                self.locale,
                "settings.time_format_example",
                &[("example", example)],
            ),
            None => self.t("error.invalid_time_format"),
        };

        let format = SettingItem::new(
            t("settings.time_format"),
            SettingField::dropdown(
                vec![
                    ("iso".into(), t("settings.time_format_iso")),
                    ("datetime".into(), t("settings.time_format_datetime")),
                    ("custom".into(), t("settings.time_format_custom")),
                ],
                move |_| preset.clone(),
                setter(
                    entity.clone(),
                    handle,
                    |this, value: SharedString, window, cx| {
                        let pattern = match value.as_ref() {
                            "iso" => TIME_FORMAT_ISO,
                            "datetime" => TIME_FORMAT_DATETIME,
                            _ => {
                                // 自定义从当前格式串改起。
                                this.time_format_custom = true;
                                cx.notify();
                                return;
                            }
                        };
                        this.time_format_custom = false;
                        this.change_settings(window, cx, |s| s.time_format = pattern.to_string());
                    },
                ),
            )
            .default_value(SharedString::from("iso")),
        )
        .description(SharedString::from(example));

        let input_value: SharedString = pattern.into();
        let pattern_item = SettingItem::new(
            t("settings.time_format_pattern"),
            SettingField::input(
                move |_| input_value.clone(),
                setter(entity, handle, |this, value: SharedString, window, cx| {
                    this.change_settings(window, cx, |s| s.time_format = value.to_string());
                }),
            ),
        )
        .description(t("settings.time_format_pattern_hint"));

        SettingGroup::new()
            .title(t("settings.group_insert_time"))
            .item(format)
            .items(custom.then_some(pattern_item))
    }

    fn explorer_menu_group(&self, entity: WeakEntity<Self>) -> SettingGroup {
        let t = |key: &str| SharedString::from(self.t(key));
        let description: SharedString = match &self.explorer_menu {
            MenuStatus::Absent => self.t("settings.explorer_menu_hint_off"),
            MenuStatus::Installed => self.t("settings.explorer_menu_hint_on"),
            MenuStatus::Stale(path) => notelet_core::i18n::t_args(
                self.locale,
                "settings.explorer_menu_hint_stale",
                &[("path", path.clone())],
            ),
        }
        .into();
        let (add, readd, remove) = (
            t("settings.explorer_menu_add"),
            t("settings.explorer_menu_readd"),
            t("settings.explorer_menu_remove"),
        );
        let status = self.explorer_menu.clone();

        let field = SettingField::render(move |_, _, _| {
            let button = |id: &'static str, label: &SharedString, install: bool| {
                let entity = entity.clone();
                Button::new(id)
                    .small()
                    .label(label.clone())
                    .on_click(move |_, _, cx| {
                        entity
                            .update(cx, |this, cx| this.set_explorer_menu(install, cx))
                            .ok();
                    })
            };
            let mut buttons = h_flex().gap_2();
            match &status {
                MenuStatus::Absent => buttons = buttons.child(button("explorer-add", &add, true)),
                MenuStatus::Installed => {
                    buttons = buttons.child(button("explorer-remove", &remove, false));
                }
                MenuStatus::Stale(_) => {
                    buttons = buttons
                        .child(button("explorer-readd", &readd, true))
                        .child(button("explorer-remove", &remove, false));
                }
            }
            buttons
        });

        SettingGroup::new()
            .title(t("settings.group_system"))
            .item(SettingItem::new(t("settings.explorer_menu"), field).description(description))
    }

    /// 文件关联：说明里列出已关联的扩展名；「选择文件类型…」打开弹窗勾选，另有「设为默认…」与「全部取消关联」。
    fn file_assoc_item(&self, entity: WeakEntity<Self>) -> SettingItem {
        let t = |key: &str| SharedString::from(self.t(key));
        let status = self.file_assoc.clone();
        let description: SharedString = match &status.stale {
            Some(path) => notelet_core::i18n::t_args(
                self.locale,
                "settings.file_assoc_hint_stale",
                &[("path", path.clone())],
            ),
            None if status.extensions.is_empty() => self.t("settings.file_assoc_hint_off"),
            None => {
                let list = status
                    .extensions
                    .iter()
                    .map(|ext| format!(".{ext}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let summary = notelet_core::i18n::t_args(
                    self.locale,
                    "settings.file_assoc_summary",
                    &[
                        ("count", status.extensions.len().to_string()),
                        ("list", list),
                    ],
                );
                format!("{summary}\n{}", self.t("settings.file_assoc_hint_on"))
            }
        }
        .into();
        let (choose, set_default, clear, readd) = (
            t("settings.file_assoc_choose"),
            t("settings.file_assoc_default"),
            t("settings.file_assoc_clear"),
            t("settings.file_assoc_readd"),
        );

        let field = SettingField::render(move |_, _, _| {
            let any = !status.extensions.is_empty();
            let button = |id: &'static str, label: &SharedString| {
                Button::new(id).small().label(label.clone())
            };
            let open = entity.clone();
            let mut buttons =
                h_flex()
                    .gap_2()
                    .child(
                        button("file-assoc-choose", &choose).on_click(move |_, window, cx| {
                            open.update(cx, |this, cx| this.open_file_assoc_dialog(window, cx))
                                .ok();
                        }),
                    );
            if status.stale.is_some() {
                let entity = entity.clone();
                buttons = buttons.child(button("file-assoc-readd", &readd).on_click(
                    move |_, _, cx| {
                        entity
                            .update(cx, |this, cx| this.refresh_file_assoc(cx))
                            .ok();
                    },
                ));
            }
            if any {
                let entity = entity.clone();
                buttons = buttons
                    .child(
                        button("file-assoc-default", &set_default).on_click(|_, _, cx| {
                            cx.open_url(file_assoc::DEFAULT_APPS_URI);
                        }),
                    )
                    .child(
                        button("file-assoc-clear", &clear).on_click(move |_, _, cx| {
                            entity
                                .update(cx, |this, cx| this.set_file_assoc(&[], cx))
                                .ok();
                        }),
                    );
            }
            buttons
        });

        SettingItem::new(t("settings.file_assoc"), field).description(description)
    }
    /// 程序挪过位置后，按原来勾选的扩展名重新关联到现在的程序。
    fn refresh_file_assoc(&mut self, cx: &mut Context<Self>) {
        let extensions = self.file_assoc.extensions.clone();
        self.set_file_assoc(&extensions, cx);
    }

    /// 写注册表，再按注册表重新读状态；失败时在状态信息里提示。
    pub(super) fn set_file_assoc(&mut self, extensions: &[&str], cx: &mut Context<Self>) {
        let result = file_assoc::set(
            extensions,
            &self.t("file_assoc.type_name"),
            &self.t("file_assoc.description"),
        );
        if let Err(error) = result {
            log::warn!("updating file associations: {error}");
            let message = notelet_core::i18n::t_args(
                self.locale,
                "status.file_assoc_failed",
                &[("error", error)],
            );
            self.set_status(message, cx);
        }
        self.file_assoc = file_assoc::status();
        cx.notify();
    }
    /// 添加或删除资源管理器右键菜单，然后按注册表重新读状态；失败时在状态信息里提示。
    pub(super) fn set_explorer_menu(&mut self, install: bool, cx: &mut Context<Self>) {
        let result = if install {
            explorer_menu::install(&self.t("explorer.open_with"))
        } else {
            explorer_menu::uninstall()
        };
        if let Err(error) = result {
            log::warn!("updating the Explorer context menu: {error}");
            let message = notelet_core::i18n::t_args(
                self.locale,
                "status.explorer_menu_failed",
                &[("error", error)],
            );
            self.set_status(message, cx);
        }
        self.explorer_menu = explorer_menu::status();
        cx.notify();
    }

    /// 快捷键页：每个命令一行，点击快捷键录制新的；改过的标「已修改」，可以单独或全部恢复默认。
    fn shortcuts_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let rows = std::rc::Rc::new(self.shortcut_rows(cx));
        let any_modified = rows.iter().any(|row| row.modified);
        let weak = cx.entity().downgrade();
        let hint = SharedString::from(self.t("settings.shortcuts_hint"));
        let reset_all = SharedString::from(self.t("settings.shortcuts_reset_all"));

        let header = {
            let weak = weak.clone();
            SettingItem::render(move |_, _, cx| {
                let weak = weak.clone();
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(hint.clone()),
                    )
                    .when(any_modified, |row| {
                        row.child(
                            Button::new("shortcuts-reset-all")
                                .small()
                                .label(reset_all.clone())
                                .on_click(move |_, window, cx| {
                                    weak.update(cx, |this, cx| {
                                        this.stop_shortcut_recording(cx);
                                        this.change_settings(window, cx, |s| s.shortcuts.clear());
                                    })
                                    .ok();
                                }),
                        )
                    })
            })
        };

        let list = SettingItem::render(move |_, _, cx| {
            let theme = cx.theme();
            let (muted, border, primary, warning, hover) = (
                theme.muted_foreground,
                theme.border,
                theme.primary,
                theme.warning,
                theme.muted,
            );
            v_flex()
                .w_full()
                .gap_1()
                .children(rows.iter().enumerate().map(|(index, row)| {
                    let id = row.id;
                    let record = weak.clone();
                    let reset = weak.clone();
                    let keys = if row.recording {
                        div()
                            .text_sm()
                            .text_color(primary)
                            .child(row.recording_hint.clone())
                            .into_any_element()
                    } else {
                        match &row.keys {
                            Some(keys) => Kbd::label(keys.clone()).into_any_element(),
                            None => div().text_color(muted).child("—").into_any_element(),
                        }
                    };
                    let change_hint = row.change_hint.clone();
                    let reset_hint = row.reset_hint.clone();

                    h_flex()
                        .w_full()
                        .min_h(px(32.))
                        .gap_2()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(h_flex().gap_2().child(row.label.clone()).when(
                                    row.modified,
                                    |label| {
                                        label.child(
                                            div()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(primary.opacity(0.12))
                                                .text_xs()
                                                .text_color(primary)
                                                .child(row.modified_label.clone()),
                                        )
                                    },
                                ))
                                .children(row.conflict.clone().map(|conflict| {
                                    div().text_xs().text_color(warning).child(conflict)
                                })),
                        )
                        .child(
                            div()
                                .id(("shortcut-keys", index))
                                .debug_selector(move || format!("shortcut-{id}"))
                                .min_w(px(140.))
                                .h(px(28.))
                                .px_2()
                                .flex()
                                .items_center()
                                .justify_end()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(if row.recording { primary } else { border })
                                .cursor_pointer()
                                .hover(move |style| style.bg(hover))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(change_hint.clone())
                                        .build(window, cx)
                                })
                                .on_click(move |_, window, cx| {
                                    record
                                        .update(cx, |this, cx| {
                                            this.toggle_shortcut_recording(id, window, cx)
                                        })
                                        .ok();
                                })
                                .child(keys),
                        )
                        // 固定宽度的一栏，改没改过各行的快捷键都对齐。
                        .child(div().w(px(96.)).flex_none().flex().justify_end().child(
                            if row.modified {
                                Button::new(("shortcut-reset", index))
                                    .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
                                    .label(row.reset_label.clone())
                                    .ghost()
                                    .xsmall()
                                    .tooltip(reset_hint)
                                    .on_click(move |_, window, cx| {
                                        reset
                                            .update(cx, |this, cx| {
                                                this.stop_shortcut_recording(cx);
                                                this.change_settings(window, cx, |s| {
                                                    s.shortcuts.remove(id);
                                                });
                                            })
                                            .ok();
                                    })
                                    .into_any_element()
                            } else {
                                div().into_any_element()
                            },
                        ))
                }))
        });

        SettingPage::new(SharedString::from(self.t("settings.page_shortcuts")))
            .icon(Icon::new(gpui_kit::assets::IconName::Keyboard))
            .resettable(false)
            .group(SettingGroup::new().item(header).item(list))
    }

    /// 快捷键页每行要显示的内容，渲染前先算好。
    pub(super) fn shortcut_rows(&self, cx: &mut Context<Self>) -> Vec<ShortcutRow> {
        let current: Vec<Vec<String>> = keymap::COMMANDS
            .iter()
            .map(|command| shortcut_labels(command.action().as_ref(), cx))
            .collect();
        let none = self.t("settings.shortcuts_none");

        keymap::COMMANDS
            .iter()
            .enumerate()
            .map(|(index, command)| {
                let conflict = current[index].iter().find_map(|label| {
                    let other = current
                        .iter()
                        .enumerate()
                        .find(|(other, labels)| *other != index && labels.contains(label))?;
                    let name = self.t(keymap::COMMANDS[other.0].label_key);
                    Some(SharedString::from(notelet_core::i18n::t_args(
                        self.locale,
                        "settings.shortcuts_conflict",
                        &[("command", name)],
                    )))
                });
                let default = keymap::default_text(command, cx).unwrap_or_else(|| none.clone());
                ShortcutRow {
                    id: command.id,
                    label: self.t(command.label_key).into(),
                    keys: (!current[index].is_empty())
                        .then(|| SharedString::from(current[index].join(" / "))),
                    modified: self.settings.shortcuts.contains_key(command.id),
                    recording: self.shortcut_recording == Some(command.id),
                    conflict,
                    modified_label: self.t("settings.shortcuts_modified").into(),
                    recording_hint: self.t("settings.shortcuts_recording").into(),
                    change_hint: self.t("settings.shortcuts_change").into(),
                    reset_label: self.t("settings.shortcuts_reset_one").into(),
                    reset_hint: notelet_core::i18n::t_args(
                        self.locale,
                        "settings.shortcuts_reset",
                        &[("keys", default)],
                    )
                    .into(),
                }
            })
            .collect()
    }

    /// 开始或取消录制某个命令的快捷键。录制时拦下所有按键，不让它们触发已有的快捷键。
    pub(super) fn toggle_shortcut_recording(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_recording == Some(id) {
            self.stop_shortcut_recording(cx);
            return;
        }

        self.shortcut_recording = Some(id);
        let weak = cx.entity().downgrade();
        self.shortcut_recorder = Some(cx.intercept_keystrokes(move |event, window, cx| {
            let handled = weak
                .update(cx, |this, cx| {
                    this.on_recorded_keystroke(&event.keystroke, window, cx)
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        }));
        // 焦点放在设置页上，按键不会落进别的输入框。
        self.settings_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn stop_shortcut_recording(&mut self, cx: &mut Context<Self>) {
        let recording = self.shortcut_recording.take();
        let recorder = self.shortcut_recorder.take();
        if recording.is_some() || recorder.is_some() {
            cx.notify();
        }
    }

    /// 录制中收到一个按键。返回是否拦下它。
    fn on_recorded_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.shortcut_recording else {
            return false;
        };
        if !self.settings_open {
            self.stop_shortcut_recording(cx);
            return false;
        }
        // 单独按下的修饰键也拦下，免得单按 Alt 展开菜单栏。
        if keystroke.is_modifier_key() {
            return true;
        }
        if keystroke.key == "escape" && keystroke.modifiers == Modifiers::none() {
            self.stop_shortcut_recording(cx);
            return true;
        }
        if !keymap::acceptable(keystroke) {
            let message = self.t("status.shortcut_needs_modifier");
            self.set_status(message, cx);
            return true;
        }

        let keys = keymap::keystroke_setting(keystroke, cx);
        self.stop_shortcut_recording(cx);
        let Some(command) = keymap::command(id) else {
            return true;
        };
        // 录成和默认一样的，就当恢复默认，不在设置里留一条。
        let same_as_default = keymap::is_default(command, &keys, cx);
        self.change_settings(window, cx, move |s| {
            if same_as_default {
                s.shortcuts.remove(id);
            } else {
                s.shortcuts.insert(id.to_string(), keys);
            }
        });
        true
    }
}

/// 快捷键页一行的内容。
pub(super) struct ShortcutRow {
    pub(super) id: &'static str,
    label: SharedString,
    /// 现在的快捷键文字；没有绑定时为 `None`。
    keys: Option<SharedString>,
    modified: bool,
    recording: bool,
    /// 和别的命令用了同一个快捷键时的提示。
    pub(super) conflict: Option<SharedString>,
    modified_label: SharedString,
    recording_hint: SharedString,
    change_hint: SharedString,
    reset_label: SharedString,
    reset_hint: SharedString,
}

/// 命令现在的每个快捷键的文字，按注册顺序，去掉重复的。
fn shortcut_labels(action: &dyn Action, cx: &App) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for binding in cx.key_bindings().borrow().bindings_for_action(action) {
        let label = binding_label(binding);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}
/// 命令的快捷键文字，如 `Ctrl+Shift+P / F1`；没有绑定时为 `None`。
///
/// 直接查键位表，不按焦点查：编辑器的快捷键绑在编辑器的键位上下文里，设置页打开时编辑器不在界面上，
/// 按焦点去查会查不到。多个绑定按注册顺序列出，去掉重复的。
pub(super) fn shortcut_text(action: &dyn Action, cx: &App) -> Option<String> {
    let labels = shortcut_labels(action, cx);
    (!labels.is_empty()).then(|| labels.join(" / "))
}

/// 字节数显示成 KB / MB，如 "12.3 MB"。
fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::{toolbar_move, toolbar_move_down, toolbar_move_up, toolbar_remove};

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn dragging_moves_an_item_before_or_after_the_target() {
        let mut items = list(&["a", "b", "c", "d"]);
        toolbar_move(&mut items, 0, 2);
        assert_eq!(items, list(&["b", "c", "a", "d"]), "往下拖落在目标之后");
        toolbar_move(&mut items, 3, 0);
        assert_eq!(items, list(&["d", "b", "c", "a"]), "往上拖落在目标之前");
        toolbar_move(&mut items, 1, 9);
        assert_eq!(items, list(&["d", "b", "c", "a"]), "越界不动");
    }

    #[test]
    fn buttons_move_and_remove_items_within_bounds() {
        let mut items = list(&["a", "b", "c"]);
        toolbar_move_up(&mut items, 0);
        toolbar_move_down(&mut items, 2);
        assert_eq!(items, list(&["a", "b", "c"]), "两端不动");
        toolbar_move_up(&mut items, 2);
        toolbar_move_down(&mut items, 0);
        assert_eq!(items, list(&["c", "a", "b"]));
        toolbar_remove(&mut items, 1);
        toolbar_remove(&mut items, 5);
        assert_eq!(items, list(&["c", "b"]));
    }
}
