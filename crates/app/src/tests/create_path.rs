// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests: a full path typed in the path bar that isn't there (`explorer/create_path.rs`): the
//! question, what each answer makes, and what opens then.

use super::*;
use crate::explorer::ops::UndoHistory;
use crate::settings::SettingsStore;
use crate::shell::Undo;

const HOME: &str = r"C:\home";

/// `C:\home`, shown, and an empty `C:\aaa`.
fn places() -> (Arc<FakeFs>, Arc<FakeShell>) {
    let fs = FakeFs::new();
    fs.insert_many(HOME, 1);
    fs.insert_dir(r"C:\aaa", vec![]);
    let shell = Arc::new(FakeShell::default());
    // Made items appear, and a new folder can be opened.
    let made = Arc::clone(&fs);
    *shell.on_op.lock() = Some(Box::new(move |op| match op {
        FileOp::NewFolder { parent, name } => made.insert_dir(parent.join(name), vec![]),
        FileOp::NewFile { parent, name } => made.add_file(parent, name, 0),
        _ => {}
    }));
    (fs, shell)
}

fn open(cx: &mut TestAppContext) -> (Entity<Explorer>, Arc<FakeShell>, &mut VisualTestContext) {
    let (fs, shell) = places();
    let (view, cx) = setup(cx, fs, Arc::clone(&shell), HOME);
    wait_until(cx, &view, "load", loaded(HOME));
    (view, shell, cx)
}

fn type_path(cx: &mut VisualTestContext, path: &str) {
    cx.dispatch_action(FocusPathBar);
    cx.simulate_input(path);
    cx.simulate_keystrokes("enter");
}

/// Types `path` and waits for the question; its title.
fn ask(view: &Entity<Explorer>, cx: &mut VisualTestContext, path: &str) -> String {
    type_path(cx, path);
    wait_until(cx, view, "the question", |v| v.confirm_title().is_some());
    view.update(cx, |v, _| v.confirm_title().unwrap())
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_click(at.center(), gpui::Modifiers::none());
}

fn new_folder(parent: &str, name: &str) -> FileOp {
    FileOp::NewFolder {
        parent: PathBuf::from(parent),
        name: name.into(),
    }
}

fn new_file(parent: &str, name: &str) -> FileOp {
    FileOp::NewFile {
        parent: PathBuf::from(parent),
        name: name.into(),
    }
}

/// What Ctrl+Z would undo.
fn undo(cx: &mut VisualTestContext) -> Option<Undo> {
    cx.update(|_, cx| UndoHistory::last(cx).map(|entry| entry.undo.clone()))
}

/// Enter makes the folders and the empty file, one in the other. The folder opens with the file
/// selected and not opened, and Ctrl+Z takes away all that was made.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_missing_path_is_made_with_its_file(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    let title = ask(&view, cx, r"C:\aaa\bbb\ccc\d.txt");
    assert_eq!(title, t!("confirm.create_both_title"));
    view.update(cx, |v, _| {
        assert_eq!(
            v.confirm_body().unwrap(),
            t!(
                "confirm.create_file_body",
                missing = r"bbb\ccc\d.txt",
                place = r"C:\aaa",
                name = "d.txt"
            )
        );
        assert_eq!(v.confirm_ok_label().unwrap(), t!("confirm.create_both"));
        assert_eq!(
            v.current_path(),
            Some(Path::new(HOME)),
            "it stays meanwhile"
        );
    });
    assert!(shell.ops().is_empty(), "nothing is made before the answer");

    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the new folder", loaded(r"C:\aaa\bbb\ccc"));
    assert_eq!(
        shell.ops(),
        [
            new_folder(r"C:\aaa", "bbb"),
            new_folder(r"C:\aaa\bbb", "ccc"),
            new_file(r"C:\aaa\bbb\ccc", "d.txt"),
        ]
    );
    wait_until(cx, &view, "the file selected", |v| {
        selected_name(v).as_deref() == Some("d.txt")
    });
    assert!(shell.opened.lock().is_empty(), "an empty file isn't opened");
    assert_eq!(
        undo(cx),
        Some(Undo::Remove(vec![PathBuf::from(r"C:\aaa\bbb")]))
    );
}

/// The button between the two makes the folders and leaves the file out.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_file_can_be_left_out(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    ask(&view, cx, r"C:\aaa\bbb\d.txt");
    click(cx, "confirm-between");
    wait_until(cx, &view, "the new folder", loaded(r"C:\aaa\bbb"));
    assert_eq!(shell.ops(), [new_folder(r"C:\aaa", "bbb")]);
    assert!(view.update(cx, |v, _| v.confirm_title().is_none()
        && names(v).is_empty()));
}

/// Esc makes nothing and opens nothing, and says nothing went wrong.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn saying_no_changes_nothing(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    ask(&view, cx, r"C:\aaa\bbb\d.txt");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.update(cx, |v, _| {
        assert!(v.confirm_title().is_none());
        assert_eq!(v.current_path(), Some(Path::new(HOME)));
        assert!(v.error.is_none() && v.failed.is_none());
    });
    assert!(shell.ops().is_empty());
}

