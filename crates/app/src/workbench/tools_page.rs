//! 设置页「工具」：文本工具一览表，可以搜索、拖动排序、拖到别的分组，
//! 并决定每个工具是否出现在菜单（菜单栏「工具」与右键菜单）、命令面板与工具栏里。
//! 数据在 `Settings::tools`（见 `notelet_core::textops::arrange`）；工具栏的勾选直接改 `Settings::toolbar`。

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use notelet_core::settings::{Settings, ToolPrefs};
use notelet_core::textops::{DropAt, OpCategory, move_tool};

use super::Workbench;

/// 拖动中的工具，同时是跟着鼠标的预览。
#[derive(Clone)]
struct DraggedTool {
    id: &'static str,
    label: SharedString,
}

impl gpui_kit::Render for DraggedTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_sm()
            .shadow_md()
            .child(self.label.clone())
    }
}

/// 表里的一行。
enum Row {
    /// 分组标题，也是拖到分组末尾的落点。
    Group {
        category: OpCategory,
        label: SharedString,
    },
    Tool {
        id: &'static str,
        label: SharedString,
        category: OpCategory,
        in_menu: bool,
        in_palette: bool,
        icon: Lucide,
        icon_name: &'static str,
    },
}

/// 窗口、`App` 在手时改主视图（设置页的回调拿不到主视图的可变引用）。
fn update_view(
    entity: &WeakEntity<Workbench>,
    window: &mut Window,
    cx: &mut App,
    change: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>),
) {
    entity.update(cx, |this, cx| change(this, window, cx)).ok();
}

/// 表里一列勾选框；点击时把新状态交给 `apply` 改设置。
fn check_cell(
    key: &'static str,
    index: usize,
    checked: bool,
    entity: &WeakEntity<Workbench>,
    apply: impl Fn(&mut Settings, bool) + 'static,
) -> impl IntoElement {
    let entity = entity.clone();
    div().w(px(64.)).flex().justify_center().child(
        Checkbox::new((key, index))
            .checked(checked)
            .on_click(move |on: &bool, window, cx| {
                let on = *on;
                update_view(&entity, window, cx, |this, window, cx| {
                    this.change_settings(window, cx, |s| apply(s, on))
                });
            }),
    )
}

/// 一行的图标按钮：点开是一格格的图标，选一个即换，「默认」换回默认图标。
fn icon_picker(
    index: usize,
    icon: Lucide,
    current: &'static str,
    id: &'static str,
    entity: &WeakEntity<Workbench>,
) -> impl IntoElement {
    let entity = entity.clone();
    Popover::new(("tools-icon-popover", index))
        .anchor(gpui_kit::Anchor::TopRight)
        .trigger(
            Button::new(("tools-icon-button", index))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon)),
        )
        .content(move |_, _, cx| {
            let popover = cx.entity();
            let choice_entity = entity.clone();
            let default_entity = entity.clone();
            let default_popover = popover.clone();
            let default_label = entity
                .read_with(cx, |this, _| this.t("settings.tools_icon_default"))
                .unwrap_or_default();
            v_flex()
                .w(px(300.))
                .gap_2()
                .child(h_flex().flex_wrap().gap_0p5().children(
                    super::tool_icons::TOOL_ICONS.iter().enumerate().map(
                        |(choice, (name, icon))| {
                            let (entity, popover) = (choice_entity.clone(), popover.clone());
                            Button::new(("tools-icon-choice", choice))
                                .ghost()
                                .xsmall()
                                .selected(*name == current)
                                .icon(Icon::new(*icon))
                                .tooltip(SharedString::from(*name))
                                .on_click(move |_, window, cx| {
                                    popover.update(cx, |state, cx| state.dismiss(window, cx));
                                    update_view(&entity, window, cx, |this, window, cx| {
                                        this.set_tool_icon(id, Some(name), window, cx)
                                    });
                                })
                        },
                    ),
                ))
                .child(
                    Button::new(("tools-icon-default", index))
                        .ghost()
                        .xsmall()
                        .label(SharedString::from(default_label))
                        .on_click(move |_, window, cx| {
                            default_popover.update(cx, |state, cx| state.dismiss(window, cx));
                            update_view(&default_entity, window, cx, |this, window, cx| {
                                this.set_tool_icon(id, None, window, cx)
                            });
                        }),
                )
        })
}
impl Workbench {
    /// 把工具 `id` 移到 `to`，写进设置。
    pub(super) fn move_tool_to(
        &mut self,
        id: &str,
        to: DropAt<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut prefs = self.settings.tools.clone();
        move_tool(&self.ops, &mut prefs, id, to);
        self.change_settings(window, cx, |s| s.tools = prefs);
    }

