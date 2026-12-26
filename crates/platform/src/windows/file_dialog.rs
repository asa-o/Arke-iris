// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! "Open and Save dialogs go to Arke's folder": coming back from Arke to another program's Open, Save
//! or folder dialog takes that dialog to the folder Arke shows, as Listary's Quick Switch does
//! with File Explorer.
//!
//! Nothing is loaded into the other program. One out-of-context WinEvent hook
//! (`EVENT_SYSTEM_FOREGROUND`) tells a thread of Arke's own which window came to the front, and the
//! dialog is driven with the window messages a user's typing would cause.
//!
//! - **When.** A dialog that was in front before, then an Arke window, then the dialog again
//!   ([`Trail`]). One seen for the first time is left where its program opened it, so a dialog
//!   opened after using Arke for something else doesn't jump. What was in front in between
//!   (Alt+Tab's own window, the taskbar, another program) doesn't matter.
//! - **How** ([`Way`]). The dialogs since Windows Vista have the address bar's edit box, hidden
//!   until it is clicked. The folder is put in it and Enter sent to the box itself, which only
//!   navigates: the name typed so far stays, and nothing is opened, saved or chosen. Enter must be
//!   *sent*: a posted one goes through the dialog's own message loop, which takes it for the default
//!   button, and a folder dialog then returns at once. The older dialogs have no address bar: there
//!   a folder in the name box and the default button goes to that folder, and the name is put back.
//! - **Never by mistake.** Enter and the button are only used once the box is read back and holds
//!   the folder, and only for a folder that is there (a dialog says a missing one in a message box).
//!   The click that brought the dialog forward is waited for first: when it was on Cancel or Save,
//!   the dialog does that with what it showed.
//!
//! Dialogs of programs running as administrator don't take messages from Arke (Windows' own rule),
//! and programs that draw a dialog of their own have none of these boxes; both are left alone, as is
//! the old "Browse For Folder" tree.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use arke_core::wide;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, IsWindowEnabled, VIRTUAL_KEY, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, EnumChildWindows, EnumWindows, GUITHREADINFO, GetClassNameW,
    GetDlgCtrlID, GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetParent,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW,
    PostMessageW, PostThreadMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINEVENT_OUTOFCONTEXT,
    WM_COMMAND, WM_GETTEXT, WM_GETTEXTLENGTH, WM_KEYDOWN, WM_KEYUP, WM_NEXTDLGCTL, WM_NULL,
    WM_QUIT, WM_SETTEXT,
};
use windows::core::BOOL;

/// The window class of every dialog box, file dialogs among them.
const DIALOG_CLASS: &str = "#32770";

/// Control ids of Windows' file dialogs, the same since Windows Vista (`dlgs.h`; the address
/// bar's is the shell's own).
mod id {
    /// The address bar's edit box.
    pub(super) const ADDRESS: i32 = 41477;
    /// The path as buttons over it, in a `Breadcrumb Parent`.
    pub(super) const CRUMBS: i32 = 1001;
    /// "File name" of an Open dialog, and of both old ones (`cmb13`).
    pub(super) const NAME: i32 = 1148;
    /// "File name" of a Save dialog.
    pub(super) const NAME_SAVE: i32 = 1001;
    /// "Folder" of a folder dialog (`edt1`).
    pub(super) const NAME_FOLDER: i32 = 1152;
    /// "Look in" of the old dialogs (`cmb2`).
    pub(super) const LOOK_IN: i32 = 1137;
    /// Open, Save or Select Folder (`IDOK`).
    pub(super) const OK: i32 = 1;
}

