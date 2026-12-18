//! Notelet 应用外壳：窗口、标签栏、菜单、命令面板、状态栏与启动流程。
//!
//! 当前为占位程序。M0 技术验证选定并钉版 gpui-kit 后，在这里接入 `notelet-shell`
//! 打开窗口，并把 `notelet_core::textops::registry()` 接到右键菜单。

fn main() {
    println!(
        "Notelet {} — UI shell not wired yet (M0 technical validation pending).",
        env!("CARGO_PKG_VERSION")
    );
}
