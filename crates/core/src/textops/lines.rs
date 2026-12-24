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
        OpCategory::Sort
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

/// 按字节序稳定排序；其余排序方式是下面的 `sort_lines_*`。
pub struct SortLines;

impl TextOp for SortLines {
    fn id(&self) -> &'static str {
        "sort_lines"
    }

    fn label_key(&self) -> &'static str {
        "op.sort_lines"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Sort
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        sort_lines(input.text, SortKind::Ascending)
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

/// 正则编译错误：只取说明的最后一行（regex 的报错前面带着整条表达式的插图）。
fn regex_error(key: &'static str, error: &regex::Error) -> OpError {
    let message = error.to_string();
    let detail = message
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .to_string();
    OpError {
        key,
        args: vec![("detail", detail)],
        location: None,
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
        let regex = regex::Regex::new(&options.separator)
            .map_err(|error| regex_error("error.invalid_split_regex", &error))?;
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
    ($name:ident, $category:ident, $id:literal, $label:literal, $panel:literal, |$input:ident| $body:expr) => {
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                $label
            }

            fn category(&self) -> OpCategory {
                OpCategory::$category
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

line_tool!(
    JoinLines,
    JoinSplit,
    "join_lines",
    "op.join_lines",
    false,
    |input| Ok(OpOutput::replace(join(input.text, &JoinOptions::default())))
);

line_tool!(
    JoinLinesClean,
    JoinSplit,
    "join_lines_clean",
    "op.join_lines_clean",
    false,
    |input| Ok(OpOutput::replace(join(input.text, &JoinOptions::clean())))
);

line_tool!(
    JoinLinesCustom,
    JoinSplit,
    "join_lines_custom",
    "op.join_lines_custom",
    false,
    |input| Ok(OpOutput::replace(join(input.text, &input.params.join)))
);

line_tool!(
    SplitLines,
    JoinSplit,
    "split_lines",
    "op.split_lines",
    true,
    |input| split(input.text, &SplitOptions::default()).map(OpOutput::replace)
);

line_tool!(
    SplitLinesCustom,
    JoinSplit,
    "split_lines_custom",
    "op.split_lines_custom",
    true,
    |input| split(input.text, &input.params.split).map(OpOutput::replace)
);

/// 排序的比较方式。
#[derive(Clone, Copy)]
enum SortKind {
    Ascending,
    Descending,
    IgnoreCase,
    Natural,
    Numeric,
}

/// 按 `kind` 稳定排序各行。
fn sort_lines(input: &str, kind: SortKind) -> OpResult {
    transform(input, |mut lines| {
        match kind {
            SortKind::Ascending => lines.sort(),
            SortKind::Descending => lines.sort_by(|a, b| b.cmp(a)),
            SortKind::IgnoreCase => {
                lines.sort_by_cached_key(|line| line.to_lowercase());
            }
            SortKind::Natural => lines.sort_by(|a, b| natural_cmp(a, b)),
            SortKind::Numeric => lines.sort_by(|a, b| numeric_cmp(a, b)),
        }
        lines.into_iter().map(str::to_owned).collect()
    })
}

/// 自然排序：连续的数字按数值比较（`a2` 在 `a10` 之前），其余按忽略大小写的文本比较；
/// 全部相同时再按原文比较，保证结果确定。
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut left, mut right) = (a, b);
    while !left.is_empty() && !right.is_empty() {
        let (left_digits, right_digits) = (
            left.starts_with(|c: char| c.is_ascii_digit()),
            right.starts_with(|c: char| c.is_ascii_digit()),
        );
        let take = |text: &str, digits: bool| {
            text.find(|c: char| c.is_ascii_digit() != digits)
                .unwrap_or(text.len())
        };
        let (left_end, right_end) = (take(left, left_digits), take(right, right_digits));
        let (left_chunk, right_chunk) = (&left[..left_end], &right[..right_end]);

        let order = if left_digits && right_digits {
            // 去掉前导零后先比位数再比字典序，不会溢出。
            let (l, r) = (
                left_chunk.trim_start_matches('0'),
                right_chunk.trim_start_matches('0'),
            );
            l.len().cmp(&r.len()).then_with(|| l.cmp(r))
        } else {
            left_chunk.to_lowercase().cmp(&right_chunk.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
        (left, right) = (&left[left_end..], &right[right_end..]);
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

/// 行首的数字（可带正负号与小数）；没有数字的行排在最前，之后按原文比较。
fn numeric_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |line: &str| {
        let text = line.trim_start();
        let end = text
            .char_indices()
            .find(|&(index, c)| {
                !(c.is_ascii_digit() || c == '.' || (index == 0 && (c == '-' || c == '+')))
            })
            .map_or(text.len(), |(index, _)| index);
        text[..end].parse::<f64>().ok()
    };
    match (key(a), key(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y).then_with(|| a.cmp(b)),
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

line_tool!(
    SortLinesDesc,
    Sort,
    "sort_lines_desc",
    "op.sort_lines_desc",
    false,
    |input| sort_lines(input.text, SortKind::Descending)
);

line_tool!(
    SortLinesNoCase,
    Sort,
    "sort_lines_nocase",
    "op.sort_lines_nocase",
    false,
    |input| sort_lines(input.text, SortKind::IgnoreCase)
);

line_tool!(
    SortLinesNatural,
    Sort,
    "sort_lines_natural",
    "op.sort_lines_natural",
    false,
    |input| sort_lines(input.text, SortKind::Natural)
);

line_tool!(
    SortLinesNumeric,
    Sort,
    "sort_lines_numeric",
    "op.sort_lines_numeric",
    false,
    |input| sort_lines(input.text, SortKind::Numeric)
);

line_tool!(
    DedupeLinesNoCase,
    Sort,
    "dedupe_lines_nocase",
    "op.dedupe_lines_nocase",
    false,
    |input| transform(input.text, |lines| {
        let mut seen = std::collections::HashSet::new();
        lines
            .into_iter()
            .filter(|line| seen.insert(line.to_lowercase()))
            .map(str::to_owned)
            .collect()
    })
);

line_tool!(
    DedupeAdjacentLines,
    Sort,
    "dedupe_adjacent_lines",
    "op.dedupe_adjacent_lines",
    false,
    |input| transform(input.text, |mut lines| {
        lines.dedup();
        lines.into_iter().map(str::to_owned).collect()
    })
);

/// 给每行加前缀与后缀的参数。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct AffixOptions {
    /// 前缀，按扩展转义解释；`{n}` 换成行序号。
    pub prefix: String,
    /// 后缀，规则同前缀。
    pub suffix: String,
    /// 空行（只含空白的行）原样保留，不加前后缀，也不占序号。
    pub skip_empty: bool,
}

/// 给输入的每一行加前缀与后缀。`{n}` 是行序号，从 1 开始。
pub fn affix(input: &str, options: &AffixOptions) -> String {
    let (lines, trailing) = split_lines(input);
    let prefix = unescape(&options.prefix, false);
    let suffix = unescape(&options.suffix, false);

    let mut number = 0usize;
    let out: Vec<String> = lines
        .into_iter()
        .map(|line| {
            if options.skip_empty && line.trim().is_empty() {
                return line.to_owned();
            }
            number += 1;
            let n = number.to_string();
            format!(
                "{}{line}{}",
                prefix.replace("{n}", &n),
                suffix.replace("{n}", &n)
            )
        })
        .collect();
    join_lines(&out, trailing)
}

line_tool!(
    AffixLinesCustom,
    Lines,
    "affix_lines_custom",
    "op.affix_lines_custom",
    false,
    |input| Ok(OpOutput::replace(affix(input.text, &input.params.affix)))
);
/// 按文本过滤行的参数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct FilterOptions {
    /// 要找的文本；为空时不过滤。非正则时按字面匹配，不做转义解释。
    pub pattern: String,
    /// `pattern` 是正则表达式。
    pub regex: bool,
    pub ignore_case: bool,
    /// 为真只保留命中的行，否则删除命中的行。
    pub keep: bool,
}

impl Default for FilterOptions {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            regex: false,
            ignore_case: true,
            keep: true,
        }
    }
}

/// 过滤的结果：新文本，以及命中的行数与总行数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filtered {
    pub text: String,
    pub matched: usize,
    pub total: usize,
}

/// 保留或删除含 `pattern` 的行。`pattern` 为空时原样返回，命中数为 0。
pub fn filter(input: &str, options: &FilterOptions) -> Result<Filtered, OpError> {
    let (lines, trailing) = split_lines(input);
    let total = lines.len();
    if options.pattern.is_empty() {
        return Ok(Filtered {
            text: join_lines(&lines, trailing),
            matched: 0,
            total,
        });
    }

    let regex = if options.regex {
        Some(
            regex::RegexBuilder::new(&options.pattern)
                .case_insensitive(options.ignore_case)
                .build()
                .map_err(|error| regex_error("error.invalid_filter_regex", &error))?,
        )
    } else {
        None
    };
    let needle = if options.ignore_case {
        options.pattern.to_lowercase()
    } else {
        options.pattern.clone()
    };
    let hit = |line: &str| match &regex {
        Some(regex) => regex.is_match(line),
        None if options.ignore_case => line.to_lowercase().contains(&needle),
        None => line.contains(&needle),
    };

    let mut matched = 0;
    let kept: Vec<&str> = lines
        .into_iter()
        .filter(|line| {
            let is_hit = hit(line);
            matched += usize::from(is_hit);
            is_hit == options.keep
        })
        .collect();
    Ok(Filtered {
        text: join_lines(&kept, trailing),
        matched,
        total,
    })
}

line_tool!(
    FilterLinesCustom,
    Lines,
    "filter_lines_custom",
    "op.filter_lines_custom",
    false,
    |input| filter(input.text, &input.params.filter).map(|result| OpOutput::replace(result.text))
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

    #[test]
    fn sort_variants() {
        use super::{SortLinesDesc, SortLinesNatural, SortLinesNoCase, SortLinesNumeric};
        assert_eq!(run(&SortLinesDesc, "a\nc\nb\n"), "c\nb\na\n");
        assert_eq!(run(&SortLinesNoCase, "b\nA\nC\n"), "A\nb\nC\n");
        assert_eq!(
            run(&SortLinesNatural, "file10\nfile2\nFile1\nfile02\n"),
            "File1\nfile02\nfile2\nfile10\n"
        );
        assert_eq!(
            run(&SortLinesNumeric, "10 b\n-3\nx\n2.5\n2\n"),
            "x\n-3\n2\n2.5\n10 b\n"
        );
        assert_eq!(run(&SortLines, "b\na"), "a\nb");
    }

    #[test]
    fn dedupe_variants() {
        use super::{DedupeAdjacentLines, DedupeLinesNoCase};
        assert_eq!(run(&DedupeLinesNoCase, "a\nA\nb\na\n"), "a\nb\n");
        assert_eq!(run(&DedupeAdjacentLines, "a\na\nb\na\n"), "a\nb\na\n");
        assert_eq!(run(&DedupeLines, "a\nb\na\n"), "a\nb\n");
    }

    #[test]
    fn affix_adds_prefix_suffix_and_numbers() {
        use super::{AffixOptions, affix};
        let options = AffixOptions {
            prefix: "{n}. ".into(),
            suffix: ";".into(),
            skip_empty: true,
        };
        assert_eq!(affix("a\n\nb\n", &options), "1. a;\n\n2. b;\n");

        let options = AffixOptions {
            prefix: "\\t".into(),
            ..AffixOptions::default()
        };
        assert_eq!(affix("a\n\nb", &options), "\ta\n\t\n\tb");
    }

    #[test]
    fn filter_keeps_or_deletes_matching_lines() {
        use super::{FilterOptions, filter};
        let text = "INFO a\nERROR b\ndebug c\nerror d\n";
        let keep = FilterOptions {
            pattern: "error".into(),
            ..FilterOptions::default()
        };
        let result = filter(text, &keep).expect("filter");
        assert_eq!(result.text, "ERROR b\nerror d\n");
        assert_eq!((result.matched, result.total), (2, 4));

        let delete = FilterOptions {
            keep: false,
            ignore_case: false,
            ..keep.clone()
        };
        assert_eq!(
            filter(text, &delete).expect("filter").text,
            "INFO a\nERROR b\ndebug c\n"
        );

        let regex = FilterOptions {
            pattern: "^(INFO|debug)".into(),
            regex: true,
            keep: false,
            ..FilterOptions::default()
        };
        assert_eq!(
            filter(text, &regex).expect("filter").text,
            "ERROR b\nerror d\n"
        );
    }

    #[test]
    fn filter_with_an_empty_pattern_changes_nothing_and_bad_regex_errors() {
        use super::{FilterOptions, filter};
        let empty = FilterOptions::default();
        assert_eq!(filter("a\nb\n", &empty).expect("filter").text, "a\nb\n");

        let bad = FilterOptions {
            pattern: "(".into(),
            regex: true,
            ..FilterOptions::default()
        };
        assert_eq!(
            filter("a", &bad).expect_err("error").key,
            "error.invalid_filter_regex"
        );
    }
}