/// How long a dialog has for one message.
const MESSAGE_TIMEOUT_MS: u32 = 2000;
/// How long a dialog that is opening is given for its address bar's edit box; one that still has
/// none goes by the name box.
const OPEN_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a dialog still setting itself up is given to keep the folder typed into it.
const TYPE_TIMEOUT: Duration = Duration::from_secs(2);
/// How long to look for the dialog showing the folder: only to give the keyboard back to the name
/// box and to know where it is; it goes there all the same after that.
const ARRIVE_TIMEOUT: Duration = Duration::from_millis(1500);
/// Between two looks at a dialog.
const LOOK_EVERY: Duration = Duration::from_millis(10);
/// After the mouse button is up, how long the click has to do what it does.
const CLICK_ACTS: Duration = Duration::from_millis(60);

/// The folder an Arke window (its `HWND`) shows, `None` for what is no folder on disk.
pub type FolderOf = Box<dyn Fn(isize) -> Option<PathBuf> + Send>;

/// The running watch; dropping it ends its thread.
pub struct Watcher {
    thread_id: Arc<AtomicU32>,
    stopped: Arc<AtomicBool>,
}

impl Watcher {
    /// Starts watching on a thread of its own, where `folder_of` is asked as well.
    pub fn start(folder_of: FolderOf) -> Option<Self> {
        let thread_id = Arc::new(AtomicU32::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let (id, flag) = (Arc::clone(&thread_id), Arc::clone(&stopped));
        std::thread::Builder::new()
            .name("file-dialogs".into())
            .spawn(move || run(&folder_of, &id, &flag))
            .ok()?;
        Some(Self { thread_id, stopped })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Not joined: a dialog that takes its time would hold up the caller.
        self.stopped.store(true, Ordering::SeqCst);
        let id = self.thread_id.load(Ordering::SeqCst);
        if id != 0 {
            // Ignored: it fails only once the thread has ended, which leaves nothing to stop.
            // SAFETY: posts WM_QUIT to our own thread, which leaves its message loop.
            let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

// ─── When

/// Which dialogs were in front, and whether Arke was since.
#[derive(Default)]
struct Trail {
    /// The Arke window last in front.
    arke: Option<isize>,
    dialogs: HashMap<isize, Seen>,
}

/// A dialog that was in front.
#[derive(Default)]
struct Seen {
    /// Arke was in front since the dialog was.
    visited: bool,
    /// The folder Arke last took it to, and what the dialog called the place it then showed.
    taken: Option<(PathBuf, String)>,
}

impl Trail {
    /// An Arke window came to the front.
    fn arke_in_front(&mut self, window: isize) {
        self.arke = Some(window);
        for seen in self.dialogs.values_mut() {
            seen.visited = true;
        }
    }

    /// A dialog came to the front: the Arke window it was left for, if it was.
    fn dialog_in_front(&mut self, dialog: isize) -> Option<isize> {
        let seen = self.dialogs.entry(dialog).or_default();
        std::mem::take(&mut seen.visited)
            .then_some(self.arke)
            .flatten()
    }

    /// The dialog was left again before it was taken anywhere: it is the next time.
    fn left_too_soon(&mut self, dialog: isize) {
        if let Some(seen) = self.dialogs.get_mut(&dialog) {
            seen.visited = true;
        }
    }

    /// Drops the dialogs that closed.
    fn forget_closed(&mut self, open: impl Fn(isize) -> bool) {
        self.dialogs.retain(|&dialog, _| open(dialog));
    }
}

thread_local! {
    /// Windows that came to the front, not yet looked at by [`run`].
    static CAME: RefCell<VecDeque<isize>> = const { RefCell::new(VecDeque::new()) };
}

/// A window came to the front.
///
/// # Safety
///
/// Called by Windows (the hook set in `run`) on the watching thread.
unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    CAME.with(|came| {
        if let Ok(mut came) = came.try_borrow_mut() {
            came.push_back(hwnd.0 as isize);
        }
    });
    // It is called inside GetMessageW, which then keeps waiting: an empty message wakes the loop.
    // SAFETY: plain Win32 call.
    let thread = unsafe { GetCurrentThreadId() };
    // Ignored: the window is looked at with the next one that comes to the front then.
    // SAFETY: posts an empty message to this thread's own queue.
    let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
}

/// The hook, removed when dropped.
struct Hook(HWINEVENTHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        // Ignored: nothing else can be done, and the hook goes with the thread.
        // SAFETY: set on this thread by `run`.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

fn run(folder_of: &FolderOf, thread_id: &AtomicU32, stopped: &AtomicBool) {
    let mut msg = MSG::default();
    // Makes this thread's message queue, so a quit posted from now on isn't lost.
    // SAFETY: msg is a valid out pointer; PM_NOREMOVE leaves the queue as it is.
    let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: plain Win32 call.
    thread_id.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    // Dropped before the id was there to post to.
    if stopped.load(Ordering::SeqCst) {
        return;
    }
    // SAFETY: an out-of-context hook: Windows posts the events to this thread, which has a message
    // loop, and calls `on_foreground` from it; nothing is loaded into other processes. Arke's own
    // windows are wanted too.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_invalid() {
        log::warn!("file dialogs: cannot watch which window is in front");
        return;
    }
    let _hook = Hook(hook);
    let mut trail = Trail::default();
    // A dialog already open may be what Arke was started for: it was in front before.
    for dialog in open_dialogs() {
        trail.dialogs.insert(dialog, Seen::default());
    }
    // SAFETY: plain Win32 call.
    let front = unsafe { GetForegroundWindow() };
    came_to_front(front, &mut trail, folder_of, stopped);
    log::info!("file dialogs: watching");
    // GetMessageW is positive for every message but WM_QUIT (0) and an error (-1).
    // SAFETY: msg is a valid out pointer for this thread's own queue.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        while let Some(hwnd) = CAME.with(|came| came.borrow_mut().pop_front()) {
            if stopped.load(Ordering::SeqCst) {
                return;
            }
            came_to_front(handle(hwnd), &mut trail, folder_of, stopped);
        }
    }
}

/// Notes the window in front, and takes a dialog that was left for Arke to its folder.
fn came_to_front(hwnd: HWND, trail: &mut Trail, folder_of: &FolderOf, stopped: &AtomicBool) {
    let class = class_name(hwnd);
    if class == super::WINDOW_CLASS {
        // The original Arke's windows have the same class.
        if pid_of(hwnd) == std::process::id() {
            trail.forget_closed(|dialog| is_window(handle(dialog)));
            trail.arke_in_front(hwnd.0 as isize);
        }
        return;
    }
    if class != DIALOG_CLASS {
        return;
    }
    let dialog = hwnd.0 as isize;
    if !trail.dialogs.contains_key(&dialog) {
        trail.forget_closed(|dialog| is_window(handle(dialog)));
    }
    let Some(folder) = trail.dialog_in_front(dialog).and_then(folder_of) else {
        return;
    };
    if !click_done(hwnd, stopped) {
        trail.left_too_soon(dialog);
        return;
    }
    let Some(parts) = parts_when_ready(hwnd) else {
        // A message box, or a dialog that isn't one for files.
        return;
    };
    let Some(seen) = trail.dialogs.get_mut(&dialog) else {
        return;
    };
    let showing = parts.showing();
    let there = |(at, called): &(PathBuf, String)| *at == folder && *called == showing;
    if seen.taken.as_ref().is_some_and(there) || names(&showing, &folder) {
        // Not again: that would drop what is selected in it.
        return;
    }
    // On this thread: a server that doesn't answer keeps only dialogs waiting.
    if !folder.is_dir() {
        log::info!("file dialogs: the folder in Arke can't be read, dialog left alone");
        return;
    }
    let started = Instant::now();
    let done = take_to(hwnd, &parts, &folder);
    let program =
        super::inuse::exe_name(pid_of(hwnd)).unwrap_or_else(|| "another program".to_owned());
    if let Ok(arrived) = done {
        log::info!(
            "file dialogs: {program}'s dialog {} the folder in Arke ({}, {} ms)",
            if arrived.is_some() {
                "went to"
            } else {
                "was sent to"
            },
            parts.way.name(),
            started.elapsed().as_millis()
        );
        seen.taken = arrived.map(|called| (folder, called));
    } else {
        seen.taken = None;
        log::info!(
            "file dialogs: {program}'s dialog doesn't take a folder ({})",
            parts.way.name()
        );
    }
}

/// Waits for the click that brought `dialog` to the front to be over and done. False when the
/// dialog is no longer in front then: closed by that click, asking something, or left again.
fn click_done(dialog: HWND, stopped: &AtomicBool) -> bool {
    let mut clicked = false;
    while mouse_down() {
        if stopped.load(Ordering::SeqCst) || !in_front(dialog) {
            return false;
        }
        clicked = true;
        std::thread::sleep(LOOK_EVERY);
    }
    if clicked {
        std::thread::sleep(CLICK_ACTS);
    }
    // SAFETY: plain Win32 call; a window already gone gives false.
    let shown = unsafe { IsWindowVisible(dialog) }.as_bool();
    in_front(dialog) && shown && enabled(dialog)
}

fn mouse_down() -> bool {
    let down = |key: VIRTUAL_KEY| {
        // SAFETY: plain Win32 call. The sign bit says the key is down now.
        unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
    };
    down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON)
}

