//! The tray icon on Windows.
//!
//! **A thread of its own, and it is not a choice.** A window belongs to the
//! thread that created it and only that thread may pump its messages. An async
//! task cannot be that thread: a multi-threaded runtime is free to resume a task
//! on a different worker after every `await`, and a queue read from the wrong
//! thread does not fail — it quietly reports that there is nothing there, so the
//! icon would simply stop answering.
//!
//! So the window lives on a plain thread, and the two sides talk over channels:
//! statuses go in, and what the user pressed comes back out for the async side to
//! act on through the borrowed [`Tray`] it holds. That is also what settles the
//! lifetime — the thread owns copies of the icons rather than borrowing them.
//!
//! **The thread waits on its queue, and on nothing else.** It has two things to
//! answer to and only one of them is waitable, so the other is made waitable:
//! the application side posts [`STATUS_MESSAGE`] after putting a status on the
//! channel, and the wait wakes for it like any other message. Polling the two in
//! turn would mean answering a press up to a poll interval late, which is what a
//! hand notices as a tray that is slow.
//!
//! # The one thing the window procedure is for
//!
//! **The shell sends the icon's callback rather than posting it**, so it arrives
//! by a call into the procedure and never enters the queue. `window_proc` catches
//! it and posts it on to the same window, which puts it back where everything
//! else is answered; see there for what that cost when it was missing.
//!
//! It does the same for `WM_MENUCOMMAND`, which is how the menu says what was
//! chosen. Nothing else needs a procedure, so every piece of state in this file
//! stays an ordinary local instead of something reached through a pointer parked
//! in `GWLP_USERDATA`.
//!
//! # The controls channel is not read
//!
//! It carries the strips a desktop would offer as volume sliders, and the shell
//! has nowhere to draw one. The contract says a backend may decline that half,
//! and this one does.

use std::io;
use std::mem::size_of;
use std::ptr;

use anyhow::{Context, Result as AnyResult};
use tokio::sync::watch;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, HICON, HMENU,
    ICONINFO, InSendMessage, InsertMenuItemW, MENUINFO, MENUITEMINFOW, MFT_SEPARATOR, MFT_STRING,
    MIIM_FTYPE, MIIM_STRING, MIM_APPLYTOSUBMENUS, MIM_STYLE, MNS_NOTIFYBYPOS, MSG, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetMenuInfo, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_MENUCOMMAND, WM_NULL, WM_RBUTTONUP,
    WNDCLASSW, WS_DISABLED,
};

use crate::status::Level;
use crate::{Control, Pixmap, Status, Tray};

/// The message the shell posts to say something happened to the icon.
///
/// Anything from `WM_APP` up is the application's to define.
const TRAY_MESSAGE: u32 = WM_APP + 1;

/// Posted by the application side to say a new status is waiting.
///
/// **This is what lets the thread below simply wait.** A tray has two things to
/// answer to — the shell, which posts messages, and livemix, which sends a
/// status down a channel — and only one of them is something a thread can block
/// on. Waking the queue for the other turns them into one thing, so the wait is
/// a wait rather than a sleep with a look around afterwards.
const STATUS_MESSAGE: u32 = WM_APP + 2;

/// The window class, registered once per process.
const CLASS: &str = "livemix-tray";

/// A nul-terminated wide string, which is what every call here takes.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// **The shell *sends* the icon's callback, it does not post it.**
///
/// That one word is the difference between a tray that answers and one that does
/// not. A sent message is delivered by calling the window procedure directly —
/// it never goes near the queue — so a program that reads its queue and leaves
/// the procedure as `DefWindowProcW` throws every click away without ever seeing
/// one. Which is exactly what this did: the icon drew, its tooltip showed, the
/// shell knew where it was, livemix received everything anybody *posted* to it,
/// and not one press ever arrived.
///
/// So the procedure catches it and posts it on to the same window. The loop then
/// finds it in the queue with everything else and answers it in one place, which
/// is the whole reason for the hop.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    // **Only what was sent, or this posts to itself for ever.** The loop hands
    // every message on to the window, this one included — so a procedure that
    // re-posted whatever it saw would see its own post, re-post that, and spin
    // the thread flooding its own queue. `InSendMessage` is the difference
    // between the shell's copy, which has to be turned into a posted one to be
    // seen at all, and the copy that is already on its way through.
    //
    // SAFETY: Both ask about the message being handled right now.
    if (msg == TRAY_MESSAGE || msg == WM_MENUCOMMAND) && unsafe { InSendMessage() } != 0 {
        // SAFETY: The window this procedure was called for, which is live for the
        // length of the call.
        unsafe {
            PostMessageW(hwnd, msg, w_param, l_param);
        }

        return 0;
    }

    // SAFETY: Handing back what was handed in, which is what a procedure that
    // does not answer a message owes it.
    unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
}

