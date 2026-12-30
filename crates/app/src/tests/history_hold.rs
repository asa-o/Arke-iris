// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Back and Forward held with the mouse: the whole history drops down under the button, to go
//! several folders at once.

use gpui::{Modifiers, MouseButton, Pixels, Point, TouchEvent, TouchId, TouchPhase, point, px};

use super::*;
use crate::workspace::HOLD;

/// A window whose tab went from `C:\d0` through each folder up to `C:\d{last}`.
fn walked(
    cx: &mut TestAppContext,
    last: usize,
) -> (Entity<Workspace>, Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    for n in 0..=last {
        fs.insert_many(format!(r"C:\d{n}"), 1);
    }
    let (ws, cx) = setup_workspace(cx, fs, r"C:\d0");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "d0", loaded(r"C:\d0"));
    for n in 1..=last {
        let path = format!(r"C:\d{n}");
        view.update(cx, |e, cx| {
            e.navigate(PathBuf::from(&path), NavKind::New, cx);
        });
        wait_until(cx, &view, &path, loaded(&path));
    }
    redraw(cx);
    (ws, view, cx)
}

fn redraw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn center(cx: &mut VisualTestContext, button: &'static str) -> Point<Pixels> {
    redraw(cx);
    cx.debug_bounds(button)
        .unwrap_or_else(|| panic!("{button} should be drawn"))
        .center()
}

/// Presses the left button on `button` and keeps it down for `time`.
fn press_for(cx: &mut VisualTestContext, button: &'static str, time: Duration) -> Point<Pixels> {
    let at = center(cx, button);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.executor().advance_clock(time);
    cx.run_until_parked();
    at
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

const LONG: Duration = HOLD.saturating_add(Duration::from_millis(1));

fn menu(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    ws.update(cx, |ws, _| ws.menu_labels())
}

fn at(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    view.update(cx, |e, _| e.current_path().map(Path::to_path_buf))
}

/// `d{from}`, `d{from-1}`... down to `d{to}`, or up when `to` is further on.
fn folders(from: usize, to: usize) -> Vec<String> {
    let name = |n| format!("d{n}");
    if from >= to {
        (to..=from).rev().map(name).collect()
    } else {
        (from..=to).map(name).collect()
    }
}

/// The whole history, more than the right click lists, and the release isn't a click on the
/// button. A row goes there in one step, and Forward then has the folders passed over.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_held_button_drops_the_whole_history_down(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 20);
    let up = press_for(cx, "back", LONG);
    assert_eq!(
        menu(&ws, cx),
        Some(folders(19, 0)),
        "all of it, and only it"
    );
    release(cx, up);
    assert_eq!(menu(&ws, cx), Some(folders(19, 0)), "it stays open");
    assert_eq!(
        at(&view, cx),
        Some(PathBuf::from(r"C:\d20")),
        "the release goes nowhere"
    );
    side_menus::pick_row(cx, 16);
    wait_until(cx, &view, "d3", loaded(r"C:\d3"));
    assert_eq!(menu(&ws, cx), None, "choosing closes it");

    let up = press_for(cx, "forward", LONG);
    assert_eq!(menu(&ws, cx), Some(folders(4, 20)));
    release(cx, up);
    side_menus::pick_row(cx, 15);
    wait_until(cx, &view, "d19", loaded(r"C:\d19"));

    // The buttons carry on from there.
    let up = press_for(cx, "forward", Duration::ZERO);
    release(cx, up);
    wait_until(cx, &view, "d20", loaded(r"C:\d20"));
}

/// Under the button, like a drop-down list, and not at the pointer.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_history_drops_down_under_the_button(cx: &mut TestAppContext) {
    let (ws, _, cx) = walked(cx, 3);
    let button = cx.debug_bounds("back").expect("Back is drawn");
    let near_edge = button.origin + point(px(3.), px(3.));
    cx.simulate_mouse_down(near_edge, MouseButton::Left, Modifiers::none());
    cx.executor().advance_clock(LONG);
    cx.run_until_parked();
    let button = cx.update(|window, _| crate::popup::rect_to_screen(window, button));
    let list = ws
        .update(cx, |ws, _| ws.menu_placed_for_test())
        .expect("the list is placed");
    assert_eq!(list.left, button.left, "their left edges line up");
    assert!(
        (0..8).contains(&(list.top - button.bottom)),
        "just under it: {list:?} {button:?}"
    );
}

/// A press shorter than the hold is a click, as ever.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_short_press_goes_one_step(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 3);
    let up = press_for(cx, "back", HOLD / 2);
    release(cx, up);
    wait_until(cx, &view, "d2", loaded(r"C:\d2"));
    cx.executor().advance_clock(LONG);
    cx.run_until_parked();
    assert_eq!(menu(&ws, cx), None, "the wait ended with the release");
    assert_eq!(at(&view, cx), Some(PathBuf::from(r"C:\d2")));
}