fn in_front(hwnd: HWND) -> bool {
    // SAFETY: plain Win32 call.
    unsafe { GetForegroundWindow() == hwnd }
}

/// The dialogs on screen now.
fn open_dialogs() -> Vec<isize> {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: hwnd comes from EnumWindows.
        let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
        if shown && class_name(hwnd) == DIALOG_CLASS {
            // SAFETY: the &mut Vec passed below, valid until EnumWindows returns.
            let found = unsafe { &mut *(found.0 as *mut Vec<isize>) };
            found.push(hwnd.0 as isize);
        }
        BOOL(1)
    }
    let mut found: Vec<isize> = Vec::new();
    // Ignored: `each` never stops it, so a failure is the system's; what was found counts.
    // SAFETY: the callback uses the address of `found` only while EnumWindows runs.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut found) as isize)) };
    found
}

// ─── How

/// A window inside a dialog.
struct Control {
    hwnd: isize,
    class: String,
    id: i32,
    /// The class of the window it is in.
    parent: String,
    /// Shown and enabled.
    usable: bool,
}

/// How a dialog is taken to a folder (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Through the address bar's edit box.
    Address(isize),
    /// Through the name box and the default button.
    Name { edit: isize, ok: isize },
}

impl Way {
    const fn name(self) -> &'static str {
        match self {
            Self::Address(_) => "address bar",
            Self::Name { .. } => "name box",
        }
    }
}