/// A last name without an extension, or with a separator after it, is a folder: the question has
/// two buttons then, as it has for a file in a folder that is there. Slashes and the quotes of
/// "Copy as path" are read as everywhere in the path bar.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_question_says_what_is_missing(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    let folder = t!("confirm.create_folder_title");
    let file = t!("confirm.create_file_title");
    for (typed, title) in [
        (r"C:\aaa\bbb\ccc", &folder),
        (r"C:\aaa\v1.2\", &folder),
        (r#""C:\aaa\bbb""#, &folder),
        ("C:/aaa/bbb", &folder),
        (r"C:\aaa\d.txt", &file),
    ] {
        assert_eq!(ask(&view, cx, typed), **title, "{typed}");
        assert!(cx.debug_bounds("confirm-ok").is_some(), "{typed}");
        assert!(cx.debug_bounds("confirm-between").is_none(), "{typed}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }

    // A file alone: made where it was typed, with its folder opened.
    ask(&view, cx, r"C:\aaa\d.txt");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the file's folder", loaded(r"C:\aaa"));
    wait_until(cx, &view, "the file selected", |v| {
        selected_name(v).as_deref() == Some("d.txt")
    });
    assert_eq!(shell.ops(), [new_file(r"C:\aaa", "d.txt")]);
    let made = PathBuf::from(r"C:\aaa\d.txt");
    assert_eq!(undo(cx), Some(Undo::Remove(vec![made])));
}

/// Turned off, and for what can't be made (no such drive, a relative path), a path that isn't
/// there fails to open as it always did.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn no_question_when_off_or_nothing_can_be_made(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    let fails = |cx: &mut VisualTestContext, typed: &str| {
        view.update(cx, |v, _| v.error = None);
        type_path(cx, typed);
        wait_until(cx, &view, typed, |v| v.error.is_some());
        view.update(cx, |v, _| {
            assert!(v.confirm_title().is_none(), "{typed}");
            assert_eq!(v.current_path(), Some(Path::new(HOME)), "{typed}");
        });
    };
    fails(cx, r"Q:\new\folder");
    fails(cx, r".\new\folder");
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.create_typed_path = false, cx);
        });
    });
    fails(cx, r"C:\aaa\bbb\d.txt");
    assert!(shell.ops().is_empty());
}

/// An item that can't be made says why; nothing opens, and what was made before it can be undone.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_refused_item_is_reported(cx: &mut TestAppContext) {
    let (view, shell, cx) = open(cx);
    shell.fail_delete.lock().push((
        PathBuf::from(r"C:\aaa\bbb\ccc"),
        FailReason::AccessDenied,
        Vec::new(),
    ));
    ask(&view, cx, r"C:\aaa\bbb\ccc\d.txt");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the failure", |v| v.error.is_some());
    assert_eq!(
        shell.ops(),
        [
            new_folder(r"C:\aaa", "bbb"),
            new_folder(r"C:\aaa\bbb", "ccc"),
        ],
        "the file isn't tried"
    );
    view.update(cx, |v, _| {
        assert_eq!(v.current_path(), Some(Path::new(HOME)));
    });
    assert_eq!(
        undo(cx),
        Some(Undo::Remove(vec![PathBuf::from(r"C:\aaa\bbb")]))
    );
}

/// A folder that something else made while the question was up is used, not made a second time.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_folder_made_meanwhile_is_used(cx: &mut TestAppContext) {
    let (fs, shell) = places();
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::clone(&shell), HOME);
    wait_until(cx, &view, "load", loaded(HOME));
    ask(&view, cx, r"C:\aaa\bbb\ccc");
    fs.insert_dir(r"C:\aaa\bbb", vec![]);
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the new folder", loaded(r"C:\aaa\bbb\ccc"));
    assert_eq!(shell.ops(), [new_folder(r"C:\aaa\bbb", "ccc")]);
    assert_eq!(
        undo(cx),
        Some(Undo::Remove(vec![PathBuf::from(r"C:\aaa\bbb\ccc")])),
        "only what was made here"
    );
}

/// On the Home page the question comes over it. No leaves Home as it was; yes opens the folder in
/// this tab, with the new file selected.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_path_typed_on_home_is_made_too(cx: &mut TestAppContext) {
    let (fs, shell) = places();
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), HOME);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(HOME));
    open_home(cx, false);
    let home = Some(t!("home.title").into_owned());
    let type_there = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-l");
        cx.simulate_input(r"C:\aaa\bbb\d.txt");
        cx.simulate_keystrokes("enter");
        wait_until(cx, &view, "the question", |v| v.confirm_title().is_some());
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("confirm-ok").is_some(), "drawn over Home");
    };

    type_there(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(shown_page(cx), home, "Home stays");
    assert!(shell.ops().is_empty());

    type_there(cx);
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "the new folder", loaded(r"C:\aaa\bbb"));
    wait_until(cx, &view, "the file selected", |v| {
        selected_name(v).as_deref() == Some("d.txt")
    });
    assert_eq!(shown_page(cx), None, "Home gave way");
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 1);
}

/// A pinned tab keeps its folder: what was made opens in a tab beside it.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_opens_it_beside(cx: &mut TestAppContext) {
    let (fs, shell) = places();
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), HOME);
    let pinned = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &pinned, "load", loaded(HOME));
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    cx.run_until_parked();

    ask(&pinned, cx, r"C:\aaa\bbb\d.txt");
    cx.simulate_keystrokes("enter");
    wait_screen(cx, "a second tab", |cx| {
        ws.update(cx, |ws, _| ws.tab_views().count()) == 2
    });
    let beside = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &beside, "the new folder", loaded(r"C:\aaa\bbb"));
    wait_until(cx, &beside, "the file selected", |v| {
        selected_name(v).as_deref() == Some("d.txt")
    });
    pinned.update(cx, |v, _| {
        assert_eq!(v.current_path(), Some(Path::new(HOME)));
    });
}
