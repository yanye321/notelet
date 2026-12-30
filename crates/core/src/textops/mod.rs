//! 文本处理算子：全部是纯函数，输入选中的文本，输出新文本与新选区或一条可展示的结果，
//! 因此可以链式执行。时间、时区与随机数从 [`OpEnv`] 取，不直接调用系统接口。
//!
//! 调用方（UI 层）的职责：按 [`OpScope`] 取到输入范围，调用 [`TextOp::apply`]，
//! 再按 [`OpOutput`] 的类型写回编辑器、展示结果或新建标签。写回时撤销栈合并为一步。
//! 多光标时每个选区独立执行一次，从文档末尾往前写回；`Report` 只取主选区。

mod arrange;
mod case;
mod convert;
mod csv;
mod encode;
mod env;
mod generate;
mod hash;
mod json;
mod jwt;
mod lines;
mod time;

use std::ops::Range;

pub use arrange::{DropAt, arrange, category_of, move_tool};
pub use env::{OpEnv, SystemEnv};
pub use lines::{
    AffixOptions, FilterOptions, Filtered, JoinOptions, JoinQuote, JoinWrap, SplitOptions, affix,
    filter, join, split,
};
pub use time::{TIME_FORMAT_DATETIME, TIME_FORMAT_ISO, format_local_time};

/// 算子期望的输入范围。没有选区时，由调用方按此决定取当前行还是整篇。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpScope {
    /// 只处理选区；没有选区时不可用。
    Selection,
    /// 没有选区时取当前行。
    Line,
    /// 没有选区时取整篇。
    Document,
    /// 不读文本，结果插入光标处，如 UUID、随机串。
    Cursor,
}

/// 算子参数，来自设置。所有字段都有默认值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpParams {
    /// 「插入当前时间」的格式，strftime 写法；空串按 ISO 8601。
    pub time_format: String,
    /// 「合并行…」的参数。
    pub join: JoinOptions,
    /// 「拆分行…」的参数。
    pub split: SplitOptions,
    /// 「加前缀 / 后缀…」的参数。
    pub affix: AffixOptions,
    /// 「保留 / 删除含某文本的行…」的参数。
    pub filter: FilterOptions,
}

impl Default for OpParams {
    fn default() -> Self {
        Self {
            time_format: TIME_FORMAT_ISO.to_string(),
            join: JoinOptions::default(),
            split: SplitOptions::default(),
            affix: AffixOptions::default(),
            filter: FilterOptions::default(),
        }
    }
}

/// 算子输入。
pub struct OpInput<'a> {
    /// 按 [`OpScope`] 取到的文本；[`OpScope::Cursor`] 时为空串。
    pub text: &'a str,
    pub params: &'a OpParams,
    pub env: &'a dyn OpEnv,
}

/// 展示类结果中的一项：词条键加上值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportItem {
    pub key: &'static str,
    pub value: String,
}

/// 算子输出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpOutput {
    /// 替换输入范围。`selection` 相对 `text` 的起点；`None` 表示选中全部新文本。
    Replace {
        text: String,
        selection: Option<Range<usize>>,
    },
    /// 插入光标处，插入后选中插入的内容。
    Insert { text: String },
    /// 只展示，不改文本：统计、时间戳换算、校验通过等。
    Report { items: Vec<ReportItem> },
    /// 在新标签中打开，如导出的补丁。
    NewTab {
        text: String,
        language: Option<String>,
    },
}

impl OpOutput {
    /// 替换输入并选中全部新文本。
    pub fn replace(text: impl Into<String>) -> Self {
        Self::Replace {
            text: text.into(),
            selection: None,
        }
    }
}

/// 选中一部分时去掉输入两端多选的内容，只处理中间那段，去掉的部分留在原文里。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTrim {
    /// 原样处理，如转义、编码：选进去的符号可能是有意的。
    None,
    /// 去掉两端空白与结尾的 `,`、`;`：从大 JSON 里选一段数组或对象时常连带后面的逗号。
    Structured,
    /// 在 `Structured` 之外再去掉包住整段的一对双引号或单引号，如选中 `"aGk=",` 做 Base64 解码。
    Token,
}