/// A window that exists only to have messages sent and posted to it.
struct Window(HWND);

impl Window {
    fn new() -> AnyResult<Self> {
        // SAFETY: A null name asks for the module this code is in, which always
        // exists.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = wide(CLASS);

        let mut wnd: WNDCLASSW = unsafe { std::mem::zeroed() };
        wnd.lpfnWndProc = Some(window_proc);
        wnd.hInstance = instance;
        wnd.lpszClassName = class.as_ptr();

        // Registering twice answers zero with `ERROR_CLASS_ALREADY_EXISTS`, which
        // is not a failure: a second livemix in one process would find the class
        // already there, and the window below works either way. So the result is
        // deliberately not checked.
        //
        // SAFETY: A class whose name outlives the call, which is all it keeps.
        unsafe {
            RegisterClassW(&wnd);
        }

        // **Top-level and never shown, rather than message-only.** A window
        // parented to `HWND_MESSAGE` costs nothing and is the obvious thing for
        // something that only wants an address to post to — but it is not a
        // window the desktop can see, and two things here need one that is:
        //
        // - **`TaskbarCreated` is a broadcast**, and broadcasts reach top-level
        //   windows only. A message-only window never hears the shell come back
        //   after it restarts, so the icon goes and never returns. That was the
        //   whole of "the tray stops working".
        // - **A menu belongs to a window that can be in front.** `TrackPopupMenu`
        //   wants an owner that can take the foreground, and a message-only
        //   window cannot, so the menu was owned by a window that could never be
        //   given it.
        //
        // `WS_EX_TOOLWINDOW` is what keeps it out of the task switcher, which is
        // the one thing being message-only was buying. It is never shown, so
        // there are no pixels either way.
        //
        // **And not disabled.** A disabled window cannot be activated, so
        // `SetForegroundWindow` refuses it and the menu below is left with an
        // owner that can never come to the front: it opens, and then no item can
        // be picked, because a popup with no foreground owner takes no input.
        //
        // SAFETY: Nul-terminated strings that outlive the call.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_DISABLED,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        };

        if window.is_null() {
            return Err(io::Error::last_os_error()).context("making a window for the tray icon");
        }

        Ok(Self(window))
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: Ours since `new`, and nothing reads it after this.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

/// An icon handle, destroyed when it goes.
struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: Ours since `icon`, and nothing reads it after this.
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

/// Turn one of the caller's pixmaps into an icon the shell can draw.
///
/// **The byte order is the whole of the conversion.** A [`Pixmap`] is A, R, G, B
/// per pixel; a Windows 32-bit DIB is the same four values little-endian, which
/// puts them on the wire as B, G, R, A. Everything else — the size, the alpha —
/// is carried across unchanged.
fn icon(pixmap: &Pixmap) -> AnyResult<Icon> {
    let width = pixmap.width;
    let height = pixmap.height;

    anyhow::ensure!(
        width > 0 && height > 0,
        "a tray icon of {width}x{height} has no pixels"
    );

    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    // Negative is top-down, which is the order the pixmap is already in. The
    // alternative is flipping every icon livemix ships.
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut core::ffi::c_void = ptr::null_mut();

    // SAFETY: A header describing exactly the buffer asked for, and an output
    // written before a non-null bitmap is returned.
    let colour = unsafe {
        CreateDIBSection(
            ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        )
    };

    if colour.is_null() || bits.is_null() {
        return Err(io::Error::last_os_error()).context("making a bitmap for the tray icon");
    }

    let colour = Bitmap(colour);
    let pixels = (width as usize).saturating_mul(height as usize);

    anyhow::ensure!(
        pixmap.data.len() >= pixels * 4,
        "a {width}x{height} icon needs {} bytes and has {}",
        pixels * 4,
        pixmap.data.len()
    );

    // SAFETY: `CreateDIBSection` succeeded, so this is `pixels` pixels of four
    // bytes, and the loop below writes exactly that many.
    let out = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixels * 4) };

