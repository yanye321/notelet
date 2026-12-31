//! 主视图的无界面测试：在 gpui 的测试窗口里驱动标签、自动保存、对比与算子。

use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use notelet_core::session::{Session, TabLabel};
use notelet_core::settings::Settings;
use notelet_core::store::DataDir;
use notelet_shell::Edit;

use super::{RunTextOp, Startup, Workbench};

struct Fixture {
    _dir: tempfile::TempDir,
    data: DataDir,
}

fn open(cx: &mut TestAppContext) -> (Fixture, Entity<Workbench>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    notelet_shell::register_languages();
    cx.update(|cx| notelet_shell::register_editing_rules(&super::LANGUAGES, cx));
    let dir = tempfile::tempdir().expect("tempdir");
    let data = DataDir::new(dir.path().join("data"));
    let startup = Startup {
        locale: "en-US",
        data: data.clone(),
        persist: true,
        // 多数测试直接关标签，不想被询问；询问本身有专门的测试。
        settings: Settings {
            close_dirty_file: notelet_core::settings::CloseDirtyFile::KeepDraft,
            ..Settings::default()
        },
        session: Session::new_empty(),
        open: None,
        status: None,
    };
    // 和正式窗口一样包一层 Root，对话框才能打开。
    let workbench = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = workbench.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Workbench::new(startup, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let view = workbench.borrow_mut().take().expect("workbench");
    (Fixture { _dir: dir, data }, view, cx)
}

/// 把活动标签的全文替换为 `text`，走和用户编辑相同的变更事件。
fn type_text(view: &Entity<Workbench>, text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let editor = view.read(cx).active_editor().cloned().expect("editor");
        let len = editor.read(cx).len(cx);
        editor.update(cx, |editor, cx| {
            editor.apply_edits(
                vec![Edit {
                    range: 0..len,
                    text: text.to_string(),
                    selection: 0..0,
                }],
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
}

fn install_default_keys(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        let invalid = crate::keymap::install(&notelet_core::settings::Settings::default(), cx);
        assert!(invalid.is_empty());
    });
}

/// 加上平台主修饰键的按键，与 `keymap` 的默认快捷键一致：macOS 上是 ⌘，Windows 上是 Ctrl。
fn primary(key: &str) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{modifier}-{key}")
}

fn change_shortcuts(
    view: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut std::collections::BTreeMap<String, String>),
) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| change(&mut s.shortcuts))
        })
    });
    cx.run_until_parked();
}

fn active_text(view: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| {
        view.active_editor().expect("editor").read(cx).text(cx)
    })
}

/// 立即写盘并等后台写盘结束。
fn flush(view: &Entity<Workbench>, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| view.flush(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn edits_are_written_to_drafts_and_name_untitled_tabs_by_the_first_line(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    type_text(&view, "\n  select 1;\nfrom dual", cx);
    flush(&view, cx);

    let session = fixture.data.load_session().expect("load").session;
    assert_eq!(session.tabs.len(), 1);
    // 没起名字的草稿用正文第一行非空内容当标签名；用户起的名字（title）不变。
    assert_eq!(session.tabs[0].label(), TabLabel::Summary("select 1;"));
    assert!(session.tabs[0].title.is_empty());

    type_text(&view, "   ", cx);
    let label = view.read_with(cx, |view, _| {
        view.display_title(view.session.active_tab().expect("tab"))
    });
    assert_eq!(label, "Untitled 1", "正文清空后回到「未命名 N」");
    type_text(&view, "\n  select 1;\nfrom dual", cx);
    flush(&view, cx);
    let draft = fixture.data.read_draft(&session.tabs[0]).expect("read");
    assert_eq!(draft.as_deref(), Some("\n  select 1;\nfrom dual"));
}

#[gpui_kit::test]
fn renamed_tabs_keep_their_name_and_empty_name_restores_default(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    // 没有正文的草稿在加载时会被丢弃，先写点内容。
    type_text(&view, "text", cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    let title = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.display_title(view.tab(id).expect("tab")))
    };

    view.update(cx, |view, cx| view.rename(id, "  查询  ".into(), cx));
    assert_eq!(title(&view, cx), "查询");
    flush(&view, cx);
    let session = fixture.data.load_session().expect("load").session;
    assert_eq!(session.tabs[0].label(), TabLabel::Custom("查询"));

    // 默认名是正文第一行：改成它等于没起名字。
    view.update(cx, |view, cx| view.rename(id, "text".into(), cx));
    assert_eq!(title(&view, cx), "text");
    assert!(view.read_with(cx, |view, _| view.tab(id).expect("tab").title.is_empty()));

    view.update(cx, |view, cx| view.rename(id, "".into(), cx));
    assert_eq!(title(&view, cx), "text");
}

#[gpui_kit::test]
fn close_others_and_close_to_the_right(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    // 带内容：清空了的未命名草稿关闭时直接丢弃，不进「最近关闭」。
    for i in 0..3 {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.new_draft(Some(format!("tab {i}")), window, cx)
            })
        });
    }
    let ids: Vec<_> = view.read_with(cx, |view, _| {
        view.session.tabs.iter().map(|tab| tab.id).collect()
    });
    assert_eq!(ids.len(), 4);

    cx.update(|window, cx| view.update(cx, |view, cx| view.close_to_right(ids[1], window, cx)));
    let left: Vec<_> = view.read_with(cx, |view, _| {
        view.session.tabs.iter().map(|tab| tab.id).collect()
    });
    assert_eq!(left, ids[..2]);
    assert_eq!(
        view.read_with(cx, |view, _| view.session.active),
        Some(ids[1])
    );

    cx.update(|window, cx| view.update(cx, |view, cx| view.close_others(ids[0], window, cx)));
    let left: Vec<_> = view.read_with(cx, |view, _| {
        view.session.tabs.iter().map(|tab| tab.id).collect()
    });
    assert_eq!(left, vec![ids[0]]);
    assert_eq!(
        view.read_with(cx, |view, _| view.session.recently_closed.len()),
        3
    );
}

#[gpui_kit::test]
fn view_toggles_are_saved_to_settings(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_toggle_toolbar(&super::ToggleToolbar, window, cx);
            view.toggle_soft_wrap(window, cx);
            view.toggle_line_breaks(window, cx);
            view.cycle_theme(window, cx);
            view.change_settings(window, cx, |s| s.show_line_numbers = false);
        });
    });

    let settings = fixture.data.load_settings().expect("settings");
    // 两项默认都开着，切换一次后关闭。
    assert!(!settings.show_toolbar);
    assert!(!settings.soft_wrap);
    assert!(settings.show_line_breaks);
    assert!(!settings.show_line_numbers);
    assert_eq!(settings.theme, notelet_core::settings::Theme::Light);
}

#[gpui_kit::test]
fn the_accent_is_blue_in_both_modes_and_reaches_component_tokens(cx: &mut TestAppContext) {
    use gpui_kit::component::Theme;
    use notelet_core::settings::Theme as ThemeSetting;

    let (_fixture, _view, cx) = open(cx);
    for mode in [ThemeSetting::Light, ThemeSetting::Dark] {
        let settings = Settings {
            theme: mode,
            ..Settings::default()
        };
        cx.update(|window, cx| super::apply_settings(&settings, Some(window), cx));

        cx.update(|_, cx| {
            let theme = Theme::global(cx);
            let primary = theme.primary;
            // 色相 215°–225°：图标的蓝，不是 gpui-kit 默认的黑白，也没偏到紫。
            assert!(
                (215. / 360.0..225. / 360.0).contains(&primary.h) && primary.s > 0.5,
                "{mode:?}: {primary:?}"
            );
            // 开关、主按钮读的是 tokens，要和颜色一起变。
            assert_eq!(theme.tokens.primary.background, primary.into());
            assert_eq!(theme.tokens.button_primary.background, primary.into());
            assert_eq!(theme.tokens.slider_bar.background, primary.into());
            // 编辑区底色和纸面一致，不用高亮主题里更深的底色。
            assert_eq!(
                theme.highlight_theme.style.editor_background,
                Some(theme.background)
            );
        });
    }

    // 换配色与强调色：暖纸的纸面，紫色的强调色。
    let settings = Settings {
        theme: ThemeSetting::Light,
        color_theme: notelet_core::settings::ColorTheme::Paper,
        accent: notelet_core::settings::AccentColor::Purple,
        ..Settings::default()
    };
    cx.update(|window, cx| super::apply_settings(&settings, Some(window), cx));
    cx.update(|_, cx| {
        let theme = Theme::global(cx);
        let surface: gpui_kit::Hsla = gpui_kit::rgb(0xfbf8f2).into();
        assert_eq!(theme.background, surface);
        // 菜单与右键菜单（gpui-kit 画的）跟着纸面换色。
        assert_eq!(theme.popover, surface);
        assert_eq!(theme.tokens.popover.background, surface.into());
        assert!(
            (250. / 360.0..265. / 360.0).contains(&theme.primary.h),
            "{:?}",
            theme.primary
        );
        assert_eq!(theme.tokens.button_primary.background, theme.primary.into());
    });
}
#[gpui_kit::test]
fn closed_tabs_can_be_reopened_with_their_text(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "first", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    type_text(&view, "second", cx);
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), 2);

    let second = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(second, window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "first");
    assert_eq!(
        view.read_with(cx, |view, _| view.session.recently_closed.len()),
        1
    );

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_reopen_closed(&super::ReopenClosedTab, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), 2);
    assert_eq!(active_text(&view, cx), "second", "从草稿读回关闭前的内容");
}

#[gpui_kit::test]
fn text_ops_replace_the_document_and_report_errors(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, r#"{"b":1.10,"a":[1]}"#, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_op(&RunTextOp { id: "json_format" }, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        active_text(&view, cx),
        "{\n  \"b\": 1.10,\n  \"a\": [\n    1\n  ]\n}"
    );

    type_text(&view, "{\"a\" 1}", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_op(&RunTextOp { id: "json_format" }, window, cx);
        });
    });
    cx.run_until_parked();
    let status = view.read_with(cx, |view, _| view.status.to_string());
    assert!(status.contains("line 1"), "status: {status}");
    assert_eq!(active_text(&view, cx), "{\"a\" 1}", "出错时不改文本");
}

fn run_op(view: &Entity<Workbench>, id: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.run_op(&RunTextOp { id }, window, cx));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn reports_open_a_panel_that_copies_and_closes_on_escape(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "abc", cx);
    run_op(&view, "md5", cx);

    let rows = view.read_with(cx, |view, _| {
        view.report.as_ref().map(|report| report.values())
    });
    assert_eq!(
        rows,
        Some(vec![String::from("900150983cd24fb0d6963f7d28e17f72")])
    );
    assert_eq!(view.read_with(cx, |view, _| view.status.to_string()), "");

    view.update(cx, |view, cx| view.copy_report_row(0, cx));
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(String::from("900150983cd24fb0d6963f7d28e17f72"))
    );

    // Esc 在编辑器里按下，先经过主视图的捕获阶段。
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_content(window, cx)));
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |view, _| view.report.is_none()));
    assert_eq!(active_text(&view, cx), "abc", "哈希不改文本");

    // 在浮窗里点过（焦点在浮窗上）时，Esc 关掉浮窗并把焦点交还编辑器。
    run_op(&view, "sha1", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.report_focus.focus(window, cx)));
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |view, _| view.report.is_none()));
    let (panel_focused, any_focused) = cx.update(|window, cx| {
        (
            view.read(cx).report_focus.is_focused(window),
            window.focused(cx).is_some(),
        )
    });
    assert!(!panel_focused && any_focused);

    // 只有一句提示的结果（JSON 格式正确）仍走状态消息。
    type_text(&view, "{}", cx);
    run_op(&view, "json_validate", cx);
    assert!(view.read_with(cx, |view, _| view.report.is_none()));
    assert!(!view.read_with(cx, |view, _| view.status.is_empty()));
}

#[gpui_kit::test]
fn the_affix_tool_numbers_lines_and_remembers_its_parameters(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "a\n\nb", cx);

    run_op(&view, "affix_lines_custom", cx);
    assert!(view.read_with(cx, |view, _| view.line_tool.is_some()));
    view.update(cx, |view, cx| {
        view.change_line_tool(
            |tool| {
                tool.affixing.prefix = "{n}. ".into();
                tool.affixing.suffix = ";".into();
                tool.affixing.skip_empty = true;
            },
            cx,
        )
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_line_tool(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "1. a;\n\n2. b;");
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.affix.prefix.clone()),
        "{n}. "
    );
}

