// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! GPUI tests for the Favorites heading held at the top of the sidebar while the places are
//! scrolled, and the favorites it opens over them (`workspace/sidebar/favorites_over.rs`).

use gpui::{Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, point, px};

use super::*;
use crate::settings::{Settings, SettingsStore, SidebarSection};

const HEADING: &str = "pin-list-label";
const CARD: &str = "favorites-over";

fn p(name: &str) -> PathBuf {
    PathBuf::from(r"C:\w").join(name)
}

fn change(cx: &mut VisualTestContext, f: impl FnOnce(&mut Settings) + 'static) {
    cx.update(|_, cx| SettingsStore::global(cx).update(cx, |s, cx| s.update(f, cx)));
    refresh(cx);
}

fn favorites_collapsed(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        let settings = &SettingsStore::global(cx).read(cx).settings;
        settings.is_collapsed(SidebarSection::Favorites)
    })
}

fn refresh(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn drawn(cx: &mut VisualTestContext, selector: &str) -> bool {
    let id: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(id).is_some()
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    let id: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The `count`th click of a row of quick ones at `at`.
fn click_nth(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    cx.run_until_parked();
    refresh(cx);
}

fn click_on(cx: &mut VisualTestContext, selector: &str) {
    let at = bounds(cx, selector).center();
    click_nth(cx, at, 1);
}

fn scroll(ws: &Entity<Workspace>, cx: &mut VisualTestContext, y: Pixels) {
    ws.update(cx, |ws, cx| {
        ws.sidebar()
            .update(cx, |sidebar, cx| sidebar.scroll_places(y, cx));
    });
    refresh(cx);
}

fn offset(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Pixels {
    ws.update(cx, |ws, cx| ws.sidebar().read(cx).places_offset())
}

fn overflow(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Pixels {
    ws.update(cx, |ws, cx| ws.sidebar().read(cx).places_overflow())
}

fn folder(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    ws.update(cx, |ws, cx| {
        let view = ws.active_view().read(cx);
        view.display_path().map(Path::to_path_buf)
    })
}

fn near(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(1.)
}

/// A window on `C:\w` with the tiles `a` and `b`, the rows `c`, `d` and `e` under them, and under
/// Network more shares than fit.
fn window(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    let names = ["a", "b", "c", "d", "e"];
    fs.insert_dir(r"C:\w", names.iter().map(|n| dir(n)).collect());
    for name in names {
        fs.insert_dir(p(name), Vec::new());
    }
    let (ws, cx) = setup_workspace(cx, fs, r"C:\w");
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(r"C:\w"));
    cx.simulate_resize(gpui::size(px(1200.), px(700.)));
    change(cx, |st| {
        st.favorites = Some(vec![p("a"), p("b")]);
        st.pinned = vec![p("c"), p("d"), p("e")];
    });
    change_shares(cx, |shares| {
        *shares = (0..40)
            .map(|i| PathBuf::from(format!(r"\\nas\s{i:02}")))
            .collect();
    });
    refresh(cx);
    (ws, cx)
}

/// Scrolled far down, with the favorites out of sight.
fn scrolled(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = window(cx);
    scroll(&ws, cx, px(420.));
    (ws, cx)
}

/// The heading stays under Home's row however far the places are scrolled, and nothing else moves
/// as it is held or let go: the rows scroll as far as asked, and the list ends where it did.
#[gpui::test]
fn the_heading_stays_under_home_while_the_places_scroll(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx);
    let home = bounds(cx, "open-home");
    let heading = bounds(cx, HEADING);
    let network = bounds(cx, "network-header");
    let max = overflow(&ws, cx);
    assert!(max > px(420.), "the places scroll: {max:?}");
    assert!(!drawn(cx, "favorites-held"), "at the top it is in the list");

    for y in [4., 60., 420.] {
        scroll(&ws, cx, px(y));
        assert!(drawn(cx, "favorites-held"), "held at {y}");
        assert_eq!(bounds(cx, HEADING), heading, "where it was, at {y}");
        assert!(home.bottom() <= heading.top());
        let now = bounds(cx, "network-header");
        assert!(
            near(network.top() - now.top(), px(y)),
            "scrolled by {y}: {network:?} / {now:?}"
        );
        assert!(near(overflow(&ws, cx), max), "the same end at {y}");
        assert!(!drawn(cx, CARD), "nothing opens by itself");
    }

    scroll(&ws, cx, px(0.));
    assert!(!drawn(cx, "favorites-held"));
    assert_eq!(bounds(cx, HEADING), heading);
    // In the list a click collapses the section, as ever.
    click_on(cx, HEADING);
    assert!(favorites_collapsed(cx));
    assert!(!drawn(cx, CARD));
}

/// Hidden, or with nothing in it, the section has no heading to hold.
#[gpui::test]
fn no_heading_is_held_without_favorites(cx: &mut TestAppContext) {
    let (_ws, cx) = scrolled(cx);
    assert!(drawn(cx, "favorites-held"));
    change(cx, |st| {
        st.hidden_sections = vec![SidebarSection::Favorites];
    });
    assert!(!drawn(cx, "favorites-held") && !drawn(cx, HEADING));
    change(cx, |st| st.hidden_sections = Vec::new());
    assert!(drawn(cx, "favorites-held"));
    change(cx, |st| {
        st.favorites = Some(Vec::new());
        st.pinned = Vec::new();
    });
    assert!(!drawn(cx, "favorites-held") && !drawn(cx, HEADING));
}

/// A click on the held heading opens the favorites over the places, which don't move; the next
/// one, a press elsewhere or Escape closes them. The section isn't collapsed by any of it.
#[gpui::test]
fn the_held_heading_opens_the_favorites_over_the_places(cx: &mut TestAppContext) {
    let (ws, cx) = scrolled(cx);
    let at = offset(&ws, cx);
    let max = overflow(&ws, cx);
    let network = bounds(cx, "sidebar s20 (nas)").top();
    let items = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |ws, cx| ws.sidebar().read(cx).places_items())
    };
    let count = items(&ws, cx);

    click_on(cx, HEADING);
    assert_eq!(items(&ws, cx), count, "the rows keep their places in it");
    let card = bounds(cx, CARD);
    let heading = bounds(cx, HEADING);
    assert!(card.top() >= heading.bottom(), "{card:?} / {heading:?}");
    assert!(card.top() - heading.bottom() < px(8.));
    for favorite in ["tile-slot-0", "tile-slot-1", "pin-row-0", "pin-row-2"] {
        let row = bounds(cx, favorite);
        assert!(
            row.top() >= card.top() && row.bottom() <= card.bottom(),
            "{favorite} is on the card: {row:?} / {card:?}"
        );
    }
    let same = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        near(offset(ws, cx), at)
            && near(overflow(ws, cx), max)
            && near(bounds(cx, "sidebar s20 (nas)").top(), network)
    };
    assert!(same(&ws, cx), "the places stay where they were");

    click_on(cx, HEADING);
    assert!(!drawn(cx, CARD), "the heading closes them");
    assert!(same(&ws, cx));

    click_on(cx, HEADING);
    assert!(drawn(cx, CARD));
    click_nth(cx, point(px(800.), px(500.)), 1);
    assert!(!drawn(cx, CARD), "so does a press in the file list");

    click_on(cx, HEADING);
    assert!(drawn(cx, CARD));
    cx.simulate_keystrokes("escape");
    refresh(cx);
    assert!(!drawn(cx, CARD), "and Escape");
    assert!(same(&ws, cx));
    assert!(!favorites_collapsed(cx));
}

