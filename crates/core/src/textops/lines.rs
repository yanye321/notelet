//! 行级算子：去重、排序、反转、删除空行、去除首尾空白，以及合并行与拆分行。
//! 前几个保持行结构不变；合并与拆分改变行数，参数见 [`JoinOptions`] 与 [`SplitOptions`]。

use serde::{Deserialize, Serialize};

use super::{
    OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, TextOp, join_lines, split_lines,
};
use crate::search::unescape;

/// 对输入的每一行做转换，输出选中全部新文本。
fn transform(input: &str, f: impl FnOnce(Vec<&str>) -> Vec<String>) -> OpResult {
    let (lines, trailing) = split_lines(input);
    Ok(OpOutput::replace(join_lines(&f(lines), trailing)))
}

/// 去重：保留首次出现的行，顺序不变。
pub struct DedupeLines;

impl TextOp for DedupeLines {
    fn id(&self) -> &'static str {
        "dedupe_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.dedupe_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Lines
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        transform(input.text, |lines| {
            let mut seen = std::collections::HashSet::new();
            lines
                .into_iter()
                .filter(|line| seen.insert(*line))
                .map(str::to_owned)
                .collect()
        })
    }
}

/// 按字节序稳定排序。
pub struct SortLines;

impl TextOp for SortLines {
    fn id(&self) -> &'static str {
        "sort_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.sort_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Lines
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        transform(input.text, |mut lines| {
            lines.sort_unstable();
            lines.into_iter().map(str::to_owned).collect()
        })
    }
}

/// 反转行序。
pub struct ReverseLines;

impl TextOp for ReverseLines {
    fn id(&self) -> &'static str {
        "reverse_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.reverse_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Lines
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        transform(input.text, |lines| {
            lines.into_iter().rev().map(str::to_owned).collect()
        })
    }
}

/// 删除只含空白的行。
pub struct RemoveEmptyLines;

impl TextOp for RemoveEmptyLines {
    fn id(&self) -> &'static str {
        "remove_empty_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.remove_empty_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Lines
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        transform(input.text, |lines| {
            lines
                .into_iter()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned)
                .collect()
        })
    }
}

/// 去除每行首尾空白。
pub struct TrimLines;

impl TextOp for TrimLines {
    fn id(&self) -> &'static str {
        "trim_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.trim_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Lines
    }

    fn scope(&self) -> OpScope {
        OpScope::Line
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        transform(input.text, |lines| {
            lines.iter().map(|line| line.trim().to_owned()).collect()
        })
    }
}

/// 合并时给每一项加的引号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinQuote {
    #[default]
    None,
    Double,
    Single,
}

/// 合并后整体外面包的括号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinWrap {
    #[default]
    None,
    Square,
    Paren,
    Brace,
}

/// 合并行的参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct JoinOptions {
    /// 分隔符，按扩展转义解释（`\t`、`\n`、`\xHH` 等）。
    pub separator: String,
    /// 先去掉每行首尾空白。
    pub trim: bool,
    /// 丢弃空行（只含空白的行也算）。
    pub skip_empty: bool,
    pub quote: JoinQuote,
    pub wrap: JoinWrap,
}

impl Default for JoinOptions {
    fn default() -> Self {
        Self {
            separator: " ".to_string(),
            trim: false,
            skip_empty: false,
            quote: JoinQuote::None,
            wrap: JoinWrap::None,
        }
    }
}

impl JoinOptions {
    /// 去掉每行首尾空白并丢弃空行，再用空格拼接。
    pub fn clean() -> Self {
        Self {
            trim: true,
            skip_empty: true,
            ..Self::default()
        }
    }
}

/// 给一项加引号：反斜杠与引号本身用反斜杠转义，JSON 与 Python 都认。
fn quote_item(item: &str, quote: char) -> String {
    let mut out = String::with_capacity(item.len() + 2);
    out.push(quote);
    for c in item.chars() {
        if c == '\\' || c == quote {
            out.push('\\');
        }
        out.push(c);
    }
    out.push(quote);
    out
}