#[gpui_kit::test]
fn the_filter_tool_keeps_or_deletes_matching_lines(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "INFO a\nERROR b\ndebug c\nerror d", cx);

    run_op(&view, "filter_lines_custom", cx);
    assert!(view.read_with(cx, |view, _| view.line_tool.is_some()));
    view.update(cx, |view, cx| {
        view.change_line_tool(|tool| tool.filtering.pattern = "error".into(), cx)
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_line_tool(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "ERROR b\nerror d");

    // 反过来删除命中的行；参数记在设置里。
    run_op(&view, "filter_lines_custom", cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.filter.pattern.clone()),
        "error"
    );
    view.update(cx, |view, cx| {
        view.change_line_tool(|tool| tool.filtering.keep = false, cx)
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_line_tool(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "");
}

#[gpui_kit::test]
fn tool_prefs_hide_move_and_reorder_tools_in_the_menus(cx: &mut TestAppContext) {
    use notelet_core::textops::{DropAt, OpCategory};

    let (_fixture, view, cx) = open(cx);
    let ids = |view: &super::Workbench, category: OpCategory| -> Vec<&'static str> {
        view.arranged_ops()
            .into_iter()
            .find(|(listed, _)| *listed == category)
            .map(|(_, group)| group.iter().map(|op| op.id()).collect())
            .unwrap_or_default()
    };
    let in_menu = |view: &super::Workbench, id: &str| {
        view.menu_groups().iter().any(|group| {
            group
                .items
                .iter()
                .any(|item| item.label.as_ref() == view.t(&format!("op.{id}")))
        })
    };
    assert!(view.read_with(cx, |view, _| in_menu(view, "sort_lines")));

    // 隐藏：菜单里没有，命令面板的设置另算。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.tools.set_in_menu("sort_lines", false))
        })
    });
    assert!(!view.read_with(cx, |view, _| in_menu(view, "sort_lines")));
    assert!(view.read_with(cx, |view, _| view.settings.tools.in_palette("sort_lines")));

    // 换分组：从「排序与去重」换到「大小写」，放在末尾。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.move_tool_to("sort_lines", DropAt::End(OpCategory::Case), window, cx)
        })
    });
    view.read_with(cx, |view, _| {
        assert_eq!(ids(view, OpCategory::Case).last(), Some(&"sort_lines"));
        assert!(!ids(view, OpCategory::Sort).contains(&"sort_lines"));
    });

    // 恢复默认。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.tools = Default::default())
        })
    });
    view.read_with(cx, |view, _| {
        assert!(ids(view, OpCategory::Sort).contains(&"sort_lines"));
        assert!(in_menu(view, "sort_lines"));
    });
}

#[gpui_kit::test]
fn changing_the_language_takes_effect_without_a_restart(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    let label = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            (
                view.locale,
                view.t("command.save"),
                view.menu_groups()
                    .first()
                    .map(|group| group.label.to_string())
                    .unwrap_or_default(),
            )
        })
    };
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.locale = "zh-CN".into())
        })
    });
    let (locale_zh, save_zh, menu_zh) = label(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.locale = "en-US".into())
        })
    });
    let (locale_en, save_en, menu_en) = label(cx);

    assert_eq!((locale_zh, locale_en), ("zh-CN", "en-US"));
    assert_ne!(save_zh, save_en);
    assert_ne!(menu_zh, menu_en, "右键菜单的分组名也换了");
}

#[gpui_kit::test]
fn closing_the_last_tab_keeps_a_blank_tab_or_closes_the_window(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use notelet_core::settings::{CloseAction, CloseLastTab};

    let (_fixture, view, cx) = open(cx);
    let only = view.read_with(cx, |view, _| view.session.tabs[0].id);

    // 默认：留一个空标签，窗口还在，也没有询问框。
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(only, window, cx)));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), 1);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

    // 关闭窗口 + 每次询问：关掉最后一个标签弹出询问框。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| {
                s.close_last_tab = CloseLastTab::CloseWindow;
                s.close_action = CloseAction::Ask;
            })
        })
    });
    let last = view.read_with(cx, |view, _| view.session.tabs[0].id);
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(last, window, cx)));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn line_tools_ask_for_parameters_then_run_and_remember_them(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "a\n b\n\nc", cx);

    run_op(&view, "join_lines_custom", cx);
    assert!(view.read_with(cx, |view, _| view.line_tool.is_some()));
    assert_eq!(active_text(&view, cx), "a\n b\n\nc", "弹窗时不改文本");

    view.update(cx, |view, cx| {
        view.change_line_tool(
            |tool| {
                tool.join.separator = ", ".into();
                tool.join.trim = true;
                tool.join.skip_empty = true;
                tool.join.quote = notelet_core::textops::JoinQuote::Double;
                tool.join.wrap = notelet_core::textops::JoinWrap::Square;
            },
            cx,
        )
    });
    view.update(cx, |view, cx| view.copy_line_tool_result(cx));
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(String::from(r#"["a", "b", "c"]"#))
    );
    assert_eq!(active_text(&view, cx), "a\n b\n\nc", "复制不改原文");
    assert!(view.read_with(cx, |view, _| view.line_tool.is_some()));

    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_line_tool(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), r#"["a", "b", "c"]"#);
    assert!(view.read_with(cx, |view, _| view.line_tool.is_none()));
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.join.separator.clone()),
        ", "
    );

    type_text(&view, "x, y;z", cx);
    run_op(&view, "split_lines_custom", cx);
    view.update(cx, |view, cx| {
        view.change_line_tool(|tool| tool.splitting.separator = ",".into(), cx)
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_line_tool(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "x\ny;z");

    // Esc 关掉参数浮窗，不执行。
    run_op(&view, "join_lines_custom", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_content(window, cx)));
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |view, _| view.line_tool.is_none()));
    assert_eq!(active_text(&view, cx), "x\ny;z");
}
#[gpui_kit::test]
fn insert_time_tool_uses_its_own_format_and_can_set_the_default(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    run_op(&view, "insert_now_custom", cx);
    assert!(view.read_with(cx, |view, _| view.time_tool.is_some()));
    assert_eq!(active_text(&view, cx), "", "弹窗时不插入");

    // 格式有误：不插入，浮窗保持打开。
    view.update(cx, |view, cx| view.set_time_tool_format("%Q".into(), cx));
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_time_tool(window, cx)));
    assert!(view.read_with(cx, |view, _| view.time_tool.is_some()));
    assert_eq!(active_text(&view, cx), "");

    view.update(cx, |view, cx| view.set_time_tool_format("%Y".into(), cx));
    view.update(cx, |view, cx| view.copy_time_tool_result(cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.is_some_and(|year| year.len() == 4 && year.parse::<u32>().is_ok()));
    assert_eq!(active_text(&view, cx), "", "复制不插入");

    view.update(cx, |view, cx| view.set_time_tool_default(cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.time_format.clone()),
        "%Y"
    );

    view.update(cx, |view, cx| view.set_time_tool_format("%Y-x".into(), cx));
    cx.update(|window, cx| view.update(cx, |view, cx| view.apply_time_tool(window, cx)));
    cx.run_until_parked();
    let text = active_text(&view, cx);
    assert!(text.ends_with("-x") && text.len() == 6, "{text}");
    assert!(view.read_with(cx, |view, _| view.time_tool.is_none()));
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.time_format.clone()),
        "%Y",
        "插入不改默认格式"
    );
}
#[gpui_kit::test]
fn converting_a_whole_draft_changes_its_language(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(
        &view,
        "{\"name\": \"notelet\", \"tags\": [\"a\", \"b\"]}",
        cx,
    );
    run_op(&view, "json_to_yaml", cx);

    let text = active_text(&view, cx);
    assert!(text.starts_with("name: notelet"), "{text}");
    let language = view.read_with(cx, |view, _| {
        view.session.active_tab().expect("tab").language.clone()
    });
    assert_eq!(language, "yaml");

    run_op(&view, "yaml_to_toml", cx);
    assert!(active_text(&view, cx).contains("name = \"notelet\""));
    let language = view.read_with(cx, |view, _| {
        view.session.active_tab().expect("tab").language.clone()
    });
    assert_eq!(language, "toml");
}

#[gpui_kit::test]
fn insert_time_uses_the_format_from_settings(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.time_format = "%Y".into());
        })
    });
    run_op(&view, "insert_now", cx);
    let text = active_text(&view, cx);
    assert_eq!(text.len(), 4, "{text}");
    assert!(text.chars().all(|c| c.is_ascii_digit()), "{text}");

    type_text(&view, "", cx);
    run_op(&view, "insert_timestamp_millis", cx);
    assert_eq!(active_text(&view, cx).len(), 13);
}
#[gpui_kit::test]
fn find_and_replace_support_regex_and_extended_modes(cx: &mut TestAppContext) {
    use notelet_core::search::SearchMode;
    use notelet_shell::actions::Replace;

    let (_fixture, view, cx) = open(cx);
    type_text(&view, "a1 b22 c333", cx);
    install_default_keys(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_content(window, cx)));
    // 编辑器不再自己处理 Ctrl+F，按键冒泡到主视图打开查找栏。
    cx.simulate_keystrokes(&primary("f"));
    assert!(view.read_with(cx, |view, _| view.find_is_open()));

    // 正则：三个数字串，查找词改动后选中第一个。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            if let Some(find) = view.find.as_mut() {
                find.options.mode = SearchMode::Regex;
            }
            view.set_find_text(r"\d+", "<$0>", window, cx);
        })
    });
    let selection = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.active_editor()
                .expect("editor")
                .read(cx)
                .selections(cx)[0]
                .clone()
        })
    };
    assert_eq!(
        view.read_with(cx, |view, _| view
            .find
            .as_ref()
            .map(|find| find.matches.len())),
        Some(3)
    );
    assert_eq!(selection(cx), 1..2);
    cx.update(|window, cx| view.update(cx, |view, cx| view.find_step(true, window, cx)));
    assert_eq!(selection(cx), 4..6);

    cx.update(|window, cx| view.update(cx, |view, cx| view.replace_all(window, cx)));
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "a<1> b<22> c<333>");

    // 扩展模式：\t 是制表符。
    type_text(&view, "x\ty\tz", cx);
    cx.dispatch_action(Replace);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            if let Some(find) = view.find.as_mut() {
                find.options.mode = SearchMode::Extended;
            }
            view.set_find_text(r"\t", ", ", window, cx);
            view.replace_current(window, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "x, y\tz", "只替换了当前这一个");

    // Esc 关掉查找栏。
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_content(window, cx)));
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |view, _| view.find_is_open()));
}
#[gpui_kit::test]
fn alt_enter_in_the_find_bar_selects_every_match(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "foo bar foo baz foo", cx);
    install_default_keys(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_content(window, cx)));
    cx.simulate_keystrokes(&primary("f"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_find_text("foo", "", window, cx));
    });
    cx.run_until_parked();

    // 焦点在查找框里，Alt+Enter 把三处匹配都选中，主选区是当前匹配。
    cx.simulate_keystrokes("alt-enter");
    let selections = view.read_with(cx, |view, cx| {
        view.active_editor()
            .expect("editor")
            .read(cx)
            .selections(cx)
    });
    assert_eq!(selections.len(), 3);
    let mut sorted = selections.clone();
    sorted.sort_by_key(|range| range.start);
    assert_eq!(sorted, vec![0..3, 8..11, 16..19]);
    assert!(
        view.read_with(cx, |view, _| view.find_is_open()),
        "查找栏保持打开"
    );
}

