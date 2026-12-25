// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;

const ARKE: isize = 1;
const DIALOG: isize = 2;
const OTHER_DIALOG: isize = 3;

/// A dialog follows Arke only when it was left for it: not the first time it is in front, not
/// after another program alone, and once for each visit.
#[test]
fn a_dialog_left_for_arke_follows_it() {
    let mut trail = Trail::default();
    assert_eq!(trail.dialog_in_front(DIALOG), None, "it just opened");
    assert_eq!(trail.dialog_in_front(DIALOG), None, "another program only");
    trail.arke_in_front(ARKE);
    assert_eq!(trail.dialog_in_front(DIALOG), Some(ARKE));
    assert_eq!(trail.dialog_in_front(DIALOG), None, "once for a visit");
}

/// A dialog that opens after Arke was used for something else stays where its program opened it.
#[test]
fn a_dialog_opened_after_arke_stays() {
    let mut trail = Trail::default();
    trail.arke_in_front(ARKE);
    assert_eq!(trail.dialog_in_front(DIALOG), None);
    // The next visit counts, for this dialog and for one left open before it.
    assert_eq!(trail.dialog_in_front(OTHER_DIALOG), None);
    trail.arke_in_front(ARKE + 10);
    assert_eq!(trail.dialog_in_front(DIALOG), Some(ARKE + 10));
    assert_eq!(trail.dialog_in_front(OTHER_DIALOG), Some(ARKE + 10));
}

/// Left again before it went anywhere, it goes there the next time; a closed one is forgotten, so
/// a new dialog that gets its handle counts as new.
#[test]
fn a_visit_waits_for_a_dialog_left_too_soon() {
    let mut trail = Trail::default();
    trail.dialog_in_front(DIALOG);
    trail.arke_in_front(ARKE);
    assert_eq!(trail.dialog_in_front(DIALOG), Some(ARKE));
    trail.left_too_soon(DIALOG);
    assert_eq!(trail.dialog_in_front(DIALOG), Some(ARKE));
    trail.arke_in_front(ARKE);
    trail.forget_closed(|dialog| dialog != DIALOG);
    assert_eq!(trail.dialog_in_front(DIALOG), None);
}

/// Turning the setting off ends the watching thread, whenever it comes.
#[test]
fn dropping_the_watcher_ends_its_thread() {
    for wait_for_start in [true, false] {
        let watcher = Watcher::start(Box::new(|_| None)).unwrap();
        // The thread holds the other one until it ends.
        let stopped = Arc::clone(&watcher.stopped);
        let deadline = Instant::now() + Duration::from_secs(10);
        while wait_for_start && watcher.thread_id.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "it didn't start");
            std::thread::sleep(LOOK_EVERY);
        }
        drop(watcher);
        while Arc::strong_count(&stopped) > 1 {
            assert!(Instant::now() < deadline, "it still watches");
            std::thread::sleep(LOOK_EVERY);
        }
    }
}

/// The controls of a dialog, as `(class, id, class of the window they are in)`, numbered from 1.
fn dialog(controls: &[(&str, i32, &str)]) -> Vec<Control> {
    (1..)
        .zip(controls)
        .map(|(hwnd, &(class, id, parent))| Control {
            hwnd,
            class: class.to_owned(),
            id,
            parent: parent.to_owned(),
            usable: true,
        })
        .collect()
}

/// Windows 11's Open, Save and folder dialogs, by what was found in them.
#[test]
fn the_dialogs_of_today_go_by_the_address_bar() {
    let bar = [
        ("ToolbarWindow32", 1001, "Breadcrumb Parent"),
        ("Edit", 41477, "ComboBox"),
        ("Button", 1, DIALOG_CLASS),
    ];
    for name in [1148, 1001, 1152] {
        let mut controls = bar.to_vec();
        controls.push(("Edit", name, "ComboBox"));
        assert_eq!(
            parts_of(&dialog(&controls)),
            Some(Parts {
                way: Way::Address(2),
                name: 4,
                place: Some(1),
                opening: false,
            }),
            "name box {name}"
        );
    }
}