    for (to, from) in out.chunks_exact_mut(4).zip(pixmap.data.chunks_exact(4)) {
        let [a, r, g, b] = [from[0], from[1], from[2], from[3]];
        to.copy_from_slice(&[b, g, r, a]);
    }

    // A mask is still required even though the colour bitmap carries alpha, and
    // it is ignored when it does — so it is left zeroed rather than computed.
    //
    // SAFETY: A one-bit-per-pixel bitmap of the same size, with no initial bits.
    let mask = unsafe { CreateBitmap(width, height, 1, 1, ptr::null()) };

    if mask.is_null() {
        return Err(io::Error::last_os_error()).context("making a mask for the tray icon");
    }

    let mask = Bitmap(mask);

    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask.0,
        hbmColor: colour.0,
    };

    // SAFETY: Two live bitmaps, which `CreateIconIndirect` copies rather than
    // takes — which is why both are still dropped below.
    let handle = unsafe { CreateIconIndirect(&info) };

    if handle.is_null() {
        return Err(io::Error::last_os_error()).context("making the tray icon");
    }

    Ok(Icon(handle))
}

/// A GDI bitmap, deleted when it goes.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: Ours since it was made, and nothing reads it after this.
        unsafe {
            DeleteObject(self.0.cast());
        }
    }
}

/// The three lines a tooltip carries, cut to what the shell will hold.
///
/// `szTip` is 128 wide characters including the terminator, and a string that
/// overruns it is not truncated by the shell — it is refused, and the icon shows
/// no tooltip at all. So it is cut here, where losing the tail of "no glitches"
/// is better than losing the load reading that matters.
fn tooltip(status: &Status) -> Vec<u16> {
    let text = format!(
        "{}\n{}\n{}",
        status.summary(),
        status.graph_text(),
        status.glitches_text()
    );

    let mut wide = text.encode_utf16().take(127).collect::<Vec<_>>();
    wide.push(0);
    wide
}

/// The icon and tooltip for a status, as the shell wants them.
fn notify_data(window: HWND, icon: Option<&Icon>, status: &Status) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_TIP | if icon.is_some() { NIF_ICON } else { 0 };
    data.uCallbackMessage = TRAY_MESSAGE;

    if let Some(icon) = icon {
        data.hIcon = icon.0;
    }

    let tip = tooltip(status);
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

/// Show the menu where the pointer is.
///
/// **`SetForegroundWindow` first, and it is not optional.** A popup owned by a
/// window that is not in front takes no input at all: it opens, and then nothing
/// in it highlights, let alone answers to a press.
///
/// **And no `TPM_RETURNCMD`.** Asking `TrackPopupMenu` to hand the answer back
/// makes it run the menu itself and return what was chosen; what arrives here
/// instead is a `WM_MENUCOMMAND` naming the item by position, which is what
/// `MNS_NOTIFYBYPOS` on the menu asks for. Same answer, reached the way the
/// shell expects a tray menu to reach it.
fn show(menu: HMENU, window: HWND) {
    let mut at = POINT { x: 0, y: 0 };

    // SAFETY: An output written before success is reported; a failure leaves the
    // origin, which puts the menu in a corner rather than nowhere.
    // SAFETY: Plain calls against a live window.
    let (fg, front) = unsafe {
        GetCursorPos(&mut at);
        let fg = SetForegroundWindow(window);
        (fg, GetForegroundWindow())
    };

    // **A menu takes no input unless its owner is in front.** Not a detail: a
    // popup whose owner never came to the foreground opens, draws, and then does
    // not so much as light an item under the pointer. Logged because the call
    // reporting success is not the same as the window actually being there.
    tracing::trace!(
        set_foreground = fg,
        became_foreground = front == window,
        "Opening the menu"
    );

    // SAFETY: A live menu and a live window.
    unsafe {
        TrackPopupMenu(menu, 0, at.x, at.y, 0, window, ptr::null());
    }

    // **The message that makes the menu let go.** Documented on
    // `TrackPopupMenu`: the window is left owing the menu one more trip through
    // its queue, and until it gets one the next press on the icon is swallowed.
    //
    // SAFETY: A live window belonging to this thread.
    unsafe {
        PostMessageW(window, WM_NULL, 0, 0);
    }
}

