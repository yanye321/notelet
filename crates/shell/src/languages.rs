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
/// PowerShell 的高亮规则。取自上游，去掉了 gpui-kit 不认识的捕获名，补上展开字符串、here-string 与命令参数（`-Name`）。
const POWERSHELL_HIGHLIGHTS: &str = r#"
["param" "dynamicparam" "begin" "process" "end" "if" "elseif" "else" "switch" "foreach" "for"
 "while" "do" "until" "function" "filter" "workflow" "break" "continue" "throw" "return" "exit"
 "trap" "try" "catch" "finally" "data" "inlinescript" "parallel" "sequence"] @keyword

["-as" "-ccontains" "-ceq" "-cge" "-cgt" "-cle" "-clike" "-clt" "-cmatch" "-cne" "-cnotcontains"
 "-cnotlike" "-cnotmatch" "-contains" "-creplace" "-csplit" "-eq" "-ge" "-gt" "-icontains" "-ieq"
 "-ige" "-igt" "-ile" "-ilike" "-ilt" "-imatch" "-in" "-ine" "-inotcontains" "-inotlike"
 "-inotmatch" "-ireplace" "-is" "-isnot" "-isplit" "-join" "-le" "-like" "-lt" "-match" "-ne"
 "-notcontains" "-notin" "-notlike" "-notmatch" "-replace" "-shl" "-shr" "-split" "-and" "-or"
 "-xor" "-band" "-bor" "-bxor" "-not" "+" "-" "/" "\\" "%" "*" ".."] @operator

";" @punctuation.delimiter

[(string_literal) (expandable_string_literal) (expandable_here_string_literal)
 (verbatim_string_characters) (verbatim_here_string_characters)] @string

[(integer_literal) (real_literal)] @number

(command_parameter) @attribute
(command command_name: (command_name) @function)
(function_statement (function_name) @function)
(invokation_expression (member_name) @function)
(member_access (member_name) @property)
(command_invokation_operator) @operator
(type_spec) @type
(variable) @variable
(comment) @comment
"#;