/// 按 `trim` 算出 `text` 里真正要处理的那段。去完为空时返回原范围，交给算子报错。
pub fn trim_range(text: &str, trim: InputTrim) -> Range<usize> {
    let full = 0..text.len();
    if trim == InputTrim::None {
        return full;
    }

    let mut start = text.len() - text.trim_start().len();
    let mut end = text.trim_end().len();
    while end > start && matches!(text.as_bytes()[end - 1], b',' | b';') {
        end = text[..end - 1].trim_end().len();
    }
    if trim == InputTrim::Token && end >= start + 2 {
        let (first, last) = (text.as_bytes()[start], text.as_bytes()[end - 1]);
        if first == last && matches!(first, b'"' | b'\'') {
            start += 1;
            end -= 1;
        }
    }

    if start >= end {
        return full;
    }
    start..end
}

/// 文本中的位置，行与列都从 1 开始，列按字符计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLocation {
    pub line: usize,
    pub column: usize,
}

/// 算子错误。只给词条键与插值参数，面向用户的文案由 UI 层经 `i18n` 渲染。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{key}")]
pub struct OpError {
    pub key: &'static str,
    pub args: Vec<(&'static str, String)>,
    pub location: Option<TextLocation>,
}

impl OpError {
    /// 只有词条键的错误。
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
            location: None,
        }
    }
}

/// 算子的返回类型。
pub type OpResult = Result<OpOutput, OpError>;

/// 算子的分类：右键菜单里的子菜单、命令面板里的分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpCategory {
    Json,
    Encode,
    Time,
    /// 排序与去重。
    Sort,
    /// 合并与拆分。
    JoinSplit,
    /// 其余行编辑：反转、去空行、加前缀后缀、按文本过滤等。
    Lines,
    Case,
    Generate,
}

impl OpCategory {
    /// 全部分类，顺序即菜单顺序。
    pub const ALL: [Self; 8] = [
        Self::Json,
        Self::Encode,
        Self::Time,
        Self::Sort,
        Self::JoinSplit,
        Self::Lines,
        Self::Case,
        Self::Generate,
    ];

    /// 存进设置的稳定名字。
    pub fn key(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Encode => "encode",
            Self::Time => "time",
            Self::Sort => "sort",
            Self::JoinSplit => "join_split",
            Self::Lines => "lines",
            Self::Case => "case",
            Self::Generate => "generate",
        }
    }

    /// [`Self::key`] 的反过来；认不出时为 `None`。
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|category| category.key() == key)
    }

    /// 分类名称的词条键。
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Json => "menu.group_json",
            Self::Encode => "menu.group_encode",
            Self::Time => "menu.group_time",
            Self::Sort => "menu.group_sort",
            Self::JoinSplit => "menu.group_join_split",
            Self::Lines => "menu.group_lines",
            Self::Case => "menu.group_case",
            Self::Generate => "menu.group_generate",
        }
    }
}

/// 文本处理算子。
pub trait TextOp: Send + Sync {
    /// 稳定标识，用于快捷键绑定与设置持久化。
    fn id(&self) -> &'static str;
    /// 文案键，必须在 `zh-CN` 与 `en-US` 两份词条里同时存在。
    fn label_key(&self) -> &'static str;
    /// 所属分类。
    fn category(&self) -> OpCategory;
    /// 输入范围。
    fn scope(&self) -> OpScope;
    /// 结果的语言，如转成 YAML 的算子是 `yaml`。整篇草稿处理后，标签的语言跟着改。
    fn output_language(&self) -> Option<&'static str> {
        None
    }
    /// 选中的只是文档的一部分时，结果是否进结果面板（复制 / 替换原文 / 新标签），而不是原地替换。
    /// 用于换一种表示的算子，如从大 JSON 里选一段转 YAML、取一段转 Base64。
    fn panel_for_partial(&self) -> bool {
        false
    }
    /// 选中一部分时，输入两端要去掉哪些多选的内容。
    fn input_trim(&self) -> InputTrim {
        InputTrim::None
    }
    /// 展示类结果的每一项能否替换原文（只在有选区时提供），如时间戳换算、哈希。
    fn report_replaces_input(&self) -> bool {
        false
    }
    /// 执行算子。
    fn apply(&self, input: OpInput<'_>) -> OpResult;
}