    /// 换工具 `id` 的图标；`name` 为 `None` 时换回默认图标。
    pub(super) fn set_tool_icon(
        &mut self,
        id: &str,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.to_string();
        let name = name.map(str::to_string);
        self.change_settings(window, cx, |s| match name {
            Some(name) => {
                s.tools.icons.insert(id, name);
            }
            None => {
                s.tools.icons.remove(&id);
            }
        });
    }

    /// 按搜索词与当前设置排出表格的行。
    fn tool_rows(&self, query: &str) -> Vec<Row> {
        let query = query.trim().to_lowercase();
        let mut rows = Vec::new();
        for (category, group) in self.arranged_ops() {
            let tools: Vec<Row> = group
                .iter()
                .filter_map(|op| {
                    let label = self.t(op.label_key());
                    let matches = query.is_empty()
                        || label.to_lowercase().contains(&query)
                        || op.id().replace('_', " ").contains(&query);
                    matches.then(|| Row::Tool {
                        id: op.id(),
                        label: label.into(),
                        category,
                        in_menu: self.settings.tools.in_menu(op.id()),
                        in_palette: self.settings.tools.in_palette(op.id()),
                        icon: super::tool_icons::icon_of(*op, &self.settings.tools),
                        icon_name: super::tool_icons::icon_name(*op, &self.settings.tools),
                    })
                })
                .collect();
            if tools.is_empty() {
                continue;
            }
            rows.push(Row::Group {
                category,
                label: self.t(category.label_key()).into(),
            });
            rows.extend(tools);
        }
        rows
    }

