// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests: the Git history in the preview pane (`explorer/preview/git_history.rs`). How a
//! repository is read, and where the lines run, is tested in `arke-core`
//! (`vcs/history/tests.rs`), with real repositories.

use super::*;
use crate::explorer::TogglePreviewHistory;
use crate::settings::SettingsStore;

const DIR: &str = r"C:\repo";

/// The id of the commit number `n`.
fn id(n: usize) -> String {
    format!("{n:040x}")
}

fn folder(name: &str) -> Entry {
    Entry::new(name, EntryKind::Dir, 0, None, 0)
}

fn file(name: &str) -> Entry {
    Entry::new(name, EntryKind::File, 1, None, 0)
}

/// Adds the object `n` to the repository `dir`.
fn add_object(fs: &FakeFs, dir: &str, n: usize, kind: &str, content: &[u8]) {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    let head = format!("{kind} {}\0", content.len());
    std::io::Write::write_all(&mut packed, &[head.as_bytes(), content].concat()).unwrap();
    let objects = Path::new(dir).join(".git").join("objects");
    let at = objects.join(&id(n)[..2]).join(&id(n)[2..]);
    fs.set_content(at, packed.finish().unwrap());
}

/// Adds the folder `n` of a commit, with `items`: each one's name and object, a folder when the
/// name ends in `/`.
fn add_tree(fs: &FakeFs, dir: &str, n: usize, items: &[(&str, usize)]) {
    let mut content = Vec::new();
    for (name, of) in items {
        let mode = if name.ends_with('/') {
            "40000"
        } else {
            "100644"
        };
        let name = name.trim_end_matches('/');
        content.extend_from_slice(format!("{mode} {name}\0").as_bytes());
        let mut id = [0; 20];
        id[12..].copy_from_slice(&(*of as u64).to_be_bytes());
        content.extend_from_slice(&id);
    }
    add_object(fs, dir, n, "tree", &content);
}

/// Adds the commit `n`, made from `parents`, to the repository `dir`. Its files can't be read.
fn add_commit(fs: &FakeFs, dir: &str, n: usize, parents: &[usize]) {
    add_commit_of(fs, dir, n, parents, 0);
}

/// Adds the commit `n`, made from `parents`, with the files of the folder `tree`.
fn add_commit_of(fs: &FakeFs, dir: &str, n: usize, parents: &[usize], tree: usize) {
    let parents: String = parents
        .iter()
        .map(|parent| ["parent ", &id(*parent), "\n"].concat())
        .collect();
    let content = format!(
        "tree {}\n{parents}author A Tester <a@example.com> {n} +0000\n\
         committer A Tester <a@example.com> {n} +0000\n\nCommit {n}\n\nMore of {n}\n",
        id(tree)
    );
    add_object(fs, dir, n, "commit", content.as_bytes());
}

/// Has the branch `main` of the repository `dir` at the commit `n`.
fn move_to(fs: &FakeFs, dir: &str, n: usize) {
    let main = Path::new(dir).join(r".git\refs\heads\main");
    fs.set_content(main, format!("{}\n", id(n)).into_bytes());
}

/// The repository `dir` with `count` commits in a row, on `main`.
fn repository(fs: &FakeFs, dir: &str, count: usize) {
    let git = Path::new(dir).join(".git");
    fs.insert_dir(dir, vec![folder(".git"), folder("src"), file("a.txt")]);
    fs.insert_dir(Path::new(dir).join("src"), vec![file("b.txt")]);
    fs.insert_dir(&git, vec![folder("refs"), file("HEAD")]);
    fs.insert_dir(git.join("refs"), vec![folder("heads")]);
    fs.insert_dir(git.join(r"refs\heads"), vec![file("main")]);
    fs.set_content(git.join("HEAD"), b"ref: refs/heads/main\n".to_vec());
    for n in 1..=count {
        let parents: &[usize] = if n == 1 { &[] } else { &[n - 1] };
        add_commit(fs, dir, n, parents);
    }
    move_to(fs, dir, count);
}

fn open_pane(cx: &mut VisualTestContext) {
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| st.preview_pane = true, cx));
    });
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, what: &'static str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.debug_bounds(what)
}

