//! 工具栏：按设置里的 `toolbar` 列表排出按钮，可以放命令、文本算子与分隔线。
//!
//! 每个按钮有一个写进 `settings.json` 的 id：命令用下面 [`COMMAND_TOOLS`] 里的 id，算子用 `op:` 加
//! 算子 id，分隔线是 `|`。认不出的 id（如以后删掉的算子）直接跳过，不报错。命令面板按钮固定在最右边，
//! 不在列表里，这样工具栏清空了也还能打开命令面板。

use gpui_kit::Action;
use gpui_kit::assets::IconName as Lucide;
use notelet_core::settings::{Settings, TOOLBAR_SEPARATOR};
use notelet_core::textops::{OpCategory, TextOp};
use notelet_shell::actions::{Redo, Replace, Search, Undo};

use super::{
    CompareTabs, CyclePreview, FindInAllTabs, GoToLine, NewTab, OpenFavorites, OpenFile,
    OpenHistory, OpenSettings, RunTextOp, SaveFile, SaveFileAs, ToggleMini, ToggleSoftWrap,
    ToggleWhitespace, ZoomIn, ZoomOut,
};

/// 算子按钮的 id 前缀。
pub(super) const OP_PREFIX: &str = "op:";

/// 工具栏上的一个按钮。
pub(super) struct Tool {
    pub(super) id: String,
    pub(super) icon: Lucide,
    /// 提示与设置页里显示的名称的词条键。
    pub(super) label_key: &'static str,
    pub(super) action: Box<dyn Action>,
    /// 开关类按钮的当前状态，如自动换行；按下时按钮高亮。
    pub(super) toggled: Option<fn(&Settings) -> bool>,
}

/// 一个命令按钮的定义。
struct CommandTool {
    id: &'static str,
    icon: Lucide,
    label_key: &'static str,
    action: fn() -> Box<dyn Action>,
    toggled: Option<fn(&Settings) -> bool>,
}

macro_rules! tool {
    ($id:literal, $icon:ident, $label:literal, $action:expr) => {
        CommandTool {
            id: $id,
            icon: Lucide::$icon,
            label_key: $label,
            action: || Box::new($action),
            toggled: None,
        }
    };
    ($id:literal, $icon:ident, $label:literal, $action:expr, $toggled:expr) => {
        CommandTool {
            id: $id,
            icon: Lucide::$icon,
            label_key: $label,
            action: || Box::new($action),
            toggled: Some($toggled),
        }
    };
}

/// 可以放上工具栏的命令，顺序即设置页「添加」菜单里的顺序。id 发布后不再改。
static COMMAND_TOOLS: &[CommandTool] = &[
    tool!("new_tab", FilePlus, "command.new_tab", NewTab),
    tool!("open_file", FolderOpen, "command.open_file", OpenFile),
    tool!("save", Save, "command.save", SaveFile),
    tool!("save_as", SaveAll, "command.save_as", SaveFileAs),
    tool!("undo", Undo2, "command.undo", Undo),
    tool!("redo", Redo2, "command.redo", Redo),
    tool!("find", Search, "command.find", Search),
    tool!("replace", Replace, "command.replace", Replace),
    tool!(
        "find_in_all_tabs",
        TextSearch,
        "command.find_in_all_tabs",
        FindInAllTabs
    ),
    tool!(
        "go_to_line",
        ArrowDownToLine,
        "command.go_to_line",
        GoToLine
    ),
    tool!("compare", FileDiff, "command.compare", CompareTabs),
    tool!(
        "toggle_soft_wrap",
        TextWrap,
        "command.toggle_soft_wrap",
        ToggleSoftWrap,
        |s| s.soft_wrap
    ),
    tool!(
        "toggle_whitespace",
        Pilcrow,
        "command.toggle_whitespace",
        ToggleWhitespace,
        |s| s.show_whitespace
    ),
    tool!(
        "cycle_preview",
        BookOpen,
        "command.cycle_preview",
        CyclePreview
    ),
    tool!("history", Clock, "command.history", OpenHistory),
    tool!(
        "open_favorites",
        Star,
        "command.open_favorites",
        OpenFavorites
    ),
    tool!(
        "toggle_mini",
        PictureInPicture2,
        "command.toggle_mini",
        ToggleMini
    ),
    tool!("zoom_in", ZoomIn, "command.zoom_in", ZoomIn),
    tool!("zoom_out", ZoomOut, "command.zoom_out", ZoomOut),
    tool!("settings", Settings, "command.settings", OpenSettings),
];

