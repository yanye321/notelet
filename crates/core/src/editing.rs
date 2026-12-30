//! 编辑器的行级命令：切换注释、移动行、复制行、删除行、合并行、选中相同的词、跳转到行。
//!
//! 都是纯函数：输入一段文本和其中的光标，输出一次替换（或一组新光标）。一次替换只占一步撤销。
//! 调用方可以只传文档的一部分，只要包含光标所在的所有行，以及上下各一整行（移动、删除行时用到）。
//!
//! 偏移量是 UTF-8 字节偏移，行以 `\n` 结束（编辑器内部统一用 `\n`）。

use std::ops::Range;

use crate::session::CaretState;

/// 一次替换：把 `range` 换成 `text`，之后的光标是 `carets`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    pub range: Range<usize>,
    pub text: String,
    /// 替换后的光标，基于替换后的整段文本，主光标在前。
    pub carets: Vec<CaretState>,
}

/// 一种语言的注释写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentStyle {
    /// 行注释，如 `//`。
    Line(&'static str),
    /// 每行首尾各加一个标记，如 `<!--` 与 `-->`。
    Block(&'static str, &'static str),
}

/// 语言的注释写法。纯文本与 JSON 没有注释，返回 `None`。
pub fn comment_style(language: &str) -> Option<CommentStyle> {
    match language {
        "rust" | "go" | "javascript" | "typescript" | "java" | "c" | "cpp" | "php" => {
            Some(CommentStyle::Line("//"))
        }
        // INI 的 `;` 和 `#` 都是注释；`.conf`、`.env`、`.properties` 多用 `#`。
        "python" | "yaml" | "toml" | "ini" | "bash" | "powershell" | "make" | "cmake" => {
            Some(CommentStyle::Line("#"))
        }
        "batch" => Some(CommentStyle::Line("REM")),
        "sql" | "lua" => Some(CommentStyle::Line("--")),
        "html" | "markdown" => Some(CommentStyle::Block("<!--", "-->")),
        "css" => Some(CommentStyle::Block("/*", "*/")),
        _ => None,
    }
}

/// 文本的行索引。
struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, starts }
    }

    fn count(&self) -> usize {
        self.starts.len()
    }

    fn row_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset) - 1
    }

    fn start(&self, row: usize) -> usize {
        self.starts[row]
    }

    /// 行尾，不含 `\n`。
    fn end(&self, row: usize) -> usize {
        self.starts
            .get(row + 1)
            .map_or(self.text.len(), |next| next - 1)
    }

    fn line(&self, row: usize) -> &'a str {
        &self.text[self.start(row)..self.end(row)]
    }

    /// 第 `first` 到 `last` 行（含）的文本，不含最后的 `\n`。
    fn block(&self, first: usize, last: usize) -> &'a str {
        &self.text[self.start(first)..self.end(last)]
    }

    /// `offset` 在所在行里是第几个字符。
    fn column(&self, offset: usize) -> usize {
        let start = self.start(self.row_of(offset));
        self.text[start..offset].chars().count()
    }

    /// 第 `row` 行第 `column` 个字符处的偏移，超出行尾时停在行尾。
    fn offset_at(&self, row: usize, column: usize) -> usize {
        let start = self.start(row);
        let line = self.line(row);
        start
            + line
                .char_indices()
                .nth(column)
                .map_or(line.len(), |(i, _)| i)
    }
}

/// 光标覆盖的行块，每块是 `(首行, 末行)`，按行号排序。重叠的块总会合并，
/// `merge_adjacent` 时紧挨着的块也合并。
///
/// 选区止于某行行首时不算覆盖那一行，与 VS Code 一致。
fn row_blocks(lines: &Lines, carets: &[CaretState], merge_adjacent: bool) -> Vec<(usize, usize)> {
    let mut blocks: Vec<(usize, usize)> = carets
        .iter()
        .map(|caret| {
            let (start, end) = ordered(caret);
            let first = lines.row_of(start);
            let mut last = lines.row_of(end);
            if end > start && last > first && end == lines.start(last) {
                last -= 1;
            }
            (first, last)
        })
        .collect();
    blocks.sort_unstable();

    let gap = usize::from(merge_adjacent);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
    for (first, last) in blocks {
        match merged.last_mut() {
            Some(prev) if first <= prev.1 + gap => prev.1 = prev.1.max(last),
            _ => merged.push((first, last)),
        }
    }
    merged
}

/// 光标所在的块的下标。
fn block_of(blocks: &[(usize, usize)], lines: &Lines, caret: &CaretState) -> usize {
    let row = lines.row_of(ordered(caret).0);
    blocks.partition_point(|&(_, last)| last < row)
}

fn ordered(caret: &CaretState) -> (usize, usize) {
    if caret.anchor <= caret.offset {
        (caret.anchor, caret.offset)
    } else {
        (caret.offset, caret.anchor)
    }
}

