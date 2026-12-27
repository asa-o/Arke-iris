// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The preview pane's history: the commits of the branch the folder shown is on, with lines that
//! show where branches parted and came together again.
//!
//! - In a Git working copy the side preview has a switch at its top: Preview or History. The
//!   choice is kept in the settings, for every pane and window; elsewhere the preview is as ever.
//! - Only looking: nothing here changes the repository. It is read on a background thread
//!   ([`arke_core::vcs::history`]), without running `git`.
//! - The last commits are read first, and more as the end of the list comes into view.
//! - Read again when the branch, or what other branches and tags are at, changes, and when the
//!   window is come back to. Only while it is shown: a pane or tab in the back does it once it is
//!   drawn. The commit at the top of the list stays there.
//! - Resting on a commit shows its whole message, who wrote it, when, and its id, unless its files
//!   are open.
//! - A click on a commit lists the files it changed in rows below it, and another click folds them
//!   away. They are read then, and any number of commits can be open.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arke_core::fs::{Fs, WatchCallback, WatchEvent};
use arke_core::tags::TagColor;
use arke_core::vcs::Unread;
use arke_core::vcs::graph::{self, Course, Line, Row};
use arke_core::vcs::history::{
    self, Change, ChangedFile, Commit, CommitId, History, Place, Ref, RefKind,
};
use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, HighlightStyle, Pixels, Point, Rgba,
    SharedString, StyledText, Task, UniformListScrollHandle, Window, canvas, div, fill, point,
    prelude::*, px, size, uniform_list,
};
use rust_i18n::t;

use super::super::{Explorer, Services, spawn_thread};
use super::pane::{loading_skeleton, preview_frame};
use crate::a11y::A11yExt as _;
use crate::scrollbar::ScrollbarDrag;
use crate::theme;

/// Commits read at first. Each time the end of the list comes into view, twice as many are.
const FIRST_COMMITS: usize = 1000;
/// This many rows before the end, more are read.
const NEAR_END: usize = 100;
/// A command writes several files of the repository: they are waited for before reading again.
const SETTLE: Duration = Duration::from_millis(200);
/// Most columns drawn beside a commit; lines right of them are cut off.
const MAX_COLUMNS: usize = 12;
/// Branches and tags written out beside a commit. The rest are counted, and named in the tooltip.
const REFS_SHOWN: usize = 2;
/// Most lines of a message in the tooltip.
const TOOLTIP_LINES: usize = 24;
/// Reading a commit's files says so once it takes this long; most are there at once.
const SLOW: Duration = Duration::from_millis(300);

/// The colors of the lines after the branch's own, over and over.
const COLORS: [TagColor; 6] = [
    TagColor::Orange,
    TagColor::Purple,
    TagColor::Green,
    TagColor::Red,
    TagColor::Teal,
    TagColor::Yellow,
];

fn color_of(line: usize) -> TagColor {
    line.checked_sub(1)
        .map_or(TagColor::Blue, |at| COLORS[at % COLORS.len()])
}

/// What the pane is told of ([`HistoryPane::sync`]).
#[derive(Clone, Default, PartialEq)]
pub(crate) struct HistoryProps {
    /// The folder shown, while the side preview is on and it is one whose records are read.
    pub(crate) dir: Option<PathBuf>,
    /// The history is what the side preview shows, where there is one.
    pub(crate) shown: bool,
    pub(crate) width: Pixels,
    pub(crate) bordered: bool,
}

/// Whether the folder shown has a history was found out: the switch comes or goes.
pub(crate) struct HistoryFound;

/// What was read last.
#[derive(Default)]
struct Shown {
    history: Arc<History>,
    rows: Rc<Vec<Row>>,
}

/// Tells of changes in the repository.
struct Watch {
    /// Those that could be set up.
    watches: Vec<Box<dyn Send>>,
    _heard: Task<()>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // Closing a watch waits for its thread.
        let watches = std::mem::take(&mut self.watches);
        spawn_thread("history-unwatch", move || drop(watches));
    }
}

/// Ends what runs in the background once nobody waits for it.
#[derive(Default)]
struct Running(Option<Arc<AtomicBool>>);

impl Running {
    fn start(&mut self) -> Arc<AtomicBool> {
        self.stop();
        let given_up = Arc::new(AtomicBool::new(false));
        self.0 = Some(Arc::clone(&given_up));
        given_up
    }

