//! 查找与替换的匹配逻辑，参照 Notepad-- / Notepad++ 的三种模式：
//!
//! - 普通：按字面匹配；
//! - 扩展：先解释 `\n`、`\r`、`\t`、`\0`、`\\`、`\xHH`、`\uXXXX`，再按字面匹配；
//! - 正则：`regex` 语法，`^` / `$` 按行匹配。替换里可以用 `$1`、`${name}`、`\1`，也解释上面的转义。
//!
//! 三种模式都编译成一个 `Regex`：字面模式先转义。偏移量都是 UTF-8 字节偏移。

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// 匹配模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    #[default]
    Normal,
    Extended,
    Regex,
}

/// 查找选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SearchOptions {
    pub mode: SearchMode,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// 正则模式下 `.` 也匹配换行。
    pub dot_matches_newline: bool,
}

/// 查找词无法使用的原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    #[error("empty query")]
    Empty,
    /// 正则写错了；带着 `regex` 给出的说明（第一行）。
    #[error("invalid regex: {0}")]
    InvalidRegex(String),
}

/// 编译好的查找词。
#[derive(Debug, Clone)]
pub struct SearchQuery {
    regex: Regex,
    mode: SearchMode,
}

impl SearchQuery {
    pub fn new(query: &str, options: SearchOptions) -> Result<Self, SearchError> {
        if query.is_empty() {
            return Err(SearchError::Empty);
        }

        let pattern = match options.mode {
            SearchMode::Normal => regex::escape(query),
            SearchMode::Extended => regex::escape(&unescape(query, false)),
            SearchMode::Regex => query.to_string(),
        };
        let pattern = if options.whole_word {
            format!(r"\b(?:{pattern})\b")
        } else {
            pattern
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .multi_line(true)
            .dot_matches_new_line(options.mode == SearchMode::Regex && options.dot_matches_newline)
            .build()
            .map_err(|error| {
                let message = error.to_string();
                let last = message
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or_default();
                SearchError::InvalidRegex(last.trim().to_string())
            })?;
        Ok(Self {
            regex,
            mode: options.mode,
        })
    }

    /// `within` 里的匹配，最多 `limit` 个。正则可以匹配空串（如 `^`），空匹配也算。
    /// 只在 `within` 这一段里找：段首段尾对 `^`、`$`、`\b` 来说就是文本的开头结尾。
    pub fn find_all(&self, text: &str, within: Range<usize>, limit: usize) -> Vec<Range<usize>> {
        let within = clamp(text, within);
        let offset = within.start;
        self.regex
            .find_iter(&text[within])
            .map(|found| found.start() + offset..found.end() + offset)
            .take(limit)
            .collect()
    }

    /// 匹配 `found` 的替换结果。正则模式下展开 `$1` 这类引用；`found` 不是一个匹配时按字面替换。
    pub fn replacement_for(&self, text: &str, found: Range<usize>, replacement: &str) -> String {
        match self.mode {
            SearchMode::Normal => replacement.to_string(),
            SearchMode::Extended => unescape(replacement, false),
            SearchMode::Regex => {
                let template = unescape(replacement, true);
                let captures = text
                    .get(found.clone())
                    .and_then(|matched| self.regex.captures(matched))
                    .filter(|captures| {
                        captures.get(0).map(|whole| whole.len()) == Some(found.len())
                    });
                match captures {
                    Some(captures) => {
                        let mut out = String::new();
                        captures.expand(&template, &mut out);
                        out
                    }
                    None => template,
                }
            }
        }
    }

    /// 替换 `within` 里的全部匹配。返回实际改动的范围（第一个匹配的起点到最后一个的终点）、
    /// 这段的新文本与替换的个数；没有匹配时为 `None`。整段一次写回，撤销是一步。
    pub fn replace_all(
        &self,
        text: &str,
        within: Range<usize>,
        replacement: &str,
    ) -> Option<(Range<usize>, String, usize)> {
        let matches = self.find_all(text, within, usize::MAX);
        let first = matches.first()?.start;
        let last = matches.last()?.end;

        let mut out = String::new();
        let mut cursor = first;
        for found in &matches {
            out.push_str(&text[cursor..found.start]);
            out.push_str(&self.replacement_for(text, found.clone(), replacement));
            cursor = found.end;
        }
        out.push_str(&text[cursor..last]);
        Some((first..last, out, matches.len()))
    }
}

/// 把范围裁到文本长度内并对齐字符边界。
fn clamp(text: &str, range: Range<usize>) -> Range<usize> {
    let mut end = range.end.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut start = range.start.min(end);
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    start..end
}

/// 解释扩展转义：`\n`、`\r`、`\t`、`\0`、`\\`、`\xHH`、`\uXXXX`。认不出的转义原样保留。
/// `for_regex` 时（正则模式的替换串）`\1`–`\9` 改写成 `${1}`–`${9}`，`$` 原样保留给 `expand`。
pub(crate) fn unescape(input: &str, for_regex: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(&next) = chars.peek() else {
            out.push('\\');
            break;
        };
        match next {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\\' => out.push('\\'),
            '1'..='9' if for_regex => {
                out.push_str("${");
                out.push(next);
                out.push('}');
            }
            'x' | 'u' => {
                let digits = if next == 'x' { 2 } else { 4 };
                let hex: String = chars.clone().skip(1).take(digits).collect();
                let decoded = (hex.len() == digits)
                    .then(|| u32::from_str_radix(&hex, 16).ok())
                    .flatten()
                    .and_then(char::from_u32);
                match decoded {
                    Some(decoded) => {
                        out.push(decoded);
                        for _ in 0..digits {
                            chars.next();
                        }
                    }
                    None => {
                        out.push('\\');
                        out.push(next);
                    }
                }
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
        chars.next();
    }
    out
}

/// 一处匹配所在的行，供「在所有标签中查找」的结果列表显示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineHit {
    pub range: Range<usize>,
    /// 行号，从 1 开始。
    pub line: usize,
    /// 匹配所在行的内容：去掉首尾空白，过长时只留匹配附近的一段。
    pub preview: String,
}

/// 预览里匹配之前最多保留的字节数；单行很长（压缩后的 JSON）时不扫整行。
const PREVIEW_BEFORE: usize = 60;
/// 预览里匹配之后最多保留的字节数。
const PREVIEW_AFTER: usize = 120;

/// 给一批匹配（按位置升序）算出行号与所在行的预览。整篇文本只扫一遍换行符。
pub fn line_hits(text: &str, matches: &[Range<usize>]) -> Vec<LineHit> {
    let mut hits = Vec::with_capacity(matches.len());
    let (mut line, mut counted) = (1, 0);
    for range in matches {
        let start = range.start.min(text.len());
        if start > counted {
            line += text[counted..start].matches('\n').count();
            counted = start;
        }

        let from = floor_boundary(text, start.saturating_sub(PREVIEW_BEFORE));
        let line_start = text[from..start]
            .rfind('\n')
            .map_or(from, |index| from + index + 1);
        let to = floor_boundary(text, (start + PREVIEW_AFTER).min(text.len()));
        let line_end = text[start..to].find('\n').map_or(to, |index| start + index);
        let mut preview = text[line_start..line_end].trim().to_string();
        if line_start > 0 && !text[..line_start].ends_with('\n') {
            preview.insert(0, '…');
        }
        if line_end < text.len() && !text[line_end..].starts_with('\n') {
            preview.push('…');
        }
        hits.push(LineHit {
            range: range.clone(),
            line,
            preview,
        });
    }
    hits
}

/// 不大于 `offset` 的最近字符边界。
fn floor_boundary(text: &str, mut offset: usize) -> usize {
    offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}
#[cfg(test)]
mod tests {
    use super::{SearchError, SearchMode, SearchOptions, SearchQuery, line_hits, unescape};