/// 把光标的两端按 `map` 换算，方向不变。
fn map_caret(caret: &CaretState, mut map: impl FnMut(usize, bool) -> usize) -> CaretState {
    if caret.is_caret() {
        return CaretState::at(map(caret.offset, true));
    }
    let (start, end) = ordered(caret);
    let (start, end) = (map(start, false), map(end, true));
    if caret.anchor <= caret.offset {
        CaretState {
            anchor: start,
            offset: end,
        }
    } else {
        CaretState {
            anchor: end,
            offset: start,
        }
    }
}

/// 把按文本顺序排列、互不重叠的若干替换合成一次替换。
fn compose(text: &str, edits: &[(Range<usize>, String)], carets: Vec<CaretState>) -> LineEdit {
    let start = edits[0].0.start;
    let end = edits[edits.len() - 1].0.end;
    let mut out = String::new();
    let mut at = start;
    for (range, replacement) in edits {
        out.push_str(&text[at..range.start]);
        out.push_str(replacement);
        at = range.end;
    }
    out.push_str(&text[at..end]);

    LineEdit {
        range: start..end,
        text: out,
        carets,
    }
}

/// 旧偏移在替换后的位置。插入点正好在 `offset` 时，`after_insert` 决定光标落在插入内容之后还是之前；
/// 落在被删除范围里的偏移移到替换内容的末尾。
fn map_offset(edits: &[(Range<usize>, String)], offset: usize, after_insert: bool) -> usize {
    let mut shift = 0isize;
    for (range, replacement) in edits {
        let delta = replacement.len() as isize - range.len() as isize;
        if range.start > offset || (range.is_empty() && range.start == offset && !after_insert) {
            break;
        }
        if range.end <= offset {
            shift += delta;
            continue;
        }
        let inside = (offset - range.start).min(replacement.len());
        return (range.start as isize + shift) as usize + inside;
    }
    (offset as isize + shift) as usize
}

/// 切换注释：所选的非空行都已注释时取消注释，否则全部加上注释。
/// 注释标记加在块内最小缩进处，标记后留一个空格。
pub fn toggle_comment(text: &str, carets: &[CaretState], style: CommentStyle) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, false);
    let (open, close) = match style {
        CommentStyle::Line(open) => (open, None),
        CommentStyle::Block(open, close) => (open, Some(close)),
    };
    let is_commented = |line: &str| {
        let line = line.trim();
        line.starts_with(open)
            && close
                .is_none_or(|close| line.len() >= open.len() + close.len() && line.ends_with(close))
    };
    let has_text = |row: &usize| !lines.line(*row).trim().is_empty();

    // 全是空行时也加注释，与 VS Code 一致。
    let all_blank = blocks
        .iter()
        .all(|&(first, last)| !(first..=last).any(|row| has_text(&row)));
    let targets =
        |first: usize, last: usize| (first..=last).filter(move |row| all_blank || has_text(row));
    let uncomment = !all_blank
        && blocks
            .iter()
            .all(|&(first, last)| targets(first, last).all(|row| is_commented(lines.line(row))));

    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for &(first, last) in &blocks {
        let indent = targets(first, last)
            .map(|row| leading_whitespace(lines.line(row)))
            .min()
            .unwrap_or(0);
        for row in targets(first, last) {
            let line = lines.line(row);
            let line_start = lines.start(row);
            if uncomment {
                let start = line_start + leading_whitespace(line);
                let mut end = start + open.len();
                if text[end..].starts_with(' ') && end < lines.end(row) {
                    end += 1;
                }
                edits.push((start..end, String::new()));
                if let Some(close) = close {
                    let close_end = line_start + line.trim_end().len();
                    let mut close_start = close_end - close.len();
                    if close_start > end && text[..close_start].ends_with(' ') {
                        close_start -= 1;
                    }
                    if close_start >= end {
                        edits.push((close_start..close_end, String::new()));
                    }
                }
            } else {
                let at = line_start + indent.min(line.len());
                edits.push((at..at, format!("{open} ")));
                if let Some(close) = close {
                    let end = lines.end(row);
                    edits.push((end..end, format!(" {close}")));
                }
            }
        }
    }
    if edits.is_empty() {
        return None;
    }

    let carets = carets
        .iter()
        .map(|caret| map_caret(caret, |offset, after| map_offset(&edits, offset, after)))
        .collect();
    Some(compose(text, &edits, carets))
}