#[gpui_kit::test]
fn history_lists_files_and_closed_drafts_and_reopens_them(cx: &mut TestAppContext) {
    use super::history::HistoryKey;
    use gpui_kit::component::WindowExt as _;

    let (fixture, view, cx) = open(cx);
    let file = fixture._dir.path().join("notes.md");
    std::fs::write(&file, "# notes\n").expect("write");

    // 草稿：写点内容后关掉，进「最近关闭」。
    type_text(&view, "draft body\nmore", cx);
    open_tabs(&view, 1, cx);
    let draft = view.read_with(cx, |view, _| view.session.tabs[0].id);
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(draft, window, cx)));
    // 文件：打开就记下，关掉也还在。
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&file, window, cx)));
    let file_tab = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(file_tab, window, cx)));
    cx.run_until_parked();

    cx.dispatch_action(super::OpenHistory);
    assert!(view.read_with(cx, |view, _| view.history_open && view.history_tab));
    let entries = view.read_with(cx, |view, cx| {
        view.history_entries(cx)
            .into_iter()
            .map(|entry| (entry.key, entry.title))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        entries,
        vec![
            (HistoryKey::File(file.clone()), String::from("notes.md")),
            (HistoryKey::Draft(draft), String::from("draft body")),
        ],
        "最近的在前；草稿用第一行当标题"
    );

    // 多选：Ctrl 点第一行、Shift 点第二行，选中两项；有选中项时点行只切换选中，不打开。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.click_history_row(0, true, false, window, cx);
            view.click_history_row(1, false, true, window, cx);
        })
    });
    let selected = view.read_with(cx, |view, _| {
        view.history.as_ref().map(|history| history.selected.len())
    });
    assert_eq!(selected, Some(2));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.click_history_row(1, false, false, window, cx)
        })
    });
    assert!(view.read_with(cx, |view, _| view.history_open && view.tab(draft).is_none()));
    // 选中里有草稿，删除前确认。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.click_history_row(1, false, false, window, cx);
            view.delete_selected_history(window, cx);
        })
    });
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    cx.update(|window, cx| {
        window.close_dialog(cx);
        view.update(cx, |view, cx| view.clear_history_selection(cx));
    });

    // 重新打开草稿：回到标签栏，「历史」页收起但标签还在。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.reopen_history(&HistoryKey::Draft(draft), window, cx)
        })
    });
    assert!(view.read_with(cx, |view, _| view.tab(draft).is_some()));
    assert!(view.read_with(cx, |view, _| !view.history_open && view.history_tab));

    // 删掉文件这一项；清空要先确认。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.delete_history(HistoryKey::File(file.clone()), window, cx);
            view.clear_history(None, window, cx);
        })
    });
    assert!(view.read_with(cx, |view, _| view.session.recent_files.is_empty()));
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}
#[gpui_kit::test]
fn history_selects_all_inverts_and_clears_by_type_and_age(cx: &mut TestAppContext) {
    use super::history::HistoryFilter;
    use notelet_core::session::RecentFile;

    let (fixture, view, cx) = open(cx);
    let (old, fresh) = (
        fixture._dir.path().join("old.txt"),
        fixture._dir.path().join("fresh.txt"),
    );
    type_text(&view, "draft body", cx);
    open_tabs(&view, 1, cx);
    let draft = view.read_with(cx, |view, _| view.session.tabs[0].id);
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(draft, window, cx)));
    cx.run_until_parked();
    view.update(cx, |view, _| {
        let now = chrono::Utc::now();
        view.session.recent_files = vec![
            RecentFile {
                path: fresh.clone(),
                used_at: now,
            },
            RecentFile {
                path: old.clone(),
                used_at: now - chrono::Duration::days(10),
            },
        ];
    });
    cx.dispatch_action(super::OpenHistory);

    let count = |cx: &mut gpui_kit::VisualTestContext| {
        view.read_with(cx, |view, cx| view.history_entries(cx).len())
    };
    let selected = |cx: &mut gpui_kit::VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.history
                .as_ref()
                .map_or(0, |history| history.selected.len())
        })
    };
    assert_eq!(count(cx), 3);

    view.update(cx, |view, cx| view.select_all_history(cx));
    assert_eq!(selected(cx), 3);
    view.update(cx, |view, cx| view.invert_history_selection(cx));
    assert_eq!(selected(cx), 0);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.click_history_row(0, true, false, window, cx)
        })
    });
    view.update(cx, |view, cx| view.invert_history_selection(cx));
    assert_eq!(selected(cx), 2);

    // 按时间清空「文件」：只去掉超过 7 天的那个文件，草稿不动。
    view.update(cx, |view, cx| {
        view.set_history_filter(HistoryFilter::Files, cx)
    });
    view.update(cx, |view, cx| view.clear_history_now(Some(7), cx));
    let paths = view.read_with(cx, |view, _| {
        view.session
            .recent_files
            .iter()
            .map(|recent| recent.path.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(paths, vec![fresh.clone()]);
    assert!(view.read_with(cx, |view, _| view.session.recently_closed.len() == 1));

    // 清空「文件」不碰草稿；清空「草稿」不碰文件。
    view.update(cx, |view, cx| view.clear_history_now(None, cx));
    assert!(view.read_with(cx, |view, _| view.session.recent_files.is_empty()));
    assert!(view.read_with(cx, |view, _| view.session.recently_closed.len() == 1));
    view.update(cx, |view, cx| {
        view.set_history_filter(HistoryFilter::Drafts, cx)
    });
    view.update(cx, |view, cx| view.clear_history_now(None, cx));
    assert!(view.read_with(cx, |view, _| view.session.recently_closed.is_empty()));
}
#[gpui_kit::test]
fn compare_shows_a_diff_only_when_tabs_differ(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "a\nb\nc\n", cx);
    let original = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    type_text(&view, "a\nB\nc\n", cx);

    cx.update(|window, cx| view.update(cx, |view, cx| view.compare_with(original, window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.compare.is_some()));

    // 切换标签即关闭对比。
    cx.update(|window, cx| view.update(cx, |view, cx| view.activate(original, window, cx)));
    assert!(view.read_with(cx, |view, _| view.compare.is_none()));

    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    type_text(&view, "a\nb\nc\n", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.compare_with(original, window, cx)));
    let (compare, status) = view.read_with(cx, |view, _| {
        (view.compare.is_some(), view.status.to_string())
    });
    assert!(!compare);
    assert_eq!(status, "Both sides are identical");
}

#[gpui_kit::test]
fn rename_dialog_submits_on_enter(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "text", cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));

    cx.update(|window, cx| view.update(cx, |view, cx| view.prompt_rename(id, window, cx)));
    cx.run_until_parked();
    // 对话框打开时全选了旧名字，直接输入即替换。
    cx.simulate_input("查询");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let title = view.read_with(cx, |view, _| view.display_title(view.tab(id).expect("tab")));
    assert_eq!(title, "查询");
}

#[gpui_kit::test]
fn menu_bar_reads_the_installed_menus(cx: &mut TestAppContext) {
    let (_fixture, _view, cx) = open(cx);
    let menus = cx.update(|_, cx| {
        gpui_kit::component::GlobalState::global(cx)
            .app_menus()
            .len()
    });
    #[cfg(not(target_os = "macos"))]
    assert_eq!(menus, 5, "文件、编辑、视图、工具、帮助");
    #[cfg(target_os = "macos")]
    assert_eq!(menus, 7, "应用、文件、编辑、视图、工具、窗口、帮助");
}

/// macOS 上设置、退出在应用菜单里，没有「菜单栏」开关。
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn macos_menus_follow_the_system_layout(cx: &mut TestAppContext) {
    use super::menus::Entry;

    let (_fixture, view, cx) = open(cx);
    let specs = view.read_with(cx, |view, _| view.menu_specs());
    let has = |spec: &super::menus::MenuSpec, action: &dyn gpui_kit::Action| {
        spec.entries
            .iter()
            .any(|entry| matches!(entry, Entry::Action { action: a, .. } if a.partial_eq(action)))
    };

    let (app, rest) = specs.split_first().expect("menus");
    assert_eq!(app.label.as_ref(), "Notelet");
    assert!(has(app, &super::Quit) && has(app, &super::OpenSettings) && has(app, &super::About));
    for spec in rest {
        assert!(!has(spec, &super::Quit), "{}", spec.label);
        assert!(!has(spec, &super::ToggleMenuBar), "{}", spec.label);
    }
}

#[gpui_kit::test]
fn actions_dispatched_from_the_editor_reach_the_workbench(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    // 命令面板确认后把焦点还给编辑器，再派发条目的 Action。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.focus_editor(window, cx));
        window.dispatch_action(Box::new(super::ToggleToolbar), cx);
    });
    cx.run_until_parked();
    assert!(
        !view.read_with(cx, |view, _| view.settings.show_toolbar),
        "默认显示，切换后隐藏"
    );
}

#[gpui_kit::test]
fn settings_page_opens_renders_and_closes_on_tab_switch(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    let first = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_open_settings(&super::OpenSettings, window, cx)
        });
    });
    // 画一帧：设置页的字段在渲染时读设置快照，不能在渲染中途读主视图实体。
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.settings_open && view.settings_tab));

    // 在设置页里换到第三页。
    let page = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.settings_state
                .as_ref()
                .map(|state| state.read(cx).selected_index().page_ix)
        })
    };
    cx.update(|_, cx| {
        let state = view.read(cx).settings_state.clone().expect("state");
        state.update(cx, |state, cx| {
            state.set_selected_index(
                gpui_kit::component::setting::SelectIndex {
                    page_ix: 2,
                    group_ix: None,
                },
                cx,
            )
        });
    });

    // 切到别的标签：设置页收起，设置标签还在。
    cx.update(|window, cx| view.update(cx, |view, cx| view.activate(first, window, cx)));
    assert!(view.read_with(cx, |view, _| !view.settings_open && view.settings_tab));

    // 回到设置标签：还在刚才那页。再按关闭标签：只关设置标签，原来的标签不动。
    let tabs = view.read_with(cx, |view, _| view.session.tabs.len());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_open_settings(&super::OpenSettings, window, cx)
        })
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(page(&view, cx), Some(2), "切回来仍在原来那页");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_close_tab(&super::CloseTab, window, cx)
        })
    });
    view.read_with(cx, |view, _| {
        assert!(!view.settings_open && !view.settings_tab);
        assert_eq!(view.session.tabs.len(), tabs);
        assert_eq!(view.session.active, Some(first));
    });
    assert_eq!(page(&view, cx), None, "关掉设置标签后不再保留");
}

#[gpui_kit::test]
fn turning_off_draft_persistence_deletes_drafts(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    type_text(&view, "secret", cx);
    flush(&view, cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    let tab = view.read_with(cx, |view, _| view.tab(id).expect("tab").clone());
    assert!(fixture.data.read_draft(&tab).expect("read").is_some());

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.persist_drafts = false);
        });
    });
    type_text(&view, "more secret", cx);
    flush(&view, cx);
    assert_eq!(fixture.data.read_draft(&tab).expect("read"), None);
}

#[gpui_kit::test]
fn closing_without_saving_asks_first_and_leaves_nothing_behind(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    let (fixture, view, cx) = open(cx);
    type_text(&view, "throw away", cx);
    flush(&view, cx);
    let tab = view.read_with(cx, |view, _| view.session.tabs[0].clone());
    assert!(fixture.data.read_draft(&tab).expect("read").is_some());

    // 有内容的草稿先确认，确认前标签还在。
    cx.update(|window, cx| view.update(cx, |view, cx| view.close_discarding(tab.id, window, cx)));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(view.read_with(cx, |view, _| view.tab(tab.id).is_some()));

    // 确认后标签、草稿文件都没了，也不进「最近关闭」。
    cx.update(|window, cx| {
        window.close_dialog(cx);
        view.update(cx, |view, cx| view.remove_tab(tab.id, true, window, cx));
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.tab(tab.id).is_none()));
    assert!(view.read_with(cx, |view, _| view.session.recently_closed.is_empty()));
    assert_eq!(fixture.data.read_draft(&tab).expect("read"), None);

    // 空草稿（哪怕起过名字）不用确认，直接关。
    let blank = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rename(blank, "named".into(), cx);
            view.new_draft(None, window, cx);
            view.close_discarding(blank, window, cx);
        })
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(view.read_with(cx, |view, _| view.tab(blank).is_none()));
    assert!(view.read_with(cx, |view, _| view.session.recently_closed.is_empty()));
}
#[gpui_kit::test]
fn markdown_preview_cycles_and_is_released_when_leaving_the_tab(cx: &mut TestAppContext) {
    use notelet_core::session::PreviewMode;

    let (_fixture, view, cx) = open(cx);
    type_text(&view, "# 标题\n\n- [ ] 待办", cx);
    let markdown = view.read_with(cx, |view, _| view.session.active.expect("active"));

    // 纯文本标签不能预览。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_cycle_preview(&super::CyclePreview, window, cx)
        });
    });
    assert_eq!(
        view.read_with(cx, |view, _| view.preview_mode()),
        PreviewMode::Edit
    );

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_set_language(
                &super::SetLanguage {
                    language: "markdown",
                },
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    // 默认显示方式是分屏，切成 Markdown 时直接采用。
    assert_eq!(
        view.read_with(cx, |view, _| view.preview_mode()),
        PreviewMode::Split
    );
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_cycle_preview(&super::CyclePreview, window, cx)
        });
    });
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |view, _| view.preview_mode()),
        PreviewMode::Preview
    );
    assert!(view.read_with(cx, |view, _| view.preview.is_some()));

    // 编辑后防抖刷新预览，不能 panic。
    type_text(&view, "# 新标题", cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();

    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    assert!(
        view.read_with(cx, |view, _| view.preview.is_none()),
        "切走标签即释放"
    );

    cx.update(|window, cx| view.update(cx, |view, cx| view.activate(markdown, window, cx)));
    assert!(
        view.read_with(cx, |view, _| view.preview.is_some()),
        "切回来按保存的方式重建"
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.tab(markdown).expect("tab").preview),
        PreviewMode::Preview
    );
}

#[gpui_kit::test]
fn commands_still_reach_the_workbench_when_the_editor_is_hidden(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    let toolbar = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.settings.show_toolbar)
    };

    // 设置页打开时编辑器不在界面上，命令要发给设置页的焦点。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_open_settings(&super::OpenSettings, window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.dispatch_action(Box::new(super::ToggleToolbar), cx));
    cx.run_until_parked();
    assert!(!toolbar(&view, cx), "设置页打开时");

    // 对比视图同理。
    type_text(&view, "a\n", cx);
    let first = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    type_text(&view, "b\n", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.compare_with(first, window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.compare.is_some()));
    cx.update(|window, cx| window.dispatch_action(Box::new(super::ToggleToolbar), cx));
    cx.run_until_parked();
    assert!(toolbar(&view, cx), "对比视图打开时");
}

#[gpui_kit::test]
fn task_toggles_rewrite_the_marker_and_keep_the_cursor(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "- [ ] 待办\n- [x] 完成", cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    let marker = "- ".len().."- [ ]".len();

    view.update(cx, |view, cx| {
        view.toggle_task(id, marker.clone(), true, cx)
    });
    assert_eq!(active_text(&view, cx), "- [x] 待办\n- [x] 完成");
    view.update(cx, |view, cx| view.toggle_task(id, marker, false, cx));
    assert_eq!(active_text(&view, cx), "- [ ] 待办\n- [x] 完成");
}

