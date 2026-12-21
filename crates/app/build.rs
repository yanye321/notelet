//! 构建脚本：Windows 上把应用图标、托盘图标和版本信息编进 exe 的资源。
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
    let mut rc = format!(
        "1 ICON \"{}\"\n2 ICON \"{}\"\n",
        quoted(&app_icon),
        quoted(&tray_icon)
    );
    rc.push_str(&version_info());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("notelet.rc");
    std::fs::write(&out, rc).expect("writing notelet.rc");

    if let Err(error) = embed_resource::compile(&out, embed_resource::NONE).manifest_required() {
        panic!("{error}");
    }
}

/// 版本信息资源：文件属性里的版本号，任务管理器与 SmartScreen 显示的「Notelet」也取自这里。
#[cfg(target_os = "windows")]
fn version_info() -> String {
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");

    format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Notelet"
      VALUE "FileDescription", "Notelet"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "notelet"
      VALUE "LegalCopyright", "Apache-2.0"
      VALUE "OriginalFilename", "Notelet.exe"
      VALUE "ProductName", "Notelet"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}