/// 默认算子注册表，顺序即菜单与命令面板里的顺序。
pub fn registry() -> Vec<Box<dyn TextOp>> {
    vec![
        Box::new(json::JsonFormat),
        Box::new(json::JsonMinify),
        Box::new(json::JsonValidate),
        Box::new(json::JsonEscape),
        Box::new(json::JsonUnescape),
        Box::new(json::UnescapeLoose),
        Box::new(convert::JsonToYaml),
        Box::new(convert::JsonToToml),
        Box::new(convert::YamlToJson),
        Box::new(convert::YamlToToml),
        Box::new(convert::TomlToJson),
        Box::new(convert::TomlToYaml),
        Box::new(csv::CsvToJson),
        Box::new(csv::JsonToCsv),
        Box::new(encode::UrlEncode),
        Box::new(encode::UrlDecode),
        Box::new(encode::Base64Encode),
        Box::new(encode::Base64Decode),
        Box::new(encode::HtmlEncode),
        Box::new(encode::HtmlDecode),
        Box::new(jwt::JwtDecode),
        Box::new(hash::Md5Hash),
        Box::new(hash::Sha1Hash),
        Box::new(hash::Sha256Hash),
        Box::new(time::Timestamp),
        Box::new(time::InsertNow),
        Box::new(time::InsertNowCustom),
        Box::new(time::InsertTimestamp),
        Box::new(time::InsertTimestampMillis),
        Box::new(lines::DedupeLines),
        Box::new(lines::DedupeLinesNoCase),
        Box::new(lines::DedupeAdjacentLines),
        Box::new(lines::SortLines),
        Box::new(lines::SortLinesDesc),
        Box::new(lines::SortLinesNoCase),
        Box::new(lines::SortLinesNatural),
        Box::new(lines::SortLinesNumeric),
        Box::new(lines::ReverseLines),
        Box::new(lines::RemoveEmptyLines),
        Box::new(lines::TrimLines),
        Box::new(lines::JoinLines),
        Box::new(lines::JoinLinesClean),
        Box::new(lines::JoinLinesCustom),
        Box::new(lines::SplitLines),
        Box::new(lines::SplitLinesCustom),
        Box::new(lines::AffixLinesCustom),
        Box::new(lines::FilterLinesCustom),
        Box::new(case::UpperCase),
        Box::new(case::LowerCase),
        Box::new(case::SnakeCase),
        Box::new(case::KebabCase),
        Box::new(case::CamelCase),
        Box::new(generate::UuidV4),
        Box::new(generate::UuidV7),
        Box::new(generate::RandomString),
        Box::new(generate::Stats),
    ]
}

/// 按行切分：统一把 `\r\n` 视为行结束符。返回各行，以及原文是否以换行结尾。
pub(crate) fn split_lines(input: &str) -> (Vec<&str>, bool) {
    if input.is_empty() {
        return (Vec::new(), false);
    }
    let trailing = input.ends_with('\n');
    let body = &input[..input.len() - usize::from(trailing)];
    let lines = body
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    (lines, trailing)
}

