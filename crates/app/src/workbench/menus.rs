//! 应用菜单。Windows 上同一份定义生成两处入口：标题栏左侧菜单按钮弹出的菜单，以及按 Alt 或在设置里常驻展开的
//! 菜单栏（`AppMenuBar`）。macOS 上只用系统菜单栏（`cx.set_menus`），标题栏不放菜单，与 Zed、VS Code 一致；
//! 菜单按 macOS 习惯排：应用菜单（关于、设置、服务、隐藏、退出）在最前，另有「窗口」菜单。

use std::rc::Rc;

use gpui_kit::component::GlobalState;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Action, App, Context, Menu, MenuItem as AppMenuItem, OsAction, SharedString, SystemMenuType,
    Window,
};
use notelet_core::session::PreviewMode;
use notelet_core::settings::Theme as ThemeSetting;
use notelet_core::textops::OpScope;
use notelet_shell::actions::{
    Copy, CopyLineDown, CopyLineUp, Cut, DeleteLine, InsertLineAbove, InsertLineBelow, JoinLines,
    JumpToBracket, MoveLineDown, MoveLineUp, Paste, Redo, Replace, Search, SelectAll,
    SelectAllOccurrences, SelectLine, SelectNextOccurrence, ToggleLineComment, Undo,
};

use super::{
    About, ChangeLanguage, CommandPalette, CompareTabs, CompareWithDisk, CyclePreview, CycleTheme,
    FindInAllTabs, GoToLine, HideApp, HideOtherApps, MinimizeWindow, NewTab, OpenDataDir,
    OpenFavorite, OpenFavorites, OpenFile, OpenHistory, OpenSettings, Quit, ReloadFromDisk,
    ReopenClosed, RunTextOp, SaveFile, SaveFileAs, SetPreview, SetTheme, ShowAllApps, SwitchTab,
    ToggleLineBreaks, ToggleMenuBar, ToggleMini, ToggleSoftWrap, ToggleStatusBar, ToggleToolbar,
    ToggleWhitespace, Workbench, ZoomIn, ZoomOut, ZoomReset, ZoomWindow,
};

/// 菜单里的一项。
pub(super) enum Entry {
    Action {
        label: SharedString,
        action: Box<dyn Action>,
        checked: bool,
        /// macOS 上对应的系统命令。设了之后菜单项走响应链，系统的打开 / 保存对话框里 ⌘C、⌘V 也能用。
        os_action: Option<OsAction>,
        disabled: bool,
    },
    Separator,
    Submenu {
        label: SharedString,
        entries: Rc<Vec<Entry>>,
    },
    /// macOS 应用菜单里的「服务」子菜单，内容由系统填。
    Services {
        label: SharedString,
    },
}

/// 菜单栏上的一个菜单。
pub(super) struct MenuSpec {
    pub label: SharedString,
    pub entries: Rc<Vec<Entry>>,
}

impl Entry {
    fn action(label: String, action: impl Action) -> Self {
        Self::Action {
            label: label.into(),
            action: Box::new(action),
            checked: false,
            os_action: None,
            disabled: false,
        }
    }

    fn disabled(mut self, value: bool) -> Self {
        if let Self::Action { disabled, .. } = &mut self {
            *disabled = value;
        }
        self
    }

    fn os(label: String, action: impl Action, os_action: OsAction) -> Self {
        Self::Action {
            label: label.into(),
            action: Box::new(action),
            checked: false,
            os_action: Some(os_action),
            disabled: false,
        }
    }

    fn check(label: String, checked: bool, action: impl Action) -> Self {
        Self::Action {
            label: label.into(),
            action: Box::new(action),
            checked,
            os_action: None,
            disabled: false,
        }
    }

    fn submenu(label: String, entries: Vec<Entry>) -> Self {
        Self::Submenu {
            label: label.into(),
            entries: Rc::new(entries),
        }
    }