/// A popup menu, destroyed when it goes.
///
/// **Built once and kept**, rather than made and thrown away per press. It never
/// changes, and a menu that outlives the click is one whose handle a
/// `WM_MENUCOMMAND` can still name by the time it is answered.
struct Menu {
    handle: HMENU,
    /// What each line does, by where it sits — which is how a press arrives:
    /// `MNS_NOTIFYBYPOS` reports a position rather than an identifier.
    ///
    /// A table built as the menu is, rather than the constants this used to be.
    /// The log entry is only drawn where there is a directory behind it, so the
    /// lines below it sit one place further down on some runs than on others, and
    /// a fixed position for Quit would be Restart on the other kind of run.
    /// Separators are `None`, which is also what the shell never reports.
    actions: Vec<Option<Action>>,
}

impl Menu {
    fn new(logs: bool) -> AnyResult<Self> {
        // SAFETY: A plain call; the handle is checked before it is used.
        let handle = unsafe { CreatePopupMenu() };

        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("making the tray menu");
        }

        let mut menu = Self {
            handle,
            actions: Vec::new(),
        };

        // **`MNS_NOTIFYBYPOS` is what makes a choice arrive as a message.**
        // Without it the menu answers with `WM_COMMAND` carrying an identifier,
        // and the identifier is the thing a tray menu has least use for: the
        // items are fixed, and where they sit says the same thing without a
        // second table to keep in step.
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_APPLYTOSUBMENUS | MIM_STYLE,
            dwStyle: MNS_NOTIFYBYPOS,
            cyMax: 0,
            hbrBack: ptr::null_mut(),
            dwContextHelpID: 0,
            dwMenuData: 0,
        };

        // SAFETY: A live menu and a fully described `MENUINFO`.
        if unsafe { SetMenuInfo(menu.handle, &info) } == 0 {
            return Err(io::Error::last_os_error()).context("styling the tray menu");
        }

        menu.string("Open livemix", Action::Open)?;
        menu.separator()?;

        // Between opening the mixer and stopping it, which is where it is read
        // from: something has gone wrong, and the log is what there is to go on.
        if logs {
            menu.string("Open log folder", Action::Logs)?;
            menu.separator()?;
        }

        menu.string("Restart", Action::Restart)?;
        menu.string("Quit", Action::Quit)?;
        Ok(menu)
    }

    /// What the line at `at` does, or `None` for a separator or a position the
    /// shell named that this menu does not have.
    fn action_at(&self, at: usize) -> Option<Action> {
        *self.actions.get(at)?
    }

    /// One item somebody can press, appended at the end.
    fn string(&mut self, text: &str, action: Action) -> AnyResult<()> {
        let at = self.actions.len();
        let text = wide(text);

        let mut item: MENUITEMINFOW = unsafe { std::mem::zeroed() };
        item.cbSize = size_of::<MENUITEMINFOW>() as u32;
        item.fMask = MIIM_FTYPE | MIIM_STRING;
        item.fType = MFT_STRING;
        // Cast away const: the field is typed as an out pointer for the call
        // that *reads* an item, and is only read from for the one that adds one.
        item.dwTypeData = text.as_ptr() as *mut u16;

        // SAFETY: A live menu, and a string that outlives the call — the menu
        // copies what it is given.
        if unsafe { InsertMenuItemW(self.handle, at as u32, 1, &item) } == 0 {
            return Err(io::Error::last_os_error()).context("adding a menu item");
        }

        self.actions.push(Some(action));
        Ok(())
    }

    /// A line between two groups of them.
    fn separator(&mut self) -> AnyResult<()> {
        let at = self.actions.len();

        let mut item: MENUITEMINFOW = unsafe { std::mem::zeroed() };
        item.cbSize = size_of::<MENUITEMINFOW>() as u32;
        item.fMask = MIIM_FTYPE;
        item.fType = MFT_SEPARATOR;

        // SAFETY: A live menu and a fully described item.
        if unsafe { InsertMenuItemW(self.handle, at as u32, 1, &item) } == 0 {
            return Err(io::Error::last_os_error()).context("adding a menu separator");
        }

        self.actions.push(None);
        Ok(())
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: Ours since it was made, and nothing reads it after this.
        unsafe {
            DestroyMenu(self.handle);
        }
    }
}

