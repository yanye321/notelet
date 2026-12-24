//! 工具的排布：按设置里的分组与顺序排出菜单、命令面板与设置页要用的列表。纯函数，不碰 UI。

use super::{OpCategory, TextOp};
use crate::settings::ToolPrefs;

/// 拖放的落点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAt<'a> {
    /// 放到这个工具的位置上：同组往后拖落在它之后，其余落在它之前。
    Tool(&'a str),
    /// 放到分组的末尾；用于拖进别的分组或空分组。
    End(OpCategory),
}

/// 工具现在所在的分组：设置里换过就用换的，否则是默认分组。
pub fn category_of(op: &dyn TextOp, prefs: &ToolPrefs) -> OpCategory {
    prefs
        .groups
        .get(op.id())
        .and_then(|key| OpCategory::from_key(key))
        .unwrap_or_else(|| op.category())
}

/// 按分组与顺序排出全部工具。分组按 [`OpCategory::ALL`] 的顺序，空分组不返回；
/// 组内先是 `prefs.order` 里列出的（按它的顺序），再是没列出的（按注册顺序）。
pub fn arrange<'a>(
    ops: &'a [Box<dyn TextOp>],
    prefs: &ToolPrefs,
) -> Vec<(OpCategory, Vec<&'a dyn TextOp>)> {
    let position = |id: &str| {
        prefs
            .order
            .iter()
            .position(|listed| listed == id)
            .unwrap_or(usize::MAX)
    };
    OpCategory::ALL
        .into_iter()
        .filter_map(|category| {
            let mut group: Vec<(usize, usize, &dyn TextOp)> = ops
                .iter()
                .enumerate()
                .filter(|(_, op)| category_of(op.as_ref(), prefs) == category)
                .map(|(index, op)| (position(op.id()), index, op.as_ref()))
                .collect();
            if group.is_empty() {
                return None;
            }
            group.sort_by_key(|(listed, index, _)| (*listed, *index));
            Some((category, group.into_iter().map(|(_, _, op)| op).collect()))
        })
        .collect()
}