fn click(cx: &mut VisualTestContext, what: &'static str) {
    let at = drawn(cx, what).unwrap_or_else(|| panic!("no {what}"));
    cx.simulate_click(at.center(), gpui::Modifiers::default());
    cx.run_until_parked();
}

fn shown(view: &Explorer, cx: &App) -> Option<Vec<String>> {
    view.git_history.read(cx).summaries()
}

/// Waits until the history shown begins with `first` and has `count` commits.
fn wait_for(cx: &mut VisualTestContext, view: &Entity<Explorer>, first: &str, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        // The time waited after a change.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let got = view.update(cx, |v, cx| shown(v, cx));
        if got
            .as_ref()
            .is_some_and(|got| got.len() == count && got.first().is_none_or(|got| got == first))
        {
            return;
        }
        assert!(Instant::now() < deadline, "shows {got:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_switch(cx: &mut VisualTestContext, view: &Entity<Explorer>, there: bool) {
    wait_until_app(cx, view, "the repository to be found", |v, cx| {
        v.git_history.read(cx).available() == there
    });
    assert_eq!(drawn(cx, "preview-side").is_some(), there);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_preview_pane_switches_to_the_history_of_a_repository(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 3);
    fs.insert_dir(r"C:\plain", vec![file("c.txt")]);
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    // Nothing is looked for while the pane is closed.
    assert!(!view.update(cx, |v, cx| v.git_history.read(cx).available()));
    open_pane(cx);
    wait_for_switch(cx, &view, true);
    assert!(drawn(cx, "history").is_none(), "the preview comes first");
    click(cx, "preview-side-history");
    wait_for(cx, &view, "Commit 3", 3);
    assert!(drawn(cx, "history-commit-2").is_some());
    let saved = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| SettingsStore::global(cx).read(cx).settings.preview_history)
    };
    assert!(saved(cx));
    // Resting on a commit says more of it.
    let row = drawn(cx, "history-commit-0").unwrap();
    cx.simulate_mouse_move(row.center(), None, gpui::Modifiers::default());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(drawn(cx, "tooltip-card").is_some());
    // A screen reader is told what a commit is, and where it is.
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let told = screen.nodes().any(|node| {
        let label = node.label();
        ["Commit 3", "More of 3", "A Tester", "main"]
            .iter()
            .all(|part| label.contains(part))
    });
    assert!(told, "the last commit isn't told of");
    // The same in a folder in it; elsewhere there is only the preview.
    let go = |cx: &mut VisualTestContext, dir: &'static str| {
        view.update(cx, |v, cx| {
            v.navigate(PathBuf::from(dir), arke_core::NavKind::New, cx);
        });
        wait_until(cx, &view, "load", loaded(dir));
    };
    go(cx, r"C:\repo\src");
    assert!(drawn(cx, "history").is_some(), "it stays meanwhile");
    wait_for(cx, &view, "Commit 3", 3);
    go(cx, r"C:\plain");
    wait_for_switch(cx, &view, false);
    assert!(drawn(cx, "history").is_none());
    go(cx, DIR);
    wait_for_switch(cx, &view, true);
    wait_for(cx, &view, "Commit 3", 3);
    // Back to the preview, of the item selected.
    click(cx, "preview-side-preview");
    assert!(!saved(cx));
    cx.simulate_keystrokes("a");
    wait_until_app(cx, &view, "the preview", |v, cx| {
        v.preview.read(cx).shown().is_some()
    });
    assert!(drawn(cx, "history").is_none());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_command_opens_the_pane_with_the_history(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 1);
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 1", 1);
    assert!(drawn(cx, "history").is_some());
    cx.dispatch_action(TogglePreviewHistory);
    assert!(drawn(cx, "history").is_none());
    assert!(drawn(cx, "preview-side").is_some(), "the pane stays open");
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_new_commit_comes_in_and_the_list_stays_where_it_is(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 200);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 200", 200);
    let heads = Path::new(r"C:\repo\.git\refs");
    let commit = |n: usize| {
        add_commit(&fs, DIR, n, &[n - 1]);
        move_to(&fs, DIR, n);
        fs.emit_changed(heads, &["main"]);
    };
    commit(201);
    wait_for(cx, &view, "Commit 201", 201);
    // At the top, the new one is seen at once.
    let scroll = view.update(cx, |v, cx| v.git_history.read(cx).scroll_handle());
    assert_eq!(scroll.offset().y, gpui::px(0.));
    let row = drawn(cx, "history-commit-0").unwrap().size.height;
    scroll.set_offset(gpui::point(gpui::px(0.), -row * 50.5));
    drawn(cx, "history");
    commit(202);
    wait_for(cx, &view, "Commit 202", 202);
    let moved = scroll.offset().y + row * 51.5;
    assert!(moved.abs() < gpui::px(1.), "off by {moved:?}");
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn older_commits_are_read_as_the_end_comes_into_view(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 1300);
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 1300", 1000);
    let row = drawn(cx, "history-commit-0").unwrap().size.height;
    let scroll = view.update(cx, |v, cx| v.git_history.read(cx).scroll_handle());
    scroll.set_offset(gpui::point(gpui::px(0.), -row * 950.));
    wait_for(cx, &view, "Commit 1300", 1300);
    assert_eq!(scroll.offset().y, -row * 950.);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_history_that_cant_be_read_says_so(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 1);
    // A commit the repository doesn't have.
    move_to(&fs, DIR, 5);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_until_app(cx, &view, "the read to fail", |v, cx| {
        v.git_history.read(cx).failed()
    });
    assert!(drawn(cx, "history").is_none());
    // It is there after all once the repository is whole again.
    move_to(&fs, DIR, 1);
    fs.emit_changed(Path::new(r"C:\repo\.git\refs"), &["main"]);
    wait_for(cx, &view, "Commit 1", 1);
}