/// What the user pressed, on its way back to the async side.
///
/// The thread cannot act on any of these itself: opening a browser and stopping
/// the application are [`Tray`]'s to decide, and `Tray` is borrowed by the task
/// rather than owned by the thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    /// Show the log directory in Explorer.
    Logs,
    Restart,
    Quit,
}

/// Everything the thread needs, owned rather than borrowed.
struct Owned {
    /// One entry per level, in `Level::index` order, holding whatever pixmaps
    /// were configured for it.
    icons: Vec<Vec<Pixmap>>,
    /// Whether the caller has a log directory to offer, which is the one thing
    /// about the menu that is not fixed. The path itself stays on the async
    /// side: this thread never opens it, it only draws the line that asks for it.
    logs: bool,
}

impl Owned {
    /// The largest icon configured for `level`, or none where the caller
    /// configured none.
    ///
    /// Largest because the shell scales whatever it is given, and scaling down
    /// looks better than scaling up.
    fn pick(&self, level: Level) -> Option<Icon> {
        let pixmap = self
            .icons
            .get(level.index())?
            .iter()
            .max_by_key(|pixmap| pixmap.width * pixmap.height)?;

        match icon(pixmap) {
            Ok(icon) => Some(icon),
            Err(error) => {
                // A tray with no picture is still a tray: the tooltip and the
                // menu are what it is actually for.
                tracing::warn!("Could not make a tray icon: {error:#}");
                None
            }
        }
    }
}

