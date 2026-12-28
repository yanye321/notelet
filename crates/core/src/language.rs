//! 语言的分类：标签按它显示图标。

/// 标签图标的类别。语言名与 [`crate::session::Tab::language`] 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageKind {
    /// 纯文本，也是认不出的语言的默认值。
    Text,
    Markdown,
    Json,
    /// 配置文件：YAML、TOML、INI。
    Config,
    Sql,
    Shell,
    /// 其余编程语言与网页。
    Code,
}

/// 语言属于哪一类。
pub fn language_kind(language: &str) -> LanguageKind {
    match language {
        "markdown" => LanguageKind::Markdown,
        "json" => LanguageKind::Json,
        "yaml" | "toml" | "ini" => LanguageKind::Config,
        "sql" => LanguageKind::Sql,
        "bash" | "powershell" | "batch" => LanguageKind::Shell,
        "rust" | "go" | "python" | "javascript" | "typescript" | "java" | "c" | "cpp" | "php"
        | "lua" | "make" | "cmake" | "diff" | "html" | "xml" | "css" => LanguageKind::Code,
        _ => LanguageKind::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::{LanguageKind, language_kind};

    #[test]
    fn languages_map_to_kinds_and_unknown_ones_are_text() {
        assert_eq!(language_kind("plain"), LanguageKind::Text);
        assert_eq!(language_kind("something-new"), LanguageKind::Text);
        assert_eq!(language_kind("ini"), LanguageKind::Config);
        assert_eq!(language_kind("bash"), LanguageKind::Shell);
        assert_eq!(language_kind("typescript"), LanguageKind::Code);
    }
}
