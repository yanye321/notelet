//! JSON 算子：格式化、压缩、转义、去转义、校验。
//!
//! 格式化与压缩只改动字符串之外的空白，不经过 `serde_json::Value`：`Value` 会打乱 key 顺序、
//! 改写数字写法（`1.10` 变成 `1.1`、大数丢精度）、丢掉重复 key。先用 serde_json 校验语法，
//! 再按词法逐字符改写空白。

use serde::de::IgnoredAny;

use super::{
    InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, ReportItem, TextLocation,
    TextOp,
};

/// 格式化时每级缩进的空格数。
const INDENT: usize = 2;

/// 校验 JSON 语法，错误定位到行列。
pub(super) fn validate(text: &str) -> Result<(), OpError> {
    match serde_json::from_str::<IgnoredAny>(text) {
        Ok(_) => Ok(()),
        Err(error) => {
            let column = char_column(text, error.line(), error.column());
            Err(OpError {
                key: "error.invalid_json",
                args: vec![
                    ("line", error.line().to_string()),
                    ("column", column.to_string()),
                ],
                location: Some(TextLocation {
                    line: error.line(),
                    column,
                }),
            })
        }
    }
}

/// serde_json 的列号按字节计；换算成按字符计的列号（从 1 开始）。
fn char_column(text: &str, line: usize, byte_column: usize) -> usize {
    let Some(line_text) = text.split('\n').nth(line.saturating_sub(1)) else {
        return byte_column;
    };
    let mut end = byte_column.min(line_text.len());
    while !line_text.is_char_boundary(end) {
        end -= 1;
    }
    line_text[..end].chars().count().max(1)
}

/// 按词法改写空白。`pretty` 为真时换行缩进，否则去掉所有字符串之外的空白。
/// 调用前必须已通过 [`validate`]。
fn rewrite(text: &str, pretty: bool) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = text.chars().peekable();

    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth * INDENT));
    };

    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            ' ' | '\t' | '\n' | '\r' => {}
            '{' | '[' => {
                out.push(ch);
                // 空对象、空数组保持在一行：`{}`、`[]`。
                while chars.peek().is_some_and(|next| next.is_ascii_whitespace()) {
                    chars.next();
                }
                let close = if ch == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    out.push(close);
                    chars.next();
                    continue;
                }
                depth += 1;
                if pretty {
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if pretty {
                    newline(&mut out, depth);
                }
                out.push(ch);
            }
            ',' => {
                out.push(ch);
                if pretty {
                    newline(&mut out, depth);
                }
            }
            ':' => {
                out.push(ch);
                if pretty {
                    out.push(' ');
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// JSON 格式化：两个空格缩进。
pub struct JsonFormat;

impl TextOp for JsonFormat {
    fn id(&self) -> &'static str {
        "json_format"
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Structured
    }

    fn label_key(&self) -> &'static str {
        "op.json_format"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        validate(input.text)?;
        let mut text = rewrite(input.text, true);
        if input.text.ends_with('\n') {
            text.push('\n');
        }
        Ok(OpOutput::replace(text))
    }
}

/// JSON 压缩：去掉字符串之外的空白。
pub struct JsonMinify;

impl TextOp for JsonMinify {
    fn id(&self) -> &'static str {
        "json_minify"
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Structured
    }

    fn label_key(&self) -> &'static str {
        "op.json_minify"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        validate(input.text)?;
        Ok(OpOutput::replace(rewrite(input.text, false)))
    }
}

/// JSON 校验：通过时在状态栏报告，失败时报错并给出行列。
pub struct JsonValidate;

impl TextOp for JsonValidate {
    fn id(&self) -> &'static str {
        "json_validate"
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Structured
    }

    fn label_key(&self) -> &'static str {
        "op.json_validate"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        validate(input.text)?;
        Ok(OpOutput::Report {
            items: vec![ReportItem {
                key: "report.json_valid",
                value: String::new(),
            }],
        })
    }
}

/// 转义：把任意文本变成 JSON 字符串字面量的内容（不加两端引号）。
pub struct JsonEscape;

impl TextOp for JsonEscape {
    fn id(&self) -> &'static str {
        "json_escape"
    }

    fn label_key(&self) -> &'static str {
        "op.json_escape"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Selection
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let quoted =
            serde_json::to_string(input.text).map_err(|_| OpError::new("error.invalid_input"))?;
        Ok(OpOutput::replace(&quoted[1..quoted.len() - 1]))
    }
}

/// 去转义：输入可以是带引号的 JSON 字符串字面量，也可以是去掉引号的内容。
pub struct JsonUnescape;

impl TextOp for JsonUnescape {
    fn id(&self) -> &'static str {
        "json_unescape"
    }

    fn label_key(&self) -> &'static str {
        "op.json_unescape"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Selection
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let trimmed = input.text.trim();
        let literal = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            trimmed.to_string()
        } else {
            format!("\"{}\"", input.text)
        };
        let text: String = serde_json::from_str(&literal)
            .map_err(|_| OpError::new("error.invalid_json_string"))?;
        Ok(OpOutput::replace(text))
    }
}

