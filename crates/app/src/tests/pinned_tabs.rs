// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for the pinned tabs listed in the sidebar while the others are on top
//! (`workspace/sidebar/pinned_tabs.rs`): where each tab is drawn, that a tab dragged from one to
//! the other is pinned or unpinned, and that the strip goes on working without them.

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, point, px, size};

use super::tab_drag::{move_to, release_at};
use super::*;
use crate::settings::{Settings, SettingsStore, SidebarSection, TabLayout, TabStripPlace};

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn change(cx: &mut VisualTestContext, f: impl FnOnce(&mut Settings) + 'static) {
    cx.update(|_, cx| SettingsStore::global(cx).update(cx, |s, cx| s.update(f, cx)));
    settle(cx);
}

/// Where `selector` is drawn, if it is.
fn at(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector.to_owned().leak())
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    at(cx, selector).unwrap_or_else(|| panic!("{selector} should be drawn"))
}

fn middle(cx: &mut VisualTestContext, selector: &str) -> Point<Pixels> {
    bounds(cx, selector).center()
}

/// Whether the middle of `inner` is in `outer`.
fn inside(cx: &mut VisualTestContext, inner: &str, outer: &str) -> bool {
    let at = middle(cx, inner);
    bounds(cx, outer).contains(&at)
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = middle(cx, selector);
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

/// The last part of each tab's folder, in order, with a `*` for the pinned ones.
fn tabs(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.update(cx, |ws, cx| {
        let pinned = pinned_tabs(ws, cx);
        tab_paths(ws, cx)
            .into_iter()
            .zip(pinned)
            .map(|(path, pinned)| {
                let path = path.expect("a folder");
                let name = path.file_name().expect("a name").to_string_lossy();
                format!("{name}{}", if pinned { "*" } else { "" })
            })
            .collect()
    })
}

fn active(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    ws.update(cx, |ws, _| ws.active)
}

/// A window with the tabs on top on `C:\a`, `C:\b`... (`count` of them, the last one shown), the
/// first `pins` of them pinned and listed in the sidebar.
fn window(
    cx: &mut TestAppContext,
    count: usize,
    pins: usize,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let dirs: Vec<String> = ('a'..).take(count).map(|c| format!(r"C:\{c}")).collect();
    let fs = FakeFs::new();
    for dir in &dirs {
        fs.insert_many(dir, 1);
    }
    let (ws, cx) = setup_workspace(cx, fs, &dirs[0]);
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "the first folder", loaded(&dirs[0]));
    for dir in &dirs[1..] {
        ws.update_in(cx, |ws, window, cx| {
            let end = ws.tab_views().count();
            ws.open_tab(PathBuf::from(dir), end, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, dir, loaded(dir));
    }
    for ix in 0..pins {
        ws.update(cx, |ws, cx| ws.toggle_pin(ix, cx));
    }
    cx.simulate_resize(size(px(1200.), px(800.)));
    change(cx, |s| {
        s.tab_layout = TabLayout::Horizontal;
        s.pinned_tabs_in_sidebar = true;
    });
    (ws, cx)
}

/// Presses on `selector` and drags to `to`, in steps, without letting go.
fn drag(cx: &mut VisualTestContext, selector: &str, to: Point<Pixels>) {
    let from = middle(cx, selector);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    move_to(cx, from + point(px(6.), px(2.)));
    cx.update(|_, cx| assert!(cx.has_active_drag(), "the drag should have started"));
    move_to(cx, to + point(px(1.), px(0.)));
    move_to(cx, to);
}

/// With the tabs on top the pinned ones are on the strip with them, and in the sidebar once that
/// is asked for: under the places, over the bottom row. A click shows one or the other.
#[gpui::test]
fn pinned_tabs_are_listed_under_the_places(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 4, 2);
    change(cx, |s| s.pinned_tabs_in_sidebar = false);
    assert!(at(cx, "pinned-tabs").is_none(), "with the others as built");
    for tab in ["tab-0", "tab-1", "tab-2", "tab-3"] {
        assert!(inside(cx, tab, "tab-strip"), "{tab}");
    }

    change(cx, |s| s.pinned_tabs_in_sidebar = true);
    for tab in ["tab-0", "tab-1"] {
        assert!(inside(cx, tab, "pinned-tabs"), "{tab}");
    }
    for tab in ["tab-2", "tab-3"] {
        assert!(inside(cx, tab, "tab-strip"), "{tab}");
    }
    let (places, pins) = (
        bounds(cx, "sidebar-places-frame"),
        bounds(cx, "pinned-tabs"),
    );
    assert!(pins.top() >= places.bottom(), "under the places");
    assert!(pins.bottom() <= bounds(cx, "sidebar-foot").top());
    assert!(
        bounds(cx, "tab-0").bottom() <= bounds(cx, "tab-1").top(),
        "one above the other"
    );
    // The strip starts with the first of its own.
    let strip = bounds(cx, "tab-strip");
    assert!(bounds(cx, "tab-2").left() < strip.left() + px(40.));

    click(cx, "tab-1");
    assert_eq!(active(&ws, cx), 1);
    click(cx, "tab-2");
    assert_eq!(active(&ws, cx), 2);
    click(cx, "tab-0");
    assert_eq!(active(&ws, cx), 0);

    // With the tabs in the sidebar they are all in the one list there.
    change(cx, |s| s.tab_layout = TabLayout::Vertical);
    assert!(at(cx, "pinned-tabs").is_none());
    assert!(at(cx, "tab-0").is_some() && at(cx, "tabs-header").is_some());
}

/// The same with the tabs in the title bar.
#[gpui::test]
fn the_title_bar_leaves_the_pinned_tabs_to_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 3, 1);
    change(cx, |s| s.tab_strip_place = TabStripPlace::TitleBar);
    assert!(inside(cx, "tab-0", "pinned-tabs"));
    assert!(inside(cx, "tab-1", "title-row") && inside(cx, "tab-2", "title-row"));
    // The strip is as wide as its own tabs: "+" is right after the last.
    let gap = bounds(cx, "strip-new-tab").left() - bounds(cx, "tab-2").right();
    assert!(gap >= px(0.) && gap < px(20.), "{gap:?}");
    click(cx, "tab-0");
    assert_eq!(active(&ws, cx), 0);
}

