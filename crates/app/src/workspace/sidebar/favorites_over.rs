// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The Favorites heading held above its list once it would scroll out of sight, as the Home row
//! is, and the favorites opened over the sidebar from it: however deep the tree under them is
//! scrolled, they are one click away.
//!
//! Held, the heading is drawn above the list and leaves an empty item in its place there, so
//! nothing under it moves as it comes and goes. Opened, the favorites are drawn once, on the card
//! over the sidebar, and the list keeps their room: they answer clicks, drags, menus and the
//! keyboard there with the same code as in the list.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, MouseDownEvent, Pixels, ScrollHandle, SharedString, canvas, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::layout::scrolling;
use super::sections::{section_id, section_rule};
use super::{DrawnAt, Sidebar};
use crate::a11y::A11yExt as _;
use crate::settings::{SettingsStore, SidebarSection};
use crate::theme;
use crate::workspace::Workspace;
use crate::workspace::sidebar_keys::Part;

/// The held heading and the card over the sidebar.
#[derive(Default)]
pub(in crate::workspace) struct FavoritesOver {
    /// The heading's place among the items of its list, as drawn last (or the empty item's, while
    /// it is held); `None`: there is no heading.
    at: Cell<Option<usize>>,
    /// How many items of that list after the heading are the favorites'.
    rows: Cell<usize>,
    /// The heading is held above its list, as of this frame.
    held: Cell<bool>,
    /// That just changed: where things were drawn last doesn't tell where they are now.
    turned: Cell<bool>,
    /// The favorites are open over the sidebar.
    open: Cell<bool>,
    /// They were, as of the frame drawn last.
    drawn_open: Cell<bool>,
    /// Meanwhile, how tall they are in the list; `None`: they take no room there (collapsed).
    room: Cell<Option<Pixels>>,
    /// The held heading and the favorites for the card, from where the sections are drawn to where
    /// the sidebar is put together.
    heading: RefCell<Option<AnyElement>>,
    card: RefCell<Vec<AnyElement>>,
    /// The card's list and its scrollbar.
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
    /// Where the sidebar's rows are, which the card is placed in.
    area: DrawnAt,
    /// A favorite was just opened from the card, which closed: the second press of a double click
    /// isn't for the row that was under it.
    opened: Rc<Cell<bool>>,
}

impl FavoritesOver {
    pub(super) const fn is_held(&self) -> bool {
        self.held.get()
    }

    pub(super) const fn is_open(&self) -> bool {
        self.open.get()
    }

    pub(super) const fn just_turned(&self) -> bool {
        self.turned.get()
    }

    pub(super) const fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// The heading is item `at` of the list being drawn, or there is none.
    pub(super) fn note_heading(&self, at: Option<usize>) {
        self.at.set(at);
    }

    /// The heading is drawn as item `at`. Returns whether it looks closed: held, it says whether the
    /// card is, not the section.
    pub(super) fn heading_at(&self, at: usize, collapsed: bool) -> bool {
        self.note_heading(Some(at));
        if self.held.get() {
            !self.open.get()
        } else {
            collapsed
        }
    }

    /// How much of the places' room the held heading takes: their list is that much shorter.
    pub(super) fn held_height(&self) -> Pixels {
        if self.held.get() {
            theme::h_row_side()
        } else {
            px(0.)
        }
    }

    fn close(&self) -> bool {
        self.room.set(None);
        self.open.replace(false)
    }
}

/// Top of item `first` to bottom of item `last` of the list `scroll`, as laid out last.
fn span(scroll: &ScrollHandle, first: usize, last: usize) -> Option<Pixels> {
    Some(scroll.bounds_for_item(last)?.bottom() - scroll.bounds_for_item(first)?.top())
}

/// How far down the list `scroll` its top edge is. The wheel may have pushed the offset past the
/// ends (see `scrolling_over`).
fn scrolled(scroll: &ScrollHandle) -> Pixels {
    -scroll.offset().y.clamp(-scroll.max_offset().y, px(0.))
}

/// Where the card goes in a sidebar `height` tall, for `wanted` of content under a heading that
/// ends at `under`: right below it, or, near the bottom (Favorites arranged under the tabs) with
/// too little room there, as far up as it needs.
fn card_top(under: Pixels, wanted: Pixels, height: Pixels) -> Pixels {
    let room = height - under;
    if wanted <= room || room >= height / 2. {
        under
    } else {
        (height - wanted).max(px(0.))
    }
}