    fn stop(&mut self) {
        if let Some(given_up) = self.0.take() {
            given_up.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A commit whose files are listed below it.
struct Opened {
    id: CommitId,
    /// Its place among the commits shown.
    at: usize,
    /// `None` until they are read.
    files: Option<Result<Vec<ChangedFile>, Unread>>,
    since: Instant,
    /// Ends the read when the commit is closed.
    _reading: Running,
}

impl Opened {
    /// How many rows are below the commit: its files, or one that says why there are none.
    fn rows(&self) -> usize {
        match &self.files {
            Some(Ok(files)) => files.len().max(1),
            Some(Err(Unread)) | None => 1,
        }
    }
}

/// What a row of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// The commit at this place.
    Commit(usize),
    /// Below the commit [`HistoryPane::opened`] has at a place, the row of this number.
    Below(usize, usize),
}

/// The history as an entity of its own, which draws itself in the side preview's place.
pub(crate) struct HistoryPane {
    services: Services,
    props: HistoryProps,
    /// The repository of the folder shown, or of the one before until that is known.
    place: Option<Arc<Place>>,
    /// [`Self::place`] is that of the folder shown.
    placed: bool,
    placing: Running,
    /// What was read of [`Self::place`]; `None` before the first time.
    read: Option<Shown>,
    /// The commits whose files are listed, in the order of the list.
    opened: Vec<Opened>,
    reading: Running,
    /// It has to be read again.
    stale: bool,
    /// The last read failed.
    failed: bool,
    limit: usize,
    /// When reading a repository began, for the first time.
    since: Instant,
    watch: Option<Watch>,
    scroll: UniformListScrollHandle,
    scrollbar: ScrollbarDrag,
}

impl EventEmitter<HistoryFound> for HistoryPane {}

impl HistoryPane {
    pub(crate) fn new(services: Services) -> Self {
        Self {
            services,
            props: HistoryProps::default(),
            place: None,
            placed: false,
            placing: Running::default(),
            read: None,
            opened: Vec::new(),
            reading: Running::default(),
            stale: false,
            failed: false,
            limit: FIRST_COMMITS,
            since: Instant::now(),
            watch: None,
            scroll: UniformListScrollHandle::new(),
            scrollbar: ScrollbarDrag::default(),
        }
    }

    /// Whether the folder shown has a history, as far as is known.
    pub(crate) const fn available(&self) -> bool {
        self.place.is_some()
    }

    /// Before each drawing of the pane it is in: what is shown there.
    pub(crate) fn sync(&mut self, props: HistoryProps, cx: &mut Context<Self>) {
        if self.props == props {
            return;
        }
        let moved = self.props.dir != props.dir;
        self.props = props;
        if moved {
            self.find_place(cx);
        }
        if !self.props.shown && self.watch.take().is_some() {
            // What changes from now on isn't heard of.
            self.stale = true;
        }
        cx.notify();
    }

    /// The window is come back to: a repository may have been made or taken away, and what no
    /// watch tells may have changed.
    pub(crate) fn look_again(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        if self.props.dir.is_some() {
            self.find_place(cx);
        }
        cx.notify();
    }

    fn find_place(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.props.dir.clone() else {
            self.placing.stop();
            self.set_place(None);
            return;
        };
        // In the same repository, most likely, whose history stays meanwhile.
        self.placed = self
            .place
            .as_ref()
            .is_some_and(|place| dir.starts_with(&place.root));
        let given_up = self.placing.start();
        let fs = Arc::clone(&self.services.fs);
        let (tx, rx) = flume::bounded(1);
        spawn_thread("history-place", move || {
            let _ = tx.send(history::place(&*fs, &dir));
        });
        cx.spawn(async move |this, cx| {
            let Ok(found) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if given_up.load(Ordering::Relaxed) {
                    return;
                }
                this.placing.stop();
                let had = this.available();
                // Records another program holds for a moment take nothing away.
                if let Some(found) = match found {
                    Ok(found) => Some(found),
                    Err(Unread) if this.placed => None,
                    Err(Unread) => Some(None),
                } {
                    this.set_place(found);
                }
                if had != this.available() {
                    cx.emit(HistoryFound);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The folder shown is in the repository `place`.
    fn set_place(&mut self, place: Option<Place>) {
        self.placed = true;
        if self.place.as_deref() == place.as_ref() {
            return;
        }
        self.reading.stop();
        self.read = None;
        self.opened.clear();
        self.watch = None;
        self.failed = false;
        self.stale = true;
        self.limit = FIRST_COMMITS;
        self.since = Instant::now();
        self.scroll = UniformListScrollHandle::new();
        self.place = place.map(Arc::new);
    }

    /// Reads the history if it has to be, on a thread of its own.
    fn read_if_stale(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            return;
        };
        if !(self.stale && self.placed) || self.reading.0.is_some() {
            return;
        }
        self.stale = false;
        let given_up = self.reading.start();
        // Before reading, so that no change falls in between.
        let watch = self.watch.is_none().then(|| {
            let (tx, rx) = flume::bounded(1);
            self.watch = Some(Watch {
                watches: Vec::new(),
                _heard: Self::hear(rx, cx),
            });
            tx
        });
        let before = self
            .read
            .as_ref()
            .map_or_default(|read| Arc::clone(&read.history));
        let limit = self.limit;
        let fs = Arc::clone(&self.services.fs);
        let (tx, rx) = flume::bounded(1);
        let ended = Arc::clone(&given_up);
        spawn_thread("history", move || {
            let watches = watch.map(|changed| watches(&*fs, &place, &changed));
            let stale = || given_up.load(Ordering::Relaxed);
            let read = history::read(&*fs, &place, limit, &before, &stale).map(|read| {
                read.map(|history| {
                    let rows = graph::rows(&history.commits);
                    (history, rows)
                })
            });
            let _ = tx.send((watches, read));
        });
        cx.spawn(async move |this, cx| {
            let Ok((watches, read)) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // Another repository is shown by now.
                if ended.load(Ordering::Relaxed) {
                    return;
                }
                this.reading.stop();
                if let (Some(watch), Some(watches)) = (&mut this.watch, watches) {
                    watch.watches = watches;
                }
                this.failed = read.is_err();
                match read {
                    Ok(Some((history, rows))) => this.show(history, rows),
                    Ok(None) => {}
                    Err(Unread) => log::info!("the history can't be read"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Has the history read again once `changed` tells of a change.
    fn hear(changed: flume::Receiver<()>, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while changed.recv_async().await.is_ok() {
                cx.background_executor().timer(SETTLE).await;
                let _ = changed.try_recv();
                let told = this.update(cx, |this, cx| {
                    this.stale = true;
                    // Read when drawn next, which is now unless it is in the back.
                    cx.notify();
                });
                if told.is_err() {
                    break;
                }
            }
        })
    }

    /// Shows what was read.
    fn show(&mut self, history: History, rows: Vec<Row>) {
        self.keeping_place(|this| {
            let places: HashMap<CommitId, usize> = history
                .commits
                .iter()
                .enumerate()
                .map(|(at, commit)| (commit.id, at))
                .collect();
            this.opened.retain_mut(|opened| {
                let at = places.get(&opened.id);
                opened.at = at.copied().unwrap_or_default();
                at.is_some()
            });
            this.opened.sort_unstable_by_key(|opened| opened.at);
            this.read = Some(Shown {
                history: Arc::new(history),
                rows: Rc::new(rows),
            });
        });
    }

    /// Runs `change`, which changes the rows. The one at the top of the list stays there, unless
    /// that is the list's own top.
    fn keeping_place(&mut self, change: impl FnOnce(&mut Self)) {
        let base = self.scroll.0.borrow().base_handle.clone();
        let (offset, tall) = (base.offset(), row_h());
        let above = (-offset.y / tall).floor();
        let top = (above >= 1.)
            .then(|| match self.item(above as usize) {
                Item::Commit(at) => (at, None),
                Item::Below(of, row) => (self.opened[of].at, Some(row)),
            })
            .and_then(|(at, row)| Some((self.read.as_ref()?.history.commits.get(at)?.id, row)));
        change(self);
        let Some((id, row)) = top else {
            return;
        };
        let Some(at) = self
            .read
            .as_ref()
            .and_then(|read| read.history.commits.iter().position(|c| c.id == id))
        else {
            return;
        };
        let before = self.opened.iter().take_while(|opened| opened.at < at);
        let mut now = at + before.map(Opened::rows).sum::<usize>();
        if let Some(row) = row {
            let below = self.opened.iter().find(|opened| opened.at == at);
            now += below.map_or(0, |opened| (row + 1).min(opened.rows()));
        }
        base.set_offset(point(offset.x, offset.y - tall * (now as f32 - above)));
    }

    /// How many rows the list has.
    fn count(&self) -> usize {
        let commits = self
            .read
            .as_ref()
            .map_or(0, |read| read.history.commits.len());
        commits + self.opened.iter().map(Opened::rows).sum::<usize>()
    }

    /// What the row `ix` of the list is.
    fn item(&self, ix: usize) -> Item {
        let mut put_in = 0;
        for (of, opened) in self.opened.iter().enumerate() {
            let first = opened.at + 1 + put_in;
            if ix < first {
                break;
            }
            let rows = opened.rows();
            if ix < first + rows {
                return Item::Below(of, ix - first);
            }
            put_in += rows;
        }
        Item::Commit(ix - put_in)
    }

    /// Lists the files of the commit `id` below it, or folds them away.
    fn toggle(&mut self, id: CommitId, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(open) = self.opened.iter().position(|opened| opened.id == id) {
            self.opened.remove(open);
            return;
        }
        let (Some(place), Some(read)) = (self.place.clone(), &self.read) else {
            return;
        };
        let Some(at) = read.history.commits.iter().position(|c| c.id == id) else {
            return;
        };
        let mut reading = Running::default();
        let given_up = reading.start();
        let ix = self.opened.partition_point(|opened| opened.at < at);
        self.opened.insert(
            ix,
            Opened {
                id,
                at,
                files: None,
                since: Instant::now(),
                _reading: reading,
            },
        );
        let fs = Arc::clone(&self.services.fs);
        let (tx, rx) = flume::bounded(1);
        let ended = Arc::clone(&given_up);
        spawn_thread("history-files", move || {
            let stale = || given_up.load(Ordering::Relaxed);
            let _ = tx.send(history::changed_files(&*fs, &place, id, &stale));
        });
        cx.spawn(async move |this, cx| {
            let Ok(files) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // Closed meanwhile, and maybe opened again.
                if ended.load(Ordering::Relaxed) {
                    return;
                }
                if files.is_err() {
                    log::info!("the files of a commit can't be read");
                }
                this.keeping_place(|this| {
                    if let Some(opened) = this.opened.iter_mut().find(|opened| opened.id == id) {
                        opened.files = Some(files);
                    }
                });
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn items(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(read) = &self.read else {
            return Vec::new();
        };
        let commits = read.history.commits.len();
        if read.history.more && range.end + NEAR_END >= self.count() && self.limit <= commits {
            self.limit *= 2;
            self.stale = true;
            cx.notify();
        }
        range
            .filter_map(|ix| match self.item(ix) {
                Item::Commit(at) => self.commit(at, cx),
                Item::Below(of, row) => self.below(self.opened.get(of)?, row),
            })
            .collect()
    }

    /// The row of the commit at `at`.
    fn commit(&self, at: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let read = self.read.as_ref()?;
        let (commit, row) = (read.history.commits.get(at)?, read.rows.get(at)?);
        let refs = read.history.refs.get(&commit.id);
        let refs = refs.map_or(&[][..], Vec::as_slice);
        let words = {
            let (commit, shell) = (Arc::clone(commit), Arc::clone(&self.services.shell));
            let refs: Rc<[Ref]> = refs.into();
            move || about(&commit, &refs, &shell.format_time(commit.time))
        };
        let spoken = words.clone();
        let id = commit.id;
        let open = self.opened.iter().any(|opened| opened.at == at);
        Some(
            list_row(("history-commit", at))
                .debug_selector(move || format!("history-commit-{at}"))
                .a11y_lazy(gpui::Role::ListItem, spoken)
                .a11y_open_close(open, cx.weak_entity(), move |this, _, cx| {
                    this.toggle(id, cx);
                })
                .cursor_pointer()
                .when(open, |d| d.bg(theme::wash()))
                .child(beside(row.clone(), at == 0))
                .child(told(&commit.summary, &commit.author))
                .children(names(refs, color_of(row.color)))
                // It would cover the files, right after the click that opened them.
                .when(!open, |d| {
                    d.tooltip(move |window, cx| crate::workspace::Tooltip::view(words(), window, cx))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)))
                .into_any_element(),
        )
    }

    /// The row `row` below the commit `opened`.
    fn below(&self, opened: &Opened, row: usize) -> Option<AnyElement> {
        let lines = self.read.as_ref()?.rows.get(opened.at)?;
        let at = opened.at;
        let line = list_row(SharedString::from(format!("history-file-{at}-{row}")))
            .debug_selector(move || format!("history-file-{at}-{row}"))
            .child(passing(lines));
        let note = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .text_size(theme::history_text().fs_12())
                .text_color(theme::text_subtle())
                .child(text)
        };
        let files = match &opened.files {
            Some(Ok(files)) if files.is_empty() => {
                return Some(
                    line.child(note(t!("git_history.no_files").into()))
                        .into_any_element(),
                );
            }
            Some(Ok(files)) => files,
            Some(Err(Unread)) => {
                let text = t!("git_history.files_unreadable").into();
                return Some(line.child(note(text)).into_any_element());
            }
            None if opened.since.elapsed() >= SLOW => {
                return Some(
                    line.child(note(t!("info.loading").into()))
                        .into_any_element(),
                );
            }
            None => return Some(line.into_any_element()),
        };
        let file = files.get(row)?;
        let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let (letter, color) = mark(&file.change);
        let words = {
            let file = file.clone();
            move || format!("{}\n{}", file.path, change_words(&file.change))
        };
        let spoken = words.clone();
        Some(
            line.a11y_lazy(gpui::Role::ListItem, spoken)
                .child(
                    div()
                        .flex_none()
                        .w(theme::history_text().width_for(12.))
                        .text_center()
                        .text_size(theme::history_text().fs_11())
                        .font_weight(theme::FW_STRONG)
                        .text_color(color)
                        .child(letter),
                )
                .child(told(name, folder))
                .tooltip(move |window, cx| crate::workspace::Tooltip::view(words(), window, cx))
                .into_any_element(),
        )
    }

    fn contents(&self, cx: &mut Context<Self>) -> AnyElement {
        let note = |text: String| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::history_text().fs_12())
                .text_color(theme::text_subtle())
                .child(text)
                .into_any_element()
        };
        let Some(read) = self.read.as_ref().filter(|_| self.placed) else {
            return if self.failed && self.placed {
                note(t!("git_history.unreadable").into_owned())
            } else {
                loading_skeleton(self.since)
            };
        };
        if read.history.commits.is_empty() {
            return note(t!("git_history.none").into_owned());
        }
        let list = uniform_list(
            "history-commits",
            self.count(),
            cx.processor(|this, range, _, cx| this.items(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .id("history")
            .debug_selector(|| "history".to_owned())
            .a11y(gpui::Role::List, t!("git_history.title"))
            .relative()
            .size_full()
            .child(list)
            .child(crate::scrollbar::scrollbar(
                self.scroll.0.borrow().base_handle.clone(),
                Rc::clone(&self.scrollbar),
            ))
            .into_any_element()
    }

    /// Tests: the messages shown, the latest first; `None` before they are read.
    #[cfg(test)]
    pub(crate) fn summaries(&self) -> Option<Vec<String>> {
        let read = self.read.as_ref().filter(|_| self.placed)?;
        let commits = read.history.commits.iter();
        Some(commits.map(|commit| commit.summary.clone()).collect())
    }

    /// Tests: the files listed below the commit at `at`, with what was done to each; `None` when
    /// it isn't open, or they aren't read.
    #[cfg(test)]
    pub(crate) fn files(&self, at: usize) -> Option<Vec<String>> {
        let opened = self.opened.iter().find(|opened| opened.at == at)?;
        let files = opened.files.as_ref()?.as_ref().ok()?;
        let told = files.iter();
        Some(
            told.map(|file| format!("{} {}", mark(&file.change).0, file.path))
                .collect(),
        )
    }

    /// Tests: the files of the commit at `at` couldn't be read.
    #[cfg(test)]
    pub(crate) fn files_failed(&self, at: usize) -> bool {
        let mut opened = self.opened.iter();
        opened.any(|opened| opened.at == at && matches!(opened.files, Some(Err(Unread))))
    }

    /// Tests: the last read failed.
    #[cfg(test)]
    pub(crate) const fn failed(&self) -> bool {
        self.failed
    }

    /// Tests: the list's scroll state.
    #[cfg(test)]
    pub(crate) fn scroll_handle(&self) -> gpui::ScrollHandle {
        self.scroll.0.borrow().base_handle.clone()
    }
}

impl Render for HistoryPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::redraw::drawing(cx.entity_id());
        self.read_if_stale(cx);
        preview_frame(self.props.width)
            .when(self.props.bordered, |frame| {
                frame.border_l_1().border_color(theme::line())
            })
            .px(theme::s_8())
            .pt(theme::s_8())
            .pb(theme::s_2())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when_some(theme::history_font(), gpui::Styled::font_family)
                    .child(self.contents(cx)),
            )
    }
}

impl Explorer {
    /// Before each render, and before the split tab's shared preview is drawn: what the history
    /// is of.
    pub(super) fn sync_history(&mut self, cx: &mut Context<Self>) {
        let side = self.preview_shown() || self.hosts_shared_preview();
        let dir = self
            .current_path()
            .filter(|_| side && !self.off_disk())
            .map(std::path::Path::to_path_buf)
            .filter(|dir| self.media.update(cx, |m, _| m.media_allowed(dir)));
        let on = crate::prefs::preview_history();
        let props = HistoryProps {
            dir,
            shown: side && on,
            width: self.preview_w(),
            bordered: !self.hosts_shared_preview(),
        };
        self.git_history
            .update(cx, |history, cx| history.sync(props, cx));
        self.git_history_on = self.git_history.read(cx).available().then_some(on);
    }

    /// The side preview's contents `inner`, under the switch between them and the history where
    /// there is one.
    pub(super) fn with_history(&self, inner: impl FnOnce() -> AnyElement) -> AnyElement {
        let Some(on) = self.git_history_on else {
            return inner();
        };
        let bordered = !self.hosts_shared_preview();
        div()
            .w(self.preview_w())
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(theme::s_16())
                    .pt(theme::s_12())
                    .when(bordered, |d| d.border_l_1().border_color(theme::line()))
                    .child(switch(on)),
            )
            .child(div().flex_1().min_h_0().child(if on {
                self.git_history.clone().into_any_element()
            } else {
                inner()
            }))
            .into_any_element()
    }

    /// The "Show or hide the Git history" command: opens the preview pane with it when that is
    /// closed.
    pub(in crate::explorer) fn toggle_preview_history(
        &mut self,
        _: &super::super::TogglePreviewHistory,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hidden = !self.display.preview_pane;
        if hidden {
            crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|st| st.preview_pane = true, cx);
            });
        }
        show_history(hidden || !crate::prefs::preview_history(), cx);
    }
}

/// Shows the history in the side preview, or the preview again: the switch and the command. Kept
/// in the settings, so every pane and window follows, and the next start too.
fn show_history(on: bool, cx: &mut App) {
    crate::prefs::set_preview_history(on, cx);
    crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
        store.update(|st| st.preview_history = on, cx);
    });
}

/// Preview or History.
fn switch(history: bool) -> impl IntoElement {
    let choices = [
        ("preview-side-preview", false, t!("git_history.preview")),
        ("preview-side-history", true, t!("git_history.title")),
    ];
    crate::components::Segmented::new()
        .into_div()
        .id("preview-side")
        .debug_selector(|| "preview-side".to_owned())
        .a11y(gpui::Role::Group, t!("settings.preview"))
        .children(choices.map(|(id, of_history, label)| {
            let on = history == of_history;
            let label = SharedString::from(label.into_owned());
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .a11y_toggle(label.clone(), on)
                .flex_1()
                .min_w_0()
                .h(theme::h_ctl_xs())
                .px(theme::s_8())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(theme::fs_12())
                .map(|d| crate::components::segment(d, on, theme::text_muted()))
                .child(div().min_w_0().truncate().child(label))
                .on_click(move |_, _, cx| show_history(of_history, cx))
        }))
}

/// The files in the records that tell of one.
const RECORDS: &[&str] = &["HEAD", "ORIG_HEAD", "FETCH_HEAD", "packed-refs", "shallow"];

/// Watches what tells of a new commit or a moved branch, which goes to `changed`.
fn watches(fs: &dyn Fs, place: &Place, changed: &flume::Sender<()>) -> Vec<Box<dyn Send>> {
    let told = |names: &'static [&str]| -> WatchCallback {
        let changed = changed.clone();
        Box::new(move |event| {
            let tells = match event {
                WatchEvent::Changed(paths) => paths.iter().any(|path| {
                    let name = path.file_name().and_then(|name| name.to_str());
                    name.is_some_and(|name| {
                        if names.is_empty() {
                            // A lock comes before each change, which follows.
                            !name.to_ascii_lowercase().ends_with(".lock")
                        } else {
                            names.iter().any(|known| name.eq_ignore_ascii_case(known))
                        }
                    })
                }),
                WatchEvent::Rescan | WatchEvent::Partial => true,
            };
            if tells {
                // One waiting to be heard says as much as ten.
                let _ = changed.try_send(());
            }
        })
    };
    let mut set_up = vec![
        fs.watch(&place.records, told(RECORDS)),
        fs.watch_tree(&place.shared.join("refs"), told(&[])),
    ];
    if place.shared != place.records {
        set_up.push(fs.watch(&place.shared, told(RECORDS)));
    }
    set_up
        .into_iter()
        .filter_map(|watch| {
            watch
                .inspect_err(|err| log::info!("the history isn't watched: {err}"))
                .ok()
        })
        .collect()
}

