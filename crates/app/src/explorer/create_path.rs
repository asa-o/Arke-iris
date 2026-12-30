// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Making what is missing of a full path typed in the path bar or the "Go to folder" box.
//!
//! With `C:\aaa` there and nothing below it, `C:\aaa\bbb\ccc\d.txt` asks whether to make the
//! folders `bbb` and `ccc` and the empty file `d.txt`; the file can be left out. Setting
//! `create_typed_path` turns it off, and such a path fails to open as it always did.
//!
//! - Whether the path is there is asked off the UI thread, before it opens ([`missing`]). A place
//!   that answers late (a sleeping server), or that says anything but "not found", goes on to be
//!   opened, and says itself what is wrong with it.
//! - The last name is a file when it has an extension and no separator after it, else a folder.
//! - The question is a confirmation like the others (`confirm.rs`), with a third button for only
//!   the folders where there is a file as well.
//! - The items are made one by one as "New folder" makes them, and are one step for Ctrl+Z. The
//!   last folder opens then, with the new file selected. The file isn't opened: it is empty.
//! - It opens where it was typed ([`TypedIn`]): in this pane from the path bar, in a tab or beside
//!   this pane from the box, which the workspace sees to. Until then the box changes nothing: no
//!   leaves the window as it was.
//!
//! Only full paths on the disk and on network shares: a relative one may be a command or a place
//! of the shell's own (`path_edit.rs`), and servers and archives have their own ways to say no.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::{Fs, NavKind};
use gpui::{Context, Task, Window};
use rust_i18n::t;

use super::confirm::ConfirmAction;
use super::navigation::LOCKED_PROBE_WAIT;
use super::ops::JobEnv;
use super::{AppEvent, Explorer, ExplorerEvent, spawn_thread};
use crate::shell::{FileOp, OpOutcome, ShellError, Undo};

/// What isn't there of a typed path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MissingPath {
    /// The nearest folder above that is there.
    base: PathBuf,
    /// The folders to make in it, each in the one before.
    folders: Vec<String>,
    /// The file to make in the last of them.
    file: Option<String>,
}

/// Where a path was typed, which is where it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypedIn {
    /// The path bar: this pane goes there.
    PathBar,
    /// The "Go to folder" box over the window (`workspace/palette_overlay.rs`): a tab opens, or
    /// with `split` the side beside this pane.
    GoToBox { split: bool },
}

/// The path typed last, on its way to be opened.
#[derive(Default)]
pub(super) struct TypedPath {
    /// Finds out whether it is there; dropped when something else opens meanwhile.
    probe: Option<Task<()>>,
    /// It isn't: waiting to be asked about (the dialog needs a Window; asked during render).
    ask: Option<(MissingPath, TypedIn)>,
}

impl TypedPath {
    /// It isn't known yet whether the path is there (tests).
    #[cfg(test)]
    pub(super) fn is_looked_up(&self) -> bool {
        self.probe.as_ref().is_some_and(|probe| !probe.is_ready())
    }

