//! The tray icon on Windows.
//!
//! **A thread of its own, and it is not a choice.** A window belongs to the
//! thread that created it and only that thread may pump its messages. An async
//! task cannot be that thread: a multi-threaded runtime is free to resume a task
//! on a different worker after every `await`, and `PeekMessage` called from the
//! wrong thread does not fail — it quietly reports that there is nothing there,
//! so the icon would simply stop answering.
//!
//! So the window lives on a plain thread, and the two sides talk over channels:
//! statuses go in, and what the user pressed comes back out for the async side to
//! act on through the borrowed [`Tray`] it holds. That is also what settles the
//! lifetime — the thread owns copies of the icons rather than borrowing them.
//!
//! The thread waits on a poll rather than on the queue, which is what [`POLL`]
//! is: it has two things to watch, its own messages and the channel, and thirty
//! milliseconds is well under what a hand can notice.
//!
//! # Nothing needs a window procedure
//!
//! Shell notifications are *posted* to the window, so they come back out of
//! `PeekMessage` and can be answered in the loop that drained them. The menu is
//! opened with `TPM_RETURNCMD`, which answers with the item chosen instead of
//! posting a command. Between the two there is nothing left for a procedure to
//! do, so the class uses `DefWindowProcW` — which is also what keeps every piece
//! of state in this file an ordinary local instead of something reached through a
//! pointer parked in `GWLP_USERDATA`.
//!
//! # The controls channel is not read
//!
//! It carries the strips a desktop would offer as volume sliders, and the shell
//! has nowhere to draw one. The contract says a backend may decline that half,
//! and this one does.

use std::io;
use std::ptr;
use std::time::Duration;

use anyhow::{Context, Result as AnyResult};
use tokio::sync::watch;
use windows_sys::Win32::Foundation::{HWND, POINT};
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
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, HICON, HMENU, HWND_MESSAGE,
    ICONINFO, MF_SEPARATOR, MF_STRING, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

use crate::status::Level;
use crate::{Control, Pixmap, Status, Tray};

/// How often window messages are drained.
///
/// Under what a hand notices, and far above what a tray costs to poll. See the
/// module documentation for why this is a poll at all.
const POLL: Duration = Duration::from_millis(30);

/// The message the shell posts to say something happened to the icon.
///
/// Anything from `WM_APP` up is the application's to define, and this window has
/// exactly one thing posted to it.
const TRAY_MESSAGE: u32 = WM_APP + 1;

/// What the menu items answer with. Any non-zero number will do; these are
/// simply the three things a tray can be asked for.
const OPEN: usize = 1;
const RESTART: usize = 2;
const QUIT: usize = 3;

/// The window class, registered once per process.
const CLASS: &str = "livemix-tray";

/// A nul-terminated wide string, which is what every call here takes.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A window that exists only to have messages posted to it.
struct Window(HWND);