/// A favorite clicked on the card opens and the card goes. A double click is one click: its second
/// press doesn't reach the row that was under the card.
#[gpui::test]
fn a_favorite_opens_from_the_card_and_closes_it(cx: &mut TestAppContext) {
    let (ws, cx) = scrolled(cx);
    click_on(cx, HEADING);
    let row = bounds(cx, "pin-row-1").center();
    click_nth(cx, row, 1);
    assert_eq!(folder(&ws, cx), Some(p("d")));
    assert!(!drawn(cx, CARD));
    click_nth(cx, row, 2);
    assert_eq!(folder(&ws, cx), Some(p("d")), "not what is under it");

    click_on(cx, HEADING);
    click_on(cx, "tile-slot-0");
    assert_eq!(folder(&ws, cx), Some(p("a")), "a tile too");
    assert!(!drawn(cx, CARD));
}

/// The section collapsed: its heading is held all the same, and the card shows the favorites. It
/// stays collapsed in the list.
#[gpui::test]
fn collapsed_favorites_show_on_the_card(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx);
    change(cx, |st| st.toggle_collapsed(SidebarSection::Favorites));
    scroll(&ws, cx, px(300.));
    assert!(drawn(cx, "favorites-held") && !drawn(cx, "pin-row-0"));
    let share = bounds(cx, "sidebar s20 (nas)");
    click_on(cx, HEADING);
    assert!(drawn(cx, CARD) && drawn(cx, "pin-row-0") && drawn(cx, "tile-slot-0"));
    assert_eq!(bounds(cx, "sidebar s20 (nas)"), share);
    click_on(cx, HEADING);
    assert!(!drawn(cx, CARD) && !drawn(cx, "pin-row-0"));
    assert!(favorites_collapsed(cx));
}

