//! 构建脚本：Windows 上把应用图标和托盘图标编进 exe 的资源。
//!
//! 资源 ID 是约定：gpui 的 Windows 后端按 ID 1 加载窗口图标，资源管理器也取 ID 最小的图标显示 exe；
//! 托盘按 ID 2 加载（见 `src/tray.rs` 的 `TRAY_ICON_RESOURCE`）。图标文件由 `assets/brand/build.py` 生成。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "windows")]
    windows_resources();
}

#[cfg(target_os = "windows")]
fn windows_resources() {
    use std::path::PathBuf;

    let manifest =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icons = manifest
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .join("assets")
        .join("icons")
        .join("windows");
    let app_icon = icons.join("notelet.ico");
    let tray_icon = icons.join("notelet-tray.ico");
    for icon in [&app_icon, &tray_icon] {
        println!("cargo:rerun-if-changed={}", icon.display());
    }

    // .rc 里的字符串按 C 规则转义，路径里的反斜杠要写成两个
    let quoted = |path: &PathBuf| path.display().to_string().replace('\\', "\\\\");
    let rc = format!(
        "1 ICON \"{}\"\n2 ICON \"{}\"\n",
        quoted(&app_icon),
        quoted(&tray_icon)
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("notelet.rc");
    std::fs::write(&out, rc).expect("writing notelet.rc");

    if let Err(error) = embed_resource::compile(&out, embed_resource::NONE).manifest_required() {
        panic!("{error}");
    }
}
