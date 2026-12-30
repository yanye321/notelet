//! 快捷键：可改键的命令表，以及按设置里的改动重建键位表。
//!
//! gpui 的键位表只能整体清空，不能删掉单条绑定。所以第一次安装时先把 gpui-kit 自己注册的绑定存一份，
//! 之后每次重建都是：清空 → 放回 gpui-kit 的绑定（去掉被用户改过的命令）→ 放上本应用的绑定。
//! 后注册的绑定优先，本应用的绑定放在最后。

use std::rc::Rc;

use gpui_kit::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke};
use notelet_core::settings::Settings;
use notelet_shell::EDITOR_KEY_CONTEXT as EDITOR;
use notelet_shell::actions::{
    CopyLineDown, CopyLineUp, DeleteLine, InsertLineAbove, InsertLineBelow, JoinLines,
    JumpToBracket, MoveLineDown, MoveLineUp, Redo, Replace, Search, SelectAllOccurrences,
    SelectLine, SelectNextOccurrence, ToggleLineComment, Undo,
};
use notelet_shell::binding_label;

use crate::workbench::{
    CloseTab, CommandPalette, CyclePreview, FIND_KEY_CONTEXT, FindInAllTabs, GoToLine, NewTab,
    NextTab, OpenFile, OpenHistory, OpenSettings, PreviousTab, ReopenClosedTab, SaveFile,
    SaveFileAs, SelectAllMatches, SwitchTab, ToggleMini, ZoomIn, ZoomOut, ZoomReset,
};

/// 加上平台主修饰键的快捷键字符串：macOS 上是 ⌘，Windows 上是 Ctrl。
#[cfg(target_os = "macos")]
macro_rules! primary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! primary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

/// gpui-kit 输入框的键位上下文，撤销、查找等命令的默认快捷键绑在这里。
const INPUT: &str = "Input";

/// 一个可以改快捷键的命令。
pub struct Command {
    /// 写进 `settings.json` 的 id，发布后不再改。
    pub id: &'static str,
    /// 设置页显示的名称。
    pub label_key: &'static str,
    /// 默认快捷键。`None` 表示默认快捷键由 gpui-kit 注册，本应用不重复绑定。
    defaults: Option<&'static [&'static str]>,
    /// 改过的快捷键绑在哪个键位上下文里。
    context: Option<&'static str>,
    action: fn() -> Box<dyn Action>,
}

impl Command {
    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }
}

macro_rules! command {
    ($id:literal, $label:literal, $action:expr, $context:expr, $defaults:expr) => {
        Command {
            id: $id,
            label_key: $label,
            defaults: $defaults,
            context: $context,
            action: || Box::new($action),
        }
    };
}