/// 把各行用 `\n` 拼回；`trailing` 为真时补上结尾换行。
pub(crate) fn join_lines<S: AsRef<str>>(lines: &[S], trailing: bool) -> String {
    let mut out = lines
        .iter()
        .map(|line| line.as_ref())
        .collect::<Vec<_>>()
        .join("\n");
    // 按 `lines` 判断而不是按拼接结果：只有一个空行的输入 "\n" 拼接后为空串，但仍要补回换行。
    if trailing && !lines.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
pub(crate) mod testing {
    use chrono::{DateTime, FixedOffset, Utc};

    use super::{OpEnv, OpError, OpInput, OpOutput, OpParams, TextOp};

    /// 固定时间、时区与随机数的环境，测试结果可重复。
    pub struct FixedEnv;

    impl OpEnv for FixedEnv {
        fn now(&self) -> DateTime<Utc> {
            DateTime::from_timestamp(1_700_000_000, 0).expect("valid timestamp")
        }

        fn local_offset(&self) -> FixedOffset {
            FixedOffset::east_opt(8 * 3600).expect("valid offset")
        }

        fn fill_random(&self, buf: &mut [u8]) -> Result<(), OpError> {
            buf.fill(0x42);
            Ok(())
        }
    }

    /// 用默认参数与 [`FixedEnv`] 执行算子，要求结果是 `Replace` 且选中全部新文本，返回新文本。
    pub fn replace_text(op: &dyn TextOp, text: &str) -> String {
        let params = OpParams::default();
        let input = OpInput {
            text,
            params: &params,
            env: &FixedEnv,
        };
        match op.apply(input).expect("op must succeed") {
            OpOutput::Replace {
                text,
                selection: None,
            } => text,
            other => panic!("unexpected output: {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InputTrim, join_lines, registry, split_lines, trim_range};

    #[test]
    fn split_and_join_round_trip() {
        for input in [
            "",
            "a",
            "a\n",
            "a\nb",
            "a\nb\n",
            "\n",
            "a\r\nb\r\n",
            "a\n\n",
        ] {
            let (lines, trailing) = split_lines(input);
            let expected = input.replace("\r\n", "\n");
            assert_eq!(join_lines(&lines, trailing), expected, "input {input:?}");
        }
    }

    #[test]
    fn crlf_is_normalized_to_lf() {
        let (lines, trailing) = split_lines("a\r\nb\r\n");
        assert_eq!(lines, vec!["a", "b"]);
        assert!(trailing);
    }

    #[test]
    fn registry_ids_are_unique() {
        let ids: Vec<_> = registry().iter().map(|op| op.id()).collect();
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len());
    }

    #[test]
    fn structured_trim_drops_whitespace_and_trailing_separators() {
        let text = "  [1, 2]  ,\n";
        let range = trim_range(text, InputTrim::Structured);
        assert_eq!(&text[range], "[1, 2]");
        assert_eq!(
            &"{\"a\": 1};"[trim_range("{\"a\": 1};", InputTrim::Structured)],
            "{\"a\": 1}"
        );
        // 引号只在 Token 下去掉。
        assert_eq!(
            &"\"aGk=\","[trim_range("\"aGk=\",", InputTrim::Structured)],
            "\"aGk=\""
        );
    }

    #[test]
    fn token_trim_also_drops_one_pair_of_quotes() {
        for (text, core) in [
            ("\"aGk=\",", "aGk="),
            (" 'abc' ", "abc"),
            ("\"\"x\"\"", "\"x\""),
            ("\"abc'", "\"abc'"),
        ] {
            assert_eq!(&text[trim_range(text, InputTrim::Token)], core, "{text:?}");
        }
    }

    #[test]
    fn trim_keeps_the_input_when_nothing_would_be_left() {
        for text in ["", "   ", ",", "\"\""] {
            assert_eq!(
                trim_range(text, InputTrim::Token),
                0..text.len(),
                "{text:?}"
            );
        }
        assert_eq!(trim_range(" a, ", InputTrim::None), 0..4);
    }

    #[test]
    fn panels_are_for_conversions_base64_and_split() {
        let panel: Vec<_> = registry()
            .iter()
            .filter(|op| op.panel_for_partial())
            .map(|op| op.id())
            .collect();
        assert_eq!(
            panel,
            [
                "json_to_yaml",
                "json_to_toml",
                "yaml_to_json",
                "yaml_to_toml",
                "toml_to_json",
                "toml_to_yaml",
                "csv_to_json",
                "json_to_csv",
                "base64_encode",
                "base64_decode",
                "split_lines",
                "split_lines_custom",
            ]
        );
    }
}
