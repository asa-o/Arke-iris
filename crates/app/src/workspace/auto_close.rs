// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tabs left alone for a while close on their own, as in Arc (Settings › Tabs and windows; off at
//! first).
//!
//! - A tab's time runs from when it was last used: opened, shown, left for another tab, dragged,
//!   pinned or unpinned ([`Tab::touched`]). It is wall-clock time and saved with the session, so
//!   it goes on while the PC sleeps or no window is open.
//! - Never closed: a pinned tab, a tab on show, and one with something under way that closing it
//!   would lose (a file operation, a question waiting for an answer).
//! - Closed as by hand: Ctrl+Shift+T brings them back. The keyboard stays where it is.
//! - Nothing polls: one timer waits for the next tab that is due, and none runs while the setting
//!   is off or no tab can close.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{App, Context, Task, Window};

use super::{Tab, Workspace};
use crate::settings::Session;

/// The least the timer waits: a tab that is due but can't close now (a menu is open, a drag is
/// under way) is tried again after it. A shorter time picked in Settings closes nothing before
/// it either, so a slip in the list can be put right.
const WAIT_MIN: Duration = Duration::from_mins(1);

/// The most it waits: timers stand still while the PC sleeps, and this is how late a tab may close
/// after that.
const WAIT_MAX: Duration = Duration::from_mins(15);

#[cfg(test)]
thread_local! {
    /// How far ahead of the real one the clock is (tests).
    static AHEAD: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// Moves the clock the tabs' times are read from on by `by` (tests).
#[cfg(test)]
pub(crate) fn pass_time_for_test(by: Duration) {
    AHEAD.set(AHEAD.get() + by);
}

/// Now, in seconds since 1970, as [`Tab::touched`] keeps it.
pub(super) fn now() -> u64 {
    let now = SystemTime::now();
    #[cfg(test)]
    let now = now + AHEAD.get();
    now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// What a window keeps for closing its idle tabs.
#[derive(Default)]
pub(super) struct AutoClose {
    /// The tabs on show (their ids) when last looked: the one in use, and the other side's.
    shown: [Option<u64>; 2],
    /// When the next tab is due and the timer waiting for it.
    waiting: Option<(u64, Task<()>)>,
}

/// The tabs `session` showed count as used until now: they were on show until it was saved.
pub(super) fn touch_shown(session: &mut Session) {
    let now = now();
    let sides = session.split.as_ref().map(|split| split.shown);
    for ix in std::iter::once(session.active).chain(sides.into_iter().flatten()) {
        if let Some(tab) = session.tabs.get_mut(ix) {
            tab.touched = Some(now);
        }
    }
}

impl Tab {
    /// Whether closing it on its own would lose something under way in one of its panes.
    fn holds_work(&self, cx: &App) -> bool {
        self.panes
            .iter()
            .any(|pane| pane.view.read(cx).holds_work())
    }
}

impl Workspace {
    /// How long a tab is left alone before it closes; `None` while the setting is off.
    pub(super) fn auto_close_after(cx: &App) -> Option<Duration> {
        cx.try_global::<crate::settings::GlobalSettings>()
            .and_then(|g| g.0.read(cx).settings.auto_close_tabs.after())
    }

    /// Tab `ix` was used: its time starts again.
    pub(super) fn touch_tab(&mut self, ix: usize) {
        if let Some(tab) = self.tabs.get_mut(ix) {
            tab.touched = now();
        }
    }

    /// Once a frame, and before tabs close: notes which tabs are on show and which were left, and
    /// has the timer wait for the next one that is due.
    pub(super) fn sync_auto_close(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.touch_used_tabs();
        self.wait_for_idle_tab(window, cx);
    }

    /// The time of a tab starts as it is left, not as it was shown, so both the tabs that came on
    /// show and those that went are touched; so is one being dragged.
    fn touch_used_tabs(&mut self) {
        let id = |ix: usize| self.tabs.get(ix).map(|t| t.id);
        let shown = [id(self.active), self.beside_tab().and_then(id)];
        let before = std::mem::replace(&mut self.auto_close.shown, shown);
        if before != shown {
            let now = now();
            for tab in &mut self.tabs {
                let id = Some(tab.id);
                if before.contains(&id) || shown.contains(&id) {
                    tab.touched = now;
                }
            }
        }
        if let Some(dragged) = self.tab_drag.tab {
            self.touch_tab(dragged);
        }
    }

    /// Whether tab `ix` may close on its own, once it is due.
    fn may_auto_close(&self, ix: usize) -> bool {
        self.tabs
            .get(ix)
            .is_some_and(|tab| !tab.pinned && !self.auto_close.shown.contains(&Some(tab.id)))
    }

    /// Something in the window goes by the tabs as they are: a menu or the Go to folder box lists
    /// them, a drag moves them, the layout editor covers them.
    fn tabs_in_use(&self, cx: &App) -> bool {
        self.menu.is_some()
            || self.place_menu.is_some()
            || self.palette.open.is_some()
            || self.edit.is_some()
            || cx.has_active_drag()
    }

    fn wait_for_idle_tab(&mut self, window: &Window, cx: &mut Context<Self>) {
        let due = Self::auto_close_after(cx).and_then(|after| {
            (0..self.tabs.len())
                .filter(|&ix| self.may_auto_close(ix))
                .map(|ix| self.tabs[ix].touched.saturating_add(after.as_secs()))
                .min()
        });
        let Some(due) = due else {
            self.auto_close.waiting = None;
            return;
        };
        if (self.auto_close.waiting.as_ref()).is_some_and(|(waiting, _)| *waiting == due) {
            return;
        }
        let wait = Duration::from_secs(due.saturating_sub(now())).clamp(WAIT_MIN, WAIT_MAX);
        let timer = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // This timer is spent; the next one is set below, for what is left.
                if let Some((_, spent)) = this.auto_close.waiting.take() {
                    spent.detach();
                }
                this.close_idle_tabs(cx);
                this.wait_for_idle_tab(window, cx);
            });
        });
        self.auto_close.waiting = Some((due, timer));
    }

    /// Closes the tabs that were left alone for as long as the setting says.
    pub(super) fn close_idle_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(after) = Self::auto_close_after(cx) else {
            return;
        };
        self.touch_used_tabs();
        if self.tabs_in_use(cx) {
            return;
        }
        let now = now();
        let mut closed = 0;
        // From the back, so indices stay valid; the first closed is restored last.
        for ix in (0..self.tabs.len()).rev() {
            let idle = now.saturating_sub(self.tabs[ix].touched);
            if idle < after.as_secs() || !self.may_auto_close(ix) || self.tabs[ix].holds_work(cx) {
                continue;
            }
            self.remember_closed(ix, cx);
            // None of them is on show, so the tab in use stays, with the keyboard where it is.
            self.take_tab(ix, cx);
            closed += 1;
        }
        if closed > 0 {
            log::info!(
                "closed {closed} tab(s) not used for {} h",
                after.as_secs() / 3600
            );
            cx.notify();
        }
    }
}
