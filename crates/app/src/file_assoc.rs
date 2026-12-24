//! Windows 文件关联：用户在设置页勾选扩展名，Notelet 出现在这些文件的「打开方式」里，
//! 也出现在「设置 → 应用 → 默认应用」的应用列表里。全部写在当前用户的注册表，不需要管理员权限：
//!
//! - `Software\Classes\Notelet.File`：Notelet 的 ProgID，所有扩展名共用，命令是 `"程序路径" "%1"`；
//! - `Software\Classes\.<扩展名>\OpenWithProgids` 下的 `Notelet.File`：把 ProgID 挂到扩展名上；
//! - `Software\Notelet\Capabilities` 与 `Software\RegisteredApplications` 里的 `Notelet`：
//!   向「默认应用」登记能打开哪些扩展名。
//!
//! 不改 `UserChoice`：Windows 用哈希保护它，程序写进去会被重置。要设成双击直接打开，只能让用户在
//! Windows 设置里确认，见 [`DEFAULT_APPS_URI`]。取消勾选只撤销上面这些项；用户在 Windows 设置里选过
//! Notelet 为默认时，撤销后 Windows 会重新询问用什么打开。
//!
//! 已关联的扩展名以注册表为准，不另存设置。macOS 的文件类型写在 `.app` 的 Info.plist 里（见
//! `scripts/bundle-macos.sh`），没有这一层。

/// 可以关联的扩展名（不带点），按类别分组：组名是词条键。选择弹窗按这个顺序列出。
/// 只放文本类，不碰代码类扩展名，免得抢 IDE 的关联。
pub const GROUPS: &[(&str, &[&str])] = &[
    ("file_assoc.group_text", &["txt", "log"]),
    ("file_assoc.group_markdown", &["md", "markdown"]),
    (
        "file_assoc.group_data",
        &[
            "json", "jsonc", "jsonl", "csv", "tsv", "xml", "yaml", "yml", "toml",
        ],
    ),
    (
        "file_assoc.group_config",
        &["ini", "conf", "cfg", "properties", "env"],
    ),
    ("file_assoc.group_sql", &["sql"]),
];

/// 全部可以关联的扩展名，按 [`GROUPS`] 的顺序。
pub const EXTENSIONS: &[&str] = &[
    "txt",
    "log",
    "md",
    "markdown",
    "json",
    "jsonc",
    "jsonl",
    "csv",
    "tsv",
    "xml",
    "yaml",
    "yml",
    "toml",
    "ini",
    "conf",
    "cfg",
    "properties",
    "env",
    "sql",
];
/// 打开 Windows 设置里 Notelet 的默认应用页（Windows 11 打过 2023-04 更新后可用；更早的系统只打开
/// 默认应用页）。参数是 `RegisteredApplications` 里的名字。
pub const DEFAULT_APPS_URI: &str = "ms-settings:defaultapps?registeredAppUser=Notelet";

/// 现在的关联状态。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AssocStatus {
    /// 已关联的扩展名，按 [`EXTENSIONS`] 的顺序。
    pub extensions: Vec<&'static str>,
    /// 关联指向的不是现在运行的程序（如便携版挪过目录）时，它指向的路径。
    pub stale: Option<String>,
}

/// 按 [`EXTENSIONS`] 的顺序整理一组扩展名：认不出的去掉，大小写与开头的点不计，去重。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn known<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let wanted: Vec<String> = names
        .into_iter()
        .map(|name| name.trim_start_matches('.').to_ascii_lowercase())
        .collect();
    EXTENSIONS
        .iter()
        .copied()
        .filter(|ext| wanted.iter().any(|name| name == ext))
        .collect()
}

#[cfg(target_os = "windows")]
mod registry {
    use std::path::Path;

    use windows_registry::{CURRENT_USER, Type};

    use super::{AssocStatus, known};
    use crate::explorer_menu::{command_for, exe_of};

    /// 所有扩展名共用的 ProgID。
    pub(super) const PROG_ID: &str = "Notelet.File";
    /// `RegisteredApplications` 里的名字，也是 [`super::DEFAULT_APPS_URI`] 的参数。
    const APP_NAME: &str = "Notelet";