/// 设置页列出的命令，也是本应用自己注册的全部快捷键。
pub static COMMANDS: &[Command] = &[
    command!(
        "new_tab",
        "command.new_tab",
        NewTab,
        None,
        Some(&[primary!("t")])
    ),
    command!(
        "close_tab",
        "command.close_tab",
        CloseTab,
        None,
        Some(&[primary!("w")])
    ),
    command!(
        "reopen_tab",
        "command.reopen_tab",
        ReopenClosedTab,
        None,
        Some(&[primary!("shift-t")])
    ),
    command!(
        "next_tab",
        "command.next_tab",
        NextTab,
        None,
        Some(&["ctrl-tab"])
    ),
    command!(
        "previous_tab",
        "command.previous_tab",
        PreviousTab,
        None,
        Some(&["ctrl-shift-tab"])
    ),
    command!(
        "open_file",
        "command.open_file",
        OpenFile,
        None,
        Some(&[primary!("o")])
    ),
    command!(
        "save",
        "command.save",
        SaveFile,
        None,
        Some(&[primary!("s")])
    ),
    command!(
        "save_as",
        "command.save_as",
        SaveFileAs,
        None,
        Some(&[primary!("shift-s")])
    ),
    command!(
        "palette",
        "command.palette",
        CommandPalette,
        None,
        Some(&[primary!("shift-p"), "f1"])
    ),
    command!(
        "cycle_preview",
        "command.cycle_preview",
        CyclePreview,
        None,
        Some(&[primary!("shift-v")])
    ),
    command!(
        "toggle_mini",
        "command.toggle_mini",
        ToggleMini,
        None,
        Some(&[primary!("shift-m")])
    ),
    command!(
        "settings",
        "command.settings",
        OpenSettings,
        None,
        Some(&[primary!(",")])
    ),
    // 不设默认快捷键：Ctrl+H 是替换。
    command!("history", "command.history", OpenHistory, None, None),
    // `+` 在主键盘上要按 Shift，所以 `=` 也算放大，和浏览器、VS Code 一致。
    command!(
        "zoom_in",
        "command.zoom_in",
        ZoomIn,
        None,
        Some(&[primary!("="), primary!("+")])
    ),
    command!(
        "zoom_out",
        "command.zoom_out",
        ZoomOut,
        None,
        Some(&[primary!("-")])
    ),
    command!(
        "zoom_reset",
        "command.zoom_reset",
        ZoomReset,
        None,
        Some(&[primary!("0")])
    ),
    command!("undo", "command.undo", Undo, Some(INPUT), None),
    command!("redo", "command.redo", Redo, Some(INPUT), None),
    command!("find", "command.find", Search, Some(INPUT), None),
    command!("replace", "command.replace", Replace, Some(INPUT), None),
    // 与 VS Code 的「转到文件」同键：按标题或路径搜标签并切过去。
    command!(
        "switch_tab",
        "command.switch_tab",
        SwitchTab,
        None,
        Some(&[primary!("p")])
    ),
    // 与 VS Code 默认键位一致；macOS 上 VS Code 的「转到行」也是 Ctrl+G。
    command!(
        "go_to_line",
        "command.go_to_line",
        GoToLine,
        None,
        Some(&["ctrl-g"])
    ),
    // 与 VS Code 的「在文件中查找」同键；这里搜的是所有已打开的标签。
    command!(
        "find_in_all_tabs",
        "command.find_in_all_tabs",
        FindInAllTabs,
        None,
        Some(&[primary!("shift-f")])
    ),
    // 与 VS Code、Zed 一致：查找栏里按 Alt+Enter 把全部匹配变成多个选区。
    command!(
        "select_all_matches",
        "command.select_all_matches",
        SelectAllMatches,
        Some(FIND_KEY_CONTEXT),
        Some(&["alt-enter"])
    ),
    command!(
        "toggle_comment",
        "command.toggle_comment",
        ToggleLineComment,
        Some(EDITOR),
        Some(&[primary!("/")])
    ),
    command!(
        "move_line_up",
        "command.move_line_up",
        MoveLineUp,
        Some(EDITOR),
        Some(&["alt-up"])
    ),
    command!(
        "move_line_down",
        "command.move_line_down",
        MoveLineDown,
        Some(EDITOR),
        Some(&["alt-down"])
    ),
    // gpui-kit 把这两个键绑成「在上方 / 下方添加光标」；VS Code 用 Ctrl+Alt+↑/↓ 加光标，编辑器也支持。
    command!(
        "copy_line_up",
        "command.copy_line_up",
        CopyLineUp,
        Some(EDITOR),
        Some(&["shift-alt-up"])
    ),
    command!(
        "copy_line_down",
        "command.copy_line_down",
        CopyLineDown,
        Some(EDITOR),
        Some(&["shift-alt-down"])
    ),
    command!(
        "delete_line",
        "command.delete_line",
        DeleteLine,
        Some(EDITOR),
        Some(&[primary!("shift-k")])
    ),
    command!(
        "join_lines",
        "command.join_lines",
        JoinLines,
        Some(EDITOR),
        Some(&[primary!("j")])
    ),
    // VS Code 的 Ctrl+Enter / Ctrl+Shift+Enter。
    command!(
        "insert_line_below",
        "command.insert_line_below",
        InsertLineBelow,
        Some(EDITOR),
        Some(&[primary!("enter")])
    ),
    command!(
        "insert_line_above",
        "command.insert_line_above",
        InsertLineAbove,
        Some(EDITOR),
        Some(&[primary!("shift-enter")])
    ),
    command!(
        "select_line",
        "command.select_line",
        SelectLine,
        Some(EDITOR),
        Some(&[primary!("l")])
    ),
    command!(
        "jump_to_bracket",
        "command.jump_to_bracket",
        JumpToBracket,
        Some(EDITOR),
        Some(&[primary!("shift-\\")])
    ),
    command!(
        "select_next_occurrence",
        "command.select_next_occurrence",
        SelectNextOccurrence,
        Some(EDITOR),
        Some(&[primary!("d")])
    ),
    command!(
        "select_all_occurrences",
        "command.select_all_occurrences",
        SelectAllOccurrences,
        Some(EDITOR),
        Some(&[primary!("shift-l")])
    ),
];