/// What Arke uses of a file dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    way: Way,
    /// The name box, where the keyboard is when a dialog opens.
    name: isize,
    /// The control that says where the dialog is.
    place: Option<isize>,
    /// The address bar is there but not its edit box: a dialog still opening has it in a moment.
    opening: bool,
}

impl Parts {
    /// What the dialog calls the place it shows ("Address: C:\Windows", "Windows").
    fn showing(&self) -> String {
        self.place
            .and_then(|place| text_of(handle(place)))
            .unwrap_or_default()
    }
}

/// The parts of the file dialog made of `controls`, `None` when it isn't one.
fn parts_of(controls: &[Control]) -> Option<Parts> {
    let find = |class: &str, id: i32| controls.iter().find(|c| c.class == class && c.id == id);
    let ok = find("Button", id::OK)?;
    let named = find("Edit", id::NAME).or_else(|| find("Edit", id::NAME_SAVE));
    let crumbs = controls.iter().find(|c| {
        c.class == "ToolbarWindow32" && c.id == id::CRUMBS && c.parent == "Breadcrumb Parent"
    });
    if let Some(address) = find("Edit", id::ADDRESS) {
        let name = named.or_else(|| find("Edit", id::NAME_FOLDER))?;
        return Some(Parts {
            way: Way::Address(address.hwnd),
            name: name.hwnd,
            place: crumbs.map(|c| c.hwnd),
            opening: false,
        });
    }
    // Without an address bar the button is pressed, so only where a folder in the name box is
    // known to be gone to: not a folder dialog, which would choose it, and not a dialog whose
    // program hid or locked one of the two.
    let name = named.filter(|name| name.usable && ok.usable)?;
    let place = crumbs.or_else(|| find("ComboBox", id::LOOK_IN))?;
    Some(Parts {
        way: Way::Name {
            edit: name.hwnd,
            ok: ok.hwnd,
        },
        name: name.hwnd,
        place: Some(place.hwnd),
        opening: crumbs.is_some(),
    })
}