    /// Something else is opened: the path typed before doesn't open over it, nor asks.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// What came of making a [`MissingPath`].
pub(crate) struct MadePath {
    /// The folder it was made in.
    base: PathBuf,
    /// The first item made, which holds the others, with its verb's locale key: what Ctrl+Z
    /// takes away.
    made: Option<(&'static str, PathBuf)>,
    /// What to show now, `Ok(None)` when it was cancelled; or the verb of the item that couldn't
    /// be made, and why.
    result: Result<Option<Arrival>, (&'static str, ShellError)>,
}

/// Where a made path leads.
struct Arrival {
    /// The folder to open.
    folder: PathBuf,
    /// The file to select in it.
    file: Option<String>,
}

/// What isn't there of `target`; `as_folder`: it was typed with a separator at its end. `None` when
/// it is there, and when it can't be made: no folder above it is there, a file is in its way, a
/// name in it isn't allowed, or the place doesn't say. Background thread.
fn missing(fs: &dyn Fs, target: &Path, as_folder: bool) -> Option<MissingPath> {
    use std::io::ErrorKind;
    let mut names = Vec::new();
    let mut at = target;
    loop {
        match fs.stat(at) {
            Ok(entry) if names.is_empty() || !entry.is_dir_like() => return None,
            Ok(_) => break,
            // Something below a file is "not a directory" on some systems: the file is met next.
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(_) => return None,
        }
        // A drive or a share that isn't there has no name to make.
        let name = at.file_name()?.to_str()?;
        arke_core::path::validate_file_name(name).ok()?;
        names.push(name.to_owned());
        at = at.parent()?;
    }
    names.reverse();
    let file = names.pop_if(|last| !as_folder && Path::new(last.as_str()).extension().is_some());
    Some(MissingPath {
        base: at.to_path_buf(),
        folders: names,
        file,
    })
}

impl MissingPath {
    /// What is missing, as a path from [`Self::base`].
    fn relative(&self) -> String {
        let names: Vec<&str> = (self.folders.iter().chain(&self.file))
            .map(String::as_str)
            .collect();
        names.join(std::path::MAIN_SEPARATOR_STR)
    }

    /// There are folders and a file to make: only the folders is an answer too.
    pub(super) const fn has_both(&self) -> bool {
        self.file.is_some() && !self.folders.is_empty()
    }

    /// The question's title, its text and what its confirm button says.
    fn question(&self) -> (String, String, String) {
        let place = self.base.display().to_string();
        let missing = self.relative();
        let body = match &self.file {
            None => t!("confirm.create_body", missing = missing, place = place),
            Some(name) => t!(
                "confirm.create_file_body",
                missing = missing,
                place = place,
                name = name.as_str()
            ),
        };
        let (title, ok) = match (self.folders.len(), &self.file) {
            (0, _) => (t!("confirm.create_file_title"), t!("workspaces.create")),
            (_, Some(_)) => (t!("confirm.create_both_title"), t!("confirm.create_both")),
            (_, None) => (t!("confirm.create_folder_title"), t!("workspaces.create")),
        };
        (title.into_owned(), body.into_owned(), ok.into_owned())
    }

    /// Makes it. Stops at the first item that can't be made; those before it stay. Background
    /// thread.
    fn make(self, env: &JobEnv) -> MadePath {
        let mut made = None;
        let mut at = self.base.clone();
        let items = (self.folders.into_iter().map(|name| (name, false)))
            .chain(self.file.map(|name| (name, true)));
        let mut file = None;
        for (name, is_file) in items {
            let path = at.join(&name);
            // Made by something else while the question was up: it is used, not made beside.
            let there = env.fs.stat(&path).is_ok_and(|e| is_file != e.is_dir_like());
            let path = if there {
                path
            } else {
                let op = if is_file {
                    FileOp::NewFile { parent: at, name }
                } else {
                    FileOp::NewFolder { parent: at, name }
                };
                let (result, undo) = env.make_item(&op);
                match result {
                    Ok(OpOutcome::Done) => {}
                    Ok(_) => {
                        return MadePath {
                            base: self.base,
                            made,
                            result: Ok(None),
                        };
                    }
                    Err(error) => {
                        return MadePath {
                            base: self.base,
                            made,
                            result: Err((op.verb(), error)),
                        };
                    }
                }
                // The one it reports: the system gives it another name where this one was taken.
                let path = match undo {
                    Some(Undo::Remove(items)) => items.into_iter().next().unwrap_or(path),
                    _ => path,
                };
                made.get_or_insert_with(|| (op.verb(), path.clone()));
                path
            };
            if is_file {
                file = path.file_name().map(|n| n.to_string_lossy().into_owned());
                at = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
            } else {
                at = path;
            }
        }
        MadePath {
            base: self.base,
            made,
            result: Ok(Some(Arrival { folder: at, file })),
        }
    }
}

impl Explorer {
    #[cfg(test)]
    pub(crate) fn looks_up_typed_path(&self) -> bool {
        self.typed_path.is_looked_up()
    }

    /// Opens `target`, which `typed` stands for, or asks whether to make it when `typed` is a full
    /// path that isn't there.
    pub(crate) fn open_or_create_typed(
        &mut self,
        typed: &str,
        target: PathBuf,
        typed_in: TypedIn,
        cx: &mut Context<Self>,
    ) {
        let typed = arke_core::path::unquote(typed);
        let settings = &crate::settings::SettingsStore::global(cx).read(cx).settings;
        let asks = settings.create_typed_path
            && Path::new(typed).is_absolute()
            && !arke_core::site::off_disk(&target);
        if !asks {
            self.open_typed(target, typed_in, cx);
            return;
        }
        let as_folder = typed.ends_with(std::path::is_separator);
        let fs = Arc::clone(&self.services.fs);
        let asked = target.clone();
        let (tx, rx) = flume::bounded(1);
        spawn_thread("typed-path-probe", move || {
            let (found_tx, found_rx) = flume::bounded(1);
            spawn_thread("typed-path-stat", move || {
                let _ = found_tx.send(missing(&*fs, &asked, as_folder));
            });
            let _ = tx.send(found_rx.recv_timeout(LOCKED_PROBE_WAIT).unwrap_or_default());
        });
        self.typed_path.ask = None;
        self.typed_path.probe = Some(cx.spawn(async move |this, cx| {
            let missing = rx.recv_async().await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let Some(missing) = missing else {
                    this.open_typed(target, typed_in, cx);
                    return;
                };
                this.typed_path.ask = Some((missing, typed_in));
                cx.notify();
            });
        }));
    }

    /// Opens `target`, which was typed.
    fn open_typed(&mut self, target: PathBuf, typed_in: TypedIn, cx: &mut Context<Self>) {
        if let TypedIn::GoToBox { split } = typed_in {
            cx.emit(ExplorerEvent::TypedInBox {
                path: target,
                select: None,
                split,
            });
        // Typed in a pinned tab: it may be a file, which shouldn't get a tab of its own.
        } else if self.locked_elsewhere(&target) {
            self.locked_nav(target, Vec::new(), cx);
        } else {
            self.open_from_path_bar(target, cx);
        }
    }