/// 第一次安装前 gpui-kit 注册的绑定。
struct BaseBindings(Rc<Vec<KeyBinding>>);

impl Global for BaseBindings {}

/// 按设置重建键位表。返回写法无效、已改用默认值的命令 id。
pub fn install(settings: &Settings, cx: &mut App) -> Vec<String> {
    let base = base_bindings(cx);
    let mut invalid: Vec<String> = settings
        .shortcuts
        .keys()
        .filter(|id| command(id).is_none())
        .cloned()
        .collect();

    let mut ours = Vec::new();
    let mut overridden: Vec<&Command> = Vec::new();
    for command in COMMANDS {
        let Some(keys) = settings.shortcuts.get(command.id) else {
            ours.extend(default_bindings(command, cx));
            continue;
        };
        match custom_bindings(command, keys, cx) {
            Some(bindings) => {
                overridden.push(command);
                ours.extend(bindings);
            }
            None => {
                invalid.push(command.id.to_string());
                ours.extend(default_bindings(command, cx));
            }
        }
    }

    let kept: Vec<KeyBinding> = base
        .iter()
        .filter(|binding| {
            !overridden
                .iter()
                .any(|command| command.action().partial_eq(binding.action()))
        })
        .cloned()
        .collect();
    cx.clear_key_bindings();
    cx.bind_keys(kept);
    cx.bind_keys(system_bindings(cx));
    cx.bind_keys(ours);
    invalid
}

/// macOS 应用菜单与「窗口」菜单的系统快捷键。不进可改键的命令表，设置页不列出；用户给别的命令绑了同一个键时，
/// 用户的绑定在后，优先生效。
#[cfg(target_os = "macos")]
fn system_bindings(cx: &App) -> Vec<KeyBinding> {
    use crate::workbench::{HideApp, HideOtherApps, MinimizeWindow, Quit};

    let bindings: [(&str, Box<dyn Action>); 4] = [
        ("cmd-q", Box::new(Quit)),
        ("cmd-h", Box::new(HideApp)),
        ("alt-cmd-h", Box::new(HideOtherApps)),
        ("cmd-m", Box::new(MinimizeWindow)),
    ];
    bindings
        .into_iter()
        .filter_map(
            |(keys, action)| match KeyBinding::load(keys, action, None, false, None, cx) {
                Ok(binding) => Some(binding),
                Err(error) => {
                    log::warn!("system shortcut {keys:?}: {error}");
                    None
                }
            },
        )
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn system_bindings(_: &App) -> Vec<KeyBinding> {
    Vec::new()
}

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

/// 命令的默认快捷键文字，如 `Ctrl+Shift+P / F1`；没有默认快捷键时为 `None`。
pub fn default_text(command: &Command, cx: &mut App) -> Option<String> {
    let bindings = match command.defaults {
        Some(_) => default_bindings(command, cx),
        None => base_bindings(cx)
            .iter()
            .filter(|binding| command.action().partial_eq(binding.action()))
            .cloned()
            .collect(),
    };
    join_labels(bindings.iter())
}

/// 把录到的按键写成设置里的形式，如 `ctrl-shift-n`。
pub fn keystroke_setting(keystroke: &Keystroke, cx: &App) -> String {
    keystroke.unparse(cx.platform_info().os)
}

/// 设置里的按键和默认快捷键是否一样（默认只有这一个按键时才可能一样）。
pub fn is_default(command: &Command, keys: &str, cx: &mut App) -> bool {
    let Some(custom) = custom_bindings(command, keys, cx) else {
        return false;
    };
    let custom = join_labels(custom.iter());
    custom.is_some() && custom == default_text(command, cx)
}

/// 录制快捷键时能不能接受这个按键：要带 Ctrl、Alt 或 ⌘，功能键可以单独用。
/// 不带修饰键（或只带 Shift）的字母会挡住打字。
pub fn acceptable(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return true;
    }

    let key = keystroke.key.as_str();
    key.len() >= 2 && key.starts_with('f') && key[1..].chars().all(|c| c.is_ascii_digit())
}