fn leading_whitespace(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// 把光标所在的行整体上移或下移一行。已到首行（上移）或末行（下移）时不动。
pub fn move_lines(text: &str, carets: &[CaretState], down: bool) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, true);
    let (&(top, _), &(_, bottom)) = (blocks.first()?, blocks.last()?);
    if (!down && top == 0) || (down && bottom + 1 >= lines.count()) {
        return None;
    }

    // 每块与相邻一行交换，长度不变，块之间互不影响。
    let mut edits = Vec::with_capacity(blocks.len());
    let mut deltas = Vec::with_capacity(blocks.len());
    for &(first, last) in &blocks {
        let block = lines.block(first, last);
        if down {
            let below = lines.line(last + 1);
            edits.push((
                lines.start(first)..lines.end(last + 1),
                format!("{below}\n{block}"),
            ));
            deltas.push(below.len() as isize + 1);
        } else {
            let above = lines.line(first - 1);
            edits.push((
                lines.start(first - 1)..lines.end(last),
                format!("{block}\n{above}"),
            ));
            deltas.push(-(above.len() as isize + 1));
        }
    }

    let carets = carets
        .iter()
        .map(|caret| {
            let delta = deltas[block_of(&blocks, &lines, caret)];
            map_caret(caret, |offset, _| (offset as isize + delta) as usize)
        })
        .collect();
    Some(compose(text, &edits, carets))
}

/// 把光标所在的行复制一份放在下方（`down`）或上方，光标落在新的那份上。
pub fn copy_lines(text: &str, carets: &[CaretState], down: bool) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, false);
    if blocks.is_empty() {
        return None;
    }

    let mut edits = Vec::with_capacity(blocks.len());
    // 每块之前的所有插入造成的位移，以及块内光标自身的位移。
    let mut shifts = Vec::with_capacity(blocks.len());
    let mut shift = 0usize;
    for &(first, last) in &blocks {
        let block = lines.block(first, last);
        if down {
            let end = lines.end(last);
            edits.push((end..end, format!("\n{block}")));
            shifts.push(shift + block.len() + 1);
        } else {
            let start = lines.start(first);
            edits.push((start..start, format!("{block}\n")));
            shifts.push(shift);
        }
        shift += block.len() + 1;
    }

    let carets = carets
        .iter()
        .map(|caret| {
            let shift = shifts[block_of(&blocks, &lines, caret)];
            map_caret(caret, |offset, _| offset + shift)
        })
        .collect();
    Some(compose(text, &edits, carets))
}

/// 删除光标所在的整行。光标留在下一行的同一列；删到末尾时留在上一行。
pub fn delete_lines(text: &str, carets: &[CaretState]) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, true);
    if blocks.is_empty() {
        return None;
    }

    let mut edits = Vec::with_capacity(blocks.len());
    // 每块删除后光标所在的行（旧行号），以及该行之前已经删掉的字节数。
    let mut targets = Vec::with_capacity(blocks.len());
    let mut removed = 0usize;
    for &(first, last) in &blocks {
        let (range, target) = if last + 1 < lines.count() {
            (lines.start(first)..lines.start(last + 1), Some(last + 1))
        } else if first > 0 {
            (lines.end(first - 1)..lines.end(last), Some(first - 1))
        } else {
            (0..text.len(), None)
        };
        let before = if target.is_some_and(|row| row > last) {
            removed + range.len()
        } else {
            removed
        };
        removed += range.len();
        targets.push((target, before));
        edits.push((range, String::new()));
    }

    let carets = carets
        .iter()
        .map(|caret| {
            let (target, before) = targets[block_of(&blocks, &lines, caret)];
            let offset = target.map_or(0, |row| {
                lines.offset_at(row, lines.column(caret.offset)) - before
            });
            CaretState::at(offset)
        })
        .collect();
    Some(compose(text, &edits, carets))
}

