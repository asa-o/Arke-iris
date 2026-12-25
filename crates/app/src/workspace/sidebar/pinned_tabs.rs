// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The pinned tabs in the sidebar while the others are on top (`Settings::pinned_tabs_in_sidebar`):
//! a list of their own under the places, over the bottom row, that stays where it is as the tabs
//! on the strip come and go.
//!
//! - They are the window's tabs all the same: a click shows one, Ctrl+Tab goes through them first,
//!   and a saved session has them. Only where they are drawn differs (`Workspace::on_strip`).
//! - A tab of the strip let go on the list is pinned, and one of the list let go on the strip is
//!   an ordinary tab again (`tabdrag.rs`).
//! - Without pinned tabs nothing of it is drawn, and the places have the whole sidebar.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, MouseButton, MouseDownEvent, div, prelude::*};
use rust_i18n::t;

use super::layout::scrolling_over;
use super::sections::{section_label, section_rule};
use super::{Sidebar, SidebarAction, SidebarRow, row};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::settings::SettingsStore;
use crate::theme;
use crate::workspace::tabmove::{AreaPart, area_recorder};
use crate::workspace::{DraggedTab, Workspace};

/// How many pinned tabs the list shows before it scrolls, so the places keep most of the sidebar.
const MOST_ROWS: usize = 8;
/// The most of the sidebar's height it takes in a short window, for the same reason.
const MOST_OF_SIDEBAR: f32 = 0.5;
/// How many it keeps in view when the window is too short for all of them.
const LEAST_ROWS: usize = 3;

impl Sidebar {
    /// The pinned tabs under their heading; `None` while they are with the others, or there are
    /// none.
    pub(super) fn render_pinned_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = &self.props.tabs;
        let pins = tabs.aside();
        let shown = pins.iter().position(|&ix| ix == tabs.active);
        self.pins_glide
            .target(shown.map(|place| tabs.rows[pins[place]].id).as_ref());
        match shown {
            Some(place) => self.reveal_tab(place),
            None => self.tabs_revealed.set(None),
        }
        if pins.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = pins
            .iter()
            .map(|&ix| self.render_tab(ix, false, cx))
            .collect();
        // A pinned tab's height (`Self::render_tab`) and the gap after it.
        let pitch = theme::h_row_tight().min(theme::h_row_side()) + theme::s_2();
        let least = pitch * rows.len().min(LEAST_ROWS) as f32;
        let head = theme::side_rule_h() + theme::h_row_side() + theme::s_2() * 2.;
        let list = scrolling_over(
            Some(self.pins_glide.layer(self.tabs_scroll.clone())),
            div()
                .id("pinned-tab-list")
                .a11y(gpui::Role::TabList, t!("sidebar.pinned_tabs"))
                .flex()
                .flex_col()
                .gap(theme::s_2()),
            rows,
            &self.tabs_scroll,
            div()
                .flex_initial()
                .min_h_0()
                .max_h(pitch * MOST_ROWS as f32),
        )
        .relative()
        // A drag resting near the top or bottom scrolls the tabs.
        .children(crate::explorer::edge_scroller(
            self.tabs_scroll.clone(),
            crate::explorer::ScrollAxis::Vertical,
            cx,
        ))
        .child(
            crate::scrollbar::scrollbar(self.tabs_scroll.clone(), Rc::clone(&self.tabs_bar))
                .right(-theme::s_8()),
        );
        // A tab from the strip would be pinned here: the list lights up under it.
        let pinning = tabs.dragged.is_some_and(|ix| !tabs.is_aside(ix));
        Some(
            div()
                .id("pinned-tabs")
                .debug_selector(|| "pinned-tabs".to_owned())
                .relative()
                .child(area_recorder(&tabs.layout, AreaPart::Pins))
                .flex()
                .flex_col()
                .flex_initial()
                .min_h(head + least)
                .max_h(gpui::relative(MOST_OF_SIDEBAR))
                .gap(theme::s_2())
                .rounded(theme::r_8())
                .when(pinning, |d| {
                    d.drag_over::<DraggedTab>(|s, _, _, _| s.bg(theme::signal_wash()))
                })
                .on_drop(self.on_window(Workspace::drop_tab_on_pins))
                .child(section_rule("pinned-tabs"))
                .child(self.pinned_tabs_heading())
                .child(list)
                .into_any_element(),
        )
    }

    /// Their heading; its menu puts them back with the others.
    fn pinned_tabs_heading(&self) -> AnyElement {
        let id = "pinned-tabs-header";
        let title = t!("sidebar.pinned_tabs");
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .a11y(gpui::Role::Heading, title.clone())
            .flex()
            .flex_none()
            .items_center()
            .h(theme::h_row_side())
            .on_mouse_down(
                MouseButton::Right,
                self.on_window(|this, e: &MouseDownEvent, _, cx| {
                    let mut items = vec![Workspace::pinned_tabs_row(cx)];
                    items.extend(Workspace::sidebar_space_menu(cx));
                    this.open_sidebar_menu(e.position, items, cx);
                }),
            )
            .child(section_label(id, Icon::Pin, title.into_owned()))
            .into_any_element()
    }
}

impl Workspace {
    /// The menu row that moves the pinned tabs to the sidebar, or back to the strip on top.
    pub(super) fn pinned_tabs_row(cx: &App) -> SidebarRow {
        let listed = SettingsStore::try_global(cx)
            .is_some_and(|s| s.read(cx).settings.pinned_tabs_in_sidebar);
        let label = if listed {
            t!("sidebar.pins_to_top")
        } else {
            t!("sidebar.pins_to_side")
        };
        row(label, SidebarAction::PinnedTabsInSidebar(!listed))
    }
}