#[gpui_kit::test]
fn drafts_are_saved_with_the_chosen_line_ending(cx: &mut TestAppContext) {
    use notelet_core::fileio::LineEnding;

    let (fixture, view, cx) = open(cx);
    type_text(&view, "a\nb", cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    view.update(cx, |view, cx| {
        view.set_line_ending(id, LineEnding::CrLf, cx)
    });

    let path = fixture.data.root().join("out.txt");
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_to(id, &path, window, cx)));
    assert_eq!(std::fs::read(&path).expect("saved"), b"a\r\nb");
}

#[gpui_kit::test]
fn gbk_files_open_and_are_saved_back_as_gbk(cx: &mut TestAppContext) {
    use notelet_core::fileio::FileEncoding;

    let (fixture, view, cx) = open(cx);
    let path = fixture.data.root().join("gbk.txt");
    // 「中文」的 GBK 编码。
    let gbk = [0xD6, 0xD0, 0xCE, 0xC4];
    std::fs::create_dir_all(fixture.data.root()).expect("dir");
    std::fs::write(&path, gbk).expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&path, window, cx)));

    assert_eq!(active_text(&view, cx), "中文");
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    assert_eq!(
        view.read_with(cx, |view, _| view.tab(id).map(|tab| tab.encoding())),
        Some(FileEncoding::Gbk)
    );

    type_text(&view, "中文!", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_to(id, &path, window, cx)));
    assert_eq!(
        std::fs::read(&path).expect("saved"),
        [0xD6, 0xD0, 0xCE, 0xC4, b'!']
    );
}

#[gpui_kit::test]
fn saving_refuses_characters_the_encoding_cannot_hold(cx: &mut TestAppContext) {
    use notelet_core::fileio::FileEncoding;

    let (fixture, view, cx) = open(cx);
    type_text(&view, "emoji 😀", cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    view.update(cx, |view, cx| view.set_encoding(id, FileEncoding::Gbk, cx));

    let path = fixture.data.root().join("out.txt");
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_to(id, &path, window, cx)));
    assert!(!path.exists(), "编码表示不了时不能写出被替换过的内容");
    assert!(
        view.read_with(cx, |view, _| view
            .tab(id)
            .is_some_and(|tab| tab.file_path().is_none())),
        "保存失败，标签仍是草稿"
    );
}

#[gpui_kit::test]
fn reopening_with_another_encoding_rereads_the_file(cx: &mut TestAppContext) {
    use notelet_core::fileio::FileEncoding;

    let (fixture, view, cx) = open(cx);
    let path = fixture.data.root().join("big5.txt");
    // 「中文」的 Big5 编码，按 GBK 读出来是另外几个字。
    let big5 = [0xA4, 0xA4, 0xA4, 0xE5];
    std::fs::create_dir_all(fixture.data.root()).expect("dir");
    std::fs::write(&path, big5).expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&path, window, cx)));
    assert_ne!(active_text(&view, cx), "中文");

    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.reopen_with_encoding(id, FileEncoding::Big5, window, cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(active_text(&view, cx), "中文");
    assert_eq!(
        view.read_with(cx, |view, _| view.tab(id).map(|tab| tab.encoding())),
        Some(FileEncoding::Big5)
    );
}
/// 打开 `name` 文件（内容 `text`），返回路径与标签 id。
fn open_file_tab(
    fixture: &Fixture,
    view: &Entity<Workbench>,
    name: &str,
    text: &str,
    cx: &mut VisualTestContext,
) -> (std::path::PathBuf, notelet_core::session::TabId) {
    std::fs::create_dir_all(fixture.data.root()).expect("dir");
    let path = fixture.data.root().join(name);
    std::fs::write(&path, text).expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&path, window, cx)));
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    (path, id)
}

fn check_external(view: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.check_external_changes(window, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn clean_file_tabs_reload_when_the_file_changes_on_disk(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, id) = open_file_tab(&fixture, &view, "a.txt", "one\n", cx);
    check_external(&view, cx);
    assert_eq!(active_text(&view, cx), "one\n", "没改过就不动");

    std::fs::write(&path, "changed by someone else\n").expect("write");
    check_external(&view, cx);
    assert_eq!(active_text(&view, cx), "changed by someone else\n");
    assert!(view.read_with(cx, |view, _| {
        view.tab(id).is_some_and(|tab| {
            matches!(
                tab.kind,
                notelet_core::session::TabKind::File { dirty: false, .. }
            )
        })
    }));
}

#[gpui_kit::test]
fn dirty_file_tabs_keep_their_text_until_the_user_decides(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, id) = open_file_tab(&fixture, &view, "a.txt", "one\n", cx);
    type_text(&view, "mine\n", cx);

    std::fs::write(&path, "theirs, longer\n").expect("write");
    check_external(&view, cx);
    assert_eq!(
        active_text(&view, cx),
        "mine\n",
        "有未保存的修改时先问，不自己重新载入"
    );

    // 保存前发现磁盘上的文件又被改过：先问，磁盘上的内容保持原样。
    std::fs::write(&path, "theirs again, even longer\n").expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_checked(id, &path, window, cx)));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "theirs again, even longer\n"
    );
}

#[gpui_kit::test]
fn saving_without_outside_changes_just_saves(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, id) = open_file_tab(&fixture, &view, "a.txt", "one\n", cx);
    type_text(&view, "mine\n", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_checked(id, &path, window, cx)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "mine\n");

    // 自己保存不算外部修改。
    check_external(&view, cx);
    assert_eq!(active_text(&view, cx), "mine\n");
}

#[gpui_kit::test]
fn deleted_files_are_marked_and_keep_their_text(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, id) = open_file_tab(&fixture, &view, "a.txt", "one\n", cx);
    std::fs::remove_file(&path).expect("remove");
    check_external(&view, cx);
    assert!(view.read_with(cx, |view, _| view.missing_files.contains(&id)));
    assert_eq!(active_text(&view, cx), "one\n");

    // 保存会重新创建文件，标记随之消失。
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_checked(id, &path, window, cx)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "one\n");
    assert!(view.read_with(cx, |view, _| !view.missing_files.contains(&id)));
}
#[gpui_kit::test]
fn find_in_all_tabs_lists_hits_from_every_tab_and_jumps_to_them(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "alpha\nneedle one\n", cx);
    let first = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.new_draft(Some("zzz\nx\nneedle two\nNEEDLE three".into()), window, cx)
        })
    });
    cx.run_until_parked();
    let second = view.read_with(cx, |view, _| view.session.active.expect("active"));

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.open_find(false, window, cx);
            view.toggle_find_all_tabs(cx);
            view.set_find_text("needle", "", window, cx);
        })
    });
    let groups = view.read_with(cx, |view, _| {
        view.find
            .as_ref()
            .map(|find| {
                find.all_hits
                    .iter()
                    .map(|group| {
                        (
                            group.id,
                            group
                                .hits
                                .iter()
                                .map(|hit| (hit.line, hit.preview.clone()))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    assert_eq!(
        groups,
        vec![
            (first, vec![(2, "needle one".to_string())]),
            (
                second,
                vec![
                    (3, "needle two".to_string()),
                    (4, "NEEDLE three".to_string())
                ]
            ),
        ]
    );

    // 点第一个标签里的那一条：切回去并选中匹配。
    let range = view.read_with(cx, |view, _| {
        view.find.as_ref().expect("find").all_hits[0].hits[0]
            .range
            .clone()
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.open_find_hit(first, range.clone(), window, cx)
        })
    });
    assert_eq!(
        view.read_with(cx, |view, _| view.session.active),
        Some(first)
    );
    let selection = view.read_with(cx, |view, cx| {
        view.active_editor()
            .expect("editor")
            .read(cx)
            .selections(cx)[0]
            .clone()
    });
    assert_eq!(selection, range);
}
#[gpui_kit::test]
fn jwt_decode_opens_a_json_tab(cx: &mut TestAppContext) {
    // header {"alg":"none"}，payload {"sub":"1"}。
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxIn0.", cx);
    let source = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.run_op(&RunTextOp { id: "jwt_decode" }, window, cx)
        })
    });
    cx.run_until_parked();

    let tab = view.read_with(cx, |view, _| {
        view.session.active_tab().cloned().expect("tab")
    });
    assert_ne!(tab.id, source, "结果在新标签里");
    assert_eq!(tab.language, "json");
    assert!(active_text(&view, cx).contains("\"sub\": \"1\""));
}

/// 选中 `text` 里第一次出现的 `part`。
fn select(view: &Entity<Workbench>, part: &str, cx: &mut VisualTestContext) {
    let text = active_text(view, cx);
    let start = text.find(part).expect("part is in the text");
    let editor = view.read_with(cx, |view, _| view.active_editor().cloned().expect("editor"));
    editor.update(cx, |editor, cx| {
        editor.select_range(start..start + part.len(), cx)
    });
}

#[gpui_kit::test]
fn converting_part_of_a_document_shows_the_result_without_editing(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    let source = "{\"rows\": [{\"a\": \"1\"}, {\"a\": \"2\"}], \"n\": 2}";
    type_text(&view, source, cx);
    // 选到数组后面的逗号与空格：转换前去掉。
    select(&view, "[{\"a\": \"1\"}, {\"a\": \"2\"}], ", cx);
    run_op(&view, "json_to_csv", cx);

    let shown = view.read_with(cx, |view, _| {
        let report = view.report.as_ref().expect("result panel");
        assert!(report.can_replace());
        report.result_text().map(str::to_string)
    });
    assert_eq!(shown.as_deref(), Some("a\n1\n2"));
    assert_eq!(active_text(&view, cx), source, "原文不动");

    // 替换原文只换去掉逗号后的那一段。
    cx.update(|window, cx| view.update(cx, |view, cx| view.replace_from_report(None, window, cx)));
    assert_eq!(active_text(&view, cx), "{\"rows\": a\n1\n2, \"n\": 2}");
    assert!(view.read_with(cx, |view, _| view.report.is_none()));

    // 整篇（没有选区）仍原地替换。
    type_text(&view, "aGk=", cx);
    select(&view, "aGk=", cx);
    run_op(&view, "base64_decode", cx);
    assert_eq!(active_text(&view, cx), "hi", "选中整篇等于整篇，原地替换");
}

#[gpui_kit::test]
fn result_panel_opens_in_a_new_tab_and_refuses_stale_replacements(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "token: \"aGk=\",\n", cx);
    let source = view.read_with(cx, |view, _| view.session.active.expect("active"));
    select(&view, "\"aGk=\",", cx);
    run_op(&view, "base64_decode", cx);
    let shown = view.read_with(cx, |view, _| {
        view.report
            .as_ref()
            .and_then(|report| report.shown_text().map(str::to_string))
    });
    assert_eq!(shown.as_deref(), Some("hi"), "去掉两端引号与逗号再解码");

    // 浮窗开着时原文被改过：不替换，说明原因。
    let editor = view.read_with(cx, |view, _| view.active_editor().cloned().expect("editor"));
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.apply_edits(
                vec![notelet_shell::Edit {
                    range: 8..12,
                    text: "aGV5".into(),
                    selection: 0..0,
                }],
                window,
                cx,
            )
        })
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.replace_from_report(None, window, cx)));
    assert_eq!(active_text(&view, cx), "token: \"aGV5\",\n");
    assert!(!view.read_with(cx, |view, _| view.status.is_empty()));

    select(&view, "aGV5", cx);
    run_op(&view, "base64_decode", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_result_in_new_tab(window, cx)));
    cx.run_until_parked();
    assert_ne!(
        view.read_with(cx, |view, _| view.session.active),
        Some(source)
    );
    assert_eq!(active_text(&view, cx), "hey");
}