/// A favorite taken out while the card is open leaves the rows in view where they are, then and
/// once it closes.
#[gpui::test]
fn the_places_stay_put_when_the_favorites_change_on_the_card(cx: &mut TestAppContext) {
    let (_ws, cx) = scrolled(cx);
    let share = bounds(cx, "sidebar s20 (nas)").top();
    click_on(cx, HEADING);
    change(cx, |st| st.pinned = vec![p("c")]);
    assert!(drawn(cx, CARD) && !drawn(cx, "pin-row-1"));
    let now = bounds(cx, "sidebar s20 (nas)").top();
    assert!(near(now, share), "{now:?} / {share:?}");
    click_on(cx, HEADING);
    assert!(!drawn(cx, CARD));
    let now = bounds(cx, "sidebar s20 (nas)").top();
    assert!(near(now, share), "closed: {now:?} / {share:?}");
}

/// Scrolling back up to the favorites closes the card: they are there.
#[gpui::test]
fn the_card_closes_once_the_heading_is_let_go(cx: &mut TestAppContext) {
    let (ws, cx) = scrolled(cx);
    click_on(cx, HEADING);
    assert!(drawn(cx, CARD));
    scroll(&ws, cx, px(0.));
    assert!(!drawn(cx, CARD) && drawn(cx, "pin-row-0"));
    scroll(&ws, cx, px(420.));
    assert!(!drawn(cx, CARD), "and it stays closed");
}

/// Arranged after This PC, the heading is held only once it is scrolled to; arranged under the
/// tabs, in their list, with the card inside the window.
#[gpui::test]
fn the_heading_is_held_wherever_the_section_is(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx);
    change(cx, |st| {
        st.sidebar_order = ["home", "this_pc", "favorites", "network", "tabs"]
            .map(String::from)
            .to_vec();
    });
    let top = bounds(cx, HEADING).top() - bounds(cx, "sidebar-places-frame").top();
    assert!(top > px(10.));
    scroll(&ws, cx, top - px(4.));
    assert!(!drawn(cx, "favorites-held"), "still in the list");
    let network = bounds(cx, "network-header").top();
    scroll(&ws, cx, top + px(4.));
    assert!(drawn(cx, "favorites-held"));
    let now = bounds(cx, "network-header").top();
    assert!(near(network - now, px(8.)), "{network:?} / {now:?}");

    change(cx, |st| {
        st.sidebar_order = ["tabs", "home", "favorites", "this_pc", "network"]
            .map(String::from)
            .to_vec();
    });
    let list = bounds(cx, "sidebar-places-below");
    cx.simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-400.))),
        ..Default::default()
    });
    refresh(cx);
    assert!(drawn(cx, "favorites-held"));
    click_on(cx, HEADING);
    let card = bounds(cx, CARD);
    assert!(
        card.top() >= px(0.) && card.bottom() <= px(700.),
        "{card:?}"
    );
    assert!(drawn(cx, "pin-row-2"));
}

/// The keyboard walks the rows in their order while the heading is held, and going up to it
/// scrolls back to it; on the card it walks the favorites.
#[gpui::test]
fn the_keyboard_goes_through_a_held_heading(cx: &mut TestAppContext) {
    let (ws, cx) = window(cx);
    cx.simulate_keystrokes("f6");
    refresh(cx);
    let cursor = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |ws, cx| ws.sidebar().read(cx).cursor())
    };
    let walk = |cx: &mut VisualTestContext, key: &str, times: usize| -> Vec<Option<String>> {
        (0..times)
            .map(|_| {
                cx.simulate_keystrokes(key);
                refresh(cx);
                cursor(&ws, cx)
            })
            .collect()
    };
    walk(cx, "home", 1);
    let mut down = walk(cx, "down", 30);
    assert!(drawn(cx, "favorites-held"), "scrolled down");
    let mut up = walk(cx, "up", 30);
    assert_eq!(
        up.pop().flatten().as_deref(),
        Some("section-pin-list-label")
    );
    down.pop();
    up.reverse();
    assert_eq!(up, down, "the same rows both ways");
    assert!(!drawn(cx, "favorites-held"), "back at the heading");
}
