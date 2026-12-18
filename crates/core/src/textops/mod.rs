//! 文本处理算子：全部是纯函数，输入文本、输出新文本与新选区，因此可以链式执行。
//!
//! 调用方（UI 层）的职责：按 [`OpScope`] 取到输入范围，调用 [`TextOp::apply`]，
//! 再按 [`ReplaceMode`] 写回编辑器并重新选中 `selection`。撤销栈合并为一步。

mod case;
mod lines;

use std::ops::Range;

/// 算子期望的输入范围。没有选区时，由调用方按此决定取当前行还是整篇。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpScope {
    /// 只处理选区；没有选区时不可用。
    Selection,
    /// 没有选区时取当前行。
    Line,
    /// 没有选区时取整篇。
    Document,
}

/// 输出写回编辑器的方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceMode {
    /// 替换选区（或按 [`OpScope`] 取到的范围）。
    ReplaceSelection,
    /// 替换整篇。
    ReplaceAll,
    /// 在新标签中打开。
    NewTab,
}

/// 算子输出：新文本、处理后的选区、写回方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpOutput {
    pub text: String,
    /// 处理后重新选中的范围；`None` 表示沿用原选区。
    pub selection: Option<Range<usize>>,
    pub mode: ReplaceMode,
}

impl OpOutput {
    /// 替换输入并全选输出。
    pub fn replaced(text: impl Into<String>) -> Self {
        let text = text.into();
        let selection = Some(0..text.len());
        Self {
            text,
            selection,
            mode: ReplaceMode::ReplaceSelection,
        }
    }
}

/// 算子错误，`message` 是面向用户的可读原因。
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct OpError(pub String);

/// 算子的返回类型。
pub type OpResult = Result<OpOutput, OpError>;

/// 文本处理算子。
pub trait TextOp: Send + Sync {
    /// 稳定标识，用于快捷键绑定与设置持久化。
    fn id(&self) -> &'static str;
    /// 文案键，必须在 `zh-CN` 与 `en-US` 两份词条里同时存在。
    fn label_key(&self) -> &'static str;
    /// 输入范围。
    fn scope(&self) -> OpScope;
    /// 执行算子。
    fn apply(&self, input: &str) -> OpResult;
}

/// 默认算子注册表，顺序即菜单顺序。
pub fn registry() -> Vec<Box<dyn TextOp>> {
    vec![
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
mod tests {
    use super::{join_lines, split_lines};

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
}