    fn to_app_menu_item(&self) -> AppMenuItem {
        match self {
            Self::Action {
                label,
                action,
                checked,
                os_action,
                disabled,
            } => AppMenuItem::Action {
                name: label.clone(),
                action: action.boxed_clone(),
                os_action: *os_action,
                checked: *checked,
                disabled: *disabled,
            },
            Self::Separator => AppMenuItem::Separator,
            Self::Submenu { label, entries } => AppMenuItem::Submenu(Menu {
                name: label.clone(),
                items: entries.iter().map(Entry::to_app_menu_item).collect(),
                disabled: false,
            }),
            Self::Services { label } => {
                AppMenuItem::os_submenu(label.clone(), SystemMenuType::Services)
            }
        }
    }
}

/// 把菜单项逐个加进弹出菜单。子菜单在展开时才构建。
pub(super) fn fill_popup(
    mut menu: PopupMenu,
    entries: &[Entry],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for entry in entries {
        menu = match entry {
            Entry::Action {
                label,
                action,
                checked,
                disabled,
                ..
            } => menu.menu_with_check_and_disabled(
                label.clone(),
                *checked,
                action.boxed_clone(),
                *disabled,
            ),
            Entry::Separator => menu.separator(),
            // 只出现在 macOS 的系统菜单里，弹出菜单不用。
            Entry::Services { .. } => menu,
            Entry::Submenu { label, entries } => {
                let entries = entries.clone();
                menu.submenu(label.clone(), window, cx, move |menu, window, cx| {
                    fill_popup(menu, &entries, window, cx)
                })
            }
        };
    }
    menu
}

/// 安装菜单定义。gpui-kit 的菜单栏（`AppMenuBar`）读自己的全局状态，macOS 的系统菜单读
/// `cx.set_menus`，两处都要写。
pub(super) fn install(specs: &[MenuSpec], cx: &mut App) {
    let menus = || {
        specs.iter().map(|spec| Menu {
            name: spec.label.clone(),
            items: spec.entries.iter().map(Entry::to_app_menu_item).collect(),
            disabled: false,
        })
    };
    GlobalState::global_mut(cx).set_app_menus(menus().map(Menu::owned).collect());
    cx.set_menus(menus());
}

const MACOS: bool = cfg!(target_os = "macos");

/// 「最近关闭」子菜单最多列出的标签数。
const RECENTLY_CLOSED_IN_MENU: usize = 10;
/// 「收藏」子菜单最多列出的文件数。
const FAVORITES_IN_MENU: usize = 20;

impl Workbench {
    /// 当前状态下的完整菜单：勾选项反映设置，「最近关闭」反映会话。
    pub(super) fn menu_specs(&self) -> Vec<MenuSpec> {
        let t = |key: &str| self.t(key);
        let menu = |key: &str, entries: Vec<Entry>| MenuSpec {
            label: t(key).into(),
            entries: Rc::new(entries),
        };

        let disk = self.disk_actions_available();
        let mut file = vec![
            Entry::action(t("command.new_tab"), NewTab),
            Entry::action(t("command.open_file"), OpenFile),
            Entry::action(t("command.save"), SaveFile),
            Entry::action(t("command.save_as"), SaveFileAs),
            Entry::Separator,
            Entry::action(t("command.compare_with_disk"), CompareWithDisk).disabled(!disk),
            Entry::action(t("command.reload_from_disk"), ReloadFromDisk).disabled(!disk),
        ];
        let mut closed: Vec<Entry> = self
            .session
            .recently_closed
            .iter()
            .rev()
            .take(RECENTLY_CLOSED_IN_MENU)
            .map(|closed| {
                Entry::action(
                    self.display_title(&closed.tab),
                    ReopenClosed { id: closed.tab.id },
                )
            })
            .collect();
        file.push(Entry::Separator);
        if !closed.is_empty() {
            closed.push(Entry::Separator);
            closed.push(Entry::action(t("menu.show_all_history"), OpenHistory));
            file.push(Entry::submenu(t("menu.recently_closed"), closed));
        }
        // 收藏：最近加入的在前，太多时只列前几个，其余在「管理收藏…」里。
        let mut favorites: Vec<Entry> = self
            .session
            .favorites
            .iter()
            .take(FAVORITES_IN_MENU)
            .map(|favorite| {
                let name = favorite
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| favorite.path.display().to_string());
                Entry::action(
                    name,
                    OpenFavorite {
                        path: favorite.path.clone(),
                    },
                )
            })
            .collect();
        if !favorites.is_empty() {
            favorites.push(Entry::Separator);
        }
        favorites.push(Entry::action(t("menu.manage_favorites"), OpenFavorites));
        file.push(Entry::submenu(t("menu.favorites"), favorites));
        file.push(Entry::action(t("menu.history"), OpenHistory));
        // macOS 上设置与退出在应用菜单里。
        if !MACOS {
            file.extend([
                Entry::Separator,
                Entry::action(t("command.settings"), OpenSettings),
                Entry::Separator,
                Entry::action(t("command.quit"), Quit),
            ]);
        }