/// The parts of `dialog`, which is given a moment to finish opening: until then one of today looks
/// like an old one.
fn parts_when_ready(dialog: HWND) -> Option<Parts> {
    let deadline = Instant::now() + OPEN_TIMEOUT;
    loop {
        let parts = parts_of(&controls_of(dialog))?;
        if !parts.opening || Instant::now() >= deadline {
            return Some(parts);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Whether a dialog that says `showing` of the place it shows ("Address: C:\Windows") is at
/// `folder`. A place it calls by another name ("Downloads") isn't recognized.
fn names(showing: &str, folder: &Path) -> bool {
    let folder = folder.to_string_lossy();
    showing
        .strip_suffix(&*folder)
        .is_some_and(|before| before.is_empty() || before.ends_with(' '))
}

/// The box didn't keep the folder typed into it.
#[derive(Debug)]
struct NotTyped;

/// Takes `dialog` to `folder`. What it calls the place once it shows it, `None` when that wasn't
/// seen in time.
fn take_to(dialog: HWND, parts: &Parts, folder: &Path) -> Result<Option<String>, NotTyped> {
    let before = parts.showing();
    let name = handle(parts.name);
    match parts.way {
        Way::Address(edit) => {
            let edit = handle(edit);
            type_into(edit, &folder.to_string_lossy())?;
            press_enter(edit);
            focus(dialog, name);
        }
        Way::Name { edit, ok } => {
            let edit = handle(edit);
            let typed = text_of(edit).unwrap_or_default();
            // With a separator behind it, it can't be taken for a file's name.
            let mut place = folder.to_string_lossy().into_owned();
            if !place.ends_with('\\') {
                place.push('\\');
            }
            let entered = type_into(edit, &place);
            if entered.is_ok() {
                let pressed = usize::try_from(id::OK).unwrap_or_default();
                send(dialog, WM_COMMAND, pressed, ok);
            }
            // Ignored: the dialog is where it should be, and the user sees the name.
            let _ = type_into(edit, &typed);
            entered?;
        }
    }
    let deadline = Instant::now() + ARRIVE_TIMEOUT;
    while Instant::now() < deadline && is_window(dialog) {
        // The address bar takes the keyboard as it navigates.
        if matches!(parts.way, Way::Address(edit) if focused(dialog) == Some(edit)) {
            focus(dialog, name);
        }
        let now = parts.showing();
        if !now.is_empty() && now != before {
            return Ok(Some(now));
        }
        std::thread::sleep(LOOK_EVERY);
    }
    Ok(None)
}

/// Puts `text` in `edit` and reads it back: a dialog that is still opening empties its boxes once
/// more, so it is tried again for a moment.
fn type_into(edit: HWND, text: &str) -> Result<(), NotTyped> {
    let text_w = wide(text);
    let deadline = Instant::now() + TYPE_TIMEOUT;
    loop {
        // SetWindowText across processes: Windows copies the text for the other one.
        // `None`: closed, hung, or a program running as administrator.
        send(edit, WM_SETTEXT, 0, text_w.as_ptr() as isize).ok_or(NotTyped)?;
        if text_of(edit).as_deref() == Some(text) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(NotTyped);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Enter in `edit`, sent rather than posted (see the module docs).
fn press_enter(edit: HWND) {
    let key = usize::from(VK_RETURN.0);
    // Pressed once, with Enter's scan code; let go: it was down before and goes up.
    send(edit, WM_KEYDOWN, key, 0x001C_0001);
    send(edit, WM_KEYUP, key, 0xC01C_0001);
}

/// Gives the keyboard to `control`, through the dialog, which also knows its default button then.
fn focus(dialog: HWND, control: HWND) {
    // Ignored: the dialog is gone.
    // SAFETY: a message with two plain numbers; a window handle means the same in every process.
    let _ = unsafe {
        PostMessageW(
            Some(dialog),
            WM_NEXTDLGCTL,
            WPARAM(control.0 as usize),
            LPARAM(1),
        )
    };
}

/// The window of `dialog`'s thread that has the keyboard.
fn focused(dialog: HWND) -> Option<isize> {
    // SAFETY: plain Win32 call; no process id is asked for.
    let thread = unsafe { GetWindowThreadProcessId(dialog, None) };
    if thread == 0 {
        // 0 would ask for the thread in front.
        return None;
    }
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).ok()?,
        ..Default::default()
    };
    // SAFETY: info is valid for writes and says its size.
    unsafe { GetGUIThreadInfo(thread, &raw mut info) }.ok()?;
    (!info.hwndFocus.0.is_null()).then_some(info.hwndFocus.0 as isize)
}

/// Sends a message and waits for its answer, not forever: `None` when the window is gone or hung,
/// or its program runs as administrator.
fn send(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> Option<usize> {
    let mut answer = 0usize;
    // SAFETY: lparam is a plain number, or a buffer the caller keeps for the call, which Windows
    // copies for these messages; answer is a valid out pointer.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            MESSAGE_TIMEOUT_MS,
            Some(&raw mut answer),
        )
    };
    (sent.0 != 0).then_some(answer)
}

fn text_of(hwnd: HWND) -> Option<String> {
    // One more for the NUL, and room for a text that grows in between.
    let mut text = vec![0u16; send(hwnd, WM_GETTEXTLENGTH, 0, 0)?.min(0x8000) + 64];
    let len = send(hwnd, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
    text.get(..len).map(String::from_utf16_lossy)
}

/// Every window in `dialog`, at any depth.
fn controls_of(dialog: HWND) -> Vec<Control> {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: the &mut Vec passed below, valid until EnumChildWindows returns.
        let found = unsafe { &mut *(found.0 as *mut Vec<Control>) };
        // SAFETY: hwnd comes from EnumChildWindows.
        let parent = unsafe { GetParent(hwnd) }.map_or_else(|_| String::new(), class_name);
        // SAFETY: as above.
        let id = unsafe { GetDlgCtrlID(hwnd) };
        // SAFETY: as above.
        let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
        found.push(Control {
            hwnd: hwnd.0 as isize,
            class: class_name(hwnd),
            id,
            parent,
            usable: shown && enabled(hwnd),
        });
        BOOL(1)
    }
    let mut found: Vec<Control> = Vec::new();
    // Ignored: it has no failure of its own.
    // SAFETY: the callback uses the address of `found` only while EnumChildWindows runs.
    let _ =
        unsafe { EnumChildWindows(Some(dialog), Some(each), LPARAM((&raw mut found) as isize)) };
    found
}

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

fn is_window(hwnd: HWND) -> bool {
    // SAFETY: plain Win32 call, made for handles that may be gone.
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

fn enabled(hwnd: HWND) -> bool {
    // SAFETY: plain Win32 call; a window already gone gives false.
    unsafe { IsWindowEnabled(hwnd) }.as_bool()
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: valid out pointer; a window already gone leaves 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    pid
}

fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: class is writable for its length; a window already gone gives 0.
    let len = unsafe { GetClassNameW(hwnd, &mut class) };
    String::from_utf16_lossy(&class[..usize::try_from(len).unwrap_or(0)])
}

#[cfg(test)]
mod tests;