/// 把工具 `id` 移到 `to`：可以换到别的分组。之后 `prefs.order` 记下完整的顺序，
/// 换了分组的写进 `prefs.groups`，回到默认分组的从里面去掉。找不到工具或落在自己身上时什么也不做。
pub fn move_tool(ops: &[Box<dyn TextOp>], prefs: &mut ToolPrefs, id: &str, to: DropAt<'_>) {
    let Some(op) = ops.iter().find(|op| op.id() == id) else {
        return;
    };
    if to == DropAt::Tool(id) {
        return;
    }

    let mut lists: Vec<(OpCategory, Vec<&str>)> = arrange(ops, prefs)
        .into_iter()
        .map(|(category, group)| (category, group.iter().map(|op| op.id()).collect()))
        .collect();
    let Some((from_category, from_index)) = lists.iter().find_map(|(category, ids)| {
        ids.iter()
            .position(|listed| *listed == id)
            .map(|index| (*category, index))
    }) else {
        return;
    };

    let target_category;
    let insert_at;
    match to {
        DropAt::Tool(target) => {
            let Some((category, target_index)) = lists.iter().find_map(|(category, ids)| {
                ids.iter()
                    .position(|listed| *listed == target)
                    .map(|index| (*category, index))
            }) else {
                return;
            };
            target_category = category;
            // 同组里从前往后拖，落在目标之后；其余落在目标之前。
            let after = category == from_category && from_index < target_index;
            insert_at = Some(target_index + usize::from(after));
        }
        DropAt::End(category) => {
            target_category = category;
            insert_at = None;
        }
    }

    for (_, ids) in lists.iter_mut() {
        ids.retain(|listed| *listed != id);
    }
    // 同组里先去掉自己再插入，目标位置要跟着往前挪一位。
    let list = match lists
        .iter_mut()
        .find(|(category, _)| *category == target_category)
    {
        Some((_, ids)) => ids,
        None => {
            lists.push((target_category, Vec::new()));
            let Some((_, ids)) = lists.last_mut() else {
                return;
            };
            ids
        }
    };
    let index = match insert_at {
        Some(at) if target_category == from_category && at > from_index => at - 1,
        Some(at) => at,
        None => list.len(),
    };
    list.insert(index.min(list.len()), id);

    lists.sort_by_key(|(category, _)| {
        OpCategory::ALL
            .iter()
            .position(|listed| listed == category)
            .unwrap_or(usize::MAX)
    });
    prefs.order = lists
        .iter()
        .flat_map(|(_, ids)| ids.iter().map(|listed| (*listed).to_string()))
        .collect();
    if target_category == op.category() {
        prefs.groups.remove(id);
    } else {
        prefs
            .groups
            .insert(id.to_string(), target_category.key().to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::{DropAt, arrange, move_tool};
    use crate::settings::ToolPrefs;
    use crate::textops::{OpCategory, registry};

    fn ids(
        ops: &[Box<dyn super::TextOp>],
        prefs: &ToolPrefs,
        category: OpCategory,
    ) -> Vec<&'static str> {
        arrange(ops, prefs)
            .into_iter()
            .find(|(listed, _)| *listed == category)
            .map(|(_, group)| group.iter().map(|op| op.id()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn default_arrangement_follows_the_registry_and_covers_every_tool() {
        let ops = registry();
        let arranged = arrange(&ops, &ToolPrefs::default());
        let total: usize = arranged.iter().map(|(_, group)| group.len()).sum();
        assert_eq!(total, ops.len());
        let categories: Vec<_> = arranged.iter().map(|(category, _)| *category).collect();
        assert_eq!(categories, OpCategory::ALL);
    }

    #[test]
    fn moving_within_a_group_reorders_it() {
        let ops = registry();
        let mut prefs = ToolPrefs::default();
        let before = ids(&ops, &prefs, OpCategory::Sort);
        let (first, third) = (before[0], before[2]);

        // 从前往后拖落在目标之后。
        move_tool(&ops, &mut prefs, first, DropAt::Tool(third));
        let after = ids(&ops, &prefs, OpCategory::Sort);
        assert_eq!(&after[..3], &[before[1], before[2], first]);
        assert!(prefs.groups.is_empty(), "没换分组就不记");

        // 从后往前拖落在目标之前。
        move_tool(&ops, &mut prefs, first, DropAt::Tool(before[1]));
        assert_eq!(ids(&ops, &prefs, OpCategory::Sort), before);
    }

    #[test]
    fn moving_to_another_group_records_it_and_back_forgets_it() {
        let ops = registry();
        let mut prefs = ToolPrefs::default();
        move_tool(
            &ops,
            &mut prefs,
            "sort_lines",
            DropAt::End(OpCategory::Case),
        );
        assert_eq!(
            prefs.groups.get("sort_lines").map(String::as_str),
            Some("case")
        );
        assert_eq!(
            ids(&ops, &prefs, OpCategory::Case).last(),
            Some(&"sort_lines")
        );
        assert!(!ids(&ops, &prefs, OpCategory::Sort).contains(&"sort_lines"));

        move_tool(
            &ops,
            &mut prefs,
            "sort_lines",
            DropAt::End(OpCategory::Sort),
        );
        assert!(prefs.groups.is_empty());
        assert!(ids(&ops, &prefs, OpCategory::Sort).contains(&"sort_lines"));
    }

    #[test]
    fn unknown_ids_and_self_drops_change_nothing() {
        let ops = registry();
        let mut prefs = ToolPrefs::default();
        move_tool(&ops, &mut prefs, "nope", DropAt::End(OpCategory::Case));
        move_tool(&ops, &mut prefs, "sort_lines", DropAt::Tool("sort_lines"));
        move_tool(&ops, &mut prefs, "sort_lines", DropAt::Tool("nope"));
        assert_eq!(prefs, ToolPrefs::default());
    }

    #[test]
    fn tools_added_later_appear_after_the_listed_ones() {
        let ops = registry();
        let mut prefs = ToolPrefs {
            order: vec!["sort_lines_numeric".into(), "sort_lines".into()],
            ..ToolPrefs::default()
        };
        let sort = ids(&ops, &prefs, OpCategory::Sort);
        assert_eq!(&sort[..2], &["sort_lines_numeric", "sort_lines"]);
        assert_eq!(sort.len(), 8);

        // 设置里留着已删除的工具 id 也没关系。
        prefs.groups.insert("gone".into(), "case".into());
        prefs
            .groups
            .insert("sort_lines".into(), "no_such_group".into());
        assert!(ids(&ops, &prefs, OpCategory::Sort).contains(&"sort_lines"));
    }

    #[test]
    fn every_category_key_round_trips() {
        for category in OpCategory::ALL {
            assert_eq!(OpCategory::from_key(category.key()), Some(category));
        }
    }
}