/// 合并行（VS Code 的 `Ctrl+J`）：光标所在行与下一行合并；选区覆盖多行时合并选区内的所有行。
///
/// 接缝处去掉下一行的行首空白，补一个空格；当前行为空、已以空白结尾，或下一行是空行时不补。
/// 光标留在接缝处；有选区时选区保留。已在最后一行且没有可合并的行时返回 `None`。
pub fn join_lines(text: &str, carets: &[CaretState]) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    for (first, last) in row_blocks(&lines, carets, false) {
        let last = if first == last {
            (last + 1).min(lines.count() - 1)
        } else {
            last
        };
        if last == first {
            continue;
        }
        match blocks.last_mut() {
            Some(prev) if first <= prev.1 => prev.1 = prev.1.max(last),
            _ => blocks.push((first, last)),
        }
    }
    if blocks.is_empty() {
        return None;
    }

    // 每个接缝的替换，以及每块最后一个接缝在替换后的位置。
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut seams: Vec<usize> = Vec::with_capacity(blocks.len());
    let mut shift = 0isize;
    for &(first, last) in &blocks {
        let mut seam = 0;
        for row in first..last {
            let end = lines.end(row);
            let next = lines.line(row + 1);
            let content = next.trim_start_matches([' ', '\t']);
            let current = lines.line(row);
            let separator =
                if content.is_empty() || current.is_empty() || current.ends_with([' ', '\t']) {
                    ""
                } else {
                    " "
                };
            let range = end..lines.start(row + 1) + (next.len() - content.len());
            seam = (end as isize + shift) as usize;
            shift += separator.len() as isize - range.len() as isize;
            edits.push((range, separator.to_string()));
        }
        seams.push(seam);
    }

    let mut result: Vec<CaretState> = Vec::with_capacity(carets.len());
    for caret in carets {
        let mapped = (|| {
            if caret.is_caret() {
                let block = block_of(&blocks, &lines, caret);
                if let Some(&seam) = seams.get(block)
                    && lines.row_of(caret.offset) >= blocks[block].0
                    && lines.row_of(caret.offset) <= blocks[block].1
                {
                    return CaretState::at(seam);
                }
            }
            map_caret(caret, |offset, after| map_offset(&edits, offset, after))
        })();
        // 合并成一块的多个光标落在同一个接缝上，只留一个。
        if !result.contains(&mapped) {
            result.push(mapped);
        }
    }
    Some(compose(text, &edits, result))
}
/// 在光标所在行的下方（`below`）或上方插入一个新行，光标落在新行上，缩进与所在行相同
/// （VS Code 的 `Ctrl+Enter` 与 `Ctrl+Shift+Enter`）。同一行上的多个光标只插入一行。
pub fn insert_line(text: &str, carets: &[CaretState], below: bool) -> Option<LineEdit> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, false);
    if blocks.is_empty() {
        return None;
    }

    let mut edits = Vec::with_capacity(blocks.len());
    // 每块新光标的偏移（插入后）。
    let mut placed = Vec::with_capacity(blocks.len());
    let mut shift = 0usize;
    for &(first, last) in &blocks {
        let source = lines.line(if below { last } else { first });
        let indent = &source[..source.len() - source.trim_start_matches([' ', '\t']).len()];
        if below {
            let end = lines.end(last);
            edits.push((end..end, format!("\n{indent}")));
            placed.push(end + shift + 1 + indent.len());
            shift += 1 + indent.len();
        } else {
            let start = lines.start(first);
            edits.push((start..start, format!("{indent}\n")));
            placed.push(start + shift + indent.len());
            shift += indent.len() + 1;
        }
    }

    // 主光标所在块的新光标排第一。
    let primary = block_of(&blocks, &lines, &carets[0]);
    let mut result: Vec<CaretState> = placed.into_iter().map(CaretState::at).collect();
    result.swap(0, primary);
    Some(compose(text, &edits, result))
}

/// 选中光标所在的整行（含换行符）；已经选着整行时再向下多选一行（VS Code 的 `Ctrl+L`）。
pub fn select_lines(text: &str, carets: &[CaretState]) -> Option<Vec<CaretState>> {
    let lines = Lines::new(text);
    let blocks = row_blocks(&lines, carets, false);
    if blocks.is_empty() {
        return None;
    }

    // 第 `last` 行及之前的整行范围；最后一行没有换行符，停在行尾。
    let span = |first: usize, last: usize| {
        let end = if last + 1 < lines.count() {
            lines.start(last + 1)
        } else {
            lines.end(last)
        };
        lines.start(first)..end
    };
    let selected: Vec<CaretState> = blocks
        .iter()
        .map(|&(first, mut last)| {
            let mut range = span(first, last);
            let already = carets
                .iter()
                .any(|caret| ordered(caret) == (range.start, range.end));
            if already && last + 1 < lines.count() {
                last += 1;
                range = span(first, last);
            }
            CaretState {
                anchor: range.start,
                offset: range.end,
            }
        })
        .collect();
    if selected == carets {
        return None;
    }

    let primary = block_of(&blocks, &lines, &carets[0]);
    let mut result = selected;
    result.swap(0, primary);
    Some(result)
}

/// 跳到与光标旁的括号配对的另一个括号：从左括号出发落在右括号之后，从右括号出发落在左括号之前，
/// 所以再按一次会回到原处。光标旁没有括号或找不到配对时返回 `None`。
pub fn jump_to_matching_bracket(text: &str, carets: &[CaretState]) -> Option<Vec<CaretState>> {
    let offset = carets.first()?.offset;
    let (open, close) = matching_bracket(text, offset)?;
    let target = if offset <= open + 1 { close + 1 } else { open };
    Some(vec![CaretState::at(target)])
}
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `offset` 处的词：光标贴着词的任意一边都算。不在词上时为 `None`。
fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| is_word_char(c))
        .last()
        .map_or(offset, |(i, _)| i);
    let end = offset
        + text[offset..]
            .char_indices()
            .find(|&(_, c)| !is_word_char(c))
            .map_or(text.len() - offset, |(i, _)| i);
    (start < end).then_some(start..end)
}