/// 算子按钮的图标：JSON 格式化用花括号，其余按分类。同一分类的算子图标相同，靠提示区分。
fn op_icon(op: &dyn TextOp) -> Lucide {
    match op.category() {
        OpCategory::Json => Lucide::Braces,
        OpCategory::Encode => Lucide::Binary,
        OpCategory::Time => Lucide::CalendarClock,
        OpCategory::Lines => Lucide::ListOrdered,
        OpCategory::Case => Lucide::CaseSensitive,
        OpCategory::Generate => Lucide::Sparkles,
    }
}

fn command_tool(tool: &CommandTool) -> Tool {
    Tool {
        id: tool.id.to_string(),
        icon: tool.icon,
        label_key: tool.label_key,
        action: (tool.action)(),
        toggled: tool.toggled,
    }
}

fn op_tool(op: &dyn TextOp) -> Tool {
    Tool {
        id: format!("{OP_PREFIX}{}", op.id()),
        icon: op_icon(op),
        label_key: op.label_key(),
        action: Box::new(RunTextOp { id: op.id() }),
        toggled: None,
    }
}

/// 按 id 找按钮；认不出时为 `None`。分隔线不是按钮，也返回 `None`。
pub(super) fn tool(id: &str, ops: &[Box<dyn TextOp>]) -> Option<Tool> {
    if let Some(op_id) = id.strip_prefix(OP_PREFIX) {
        return ops
            .iter()
            .find(|op| op.id() == op_id)
            .map(|op| op_tool(op.as_ref()));
    }
    COMMAND_TOOLS
        .iter()
        .find(|tool| tool.id == id)
        .map(command_tool)
}

/// 工具栏上的一项：按钮或分隔线。
pub(super) enum Slot {
    Tool(Tool),
    Separator,
}

/// 按设置排出工具栏：跳过认不出的 id，去掉开头、结尾与连续的分隔线。
pub(super) fn slots(ids: &[String], ops: &[Box<dyn TextOp>]) -> Vec<Slot> {
    let mut slots: Vec<Slot> = Vec::new();
    for id in ids {
        if id == TOOLBAR_SEPARATOR {
            if matches!(slots.last(), Some(Slot::Tool(_))) {
                slots.push(Slot::Separator);
            }
            continue;
        }
        if let Some(tool) = tool(id, ops) {
            slots.push(Slot::Tool(tool));
        }
    }
    if matches!(slots.last(), Some(Slot::Separator)) {
        slots.pop();
    }
    slots
}

/// 设置页「添加」菜单：命令一组，算子按分类各一组。返回（分组的词条键，按钮）。
pub(super) fn catalog(ops: &[Box<dyn TextOp>]) -> Vec<(&'static str, Vec<Tool>)> {
    let mut groups = vec![(
        "settings.toolbar_commands",
        COMMAND_TOOLS.iter().map(command_tool).collect(),
    )];
    for category in OpCategory::ALL {
        let tools: Vec<Tool> = ops
            .iter()
            .filter(|op| op.category() == category)
            .map(|op| op_tool(op.as_ref()))
            .collect();
        if !tools.is_empty() {
            groups.push((category.label_key(), tools));
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{COMMAND_TOOLS, Slot, catalog, slots, tool};
    use notelet_core::i18n;
    use notelet_core::settings::Settings;
    use notelet_core::textops::registry;

    #[test]
    fn the_default_toolbar_is_made_of_known_tools() {
        let ops = registry();
        let settings = Settings::default();
        for id in &settings.toolbar {
            assert!(
                id == "|" || tool(id, &ops).is_some(),
                "unknown default tool {id}"
            );
        }
    }

    #[test]
    fn unknown_ids_and_stray_separators_are_dropped() {
        let ops = registry();
        let ids: Vec<String> = ["|", "save", "|", "|", "no_such_tool", "op:gone", "|"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let slots = slots(&ids, &ops);
        assert_eq!(slots.len(), 1);
        assert!(matches!(&slots[0], Slot::Tool(tool) if tool.id == "save"));
    }

    #[test]
    fn every_op_can_be_put_on_the_toolbar() {
        let ops = registry();
        let listed: usize = catalog(&ops)
            .iter()
            .skip(1)
            .map(|(_, tools)| tools.len())
            .sum();
        assert_eq!(listed, ops.len());
        assert!(tool("op:base64_decode", &ops).is_some());
    }

    #[test]
    fn tool_ids_are_unique_and_labels_exist_in_both_locales() {
        let mut ids: Vec<_> = COMMAND_TOOLS.iter().map(|tool| tool.id).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count, "duplicate tool id");

        for tool in COMMAND_TOOLS {
            for locale in ["zh-CN", "en-US"] {
                assert_ne!(
                    i18n::t(locale, tool.label_key),
                    tool.label_key,
                    "{locale} {}",
                    tool.id
                );
            }
        }
    }
}
