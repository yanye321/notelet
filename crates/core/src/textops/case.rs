//! 大小写算子：整词大写 / 小写，以及 snake_case、kebab-case、camelCase。行结构保持不变。

use super::{OpCategory, OpInput, OpOutput, OpResult, OpScope, TextOp, join_lines, split_lines};

/// 对输入逐行做转换，行结构不变，输出选中全部新文本。
fn per_line(input: &str, f: impl Fn(&str) -> String) -> OpResult {
    let (lines, trailing) = split_lines(input);
    let out: Vec<String> = lines.iter().map(|line| f(line)).collect();
    Ok(OpOutput::replace(join_lines(&out, trailing)))
}

/// 把一行切成单词。边界：非字母数字字符、小写后接大写、连续大写后接「大写 + 小写」。
fn words(line: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;

    for (i, &(byte, ch)) in chars.iter().enumerate() {
        if !ch.is_alphanumeric() {
            if let Some(from) = start.take() {
                out.push(&line[from..byte]);
            }
            continue;
        }
        if start.is_none() {
            start = Some(byte);
            continue;
        }

        let prev = chars[i - 1].1;
        let next = chars.get(i + 1).map(|(_, c)| *c);
        let boundary = (ch.is_uppercase() && prev.is_lowercase())
            || (ch.is_uppercase()
                && prev.is_uppercase()
                && matches!(next, Some(n) if n.is_lowercase()));
        if boundary {
            out.push(&line[start.unwrap_or(byte)..byte]);
            start = Some(byte);
        }
    }

    if let Some(from) = start {
        out.push(&line[from..]);
    }
    out
}

fn joined(line: &str, sep: &str) -> String {
    words(line)
        .iter()
        .copied()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(sep)
}

fn camel(line: &str) -> String {
    let mut out = String::new();
    for (i, word) in words(line).iter().enumerate() {
        let lower = word.to_lowercase();
        if i == 0 {
            out.push_str(&lower);
            continue;
        }
        let mut chars = lower.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

macro_rules! case_op {
    ($name:ident, $id:literal, $key:literal, $f:expr) => {
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                $key
            }

            fn category(&self) -> OpCategory {
                OpCategory::Case
            }

            fn scope(&self) -> OpScope {
                OpScope::Selection
            }

            fn apply(&self, input: OpInput<'_>) -> OpResult {
                per_line(input.text, $f)
            }
        }
    };
}

case_op!(UpperCase, "upper_case", "op.upper_case", |l: &str| {
    l.to_uppercase()
});
case_op!(LowerCase, "lower_case", "op.lower_case", |l: &str| {
    l.to_lowercase()
});
case_op!(SnakeCase, "snake_case", "op.snake_case", |l: &str| joined(
    l, "_"
));
case_op!(KebabCase, "kebab_case", "op.kebab_case", |l: &str| {
    joined(l, "-")
});
case_op!(CamelCase, "camel_case", "op.camel_case", camel);

#[cfg(test)]
mod tests {
    use super::{CamelCase, KebabCase, LowerCase, SnakeCase, UpperCase};
    use crate::textops::testing::replace_text as run;

    #[test]
    fn upper_and_lower_keep_line_structure() {
        assert_eq!(run(&UpperCase, "a\nb\n"), "A\nB\n");
        assert_eq!(run(&LowerCase, "A\r\nB"), "a\nb");
    }

    #[test]
    fn snake_case_splits_words_on_boundaries() {
        assert_eq!(run(&SnakeCase, "Hello World"), "hello_world");
        assert_eq!(run(&SnakeCase, "HTTPServer"), "http_server");
        assert_eq!(run(&SnakeCase, "already_snake"), "already_snake");
        assert_eq!(run(&SnakeCase, "v2 API response"), "v2_api_response");
    }

    #[test]
    fn kebab_case_joins_with_dashes() {
        assert_eq!(run(&KebabCase, "Hello World"), "hello-world");
    }

    #[test]
    fn camel_case_lowercases_the_rest() {
        assert_eq!(run(&CamelCase, "hello world"), "helloWorld");
        assert_eq!(run(&CamelCase, "HTTP server"), "httpServer");
    }

    #[test]
    fn text_without_words_becomes_empty() {
        assert_eq!(run(&SnakeCase, "---"), "");
    }
}
