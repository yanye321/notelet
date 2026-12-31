//! 命令面板：按分类列出常用命令、视图开关和所有文本处理算子，输入即过滤。
//! 也用同样的面板选择要对比的标签。
//!
//! 面板在对话框里，焦点不在主视图内。确认后先关闭对话框、把焦点还给编辑器，再派发条目的 Action，
//! 和菜单、快捷键走同一条路径。

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, Sizable as _, WindowExt as _};
use gpui_kit::{
    Action, AppContext as _, Context, Entity, ParentElement as _, Styled as _, Window, px,
};
use notelet_core::i18n;
use notelet_core::session::TabId;
use notelet_shell::actions::{
    CopyLineDown, CopyLineUp, DeleteLine, InsertLineAbove, InsertLineBelow, JoinLines,
    JumpToBracket, MoveLineDown, MoveLineUp, SelectAllOccurrences, SelectLine,
    SelectNextOccurrence, ToggleLineComment,
};

use super::{
    About, ChangeLanguage, CloseOtherTabs, CloseTab, CommandPalette, CompareTabs, CompareWithDisk,
    CyclePreview, CycleTheme, FindInAllTabs, GoToLine, NewTab, OpenDataDir, OpenFavorites,
    OpenFile, OpenHistory, OpenSettings, ReloadFromDisk, RenameTab, ReopenClosedTab, RunTextOp,
    SaveFile, SaveFileAs, SetLanguage, SwitchTab, ToggleLineBreaks, ToggleMenuBar, ToggleMini,
    ToggleSoftWrap, ToggleStatusBar, ToggleToolbar, ToggleWhitespace, Workbench, ZoomIn, ZoomOut,
    ZoomReset,
};

/// 面板条目对应的动作。
enum Target {
    Action(Box<dyn Action>),
    CompareWith(TabId),
    SwitchTo(TabId),
}

fn action(key: &'static str, action: impl Action) -> (&'static str, Target) {
    (key, Target::Action(Box::new(action)))
}

/// 面板宽度。
const PALETTE_WIDTH: f32 = 560.;

