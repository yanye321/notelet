//! 行级算子：去重、排序、反转、删除空行、去除首尾空白。行结构保持不变。

use super::{OpOutput, OpResult, OpScope, TextOp, join_lines, split_lines};

/// 对输入的每一行做转换，输出全选。
fn transform(input: &str, f: impl FnOnce(Vec<&str>) -> Vec<String>) -> OpResult {
    let (lines, trailing) = split_lines(input);
    Ok(OpOutput::replaced(join_lines(&f(lines), trailing)))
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

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: &str) -> OpResult {
        transform(input, |lines| {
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

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: &str) -> OpResult {
        transform(input, |mut lines| {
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

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: &str) -> OpResult {
        transform(input, |lines| {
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

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: &str) -> OpResult {
        transform(input, |lines| {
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

    fn scope(&self) -> OpScope {
        OpScope::Line
    }

    fn apply(&self, input: &str) -> OpResult {
        transform(input, |lines| {
            lines.iter().map(|line| line.trim().to_owned()).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{DedupeLines, RemoveEmptyLines, ReverseLines, SortLines, TextOp, TrimLines};
    use crate::textops::{ReplaceMode, registry};

    fn run(op: &dyn TextOp, input: &str) -> String {
        let out = op.apply(input).expect("op must succeed");
        assert_eq!(out.selection, Some(0..out.text.len()));
        assert_eq!(out.mode, ReplaceMode::ReplaceSelection);
        out.text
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
    fn registry_ids_are_unique() {
        let ids: Vec<_> = registry().iter().map(|op| op.id()).collect();
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len());
    }
}
