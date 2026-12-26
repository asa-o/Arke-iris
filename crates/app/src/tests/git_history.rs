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

/// Adds the commit `n`, made from `parents`, to the repository `dir`.
fn add_commit(fs: &FakeFs, dir: &str, n: usize, parents: &[usize]) {
    let parents: String = parents
        .iter()
        .map(|parent| ["parent ", &id(*parent), "\n"].concat())
        .collect();
    let content = format!(
        "tree {}\n{parents}author A Tester <a@example.com> {n} +0000\n\
         committer A Tester <a@example.com> {n} +0000\n\nCommit {n}\n\nMore of {n}\n",
        id(0)
    );
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    std::io::Write::write_all(
        &mut packed,
        format!("commit {}\0{content}", content.len()).as_bytes(),
    )
    .unwrap();
    let objects = Path::new(dir).join(".git").join("objects");
    let at = objects.join(&id(n)[..2]).join(&id(n)[2..]);
    fs.set_content(at, packed.finish().unwrap());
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