        let edit = vec![
            Entry::action(t("command.undo"), Undo),
            Entry::action(t("command.redo"), Redo),
            Entry::Separator,
            Entry::os(t("command.cut"), Cut, OsAction::Cut),
            Entry::os(t("command.copy"), Copy, OsAction::Copy),
            Entry::os(t("command.paste"), Paste, OsAction::Paste),
            Entry::os(t("command.select_all"), SelectAll, OsAction::SelectAll),
            Entry::Separator,
            Entry::action(t("command.find"), Search),
            Entry::action(t("command.replace"), Replace),
            Entry::Separator,
            Entry::action(t("command.toggle_comment"), ToggleLineComment),
            Entry::submenu(
                t("menu.lines"),
                vec![
                    Entry::action(t("command.move_line_up"), MoveLineUp),
                    Entry::action(t("command.move_line_down"), MoveLineDown),
                    Entry::action(t("command.copy_line_up"), CopyLineUp),
                    Entry::action(t("command.copy_line_down"), CopyLineDown),
                    Entry::action(t("command.delete_line"), DeleteLine),
                    Entry::action(t("command.join_lines"), JoinLines),
                    Entry::action(t("command.insert_line_below"), InsertLineBelow),
                    Entry::action(t("command.insert_line_above"), InsertLineAbove),
                    Entry::action(t("command.select_line"), SelectLine),
                    Entry::action(t("command.jump_to_bracket"), JumpToBracket),
                ],
            ),
            Entry::action(t("command.select_next_occurrence"), SelectNextOccurrence),
            Entry::action(t("command.select_all_occurrences"), SelectAllOccurrences),
            Entry::action(t("command.find_in_all_tabs"), FindInAllTabs),
            Entry::action(t("command.go_to_line"), GoToLine),
            Entry::action(t("command.switch_tab"), SwitchTab),
            Entry::Separator,
            Entry::action(t("command.palette"), CommandPalette),
        ];

        let theme = self.settings.theme;
        let preview = self.preview_mode();
        let mut view = vec![
            Entry::submenu(
                t("menu.preview"),
                [
                    (PreviewMode::Edit, "command.preview_edit"),
                    (PreviewMode::Split, "command.preview_split"),
                    (PreviewMode::Preview, "command.preview_only"),
                ]
                .into_iter()
                .map(|(mode, key)| Entry::check(t(key), preview == mode, SetPreview { mode }))
                .chain([
                    Entry::Separator,
                    Entry::action(t("command.cycle_preview"), CyclePreview),
                ])
                .collect(),
            ),
            Entry::action(t("command.change_language"), ChangeLanguage),
            Entry::check(t("command.toggle_mini"), self.mini.is_some(), ToggleMini),
            Entry::Separator,
            Entry::check(
                t("command.toggle_menu_bar"),
                self.settings.show_menu_bar,
                ToggleMenuBar,
            ),
            Entry::check(
                t("command.toggle_toolbar"),
                self.settings.show_toolbar,
                ToggleToolbar,
            ),
            Entry::check(
                t("command.toggle_status_bar"),
                self.settings.show_status_bar,
                ToggleStatusBar,
            ),
            Entry::Separator,
            Entry::check(
                t("command.toggle_soft_wrap"),
                self.settings.soft_wrap,
                ToggleSoftWrap,
            ),
            Entry::check(
                t("command.toggle_whitespace"),
                self.settings.show_whitespace,
                ToggleWhitespace,
            ),
            Entry::check(
                t("command.toggle_line_breaks"),
                self.settings.show_line_breaks,
                ToggleLineBreaks,
            ),
            Entry::Separator,
            Entry::action(t("command.zoom_in"), ZoomIn),
            Entry::action(t("command.zoom_out"), ZoomOut),
            Entry::action(t("command.zoom_reset"), ZoomReset),
            Entry::Separator,
            Entry::submenu(
                t("menu.theme"),
                [
                    (ThemeSetting::System, "theme.system"),
                    (ThemeSetting::Light, "theme.light"),
                    (ThemeSetting::Dark, "theme.dark"),
                ]
                .into_iter()
                .map(|(value, key)| Entry::check(t(key), theme == value, SetTheme { theme: value }))
                .collect(),
            ),
            Entry::action(t("command.cycle_theme"), CycleTheme),
        ];
        // macOS 用系统菜单栏，没有可折叠的菜单栏。
        if MACOS {
            view.retain(|entry| {
                !matches!(entry, Entry::Action { action, .. } if action.partial_eq(&ToggleMenuBar))
            });
        }

