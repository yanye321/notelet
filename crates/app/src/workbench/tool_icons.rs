//! 工具图标：工具栏按钮与设置「工具」页用的图标。内置一小组精选的 Lucide 图标（只嵌入这些，控制体积），
//! 每个工具有默认图标，用户可以在「工具」页里换；换的结果存在 Settings::tools.icons（工具 id → 图标名）。

use gpui_kit::assets::IconName as Lucide;
use notelet_core::settings::ToolPrefs;
use notelet_core::textops::{OpCategory, TextOp};

/// 可选的图标：（存进设置的名字，图标）。名字是 Lucide 的文件名。
pub(super) const TOOL_ICONS: &[(&str, Lucide)] = &[
    ("arrow-down-a-z", Lucide::ArrowDownAZ),
    ("arrow-up-z-a", Lucide::ArrowUpZA),
    ("arrow-down-narrow-wide", Lucide::ArrowDownNarrowWide),
    ("arrow-down-wide-narrow", Lucide::ArrowDownWideNarrow),
    ("arrow-up-down", Lucide::ArrowUpDown),
    ("shuffle", Lucide::Shuffle),
    ("list-filter", Lucide::ListFilter),
    ("list-x", Lucide::ListX),
    ("list-plus", Lucide::ListPlus),
    ("list-minus", Lucide::ListMinus),
    ("list-checks", Lucide::ListChecks),
    ("list-tree", Lucide::ListTree),
    ("list-ordered", Lucide::ListOrdered),
    ("list-collapse", Lucide::ListCollapse),
    ("merge", Lucide::Merge),
    ("split", Lucide::Split),
    ("combine", Lucide::Combine),
    ("unfold-horizontal", Lucide::UnfoldHorizontal),
    ("fold-horizontal", Lucide::FoldHorizontal),
    ("between-horizontal-start", Lucide::BetweenHorizontalStart),
    ("between-horizontal-end", Lucide::BetweenHorizontalEnd),
    ("text-cursor-input", Lucide::TextCursorInput),
    ("quote", Lucide::Quote),
    ("hash", Lucide::Hash),
    ("type", Lucide::Type),
    ("case-upper", Lucide::CaseUpper),
    ("case-lower", Lucide::CaseLower),
    ("case-sensitive", Lucide::CaseSensitive),
    ("text-quote", Lucide::TextQuote),
    ("heading", Lucide::Heading),
    ("baseline", Lucide::Baseline),
    ("pilcrow", Lucide::Pilcrow),
    ("remove-formatting", Lucide::RemoveFormatting),
    ("eraser", Lucide::Eraser),
    ("scissors", Lucide::Scissors),
    ("wand-sparkles", Lucide::WandSparkles),
    ("sparkles", Lucide::Sparkles),
    ("dices", Lucide::Dices),
    ("funnel", Lucide::Funnel),
    ("repeat", Lucide::Repeat),
    ("replace", Lucide::Replace),
    ("copy", Lucide::Copy),
    ("copy-minus", Lucide::CopyMinus),
    ("equal", Lucide::Equal),
    ("minus", Lucide::Minus),
    ("plus", Lucide::Plus),
    ("clock", Lucide::Clock),
    ("calendar", Lucide::Calendar),
    ("calendar-clock", Lucide::CalendarClock),
    ("timer", Lucide::Timer),
    ("key", Lucide::Key),
    ("lock", Lucide::Lock),
    ("shield-check", Lucide::ShieldCheck),
    ("fingerprint-pattern", Lucide::FingerprintPattern),
    ("id-card", Lucide::IdCard),
    ("braces", Lucide::Braces),
    ("brackets", Lucide::Brackets),
    ("code", Lucide::Code),
    ("code-xml", Lucide::CodeXml),
    ("file-code", Lucide::FileCode),
    ("file-text", Lucide::FileText),
    ("binary", Lucide::Binary),
    ("link", Lucide::Link),
    ("globe", Lucide::Globe),
    ("image", Lucide::Image),
    ("database", Lucide::Database),
    ("table", Lucide::Table),
    ("sheet", Lucide::Sheet),
    ("columns-3", Lucide::Columns3),
    ("rows-3", Lucide::Rows3),
    ("terminal", Lucide::Terminal),
    ("book-open", Lucide::BookOpen),
    ("sigma", Lucide::Sigma),
    ("calculator", Lucide::Calculator),
    ("percent", Lucide::Percent),
    ("at-sign", Lucide::AtSign),
    ("regex", Lucide::Regex),
    ("whole-word", Lucide::WholeWord),
    ("search", Lucide::Search),
    ("text-search", Lucide::TextSearch),
    ("scan-text", Lucide::ScanText),
    ("zap", Lucide::Zap),
    ("star", Lucide::Star),
    ("bookmark", Lucide::Bookmark),
    ("flag", Lucide::Flag),
    ("tag", Lucide::Tag),
    ("wrench", Lucide::Wrench),
    ("package", Lucide::Package),
    ("layers", Lucide::Layers),
];