impl Window {
    fn new() -> AnyResult<Self> {
        // SAFETY: A null name asks for the module this code is in, which always
        // exists.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = wide(CLASS);

        let mut wnd: WNDCLASSW = unsafe { std::mem::zeroed() };
        wnd.lpfnWndProc = Some(DefWindowProcW);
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

        // **Message-only**, which is what `HWND_MESSAGE` as the parent means: no
        // pixels, never shown, never in the task switcher. It is an address to
        // post to and nothing else.
        //
        // SAFETY: Nul-terminated strings that outlive the call.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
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

/// Show the menu where the pointer is and answer what was chosen.
///
/// **`SetForegroundWindow` first, and it is not optional.** A popup owned by a
/// window that is not in front does not close when the pointer goes elsewhere: it
/// hangs there until something else is clicked, which is a menu the user cannot
/// dismiss.
fn menu(window: HWND) -> Option<usize> {
    let mut at = POINT { x: 0, y: 0 };

    // SAFETY: An output written before success is reported; a failure leaves the
    // origin, which puts the menu in a corner rather than nowhere.
    unsafe {
        GetCursorPos(&mut at);
        SetForegroundWindow(window);
    }

    // SAFETY: A plain call; the handle is checked before it is used.
    let handle = unsafe { CreatePopupMenu() };

    if handle.is_null() {
        return None;
    }

    let popup = Menu(handle);
    let open = wide("Open livemix");
    let restart = wide("Restart");
    let quit = wide("Quit");

    // SAFETY: A live menu, and strings that outlive the call — the menu copies
    // what it is given.
    unsafe {
        AppendMenuW(popup.0, MF_STRING, OPEN, open.as_ptr());
        AppendMenuW(popup.0, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(popup.0, MF_STRING, RESTART, restart.as_ptr());
        AppendMenuW(popup.0, MF_STRING, QUIT, quit.as_ptr());
    }

    // `TPM_RETURNCMD` is what makes this a question rather than a command posted
    // somewhere else; see the module documentation.
    //
    // SAFETY: A live menu and a live window.
    let chosen = unsafe {
        TrackPopupMenu(
            popup.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            0,
            window,
            ptr::null(),
        )
    };

    match chosen {
        0 => None,
        chosen => Some(chosen as usize),
    }
}

/// A popup menu, destroyed when it goes.
struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: Ours since it was made, and nothing reads it after this.
        unsafe {
            DestroyMenu(self.0);
        }
    }
}

/// What the user pressed, on its way back to the async side.
///
/// The thread cannot act on any of these itself: opening a browser and stopping
/// the application are [`Tray`]'s to decide, and `Tray` is borrowed by the task
/// rather than owned by the thread.
enum Action {
    Open,
    Restart,
    Quit,
}

/// Everything the thread needs, owned rather than borrowed.
struct Owned {
    /// One entry per level, in `Level::index` order, holding whatever pixmaps
    /// were configured for it.
    icons: Vec<Vec<Pixmap>>,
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
) -> AnyResult<()> {
    let window = Window::new()?;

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

    tracing::debug!("Tray icon added");

    'serving: loop {
        let mut message: MSG = unsafe { std::mem::zeroed() };

        // SAFETY: A live window belonging to this thread, and an output written
        // before a message is reported.
        while unsafe { PeekMessageW(&mut message, window.0, 0, 0, PM_REMOVE) } != 0 {
            if message.message == TRAY_MESSAGE {
                // The shell packs which mouse message it was into the low word of
                // the parameter, whatever else is in the rest of it.
                let pressed = match (message.lParam as u32) & 0xffff {
                    WM_LBUTTONUP => Some(Action::Open),
                    WM_RBUTTONUP => match menu(window.0) {
                        Some(OPEN) => Some(Action::Open),
                        Some(RESTART) => Some(Action::Restart),
                        Some(QUIT) => Some(Action::Quit),
                        _ => None,
                    },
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

                continue;
            }

            if message.message == restored {
                tracing::debug!("The shell restarted; adding the tray icon again");

                // SAFETY: As the first add.
                unsafe {
                    Shell_NotifyIconW(NIM_ADD, &data);
                }

                continue;
            }

            // SAFETY: A message just taken out of this thread's own queue.
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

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

        std::thread::sleep(POLL);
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
) -> AnyResult<()> {
    let owned = Owned {
        icons: Level::ALL
            .iter()
            .map(|&level| tray.pixmaps(level).to_vec())
            .collect(),
    };

    let first = *status.borrow_and_update();

    let (send_status, statuses) = std::sync::mpsc::channel();
    let (send_action, mut actions) = tokio::sync::mpsc::channel(8);

    let thread = std::thread::Builder::new()
        .name("systray".to_owned())
        .spawn(move || serve(owned, first, statuses, send_action))
        .context("spawning the tray thread")?;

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
            }
            action = actions.recv() => {
                match action {
                    Some(Action::Open) => tray.open(),
                    Some(Action::Restart) => tray.restart(),
                    Some(Action::Quit) => tray.quit(),
                    None => break,
                }
            }
        }
    }

    // Dropped first, which is what the thread is watching for, and then waited
    // on so the icon is gone before this returns. It notices within `POLL`.
    drop(send_status);

    match thread.join() {
        Ok(result) => result,
        Err(..) => anyhow::bail!("the tray thread panicked"),
    }
}

#[cfg(test)]
mod tests {
    use super::{icon, tooltip, wide};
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