/// 批处理（cmd）的高亮规则。上游把 `if` `for` 这些关键字藏在语句节点里（没有单独的节点），
/// 所以整条语句先涂成关键字，并允许重叠，里面的字符串、变量、命令名再按各自的颜色覆盖。
const BATCH_HIGHLIGHTS: &str = r#"
((if_stmt) @keyword (#set! highlight.allow-overlap))
((for_stmt) @keyword (#set! highlight.allow-overlap))
((goto_stmt) @keyword (#set! highlight.allow-overlap))
((call_stmt) @keyword (#set! highlight.allow-overlap))
((setlocal_stmt) @keyword (#set! highlight.allow-overlap))
((endlocal_stmt) @keyword (#set! highlight.allow-overlap))
((exit_stmt) @keyword (#set! highlight.allow-overlap))
(echo_off) @keyword
(set_keyword) @keyword
(comment) @comment
(label) @type
(variable_name) @variable
(set_option) @constant
(assignment_literal) @string
(arithmetic_expression) @string
(comparison_op) @operator
(redirect_op) @operator
(fd_redirect) @operator
(command_name) @function
(variable_reference) @variable
(for_set_literal) @string
(for_variable) @variable
(for_options) @constant
(string) @string
(integer) @number
(command_option) @constant
(argument_value) @string
(redirect_target) @string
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

    let powershell = LanguageConfig::new(
        "powershell",
        tree_sitter::Language::new(tree_sitter_powershell::LANGUAGE),
        Vec::new(),
        POWERSHELL_HIGHLIGHTS,
        "",
        "",
    );
    LanguageRegistry::singleton().register("powershell", &powershell);

    let batch = LanguageConfig::new(
        "batch",
        tree_sitter::Language::new(tree_sitter_batch::LANGUAGE),
        Vec::new(),
        BATCH_HIGHLIGHTS,
        "",
        "",
    );
    LanguageRegistry::singleton().register("batch", &batch);
}

/// 单引号也自动配对的语言：单引号在这些语言里是字符串的定界符（XML 的属性值也可以用单引号）。纯文本与 Markdown 里撇号常见，
/// Rust 有生命周期 `'a`，JSON 与 INI 不用单引号，都不配对。
const SINGLE_QUOTE_LANGUAGES: [&str; 17] = [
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
    "powershell",
    "c",
    "cpp",
    "php",
    "lua",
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
    use super::{
        BATCH_HIGHLIGHTS, INI_HIGHLIGHTS, POWERSHELL_HIGHLIGHTS, XML_HIGHLIGHTS, editing_rules,
        register_languages,
    };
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
    /// 解析 `source`，返回 `query` 捕获到的（捕获名，文本）。
    fn captures(
        language: tree_sitter::Language,
        query: &str,
        source: &str,
    ) -> Vec<(String, String)> {
        use tree_sitter::StreamingIterator as _;

        let query = tree_sitter::Query::new(&language, query).expect("query");
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).expect("language");
        let tree = parser.parse(source, None).expect("tree");
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );

        let mut cursor = tree_sitter::QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), source.as_bytes());
        let mut found = Vec::new();
        while let Some(found_match) = matches.next() {
            for capture in found_match.captures() {
                found.push((
                    query.capture_names()[capture.index as usize].to_string(),
                    source[capture.node.byte_range()].to_string(),
                ));
            }
        }
        found
    }

    #[test]
    fn powershell_highlights_cover_keywords_strings_and_variables() {
        let source = "# note\nfunction Get-Thing($Name) {\n  if ($Name -eq 'a') { Write-Host \"hi $Name\" -ForegroundColor Red }\n  $x = 1 + 2\n}\n";
        let found = captures(
            tree_sitter::Language::new(tree_sitter_powershell::LANGUAGE),
            POWERSHELL_HIGHLIGHTS,
            source,
        );
        let has = |name: &str, text: &str| found.iter().any(|(n, t)| n == name && t == text);
        assert!(has("comment", "# note"));
        assert!(has("keyword", "function"));
        assert!(has("keyword", "if"));
        assert!(has("operator", "-eq"));
        assert!(has("function", "Write-Host"));
        assert!(has("attribute", "-ForegroundColor"));
        assert!(has("variable", "$Name"));
        assert!(has("number", "1"));
        assert!(found.iter().any(|(n, _)| n == "string"));
    }

    #[test]
    fn batch_highlights_cover_statements_commands_and_variables() {
        let source = "@echo off\r\nREM note\r\nset \"Y=a b\"\r\nif not exist \"%Y%\" (\r\n  echo %Y% > out.txt\r\n) else goto :end\r\n:end\r\nexit /b 0\r\n";
        let found = captures(
            tree_sitter::Language::new(tree_sitter_batch::LANGUAGE),
            BATCH_HIGHLIGHTS,
            source,
        );
        let has = |name: &str| found.iter().any(|(n, _)| n == name);
        for name in [
            "keyword", "comment", "function", "variable", "string", "operator", "type",
        ] {
            assert!(has(name), "missing {name}");
        }
        assert!(
            found
                .iter()
                .any(|(n, t)| n == "keyword" && t.starts_with("if "))
        );
    }

    #[test]
    fn batch_statements_allow_nested_captures() {
        let language = tree_sitter::Language::new(tree_sitter_batch::LANGUAGE);
        let query = tree_sitter::Query::new(&language, BATCH_HIGHLIGHTS).expect("query");
        let allowing = (0..query.pattern_count())
            .filter(|&index| {
                query
                    .property_settings(index)
                    .iter()
                    .any(|property| property.key.as_ref() == "highlight.allow-overlap")
            })
            .count();
        assert_eq!(allowing, 7);
    }
    #[test]
    fn supplemental_languages_are_registered_with_gpui_kit() {
        register_languages();
        assert!(
            LanguageRegistry::singleton()
                .language("powershell")
                .is_some()
        );
        assert!(LanguageRegistry::singleton().language("batch").is_some());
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

    #[test]
    fn built_in_grammars_for_common_languages_are_available() {
        register_languages();
        for name in ["c", "cpp", "php", "lua", "make", "cmake", "diff"] {
            let config = LanguageRegistry::singleton().language(name);
            assert!(config.is_some_and(|config| config.has_grammar()), "{name}");
        }
    }
}