    fn options(mode: SearchMode) -> SearchOptions {
        SearchOptions {
            mode,
            ..SearchOptions::default()
        }
    }

    fn find(query: &str, options: SearchOptions, text: &str) -> Vec<&'static str> {
        let query = SearchQuery::new(query, options).expect("query");
        query
            .find_all(text, 0..text.len(), 100)
            .into_iter()
            .map(|range| &*text[range].to_string().leak())
            .collect()
    }

    #[test]
    fn normal_mode_is_literal_and_case_insensitive_by_default() {
        assert_eq!(
            find("a.b", options(SearchMode::Normal), "a.b A.B axb"),
            ["a.b", "A.B"]
        );
        let sensitive = SearchOptions {
            case_sensitive: true,
            ..options(SearchMode::Normal)
        };
        assert_eq!(find("a.b", sensitive, "a.b A.B"), ["a.b"]);
    }

    #[test]
    fn extended_mode_understands_escapes() {
        assert_eq!(
            unescape(r"a\tb\nc\\d\x41\u4e2d\q", false),
            "a\tb\nc\\dA中\\q"
        );
        assert_eq!(
            find(r"x\ny", options(SearchMode::Extended), "x\ny x y"),
            ["x\ny"]
        );
    }

    #[test]
    fn whole_word_skips_partial_matches() {
        let whole = SearchOptions {
            whole_word: true,
            ..options(SearchMode::Normal)
        };
        assert_eq!(find("cat", whole, "cat concat cat."), ["cat", "cat"]);
    }