impl Workbench {
    pub(super) fn on_command_palette(
        &mut self,
        _: &CommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut groups = Vec::new();
        let mut targets = Vec::new();

        let mut sections = [
            (
                "menu.group_commands",
                vec![
                    action("command.new_tab", NewTab),
                    action("command.open_file", OpenFile),
                    action("command.save", SaveFile),
                    action("command.save_as", SaveFileAs),
                    action("command.rename_tab", RenameTab),
                    action("command.close_tab", CloseTab),
                    action("command.close_other_tabs", CloseOtherTabs),
                    action("command.reopen_tab", ReopenClosedTab),
                    action("command.history", OpenHistory),
                    action("command.open_favorites", OpenFavorites),
                    action("command.switch_tab", SwitchTab),
                    action("command.compare", CompareTabs),
                    action("command.compare_with_disk", CompareWithDisk),
                    action("command.reload_from_disk", ReloadFromDisk),
                    action("command.settings", OpenSettings),
                    action("command.open_data_dir", OpenDataDir),
                    action("command.about", About),
                ],
            ),
            (
                "menu.edit",
                vec![
                    action("command.toggle_comment", ToggleLineComment),
                    action("command.move_line_up", MoveLineUp),
                    action("command.move_line_down", MoveLineDown),
                    action("command.copy_line_up", CopyLineUp),
                    action("command.copy_line_down", CopyLineDown),
                    action("command.delete_line", DeleteLine),
                    action("command.join_lines", JoinLines),
                    action("command.insert_line_below", InsertLineBelow),
                    action("command.insert_line_above", InsertLineAbove),
                    action("command.select_line", SelectLine),
                    action("command.jump_to_bracket", JumpToBracket),
                    action("command.select_next_occurrence", SelectNextOccurrence),
                    action("command.select_all_occurrences", SelectAllOccurrences),
                    action("command.find_in_all_tabs", FindInAllTabs),
                    action("command.go_to_line", GoToLine),
                ],
            ),
            (
                "menu.view",
                vec![
                    action("command.cycle_preview", CyclePreview),
                    action("command.change_language", ChangeLanguage),
                    action("command.toggle_mini", ToggleMini),
                    action("command.zoom_in", ZoomIn),
                    action("command.zoom_out", ZoomOut),
                    action("command.zoom_reset", ZoomReset),
                    action("command.toggle_soft_wrap", ToggleSoftWrap),
                    action("command.toggle_whitespace", ToggleWhitespace),
                    action("command.toggle_line_breaks", ToggleLineBreaks),
                    action("command.cycle_theme", CycleTheme),
                    action("command.toggle_toolbar", ToggleToolbar),
                    action("command.toggle_status_bar", ToggleStatusBar),
                    action("command.toggle_menu_bar", ToggleMenuBar),
                ],
            ),
        ];
        // macOS 用系统菜单栏，没有可折叠的菜单栏。
        if cfg!(target_os = "macos") {
            for (_, commands) in &mut sections {
                commands.retain(|(key, _)| *key != "command.toggle_menu_bar");
            }
        }
        for (label, commands) in sections {
            groups.push(
                CommandGroup::new()
                    .label(self.t(label))
                    .items(commands.iter().map(|(key, target)| {
                        let item = self.command_item(key);
                        match target {
                            Target::Action(action) => item.action(action.boxed_clone()),
                            Target::CompareWith(_) | Target::SwitchTo(_) => item,
                        }
                    })),
            );
            targets.push(commands.into_iter().map(|(_, target)| target).collect());
        }

        for (category, group) in self.arranged_ops() {
            let ops: Vec<_> = group
                .into_iter()
                .filter(|op| self.settings.tools.in_palette(op.id()))
                .collect();
            if ops.is_empty() {
                continue;
            }
            groups.push(
                CommandGroup::new()
                    .label(self.t(category.label_key()))
                    .items(ops.iter().map(|op| {
                        self.command_item(op.label_key())
                            .keywords([op.id().replace('_', " ")])
                    })),
            );
            targets.push(
                ops.iter()
                    .map(|op| Target::Action(Box::new(RunTextOp { id: op.id() })))
                    .collect(),
            );
        }

        let state = self.palette_state(false, window, cx);
        let placeholder = self.t("menu.palette_placeholder");
        self.open_command_dialog(state, groups, targets, placeholder, window, cx);
    }

    /// 快速切换标签：列出所有标签，按标题或文件路径搜索，回车切过去。
    pub(super) fn on_switch_tab(
        &mut self,
        _: &SwitchTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs: Vec<_> = self
            .session
            .tabs
            .iter()
            .map(|tab| {
                (
                    tab.id,
                    self.display_title(tab),
                    tab.file_path()
                        .map(|path| path.display().to_string())
                        .unwrap_or_default(),
                )
            })
            .collect();
        let groups = vec![
            CommandGroup::new().items(tabs.iter().map(|(_, title, path)| {
                CommandItem::new()
                    .label(title.clone())
                    .keywords([path.clone()])
            })),
        ];
        let targets = vec![tabs.iter().map(|(id, ..)| Target::SwitchTo(*id)).collect()];
        let state = self.palette_state(true, window, cx);
        let placeholder = self.t("menu.switch_tab_placeholder");
        self.open_command_dialog(state, groups, targets, placeholder, window, cx);
    }

    pub(super) fn on_compare_tabs(
        &mut self,
        _: &CompareTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.session.active;
        let tabs: Vec<_> = self
            .session
            .tabs
            .iter()
            .filter(|tab| Some(tab.id) != active)
            .map(|tab| (tab.id, self.display_title(tab)))
            .collect();
        if tabs.is_empty() {
            let message = self.t("error.compare_same_tab");
            self.set_status(message, cx);
            return;
        }

        let groups = vec![
            CommandGroup::new().items(
                tabs.iter()
                    .map(|(_, title)| CommandItem::new().label(title.clone())),
            ),
        ];
        let targets = vec![
            tabs.iter()
                .map(|(id, _)| Target::CompareWith(*id))
                .collect(),
        ];
        let state = self.palette_state(true, window, cx);
        let placeholder = self.t("diff.pick_placeholder");
        self.open_command_dialog(state, groups, targets, placeholder, window, cx);
    }