/// 把空光标扩展成所在的词。没有空光标、或空光标都不在词上时返回 `None`。
fn expand_to_words(text: &str, carets: &[CaretState]) -> Option<Vec<CaretState>> {
    if carets.iter().all(|caret| !caret.is_caret()) {
        return None;
    }
    let mut changed = false;
    let expanded = carets
        .iter()
        .map(|caret| {
            if !caret.is_caret() {
                return *caret;
            }
            match word_at(text, caret.offset) {
                Some(word) => {
                    changed = true;
                    CaretState {
                        anchor: word.start,
                        offset: word.end,
                    }
                }
                None => *caret,
            }
        })
        .collect();
    changed.then_some(expanded)
}

/// 选区本身是一个完整的词时，只匹配完整的词；否则按子串匹配。区分大小写。
fn needle_of(text: &str, caret: &CaretState) -> Option<(Range<usize>, bool)> {
    let (start, end) = ordered(caret);
    if start == end {
        return None;
    }
    let whole_word =
        text[start..end].chars().all(is_word_char) && is_word_bounded(text, start, end);
    Some((start..end, whole_word))
}

fn is_word_bounded(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// `needle` 在文本里的所有位置，互不重叠。
fn matches<'a>(
    text: &'a str,
    needle: &'a str,
    whole_word: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    text.match_indices(needle)
        .map(|(i, m)| i..i + m.len())
        .filter(move |m| !whole_word || is_word_bounded(text, m.start, m.end))
}

/// 选中下一个相同的内容（VS Code 的 `Ctrl+D`）。
///
/// 有空光标时先把它们扩展成所在的词；否则从主选区往后找下一处（到末尾后从头找），
/// 加为新的主选区。找不到时返回 `None`。
pub fn select_next_occurrence(text: &str, carets: &[CaretState]) -> Option<Vec<CaretState>> {
    if let Some(expanded) = expand_to_words(text, carets) {
        return Some(expanded);
    }
    let primary = carets.first()?;
    let (range, whole_word) = needle_of(text, primary)?;
    let needle = &text[range.clone()];
    let taken = |m: &Range<usize>| {
        carets.iter().any(|caret| {
            let (start, end) = ordered(caret);
            m.start < end && start < m.end
        })
    };

    let after = matches(text, needle, whole_word).filter(|m| m.start >= range.end);
    let before = matches(text, needle, whole_word).take_while(|m| m.start < range.start);
    let found = after.chain(before).find(|m| !taken(m))?;

    let mut result = Vec::with_capacity(carets.len() + 1);
    result.push(CaretState {
        anchor: found.start,
        offset: found.end,
    });
    result.extend_from_slice(carets);
    Some(result)
}

/// 选中所有相同的内容（VS Code 的 `Ctrl+Shift+L`）。主光标为空时先扩展成所在的词。
pub fn select_all_occurrences(text: &str, carets: &[CaretState]) -> Option<Vec<CaretState>> {
    let primary = carets.first()?;
    let primary = if primary.is_caret() {
        let word = word_at(text, primary.offset)?;
        CaretState {
            anchor: word.start,
            offset: word.end,
        }
    } else {
        *primary
    };
    let (range, whole_word) = needle_of(text, &primary)?;

    let mut result = vec![primary];
    result.extend(
        matches(text, &text[range.clone()], whole_word)
            .filter(|m| *m != range)
            .map(|m| CaretState {
                anchor: m.start,
                offset: m.end,
            }),
    );
    Some(result)
}

/// 括号配对时最多往前或往后找的字节数，避免在大文件里整篇扫描。
pub const BRACKET_SCAN_LIMIT: usize = 64 * 1024;

const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// 光标旁的括号与和它配对的括号，返回两者的字节偏移（按文本顺序）。
///
/// 先看光标前的字符，再看光标后的。只按同类括号计数，不识别字符串与注释；
/// 超过 [`BRACKET_SCAN_LIMIT`] 还没找到时视为没有配对。
pub fn matching_bracket(text: &str, offset: usize) -> Option<(usize, usize)> {
    let before = text[..offset]
        .chars()
        .next_back()
        .map(|c| (offset - c.len_utf8(), c));
    let after = text[offset..].chars().next().map(|c| (offset, c));
    [before, after]
        .into_iter()
        .flatten()
        .find_map(|(at, c)| match_from(text, at, c))
}

fn match_from(text: &str, at: usize, c: char) -> Option<(usize, usize)> {
    if let Some(&(open, close)) = BRACKETS.iter().find(|(open, _)| *open == c) {
        let end = (at + 1 + BRACKET_SCAN_LIMIT).min(text.len());
        let mut depth = 0usize;
        for (i, c) in text[at + 1..].char_indices() {
            let i = at + 1 + i;
            if i >= end {
                break;
            }
            if c == open {
                depth += 1;
            } else if c == close {
                if depth == 0 {
                    return Some((at, i));
                }
                depth -= 1;
            }
        }
        return None;
    }

    let &(open, close) = BRACKETS.iter().find(|(_, close)| *close == c)?;
    let start = at.saturating_sub(BRACKET_SCAN_LIMIT);
    let mut depth = 0usize;
    for (i, c) in text[..at].char_indices().rev() {
        if i < start {
            break;
        }
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                return Some((i, at));
            }
            depth -= 1;
        }
    }
    None
}