        let mut tools = vec![Entry::action(t("command.compare"), CompareTabs)];
        for (category, group) in self.arranged_ops() {
            let ops: Vec<Entry> = group
                .iter()
                .filter(|op| self.settings.tools.in_menu(op.id()))
                .map(|op| Entry::action(t(op.label_key()), RunTextOp { id: op.id() }))
                .collect();
            if ops.is_empty() {
                continue;
            }
            if tools.len() == 1 {
                tools.push(Entry::Separator);
            }
            tools.push(Entry::submenu(t(category.label_key()), ops));
        }

        let mut help = vec![Entry::action(t("command.open_data_dir"), OpenDataDir)];
        if !MACOS {
            help.extend([Entry::Separator, Entry::action(t("command.about"), About)]);
        }

        if !MACOS {
            return vec![
                menu("menu.file", file),
                menu("menu.edit", edit),
                menu("menu.view", view),
                menu("menu.tools", tools),
                menu("menu.help", help),
            ];
        }

        // macOS 的第一个菜单是应用菜单，系统用应用名作标题。
        let app = vec![
            Entry::action(t("command.about"), About),
            Entry::Separator,
            Entry::action(t("menu.settings"), OpenSettings),
            Entry::Separator,
            Entry::Services {
                label: t("menu.services").into(),
            },
            Entry::Separator,
            Entry::action(t("command.hide_app"), HideApp),
            Entry::action(t("command.hide_others"), HideOtherApps),
            Entry::action(t("command.show_all"), ShowAllApps),
            Entry::Separator,
            Entry::action(t("command.quit_app"), Quit),
        ];
        let window = vec![
            Entry::action(t("command.minimize"), MinimizeWindow),
            Entry::action(t("command.zoom"), ZoomWindow),
        ];
        vec![
            MenuSpec {
                label: t("app.name").into(),
                entries: Rc::new(app),
            },
            menu("menu.file", file),
            menu("menu.edit", edit),
            menu("menu.view", view),
            menu("menu.tools", tools),
            menu("menu.window", window),
            menu("menu.help", help),
        ]
    }

    /// 当前标签是文件、且没有被设置页或历史页盖住：「与磁盘文件对比」与「从磁盘重新载入」才有意义。
    fn disk_actions_available(&self) -> bool {
        !self.page_open()
            && self
                .session
                .active
                .and_then(|id| self.tab(id))
                .is_some_and(|tab| tab.file_path().is_some())
    }

    /// 可用状态变了才重装菜单。
    pub(super) fn sync_disk_menu(&mut self, cx: &mut Context<Self>) {
        if self.disk_menu_enabled != self.disk_actions_available() {
            self.refresh_menus(cx);
        }
    }

    /// 菜单内容随设置与会话变化，变化后重新安装。
    pub(super) fn refresh_menus(&mut self, cx: &mut Context<Self>) {
        self.disk_menu_enabled = self.disk_actions_available();
        let specs = self.menu_specs();
        install(&specs, cx);
        self.menu_bar.update(cx, |bar, cx| bar.reload(cx));
    }
}

/// 算子是否只能处理选区：没有选区时右键菜单里置灰。
pub(super) fn requires_selection(scope: OpScope) -> bool {
    scope == OpScope::Selection
}