/// The list is there while there are pinned tabs; the menus of a pinned tab and of the heading
/// move them to the sidebar and back.
#[gpui::test]
fn the_menus_move_the_pinned_tabs(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 3, 1);
    let (to_side, to_top) = (t!("sidebar.pins_to_side"), t!("sidebar.pins_to_top"));
    let labels = side_menus::tab_menu_labels(cx, 0);
    assert!(labels.contains(&to_top.clone().into_owned()), "{labels:?}");
    let right = t!("sidebar.close_tabs_right").into_owned();
    assert!(!labels.contains(&right), "nothing is to its right");
    side_menus::pick(cx, &to_top);
    settle(cx);
    assert!(inside(cx, "tab-0", "tab-strip"));

    side_menus::run_tab_menu(cx, 0, &to_side);
    settle(cx);
    assert!(inside(cx, "tab-0", "pinned-tabs"));
    let heading = middle(cx, "pinned-tabs-header");
    cx.simulate_mouse_down(heading, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(heading, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    side_menus::pick(cx, &to_top);
    settle(cx);
    assert!(inside(cx, "tab-0", "tab-strip"));
    side_menus::run_tab_menu(cx, 0, &to_side);
    settle(cx);

    // An ordinary tab has no such row.
    let labels = side_menus::tab_menu_labels(cx, 1);
    assert!(!labels.contains(&to_top.into_owned()), "{labels:?}");
    cx.simulate_keystrokes("escape");
    settle(cx);

    // The last one unpinned goes to the strip, and the list with it.
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["a", "b", "c"]);
    assert!(at(cx, "pinned-tabs").is_none());
    assert!(inside(cx, "tab-0", "tab-strip"));
}