/// 把输入的各行合并成一行。结果不带结尾换行。
pub fn join(input: &str, options: &JoinOptions) -> String {
    let (lines, _) = split_lines(input);
    let separator = unescape(&options.separator, false);
    let items: Vec<String> = lines
        .into_iter()
        .map(|line| if options.trim { line.trim() } else { line })
        .filter(|line| !(options.skip_empty && line.trim().is_empty()))
        .map(|line| match options.quote {
            JoinQuote::None => line.to_owned(),
            JoinQuote::Double => quote_item(line, '"'),
            JoinQuote::Single => quote_item(line, '\''),
        })
        .collect();
    let body = items.join(&separator);

    match options.wrap {
        JoinWrap::None => body,
        JoinWrap::Square => format!("[{body}]"),
        JoinWrap::Paren => format!("({body})"),
        JoinWrap::Brace => format!("{{{body}}}"),
    }
}

/// 拆分行的参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct SplitOptions {
    /// 分隔符；空串表示按空白拆（连续空白算一个）。非正则时按扩展转义解释。
    pub separator: String,
    /// 分隔符是正则表达式。
    pub regex: bool,
    /// 去掉每段首尾空白。
    pub trim: bool,
    /// 丢弃空段。
    pub skip_empty: bool,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            separator: String::new(),
            regex: false,
            trim: true,
            skip_empty: true,
        }
    }
}

/// 把输入的每一行按分隔符拆成多行。换行本身始终是边界：多行输入各自拆分，再依次排列。
pub fn split(input: &str, options: &SplitOptions) -> Result<String, OpError> {
    let (lines, trailing) = split_lines(input);
    let pattern = if options.regex && !options.separator.is_empty() {
        let regex = regex::Regex::new(&options.separator).map_err(|error| {
            let message = error.to_string();
            let detail = message
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default()
                .trim()
                .to_string();
            OpError {
                key: "error.invalid_split_regex",
                args: vec![("detail", detail)],
                location: None,
            }
        })?;
        Some(regex)
    } else {
        None
    };
    let literal = unescape(&options.separator, false);

    let mut pieces: Vec<String> = Vec::new();
    for line in lines {
        let parts: Vec<&str> = if options.separator.is_empty() {
            line.split_whitespace().collect()
        } else if let Some(regex) = &pattern {
            regex.split(line).collect()
        } else {
            line.split(literal.as_str()).collect()
        };
        for part in parts {
            let part = if options.trim { part.trim() } else { part };
            if options.skip_empty && part.trim().is_empty() {
                continue;
            }
            pieces.push(part.to_owned());
        }
    }

    Ok(join_lines(&pieces, trailing))
}

/// 声明合并类算子共有的元信息，只有 id、词条键与 `apply` 不同。
macro_rules! line_tool {
    ($name:ident, $id:literal, $label:literal, $panel:literal, |$input:ident| $body:expr) => {
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                $label
            }

            fn category(&self) -> OpCategory {
                OpCategory::Lines
            }

            fn scope(&self) -> OpScope {
                OpScope::Document
            }

            fn panel_for_partial(&self) -> bool {
                $panel
            }

            fn apply(&self, $input: OpInput<'_>) -> OpResult {
                $body
            }
        }
    };
}

line_tool!(JoinLines, "join_lines", "op.join_lines", false, |input| Ok(
    OpOutput::replace(join(input.text, &JoinOptions::default()))
));

line_tool!(
    JoinLinesClean,
    "join_lines_clean",
    "op.join_lines_clean",
    false,
    |input| Ok(OpOutput::replace(join(input.text, &JoinOptions::clean())))
);

line_tool!(
    JoinLinesCustom,
    "join_lines_custom",
    "op.join_lines_custom",
    false,
    |input| Ok(OpOutput::replace(join(input.text, &input.params.join)))
);

line_tool!(SplitLines, "split_lines", "op.split_lines", true, |input| {
    split(input.text, &SplitOptions::default()).map(OpOutput::replace)
});

line_tool!(
    SplitLinesCustom,
    "split_lines_custom",
    "op.split_lines_custom",
    true,
    |input| split(input.text, &input.params.split).map(OpOutput::replace)
);

#[cfg(test)]
mod tests {
    use super::{
        DedupeLines, JoinLines, JoinLinesClean, JoinOptions, JoinQuote, JoinWrap, RemoveEmptyLines,
        ReverseLines, SortLines, SplitLines, SplitOptions, TrimLines, join, split,
    };
    use crate::textops::testing::replace_text as run;