    /// 注册表里的几个位置，都在 `root` 下；真用时 `root` 是 `Software`，测试用一个临时键。
    pub(super) struct Keys {
        root: String,
    }

    impl Keys {
        pub(super) fn new(root: impl Into<String>) -> Self {
            Self { root: root.into() }
        }

        fn prog_id(&self) -> String {
            format!(r"{}\Classes\{PROG_ID}", self.root)
        }

        fn open_with(&self, ext: &str) -> String {
            format!(r"{}\Classes\.{ext}\OpenWithProgids", self.root)
        }

        fn capabilities(&self) -> String {
            format!(r"{}\Notelet\Capabilities", self.root)
        }

        fn registered(&self) -> String {
            format!(r"{}\RegisteredApplications", self.root)
        }
    }

    pub(super) fn status(keys: &Keys, exe: &Path) -> AssocStatus {
        let names: Vec<String> = CURRENT_USER
            .open(format!(r"{}\FileAssociations", keys.capabilities()))
            .and_then(|key| Ok(key.values()?.map(|(name, _)| name).collect()))
            .unwrap_or_default();
        let extensions = known(names.iter().map(String::as_str));
        if extensions.is_empty() {
            return AssocStatus::default();
        }

        let command = CURRENT_USER
            .open(format!(r"{}\shell\open\command", keys.prog_id()))
            .and_then(|key| key.get_string(""))
            .unwrap_or_default();
        let target = exe_of(&command);
        let stale =
            (!target.eq_ignore_ascii_case(&exe.display().to_string())).then(|| target.to_string());
        AssocStatus { extensions, stale }
    }

    /// 让关联正好是 `extensions`，指向 `exe`；为空时撤销全部。
    pub(super) fn set(
        keys: &Keys,
        exe: &Path,
        extensions: &[&str],
        type_name: &str,
        description: &str,
    ) -> windows::core::Result<()> {
        let icon = format!("{},0", exe.display());
        for ext in super::EXTENSIONS {
            let path = keys.open_with(ext);
            if extensions.contains(ext) {
                CURRENT_USER
                    .create(&path)?
                    .set_bytes(PROG_ID, Type::Other(0), &[])?;
            } else if let Ok(key) = open_writable(&path) {
                key.remove_value(PROG_ID).ok();
            }
        }

        if extensions.is_empty() {
            remove_tree_quiet(&keys.prog_id())?;
            remove_tree_quiet(&keys.capabilities())?;
            if let Ok(key) = open_writable(&keys.registered()) {
                key.remove_value(APP_NAME).ok();
            }
            return Ok(());
        }

        let prog = CURRENT_USER.create(keys.prog_id())?;
        prog.set_string("", type_name)?;
        CURRENT_USER
            .create(format!(r"{}\DefaultIcon", keys.prog_id()))?
            .set_string("", &icon)?;
        CURRENT_USER
            .create(format!(r"{}\shell\open\command", keys.prog_id()))?
            .set_string("", command_for(exe))?;

        let capabilities = CURRENT_USER.create(keys.capabilities())?;
        capabilities.set_string("ApplicationName", APP_NAME)?;
        capabilities.set_string("ApplicationDescription", description)?;
        capabilities.set_string("ApplicationIcon", &icon)?;
        // 先清掉再写，取消勾选的扩展名不留在「默认应用」里。
        remove_tree_quiet(&format!(r"{}\FileAssociations", keys.capabilities()))?;
        let associations =
            CURRENT_USER.create(format!(r"{}\FileAssociations", keys.capabilities()))?;
        for ext in extensions {
            associations.set_string(format!(".{ext}"), PROG_ID)?;
        }
        CURRENT_USER
            .create(keys.registered())?
            .set_string(APP_NAME, keys.capabilities())?;
        Ok(())
    }

    /// `CURRENT_USER.open` 只读，删值要可写的句柄；键不存在时返回错误，不新建。
    fn open_writable(path: &str) -> windows::core::Result<windows_registry::Key> {
        CURRENT_USER.options().read().write().open(path)
    }