#[gpui_kit::test]
fn report_rows_replace_the_selection(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "id=abc;", cx);
    select(&view, "abc", cx);
    run_op(&view, "md5", cx);
    assert!(view.read_with(cx, |view, _| {
        view.report.as_ref().expect("report").can_replace()
    }));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.replace_from_report(Some(0), window, cx))
    });
    assert_eq!(
        active_text(&view, cx),
        "id=900150983cd24fb0d6963f7d28e17f72;"
    );

    // 没有选区时哈希的是整篇，不提供替换。
    let editor = view.read_with(cx, |view, _| view.active_editor().cloned().expect("editor"));
    editor.update(cx, |editor, cx| editor.select_range(0..0, cx));
    run_op(&view, "md5", cx);
    assert!(!view.read_with(cx, |view, _| {
        view.report.as_ref().expect("report").can_replace()
    }));
}
#[gpui_kit::test]
fn favorites_outlive_history_and_open_from_the_list(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, id) = open_file_tab(&fixture, &view, "keep.sql", "select 1;\n", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.toggle_favorite(id, window, cx)));
    assert!(view.read_with(cx, |view, _| view.session.is_favorite(&path)));

    // 清空历史不动收藏；「收藏」筛选里仍然列出它。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.session.recent_files.clear();
            view.open_favorites_page(window, cx);
        })
    });
    let titles = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.history_entries(cx)
                .into_iter()
                .map(|entry| entry.title)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(titles(&view, cx), vec!["keep.sql".to_string()]);

    // 关掉标签后从收藏打开。
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(id, window, cx)));
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(super::OpenFavorite { path: path.clone() }), cx)
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| {
        view.session
            .active_tab()
            .is_some_and(|tab| tab.file_path() == Some(path.as_path()))
    }));

    // 「收藏」筛选下删除一行是取消收藏。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.open_favorites_page(window, cx);
            view.delete_history(super::history::HistoryKey::File(path.clone()), window, cx);
        })
    });
    assert!(view.read_with(cx, |view, _| !view.session.is_favorite(&path)));
    assert!(
        view.read_with(cx, |view, _| view
            .session
            .recent_files
            .iter()
            .any(|recent| recent.path == path)),
        "取消收藏不动历史"
    );

    // 收藏写进了会话。
    view.update(cx, |view, cx| view.toggle_favorite_path(&path, cx));
    cx.update(|window, cx| view.update(cx, |view, cx| view.flush_now(window, cx)));
    cx.run_until_parked();
    let saved = fixture.data.load_session().expect("session").session;
    assert_eq!(saved.favorites.len(), 1);
}
#[gpui_kit::test]
fn shortcuts_are_found_for_workbench_and_editor_commands(cx: &mut TestAppContext) {
    let (_fixture, _view, cx) = open(cx);
    install_default_keys(cx);
    let text = |action: &dyn gpui_kit::Action, cx: &mut VisualTestContext| {
        cx.update(|_, cx| super::settings_page::shortcut_text(action, cx))
    };

    let palette = text(&super::CommandPalette, cx).expect("palette");
    #[cfg(not(target_os = "macos"))]
    assert_eq!(palette, "Ctrl+Shift+P / F1");
    #[cfg(target_os = "macos")]
    assert_eq!(palette, "⇧⌘P / F1");
    let undo = text(&notelet_shell::actions::Undo, cx).expect("undo");
    assert!(undo.ends_with('Z'), "{undo}");
}

#[gpui_kit::test]
fn custom_shortcuts_replace_the_defaults_and_reset(cx: &mut TestAppContext) {
    use notelet_shell::actions::Search;

    let (_fixture, view, cx) = open(cx);
    install_default_keys(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_editor(window, cx)));
    let tabs = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.session.tabs.len());
    let text = |action: &dyn gpui_kit::Action, cx: &mut VisualTestContext| {
        cx.update(|_, cx| super::settings_page::shortcut_text(action, cx))
    };
    let find_default = text(&Search, cx).expect("find");

    change_shortcuts(&view, cx, |shortcuts| {
        shortcuts.insert("new_tab".into(), "ctrl-alt-n".into());
        // gpui-kit 自带的命令：原来的绑定要去掉。
        shortcuts.insert("find".into(), "ctrl-alt-f".into());
        // 空字符串表示不绑定。
        shortcuts.insert("close_tab".into(), String::new());
    });
    let before = tabs(cx);
    cx.simulate_keystrokes(&primary("t"));
    assert_eq!(tabs(cx), before, "默认快捷键不再生效");
    cx.simulate_keystrokes("ctrl-alt-n");
    assert_eq!(tabs(cx), before + 1);
    cx.simulate_keystrokes(&primary("w"));
    assert_eq!(tabs(cx), before + 1, "关闭标签已解绑");
    let custom_find = if cfg!(target_os = "macos") {
        "⌃⌥F"
    } else {
        "Ctrl+Alt+F"
    };
    assert_eq!(text(&Search, cx).as_deref(), Some(custom_find));
    assert_eq!(text(&super::CloseTab, cx), None);

    change_shortcuts(&view, cx, |shortcuts| shortcuts.clear());
    assert_eq!(text(&Search, cx), Some(find_default));
    cx.simulate_keystrokes(&primary("t"));
    assert_eq!(tabs(cx), before + 2);
}

#[gpui_kit::test]
fn invalid_shortcut_settings_fall_back_to_the_defaults(cx: &mut TestAppContext) {
    let (_fixture, _view, cx) = open(cx);
    let settings = notelet_core::settings::Settings {
        shortcuts: [
            ("new_tab".to_string(), "ctrl-foo-k".to_string()),
            ("no_such_command".to_string(), "ctrl-q".to_string()),
        ]
        .into(),
        ..Default::default()
    };
    let invalid = cx.update(|_, cx| crate::keymap::install(&settings, cx));
    assert_eq!(invalid, ["no_such_command", "new_tab"]);
    let new_tab = cx.update(|_, cx| super::settings_page::shortcut_text(&super::NewTab, cx));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(new_tab.as_deref(), Some("Ctrl+T"));
    #[cfg(target_os = "macos")]
    assert_eq!(new_tab.as_deref(), Some("⌘T"));
}

#[gpui_kit::test]
fn recording_a_shortcut_swallows_the_keys_and_saves_it(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    install_default_keys(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_open_settings(&super::OpenSettings, window, cx);
            view.toggle_shortcut_recording("new_tab", window, cx);
        })
    });
    let tabs = view.read_with(cx, |view, _| view.session.tabs.len());

    // 不带修饰键的字母不收，继续录。
    cx.simulate_keystrokes("a");
    assert_eq!(
        view.read_with(cx, |view, _| view.shortcut_recording),
        Some("new_tab")
    );
    // 主修饰键 + W 本来会关标签，录制时只被录下来；它和「关闭标签」冲突，快捷键页要标出来。
    cx.simulate_keystrokes(&primary("w"));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.shortcut_recording, None);
        assert_eq!(
            view.settings.shortcuts.get("new_tab").map(String::as_str),
            Some(primary("w").as_str())
        );
        assert_eq!(view.session.tabs.len(), tabs);
        assert!(view.settings_open);
    });
    let conflict = view.update_in(cx, |view, _, cx| {
        let rows = view.shortcut_rows(cx);
        rows.iter()
            .find(|row| row.id == "new_tab")
            .and_then(|row| row.conflict.clone())
    });
    assert!(conflict.is_some_and(|text| {
        text.contains(&view.read_with(cx, |view, _| view.t("command.close_tab")))
    }));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    // Esc 只取消录制，不关设置页。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_shortcut_recording("close_tab", window, cx)
        })
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| {
        assert_eq!(view.shortcut_recording, None);
        assert!(view.settings_open);
        assert!(!view.settings.shortcuts.contains_key("close_tab"));
    });

    // 录成默认的快捷键等于恢复默认。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_shortcut_recording("new_tab", window, cx)
        })
    });
    cx.simulate_keystrokes(&primary("t"));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.settings.shortcuts.is_empty()));
}

#[gpui_kit::test]
fn the_shortcuts_page_draws_every_command(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    install_default_keys(cx);
    change_shortcuts(&view, cx, |shortcuts| {
        shortcuts.insert("save".into(), "ctrl-alt-s".into());
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.settings_start_page = super::settings_page::PAGE_SHORTCUTS;
            view.on_open_settings(&super::OpenSettings, window, cx);
            view.toggle_shortcut_recording("new_tab", window, cx);
        })
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    for id in ["new_tab", "save", "undo"] {
        let selector: &'static str = Box::leak(format!("shortcut-{id}").into_boxed_str());
        assert!(cx.debug_bounds(selector).is_some(), "{id} 没画出来");
    }
}

#[gpui_kit::test]
fn the_tools_page_lists_tools_and_filters_them_by_the_search(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.settings_start_page = super::settings_page::PAGE_TOOLS;
            view.on_open_settings(&super::OpenSettings, window, cx);
        })
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    for id in ["sort_lines", "json_format", "filter_lines_custom"] {
        let selector: &'static str = Box::leak(format!("tools-row-{id}").into_boxed_str());
        assert!(cx.debug_bounds(selector).is_some(), "{id} 没画出来");
    }

    // 搜索后只剩匹配的工具。
    let search = view.read_with(cx, |view, _| {
        view.tools_search.as_ref().map(|(input, _)| input.clone())
    });
    let search = search.expect("search box");
    cx.update(|window, cx| search.update(cx, |input, cx| input.set_value("natural", window, cx)));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("tools-row-sort_lines_natural").is_some());
    assert!(cx.debug_bounds("tools-row-json_format").is_none());
}

#[gpui_kit::test]
fn a_new_tab_expands_over_several_frames_unless_motion_is_reduced(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    let width = |id: notelet_core::session::TabId, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let selector: &'static str = Box::leak(format!("tab-enter-{id}").into_boxed_str());
        cx.debug_bounds(selector)
            .map(|bounds| f32::from(bounds.size.width))
    };
    let new_tab = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
        view.read_with(cx, |view, _| view.session.active.expect("active"))
    };

    let id = new_tab(cx);
    let start = width(id, cx).expect("tab drawn");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(80));
    let middle = width(id, cx).expect("tab drawn");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    let end = width(id, cx).expect("tab drawn");
    assert!(start < middle && middle < end, "{start} → {middle} → {end}");

    // 减少动效：一出现就是完整宽度。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.reduce_motion = true)
        })
    });
    let id = new_tab(cx);
    assert_eq!(width(id, cx), Some(end));
}
#[gpui_kit::test]
fn closing_a_cleared_untitled_draft_leaves_nothing_behind(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let new_tab = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
        type_text(&view, text, cx);
        cx.update(|window, cx| view.update(cx, |view, cx| view.flush_now(window, cx)));
        view.read_with(cx, |view, _| {
            view.session.active_tab().cloned().expect("tab")
        })
    };
    let close = |tab: &notelet_core::session::Tab, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.close(tab.id, window, cx)));
        cx.run_until_parked();
    };
    let closed = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.session
                .recently_closed
                .iter()
                .map(|closed| closed.tab.id)
                .collect::<Vec<_>>()
        })
    };

    // 写过、又清空（只剩空白）的未命名草稿：不进「最近关闭」，草稿文件删掉。
    let cleared = new_tab("临时内容", cx);
    assert!(fixture.data.draft_path(&cleared).exists());
    type_text(&view, " \n\t", cx);
    close(&cleared, cx);
    assert!(closed(cx).is_empty());
    assert!(!fixture.data.draft_path(&cleared).exists());

    // 有内容的、起过名字的空草稿都照常留着。
    let kept = new_tab("keep", cx);
    close(&kept, cx);
    let named = new_tab("", cx);
    cx.update(|_, cx| {
        view.update(cx, |view, _| {
            view.tab_mut(named.id).expect("tab").title = "notes".into()
        })
    });
    close(&named, cx);
    assert_eq!(closed(cx), [kept.id, named.id]);
    assert!(fixture.data.draft_path(&kept).exists());
}
#[gpui_kit::test]
fn zoom_scales_only_the_editor_font_for_this_session(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, point};

    let (fixture, view, cx) = open(cx);
    install_default_keys(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_editor(window, cx)));
    let mono = |cx: &mut VisualTestContext| cx.update(|_, cx| f32::from(cx.theme().mono_font_size));
    let percent = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.zoom.percent);
    let base = view.read_with(cx, |view, _| view.settings.font_size);

    #[cfg(target_os = "macos")]
    let (zoom_in, zoom_out, zoom_reset) = ("cmd-=", "cmd--", "cmd-0");
    #[cfg(not(target_os = "macos"))]
    let (zoom_in, zoom_out, zoom_reset) = ("ctrl-=", "ctrl--", "ctrl-0");
    cx.simulate_keystrokes(zoom_in);
    cx.simulate_keystrokes(zoom_in);
    assert_eq!(percent(cx), 120);
    assert!((mono(cx) - base * 1.2).abs() < 0.01);
    cx.simulate_keystrokes(zoom_out);
    assert_eq!(percent(cx), 110);

    // 改了设置里的字号，缩放比例保持；缩放本身不写进设置。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.font_size = 20.)
        })
    });
    assert!((mono(cx) - 22.).abs() < 0.01);
    cx.update(|window, cx| view.update(cx, |view, cx| view.flush_now(window, cx)));
    let saved = fixture.data.load_settings().expect("settings");
    assert_eq!(saved.font_size, 20.);

    cx.simulate_keystrokes(zoom_reset);
    assert_eq!(percent(cx), 100);
    assert!((mono(cx) - 20.).abs() < 0.01);

    // 按住主修饰键在编辑器上滚动滚轮缩放；不按时照常滚动。
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let centre = cx.update(|window, _| {
        let size = window.viewport_size();
        point(size.width / 2., size.height / 2.)
    });
    let wheel = |modifiers: Modifiers, lines: f32| ScrollEvent {
        position: centre,
        delta: ScrollDelta::Lines(point(0., lines)),
        modifiers,
        ..Default::default()
    };
    let primary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.simulate_event(wheel(primary, 1.));
    assert_eq!(percent(cx), 110);
    cx.simulate_event(wheel(primary, -1.));
    cx.simulate_event(wheel(primary, -1.));
    assert_eq!(percent(cx), 90);
    cx.simulate_event(wheel(Modifiers::default(), 1.));
    assert_eq!(percent(cx), 90);

    // 关掉滚轮缩放后不再拦截。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.wheel_zoom = false)
        })
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.simulate_event(wheel(primary, 1.));
    assert_eq!(percent(cx), 90);
}
#[gpui_kit::test]
fn config_files_open_with_ini_highlighting(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let path = fixture.data.root().with_file_name("nginx.conf");
    std::fs::write(&path, "[server]\nport = 80\n").expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&path, window, cx)));

    view.read_with(cx, |view, cx| {
        let tab = view.session.active_tab().expect("tab");
        assert_eq!(tab.language, "ini");
        assert_eq!(
            view.active_editor().expect("editor").read(cx).language(cx),
            "ini"
        );
    });
}
#[gpui_kit::test]
fn tab_tooltips_show_the_file_path_even_when_renamed(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let detail = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.tab_tooltip_detail(view.session.active_tab().expect("tab"))
        })
    };
    assert_eq!(detail(cx), "Draft");

    let path = fixture.data.root().with_file_name("readme.md");
    std::fs::write(&path, "# hi\n").expect("write");
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_path(&path, window, cx)));
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|_, cx| view.update(cx, |view, cx| view.rename(id, "aaa".into(), cx)));

    view.read_with(cx, |view, _| {
        let tab = view.session.active_tab().expect("tab");
        assert_eq!(view.display_title(tab), "aaa");
    });
    assert_eq!(detail(cx), path.display().to_string());

    type_text(&view, "# changed\n", cx);
    assert_eq!(detail(cx), format!("{} · unsaved", path.display()));
}
/// 只读注册表看状态，不添加也不删除，不碰真正的右键菜单与文件关联。
#[gpui_kit::test]
fn the_general_page_draws_the_explorer_menu_status(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.settings_start_page = super::settings_page::PAGE_GENERAL;
            view.on_open_settings(&super::OpenSettings, window, cx);
        })
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let status = view.read_with(cx, |view, _| view.explorer_menu.clone());
    assert_eq!(status, crate::explorer_menu::status());
    let assoc = view.read_with(cx, |view, _| view.file_assoc.clone());
    assert_eq!(assoc, crate::file_assoc::status());
}
#[gpui_kit::test]
fn split_preview_scrolls_with_the_editor_both_ways(cx: &mut TestAppContext) {
    use notelet_core::session::PreviewMode;

    let (_fixture, view, cx) = open(cx);
    let text: String = (0..120).map(|i| format!("段落 {i}\n第二行\n\n")).collect();
    type_text(&view, &text, cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_set_language(
                &super::SetLanguage {
                    language: "markdown",
                },
                window,
                cx,
            );
            view.set_preview_mode(PreviewMode::Split, window, cx);
        });
    });
    cx.run_until_parked();
    let editor = view.read_with(cx, |view, _| view.editors[&id].clone());
    let preview = view.read_with(cx, |view, _| view.preview.clone().expect("preview").1);

    // 编辑器滚到第 30 块（每块 3 行）中间，预览跟到同一块。
    for _ in 0..2 {
        editor.update(cx, |editor, cx| editor.scroll_to_row(91.5, cx));
        cx.run_until_parked();
        view.update(cx, |view, cx| view.sync_preview_scroll(id, cx));
        cx.run_until_parked();
    }
    let (block, fraction) = cx.update(|_, cx| preview.read(cx).top_block(cx));
    assert_eq!(block, 30);
    assert!((fraction - 0.5).abs() < 0.2, "fraction {fraction}");

    // 反过来：预览滚到第 10 块开头，编辑器跟到第 30 行。
    for _ in 0..2 {
        preview.update(cx, |preview, cx| preview.scroll_to_block(10, 0.0, cx));
        cx.run_until_parked();
    }
    view.update(cx, |view, cx| view.sync_editor_scroll(id, cx));
    cx.run_until_parked();
    let row = cx.update(|_, cx| editor.read(cx).top_row(cx));
    assert!((row - 30.0).abs() < 0.5, "row {row}");
}