/// 宽松去转义：只还原常见的反斜杠写法，不要求整体是合法的 JSON 字符串。
///
/// 处理 `\n \r \t \0 \" \' \/ \\ \<空格>`、`\xHH` 与 `\uXXXX`；别的反斜杠序列原样保留，不报错。
/// 适合 YAML 双引号串（如 kubectl 输出）这类夹着 `\ ` 或没转义引号的文本。
pub struct UnescapeLoose;

impl TextOp for UnescapeLoose {
    fn id(&self) -> &'static str {
        "unescape_loose"
    }

    fn label_key(&self) -> &'static str {
        "op.unescape_loose"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Selection
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        Ok(OpOutput::replace(unescape_loose(input.text)))
    }
}

/// 见 [`UnescapeLoose`]。
fn unescape_loose(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }

        let Some(&next) = chars.peek() else {
            out.push('\\');
            break;
        };
        let simple = match next {
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            '0' => Some('\0'),
            '"' | '\'' | '/' | '\\' | ' ' => Some(next),
            _ => None,
        };
        if let Some(simple) = simple {
            out.push(simple);
            chars.next();
            continue;
        }

        let digits = match next {
            'x' => 2,
            'u' => 4,
            _ => 0,
        };
        let mut ahead = chars.clone();
        ahead.next();
        let hex: String = ahead.by_ref().take(digits).collect();
        let decoded = (digits > 0 && hex.len() == digits)
            .then(|| u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32))
            .flatten();
        match decoded {
            Some(decoded) => {
                out.push(decoded);
                chars = ahead;
            }
            None => out.push('\\'),
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::{JsonEscape, JsonFormat, JsonMinify, JsonUnescape, JsonValidate};
    use crate::textops::testing::{FixedEnv, replace_text as run};
    use crate::textops::{OpInput, OpOutput, OpParams, TextOp};

    fn apply(op: &dyn TextOp, text: &str) -> Result<OpOutput, crate::textops::OpError> {
        op.apply(OpInput {
            text,
            params: &OpParams::default(),
            env: &FixedEnv,
        })
    }

    #[test]
    fn format_indents_and_keeps_order_numbers_and_duplicates() {
        let input = r#"{"b":1.10,"a":[1,2,{}],"big":12345678901234567890,"a":"x, y: {z}","e":[]}"#;
        let expected = "{\n  \"b\": 1.10,\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"big\": 12345678901234567890,\n  \"a\": \"x, y: {z}\",\n  \"e\": []\n}";
        assert_eq!(run(&JsonFormat, input), expected);
    }

    #[test]
    fn format_handles_escaped_quotes_and_keeps_trailing_newline() {
        let input = "[\"a\\\"b\", \"c\\\\\"]\n";
        assert_eq!(
            run(&JsonFormat, input),
            "[\n  \"a\\\"b\",\n  \"c\\\\\"\n]\n"
        );
    }

    #[test]
    fn minify_removes_whitespace_outside_strings() {
        let input = "{\n  \"a b\" : [ 1 , 2 ],\n  \"c\": \"  x  \"\n}\n";
        assert_eq!(run(&JsonMinify, input), r#"{"a b":[1,2],"c":"  x  "}"#);
    }

    #[test]
    fn minify_then_format_round_trips() {
        let pretty = "{\n  \"k\": [\n    true,\n    null\n  ]\n}";
        assert_eq!(run(&JsonFormat, &run(&JsonMinify, pretty)), pretty);
    }

    #[test]
    fn invalid_json_reports_line_and_column() {
        let error = apply(&JsonFormat, "{\n  \"a\": 1,\n  \"b\" 2\n}").expect_err("invalid");
        assert_eq!(error.key, "error.invalid_json");
        let location = error.location.expect("location");
        assert_eq!(location.line, 3);
        assert!(location.column > 0);
    }

    #[test]
    fn error_column_counts_characters() {
        // 「中文」占 6 个字节、2 个字符；错误出在 `x` 上：按字节是第 11 列，按字符是第 7 列。
        let error = apply(&JsonFormat, "[\"中文\" x]").expect_err("invalid");
        assert_eq!(error.location.expect("location").column, 7);
    }

    #[test]
    fn validate_reports_success() {
        let output = apply(&JsonValidate, "[1, 2]").expect("valid");
        assert!(matches!(output, OpOutput::Report { .. }));
        assert!(apply(&JsonValidate, "[1, 2").is_err());
    }

    #[test]
    fn escape_and_unescape_round_trip() {
        let raw = "line 1\n\"quoted\"\t中文\\";
        let escaped = run(&JsonEscape, raw);
        assert_eq!(escaped, "line 1\\n\\\"quoted\\\"\\t中文\\\\");
        assert_eq!(run(&JsonUnescape, &escaped), raw);
        assert_eq!(run(&JsonUnescape, &format!("\"{escaped}\"")), raw);
    }

    #[test]
    fn loose_unescape_handles_yaml_double_quoted_text() {
        use super::UnescapeLoose;
        let input = r#"a\n\ \ b \"q\" \\ \x41\u4e2d \q \"#;
        assert_eq!(run(&UnescapeLoose, input), "a\n  b \"q\" \\ A中 \\q \\");
    }
    #[test]
    fn unescape_rejects_broken_escapes() {
        let error = apply(&JsonUnescape, "bad \\x escape").expect_err("invalid");
        assert_eq!(error.key, "error.invalid_json_string");
    }
}
