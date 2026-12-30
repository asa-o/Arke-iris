// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests: a full path typed in the path bar or the "Go to folder" box that isn't there
//! (`explorer/create_path.rs`): the question, what each answer makes, and what opens then.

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

/// A window on `C:\home`, and its pane.
fn window(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<Explorer>,
    Arc<FakeShell>,
    &mut VisualTestContext,
) {
    let (fs, shell) = places();
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::clone(&shell), HOME);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(HOME));
    (ws, view, shell, cx)
}

/// The folders of the tabs, and which tab is in front.
fn tabs(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (Vec<PathBuf>, usize) {
    ws.update(cx, |ws, cx| {
        let folders = tab_paths(ws, cx).into_iter().flatten().collect();
        (folders, ws.active)
    })
}

/// Waits for the pane in use to show `folder` with `file` selected.
fn wait_made(ws: &Entity<Workspace>, cx: &mut VisualTestContext, folder: &str, file: &str) {
    wait_screen(cx, "the new file selected", |cx| {
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        view.update(cx, |v, _| {
            loaded(folder)(v) && selected_name(v).as_deref() == Some(file)
        })
    });
}

/// Typed in the "Go to folder" box (Ctrl+T), a path that isn't there is asked about over the pane
/// in use, and no tab opens before the answer. No leaves the window as it was. Yes opens a tab on
/// the new folder, with the file selected.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_path_typed_in_the_box_is_made_in_a_new_tab(cx: &mut TestAppContext) {
    let (ws, view, shell, cx) = window(cx);
    let before = (vec![PathBuf::from(HOME)], 0);

    go_to_typed(&ws, cx, r"C:\aaa\bbb\ccc\d.txt", "enter");
    view.update(cx, |v, _| {
        assert_eq!(v.confirm_title().unwrap(), t!("confirm.create_both_title"));
    });
    assert!(ws.update(cx, |ws, _| ws.palette.open.is_none()));
    assert_eq!(tabs(&ws, cx), before, "no tab yet");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(tabs(&ws, cx), before);
    assert!(shell.ops().is_empty());
    view.update(cx, |v, _| {
        assert!(v.confirm_title().is_none() && v.error.is_none());
    });

    go_to_typed(&ws, cx, r"C:\aaa\bbb\ccc\d.txt", "enter");
    cx.simulate_keystrokes("enter");
    wait_made(&ws, cx, r"C:\aaa\bbb\ccc", "d.txt");
    let folder = PathBuf::from(r"C:\aaa\bbb\ccc");
    assert_eq!(tabs(&ws, cx), (vec![PathBuf::from(HOME), folder], 1));
    assert_eq!(
        shell.ops(),
        [
            new_folder(r"C:\aaa", "bbb"),
            new_folder(r"C:\aaa\bbb", "ccc"),
            new_file(r"C:\aaa\bbb\ccc", "d.txt"),
        ]
    );
    assert_eq!(
        undo(cx),
        Some(Undo::Remove(vec![PathBuf::from(r"C:\aaa\bbb")]))
    );
}

/// From the box too the file can be left out, and a separator at the end asks for a folder.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn only_folders_are_made_from_the_box(cx: &mut TestAppContext) {
    let (ws, view, shell, cx) = window(cx);
    go_to_typed(&ws, cx, r"C:\aaa\bbb\d.txt", "enter");
    click(cx, "confirm-between");
    wait_screen(cx, "a tab on the folder", |cx| tabs(&ws, cx).1 == 1);

    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    go_to_typed(&ws, cx, r"C:\aaa\v1.2\", "enter");
    view.update(cx, |v, _| {
        assert_eq!(
            v.confirm_title().unwrap(),
            t!("confirm.create_folder_title")
        );
    });
    cx.simulate_keystrokes("enter");
    wait_screen(cx, "a tab on the other", |cx| tabs(&ws, cx).1 == 2);
    let folders = [HOME, r"C:\aaa\bbb", r"C:\aaa\v1.2"].map(PathBuf::from);
    assert_eq!(tabs(&ws, cx).0, folders);
    assert_eq!(
        shell.ops(),
        [new_folder(r"C:\aaa", "bbb"), new_folder(r"C:\aaa", "v1.2")]
    );
}