fn base_bindings(cx: &mut App) -> Rc<Vec<KeyBinding>> {
    if let Some(base) = cx.try_global::<BaseBindings>() {
        return base.0.clone();
    }

    let base = Rc::new(cx.key_bindings().borrow().bindings().cloned().collect());
    cx.set_global(BaseBindings(Rc::clone(&base)));
    base
}

fn default_bindings(command: &Command, cx: &App) -> Vec<KeyBinding> {
    command
        .defaults
        .unwrap_or_default()
        .iter()
        .filter_map(|keys| load(command, keys, cx))
        .collect()
}

/// 解析设置里的一项；写法无效时为 `None`。空字符串表示不绑定，得到空列表。
fn custom_bindings(command: &Command, keys: &str, cx: &App) -> Option<Vec<KeyBinding>> {
    let keys = keys.trim();
    if keys.is_empty() {
        return Some(Vec::new());
    }
    load(command, keys, cx).map(|binding| vec![binding])
}

fn load(command: &Command, keys: &str, cx: &App) -> Option<KeyBinding> {
    let context = match command.context {
        Some(context) => match KeyBindingContextPredicate::parse(context) {
            Ok(predicate) => Some(Rc::new(predicate)),
            Err(error) => {
                log::warn!("parsing key context {context}: {error}");
                return None;
            }
        },
        None => None,
    };

    match KeyBinding::load(keys, command.action(), context, false, None, cx) {
        Ok(binding) => Some(binding),
        Err(error) => {
            log::warn!("shortcut {keys:?} for {}: {error}", command.id);
            None
        }
    }
}

fn join_labels<'a>(bindings: impl Iterator<Item = &'a KeyBinding>) -> Option<String> {
    let mut labels: Vec<String> = Vec::new();
    for binding in bindings {
        let label = binding_label(binding);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    (!labels.is_empty()).then(|| labels.join(" / "))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{COMMANDS, acceptable};
    use gpui_kit::Keystroke;

    #[test]
    fn command_ids_are_unique_and_labelled_in_both_locales() {
        let mut ids = HashSet::new();
        for command in COMMANDS {
            assert!(ids.insert(command.id), "重复的命令 id：{}", command.id);
            for locale in ["zh-CN", "en-US"] {
                let label = notelet_core::i18n::t(locale, command.label_key);
                assert_ne!(
                    label, command.label_key,
                    "{locale} 缺少 {}",
                    command.label_key
                );
            }
        }
    }

    #[test]
    fn recorded_keys_need_a_modifier_unless_they_are_function_keys() {
        let parse = |source| Keystroke::parse(source).expect("keystroke");
        assert!(acceptable(&parse("ctrl-n")));
        assert!(acceptable(&parse("alt-1")));
        assert!(acceptable(&parse("f5")));
        assert!(!acceptable(&parse("a")));
        assert!(!acceptable(&parse("shift-a")));
        assert!(!acceptable(&parse("f")));
        assert!(!acceptable(&parse("enter")));
    }
}
