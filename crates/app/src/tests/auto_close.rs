// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests: tabs not used for a while close on their own (`workspace/auto_close.rs`).

use super::*;
use crate::settings::{AutoCloseTabs, Session, SessionTab, SettingsStore};
use crate::workspace::auto_close::pass_time_for_test;

const HOUR: Duration = Duration::from_hours(1);

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

fn set(cx: &mut VisualTestContext, after: AutoCloseTabs) {
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |s, cx| s.update(|st| st.auto_close_tabs = after, cx));
    });
    cx.run_until_parked();
}

/// A window with a tab on each of `C:\0`, `C:\1`..., the last one in front.
fn window_with(
    cx: &mut TestAppContext,
    tabs: usize,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = setup_workspace(cx, fake_fs(), r"C:\0");
    for n in 1..tabs {
        ws.update_in(cx, |ws, window, cx| {
            ws.open_tab(p(&format!(r"C:\{n}")), n, true, window, cx);
        });
        cx.run_until_parked();
    }
    (ws, cx)
}

fn fake_fs() -> Arc<FakeFs> {
    let fs = FakeFs::new();
    for n in 0..6 {
        fs.insert_many(format!(r"C:\{n}"), 1);
    }
    fs
}

/// `by` goes by, and the window's timer has run since.
fn pass(cx: &mut VisualTestContext, by: Duration) {
    pass_time_for_test(by);
    cx.executor().advance_clock(Duration::from_mins(16));
    cx.run_until_parked();
}

fn show(ws: &Entity<Workspace>, cx: &mut VisualTestContext, ix: usize) {
    ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
    cx.run_until_parked();
}

/// The number in each open tab's folder.
fn open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.update(cx, |ws, cx| {
        tab_paths(ws, cx)
            .into_iter()
            .map(|path| {
                let path = path.expect("on a folder");
                path.file_name().unwrap().to_string_lossy().into_owned()
            })
            .collect()
    })
}

/// Off at first: tabs stay however long they are left.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn tabs_stay_while_it_is_off(cx: &mut TestAppContext) {
    let (ws, cx) = window_with(cx, 3);
    pass(cx, 1000 * 24 * HOUR);
    assert_eq!(open(&ws, cx), ["0", "1", "2"]);
}

/// A tab's time runs from when it was last used; showing it, and leaving it, starts it again.
/// The one on show stays however long it is.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_tab_closes_once_unused_for_the_time_set(cx: &mut TestAppContext) {
    let (ws, cx) = window_with(cx, 4);
    set(cx, AutoCloseTabs::Hours6);
    pass(cx, 4 * HOUR);
    show(&ws, cx, 0);
    pass(cx, HOUR);
    show(&ws, cx, 1);
    assert_eq!(open(&ws, cx), ["0", "1", "2", "3"], "5 hours");
    pass(cx, Duration::from_mins(90));
    // 2 was left 6.5 hours ago; 3 was on show until 2.5 hours ago and 0 until 1.5.
    assert_eq!(open(&ws, cx), ["0", "1", "3"]);
    pass(cx, 100 * HOUR);
    assert_eq!(open(&ws, cx), ["1"], "the tab on show stays");

    // As closed by hand: Ctrl+Shift+T brings one back, and its time starts again.
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::workspace::ReopenClosedTab), cx));
    cx.run_until_parked();
    assert_eq!(open(&ws, cx).len(), 2);
    pass(cx, HOUR);
    assert_eq!(open(&ws, cx).len(), 2);
}

/// Pinned tabs never close; one that is unpinned has its whole time left.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn pinned_tabs_stay(cx: &mut TestAppContext) {
    let (ws, cx) = window_with(cx, 3);
    set(cx, AutoCloseTabs::Hours12);
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    cx.run_until_parked();
    pass(cx, 13 * HOUR);
    assert_eq!(open(&ws, cx), ["0", "2"]);
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    cx.run_until_parked();
    pass(cx, 11 * HOUR);
    assert_eq!(
        open(&ws, cx),
        ["0", "2"],
        "counted from when it was unpinned"
    );
    pass(cx, 2 * HOUR);
    assert_eq!(open(&ws, cx), ["2"]);
}