/// Shift+Enter opens what was made beside the pane, as it opens a folder that is there.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn shift_enter_in_the_box_makes_it_beside(cx: &mut TestAppContext) {
    let (ws, _, _, cx) = window(cx);
    go_to_typed(&ws, cx, r"C:\aaa\bbb\d.txt", "shift-enter");
    cx.simulate_keystrokes("enter");
    wait_made(&ws, cx, r"C:\aaa\bbb", "d.txt");
    ws.update(cx, |ws, cx| {
        assert_eq!(ws.tab_views().count(), 1, "no tab of its own");
        let shown: Vec<_> = (ws.pane_views().iter())
            .map(|v| v.read(cx).current_path().map(Path::to_path_buf))
            .collect();
        assert_eq!(shown, [HOME, r"C:\aaa\bbb"].map(|p| Some(PathBuf::from(p))));
    });
}

/// A file missing in a folder that a tab has open: that tab comes forward with the file selected,
/// though its list is older than the file.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_file_made_from_the_box_shows_in_the_tab_on_its_folder(cx: &mut TestAppContext) {
    let (ws, _, shell, cx) = window(cx);
    go_to_typed(&ws, cx, r"C:\aaa", "enter");
    let folders: Vec<PathBuf> = [HOME, r"C:\aaa"].map(PathBuf::from).into();
    assert_eq!(
        tabs(&ws, cx),
        (folders.clone(), 1),
        "it is there: no question"
    );
    let there = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &there, "load", loaded(r"C:\aaa"));
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));

    go_to_typed(&ws, cx, r"C:\aaa\d.txt", "enter");
    cx.simulate_keystrokes("enter");
    wait_made(&ws, cx, r"C:\aaa", "d.txt");
    assert_eq!(tabs(&ws, cx), (folders, 1));
    assert_eq!(shell.ops(), [new_file(r"C:\aaa", "d.txt")]);
}

/// Over a page (Home, Settings) the question shows on it, and the page stays in its tab whatever
/// the answer.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_box_asks_over_a_page(cx: &mut TestAppContext) {
    let (ws, view, _, cx) = window(cx);
    let pages: [fn(&mut VisualTestContext); 2] = [
        |cx| open_home(cx, false),
        |cx| cx.dispatch_action(crate::workspace::OpenSettings),
    ];
    for (ix, open_page) in pages.into_iter().enumerate() {
        ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
        open_page(cx);
        cx.run_until_parked();
        let page = shown_page(cx);
        assert!(page.is_some());
        let asking = ws.update(cx, |ws, _| (ws.active_view().clone(), ws.active));
        let ask = |cx: &mut VisualTestContext| {
            go_to_typed(&ws, cx, &format!(r"C:\aaa\new{ix}\d.txt"), "enter");
            asking
                .0
                .update(cx, |v, _| assert!(v.confirm_title().is_some()));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            assert!(cx.debug_bounds("confirm-ok").is_some(), "drawn over it");
        };
        ask(cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(shown_page(cx), page);

        ask(cx);
        cx.simulate_keystrokes("enter");
        wait_made(&ws, cx, &format!(r"C:\aaa\new{ix}"), "d.txt");
        assert_eq!(shown_page(cx), None, "the new tab");
        ws.update_in(cx, |ws, window, cx| ws.activate(asking.1, window, cx));
        cx.run_until_parked();
        assert_eq!(shown_page(cx), page, "it stays in its tab");
    }
    view.update(cx, |v, _| {
        assert_eq!(v.current_path(), Some(Path::new(HOME)));
    });
}

/// Turned off, and for what can't be made, the box opens a tab that says the path isn't there, as
/// it always did.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_box_only_opens_a_tab_when_nothing_is_made(cx: &mut TestAppContext) {
    let (ws, view, shell, cx) = window(cx);
    let fails = |cx: &mut VisualTestContext, typed: &str| {
        ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
        let count = tabs(&ws, cx).0.len();
        go_to_typed(&ws, cx, typed, "enter");
        view.update(cx, |v, _| assert!(v.confirm_title().is_none(), "{typed}"));
        let tab = ws.update(cx, |ws, _| ws.active_view().clone());
        assert_ne!(tab.entity_id(), view.entity_id(), "{typed}");
        wait_until(cx, &tab, typed, |v| v.failed.is_some());
        assert_eq!(tabs(&ws, cx).0.len(), count + 1, "{typed}");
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
