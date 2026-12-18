//! 命令面板：按分类列出所有文本处理算子和常用命令，输入即过滤。
//! 也用同样的面板选择要对比的标签。
//!
//! 面板在对话框里，焦点不在主视图内，所以条目不挂 Action，而是在 `on_confirm` 里关闭对话框、
//! 把焦点还给编辑器后直接调用对应的方法。

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, Sizable as _, WindowExt as _};
use gpui_kit::{AppContext as _, Context, Entity, ParentElement as _, Styled as _, Window, px};
use notelet_core::textops::OpCategory;
use uuid::Uuid;

use super::{
    CloseTab, CommandPalette, CompareTabs, NewTab, OpenFile, OpenSettings, ReopenClosedTab,
    RunTextOp, SaveFile, SaveFileAs, Workbench,
};

/// 面板条目对应的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Op(&'static str),
    NewTab,
    CloseTab,
    ReopenTab,
    OpenFile,
    Save,
    SaveAs,
    Settings,
    Compare,
    CompareWith(Uuid),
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

        let commands = [
            ("command.new_tab", Target::NewTab),
            ("command.open_file", Target::OpenFile),
            ("command.save", Target::Save),
            ("command.save_as", Target::SaveAs),
            ("command.close_tab", Target::CloseTab),
            ("command.reopen_tab", Target::ReopenTab),
            ("command.compare", Target::Compare),
            ("command.settings", Target::Settings),
        ];
        groups.push(
            CommandGroup::new()
                .label(self.t("menu.group_commands"))
                .items(
                    commands
                        .iter()
                        .map(|(key, _)| CommandItem::new().label(self.t(key))),
                ),
        );
        targets.push(commands.iter().map(|(_, target)| *target).collect());

        for category in OpCategory::ALL {
            let ops: Vec<_> = self
                .ops
                .iter()
                .filter(|op| op.category() == category)
                .collect();
            if ops.is_empty() {
                continue;
            }
            groups.push(
                CommandGroup::new()
                    .label(self.t(category.label_key()))
                    .items(ops.iter().map(|op| {
                        // 算子 id 是英文，加进关键词后中文界面下也能用英文搜索。
                        CommandItem::new()
                            .label(self.t(op.label_key()))
                            .keywords([op.id().replace('_', " ")])
                    })),
            );
            targets.push(ops.iter().map(|op| Target::Op(op.id())).collect());
        }

        let state = self.palette_state(false, window, cx);
        let placeholder = self.t("menu.palette_placeholder");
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
                                .copied()
                            else {
                                return;
                            };
                            window.close_dialog(cx);
                            workbench
                                .update(cx, |this, cx| {
                                    this.focus_editor(window, cx);
                                    this.run_target(target, window, cx);
                                })
                                .ok();
                        });
                    for group in groups.iter() {
                        command = command.group(group.clone());
                    }
                    content.child(command)
                })
        });
        state.update(cx, |state, cx| state.focus(window, cx));
    }

    fn run_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Target::Op(id) => self.run_op(&RunTextOp { id }, window, cx),
            Target::NewTab => self.on_new_tab(&NewTab, window, cx),
            Target::CloseTab => self.on_close_tab(&CloseTab, window, cx),
            Target::ReopenTab => self.on_reopen_closed(&ReopenClosedTab, window, cx),
            Target::OpenFile => self.on_open_file(&OpenFile, window, cx),
            Target::Save => self.on_save(&SaveFile, window, cx),
            Target::SaveAs => self.on_save_as(&SaveFileAs, window, cx),
            Target::Settings => self.on_open_settings(&OpenSettings, window, cx),
            Target::Compare => self.on_compare_tabs(&CompareTabs, window, cx),
            Target::CompareWith(id) => self.compare_with(id, window, cx),
        }
    }
}