    pub(super) fn tools_page(
        &self,
        entity: WeakEntity<Self>,
        cx: &mut Context<Self>,
    ) -> SettingPage {
        let t = |key: &str| SharedString::from(self.t(key));
        let query = self
            .tools_search
            .as_ref()
            .map(|(input, _)| input.read(cx).value().to_string())
            .unwrap_or_default();
        let rows = self.tool_rows(&query);
        let search = self.tools_search.as_ref().map(|(input, _)| input.clone());
        let categories: Vec<(OpCategory, SharedString)> = OpCategory::ALL
            .into_iter()
            .map(|category| (category, t(category.label_key())))
            .collect();
        let headings = [
            t("settings.tools_col_name"),
            t("settings.tools_col_group"),
            t("settings.tools_col_menu"),
            t("settings.tools_col_palette"),
            t("settings.tools_col_icon"),
        ];
        let empty = t("settings.tools_empty");
        let reset_label = t("settings.tools_reset");

        let actions_entity = entity.clone();
        let actions = SettingItem::render(move |_, _, _| {
            let reset_entity = actions_entity.clone();
            h_flex()
                .gap_2()
                .items_center()
                .children(
                    search
                        .as_ref()
                        .map(|input| div().w(px(240.)).child(Input::new(input).small())),
                )
                .child(
                    Button::new("tools-reset")
                        .small()
                        .ghost()
                        .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
                        .label(reset_label.clone())
                        .on_click(move |_, window, cx| {
                            update_view(&reset_entity, window, cx, |this, window, cx| {
                                this.change_settings(window, cx, |s| s.tools = ToolPrefs::default())
                            });
                        }),
                )
        });

        let table =
            SettingItem::render(move |_, _, cx| {
                let theme = cx.theme();
                let (muted, border, drop_target, group_background) = (
                    theme.muted_foreground,
                    theme.border,
                    theme.drop_target,
                    theme.muted.opacity(0.4),
                );

                let heading =
                    h_flex()
                        .gap_2()
                        .px_1()
                        .pb_1()
                        .border_b_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child(div().w(px(14.)))
                        .child(div().flex_1().child(headings[0].clone()))
                        .child(div().w(px(140.)).child(headings[1].clone()))
                        .children(headings[2..].iter().map(|text| {
                            div().w(px(64.)).flex().justify_center().child(text.clone())
                        }));

                let body = rows.iter().enumerate().map(|(index, row)| match row {
                    Row::Group { category, label } => {
                        let (category, drop_entity) = (*category, entity.clone());
                        h_flex()
                            .id(("tools-group", index))
                            .mt_2()
                            .px_1()
                            .py_0p5()
                            .rounded_md()
                            .bg(group_background)
                            .text_xs()
                            .text_color(muted)
                            .drag_over::<DraggedTool>(move |style, _, _, _| style.bg(drop_target))
                            .on_drop(move |dragged: &DraggedTool, window, cx| {
                                let from = dragged.id;
                                update_view(&drop_entity, window, cx, |this, window, cx| {
                                    this.move_tool_to(from, DropAt::End(category), window, cx)
                                });
                            })
                            .child(label.clone())
                            .into_any_element()
                    }
                    Row::Tool {
                        id,
                        label,
                        category,
                        in_menu,
                        in_palette,
                        icon,
                        icon_name,
                    } => {
                        let (id, category) = (*id, *category);
                        let dragged = DraggedTool {
                            id,
                            label: label.clone(),
                        };
                        let (drop_entity, group_entity) = (entity.clone(), entity.clone());
                        let group_label = categories
                            .iter()
                            .find(|(listed, _)| *listed == category)
                            .map(|(_, name)| name.clone())
                            .unwrap_or_default();
                        let choices = categories.clone();

                        h_flex()
                            .id(("tools-row", index))
                            .debug_selector(move || format!("tools-row-{id}"))
                            .gap_2()
                            .px_1()
                            .rounded_md()
                            .items_center()
                            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                            .drag_over::<DraggedTool>(move |style, _, _, _| style.bg(drop_target))
                            .on_drop(move |dragged: &DraggedTool, window, cx| {
                                let from = dragged.id;
                                update_view(&drop_entity, window, cx, |this, window, cx| {
                                    this.move_tool_to(from, DropAt::Tool(id), window, cx)
                                });
                            })
                            .child(div().cursor_grab().text_color(muted).child(
                                Icon::new(gpui_kit::assets::IconName::GripVertical).xsmall(),
                            ))
                            .child(div().flex_1().min_w_0().text_sm().child(label.clone()))
                            .child(
                                div().w(px(140.)).child(
                                    Button::new(("tools-group-button", index))
                                        .ghost()
                                        .xsmall()
                                        .label(group_label)
                                        .icon(Icon::new(IconName::ChevronDown))
                                        .dropdown_menu(move |mut menu, _, _| {
                                            for (listed, name) in &choices {
                                                let (entity, listed) =
                                                    (group_entity.clone(), *listed);
                                                menu = menu.item(
                                                    PopupMenuItem::new(name.clone())
                                                        .checked(listed == category)
                                                        .on_click(move |_, window, cx| {
                                                            update_view(
                                                                &entity,
                                                                window,
                                                                cx,
                                                                |this, window, cx| {
                                                                    this.move_tool_to(
                                                                        id,
                                                                        DropAt::End(listed),
                                                                        window,
                                                                        cx,
                                                                    )
                                                                },
                                                            )
                                                        }),
                                                );
                                            }
                                            menu
                                        }),
                                ),
                            )
                            .child(check_cell(
                                "tools-menu",
                                index,
                                *in_menu,
                                &entity,
                                move |s, on| s.tools.set_in_menu(id, on),
                            ))
                            .child(check_cell(
                                "tools-palette",
                                index,
                                *in_palette,
                                &entity,
                                move |s, on| s.tools.set_in_palette(id, on),
                            ))
                            .child(
                                div()
                                    .w(px(64.))
                                    .flex()
                                    .justify_center()
                                    .child(icon_picker(index, *icon, icon_name, id, &entity)),
                            )
                            .into_any_element()
                    }
                });

                v_flex()
                    .w_full()
                    .gap_0p5()
                    .child(heading)
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .py_2()
                                .text_sm()
                                .text_color(muted)
                                .child(empty.clone()),
                        )
                    })
                    .children(body)
            });

        SettingPage::new(t("settings.page_tools"))
            .icon(Icon::new(gpui_kit::assets::IconName::Braces))
            .resettable(false)
            .group(
                SettingGroup::new()
                    .title(t("settings.group_tools"))
                    .description(t("settings.tools_hint"))
                    .item(actions)
                    .item(table),
            )
    }
}
