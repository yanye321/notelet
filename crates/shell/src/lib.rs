//! gpui-kit 适配层：编辑器（Editor）与 Markdown 预览（TextView）只经这里使用。
//! `app` 可以直接用 gpui-kit 的窗口、菜单等通用组件。
//!
//! 依赖方向只能是 `app → shell → core`。
//!
//! TODO(M3)：`mdview`，Markdown 预览，按需创建、切回编辑即释放。

mod editor;

// gpui-kit 的测试宏通过 `gpui::` 路径引用框架。
#[cfg(test)]
extern crate gpui_kit as gpui;

pub use editor::{Edit, EditorOptions, MenuGroup, MenuItem, TextEditor, TextEditorEvent};