impl Sidebar {
    /// Once a frame, before the sections are drawn: whether the Favorites heading is held, from
    /// where it was drawn last and how far its list is scrolled now.
    pub(super) fn hold_favorites(&self) {
        let over = &self.favorites_over;
        let list = self.favorites_list();
        // Noted again where it is drawn, if it still is.
        let top = over.at.take().and_then(|at| {
            let item = list.bounds_for_item(at)?;
            Some(item.top() - list.bounds().top())
        });
        // Not under the layout editor, which moves the sections where they are.
        let held =
            !crate::layout::marks::on() && top.is_some_and(|top| scrolled(list) > top + px(0.5));
        over.turned.set(over.held.replace(held) != held);
        if !held {
            over.close();
        }
        if let (true, Some(top)) = (over.is_open(), top) {
            self.follow_card_height(list, top);
        }
        // Rows are dimmed at the list's edges by where they were last (`scrolling_over`): should
        // the favorites' have changed meanwhile, that is put right by drawing once more.
        if over.drawn_open.replace(over.is_open()) != over.is_open() {
            self.frame_wanted.set(true);
        }
    }

    /// The list of the places the favorites are arranged in, whether or not the card shows them.
    fn favorites_list(&self) -> &ScrollHandle {
        if self.tiles_below.get() {
            &self.places_below_scroll
        } else {
            &self.places_scroll
        }
    }

    /// The favorites on the card got taller or shorter (a folder opened, one taken out): so does
    /// their room in the list, and the rows in view under it stay where they are.
    fn follow_card_height(&self, list: &ScrollHandle, top: Pixels) {
        let over = &self.favorites_over;
        let end = over.scroll.children_count().saturating_sub(1);
        let (Some(was), Some(now)) = (over.room.get(), span(&over.scroll, 1, end)) else {
            return;
        };
        if (now - was).abs() < px(0.5) {
            return;
        }
        over.room.set(Some(now));
        if top + theme::s_2() + was <= scrolled(list) + px(0.5) {
            let offset = list.offset();
            let y = (offset.y - (now - was)).min(px(0.));
            list.set_offset(gpui::point(offset.x, y));
        }
    }

