//! gpui-kit 没有内置、由本应用补充的语法，注册到它的语言表后，编辑器按语言名就能高亮。

use gpui_kit::App;
use gpui_kit::base::input::language_config::LanguageConfig as EditingRules;
use gpui_kit::base::input::{
    AutoClosingPair, BracketPair, IndentationRules, SyntaxContext, set_language_config,
};
use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};
use regex::Regex;

/// INI 的高亮规则。用 gpui-kit 认识的捕获名：节名同 TOML 用 `type`，键用 `property`，值用 `string`。
const INI_HIGHLIGHTS: &str = r#"
(section_name (text) @type)
(comment) @comment
["[" "]"] @punctuation.bracket
"=" @operator
(setting (setting_name) @property)
(setting (setting_value) @string)
"#;

/// XML 的高亮规则。上游规则用了 gpui-kit 不认识的捕获名（`markup.*` 等），这里只用它认识的：
/// 标签名 `tag`，属性名 `attribute`，属性值与 CDATA 内容 `string`，实体引用 `constant`。
const XML_HIGHLIGHTS: &str = r#"
"xml" @keyword
["version" "encoding" "standalone"] @attribute
(EncName) @string
(VersionNum) @number
(PI (PITarget) @keyword)
(doctypedecl "DOCTYPE" @keyword)
(doctypedecl (Name) @type)
(STag (Name) @tag)
(ETag (Name) @tag)
(EmptyElemTag (Name) @tag)
(Attribute (Name) @attribute)
(Attribute (AttValue) @string)
(EntityRef) @constant
(CharRef) @constant
(CDSect (CDStart) @punctuation.special (CData) @string "]]>" @punctuation.special)
(Comment) @comment
["<?" "?>" "<!" "<" ">" "</" "/>"] @punctuation.delimiter
"=" @operator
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

    let xml = LanguageConfig::new(
        "xml",
        tree_sitter::Language::new(tree_sitter_xml::LANGUAGE_XML),
        Vec::new(),
        XML_HIGHLIGHTS,
        "",
        "",
    );
    LanguageRegistry::singleton().register("xml", &xml);
}

/// 单引号也自动配对的语言：单引号在这些语言里是字符串的定界符（XML 的属性值也可以用单引号）。纯文本与 Markdown 里撇号常见，
/// Rust 有生命周期 `'a`，JSON 与 INI 不用单引号，都不配对。
const SINGLE_QUOTE_LANGUAGES: [&str; 12] = [
    "python",
    "javascript",
    "typescript",
    "bash",
    "sql",
    "yaml",
    "toml",
    "html",
    "css",
    "go",
    "java",
    "xml",
];

/// 一种语言的编辑规则：所有语言都配对 `()`、`[]`、`{}`、`""`，单引号只在
/// [`SINGLE_QUOTE_LANGUAGES`] 里配对；字符串与注释里不配对。Python 保留按冒号缩进。
///
/// gpui-kit 原本给纯文本关掉配对、JSON 只配对三种，语言之间不一致，这里统一。
fn editing_rules(language: &str) -> EditingRules {
    let mut pairs = vec![
        AutoClosingPair::new("(", ")"),
        AutoClosingPair::new("[", "]"),
        AutoClosingPair::new("{", "}"),
        AutoClosingPair::new("\"", "\""),
    ];
    if SINGLE_QUOTE_LANGUAGES.contains(&language) {
        pairs.push(AutoClosingPair::new("'", "'"));
    }
    let pairs = pairs
        .into_iter()
        .map(|pair| pair.not_in([SyntaxContext::String, SyntaxContext::Comment]));

    let rules = EditingRules::default()
        .brackets([
            BracketPair::new("(", ")"),
            BracketPair::new("[", "]"),
            BracketPair::new("{", "}"),
        ])
        .auto_closing_pairs(pairs);
    if language != "python" {
        return rules;
    }

    // 与 gpui-kit 给 Python 的规则相同：行尾是开括号或冒号时增加缩进。
    let (Ok(increase), Ok(decrease)) = (Regex::new(r"[\{\(\[:]\s*$"), Regex::new(r"^\s*[\}\)\]]"))
    else {
        return rules;
    };
    rules.indentation_rules(IndentationRules::new(increase, decrease))
}

/// 给 `languages`（编辑器用的语言名）注册统一的编辑规则。启动时调用一次，之后的编辑即按新规则。
/// 自动配对本身的开关是每个编辑器的选项（[`crate::EditorOptions::auto_close`]），不在这里。
pub fn register_editing_rules(languages: &[&str], cx: &mut App) {
    for language in languages {
        set_language_config(language, editing_rules(language), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{INI_HIGHLIGHTS, XML_HIGHLIGHTS, editing_rules, register_languages};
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
    fn xml_highlights_query_compiles_and_parses_a_document() {
        let language = tree_sitter::Language::new(tree_sitter_xml::LANGUAGE_XML);
        let query = tree_sitter::Query::new(&language, XML_HIGHLIGHTS).expect("query");
        let names = query.capture_names();
        for name in ["tag", "attribute", "string", "comment", "constant"] {
            assert!(names.contains(&name), "missing capture {name}");
        }

        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).expect("language");
        let source = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- c -->\n<a x='1'><b/>t &amp; <![CDATA[<raw>]]></a>\n";
        let tree = parser.parse(source, None).expect("tree");
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
    }
    #[test]
    fn ini_and_xml_are_registered_with_gpui_kit() {
        register_languages();
        assert!(LanguageRegistry::singleton().language("ini").is_some());
        assert!(LanguageRegistry::singleton().language("xml").is_some());
    }

    fn opens(language: &str) -> Vec<String> {
        let rules = editing_rules(language);
        rules
            .auto_closing_pairs
            .unwrap_or_default()
            .iter()
            .map(|pair| pair.open.to_string())
            .collect()
    }

    #[test]
    fn every_language_pairs_brackets_and_double_quotes() {
        for language in ["plain", "markdown", "json", "rust", "python"] {
            let pairs = opens(language);
            for open in ["(", "[", "{", "\""] {
                assert!(pairs.iter().any(|p| p == open), "{language} {open}");
            }
        }
    }

    #[test]
    fn single_quotes_pair_only_where_they_delimit_strings() {
        assert!(opens("python").iter().any(|p| p == "'"));
        for language in ["plain", "markdown", "json", "rust", "ini"] {
            assert!(!opens(language).iter().any(|p| p == "'"), "{language}");
        }
    }

    #[test]
    fn python_keeps_colon_indentation() {
        assert!(editing_rules("python").indentation_rules.is_some());
        assert!(editing_rules("json").indentation_rules.is_none());
    }
}