/// 分屏的 Markdown 标签：长文本，返回主视图、编辑器与预览。
fn open_split_markdown(
    cx: &mut TestAppContext,
) -> (
    Fixture,
    Entity<Workbench>,
    Entity<notelet_shell::TextEditor>,
    Entity<notelet_shell::MarkdownPreview>,
    notelet_core::session::TabId,
    &mut VisualTestContext,
) {
    use notelet_core::session::PreviewMode;

    let (fixture, view, cx) = open(cx);
    let text: String = (0..120).map(|i| format!("段落 {i}\n第二行\n\n")).collect();
    type_text(&view, &text, cx);
    let id = view.read_with(cx, |view, _| view.session.active.expect("active"));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_set_language(
                &super::SetLanguage {
                    language: "markdown",
                },
                window,
                cx,
            );
            view.set_preview_mode(PreviewMode::Split, window, cx);
        });
    });
    cx.run_until_parked();
    let editor = view.read_with(cx, |view, _| view.editors[&id].clone());
    let preview = view.read_with(cx, |view, _| view.preview.clone().expect("preview").1);
    (fixture, view, editor, preview, id, cx)
}

#[gpui_kit::test]
fn split_editor_scrolled_to_the_bottom_takes_the_preview_along(cx: &mut TestAppContext) {
    let (_fixture, view, editor, preview, id, cx) = open_split_markdown(cx);

    for _ in 0..3 {
        editor.update(cx, |editor, cx| editor.scroll_to_end(cx));
        cx.run_until_parked();
    }
    view.update(cx, |view, cx| view.sync_preview_scroll(id, cx));
    cx.run_until_parked();
    let at_end = cx.update(|_, cx| {
        (
            editor.read(cx).is_scrolled_to_end(cx),
            preview.read(cx).is_scrolled_to_end(cx),
        )
    });
    assert_eq!(at_end, (true, true), "编辑器到底，预览也到底，并且不往回弹");
}

#[gpui_kit::test]
fn split_preview_scrolled_to_the_bottom_takes_the_editor_along(cx: &mut TestAppContext) {
    let (_fixture, view, editor, preview, id, cx) = open_split_markdown(cx);

    for _ in 0..3 {
        preview.update(cx, |preview, cx| preview.scroll_to_end(cx));
        cx.run_until_parked();
    }
    view.update(cx, |view, cx| view.sync_editor_scroll(id, cx));
    cx.run_until_parked();
    let at_end = cx.update(|_, cx| {
        (
            editor.read(cx).is_scrolled_to_end(cx),
            preview.read(cx).is_scrolled_to_end(cx),
        )
    });
    assert_eq!(at_end, (true, true), "预览到底，编辑器也到底，并且不往回弹");
}
#[gpui_kit::test]
fn split_scroll_echo_from_the_other_side_is_ignored(cx: &mut TestAppContext) {
    use super::preview::ScrollDriver;

    let (_fixture, view, cx) = open(cx);
    view.update(cx, |view, _| {
        assert!(view.take_scroll_lead(ScrollDriver::Editor));
        assert!(
            view.take_scroll_lead(ScrollDriver::Editor),
            "同一边连续滚动照常同步"
        );
        assert!(
            !view.take_scroll_lead(ScrollDriver::Preview),
            "刚被同步的预览报的滚动是回声"
        );
        view.scroll_driver = Some((
            ScrollDriver::Editor,
            std::time::Instant::now() - std::time::Duration::from_secs(1),
        ));
        assert!(
            view.take_scroll_lead(ScrollDriver::Preview),
            "过一会儿换一边滚动照常同步"
        );
    });
}
/// 只改弹窗里的草稿，不点「确定」，不碰真正的文件关联。
#[gpui_kit::test]
fn file_assoc_dialog_edits_a_draft_by_group_and_extension(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_file_assoc_dialog(window, cx)));
    cx.run_until_parked();
    let before = view.read_with(cx, |view, _| view.file_assoc.clone());

    view.update(cx, |view, _| {
        view.file_assoc_draft.clear();
        view.set_file_assoc_draft(&["json", "jsonc", "csv"], true);
        view.set_file_assoc_draft(&["txt"], true);
        view.set_file_assoc_draft(&["jsonc"], false);
    });
    let draft = view.read_with(cx, |view, _| view.file_assoc_draft.clone());
    assert_eq!(draft, ["txt", "json", "csv"], "按列表顺序排好");
    assert_eq!(
        view.read_with(cx, |view, _| view.file_assoc.clone()),
        before
    );
}
// macOS 用系统菜单栏，Option 键不展开菜单栏。
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn alt_shortcuts_do_not_toggle_the_menu_bar(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;

    let (_fixture, view, cx) = open(cx);
    install_default_keys(cx);
    type_text(&view, "a\nb", cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_editor(window, cx)));

    // 只按 Alt 再松开：展开菜单栏。
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.simulate_modifiers_change(Modifiers::default());
    assert!(view.read_with(cx, |view, _| view.menu_bar_open));
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.simulate_modifiers_change(Modifiers::default());
    assert!(!view.read_with(cx, |view, _| view.menu_bar_open));

    // Alt+↓ 被「下移行」处理掉，松开 Alt 时不应展开菜单栏。
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.simulate_keystrokes("alt-down");
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.menu_bar_open));
    assert_eq!(active_text(&view, cx), "b\na");
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn alt_from_bringing_the_window_to_front_does_not_open_the_menu_bar(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;

    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.focus_editor(window, cx)));
    // 把窗口带到前台时 gpui 模拟按一下 Alt。
    cx.update(|window, cx| view.update(cx, |view, _| view.bring_to_front(window)));
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.simulate_modifiers_change(Modifiers::default());
    assert!(!view.read_with(cx, |view, _| view.menu_bar_open));

    // 按着 Alt 离开窗口，回来时平台补发「修饰键已松开」，也不展开。
    cx.update(|window, cx| {
        view.update(cx, |view, _| view.alt_ignored_until = None);
        window.activate_window();
    });
    cx.run_until_parked();
    cx.simulate_modifiers_change(Modifiers::alt());
    assert!(view.read_with(cx, |view, _| view.alt_armed));
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.alt_armed));
}

#[gpui_kit::test]
fn go_to_line_moves_the_cursor(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "one\ntwo\nthree", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_go_to_line(&super::GoToLine, window, cx)
        })
    });
    cx.run_until_parked();
    cx.simulate_input("3:2");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let cursor = view.read_with(cx, |view, cx| {
        view.active_editor().expect("editor").read(cx).cursor()
    });
    assert_eq!((cursor.line, cursor.column), (3, 2));
}

/// 开 `n` 个有内容的草稿标签（加上启动时那个共 `n + 1` 个），最后一个是活动标签。
fn open_tabs(view: &Entity<Workbench>, n: usize, cx: &mut VisualTestContext) {
    for i in 0..n {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.new_draft(Some(format!("tab {i}")), window, cx)
            })
        });
    }
    settle_motion(cx);
}