    /// The Favorites section while its heading is held, in place of its rows in `items`: an empty
    /// item for the heading, then the favorites, or the room they take while the card has them.
    pub(super) fn push_held_favorites(
        &self,
        current: Option<&Path>,
        rule: bool,
        items: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let over = &self.favorites_over;
        let open = over.is_open();
        let offset = if open { 0 } else { items.len() };
        let part = open.then(|| self.keys.enter(Part::Over));
        let (mut pins, _) = self.render_pins(current, rule && !open, offset, cx);
        if let Some(part) = part {
            self.keys.enter(part);
        }
        // The last favorite just went, the heading with it: it is let go next frame.
        let Some(at) = over.at.get() else {
            items.extend(pins);
            return;
        };
        // For the keyboard the closed heading is where its row in the list was, above the
        // favorites, not over them where it is held.
        let key = SharedString::from(format!(
            "section-{}",
            section_id(SidebarSection::Favorites).0
        ));
        let drawn = (!open).then(|| self.keys.drawn_elsewhere(&key)).flatten();
        let place = div().flex_none().relative().children(drawn.map(|drawn| {
            canvas(
                move |bounds, _, _| drawn.set(Some(bounds)),
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
        }));
        let heading = std::mem::replace(&mut pins[at - offset], place.into_any_element());
        over.heading.replace(Some(heading));
        if !open {
            items.extend(pins);
            return;
        }
        over.card.replace(pins);
        if rule {
            items.push(section_rule(section_id(SidebarSection::Favorites).0));
        }
        over.note_heading(Some(items.len()));
        items.push(div().flex_none().into_any_element());
        if let Some(room) = over.room.get() {
            // As many items as before, the others empty: the rows after them keep their places in
            // the list.
            let gap = theme::s_2();
            let others = (over.rows.get().saturating_sub(1)).min((room / gap) as usize);
            let tall = room - gap * others as f32;
            items.push(div().flex_none().h(tall).into_any_element());
            items.extend((0..others).map(|_| div().flex_none().into_any_element()));
        }
    }

    /// The favorites were drawn in a list that has `len` items by now.
    pub(super) fn note_favorite_rows(&self, len: usize) {
        let over = &self.favorites_over;
        if !over.is_open() {
            over.rows
                .set(over.at.get().map_or(0, |at| len.saturating_sub(at + 1)));
        }
    }

    /// The heading held above the list just drawn, if it is that of the favorites.
    pub(super) fn held_heading(&self) -> Option<AnyElement> {
        let heading = self.favorites_over.heading.take()?;
        Some(
            div()
                .debug_selector(|| "favorites-held".to_owned())
                .flex_none()
                // The list follows right under it: the gap there is the one after its empty item.
                .mb(-theme::s_2())
                .child(heading)
                .into_any_element(),
        )
    }

    /// The favorites over the sidebar, under their held heading, while they are open.
    pub(super) fn render_favorites_over(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let over = &self.favorites_over;
        let rows = over.card.take();
        let area = over.area.get().filter(|_| !rows.is_empty())?;
        let list = self.favorites_list().bounds();
        let held = Bounds::from_corners(
            gpui::point(list.left(), list.top() - theme::h_row_side()),
            gpui::point(list.right(), list.top()),
        );
        let pad = theme::s_6();
        let margin = theme::s_8();
        let drawn = over.scroll.bounds().size.height;
        let content = if drawn > px(0.) {
            drawn + over.scroll.max_offset().y
        } else {
            // Placed once more when its height is known.
            self.frame_wanted.set(true);
            over.room.get().unwrap_or_default()
        };
        let height = area.size.height - margin;
        let top = card_top(
            list.top() - area.top() + theme::s_2(),
            content + pad * 2.,
            height,
        );
        let card = div()
            .id("favorites-over")
            .debug_selector(|| "favorites-over".to_owned())
            .a11y(gpui::Role::Group, t!("sidebar.favorites"))
            .occlude()
            .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                // On the heading the click closes it.
                if !held.contains(&e.position) {
                    this.close_favorites_over(cx);
                }
            }))
            .max_h(height - top)
            .flex()
            .flex_col()
            .p(pad)
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_menu())
            .child(
                scrolling(
                    div()
                        .id("favorites-over-list")
                        .flex()
                        .flex_col()
                        .gap(theme::s_2()),
                    rows,
                    &over.scroll,
                    div().flex_initial().min_h_0(),
                )
                .relative()
                .children(crate::explorer::places_edge_scroller(
                    over.scroll.clone(),
                    cx,
                ))
                .child(
                    crate::scrollbar::scrollbar(over.scroll.clone(), Rc::clone(&over.bar))
                        .right(-pad),
                ),
            );
        Some(
            div()
                .absolute()
                .top(top)
                // Its rows line up with the list's, and are as wide: the tiles are laid out alike.
                .left(theme::s_12() - pad)
                .right(theme::s_8() - pad)
                .child(crate::motion::appear(
                    card,
                    "favorites-over-appear",
                    0.,
                    -crate::motion::NUDGE,
                ))
                .into_any_element(),
        )
    }

    /// Notes where the sidebar is while the heading is held, for the card.
    pub(super) fn favorites_area(&self) -> Option<impl IntoElement + use<>> {
        let over = &self.favorites_over;
        over.is_held().then(|| over.area.noted())
    }

    /// Hears each press in the sidebar before its rows do, and keeps the rest of a double click on
    /// the card from the row that was under it.
    pub(super) fn after_card_press(
        &self,
    ) -> impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let opened = Rc::clone(&self.favorites_over.opened);
        move |e, _, cx| {
            if e.click_count <= 1 {
                opened.set(false);
            } else if opened.get() {
                cx.stop_propagation();
            }
        }
    }

    /// A click on the held heading: opens the favorites over the sidebar, or closes them.
    pub(super) fn toggle_favorites_over(&mut self, cx: &mut Context<Self>) {
        self.section_cue.0 = Some(SidebarSection::Favorites);
        self.section_cue.1.fire();
        if !self.close_favorites_over(cx) {
            let over = &self.favorites_over;
            let collapsed = SettingsStore::global(cx)
                .read(cx)
                .settings
                .is_collapsed(SidebarSection::Favorites);
            let room = over.at.get().filter(|_| !collapsed).and_then(|at| {
                let rows = over.rows.get();
                span(self.favorites_list(), at + 1, at + rows)
            });
            over.room.set(room);
            over.open.set(true);
            // From its top, and nothing known of how it was drawn the last time.
            self.favorites_over.scroll = ScrollHandle::new();
        }
        cx.notify();
    }

    /// Closes the favorites over the sidebar. Returns whether they were open.
    pub(in crate::workspace) fn close_favorites_over(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.favorites_over.close();
        if closed {
            cx.notify();
        }
        closed
    }

    /// How many items the places' list has.
    #[cfg(test)]
    pub(crate) fn places_items(&self) -> usize {
        self.places_scroll.children_count()
    }

    /// A favorite was opened: the card has done its work.
    pub(in crate::workspace) fn favorite_opened(&mut self, cx: &mut Context<Self>) {
        if self.close_favorites_over(cx) {
            self.favorites_over.opened.set(true);
        }
    }
}

impl Workspace {
    /// Escape closes the favorites open over the sidebar, wherever the keyboard is. Returns whether
    /// they were open.
    pub(in crate::workspace) fn leave_favorites_over(&self, cx: &mut Context<Self>) -> bool {
        self.sidebar.update(cx, Sidebar::close_favorites_over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_goes_under_the_heading_or_up_where_there_is_no_room() {
        let top = |under: f32, wanted: f32| card_top(px(under), px(wanted), px(600.));
        // At the top of the sidebar: right under the heading, however long it is.
        assert_eq!(top(34., 200.), px(34.));
        assert_eq!(top(34., 2000.), px(34.));
        // Near the bottom: under it while it fits, else as far up as it needs.
        assert_eq!(top(500., 80.), px(500.));
        assert_eq!(top(500., 200.), px(400.));
        assert_eq!(top(500., 2000.), px(0.));
    }
}
