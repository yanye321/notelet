//! gpui-kit 适配层：编辑器（Editor）与 Markdown 预览（TextView）只经这里使用。
//! `app` 可以直接用 gpui-kit 的窗口、菜单等通用组件。
//!
//! 当前为空壳。M0 技术验证选定并钉版 gpui-kit 后，在这里加入：
//!
//! - `editor_adapter`：封装编辑器控件——取 / 设选区、替换文本、订阅变更、焦点。
//!   业务代码只依赖这里暴露的类型，不直接依赖 gpui-kit 的内部类型。
//! - `mdview`：Markdown 预览，按需创建、切回编辑即释放。
//!
//! 依赖方向只能是 `app → shell → core`。
