//! gpui-kit 没有内置、由本应用补充的语法，注册到它的语言表后，编辑器按语言名就能高亮。

use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};

/// INI 的高亮规则。用 gpui-kit 认识的捕获名：节名同 TOML 用 `type`，键用 `property`，值用 `string`。
const INI_HIGHLIGHTS: &str = r#"
(section_name (text) @type)
(comment) @comment
["[" "]"] @punctuation.bracket
"=" @operator
(setting (setting_name) @property)
(setting (setting_value) @string)
"#;

/// 把补充的语言注册到 gpui-kit 的语言表。启动时、创建编辑器之前调用一次；重复调用无害。
pub fn register_languages() {
    let ini = LanguageConfig::new(
        "ini",
        tree_sitter::Language::new(tree_sitter_ini::LANGUAGE),
        Vec::new(),
        INI_HIGHLIGHTS,
        "",
        "",
    );
    LanguageRegistry::singleton().register("ini", &ini);
}

#[cfg(test)]
mod tests {
    use super::{INI_HIGHLIGHTS, register_languages};
    use gpui_kit::component::highlighter::LanguageRegistry;

    fn ini() -> tree_sitter::Language {
        tree_sitter::Language::new(tree_sitter_ini::LANGUAGE)
    }

    #[test]
    fn ini_highlights_query_compiles_and_captures_keys_and_values() {
        let language = ini();
        let query = tree_sitter::Query::new(&language, INI_HIGHLIGHTS).expect("query");
        let names = query.capture_names();
        for name in ["type", "comment", "property", "string", "operator"] {
            assert!(names.contains(&name), "missing capture {name}");
        }

        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).expect("language");
        let source = "; top\nname = notelet\n\n[server]\nport = 8080\n# done\n";
        let tree = parser.parse(source, None).expect("tree");
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
    }

    #[test]
    fn ini_is_registered_with_gpui_kit() {
        register_languages();
        assert!(LanguageRegistry::singleton().language("ini").is_some());
    }
}