/// A tab of the strip dropped on the list is pinned; carried over it and let go elsewhere it
/// isn't, and it keeps its place on the strip.
#[gpui::test]
fn a_tab_dropped_on_the_list_is_pinned(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 4, 1);
    let on_list = middle(cx, "tab-0");
    drag(cx, "tab-3", on_list);
    settle(cx);
    assert_eq!(
        tabs(&ws, cx),
        ["a*", "b", "c", "d"],
        "not before it is let go"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["a*", "b", "c", "d"]);
    cx.simulate_mouse_up(on_list, MouseButton::Left, Modifiers::none());
    settle(cx);

    drag(cx, "tab-3", on_list);
    release_at(cx, on_list, Modifiers::none());
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["a*", "d*", "b", "c"]);
    assert!(inside(cx, "tab-1", "pinned-tabs"));
    assert!(inside(cx, "tab-2", "tab-strip"));

    // On the heading as well.
    let heading = middle(cx, "pinned-tabs-header");
    drag(cx, "tab-2", heading);
    release_at(cx, heading, Modifiers::none());
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["a*", "d*", "b*", "c"]);
}

/// One of the list dropped on the strip is an ordinary tab again, where it was let go: between
/// two tabs, or after the last on the strip's empty end.
#[gpui::test]
fn a_pinned_tab_dropped_on_the_strip_is_unpinned(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 5, 2);
    // Over the end of the first of the strip's tabs (c): after it.
    let c = bounds(cx, "tab-2");
    let after_c = point(c.right() - px(12.), c.center().y);
    drag(cx, "tab-0", after_c);
    release_at(cx, after_c, Modifiers::none());
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["b*", "c", "a", "d", "e"]);
    assert!(inside(cx, "tab-2", "tab-strip"));

    // Past the last tab.
    let end = bounds(cx, "strip-drag").center();
    let end = point(end.x.min(bounds(cx, "tab-4").right() + px(60.)), end.y);
    drag(cx, "tab-0", end);
    release_at(cx, end, Modifiers::none());
    settle(cx);
    let all = tabs(&ws, cx);
    assert!(all.iter().all(|t| !t.ends_with('*')), "{all:?}");
    assert_eq!(all.last().map(String::as_str), Some("b"), "{all:?}");
    assert!(at(cx, "pinned-tabs").is_none());
}

/// The pinned tabs are reordered in their list, up and down, and the strip's among themselves.
#[gpui::test]
fn each_is_reordered_among_its_own(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 5, 3);
    let last = bounds(cx, "tab-2");
    let to = point(last.center().x, last.bottom() - px(3.));
    drag(cx, "tab-0", to);
    settle(cx);
    move_to(cx, to + point(px(0.), px(1.)));
    release_at(cx, to, Modifiers::none());
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["b*", "c*", "a*", "d", "e"]);

    let first = bounds(cx, "tab-3");
    let to = point(first.left() + px(10.), first.center().y);
    drag(cx, "tab-4", to);
    release_at(cx, to, Modifiers::none());
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["b*", "c*", "a*", "e", "d"]);
}

/// The strip scrolls to its own tabs by their place on it, with pinned ones before them in the
/// window's order.
#[gpui::test]
fn the_strip_still_brings_its_tab_into_view(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 14, 4);
    cx.simulate_resize(size(px(900.), px(700.)));
    settle(cx);
    for ix in [13, 4, 9] {
        ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
        settle(cx);
        let (tab, strip) = (bounds(cx, &format!("tab-{ix}")), bounds(cx, "tab-strip"));
        assert!(
            tab.left() >= strip.left() - px(1.) && tab.right() <= strip.right() + px(1.),
            "tab {ix}: {tab:?} in {strip:?}"
        );
    }
    // The strip stays as it is while one of the sidebar's is shown.
    let before = ws.update(cx, |ws, _| ws.strip_offset_for_test());
    click(cx, "tab-1");
    assert_eq!(active(&ws, cx), 1);
    assert_eq!(ws.update(cx, |ws, _| ws.strip_offset_for_test()), before);
}