/// 按名字找图标；认不出时为 None。
pub(super) fn icon_named(name: &str) -> Option<Lucide> {
    TOOL_ICONS
        .iter()
        .find(|(listed, _)| *listed == name)
        .map(|(_, icon)| *icon)
}

/// 工具的默认图标名；没有专门挑的用所在分组的图标。
fn default_icon_name(op: &dyn TextOp) -> &'static str {
    match op.id() {
        "affix_lines_custom" => "text-cursor-input",
        "base64_decode" => "binary",
        "base64_encode" => "binary",
        "camel_case" => "type",
        "csv_to_json" => "table",
        "dedupe_adjacent_lines" => "list-minus",
        "dedupe_lines" => "copy-minus",
        "dedupe_lines_nocase" => "list-x",
        "filter_lines_custom" => "list-filter",
        "html_decode" => "code-xml",
        "html_encode" => "code-xml",
        "insert_now" => "clock",
        "insert_now_custom" => "calendar-clock",
        "insert_timestamp" => "timer",
        "insert_timestamp_millis" => "timer",
        "join_lines" => "merge",
        "join_lines_clean" => "combine",
        "join_lines_custom" => "between-horizontal-end",
        "json_escape" => "quote",
        "json_format" => "braces",
        "json_minify" => "fold-horizontal",
        "json_to_csv" => "sheet",
        "json_to_toml" => "repeat",
        "json_to_yaml" => "repeat",
        "json_unescape" => "remove-formatting",
        "unescape_loose" => "remove-formatting",
        "json_validate" => "shield-check",
        "jwt_decode" => "key",
        "kebab_case" => "minus",
        "lower_case" => "case-lower",
        "md5" => "fingerprint-pattern",
        "random_string" => "dices",
        "remove_empty_lines" => "eraser",
        "reverse_lines" => "arrow-up-down",
        "sha1" => "fingerprint-pattern",
        "sha256" => "fingerprint-pattern",
        "snake_case" => "minus",
        "sort_lines" => "arrow-down-a-z",
        "sort_lines_desc" => "arrow-up-z-a",
        "sort_lines_natural" => "arrow-down-narrow-wide",
        "sort_lines_nocase" => "case-sensitive",
        "sort_lines_numeric" => "arrow-down-wide-narrow",
        "split_lines" => "split",
        "split_lines_custom" => "unfold-horizontal",
        "stats" => "calculator",
        "timestamp" => "timer",
        "toml_to_json" => "repeat",
        "toml_to_yaml" => "repeat",
        "trim_lines" => "scissors",
        "upper_case" => "case-upper",
        "url_decode" => "link",
        "url_encode" => "link",
        "uuid_v4" => "id-card",
        "uuid_v7" => "id-card",
        "yaml_to_json" => "repeat",
        "yaml_to_toml" => "repeat",
        _ => match op.category() {
            OpCategory::Json => "braces",
            OpCategory::Encode => "binary",
            OpCategory::Time => "calendar-clock",
            OpCategory::Sort => "list-ordered",
            OpCategory::JoinSplit => "columns-3",
            OpCategory::Lines => "pilcrow",
            OpCategory::Case => "case-sensitive",
            OpCategory::Generate => "sparkles",
        },
    }
}

/// 工具现在用的图标名：用户换过的，否则默认的。设置里的名字认不出时用默认的。
pub(super) fn icon_name(op: &dyn TextOp, prefs: &ToolPrefs) -> &'static str {
    let default = default_icon_name(op);
    prefs
        .icons
        .get(op.id())
        .and_then(|name| TOOL_ICONS.iter().find(|(listed, _)| listed == name))
        .map_or(default, |(listed, _)| listed)
}

/// 工具现在用的图标。
pub(super) fn icon_of(op: &dyn TextOp, prefs: &ToolPrefs) -> Lucide {
    icon_named(icon_name(op, prefs)).unwrap_or(Lucide::Sparkles)
}

#[cfg(test)]
mod tests {
    use super::{TOOL_ICONS, default_icon_name, icon_name, icon_named};
    use notelet_core::settings::ToolPrefs;
    use notelet_core::textops::registry;

    #[test]
    fn icon_names_are_unique() {
        let mut names: Vec<_> = TOOL_ICONS.iter().map(|(name, _)| *name).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn every_tool_has_a_default_icon_in_the_list() {
        for op in registry() {
            let name = default_icon_name(op.as_ref());
            assert!(icon_named(name).is_some(), "{} -> {name}", op.id());
        }
    }

    #[test]
    fn a_chosen_icon_wins_and_an_unknown_one_falls_back() {
        let ops = registry();
        let op = ops
            .iter()
            .find(|op| op.id() == "sort_lines")
            .expect("sort_lines");
        let mut prefs = ToolPrefs::default();
        assert_eq!(icon_name(op.as_ref(), &prefs), "arrow-down-a-z");

        prefs.icons.insert("sort_lines".into(), "star".into());
        assert_eq!(icon_name(op.as_ref(), &prefs), "star");

        prefs
            .icons
            .insert("sort_lines".into(), "no-such-icon".into());
        assert_eq!(icon_name(op.as_ref(), &prefs), "arrow-down-a-z");
    }
}