/// 等标签的出现动画放完再按位置点标签，展开中的标签宽度还不对。
fn settle_motion(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn many_tabs_scroll_inside_the_title_bar(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    open_tabs(&view, 30, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let window_width = cx.update(|window, _| window.viewport_size().width);
    let (bounds, max_offset, offset) = view.read_with(cx, |view, _| {
        (
            view.tab_scroll.bounds(),
            view.tab_scroll.max_offset(),
            view.tab_scroll.offset(),
        )
    });
    assert!(
        bounds.right() <= window_width,
        "{bounds:?} vs {window_width:?}"
    );
    assert!(max_offset.x > gpui_kit::px(0.), "标签放不下时应能滚动");
    // 活动标签是最后一个，标签条已滚到末尾附近。
    assert!(offset.x < gpui_kit::px(0.), "offset {offset:?}");
}

#[gpui_kit::test]
fn dragging_a_tab_onto_another_reorders_them(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};

    let (_fixture, view, cx) = open(cx);
    open_tabs(&view, 2, cx);
    let ids = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.session
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<_>>()
        })
    };
    let before = ids(&view, cx);
    let centre = |index: usize, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.tab_scroll
                .bounds_for_item(index)
                .expect("tab bounds")
                .center()
        })
    };

    let from = centre(0, cx);
    let to = centre(2, cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for step in 1..=5 {
        let x = from.x + (to.x - from.x) * (step as f32 / 5.);
        cx.simulate_mouse_move(
            gpui_kit::point(x, from.y),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();

    assert_eq!(ids(&view, cx), vec![before[1], before[2], before[0]]);
}
#[gpui_kit::test]
fn middle_click_closes_a_tab(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};

    let (_fixture, view, cx) = open(cx);
    open_tabs(&view, 2, cx);
    let first = view.read_with(cx, |view, _| view.session.tabs[0].id);
    let centre = view.read_with(cx, |view, _| {
        view.tab_scroll
            .bounds_for_item(0)
            .expect("tab bounds")
            .center()
    });
    cx.simulate_mouse_down(centre, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(centre, MouseButton::Middle, Modifiers::default());
    cx.run_until_parked();

    let ids: Vec<_> = view.read_with(cx, |view, _| {
        view.session.tabs.iter().map(|t| t.id).collect()
    });
    assert_eq!(ids.len(), 2);
    assert!(!ids.contains(&first));
}

#[gpui_kit::test]
fn quick_line_shortcuts_are_bound_by_default(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    install_default_keys(cx);
    type_text(&view, "  f(a)", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.focus_editor(window, cx);
            if let Some(editor) = view.active_editor() {
                editor.update(cx, |editor, cx| editor.restore_carets(&[(6, 6)], cx));
            }
        })
    });

    cx.simulate_keystrokes(&primary("enter"));
    cx.simulate_keystrokes("x");
    assert_eq!(active_text(&view, cx), "  f(a)\n  x");

    cx.simulate_keystrokes(&primary("shift-enter"));
    cx.simulate_keystrokes("y");
    assert_eq!(active_text(&view, cx), "  f(a)\n  y\n  x");

    cx.simulate_keystrokes(&primary("l"));
    cx.simulate_keystrokes("z");
    assert_eq!(active_text(&view, cx), "  f(a)\nz  x");

    // 跳到文档开头：macOS 是 ⌘↑，其它平台是 Ctrl+Home。
    let doc_start = if cfg!(target_os = "macos") {
        "cmd-up"
    } else {
        "ctrl-home"
    };
    cx.simulate_keystrokes(&format!(
        "{doc_start} right right right right {}",
        primary("shift-\\")
    ));
    cx.simulate_keystrokes("!");
    assert_eq!(active_text(&view, cx), "  f(a)!\nz  x");
}
#[gpui_kit::test]
fn closing_a_dirty_file_asks_and_each_choice_does_its_thing(cx: &mut TestAppContext) {
    use super::close_dirty::DirtyChoice;
    use notelet_core::settings::CloseDirtyFile;

    let (fixture, view, cx) = open(cx);
    view.update(cx, |view, _| {
        view.settings.close_dirty_file = CloseDirtyFile::Ask;
    });
    let (path, id) = open_file_tab(&fixture, &view, "ask.txt", "old\n", cx);
    type_text(&view, "new\n", cx);

    // 询问：弹窗打开，标签还在，文件没动。
    close_tab(&view, id, cx);
    assert!(view.read_with(cx, |view, _| view.tab(id).is_some()));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "old\n");

    // 保存：写回文件，标签关闭，历史里没有留下的修改。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.close_tabs_with(vec![id], None, DirtyChoice::Save, window, cx)
        })
    });
    flush(&view, cx);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "new\n");
    assert!(view.read_with(cx, |view, _| view.tab(id).is_none()));
    assert!(
        closed_for(&view, &path, cx).is_empty()
            || closed_for(&view, &path, cx).iter().all(|(_, dirty)| !dirty)
    );

    // 存为草稿：文件不变，修改进历史。
    let (_, id) = open_file_tab(&fixture, &view, "ask.txt", "new\n", cx);
    type_text(&view, "draft\n", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.close_tabs_with(vec![id], None, DirtyChoice::Draft, window, cx)
        })
    });
    flush(&view, cx);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "new\n");
    assert_eq!(closed_for(&view, &path, cx), vec![(id, true)]);

    // 不保存：文件不变，这次的修改不留（上面存的那份草稿不受影响）。
    let kept = closed_for(&view, &path, cx);
    let (_, id) = open_file_tab(&fixture, &view, "ask.txt", "new\n", cx);
    type_text(&view, "gone\n", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.close_tabs_with(vec![id], None, DirtyChoice::Discard, window, cx)
        })
    });
    flush(&view, cx);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "new\n");
    assert!(view.read_with(cx, |view, _| view.tab(id).is_none()));
    assert_eq!(closed_for(&view, &path, cx), kept);
}

#[gpui_kit::test]
fn closing_drafts_and_clean_files_never_asks(cx: &mut TestAppContext) {
    use notelet_core::settings::CloseDirtyFile;

    let (fixture, view, cx) = open(cx);
    view.update(cx, |view, _| {
        view.settings.close_dirty_file = CloseDirtyFile::Ask;
    });
    let (_, file) = open_file_tab(&fixture, &view, "clean.txt", "x\n", cx);
    close_tab(&view, file, cx);
    assert!(
        view.read_with(cx, |view, _| view.tab(file).is_none()),
        "没改过的文件直接关"
    );

    let draft = view.read_with(cx, |view, _| view.session.tabs[0].id);
    type_text(&view, "some draft", cx);
    close_tab(&view, draft, cx);
    assert!(
        view.read_with(cx, |view, _| view.tab(draft).is_none()),
        "草稿直接关"
    );
}
#[gpui_kit::test]
fn middle_click_can_discard_instead_of_just_closing(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};

    let (_fixture, view, cx) = open(cx);
    type_text(&view, "keep me", cx);
    let id = view.read_with(cx, |view, _| view.session.tabs[0].id);
    let centre = view.read_with(cx, |view, _| {
        view.tab_scroll
            .bounds_for_item(0)
            .expect("tab bounds")
            .center()
    });

    // 设成「关闭并丢弃」：有内容的草稿要先确认，标签还在。
    view.update(cx, |view, _| {
        view.settings.tab_middle_click = notelet_core::settings::TabMiddleClick::CloseDiscard;
    });
    cx.simulate_mouse_down(centre, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(centre, MouseButton::Middle, Modifiers::default());
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.tab(id).is_some()));
}

#[gpui_kit::test]
fn middle_click_discard_only_applies_to_drafts(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let draft = view.read_with(cx, |view, _| view.session.tabs[0].id);
    let (_, file) = open_file_tab(&fixture, &view, "mid.txt", "a\n", cx);
    let discards = |view: &Entity<Workbench>, id, shift, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.middle_click_discards(id, shift))
    };

    // 默认：中键普通关闭，Shift + 中键丢弃。
    assert!(!discards(&view, draft, false, cx));
    assert!(discards(&view, draft, true, cx));

    // 设成「关闭并丢弃」：草稿丢弃；文件标签仍按关闭按钮处理，Shift 才丢弃。
    view.update(cx, |view, _| {
        view.settings.tab_middle_click = notelet_core::settings::TabMiddleClick::CloseDiscard;
    });
    assert!(discards(&view, draft, false, cx));
    assert!(!discards(&view, draft, true, cx));
    assert!(!discards(&view, file, false, cx));
    assert!(discards(&view, file, true, cx));
}
#[gpui_kit::test]
fn shift_flips_what_middle_click_does(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};

    let (_fixture, view, cx) = open(cx);
    type_text(&view, "keep me", cx);
    let id = view.read_with(cx, |view, _| view.session.tabs[0].id);
    let centre = view.read_with(cx, |view, _| {
        view.tab_scroll
            .bounds_for_item(0)
            .expect("tab bounds")
            .center()
    });

    // 默认是普通关闭，Shift + 中键要丢弃：有内容的草稿先确认，标签还在。
    cx.simulate_mouse_down(centre, MouseButton::Middle, Modifiers::shift());
    cx.simulate_mouse_up(centre, MouseButton::Middle, Modifiers::shift());
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.tab(id).is_some()));
}
#[gpui_kit::test]
fn the_cursor_stops_blinking_when_the_window_loses_focus(cx: &mut TestAppContext) {
    let (_fixture, _view, cx) = open(cx);
    let blinking = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| !gpui_kit::base::Theme::global(cx).cursor_blink.is_steady())
    };
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, cx| super::set_cursor_blink(true, cx));
    assert!(blinking(cx));

    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!blinking(cx));
}

#[gpui_kit::test]
fn expired_closed_drafts_are_deleted_but_open_ones_are_kept(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    type_text(&view, "keep", cx);
    let kept = view.read_with(cx, |view, _| view.session.tabs[0].clone());
    cx.update(|window, cx| view.update(cx, |view, cx| view.new_draft(None, window, cx)));
    type_text(&view, "old", cx);
    let old = view.read_with(cx, |view, _| {
        view.session.active_tab().cloned().expect("tab")
    });
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(old.id, window, cx)));
    flush(&view, cx);
    assert!(fixture.data.draft_path(&old).exists());

    // 关闭已是 10 天前；保留天数改成 3 后立即清理。打开着的标签再旧也不动。
    view.update(cx, |view, _| {
        view.session.recently_closed[0].closed_at =
            chrono::Utc::now() - chrono::TimeDelta::days(10);
        view.session.tabs[0].updated_at = chrono::Utc::now() - chrono::TimeDelta::days(400);
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.closed_draft_days = 3)
        })
    });
    flush(&view, cx);

    assert!(view.read_with(cx, |view, _| view.session.recently_closed.is_empty()));
    assert!(!fixture.data.draft_path(&old).exists());
    assert!(fixture.data.draft_path(&kept).exists());
}

#[gpui_kit::test]
fn double_clicking_a_tab_renames_or_closes_it(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
    use notelet_core::settings::TabDoubleClick;

    let (_fixture, view, cx) = open(cx);
    // 新标签展开的动画按真实时间走，CI 机器慢时取到的标签位置和画出来的对不上。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.reduce_motion = true)
        })
    });
    open_tabs(&view, 2, cx);
    let double_click = |index: usize, cx: &mut VisualTestContext| {
        let position = view.read_with(cx, |view, _| {
            view.tab_scroll
                .bounds_for_item(index)
                .expect("tab bounds")
                .center()
        });
        for click_count in [1, 2] {
            cx.simulate_event(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count,
                first_mouse: false,
            });
            cx.simulate_event(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count,
            });
        }
        cx.run_until_parked();
    };

    // 默认重命名：弹出对话框，标签数不变。
    double_click(0, cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), 3);
    // 焦点在重命名框里，没有被标签激活后的编辑器抢走。
    // 快速双击时第二次松开鼠标会在对话框画出来之前落到标签上、再激活一次标签。
    cx.update(|window, cx| view.update(cx, |view, cx| view.activate_index(0, window, cx)));
    let editor_focused = cx.update(|window, cx| {
        let editor = view.read(cx).active_editor().cloned().expect("editor");
        gpui_kit::Focusable::focus_handle(editor.read(cx), cx).contains_focused(window, cx)
    });
    assert!(!editor_focused, "焦点被编辑器抢走");
    let root_focused = cx.update(|window, cx| view.read(cx).root_focus.is_focused(window));
    assert!(!root_focused, "焦点被主视图抢走");
    cx.update(|window, cx| window.close_dialog(cx));
    cx.run_until_parked();

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.tab_double_click = TabDoubleClick::Close)
        })
    });
    double_click(0, cx);
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), 2);
}

#[gpui_kit::test]
fn draft_tabs_have_a_path_for_copy_and_reveal(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    type_text(&view, "text", cx);
    let tab = view.read_with(cx, |view, _| {
        view.session.active_tab().cloned().expect("tab")
    });
    let path = view.read_with(cx, |view, _| view.tab_path(&tab));
    assert_eq!(path, Some(fixture.data.draft_path(&tab)));

    // 不保存草稿时没有文件，右键菜单里不显示这两项。
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.persist_drafts = false)
        })
    });
    assert_eq!(view.read_with(cx, |view, _| view.tab_path(&tab)), None);
}

#[gpui_kit::test]
fn closing_the_window_asks_and_can_remember_the_choice(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use notelet_core::settings::CloseAction;

    let (fixture, view, cx) = open(cx);
    type_text(&view, "keep me", cx);
    let closes = cx.update(|window, cx| view.update(cx, |view, cx| view.should_close(window, cx)));
    cx.run_until_parked();

    // 默认询问：不关窗口，弹出询问框；草稿已经写盘。
    assert!(!closes);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    let tab = view.read_with(cx, |view, _| view.session.tabs[0].clone());
    assert_eq!(
        fixture.data.read_draft(&tab).expect("read").as_deref(),
        Some("keep me")
    );

    // 勾选「记住选择」后选托盘（macOS 上是「保留在程序坞」）：写进设置，以后直接隐藏。
    view.update(cx, |view, _| view.close_remember = true);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.finish_close(CloseAction::Tray, window, cx)
        })
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(
        view.read_with(cx, |view, _| view.settings.close_action),
        CloseAction::Tray
    );
    assert_eq!(
        fixture.data.load_settings().expect("settings").close_action,
        CloseAction::Tray
    );

    let closes = cx.update(|window, cx| view.update(cx, |view, cx| view.should_close(window, cx)));
    assert!(!closes);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "不再询问"
    );
}

#[gpui_kit::test]
fn status_messages_disappear_after_a_while(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    view.update(cx, |view, cx| view.set_status("hello", cx));
    assert_eq!(view.read_with(cx, |view, _| view.status.clone()), "hello");

    cx.executor()
        .advance_clock(super::STATUS_DURATION + std::time::Duration::from_millis(10));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.status.is_empty()));
}