/// The dialogs from before Vista have no address bar. A folder dialog without one is left alone:
/// its button would choose the folder.
#[test]
fn an_old_dialog_goes_by_the_name_box() {
    let old = [
        ("ComboBox", 1137, DIALOG_CLASS),
        ("Edit", 1148, "ComboBox"),
        ("Button", 1, DIALOG_CLASS),
    ];
    let by_name = Parts {
        way: Way::Name { edit: 2, ok: 3 },
        name: 2,
        place: Some(1),
        opening: false,
    };
    assert_eq!(parts_of(&dialog(&old)), Some(by_name));
    // One of today without its edit box yet looks the same but for the path buttons.
    let mut opening = old;
    opening[0] = ("ToolbarWindow32", 1001, "Breadcrumb Parent");
    let opening = parts_of(&dialog(&opening)).unwrap();
    assert!(opening.opening, "{opening:?}");
    let mut locked = dialog(&old);
    locked[2].usable = false;
    assert_eq!(parts_of(&locked), None, "the button can't be pressed");
    let folder = [
        ("ToolbarWindow32", 1001, "Breadcrumb Parent"),
        ("Edit", 1152, DIALOG_CLASS),
        ("Button", 1, DIALOG_CLASS),
    ];
    assert_eq!(parts_of(&dialog(&folder)), None);
}

/// Message boxes and other programs' own dialogs have the same class.
#[test]
fn another_dialog_is_left_alone() {
    let message = [
        ("Static", 20, DIALOG_CLASS),
        ("Button", 1, DIALOG_CLASS),
        ("Button", 2, DIALOG_CLASS),
    ];
    assert_eq!(parts_of(&dialog(&message)), None);
    let own = [("Edit", 1001, DIALOG_CLASS), ("Button", 1, DIALOG_CLASS)];
    assert_eq!(parts_of(&dialog(&own)), None);
    assert_eq!(parts_of(&[]), None);
}

#[test]
fn a_dialog_that_is_there_already_is_recognized() {
    let folder = Path::new(r"C:\Windows");
    assert!(names(r"Address: C:\Windows", folder));
    assert!(names(r"アドレス: C:\Windows", folder));
    assert!(names(r"C:\Windows", folder));
    assert!(!names(r"Address: C:\Windows\Fonts", folder));
    assert!(!names(
        r"Address: D:\backup of C:\Windows",
        Path::new(r"\Windows")
    ));
    assert!(!names("", folder));
}

/// Windows' own dialogs, opened for real on a desktop of their own, so nothing shows on the
/// screen and no window in use loses the keyboard:
/// `cargo nextest run -p arke-platform --run-ignored only file_dialog`.
mod live {
    use std::sync::LazyLock;