/// One place to go to: nothing to choose, so holding opens nothing and the release goes there.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_single_step_has_no_list(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 1);
    let up = press_for(cx, "back", LONG);
    assert_eq!(menu(&ws, cx), None);
    release(cx, up);
    wait_until(cx, &view, "d0", loaded(r"C:\d0"));

    // Nothing behind now: a held button that is off does nothing.
    let up = press_for(cx, "back", LONG);
    release(cx, up);
    assert_eq!(menu(&ws, cx), None);
    assert_eq!(at(&view, cx), Some(PathBuf::from(r"C:\d0")));
}

/// The pointer slid off the button, or the button was let go outside the window or in another
/// program: no list.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_press_that_left_the_button_has_no_list(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 3);
    let on = center(cx, "back");
    let off = on + point(px(0.), px(200.));
    cx.simulate_mouse_down(on, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(off, MouseButton::Left, Modifiers::none());
    cx.executor().advance_clock(LONG);
    cx.run_until_parked();
    assert_eq!(menu(&ws, cx), None);
    release(cx, off);

    // Let go outside the window, the pointer back on the button before the wait is over.
    let outside = point(px(-50.), px(-50.));
    cx.simulate_mouse_down(on, MouseButton::Left, Modifiers::none());
    release(cx, outside);
    cx.simulate_mouse_move(on, None, Modifiers::none());
    cx.executor().advance_clock(LONG);
    cx.run_until_parked();
    assert_eq!(menu(&ws, cx), None);
    assert_eq!(at(&view, cx), Some(PathBuf::from(r"C:\d3")));
}

/// The buttons put in the panes' bars, and the collapsed sidebar's, drop it down too.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn every_back_and_forward_button_can_be_held(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 4);
    let change = |cx: &mut VisualTestContext, f: fn(&mut crate::settings::Settings)| {
        cx.update(|_, cx| {
            crate::settings::SettingsStore::global(cx).update(cx, |s, cx| s.update(f, cx));
        });
        redraw(cx);
    };
    let hold_and_pick = |cx: &mut VisualTestContext, button, listed, row, to: &str| {
        let up = press_for(cx, button, LONG);
        assert_eq!(menu(&ws, cx), Some(listed), "{button}");
        release(cx, up);
        side_menus::pick_row(cx, row);
        wait_until(cx, &view, to, loaded(to));
    };
    change(cx, |st| st.sidebar_collapsed = true);
    hold_and_pick(cx, "rail-back", folders(3, 0), 2, r"C:\d1");
    hold_and_pick(cx, "rail-forward", folders(2, 4), 2, r"C:\d4");
    change(cx, |st| {
        crate::layout::put_nav_at(st, crate::settings::NavPlace::PaneBar);
    });
    hold_and_pick(cx, "back", folders(3, 0), 3, r"C:\d0");
    hold_and_pick(cx, "forward", folders(1, 4), 1, r"C:\d2");
}

/// A finger held on the button keeps its own way: the right click's menu as it lifts, once.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_held_finger_opens_the_menu_as_it_lifts(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 3);
    let on = center(cx, "back");
    let touch = |cx: &mut VisualTestContext, phase| {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: on,
            predicted_position: None,
            force: None,
        });
        cx.run_until_parked();
    };
    touch(cx, TouchPhase::Started);
    for _ in 0..3 {
        cx.executor().advance_clock(LONG);
        cx.run_until_parked();
    }
    assert_eq!(menu(&ws, cx), None, "not while it is down");
    touch(cx, TouchPhase::Ended);
    let rows = menu(&ws, cx).expect("the button's menu");
    assert_eq!(rows[..3], folders(2, 0));
    assert!(rows.len() > 3, "with the rows that arrange the buttons");
    assert_eq!(at(&view, cx), Some(PathBuf::from(r"C:\d3")));
}

/// A history longer than the screen scrolls, and the arrow keys' row stays in view.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_keys_reach_the_end_of_a_long_history(cx: &mut TestAppContext) {
    let (ws, view, cx) = walked(cx, 60);
    let up = press_for(cx, "back", LONG);
    release(cx, up);
    assert_eq!(menu(&ws, cx).map(|m| m.len()), Some(60));
    let popup = ws
        .update(cx, |ws, _| ws.menu_window())
        .expect("the menu's window");
    let mut popup_cx = VisualTestContext::from_window(popup, &cx.cx);
    redraw(&mut popup_cx);
    let panel = popup_cx.debug_bounds("sidebar-menu").expect("the panel");
    let last = popup_cx
        .debug_bounds("sidebar-menu-item-59")
        .expect("a row");
    assert!(last.top() > panel.bottom(), "past the end at first");
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    redraw(&mut popup_cx);
    let last = popup_cx
        .debug_bounds("sidebar-menu-item-59")
        .expect("a row");
    assert!(last.bottom() <= panel.bottom(), "scrolled into view");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "d0", loaded(r"C:\d0"));
}
