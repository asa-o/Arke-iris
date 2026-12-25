// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What tells this fork, Arke-nai, apart from the original Arke, so that both can be installed and
//! run on one Windows PC, each with its own settings, windows, search service and updates.
//!
//! The name is here; the other names Windows knows the two by stay where they are used:
//!
//! - the folders for settings and data: `arke_platform::paths`
//! - the taskbar ID: `arke_platform::app_id`
//! - the resident process's pipe: `platform/windows/pipe.rs` of the app
//! - the folder handler's COM class and the exe's name: [`crate::folder_handler`]
//! - the search service and its pipe: `arke_indexd::proto`, `install.rs`
//! - saved passwords: `arke_remote::creds`
//! - the tags kept with a file: `tag_mark.rs` of the platform crate
//! - the installer: `installer/arke.iss`
//! - updates: `release.toml`, `update.rs` of the app and the file names in `tools/xtask`
//!
//! On Linux only the name shown is this fork's: its folders, packages, service and desktop entry still
//! have the original's names, so the two can't be told apart there.

/// The name shown where Windows lists both apps: window titles, the tray, the taskbar, shortcuts
/// and Settings › Apps. The texts inside the app call it Arke.
pub const APP_NAME: &str = "Arke-nai";