/// Many pinned tabs scroll in their list, and the places keep room; the one shown is brought into
/// view.
#[gpui::test]
fn a_long_list_leaves_the_places_their_room(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 14, 13);
    let sees_it = |cx: &mut VisualTestContext, ix: usize| {
        let (tab, list) = (bounds(cx, &format!("tab-{ix}")), bounds(cx, "pinned-tabs"));
        tab.top() >= list.top() && tab.bottom() <= list.bottom() + px(1.)
    };
    for height in [800., 520., 420.] {
        cx.simulate_resize(size(px(1200.), px(height)));
        settle(cx);
        for ix in [12, 0] {
            ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
            settle(cx);
            assert!(sees_it(cx, ix), "tab {ix} at {height}");
        }
        let (places, pins) = (
            bounds(cx, "sidebar-places-frame"),
            bounds(cx, "pinned-tabs"),
        );
        assert!(
            places.size.height >= pins.size.height * 0.6,
            "{places:?} over {pins:?} at {height}"
        );
        assert!(pins.top() >= places.bottom());
        assert!(
            pins.bottom() <= bounds(cx, "sidebar-foot").top() + px(1.),
            "{pins:?} at {height}"
        );
    }
}

/// With a folder on each side, both sides' pinned tabs are in the list and each strip has its own
/// tabs alone.
#[gpui::test]
fn both_sides_pinned_tabs_are_listed(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 5, 2);
    cx.simulate_resize(size(px(1500.), px(800.)));
    // b, pinned, and e to the right side.
    ws.update_in(cx, |ws, window, cx| ws.activate(1, window, cx));
    let other = t!("sidebar.tab_side").into_owned();
    side_menus::run_tab_menu(cx, 1, &other);
    settle(cx);
    side_menus::run_tab_menu(cx, 3, &other);
    settle(cx);
    assert_eq!(tabs(&ws, cx), ["a*", "c", "d", "b*", "e"]);
    for tab in ["tab-0", "tab-3"] {
        assert!(inside(cx, tab, "pinned-tabs"), "{tab}");
    }
    for tab in ["tab-1", "tab-2"] {
        assert!(inside(cx, tab, "tab-strip"), "{tab}");
    }
    assert!(inside(cx, "tab-4", "tab-strip-right"));
    for (tab, ix) in [("tab-3", 3), ("tab-1", 1), ("tab-4", 4), ("tab-0", 0)] {
        click(cx, tab);
        assert_eq!(active(&ws, cx), ix);
    }
    // Too narrow for both, one strip has the tabs of the two with a line between them.
    cx.simulate_resize(size(px(720.), px(800.)));
    settle(cx);
    assert!(at(cx, "tab-strip-right").is_none());
    assert!(at(cx, "strip-sides-line").is_some());
}

/// The collapsed sidebar has them as buttons, and the "+" of the tabs stays on the strip. A tab
/// can't be renamed where there is no room for its name.
#[gpui::test]
fn the_collapsed_sidebar_has_their_buttons(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 3, 1);
    change(cx, |s| s.sidebar_collapsed = true);
    assert!(at(cx, "sidebar-rail").is_some() && at(cx, "pinned-tabs").is_none());
    assert!(at(cx, "tab-0").is_none(), "not on the strip");
    click(cx, "rail a");
    assert_eq!(active(&ws, cx), 0);
    assert!(at(cx, "rail b").is_none(), "the others are on top");
    // The full list of the tabs in the sidebar has the button; the strip has its own.
    let new_tab = cx.update(|_, cx| crate::workspace::new_tab_label(cx));
    assert!(at(cx, &format!("rail {new_tab}")).is_none());
    assert!(at(cx, "strip-new-tab").is_some());
    change(cx, |s| s.tab_layout = TabLayout::Vertical);
    assert!(at(cx, &format!("rail {new_tab}")).is_some());
}

/// With every section of the sidebar hidden its column stays for the pinned tabs, and goes with
/// the last of them.
#[gpui::test]
fn pinned_tabs_keep_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx, 2, 1);
    change(cx, |s| {
        for section in [
            SidebarSection::Home,
            SidebarSection::Favorites,
            SidebarSection::RecycleBin,
            SidebarSection::Shelf,
            SidebarSection::ThisPc,
            SidebarSection::Network,
        ] {
            s.set_hidden(section, true);
        }
    });
    assert!(inside(cx, "tab-0", "pinned-tabs"));
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    settle(cx);
    assert!(at(cx, "pinned-tabs").is_none());
    assert!(at(cx, "window-lead").is_some(), "the column is gone");
}
