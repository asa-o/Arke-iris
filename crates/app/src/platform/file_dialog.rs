// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! "Open and Save dialogs go to Arke's folder": coming back from Arke to another program's Open or
//! Save dialog takes it to the folder Arke shows (`platform/src/windows/file_dialog.rs`). Dropping
//! the [`Watcher`] turns it off.

#[cfg(not(windows))]
pub(crate) use super::port::file_dialog::Watcher;
#[cfg(windows)]
pub(crate) use super::windows::file_dialog::Watcher;