    /// 选择活动标签的语言。
    pub(super) fn on_change_language(
        &mut self,
        _: &ChangeLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let languages = super::preview::LANGUAGES;
        let groups = vec![CommandGroup::new().items(languages.iter().map(|language| {
            self.command_item(&format!("language.{language}"))
                .keywords([*language])
        }))];
        let targets = vec![
            languages
                .iter()
                .map(|language| Target::Action(Box::new(SetLanguage { language })))
                .collect(),
        ];
        let state = self.palette_state(true, window, cx);
        let placeholder = self.t("menu.language_placeholder");
        self.open_command_dialog(state, groups, targets, placeholder, window, cx);
    }

    /// 面板条目：显示当前界面语言的名字，另一种语言的名字作为搜索关键词，中英文都能搜到。
    ///
    /// 条目挂上 Action 是为了显示它的快捷键。确认时 gpui-kit 会先在面板里派发一次这个 Action，
    /// 面板不在主视图里，没人处理；真正执行的是 `on_confirm` 里还回焦点后的那一次。
    fn command_item(&self, key: &str) -> CommandItem {
        let other = if self.locale == "zh-CN" {
            "en-US"
        } else {
            "zh-CN"
        };
        CommandItem::new()
            .label(self.t(key))
            .keywords([i18n::t(other, key)])
    }

    /// 取出（必要时创建）面板状态，并清空上次的输入。
    fn palette_state(
        &mut self,
        tab_picker: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<CommandState> {
        let slot = if tab_picker {
            &mut self.tab_picker
        } else {
            &mut self.palette
        };
        let state = slot
            .get_or_insert_with(|| cx.new(|cx| CommandState::new(window, cx)))
            .clone();
        state.update(cx, |state, cx| state.set_query("", window, cx));
        state
    }

    fn open_command_dialog(
        &mut self,
        state: Entity<CommandState>,
        groups: Vec<CommandGroup>,
        targets: Vec<Vec<Target>>,
        placeholder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = Rc::new(groups);
        let targets = Rc::new(targets);
        let no_results = self.t("menu.no_results");
        let workbench = cx.entity().downgrade();
        let dialog_state = state.clone();

        window.open_dialog(cx, move |dialog, _, _| {
            let state = dialog_state.clone();
            let groups = groups.clone();
            let targets = targets.clone();
            let workbench = workbench.clone();
            let placeholder = placeholder.clone();
            let no_results = no_results.clone();
            dialog
                .close_button(false)
                .p_0()
                .w(px(PALETTE_WIDTH))
                .content(move |content, _, _| {
                    let targets = targets.clone();
                    let workbench = workbench.clone();
                    let no_results = no_results.clone();
                    let mut command = Command::new(&state)
                        .large()
                        .bordered(false)
                        .placeholder(placeholder.clone())
                        .empty(move |_, _, _| gpui_kit::div().p_4().child(no_results.clone()))
                        .on_confirm(move |index: IndexPath, window, cx| {
                            let Some(target) = targets
                                .get(index.section)
                                .and_then(|row| row.get(index.row))
                            else {
                                return;
                            };
                            window.close_dialog(cx);
                            workbench
                                .update(cx, |this, cx| this.focus_content(window, cx))
                                .ok();
                            match target {
                                Target::Action(action) => {
                                    window.dispatch_action(action.boxed_clone(), cx);
                                }
                                Target::SwitchTo(id) => {
                                    let id = *id;
                                    workbench
                                        .update(cx, |this, cx| this.activate(id, window, cx))
                                        .ok();
                                }
                                Target::CompareWith(id) => {
                                    let id = *id;
                                    workbench
                                        .update(cx, |this, cx| this.compare_with(id, window, cx))
                                        .ok();
                                }
                            }
                        });
                    for group in groups.iter() {
                        command = command.group(group.clone());
                    }
                    content.child(command)
                })
        });
        state.update(cx, |state, cx| state.focus(window, cx));
    }
}
