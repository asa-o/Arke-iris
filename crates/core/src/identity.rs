// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! What tells this fork, Iris, apart from the original Arke, so that both can be installed and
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

/// The name shown: window titles, the tray, the taskbar, shortcuts, Settings › Apps and the texts
/// inside the app ([`with_app_name`]).
pub const APP_NAME: &str = "Iris";

/// An interface text with this app's name where it says Arke. The app's texts (`locales/*.yml`)
/// keep the original's wording, so its changes to them can be taken over as they are; `build.rs` of
/// the app, which includes this file, puts the name in as it packs them. A text about something of
/// the original's own, which gives its address, stays as it is.
#[must_use]
pub fn with_app_name(text: &str) -> String {
    if text.contains("Koimsurai") {
        return text.to_owned();
    }
    // German: "Arkes Dateien", but "Iris’ Dateien".
    text.replace("Arkes ", &format!("{APP_NAME}’ "))
        .replace("Arke", APP_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_have_this_apps_name() {
        assert_eq!(with_app_name("Arke %{version}"), "Iris %{version}");
        assert_eq!(
            with_app_name("フォルダーを Arke で開く"),
            "フォルダーを Iris で開く"
        );
        assert_eq!(
            with_app_name("Arkes eigene Dateien"),
            "Iris’ eigene Dateien"
        );
        let original = "Arke's flake (github:Koimsurai/arke-packages)";
        assert_eq!(with_app_name(original), original);
    }
}
