//! 主视图的无界面测试：在 gpui 的测试窗口里驱动标签、自动保存、对比与算子。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use notelet_core::session::Session;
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
    let dir = tempfile::tempdir().expect("tempdir");
    let data = DataDir::new(dir.path().join("data"));
    let startup = Startup {
        locale: "en-US",
        data: data.clone(),
        persist: true,
        settings: Settings::default(),
        session: Session::new_empty(),
        open: None,
        status: None,
    };
    let (view, cx) = cx.add_window_view(|window, cx| Workbench::new(startup, window, cx));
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
fn edits_are_written_to_drafts_and_titles_follow_text(cx: &mut TestAppContext) {
    let (fixture, view, cx) = open(cx);
    type_text(&view, "select 1;\nfrom dual", cx);
    flush(&view, cx);

    let session = fixture.data.load_session().expect("load").session;
    assert_eq!(session.tabs.len(), 1);
    assert_eq!(session.tabs[0].title, "select 1;");
    let draft = fixture.data.read_draft(&session.tabs[0]).expect("read");
    assert_eq!(draft.as_deref(), Some("select 1;\nfrom dual"));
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
    assert_eq!(status, "The two tabs are identical");
}