fn files(view: &Explorer, at: usize, cx: &App) -> Option<Vec<String>> {
    view.git_history.read(cx).files(at)
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_click_on_a_commit_lists_its_files(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 100);
    add_tree(
        &fs,
        DIR,
        5001,
        &[("old.txt", 6001), ("same.txt", 6002), ("src/", 5002)],
    );
    add_tree(&fs, DIR, 5002, &[("b.txt", 6003), ("gone.txt", 6004)]);
    add_tree(
        &fs,
        DIR,
        5003,
        &[("new.txt", 6005), ("same.txt", 6002), ("src/", 5004)],
    );
    add_tree(&fs, DIR, 5004, &[("b.txt", 6006), ("moved.txt", 6001)]);
    add_commit_of(&fs, DIR, 98, &[97], 5001);
    add_commit_of(&fs, DIR, 99, &[98], 5003);
    add_commit_of(&fs, DIR, 100, &[99], 5003);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 100", 100);
    let tall = drawn(cx, "history-commit-0").unwrap().size.height;
    let next = drawn(cx, "history-commit-2").unwrap().top();
    click(cx, "history-commit-1");
    wait_until_app(cx, &view, "the files", |v, cx| files(v, 1, cx).is_some());
    let expected = [
        "A new.txt",
        "M src/b.txt",
        "D src/gone.txt",
        "R src/moved.txt",
    ];
    let listed = |cx: &mut VisualTestContext, at| view.update(cx, |v, cx| files(v, at, cx));
    assert_eq!(listed(cx, 1).unwrap(), expected);
    // The pointer still rests on the commit: nothing comes up over them.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(drawn(cx, "tooltip-card").is_none());
    // They stand between it and the next one.
    let below = drawn(cx, "history-file-1-3").unwrap();
    assert_eq!(below.bottom(), next + tall * 4.);
    assert_eq!(
        drawn(cx, "history-commit-2").unwrap().top(),
        next + tall * 4.
    );
    // Another one is open too: this one changed nothing, which a row says.
    click(cx, "history-commit-0");
    wait_until_app(cx, &view, "no files", |v, cx| {
        files(v, 0, cx).is_some_and(|files| files.is_empty())
    });
    assert!(drawn(cx, "history-file-0-0").is_some());
    assert!(drawn(cx, "history-file-1-0").is_some());
    // A screen reader is told what was done to a file.
    screen::connect(cx);
    let screen = screen::Screen::read(cx);
    let told = screen.nodes().any(|node| {
        let label = node.label();
        label.contains("src/moved.txt") && label.contains("old.txt")
    });
    assert!(told, "the file that was moved isn't told of");
    // Another click folds them away.
    click(cx, "history-commit-0");
    click(cx, "history-commit-1");
    assert!(drawn(cx, "history-file-1-0").is_none());
    assert_eq!(drawn(cx, "history-commit-2").unwrap().top(), next);
    // One whose files the repository doesn't have says so, in one row.
    click(cx, "history-commit-2");
    wait_until_app(cx, &view, "the read to fail", |v, cx| {
        v.git_history.read(cx).files_failed(2)
    });
    assert!(drawn(cx, "history-file-2-0").is_some());
    assert!(drawn(cx, "history-file-2-1").is_none());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_files_stay_open_and_in_place_as_a_commit_comes_in(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    repository(&fs, DIR, 100);
    let names: Vec<String> = (10..60).map(|n| format!("{n}.txt")).collect();
    let many: Vec<(&str, usize)> = names.iter().map(|name| (name.as_str(), 6001)).collect();
    add_tree(&fs, DIR, 5001, &[]);
    add_tree(&fs, DIR, 5002, &many);
    add_commit_of(&fs, DIR, 98, &[97], 5001);
    add_commit_of(&fs, DIR, 99, &[98], 5002);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 100", 100);
    click(cx, "history-commit-1");
    wait_until_app(cx, &view, "the files", |v, cx| {
        files(v, 1, cx).is_some_and(|files| files.len() == 50)
    });
    // Between the files, then past them.
    let scroll = view.update(cx, |v, cx| v.git_history.read(cx).scroll_handle());
    let row = drawn(cx, "history-commit-0").unwrap().size.height;
    for (n, above) in [(101, 20.5), (102, 70.5)] {
        scroll.set_offset(gpui::point(gpui::px(0.), -row * above));
        drawn(cx, "history");
        add_commit(&fs, DIR, n, &[n - 1]);
        move_to(&fs, DIR, n);
        fs.emit_changed(Path::new(r"C:\repo\.git\refs"), &["main"]);
        wait_for(cx, &view, &format!("Commit {n}"), n);
        let moved = scroll.offset().y + row * (above + 1.);
        assert!(moved.abs() < gpui::px(1.), "off by {moved:?}");
        let at = n - 99;
        let open = view.update(cx, |v, cx| files(v, at, cx));
        assert_eq!(open.map(|files| files.len()), Some(50));
    }
}

/// The history's own font and text size, chosen in Settings, are drawn at once, and nothing else
/// changes with them.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_history_has_a_text_size_of_its_own(cx: &mut TestAppContext) {
    use crate::theme;
    let fs = FakeFs::new();
    repository(&fs, DIR, 100);
    let (view, cx) = setup(cx, Arc::clone(&fs), Arc::new(FakeShell::default()), DIR);
    wait_until(cx, &view, "load", loaded(DIR));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(600.)));
    cx.dispatch_action(TogglePreviewHistory);
    wait_for(cx, &view, "Commit 100", 100);
    let set = |cx: &mut VisualTestContext, own: Option<u32>, all: Option<u32>| {
        cx.update(|window, cx| {
            SettingsStore::global(cx).update(cx, |s, cx| {
                s.update(
                    |st| {
                        st.history_text_size = own;
                        st.text_size = all;
                    },
                    cx,
                );
            });
            crate::workspace::apply_theme(window, cx);
        });
        let row = drawn(cx, "history-commit-1").unwrap().size.height;
        (row, theme::history_text().fs_12())
    };
    let px = gpui::px;
    let (row, text) = set(cx, None, None);
    let (list_row, list_text) = (theme::h_row(), theme::fs_14());
    assert_eq!((row, text), (px(24.), px(12.)));
    let (large, text) = set(cx, Some(200), None);
    assert_eq!(text, px(24.));
    assert!(large - text >= row - px(12.), "the text has its room");
    assert_eq!((theme::h_row(), theme::fs_14()), (list_row, list_text));
    // Its own counts, whatever the interface's is; without one it follows.
    assert_eq!(set(cx, Some(100), Some(150)), (row, px(12.)));
    assert_eq!(set(cx, None, Some(150)).1, px(18.));
    assert_eq!(set(cx, Some(90), None), (row, px(10.8)));
}
