//! gpui-kit 适配层：编辑器（Editor）与 Markdown 预览（TextView）只经这里使用。
//! `app` 可以直接用 gpui-kit 的窗口、菜单等通用组件。
//!
//! 依赖方向只能是 `app → shell → core`。

mod editor;
mod languages;
mod math;
mod mdview;
mod mermaid;
mod netimg;

// gpui-kit 的测试宏通过 `gpui::` 路径引用框架。
#[cfg(test)]
extern crate gpui_kit as gpui;

pub use languages::{register_editing_rules, register_languages};
pub use mdview::{MarkdownPreview, MarkdownPreviewEvent, PreviewMenuLabels};
pub use netimg::NetworkConfig;

pub use editor::{
    CursorInfo, EDITOR_KEY_CONTEXT, Edit, EditMenuLabels, EditorOptions, MenuGroup, MenuItem,
    TextEditor, TextEditorEvent, binding_label,
};

/// 编辑器的动作，供应用菜单与快捷键列表引用。
pub mod actions {
    pub use crate::editor::{
        CopyLineDown, CopyLineUp, DeleteLine, InsertLineAbove, InsertLineBelow, JoinLines,
        JumpToBracket, MoveLineDown, MoveLineUp, SelectAllOccurrences, SelectLine,
        SelectNextOccurrence, ToggleLineComment,
    };
    pub use gpui_kit::component::input::{
        Copy, Cut, Paste, Redo, Replace, Search, SelectAll, Undo,
    };
}
