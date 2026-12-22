//! 文本处理算子：全部是纯函数，输入选中的文本，输出新文本与新选区或一条可展示的结果，
//! 因此可以链式执行。时间、时区与随机数从 [`OpEnv`] 取，不直接调用系统接口。
//!
//! 调用方（UI 层）的职责：按 [`OpScope`] 取到输入范围，调用 [`TextOp::apply`]，
//! 再按 [`OpOutput`] 的类型写回编辑器、展示结果或新建标签。写回时撤销栈合并为一步。
//! 多光标时每个选区独立执行一次，从文档末尾往前写回；`Report` 只取主选区。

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

pub use env::{OpEnv, SystemEnv};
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
}

impl Default for OpParams {
    fn default() -> Self {
        Self {
            time_format: TIME_FORMAT_ISO.to_string(),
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
    Lines,
    Case,
    Generate,
}

impl OpCategory {
    /// 全部分类，顺序即菜单顺序。
    pub const ALL: [Self; 6] = [
        Self::Json,
        Self::Encode,
        Self::Time,
        Self::Lines,
        Self::Case,
        Self::Generate,
    ];

    /// 分类名称的词条键。
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Json => "menu.group_json",
            Self::Encode => "menu.group_encode",
            Self::Time => "menu.group_time",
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
        Box::new(time::InsertTimestamp),
        Box::new(time::InsertTimestampMillis),
        Box::new(lines::DedupeLines),
        Box::new(lines::SortLines),
        Box::new(lines::ReverseLines),
        Box::new(lines::RemoveEmptyLines),
        Box::new(lines::TrimLines),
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
    use super::{join_lines, registry, split_lines};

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
}