    fn remove_tree_quiet(path: &str) -> windows::core::Result<()> {
        if CURRENT_USER.open(path).is_err() {
            return Ok(());
        }
        CURRENT_USER.remove_tree(path)
    }

    /// 通知资源管理器关联变了，「打开方式」与文件图标立即刷新。
    pub(super) fn notify_changed() {
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

        // SAFETY: SHCNE_ASSOCCHANGED 不带条目参数，两个指针都传空。
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// 现在运行的程序的关联状态。拿不到程序路径时按没关联算。
pub fn status() -> AssocStatus {
    #[cfg(target_os = "windows")]
    if let Ok(exe) = std::env::current_exe() {
        return registry::status(&registry::Keys::new("Software"), &exe);
    }
    AssocStatus::default()
}

/// 让关联正好是 `extensions`（认不出的忽略），指向现在运行的程序；为空时撤销全部。
/// `type_name` 是资源管理器「类型」一列显示的名字，`description` 是「默认应用」里的说明，用当时的界面语言。
pub fn set(extensions: &[&str], type_name: &str, description: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let extensions = known(extensions.iter().copied());
        let keys = registry::Keys::new("Software");
        let result = registry::set(&keys, &exe, &extensions, type_name, description);
        registry::notify_changed();
        result.map_err(|error| error.message())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (extensions, type_name, description);
        Err("not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::{EXTENSIONS, GROUPS, known};

    #[test]
    fn groups_list_every_extension_once_in_order() {
        let flat: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, exts)| exts.iter().copied())
            .collect();
        assert_eq!(flat, EXTENSIONS);
    }

    #[test]
    fn known_keeps_the_list_order_and_ignores_case_dots_and_unknowns() {
        assert_eq!(
            known([".TXT", "md", "exe", "txt", "Json"]),
            ["txt", "md", "json"]
        );
        assert!(known(["rs", ""]).is_empty());
    }

    /// 在一个临时键下走一遍关联、改选、撤销，不碰真正的关联。
    #[cfg(target_os = "windows")]
    #[test]
    fn associates_changes_and_removes_under_the_given_root() {
        use std::path::Path;

        use windows_registry::CURRENT_USER;

        use super::registry::{self, Keys, PROG_ID};

        let root = format!(r"Software\NoteletAssocTest-{}", std::process::id());
        let keys = Keys::new(root.clone());
        let exe = Path::new(r"C:\Program Files\Notelet\Notelet.exe");
        let open_with = |ext: &str| {
            CURRENT_USER
                .open(format!(r"{root}\Classes\.{ext}\OpenWithProgids"))
                .and_then(|key| key.get_type(PROG_ID))
                .is_ok()
        };

        let empty = registry::status(&keys, exe);
        registry::set(&keys, exe, &["txt", "md"], "Notelet", "desc").expect("set");
        let both = registry::status(&keys, exe);
        let txt_linked = open_with("txt");
        let moved = registry::status(&keys, Path::new(r"D:\Notelet.exe"));
        registry::set(&keys, exe, &["md"], "Notelet", "desc").expect("narrow");
        let narrowed = registry::status(&keys, exe);
        let txt_unlinked = !open_with("txt");
        registry::set(&keys, exe, &[], "Notelet", "desc").expect("remove");
        let removed = registry::status(&keys, exe);
        let md_unlinked = !open_with("md");
        registry::set(&keys, exe, &[], "Notelet", "desc").expect("remove twice");
        CURRENT_USER.remove_tree(&root).ok();

        assert_eq!(empty.extensions, Vec::<&str>::new());
        assert_eq!(both.extensions, ["txt", "md"]);
        assert_eq!(both.stale, None);
        assert!(txt_linked);
        assert_eq!(
            moved.stale.as_deref(),
            Some(r"C:\Program Files\Notelet\Notelet.exe")
        );
        assert_eq!(narrowed.extensions, ["md"]);
        assert!(txt_unlinked);
        assert_eq!(removed, super::AssocStatus::default());
        assert!(md_unlinked);
    }
}