fn row_h() -> Pixels {
    theme::history_text().height_for(24., 1., 12.)
}

/// How far apart the lines are.
fn column_w() -> Pixels {
    theme::scaled_px(12.)
}

/// All there is to say of a commit, for the tooltip and a screen reader.
fn about(commit: &Commit, refs: &[Ref], time: &str) -> String {
    let mut text: String = commit
        .message
        .lines()
        .take(TOOLTIP_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    if commit.message.lines().nth(TOOLTIP_LINES).is_some() {
        text.push_str("\n…");
    }
    for part in ["\n\n", &commit.author, "\n", time, "\n", &commit.id.short()] {
        text.push_str(part);
    }
    if !refs.is_empty() {
        let names: Vec<_> = refs.iter().map(|of| of.name.as_str()).collect();
        text.push('\n');
        text.push_str(&names.join(", "));
    }
    text
}

/// A row of the list.
fn list_row(id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .h(row_h())
        .pr(theme::s_8())
        .flex()
        .items_center()
        .gap(theme::s_6())
        .rounded(theme::r_4())
        .hover(|s| s.bg(theme::wash()))
}

/// The letter Git has for `change`, and its color.
fn mark(change: &Change) -> (&'static str, Rgba) {
    match change {
        Change::Added => ("A", theme::synced()),
        Change::Modified => ("M", theme::diff_changed()),
        Change::Deleted => ("D", theme::danger()),
        Change::Renamed(_) => ("R", theme::tag(TagColor::Blue)),
    }
}

fn change_words(change: &Change) -> String {
    match change {
        Change::Added => t!("git_history.added"),
        Change::Modified => t!("git_history.modified"),
        Change::Deleted => t!("git_history.deleted"),
        Change::Renamed(from) => t!("git_history.renamed", from = from),
    }
    .into_owned()
}

/// `text` and, quieter, what goes with it: a commit's message and its author, or a file's name and
/// its folder. On one line that ends in "…" where the room does.
fn told(text: &str, with: &str) -> AnyElement {
    let whole = format!("{text}  {with}");
    // A color given to a part is laid over the text's own: the quiet one, which shows through less
    // than whole, has to be that of the text.
    let main = HighlightStyle {
        color: Some(theme::text().into()),
        ..HighlightStyle::default()
    };
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(theme::history_text().fs_12())
        .text_color(theme::text_subtle())
        .child(StyledText::new(whole).with_highlights([(0..text.len(), main)]))
        .into_any_element()
}

/// The branches and tags at a commit whose line has the color `line`.
fn names(refs: &[Ref], line: TagColor) -> Vec<AnyElement> {
    let chip = |text: SharedString| {
        div()
            .flex_initial()
            .min_w(theme::history_text().width_for(24.))
            .max_w(theme::history_text().width_for(120.))
            .px(theme::s_6())
            .rounded(theme::R_FULL)
            .text_size(theme::history_text().fs_11())
            .truncate()
            .child(text)
    };
    let mut chips: Vec<AnyElement> = refs
        .iter()
        .take(REFS_SHOWN)
        .map(|of| {
            let chip = chip(of.name.clone().into());
            match of.kind {
                // The one the working copy is on stands out.
                RefKind::Current => chip.bg(theme::tag_wash(line)).font_weight(theme::FW_STRONG),
                RefKind::Branch | RefKind::Remote => chip.bg(theme::tag_wash(line)),
                RefKind::Tag => chip.bg(theme::wash_strong()),
            }
            .into_any_element()
        })
        .collect();
    if let Some(more) = refs.len().checked_sub(REFS_SHOWN).filter(|more| *more > 0) {
        let more = chip(format!("+{more}").into())
            .flex_none()
            .bg(theme::wash_strong());
        chips.push(more.into_any_element());
    }
    chips
}

/// The lines and the dot beside a commit; `first`: the latest one, which the branch is at.
fn beside(row: Row, first: bool) -> AnyElement {
    let columns = row.width;
    lanes(columns, move |bounds, window| {
        paint(&row, first, bounds, window);
    })
}

/// The lines that run on past what is listed below the commit of `row`.
fn passing(row: &Row) -> AnyElement {
    let lines = row.below();
    lanes(row.width, move |bounds, window| {
        for line in &lines {
            past(line, bounds, window);
        }
    })
}

/// Room for `columns` lines, which `paint` draws.
fn lanes(columns: usize, paint: impl FnOnce(Bounds<Pixels>, &mut Window) + 'static) -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(column_w() * columns.min(MAX_COLUMNS) as f32 + theme::s_4())
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| paint(bounds, window),
            )
            .size_full(),
        )
        .into_any_element()
}

