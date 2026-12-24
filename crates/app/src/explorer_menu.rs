//! Windows 资源管理器的右键菜单「用 Notelet 打开」：写在当前用户的注册表里（`HKCU\Software\Classes`），
//! 不需要管理员权限，只影响当前用户。
//!
//! Windows 11 的新右键菜单只列打包应用（MSIX）注册的项，这一项出现在「显示更多选项」里。
//!
//! TODO(macOS)：Finder 的「打开方式」由 `.app` 的 Info.plist 声明文档类型，另做；在那之前设置页不显示这一项。

use std::path::Path;

/// 所有文件类型的右键菜单项都在这个键下。
#[cfg(target_os = "windows")]
const MENU_KEY: &str = r"Software\Classes\*\shell\Notelet";

/// 右键菜单项现在的状态。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuStatus {
    Absent,
    Installed,
    /// 已经添加，但指向的不是现在运行的程序，如便携版的目录挪过位置。带着它指向的路径。
    Stale(String),
}

/// 菜单项的命令：`"程序路径" "%1"`。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn command_for(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// 从命令里取出程序路径：第一个引号里的部分；没有引号时取第一个空格前的部分。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn exe_of(command: &str) -> &str {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split('"').next().unwrap_or_default();
    }
    command.split(' ').next().unwrap_or_default()
}

/// 按注册表里的命令判断状态。路径不区分大小写，和 Windows 文件系统一致。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn status_of(command: Option<&str>, exe: &Path) -> MenuStatus {
    let Some(command) = command else {
        return MenuStatus::Absent;
    };
    let target = exe_of(command);
    if target.eq_ignore_ascii_case(&exe.display().to_string()) {
        return MenuStatus::Installed;
    }
    MenuStatus::Stale(target.to_string())
}

#[cfg(target_os = "windows")]
mod registry {
    use std::path::Path;

    use windows_registry::CURRENT_USER;

    use super::{MenuStatus, command_for, status_of};

    pub(super) fn status(key: &str, exe: &Path) -> MenuStatus {
        let command = CURRENT_USER
            .open(format!(r"{key}\command"))
            .and_then(|command| command.get_string(""))
            .ok();
        status_of(command.as_deref(), exe)
    }

    pub(super) fn install(key: &str, exe: &Path, label: &str) -> windows::core::Result<()> {
        let menu = CURRENT_USER.create(key)?;
        menu.set_string("", label)?;
        menu.set_string("Icon", format!("{},0", exe.display()))?;
        CURRENT_USER
            .create(format!(r"{key}\command"))?
            .set_string("", command_for(exe))
    }

    pub(super) fn uninstall(key: &str) -> windows::core::Result<()> {
        if CURRENT_USER.open(key).is_err() {
            return Ok(());
        }
        CURRENT_USER.remove_tree(key)
    }
}

/// 现在运行的程序在右键菜单里的状态。拿不到程序路径时按没添加算。
pub fn status() -> MenuStatus {
    #[cfg(target_os = "windows")]
    if let Ok(exe) = std::env::current_exe() {
        return registry::status(MENU_KEY, &exe);
    }
    MenuStatus::Absent
}

/// 添加或更新右键菜单项，指向现在运行的程序。`label` 是菜单上显示的文字，用添加时的界面语言。
pub fn install(label: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        registry::install(MENU_KEY, &exe, label).map_err(|error| error.message())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = label;
        Err("not supported on this platform".into())
    }
}

/// 删除右键菜单项；本来就没有时什么也不做。
pub fn uninstall() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        registry::uninstall(MENU_KEY).map_err(|error| error.message())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{MenuStatus, command_for, exe_of, status_of};

    #[test]
    fn status_follows_the_program_the_command_points_to() {
        let exe = Path::new(r"D:\Tools\Notelet\Notelet.exe");
        let command = command_for(exe);
        assert_eq!(command, r#""D:\Tools\Notelet\Notelet.exe" "%1""#);
        assert_eq!(exe_of(&command), r"D:\Tools\Notelet\Notelet.exe");

        assert_eq!(status_of(None, exe), MenuStatus::Absent);
        assert_eq!(status_of(Some(&command), exe), MenuStatus::Installed);
        let lower = command.to_lowercase();
        assert_eq!(status_of(Some(&lower), exe), MenuStatus::Installed);
        assert_eq!(
            status_of(Some(r#""E:\old\Notelet.exe" "%1""#), exe),
            MenuStatus::Stale(r"E:\old\Notelet.exe".into())
        );
    }

    /// 在一个临时键下走一遍添加、检查、删除，不碰真正的右键菜单。
    #[cfg(target_os = "windows")]
    #[test]
    fn installs_and_removes_under_the_given_key() {
        use super::registry;

        let key = format!(r"Software\NoteletTest-{}\shell\Notelet", std::process::id());
        let exe = Path::new(r"C:\Program Files\Notelet\Notelet.exe");
        let cleanup = || {
            let root = key.split(r"\shell").next().unwrap_or_default().to_string();
            windows_registry::CURRENT_USER.remove_tree(root).ok();
        };

        assert_eq!(registry::status(&key, exe), MenuStatus::Absent);
        registry::install(&key, exe, "Open with Notelet").expect("install");
        let status = registry::status(&key, exe);
        let moved = registry::status(&key, Path::new(r"D:\Notelet.exe"));
        registry::uninstall(&key).expect("uninstall");
        let removed = registry::status(&key, exe);
        registry::uninstall(&key).expect("uninstall twice");
        cleanup();

        assert_eq!(status, MenuStatus::Installed);
        assert!(matches!(moved, MenuStatus::Stale(_)));
        assert_eq!(removed, MenuStatus::Absent);
    }
}