    use super::*;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IBindCtx,
    };
    use windows::Win32::System::StationsAndDesktops::{
        CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK, SetThreadDesktop,
    };
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT, OFN_ENABLEHOOK, OFN_EXPLORER,
        OFN_NOCHANGEDIR, OPENFILENAMEW,
    };
    use windows::Win32::UI::Shell::{
        FILEOPENDIALOGOPTIONS, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
        IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, WM_CLOSE};
    use windows::core::{PCWSTR, PWSTR, w};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Open,
        Save,
        Folder,
        OldOpen,
        OldSave,
    }

    const DRAFT: &str = "my draft.txt";

    /// The desktop of the tests, one for the process.
    fn desktop() -> isize {
        static DESKTOP: LazyLock<isize> = LazyLock::new(|| {
            let name = wide(format!("ArkeFileDialogTests{}", std::process::id()));
            // GENERIC_ALL
            // SAFETY: a NUL-terminated name; the desktop goes with the process.
            unsafe {
                CreateDesktopW(
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    None,
                    DESKTOP_CONTROL_FLAGS(0),
                    0x1000_0000,
                    None,
                )
            }
            .unwrap()
            .0 as isize
        });
        *DESKTOP
    }

    /// Without a hook these functions show today's dialogs.
    unsafe extern "system" fn no_hook(_: HWND, _: u32, _: WPARAM, _: LPARAM) -> usize {
        0
    }

    /// Shows one dialog in `start` and returns what was chosen, `None` for Cancel.
    fn show(kind: Kind, start: &Path) -> Option<PathBuf> {
        let start = wide(start);
        if matches!(kind, Kind::OldOpen | Kind::OldSave) {
            let mut file = [0u16; 1024];
            if kind == Kind::OldSave {
                for (to, from) in file.iter_mut().zip(DRAFT.encode_utf16()) {
                    *to = from;
                }
            }
            let mut ask = OPENFILENAMEW {
                lStructSize: u32::try_from(size_of::<OPENFILENAMEW>()).unwrap(),
                lpstrFile: PWSTR(file.as_mut_ptr()),
                nMaxFile: 1024,
                lpstrInitialDir: PCWSTR(start.as_ptr()),
                Flags: OFN_EXPLORER | OFN_ENABLEHOOK | OFN_NOCHANGEDIR,
                lpfnHook: Some(no_hook),
                ..Default::default()
            };
            let chosen = if kind == Kind::OldSave {
                // SAFETY: the texts and the buffer live until it returns.
                unsafe { GetSaveFileNameW(&raw mut ask) }
            } else {
                ask.Flags |= OFN_ALLOWMULTISELECT;
                // SAFETY: as above.
                unsafe { GetOpenFileNameW(&raw mut ask) }
            };
            let len = file.iter().take_while(|&&c| c != 0).count();
            return chosen
                .as_bool()
                .then(|| PathBuf::from(String::from_utf16_lossy(&file[..len])));
        }
        let class = if kind == Kind::Save {
            FileSaveDialog
        } else {
            FileOpenDialog
        };
        // SAFETY: COM is initialized on this thread.
        let dialog: IFileDialog =
            unsafe { CoCreateInstance(&raw const class, None, CLSCTX_INPROC_SERVER) }.unwrap();
        // SAFETY: a NUL-terminated path.
        let start: IShellItem =
            unsafe { SHCreateItemFromParsingName(PCWSTR(start.as_ptr()), None::<&IBindCtx>) }
                .unwrap();
        // SAFETY: plain COM call.
        unsafe { dialog.SetFolder(&start) }.unwrap();
        if kind == Kind::Folder {
            // SAFETY: plain COM call.
            let options: FILEOPENDIALOGOPTIONS = unsafe { dialog.GetOptions() }.unwrap();
            // SAFETY: plain COM call.
            unsafe { dialog.SetOptions(options | FOS_PICKFOLDERS) }.unwrap();
        }
        if kind == Kind::Save {
            // SAFETY: a NUL-terminated name.
            unsafe { dialog.SetFileName(w!("my draft.txt")) }.unwrap();
        }
        // SAFETY: plain COM call; it returns once the dialog closed.
        if let Err(err) = unsafe { dialog.Show(None) } {
            assert_eq!(err.code(), ERROR_CANCELLED.to_hresult());
            return None;
        }
        // SAFETY: plain COM call.
        let item = unsafe { dialog.GetResult() }.unwrap();
        // SAFETY: plain COM call.
        let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.unwrap();
        // SAFETY: a NUL-terminated text COM made.
        let path = PathBuf::from(unsafe { name.to_string() }.unwrap());
        // SAFETY: freed once.
        unsafe { CoTaskMemFree(Some(name.0.cast())) };
        Some(path)
    }

    /// The dialog of `thread`, once it shows where it is.
    fn wait_for_dialog(thread: u32) -> (HWND, Parts) {
        unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
            // SAFETY: plain Win32 call.
            let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
            if shown && class_name(hwnd) == DIALOG_CLASS {
                // SAFETY: the &mut isize passed below.
                unsafe { *(found.0 as *mut isize) = hwnd.0 as isize };
            }
            BOOL(1)
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let mut found = 0isize;
            // SAFETY: the callback uses the address of `found` only during the call.
            let _ =
                unsafe { EnumThreadWindows(thread, Some(each), LPARAM((&raw mut found) as isize)) };
            if found != 0
                && let Some(parts) = parts_when_ready(handle(found))
                && parts.showing().ends_with("Windows")
            {
                return (handle(found), parts);
            }
            std::thread::sleep(LOOK_EVERY);
        }
        panic!("the dialog didn't open");
    }

    /// Puts this thread, which has no windows, on the desktop of the tests.
    fn enter(desk: isize) {
        // SAFETY: the desktop stays open.
        unsafe { SetThreadDesktop(HDESK(desk as *mut _)) }.unwrap();
    }

    /// Opens a dialog at Windows' folder, takes it to a folder of the test and cancels it.
    fn follows(kind: Kind) {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap();
        let folder = PathBuf::from(folder.to_string_lossy().trim_start_matches(r"\\?\"))
            .join("日本 語 & (x)");
        std::fs::create_dir(&folder).unwrap();
        let desk = desktop();
        // Which window has the keyboard is only told on the same desktop.
        enter(desk);
        let (tx, rx) = flume::bounded(1);
        let dialog = std::thread::spawn(move || {
            enter(desk);
            // SAFETY: balanced below.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
            // SAFETY: plain Win32 call.
            tx.send(unsafe { GetCurrentThreadId() }).unwrap();
            let chosen = show(kind, Path::new(r"C:\Windows"));
            // SAFETY: balances the call above; `show` let go of its COM objects.
            unsafe { CoUninitialize() };
            chosen
        });
        let (hwnd, parts) = wait_for_dialog(rx.recv().unwrap());
        let old = matches!(kind, Kind::OldOpen | Kind::OldSave);
        assert_eq!(matches!(parts.way, Way::Name { .. }), old, "{parts:?}");
        let arrived = take_to(hwnd, &parts, &folder).unwrap();
        let arrived = arrived.expect("it shows the folder");
        if old {
            assert_eq!(arrived, "日本 語 & (x)");
        } else {
            assert!(names(&arrived, &folder), "{arrived}");
        }
        assert!(is_window(hwnd), "nothing was chosen");
        // The keyboard is back in the name box, and what was typed there is still there.
        let deadline = Instant::now() + Duration::from_secs(5);
        while focused(hwnd) != Some(parts.name) {
            assert!(Instant::now() < deadline, "the name box has no keyboard");
            std::thread::sleep(LOOK_EVERY);
        }
        if matches!(kind, Kind::Save | Kind::OldSave) {
            assert_eq!(text_of(handle(parts.name)).as_deref(), Some(DRAFT));
        }
        // SAFETY: plain numbers; the dialog cancels.
        unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        assert_eq!(dialog.join().unwrap(), None, "cancelled");
    }

    #[test]
    #[ignore = "opens a real dialog, on a desktop of its own"]
    fn an_open_dialog_follows() {
        follows(Kind::Open);
    }

    #[test]
    #[ignore = "opens a real dialog, on a desktop of its own"]
    fn a_save_dialog_follows_and_keeps_its_name() {
        follows(Kind::Save);
    }

    #[test]
    #[ignore = "opens a real dialog, on a desktop of its own"]
    fn a_folder_dialog_follows_and_chooses_nothing() {
        follows(Kind::Folder);
    }

    #[test]
    #[ignore = "opens a real dialog, on a desktop of its own"]
    fn an_old_open_dialog_follows() {
        follows(Kind::OldOpen);
    }

    #[test]
    #[ignore = "opens a real dialog, on a desktop of its own"]
    fn an_old_save_dialog_follows_and_keeps_its_name() {
        follows(Kind::OldSave);
    }
}