#[gpui_kit::test]
fn mini_window_hides_the_chrome_and_restores_it(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "note", cx);
    let before = cx.update(|window, _| window.window_bounds());

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_toggle_mini(&super::ToggleMini, window, cx)
        })
    });
    cx.run_until_parked();
    let mini = view.read_with(cx, |view, _| view.mini);
    assert!(mini.is_some_and(|mini| mini.pinned), "默认置顶");

    // 小窗时保存会话记下的是进入小窗前的窗口。
    cx.update(|window, cx| view.update(cx, |view, _| view.capture_window_state(window)));
    let saved = view.read_with(cx, |view, _| view.session.window);
    assert_eq!(saved.width, f32::from(before.get_bounds().size.width));

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_toggle_mini_pin(&super::ToggleMiniPin, window, cx)
        })
    });
    assert!(view.read_with(cx, |view, _| view.mini.is_some_and(|mini| !mini.pinned)));

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.on_toggle_mini(&super::ToggleMini, window, cx)
        })
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.mini.is_none()));
    assert_eq!(active_text(&view, cx), "note");
}

/// 把光标放到 `offset`，焦点交给编辑器。
fn place_caret(view: &Entity<Workbench>, offset: usize, cx: &mut VisualTestContext) {
    let editor = view.read_with(cx, |view, _| view.active_editor().cloned().expect("editor"));
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.select_range(offset..offset, cx);
            editor.focus(window, cx);
        })
    });
    cx.run_until_parked();
}

fn selection(view: &Entity<Workbench>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    view.read_with(cx, |view, cx| {
        let editor = view.active_editor().expect("editor").read(cx);
        editor.selections(cx).first().cloned().expect("selection")
    })
}

#[gpui_kit::test]
fn brackets_and_quotes_pair_in_plain_text_unless_turned_off(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "", cx);
    place_caret(&view, 0, cx);
    cx.simulate_input("(");
    assert_eq!(active_text(&view, cx), "()", "纯文本也配对");
    // 输入闭括号越过补上的那个，不重复。
    cx.simulate_input(")");
    assert_eq!(active_text(&view, cx), "()");
    cx.simulate_input(" '");
    assert_eq!(active_text(&view, cx), "() '", "纯文本里单引号不配对");

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.auto_close = false)
        })
    });
    type_text(&view, "", cx);
    place_caret(&view, 0, cx);
    cx.simulate_input("[\"");
    assert_eq!(active_text(&view, cx), "[\"", "关掉后不配对");
}

#[gpui_kit::test]
fn home_goes_to_the_indent_first_then_to_the_line_start(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    type_text(&view, "a\n    let x = 1;\n", cx);
    let end = "a\n    let x = 1;".len();
    place_caret(&view, end, cx);

    cx.simulate_keystrokes("home");
    assert_eq!(selection(&view, cx), 6..6, "先到首个非空白字符");
    cx.simulate_keystrokes("home");
    assert_eq!(selection(&view, cx), 2..2, "再按到行首");
    cx.simulate_keystrokes("home");
    assert_eq!(selection(&view, cx), 6..6);

    place_caret(&view, end, cx);
    cx.simulate_keystrokes("shift-home");
    assert_eq!(
        selection(&view, cx),
        6..end,
        "Shift+Home 选到首个非空白字符"
    );

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.change_settings(window, cx, |s| s.smart_home = false)
        })
    });
    place_caret(&view, end, cx);
    cx.simulate_keystrokes("home");
    assert_eq!(selection(&view, cx), 2..2, "关掉后直接到行首");
}

#[gpui_kit::test]
fn code_themes_color_the_editor_and_follow_colors_restores_the_paper(cx: &mut TestAppContext) {
    use gpui_kit::base::input::HighlightStyleResolver as _;
    use gpui_kit::component::Theme;
    use notelet_core::settings::{CodeTheme, Theme as ThemeSetting};

    let (_fixture, view, cx) = open(cx);
    let set = |code_theme, theme, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_settings(window, cx, |s| {
                    s.code_theme = code_theme;
                    s.theme = theme;
                })
            })
        });
        cx.run_until_parked();
    };
    let editor_background = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| Theme::global(cx).highlight_theme.style.editor_background)
    };
    let keyword = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Theme::global(cx)
                .highlight_theme
                .style("keyword")
                .and_then(|style| style.color)
        })
    };

    set(CodeTheme::Monokai, ThemeSetting::Dark, cx);
    assert_eq!(editor_background(cx), Some(gpui_kit::rgb(0x272822).into()));
    assert_eq!(keyword(cx), Some(gpui_kit::rgb(0xf92672).into()));

    // 换成亮色界面，代码配色跟着换亮色版。
    set(CodeTheme::Monokai, ThemeSetting::Light, cx);
    assert_eq!(editor_background(cx), Some(gpui_kit::rgb(0xfafaf5).into()));

    // 回到「跟随配色」：编辑区是纸面色，语法颜色回到 gpui-kit 自带的。
    set(CodeTheme::FollowUi, ThemeSetting::Light, cx);
    let (background, paper_keyword) = cx.update(|_, cx| {
        let theme = Theme::global(cx);
        let default = gpui_kit::component::highlighter::HighlightTheme::default_light();
        (
            theme.background,
            default.style("keyword").and_then(|style| style.color),
        )
    });
    assert_eq!(editor_background(cx), Some(background));
    assert_eq!(keyword(cx), paper_keyword);
}

#[gpui_kit::test]
fn edit_toolbar_opens_the_appearance_page(cx: &mut TestAppContext) {
    let (_fixture, view, cx) = open(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.edit_toolbar(window, cx)));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let page = view.read_with(cx, |view, cx| {
        assert!(view.settings_open);
        view.settings_state
            .as_ref()
            .map(|state| state.read(cx).selected_index().page_ix)
    });
    assert_eq!(page, Some(1), "外观页");
}

/// Windows 上编辑区的右键菜单是 gpui-kit 画的，跟着配色；macOS 用系统菜单。
#[cfg(target_os = "windows")]
#[gpui_kit::test]
fn right_click_in_the_editor_opens_a_drawn_menu(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point, px};

    let (_fixture, view, cx) = open(cx);
    type_text(&view, "hello world\n", cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();

    let at = point(px(200.), px(200.));
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    let open = view.read_with(cx, |view, cx| {
        view.active_editor()
            .expect("editor")
            .read(cx)
            .is_context_menu_open()
    });
    assert!(open, "右键松开后弹出画出来的菜单");

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let open = view.read_with(cx, |view, cx| {
        view.active_editor()
            .expect("editor")
            .read(cx)
            .is_context_menu_open()
    });
    assert!(!open, "Esc 关掉菜单");
}

/// 「最近关闭」里这个文件的条目：(id, 是否带着未保存的修改)。
fn closed_for(
    view: &Entity<Workbench>,
    path: &std::path::Path,
    cx: &mut VisualTestContext,
) -> Vec<(notelet_core::session::TabId, bool)> {
    view.read_with(cx, |view, _| {
        view.session
            .recently_closed
            .iter()
            .filter(|closed| closed.tab.file_path() == Some(path))
            .map(|closed| {
                let dirty = matches!(
                    closed.tab.kind,
                    notelet_core::session::TabKind::File { dirty: true, .. }
                );
                (closed.tab.id, dirty)
            })
            .collect()
    })
}

fn close_tab(
    view: &Entity<Workbench>,
    id: notelet_core::session::TabId,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.close(id, window, cx)));
    flush(view, cx);
}

#[gpui_kit::test]
fn a_file_keeps_one_copy_of_its_unsaved_changes(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, first) = open_file_tab(&fixture, &view, "a.json", "{}\n", cx);
    type_text(&view, "{\"v\": 1}\n", cx);
    close_tab(&view, first, cx);

    // 再打开：显示磁盘上的文件，那份修改还在历史里；改了再关，新的修改替换旧的。
    let (_, second) = open_file_tab(&fixture, &view, "a.json", "{}\n", cx);
    assert_eq!(
        active_text(&view, cx),
        "{}\n",
        "从别的入口打开显示磁盘上的文件"
    );
    assert_eq!(closed_for(&view, &path, cx), vec![(first, true)]);
    type_text(&view, "{\"v\": 2}\n", cx);
    close_tab(&view, second, cx);
    assert_eq!(closed_for(&view, &path, cx), vec![(second, true)]);
    let draft =
        |id: notelet_core::session::TabId| fixture.data.drafts_dir().join(format!("{id}.txt"));
    assert!(!draft(first).exists(), "旧的修改连同草稿文件删掉");
    assert!(draft(second).exists());

    // 打开原文件、没改就关：那份修改留着（不理会提示等于先留着）。
    let (_, third) = open_file_tab(&fixture, &view, "a.json", "{}\n", cx);
    close_tab(&view, third, cx);
    assert_eq!(closed_for(&view, &path, cx), vec![(second, true)]);

    // 「最近关闭」里重新打开：恢复修改；文件已开着时直接切过去，不开第二个标签。
    cx.update(|window, cx| view.update(cx, |view, cx| view.reopen(second, window, cx)));
    assert_eq!(active_text(&view, cx), "{\"v\": 2}\n");
    let tabs = view.read_with(cx, |view, _| view.session.tabs.len());
    let (_, again) = open_file_tab(&fixture, &view, "a.json", "{}\n", cx);
    assert_eq!(again, second, "开着的文件不再开第二次");
    assert_eq!(view.read_with(cx, |view, _| view.session.tabs.len()), tabs);
}

#[gpui_kit::test]
fn discarding_from_the_prompt_leaves_the_diff_for_the_file_tab(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, first) = open_file_tab(&fixture, &view, "c.json", "{}\n", cx);
    type_text(&view, "{\"v\": 1}\n", cx);
    close_tab(&view, first, cx);
    let (_, second) = open_file_tab(&fixture, &view, "c.json", "{}\n", cx);

    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.compare_closed_edits(&path, window, cx))
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.compare.is_some()));

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.discard_prompted_edits(&path, window, cx)
        })
    });
    assert!(view.read_with(cx, |view, _| view.compare.is_none()));
    assert_eq!(
        view.read_with(cx, |view, _| view.session.active),
        Some(second)
    );
    assert!(closed_for(&view, &path, cx).is_empty());
}

#[gpui_kit::test]
fn a_restored_dirty_file_tab_can_compare_with_and_reload_from_disk(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, first) = open_file_tab(&fixture, &view, "d.json", "{}\n", cx);
    type_text(&view, "{\"v\": 1}\n", cx);
    close_tab(&view, first, cx);

    // 从历史重新打开：带着修改回来，可以和磁盘文件对比，也可以放弃修改重新载入。
    cx.update(|window, cx| view.update(cx, |view, cx| view.reopen(first, window, cx)));
    assert_eq!(active_text(&view, cx), "{\"v\": 1}\n");
    cx.update(|window, cx| view.update(cx, |view, cx| view.compare_with_disk(first, window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.compare.is_some()));

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.close_compare(window, cx);
            view.reload_from_disk(first, None, true, window, cx)
        })
    });
    flush(&view, cx);
    assert_eq!(active_text(&view, cx), "{}\n");
    let dirty = view.read_with(cx, |view, _| {
        view.tab(first).is_some_and(|tab| {
            matches!(
                tab.kind,
                notelet_core::session::TabKind::File { dirty: true, .. }
            )
        })
    });
    assert!(!dirty, "重新载入后不再有未保存标记");
    assert!(closed_for(&view, &path, cx).is_empty());
}
#[gpui_kit::test]
fn disk_menu_items_follow_the_active_tab(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let enabled = |view: &Entity<Workbench>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.disk_menu_enabled)
    };
    assert!(!enabled(&view, cx), "草稿标签上不可用");

    let (_, file) = open_file_tab(&fixture, &view, "m.json", "{}\n", cx);
    assert!(enabled(&view, cx), "文件标签上可用");

    cx.update(|window, cx| view.update(cx, |view, cx| view.open_history_page(window, cx)));
    assert!(!enabled(&view, cx), "历史页盖住时不可用");

    cx.update(|window, cx| view.update(cx, |view, cx| view.activate(file, window, cx)));
    assert!(enabled(&view, cx));
}
#[gpui_kit::test]
fn the_prompt_restores_or_discards_the_unsaved_changes(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    let (path, first) = open_file_tab(&fixture, &view, "b.json", "{}\n", cx);
    type_text(&view, "{\"v\": 1}\n", cx);
    close_tab(&view, first, cx);

    // 恢复：整篇换成那份修改，标签变成有未保存修改，历史里的那份移除。
    let (_, second) = open_file_tab(&fixture, &view, "b.json", "{}\n", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.restore_closed_edits(second, window, cx))
    });
    assert_eq!(active_text(&view, cx), "{\"v\": 1}\n");
    let dirty = view.read_with(cx, |view, _| {
        view.tab(second).is_some_and(|tab| {
            matches!(
                tab.kind,
                notelet_core::session::TabKind::File { dirty: true, .. }
            )
        })
    });
    assert!(dirty, "恢复后标签带修改标记");
    assert!(closed_for(&view, &path, cx).is_empty());

    // 丢弃：带修改关掉，再在提示里丢弃，只剩磁盘上的文件。
    close_tab(&view, second, cx);
    assert_eq!(closed_for(&view, &path, cx), vec![(second, true)]);
    view.update(cx, |view, cx| view.discard_closed_edits(&path, cx));
    assert!(closed_for(&view, &path, cx).is_empty());
    flush(&view, cx);
    assert!(
        !fixture
            .data
            .drafts_dir()
            .join(format!("{second}.txt"))
            .exists()
    );
}