    #[test]
    fn join_uses_a_space_and_keeps_blank_lines_as_empty_items() {
        assert_eq!(run(&JoinLines, "a\nb\n"), "a b");
        assert_eq!(run(&JoinLines, "a\n\nb"), "a  b");
        assert_eq!(run(&JoinLines, "  a  \nb"), "  a   b");
    }

    #[test]
    fn clean_join_trims_and_drops_blank_lines() {
        assert_eq!(run(&JoinLinesClean, "  a \n\n \n\tb\r\n"), "a b");
    }

    #[test]
    fn join_builds_a_json_or_python_list() {
        let options = JoinOptions {
            separator: ", ".into(),
            quote: JoinQuote::Double,
            wrap: JoinWrap::Square,
            ..JoinOptions::clean()
        };
        assert_eq!(join("a\n b\n\nc\"d\n", &options), r#"["a", "b", "c\"d"]"#);

        let options = JoinOptions {
            separator: ",".into(),
            quote: JoinQuote::Single,
            wrap: JoinWrap::Paren,
            ..JoinOptions::clean()
        };
        assert_eq!(join("1\n2\n", &options), "('1','2')");
    }

    #[test]
    fn join_separator_understands_escapes() {
        let options = JoinOptions {
            separator: "\\t".into(),
            ..JoinOptions::default()
        };
        assert_eq!(join("a\nb", &options), "a\tb");
    }

    #[test]
    fn join_of_nothing_is_empty_or_just_the_brackets() {
        assert_eq!(join("", &JoinOptions::default()), "");
        let options = JoinOptions {
            wrap: JoinWrap::Brace,
            ..JoinOptions::default()
        };
        assert_eq!(join("", &options), "{}");
    }

    #[test]
    fn split_on_whitespace_by_default_per_line() {
        assert_eq!(run(&SplitLines, "a  b\tc\n d e\n"), "a\nb\nc\nd\ne\n");
        assert_eq!(run(&SplitLines, "single"), "single");
    }

    #[test]
    fn split_on_text_trims_and_drops_empty_parts() {
        let options = SplitOptions {
            separator: ",".into(),
            ..SplitOptions::default()
        };
        assert_eq!(split("a, b,,c\nd,e", &options), Ok("a\nb\nc\nd\ne".into()));

        let keep = SplitOptions {
            trim: false,
            skip_empty: false,
            ..options
        };
        assert_eq!(split("a, b,,c", &keep), Ok("a\n b\n\nc".into()));
    }

    #[test]
    fn split_on_regex_and_reports_bad_patterns() {
        let options = SplitOptions {
            separator: r"[,;]\s*".into(),
            regex: true,
            ..SplitOptions::default()
        };
        assert_eq!(split("a, b;c", &options), Ok("a\nb\nc".into()));

        let bad = SplitOptions {
            separator: "(".into(),
            regex: true,
            ..SplitOptions::default()
        };
        let error = split("a", &bad).expect_err("invalid regex");
        assert_eq!(error.key, "error.invalid_split_regex");
    }

    #[test]
    fn split_separator_understands_escapes() {
        let options = SplitOptions {
            separator: "\\t".into(),
            ..SplitOptions::default()
        };
        assert_eq!(split("a\tb", &options), Ok("a\nb".into()));
    }

    #[test]
    fn dedupe_keeps_first_occurrence_order() {
        assert_eq!(run(&DedupeLines, "b\na\nb\nc\na\n"), "b\na\nc\n");
    }

    #[test]
    fn sort_is_stable_and_keeps_trailing_newline() {
        assert_eq!(run(&SortLines, "b\na\nc\n"), "a\nb\nc\n");
        assert_eq!(run(&SortLines, "b\na"), "a\nb");
    }

    #[test]
    fn reverse_keeps_empty_lines() {
        assert_eq!(run(&ReverseLines, "a\n\nb\n"), "b\n\na\n");
    }

    #[test]
    fn remove_empty_drops_whitespace_only_lines() {
        assert_eq!(run(&RemoveEmptyLines, "a\n  \n\nb\n"), "a\nb\n");
    }

    #[test]
    fn trim_strips_both_ends() {
        assert_eq!(run(&TrimLines, "  a  \n\tb\n"), "a\nb\n");
    }

    #[test]
    fn crlf_input_is_normalized() {
        assert_eq!(run(&SortLines, "b\r\na\r\n"), "a\nb\n");
    }
}