/// 解析「跳转到行」的输入：`行` 或 `行:列`，都从 1 开始。返回从 0 开始的 `(行, 列)`。
pub fn parse_line_target(input: &str) -> Option<(usize, usize)> {
    let input = input.trim();
    let (line, column) = match input.split_once([':', ',']) {
        Some((line, column)) => (line.trim(), Some(column.trim())),
        None => (input, None),
    };
    let line: usize = line.parse().ok()?;
    let column: usize = match column {
        Some(column) if !column.is_empty() => column.parse().ok()?,
        _ => 1,
    };
    Some((line.max(1) - 1, column.max(1) - 1))
}

/// 智能 Home 的目标列（字节，相对行首）：光标正好在首个非空白字符上时到行首，否则到首个非空白字符。
/// 整行都是空白时首个非空白字符取行尾。`line` 不含换行符。
pub fn smart_home_column(line: &str, column: usize) -> usize {
    let first = line.len() - line.trim_start_matches([' ', '\t']).len();
    if column == first { 0 } else { first }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用 `|` 标出光标、`[` `]` 标出选区（锚点在 `[`），返回文本与光标。
    fn parse(marked: &str) -> (String, Vec<CaretState>) {
        let mut text = String::new();
        let mut carets = Vec::new();
        let mut anchor = None;
        for c in marked.chars() {
            match c {
                '|' => carets.push(CaretState::at(text.len())),
                '[' => anchor = Some(text.len()),
                ']' => carets.push(CaretState {
                    anchor: anchor.take().expect("unbalanced"),
                    offset: text.len(),
                }),
                _ => text.push(c),
            }
        }
        (text, carets)
    }

    /// 把替换应用到文本上，按文本顺序标出光标。
    fn render(text: &str, edit: &LineEdit) -> String {
        let mut out = text.to_string();
        out.replace_range(edit.range.clone(), &edit.text);
        render_carets(&out, &edit.carets)
    }

    fn render_carets(text: &str, carets: &[CaretState]) -> String {
        let mut marks: Vec<(usize, char)> = Vec::new();
        for caret in carets {
            if caret.is_caret() {
                marks.push((caret.offset, '|'));
            } else {
                let (start, end) = ordered(caret);
                marks.push((start, '['));
                marks.push((end, ']'));
            }
        }
        marks.sort_by_key(|&(at, mark)| (at, mark == '['));
        let mut out = text.to_string();
        for (at, mark) in marks.into_iter().rev() {
            out.insert(at, mark);
        }
        out
    }

    fn run(marked: &str, f: impl Fn(&str, &[CaretState]) -> Option<LineEdit>) -> String {
        let (text, carets) = parse(marked);
        f(&text, &carets).map_or_else(|| marked.to_string(), |edit| render(&text, &edit))
    }

    const SLASHES: CommentStyle = CommentStyle::Line("//");
    const HTML: CommentStyle = CommentStyle::Block("<!--", "-->");

    #[test]
    fn join_merges_the_caret_line_with_the_next() {
        assert_eq!(run("a|bc\n  de\nf", join_lines), "abc| de\nf");
        assert_eq!(run("a\n|\nb", join_lines), "a\n|b");
        assert_eq!(run("a| \n  b", join_lines), "a |b");
    }

    #[test]
    fn join_does_nothing_on_the_last_line() {
        assert_eq!(run("a\nb|", join_lines), "a\nb|");
    }

    #[test]
    fn join_merges_every_line_of_a_selection() {
        assert_eq!(run("[a\n b\n c]\nd", join_lines), "[a b c]\nd");
    }

    #[test]
    fn join_handles_several_carets() {
        assert_eq!(run("a|\nb\nc|\nd\ne", join_lines), "a| b\nc| d\ne");
        assert_eq!(run("a|\nb|\nc", join_lines), "a b| c");
    }
    #[test]
    fn comment_adds_marker_at_minimum_indent() {
        let comment = |t: &str, c: &[CaretState]| toggle_comment(t, c, SLASHES);
        assert_eq!(
            run("  [a\n    b\n\n  c]", comment),
            "  [// a\n  //   b\n\n  // c]"
        );
        assert_eq!(run("x|y", comment), "// x|y");
    }

    #[test]
    fn comment_toggles_off_when_all_lines_are_commented() {
        let comment = |t: &str, c: &[CaretState]| toggle_comment(t, c, SLASHES);
        assert_eq!(run("[// a\n  //b]", comment), "[a\n  b]");
        assert_eq!(run("// a|b", comment), "a|b");
        // 有一行没注释就全部加上。
        assert_eq!(run("[// a\nb]", comment), "[// // a\n// b]");
    }

    #[test]
    fn comment_ignores_line_where_selection_ends_at_start() {
        let comment = |t: &str, c: &[CaretState]| toggle_comment(t, c, SLASHES);
        assert_eq!(run("[a\n]b", comment), "[// a\n]b");
    }

    #[test]
    fn block_comment_wraps_each_line() {
        let comment = |t: &str, c: &[CaretState]| toggle_comment(t, c, HTML);
        assert_eq!(run("[a\nb]", comment), "[<!-- a -->\n<!-- b -->]");
        assert_eq!(run("<!-- a| -->", comment), "a|");
    }

    #[test]
    fn comment_handles_multiple_carets() {
        let comment = |t: &str, c: &[CaretState]| toggle_comment(t, c, SLASHES);
        assert_eq!(run("|a\nb\n|c", comment), "// |a\nb\n// |c");
    }

    #[test]
    fn languages_without_comments_have_no_style() {
        assert_eq!(comment_style("json"), None);
        assert_eq!(comment_style("plain"), None);
        assert_eq!(comment_style("sql"), Some(CommentStyle::Line("--")));
    }

    #[test]
    fn move_lines_swaps_with_neighbour() {
        let up = |t: &str, c: &[CaretState]| move_lines(t, c, false);
        let down = |t: &str, c: &[CaretState]| move_lines(t, c, true);
        assert_eq!(run("a\nb|c\nd", up), "b|c\na\nd");
        assert_eq!(run("a\nb|c\nd", down), "a\nd\nb|c");
        assert_eq!(run("a\n[b\nc]\nd", down), "a\nd\n[b\nc]");
        assert_eq!(run("a|\nb", up), "a|\nb");
        assert_eq!(run("a\nb|", down), "a\nb|");
    }

    #[test]
    fn move_lines_merges_adjacent_carets() {
        let down = |t: &str, c: &[CaretState]| move_lines(t, c, true);
        assert_eq!(run("|a\n|b\nc", down), "c\n|a\n|b");
        assert_eq!(run("|a\nb\n|c\nd", down), "b\n|a\nd\n|c");
    }

    #[test]
    fn copy_lines_puts_caret_on_the_copy() {
        let up = |t: &str, c: &[CaretState]| copy_lines(t, c, false);
        let down = |t: &str, c: &[CaretState]| copy_lines(t, c, true);
        assert_eq!(run("a|b\nc", down), "ab\na|b\nc");
        assert_eq!(run("a|b\nc", up), "a|b\nab\nc");
        assert_eq!(run("|a\nb\n|c", down), "a\n|a\nb\nc\n|c");
        assert_eq!(run("[a\nb]", down), "a\nb\n[a\nb]");
    }

    #[test]
    fn delete_lines_keeps_column_on_next_line() {
        assert_eq!(run("ab\nc|d\nefg", delete_lines), "ab\ne|fg");
        assert_eq!(run("ab\ncd|", delete_lines), "ab|");
        assert_eq!(run("a|b", delete_lines), "|");
        assert_eq!(run("|a\nb\n|c\nd", delete_lines), "|b\n|d");
        assert_eq!(run("[a\nb]\nc", delete_lines), "c|");
    }

    #[test]
    fn delete_lines_counts_columns_in_characters() {
        assert_eq!(run("中文|x\nabc", delete_lines), "ab|c");
        assert_eq!(run("ab|c\n中文x", delete_lines), "中文|x");
    }

    fn select(marked: &str, f: impl Fn(&str, &[CaretState]) -> Option<Vec<CaretState>>) -> String {
        let (text, carets) = parse(marked);
        f(&text, &carets).map_or_else(|| marked.to_string(), |c| render_carets(&text, &c))
    }

    #[test]
    fn select_next_first_expands_to_word() {
        assert_eq!(
            select("foo fo|o foo", select_next_occurrence),
            "foo [foo] foo"
        );
        assert_eq!(select("a | b", select_next_occurrence), "a | b");
    }

    #[test]
    fn select_next_adds_following_match_and_wraps() {
        assert_eq!(
            select("foo [foo] foo", select_next_occurrence),
            "foo [foo] [foo]"
        );
        assert_eq!(
            select("foo [foo] [foo]", |t, c| {
                // 主选区是最后加上的那个。
                let mut c = c.to_vec();
                c.swap(0, 1);
                select_next_occurrence(t, &c)
            }),
            "[foo] [foo] [foo]"
        );
        assert_eq!(select("[foo] bar", select_next_occurrence), "[foo] bar");
    }

    #[test]
    fn select_next_matches_whole_words_for_word_selections() {
        assert_eq!(
            select("[id] idx id", select_next_occurrence),
            "[id] idx [id]"
        );
        assert_eq!(select("[i]d idx", select_next_occurrence), "[i]d [i]dx");
    }

    #[test]
    fn select_next_puts_new_match_first() {
        let (text, carets) = parse("[ab] ab");
        let result = select_next_occurrence(&text, &carets).expect("found");
        assert_eq!(
            result[0],
            CaretState {
                anchor: 3,
                offset: 5
            }
        );
    }

    #[test]
    fn select_all_selects_every_match() {
        assert_eq!(
            select("x f|oo foo foobar foo", select_all_occurrences),
            "x [foo] [foo] foobar [foo]"
        );
        assert_eq!(select("| ", select_all_occurrences), "| ");
    }

    #[test]
    fn brackets_match_by_kind_and_depth() {
        let text = "f(a[1], (b)) {x}";
        assert_eq!(matching_bracket(text, 1), Some((1, 11)));
        assert_eq!(matching_bracket(text, 2), Some((1, 11)));
        assert_eq!(matching_bracket(text, 12), Some((1, 11)));
        assert_eq!(matching_bracket(text, 5), Some((3, 5)));
        assert_eq!(matching_bracket(text, 7), None);
        assert_eq!(matching_bracket("(]", 1), None);
        assert_eq!(matching_bracket("（中）(", 9), None);
        assert_eq!(matching_bracket("中(文)", 3), Some((3, 7)));
    }

    #[test]
    fn line_target_accepts_line_and_column() {
        assert_eq!(parse_line_target("12"), Some((11, 0)));
        assert_eq!(parse_line_target(" 3:4 "), Some((2, 3)));
        assert_eq!(parse_line_target("3,4"), Some((2, 3)));
        assert_eq!(parse_line_target("0"), Some((0, 0)));
        assert_eq!(parse_line_target("5:"), Some((4, 0)));
        assert_eq!(parse_line_target("x"), None);
        assert_eq!(parse_line_target(""), None);
    }

    #[test]
    fn smart_home_toggles_between_indent_and_line_start() {
        assert_eq!(
            smart_home_column("    let x = 1;", 10),
            4,
            "行中间先到首个非空白字符"
        );
        assert_eq!(
            smart_home_column("    let x = 1;", 4),
            0,
            "已在那里时到行首"
        );
        assert_eq!(
            smart_home_column("    let x = 1;", 0),
            4,
            "在行首时回到首个非空白字符"
        );
        assert_eq!(
            smart_home_column("    let x = 1;", 2),
            4,
            "在缩进里也到首个非空白字符"
        );
        assert_eq!(smart_home_column("\tx", 2), 1);
        assert_eq!(smart_home_column("no indent", 5), 0);
        assert_eq!(smart_home_column("no indent", 0), 0);
        assert_eq!(smart_home_column("   ", 1), 3, "全是空白时取行尾");
        assert_eq!(smart_home_column("", 0), 0);
    }

    #[test]
    fn insert_line_below_and_above_keep_the_indent() {
        let (text, carets) = parse("  a|b\nc");
        let below = insert_line(&text, &carets, true).expect("below");
        assert_eq!(render(&text, &below), "  ab\n  |\nc");
        let above = insert_line(&text, &carets, false).expect("above");
        assert_eq!(render(&text, &above), "  |\n  ab\nc");

        // 最后一行没有换行符；一行上的两个光标只插一行；多行各插一行。
        let (text, carets) = parse("a|\nb|");
        let below = insert_line(&text, &carets, true).expect("below");
        assert_eq!(render(&text, &below), "a\n|\nb\n|");
        let (text, carets) = parse("a|b|\nc");
        let below = insert_line(&text, &carets, true).expect("below");
        assert_eq!(render(&text, &below), "ab\n|\nc");
    }

    #[test]
    fn select_lines_takes_the_whole_line_then_grows_downwards() {
        let (text, carets) = parse("a|b\ncd\nef");
        let first = select_lines(&text, &carets).expect("first");
        assert_eq!(render_carets(&text, &first), "[ab\n]cd\nef");
        let second = select_lines(&text, &first).expect("second");
        assert_eq!(render_carets(&text, &second), "[ab\ncd\n]ef");
        let third = select_lines(&text, &second).expect("third");
        assert_eq!(render_carets(&text, &third), "[ab\ncd\nef]");
        assert_eq!(select_lines(&text, &third), None, "已经选到末尾");
    }

    #[test]
    fn jump_to_matching_bracket_round_trips() {
        let (text, carets) = parse("f|(a, (b))");
        let there = jump_to_matching_bracket(&text, &carets).expect("jump");
        assert_eq!(render_carets(&text, &there), "f(a, (b))|");
        let back = jump_to_matching_bracket(&text, &there).expect("back");
        assert_eq!(render_carets(&text, &back), "f|(a, (b))");

        let (text, carets) = parse("no brackets|");
        assert_eq!(jump_to_matching_bracket(&text, &carets), None);
    }
}