/// Where the line in `column` is, across a row at `bounds`.
fn across(column: usize, bounds: Bounds<Pixels>) -> Pixels {
    bounds.left() + column_w() * (column as f32 + 0.5)
}

/// Draws `line` when it runs past the row at `bounds`.
fn past(line: &Line, bounds: Bounds<Pixels>, window: &mut Window) {
    if let Course::Past(from, to) = line.course {
        let from = point(across(from, bounds), bounds.top());
        let to = point(across(to, bounds), bounds.bottom());
        stroke(from, to, None, theme::tag(color_of(line.color)), window);
    }
}

fn paint(row: &Row, first: bool, bounds: Bounds<Pixels>, window: &mut Window) {
    let across = |column| across(column, bounds);
    let (top, bottom) = (bounds.top(), bounds.bottom());
    let at = point(across(row.column), bounds.center().y);
    let merge = row
        .lines
        .iter()
        .filter(|line| matches!(line.course, Course::From(_)))
        .count()
        > 1;
    let ring = first || merge;
    let radius = theme::scaled_px(if ring { 5. } else { 3.5 });
    // A ring has nothing behind it: lines end at its edge.
    let edge = if ring { radius } else { px(0.) };
    for line in &row.lines {
        let color = theme::tag(color_of(line.color));
        match line.course {
            Course::Past(..) => past(line, bounds, window),
            Course::Into(from) if from == row.column => {
                stroke(
                    point(at.x, top),
                    point(at.x, at.y - edge),
                    None,
                    color,
                    window,
                );
            }
            Course::From(to) if to == row.column => {
                stroke(
                    point(at.x, at.y + edge),
                    point(at.x, bottom),
                    None,
                    color,
                    window,
                );
            }
            // Around a corner: along the dot's height, then along the column.
            Course::Into(other) | Course::From(other) => {
                let end = if matches!(line.course, Course::Into(_)) {
                    top
                } else {
                    bottom
                };
                let x = across(other);
                let start = if x > at.x { at.x + edge } else { at.x - edge };
                let corner = point(x, at.y);
                stroke(
                    point(start, at.y),
                    point(x, end),
                    Some(corner),
                    color,
                    window,
                );
            }
        }
    }
    let color = theme::tag(color_of(row.color));
    if ring {
        window.paint_quad(gpui::quad(
            around(at, radius),
            radius,
            theme::clear(),
            px(2.),
            color,
            gpui::BorderStyle::Solid,
        ));
    }
    if !first || merge {
        let radius = if ring { theme::scaled_px(2.) } else { radius };
        window.paint_quad(fill(around(at, radius), color).corner_radii(radius));
    }
}

fn around(at: Point<Pixels>, radius: Pixels) -> Bounds<Pixels> {
    Bounds::centered_at(at, size(radius * 2., radius * 2.))
}

/// A line from `from` to `to`: around `corner`, or else straight down, or over to another column.
fn stroke(
    from: Point<Pixels>,
    to: Point<Pixels>,
    corner: Option<Point<Pixels>>,
    color: Rgba,
    window: &mut Window,
) {
    const WIDTH: Pixels = px(2.);
    if corner.is_none() && from.x == to.x {
        let line = Bounds::from_corners(
            point(from.x - WIDTH / 2., from.y),
            point(to.x + WIDTH / 2., to.y),
        );
        window.paint_quad(fill(line, color));
        return;
    }
    let mut path = gpui::PathBuilder::stroke(WIDTH);
    path.move_to(from);
    if let Some(corner) = corner {
        path.curve_to(to, corner);
    } else {
        let middle = (from.y + to.y) / 2.;
        path.cubic_bezier_to(to, point(from.x, middle), point(to.x, middle));
    }
    match path.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => log::debug!("a line of the history isn't drawn: {err}"),
    }
}