/// Tabs wait while a menu lists them, and closing them leaves the keyboard where it is.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn nothing_closes_under_the_go_to_box(cx: &mut TestAppContext) {
    let (ws, cx) = window_with(cx, 3);
    set(cx, AutoCloseTabs::Hours6);
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::workspace::OpenPalette), cx));
    cx.run_until_parked();
    pass(cx, 7 * HOUR);
    assert_eq!(open(&ws, cx).len(), 3);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let focused = cx.update(|window, cx| window.focused(cx));
    assert!(focused.is_some());
    // Tried again a little later.
    pass(cx, Duration::ZERO);
    assert_eq!(open(&ws, cx), ["2"]);
    assert_eq!(cx.update(|window, cx| window.focused(cx)), focused);
}

/// The time goes on while no window is open: a session that comes back is without the tabs that
/// are due by then, and keeps the time of the others. The one it showed counts as just used.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_time_goes_on_between_sessions(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.auto_close_tabs = AutoCloseTabs::Day, cx);
        });
    });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let tab = |path: &str, hours: Option<u64>, pinned: bool| SessionTab {
        touched: hours.map(|h| now - h * 3600),
        pinned,
        ..saved_tab(path, false)
    };
    let session = Session {
        tabs: vec![
            tab(r"C:\0", Some(500), true),
            tab(r"C:\1", Some(25), false),
            tab(r"C:\2", Some(20), false),
            tab(r"C:\3", None, false),
            tab(r"C:\4", Some(30), false),
        ],
        active: 4,
        ..Session::default()
    };
    let (ws, cx) = cold_window(cx, fake_fs(), session, Instant::now(), None);
    cx.run_until_parked();
    assert_eq!(open(&ws, cx), ["0", "2", "3", "4"]);
    let saved = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert_eq!(saved.active, 3);
    assert_eq!(saved.tabs[1].touched, Some(now - 20 * 3600));
    pass(cx, 5 * HOUR);
    assert_eq!(
        open(&ws, cx),
        ["0", "3", "4"],
        "2 is due; 3 had no time yet"
    );

    // Off again: no times are kept.
    set(cx, AutoCloseTabs::Never);
    let saved = ws.update(cx, |ws, cx| ws.session_snapshot(cx));
    assert!(saved.tabs.iter().all(|t| t.touched.is_none()));
}

/// Settings › Tabs and windows has the times to pick from, under what they are for.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_time_is_picked_in_settings(cx: &mut TestAppContext) {
    let (_ws, cx) = window_with(cx, 1);
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    settings_category(cx, &t!("settings.page_tabs_windows"));
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| SettingsStore::global(cx).read(cx).settings.auto_close_tabs)
    };
    for (key, now) in [
        ("down", AutoCloseTabs::Hours6),
        ("down", AutoCloseTabs::Hours12),
        ("up", AutoCloseTabs::Hours6),
        ("up", AutoCloseTabs::Never),
    ] {
        press_as(cx, "ComboBox", &t!("settings.auto_close_tabs"));
        cx.simulate_keystrokes(key);
        cx.simulate_keystrokes("enter");
        super::dialog_keys::release(cx, "enter");
        cx.run_until_parked();
        assert_eq!(picked(cx), now);
    }
}

/// The setting is written the way it reads, and one from a later version leaves it off.
#[test]
fn the_setting_is_read_back() {
    for (value, text) in [
        (AutoCloseTabs::Never, "\"never\""),
        (AutoCloseTabs::Hours6, "\"6h\""),
        (AutoCloseTabs::Days30, "\"30d\""),
    ] {
        assert_eq!(serde_json::to_string(&value).unwrap(), text);
        assert_eq!(serde_json::from_str::<AutoCloseTabs>(text).unwrap(), value);
    }
    let later: crate::settings::Settings =
        serde_json::from_str(r#"{"auto_close_tabs": "2h"}"#).unwrap();
    assert_eq!(later.auto_close_tabs, AutoCloseTabs::Never);
}