    #[test]
    fn regex_mode_matches_per_line_and_expands_groups() {
        let text = "id=1\nid=22\n";
        let query = SearchQuery::new(r"^id=(\d+)$", options(SearchMode::Regex)).expect("regex");
        let (range, replaced, count) = query
            .replace_all(text, 0..text.len(), r"$1:\1\t")
            .expect("matches");
        assert_eq!(count, 2);
        assert_eq!(range, 0..10);
        assert_eq!(replaced, "1:1\t\n22:22\t");
    }

    #[test]
    fn dot_matches_newline_only_when_asked() {
        let text = "a\nb";
        assert!(find("a.b", options(SearchMode::Regex), text).is_empty());
        let dot_all = SearchOptions {
            dot_matches_newline: true,
            ..options(SearchMode::Regex)
        };
        assert_eq!(find("a.b", dot_all, text), ["a\nb"]);
    }

    #[test]
    fn find_all_stays_inside_the_range() {
        let query = SearchQuery::new("a", options(SearchMode::Normal)).expect("query");
        assert_eq!(query.find_all("aaaa", 1..3, 100), [1..2, 2..3]);
    }

    #[test]
    fn errors_for_empty_and_invalid_queries() {
        assert_eq!(
            SearchQuery::new("", options(SearchMode::Normal)).map(|_| ()),
            Err(SearchError::Empty)
        );
        assert!(matches!(
            SearchQuery::new("(", options(SearchMode::Regex)),
            Err(SearchError::InvalidRegex(_))
        ));
        // 普通模式下的 `(` 只是一个字符。
        assert!(SearchQuery::new("(", options(SearchMode::Normal)).is_ok());
    }

    #[test]
    fn line_hits_report_line_numbers_and_previews() {
        let text = "alpha\n  beta foo\ngamma\nfoo end\n";
        let query = SearchQuery::new("foo", SearchOptions::default()).expect("query");
        let matches = query.find_all(text, 0..text.len(), 10);
        let hits = line_hits(text, &matches);

        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].line, hits[0].preview.as_str()), (2, "beta foo"));
        assert_eq!((hits[1].line, hits[1].preview.as_str()), (4, "foo end"));
        assert_eq!(&text[hits[1].range.clone()], "foo");
    }

    #[test]
    fn line_hits_trim_very_long_lines_on_char_boundaries() {
        let text = format!("{}needle{}", "中".repeat(100), "文".repeat(200));
        let start = text.find("needle").expect("needle");
        let found: Vec<_> = std::iter::once(start..start + 6).collect();
        let hits = line_hits(&text, &found);

        assert_eq!(hits[0].line, 1);
        assert!(hits[0].preview.starts_with('…') && hits[0].preview.ends_with('…'));
        assert!(hits[0].preview.contains("needle"));
        assert!(hits[0].preview.len() < 300);
    }
}