    /// Asks whether to make what is missing of the path typed. Called during render, since the
    /// dialog takes focus, and only once no other dialog is open.
    pub(super) fn poll_create_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_dialog.is_open() {
            return;
        }
        let Some((missing, typed_in)) = self.typed_path.ask.take() else {
            return;
        };
        let (title, body, ok) = missing.question();
        let action = ConfirmAction::CreatePath(Box::new(missing), typed_in);
        self.ask(title, body, ok, false, action, window, cx);
    }

    /// Makes what is `missing` of the path typed, `with_file` or only its folders, and opens it.
    pub(super) fn create_typed_path(
        &mut self,
        mut missing: MissingPath,
        typed_in: TypedIn,
        with_file: bool,
        cx: &mut Context<Self>,
    ) {
        if !with_file {
            missing.file = None;
        }
        let env = self.job_env(false, cx);
        let tx = self.events_tx.clone();
        spawn_thread("create-typed-path", move || {
            let made = Box::new(missing.make(&env));
            let _ = tx.send(AppEvent::PathMade(made, typed_in));
        });
    }

    /// What was missing of the path typed is made, or not all of it.
    pub(super) fn typed_path_made(
        &mut self,
        made: MadePath,
        typed_in: TypedIn,
        cx: &mut Context<Self>,
    ) {
        let MadePath { base, made, result } = made;
        if let Some((verb, item)) = made {
            let undo = Undo::Remove(vec![item]);
            super::ops::UndoHistory::push(cx, verb, undo, None, true);
            // Where no watcher tells of it: the sidebar's tree, and panes on a WSL folder.
            cx.emit(ExplorerEvent::FolderRescanned(base.clone()));
            if super::ops::sends_no_changes(&base) {
                cx.emit(ExplorerEvent::RemoteChanged(base));
            }
        }
        match result {
            Ok(None) => {}
            Ok(Some(Arrival { folder, file })) => match (file, typed_in) {
                (None, _) => self.open_typed(folder, typed_in, cx),
                (Some(name), TypedIn::GoToBox { split }) => cx.emit(ExplorerEvent::TypedInBox {
                    path: folder,
                    select: Some(name),
                    split,
                }),
                (Some(name), TypedIn::PathBar) if self.path_bar.on_home() => {
                    cx.emit(ExplorerEvent::FileFromHome(folder.join(name)));
                }
                (Some(name), TypedIn::PathBar) => {
                    self.navigate_selecting(folder, NavKind::New, Some(name.into()), cx);
                }
            },
            Err((verb, error)) => {
                let text = t!("ops.failed", op = t!(verb), error = error);
                self.error = Some(text.into_owned());
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    /// The real file system, whose drive roots and "path not found" the fake one doesn't have.
    #[test]
    fn what_is_missing_starts_below_the_nearest_folder() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::write(base.join("file.txt"), "x").unwrap();
        let fs = arke_core::RealFs;
        let find = |rel: &str, as_folder| missing(&fs, &base.join(rel), as_folder);
        let found = |folders: &[&str], file: Option<&str>| {
            Some(MissingPath {
                base: base.to_path_buf(),
                folders: names(folders),
                file: file.map(str::to_owned),
            })
        };

        assert_eq!(
            find(r"bbb\ccc\d.txt", false),
            found(&["bbb", "ccc"], Some("d.txt"))
        );
        assert_eq!(find("d.txt", false), found(&[], Some("d.txt")));
        assert_eq!(find(r"bbb\ccc", false), found(&["bbb", "ccc"], None));
        assert_eq!(
            find("v1.2", true),
            found(&["v1.2"], None),
            "typed as v1.2\\"
        );
        assert_eq!(find(".git", false), found(&[".git"], None), "no extension");

        assert_eq!(find("file.txt", false), None, "it is there");
        assert_eq!(missing(&fs, base, false), None, "it is there");
        assert_eq!(find(r"file.txt\new", false), None, "a file is in the way");
        assert_eq!(find(r"bbb\a?b\c", false), None, "a name that can't be");
        assert_eq!(find(r"bbb\con\c", false), None, "a device's name");
        let no_drive = ('A'..='Z')
            .map(|d| format!(r"{d}:\"))
            .find(|root| std::fs::symlink_metadata(root).is_err());
        if let Some(root) = no_drive {
            assert_eq!(missing(&fs, &Path::new(&root).join("new"), false), None);
        }
    }

    /// Below a drive's own root too.
    #[test]
    fn a_folder_at_the_root_of_a_drive_can_be_missing() {
        let temp = std::env::temp_dir();
        let root = temp.ancestors().last().unwrap();
        let name = "arke-test-no-such-folder";
        assert_eq!(
            missing(&arke_core::RealFs, &root.join(name), false),
            Some(MissingPath {
                base: root.to_path_buf(),
                folders: names(&[name]),
                file: None,
            })
        );
    }
}