/// The window, the icon, and the loop that answers both.
///
/// Runs until the status channel is dropped, which is the application shutting
/// down. Returning takes the icon with it.
fn serve(
    owned: Owned,
    first: Status,
    statuses: std::sync::mpsc::Receiver<Status>,
    actions: tokio::sync::mpsc::Sender<Action>,
    ready: tokio::sync::oneshot::Sender<isize>,
) -> AnyResult<()> {
    let window = Window::new()?;

    // What the application side posts to when it has a status waiting. Sent
    // before the icon is added, so nothing can be missed for want of an address;
    // a caller that has already gone is not an error here.
    _ = ready.send(window.0 as isize);

    // Explorer restarting takes every tray icon with it and then broadcasts this
    // to say so. Without it, a shell that crashed leaves livemix running with no
    // icon and no way back to one.
    let restored = {
        let name = wide("TaskbarCreated");
        // SAFETY: A nul-terminated string that outlives the call.
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    };

    let mut current = first;
    let mut drawn = owned.pick(current.level());
    let mut data = notify_data(window.0, drawn.as_ref(), &current);

    // SAFETY: A live window and a fully described entry.
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        return Err(io::Error::last_os_error()).context("adding the tray icon");
    }

    let menu = Menu::new(owned.logs)?;

    tracing::debug!("Tray icon added");

    'serving: loop {
        let mut message: MSG = unsafe { std::mem::zeroed() };

        // **Blocks until there is something to do, which is the whole point.**
        // A null window asks for everything this thread owns. Zero is `WM_QUIT`
        // and `-1` is a genuine failure, which is the one case that must not be
        // read as a message.
        //
        // SAFETY: An output written before a message is reported.
        match unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } {
            0 => break 'serving,
            -1 => {
                return Err(io::Error::last_os_error()).context("waiting on the tray's messages");
            }
            _ => {}
        }

        // **Every message, not only the ones this file knows the name of.** What
        // actually arrives when somebody presses the icon is the one thing
        // reading this file cannot tell you, and a shell saying something
        // unexpected looks exactly like a shell saying nothing unless the
        // unexpected is logged too. `RUST_LOG=systray=trace`.
        tracing::trace!(
            message = format!("0x{:04x}", message.message),
            w = message.wParam,
            l = message.lParam,
            "The window was sent a message"
        );

        if message.message == TRAY_MESSAGE {
            // The shell packs which mouse message it was into the low word of
            // the parameter, whatever else is in the rest of it.
            let said = (message.lParam as u32) & 0xffff;

            // **What the shell said, whichever way it says it.** Left in at
            // trace, because the one thing that cannot be worked out by reading
            // this file is what actually arrives when somebody presses the icon:
            // the menu is known to open when it is asked to, so a menu that never
            // appears is a message that never came, and this is the line that
            // tells the two apart. `RUST_LOG=systray=trace`.
            tracing::trace!(
                said = format!("0x{said:04x}"),
                "The shell said something about the icon"
            );

            let pressed = match said {
                WM_LBUTTONUP => Some(Action::Open),
                // **Two ways of saying one thing.** An icon registered without a
                // version gets the raw mouse message, and a shell that has moved
                // on sends `WM_CONTEXTMENU` for the press that asks for a menu.
                // Both are answered, because which one arrives is the shell's
                // choice rather than livemix's, and a tray whose menu depends on
                // that is a tray whose menu sometimes is not there.
                //
                // Showing it answers nothing by itself: what was chosen arrives
                // afterwards as its own message.
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    show(menu.handle, window.0);
                    None
                }
                _ => None,
            };

            if let Some(pressed) = pressed {
                // **Never blocking**, for the same reason `Tray::command` is
                // not: a full queue is a request already superseded, and a
                // thread that waited here would stop answering the shell.
                if actions.try_send(pressed).is_err() {
                    tracing::debug!("Nobody is listening for tray presses");
                }
            }
        } else if message.message == restored {
            tracing::debug!("The shell restarted; adding the tray icon again");

            // SAFETY: As the first add.
            unsafe {
                Shell_NotifyIconW(NIM_ADD, &data);
            }
        } else if message.message == STATUS_MESSAGE {
            // Only the newest matters: a status is the whole state rather than a
            // change to it, so a burst is one redraw.
            let mut latest = None;

            loop {
                match statuses.try_recv() {
                    Ok(status) => latest = Some(status),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    // The application let go, which is the way out.
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'serving,
                }
            }

            if let Some(next) = latest {
                if next.level() != current.level() {
                    drawn = owned.pick(next.level());
                }

                current = next;
                data = notify_data(window.0, drawn.as_ref(), &current);

                // SAFETY: A live window and a fully described entry.
                if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
                    tracing::debug!("The shell would not update the tray icon");
                }
            }
        } else if message.message == WM_MENUCOMMAND {
            // `MNS_NOTIFYBYPOS` names the item by where it sits rather than by
            // an identifier, and the menu it sits in comes along so a second
            // menu could be told apart from this one.
            let pressed = menu.action_at(message.wParam);

            if let Some(pressed) = pressed
                && actions.try_send(pressed).is_err()
            {
                tracing::debug!("Nobody is listening for tray presses");
            }
        }

        // **Everything else goes on to the window.** A loop that keeps the
        // messages it recognises is a window that never hears them, and a window
        // has plenty to do with them besides what this file does: a menu alone
        // needs its whole opening and closing sequence to reach `DefWindowProcW`,
        // and it takes no input at all if it does not — the items do not even
        // light up under the pointer. Only the two the procedure re-posts are
        // held back, and only because handing those back is a loop.
        //
        // SAFETY: A message just taken out of this thread's own queue.
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    // SAFETY: The entry added above, named by the same window and id.
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }

    tracing::debug!("Tray icon removed");
    Ok(())
}

pub(crate) async fn run(
    tray: &Tray,
    status: &mut watch::Receiver<Status>,
    _: &mut watch::Receiver<Vec<Control>>,
    closing: &mut watch::Receiver<bool>,
) -> AnyResult<()> {
    let owned = Owned {
        icons: Level::ALL
            .iter()
            .map(|&level| tray.pixmaps(level).to_vec())
            .collect(),
        logs: tray.config.logs.is_some(),
    };

    let first = *status.borrow_and_update();

    let (send_status, statuses) = std::sync::mpsc::channel();
    let (send_action, mut actions) = tokio::sync::mpsc::channel(8);
    let (send_window, window) = tokio::sync::oneshot::channel();

    let thread = std::thread::Builder::new()
        .name("systray".to_owned())
        .spawn(move || serve(owned, first, statuses, send_action, send_window))
        .context("spawning the tray thread")?;

    // The thread answers as soon as it has a window. A failure before that drops
    // the sender rather than answering, which leaves this `None` and every wake
    // below a no-op — correct, since there is then nothing to wake.
    let window = window.await.ok();

    loop {
        tokio::select! {
            changed = status.changed() => {
                if changed.is_err() {
                    break;
                }

                // A closed channel is the thread having stopped, which is not
                // livemix stopping: the loop below still has to end tidily.
                if send_status.send(*status.borrow_and_update()).is_err() {
                    break;
                }

                wake(window);
            }
            action = actions.recv() => {
                match action {
                    Some(Action::Open) => tray.open(),
                    Some(Action::Logs) => tray.open_logs(),
                    Some(Action::Restart) => tray.restart(),
                    Some(Action::Quit) => tray.quit(),
                    None => break,
                }
            }
            // **livemix is going, so the icon has to go first.** Broken out of
            // rather than acted on here: everything that takes the icon down is
            // the tail below, and reaching it is the whole of what this arm is
            // for. A sender that has gone is the same answer by another route.
            _ = closing.changed() => break,
        }
    }

    // Dropped first, which is what the thread is watching for, and then woken so
    // that it looks: it is asleep on its own queue and would otherwise sit there
    // until the shell happened to post something. Waited on afterwards, so the
    // icon is gone before this returns.
    drop(send_status);
    wake(window);

    match thread.join() {
        Ok(result) => result,
        Err(..) => anyhow::bail!("the tray thread panicked"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Menu, icon, tooltip, wide};
    use crate::{Pixmap, Status};

    /// **A tooltip that overruns `szTip` is refused, not cut.** The shell shows
    /// no tooltip at all rather than a short one, so a long reading would take
    /// the whole thing with it — which is why it is cut here instead.
    #[test]
    fn a_tooltip_is_cut_to_what_the_shell_holds() {
        let status = Status {
            glitches: u64::MAX,
            ..Status::default()
        };

        let tip = tooltip(&status);

        assert!(tip.len() <= 128, "a tooltip of {} is too long", tip.len());
        assert_eq!(tip.last(), Some(&0), "a tooltip must be terminated");
    }

    /// Every string handed to Windows here is nul-terminated.
    #[test]
    fn a_wide_string_is_terminated() {
        assert_eq!(wide("hi"), [b'h' as u16, b'i' as u16, 0]);
    }

    /// **A press is named by where it sits, so the table has to move with the
    /// menu.**
    ///
    /// `MNS_NOTIFYBYPOS` reports a position and nothing else, and the log entry
    /// is only drawn where there is a directory behind it — so the lines under
    /// it sit one place further down on some runs than on others. Read against
    /// fixed positions, which is what this used to do, Quit on a run with logs
    /// would have been Restart on a run without.
    #[test]
    fn a_menu_says_what_each_of_its_positions_does() {
        let plain = Menu::new(false).expect("a menu");

        assert_eq!(
            plain.actions,
            [
                Some(Action::Open),
                None,
                Some(Action::Restart),
                Some(Action::Quit),
            ]
        );

        let with_logs = Menu::new(true).expect("a menu");

        assert_eq!(
            with_logs.actions,
            [
                Some(Action::Open),
                None,
                Some(Action::Logs),
                None,
                Some(Action::Restart),
                Some(Action::Quit),
            ]
        );

        // And what a press resolves to, which is the thing actually read: the
        // same line has moved, and both menus still answer for their own.
        assert_eq!(plain.action_at(3), Some(Action::Quit));
        assert_eq!(with_logs.action_at(3), None);
        assert_eq!(with_logs.action_at(5), Some(Action::Quit));

        // A separator, and a position past the end: the shell naming either is
        // nothing to act on rather than something to guess at.
        assert_eq!(plain.action_at(1), None);
        assert_eq!(plain.action_at(9), None);
    }

    /// **A pixmap is A, R, G, B and a Windows bitmap is B, G, R, A**, so an icon
    /// made without the swap is one drawn with its red and blue exchanged. This
    /// builds a real icon from a known pixel, which is as far as the conversion
    /// can be followed without asking the shell to draw it.
    #[test]
    fn an_icon_is_made_from_a_pixmap() {
        // Opaque red, in the order a `Pixmap` carries.
        let pixmap = Pixmap {
            width: 2,
            height: 2,
            data: vec![255, 255, 0, 0].repeat(4),
        };

        let made = icon(&pixmap).expect("an icon from four pixels");
        assert!(!made.0.is_null());
    }

    /// A pixmap that does not carry the pixels it claims is refused rather than
    /// read past.
    #[test]
    fn a_short_pixmap_is_refused() {
        let pixmap = Pixmap {
            width: 8,
            height: 8,
            data: vec![0; 4],
        };

        assert!(icon(&pixmap).is_err(), "a short pixmap should be refused");
    }
}

/// Wake the tray thread, which is asleep on its own message queue.
///
/// `None` is a thread that never got as far as having a window, and there is
/// nothing to wake. A window that has since gone simply refuses the post, which
/// is the same case one message later.
fn wake(window: Option<isize>) {
    let Some(window) = window else {
        return;
    };

    // SAFETY: Posting to another thread's window is exactly what `PostMessageW`
    // is for, and a handle that is no longer live is answered with a failure
    // rather than acted on.
    unsafe {
        PostMessageW(window as HWND, STATUS_MESSAGE, 0, 0);
    }
}

#[cfg(test)]
mod serve_tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, IsWindowVisible, PostMessageW, WM_LBUTTONUP,
    };

    use super::{Action, Owned, STATUS_MESSAGE, TRAY_MESSAGE, serve};
    use crate::Status;

    unsafe extern "system" fn count(window: super::HWND, data: isize) -> i32 {
        let target = data as *mut (super::HWND, bool);
        // SAFETY: The pointer is to a local of the caller below, alive for the
        // whole enumeration.
        unsafe {
            if window == (*target).0 {
                (*target).1 = true;
            }
        }
        1
    }

    /// The window has to be a top-level one — a broadcast is how the shell says
    /// it has come back, and message-only windows do not hear those — and it must
    /// never be visible, because livemix has no window to show.
    ///
    /// A press has to come back out without anything having to poll for it.
    #[test]
    fn the_tray_answers_its_window_without_polling() {
        let (send_status, statuses) = mpsc::channel();
        let (send_action, mut actions) = tokio::sync::mpsc::channel(8);
        let (send_window, window) = tokio::sync::oneshot::channel();

        let thread = std::thread::spawn(move || {
            serve(
                Owned {
                    icons: Vec::new(),
                    logs: false,
                },
                Status::default(),
                statuses,
                send_action,
                send_window,
            )
        });

        let window = window
            .blocking_recv()
            .expect("the thread should report a window") as super::HWND;

        // Top-level: `EnumWindows` walks top-level windows only, so a message-only
        // window is not in it.
        let mut found = (window, false);
        unsafe { EnumWindows(Some(count), &mut found as *mut _ as isize) };
        assert!(found.1, "the tray window should be a top-level window");

        assert_eq!(
            unsafe { IsWindowVisible(window) },
            0,
            "the tray window must never be shown"
        );

        // A left click, delivered the way the shell delivers one.
        unsafe { PostMessageW(window, TRAY_MESSAGE, 1, WM_LBUTTONUP as isize) };

        let deadline = Instant::now() + Duration::from_secs(5);
        let action = loop {
            match actions.try_recv() {
                Ok(action) => break Some(action),
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break None,
            }
        };

        assert!(
            matches!(action, Some(Action::Open)),
            "a left click on the icon should ask to open livemix"
        );

        // And the way out: dropping the channel plus a wake, which is what `run`
        // does. Without the wake this would sit on its queue forever.
        drop(send_status);
        unsafe { PostMessageW(window, STATUS_MESSAGE, 0, 0) };

        assert!(thread.join().expect("the thread should not panic").is_ok());
    }
}
