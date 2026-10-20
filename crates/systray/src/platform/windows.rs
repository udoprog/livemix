//! The tray icon on Windows.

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
    ICONINFO, InSendMessage, InsertMenuItemW, MENUINFO, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFS_UNCHECKED, MFT_SEPARATOR, MFT_STRING, MIIM_FTYPE, MIIM_STATE, MIIM_STRING,
    MIM_APPLYTOSUBMENUS, MIM_STYLE, MNS_NOTIFYBYPOS, MSG, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuInfo, TrackPopupMenu, TranslateMessage,
    WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_MENUCOMMAND, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
    WS_DISABLED,
};

use super::windows_menu::{self, Action, Line};
use crate::status::Level;
use crate::{Command, Control, Device, Pixmap, Status, Tray, Widget};

/// The message the shell posts to say something happened to the icon.
const TRAY_MESSAGE: u32 = WM_APP + 1;

/// Posted by the application side to say a new status is waiting.
const STATUS_MESSAGE: u32 = WM_APP + 2;

/// The window class, registered once per process.
const CLASS: &str = "livemix-tray";

/// A nul-terminated wide string, which is what every call here takes.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// **The shell *sends* the icon's callback, it does not post it.**
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if (msg == TRAY_MESSAGE || msg == WM_MENUCOMMAND) && unsafe { InSendMessage() } != 0 {
        unsafe {
            PostMessageW(hwnd, msg, w_param, l_param);
        }

        return 0;
    }

    unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
}

/// A window that exists only to have messages sent and posted to it.
struct Window(HWND);

impl Window {
    fn new() -> AnyResult<Self> {
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = wide(CLASS);

        let mut wnd: WNDCLASSW = unsafe { std::mem::zeroed() };
        wnd.lpfnWndProc = Some(window_proc);
        wnd.hInstance = instance;
        wnd.lpszClassName = class.as_ptr();

        unsafe {
            RegisterClassW(&wnd);
        }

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
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

/// An icon handle, destroyed when it goes.
struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

/// Turn one of the caller's pixmaps into an icon the shell can draw.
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
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut core::ffi::c_void = ptr::null_mut();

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

    let out = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixels * 4) };

    let (out, _) = out.as_chunks_mut::<4>();
    let (data, _) = pixmap.data.as_chunks::<4>();

    for (to, &[a, r, g, b]) in out.iter_mut().zip(data) {
        *to = [b, g, r, a];
    }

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
        unsafe {
            DeleteObject(self.0.cast());
        }
    }
}

/// The three lines a tooltip carries, cut to what the shell will hold.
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
fn show(menu: HMENU, window: HWND) {
    let mut at = POINT { x: 0, y: 0 };

    let (fg, front) = unsafe {
        GetCursorPos(&mut at);
        let fg = SetForegroundWindow(window);
        (fg, GetForegroundWindow())
    };

    tracing::trace!(
        set_foreground = fg,
        became_foreground = front == window,
        "Opening the menu"
    );

    unsafe {
        TrackPopupMenu(menu, 0, at.x, at.y, 0, window, ptr::null());
    }

    unsafe {
        PostMessageW(window, WM_NULL, 0, 0);
    }
}

/// A popup menu, destroyed when it goes.
struct Menu {
    handle: HMENU,
    lines: Vec<Line>,
}

impl Menu {
    fn new(logs: bool, devices: &[Device], widgets: &[Widget]) -> AnyResult<Self> {
        let handle = unsafe { CreatePopupMenu() };

        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("making the tray menu");
        }

        let menu = Self {
            handle,
            lines: windows_menu::lines(logs, devices, widgets),
        };

        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_APPLYTOSUBMENUS | MIM_STYLE,
            dwStyle: MNS_NOTIFYBYPOS,
            cyMax: 0,
            hbrBack: ptr::null_mut(),
            dwContextHelpID: 0,
            dwMenuData: 0,
        };

        if unsafe { SetMenuInfo(menu.handle, &info) } == 0 {
            return Err(io::Error::last_os_error()).context("styling the tray menu");
        }

        for (at, line) in menu.lines.iter().enumerate() {
            insert(menu.handle, at, line)?;
        }

        Ok(menu)
    }

    /// What the line at `at` does, or `None` for a line which does nothing or a
    /// position the shell named that this menu does not have.
    fn action_at(&self, at: usize) -> Option<&Action> {
        windows_menu::action_at(&self.lines, at)
    }
}

/// Put one line into `menu` at position `at`.
fn insert(menu: HMENU, at: usize, line: &Line) -> AnyResult<()> {
    let mut item: MENUITEMINFOW = unsafe { std::mem::zeroed() };
    item.cbSize = size_of::<MENUITEMINFOW>() as u32;

    let text = match line {
        Line::Separator => {
            item.fMask = MIIM_FTYPE;
            item.fType = MFT_SEPARATOR;
            None
        }
        Line::Heading(text) => {
            item.fState = MFS_DISABLED;
            Some(wide(text))
        }
        Line::Item { text, checked, .. } => {
            item.fState = match checked {
                Some(true) => MFS_CHECKED,
                Some(false) | None => MFS_UNCHECKED,
            };

            Some(wide(text))
        }
    };

    if let Some(text) = &text {
        item.fMask = MIIM_FTYPE | MIIM_STRING | MIIM_STATE;
        item.fType = MFT_STRING;
        item.dwTypeData = text.as_ptr() as *mut u16;
    }

    if unsafe { InsertMenuItemW(menu, at as u32, 1, &item) } == 0 {
        return Err(io::Error::last_os_error()).context("adding a menu item");
    }

    Ok(())
}

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.handle);
        }
    }
}

/// Everything the thread needs, owned rather than borrowed.
struct Owned {
    icons: Vec<Vec<Pixmap>>,
    logs: bool,
}

impl Owned {
    /// The largest icon configured for `level`, or none where the caller
    /// configured none.
    fn pick(&self, level: Level) -> Option<Icon> {
        let pixmap = self
            .icons
            .get(level.index())?
            .iter()
            .max_by_key(|pixmap| pixmap.width * pixmap.height)?;

        match icon(pixmap) {
            Ok(icon) => Some(icon),
            Err(error) => {
                tracing::warn!("Could not make a tray icon: {error:#}");
                None
            }
        }
    }
}

/// The window, the icon, and the loop that answers both.
fn serve(
    owned: Owned,
    first: Status,
    statuses: std::sync::mpsc::Receiver<Status>,
    mut devices: watch::Receiver<Vec<Device>>,
    mut widgets: watch::Receiver<Vec<Widget>>,
    actions: tokio::sync::mpsc::Sender<Action>,
    ready: tokio::sync::oneshot::Sender<isize>,
) -> AnyResult<()> {
    let window = Window::new()?;

    _ = ready.send(window.0 as isize);

    let restored = {
        let name = wide("TaskbarCreated");
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    };

    let mut current = first;
    let mut drawn = owned.pick(current.level());
    let mut data = notify_data(window.0, drawn.as_ref(), &current);

    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        return Err(io::Error::last_os_error()).context("adding the tray icon");
    }

    let shown = devices.borrow_and_update().clone();
    let pinned = widgets.borrow_and_update().clone();
    let mut menu = Menu::new(owned.logs, &shown, &pinned)?;

    tracing::debug!("Tray icon added");

    'serving: loop {
        let mut message: MSG = unsafe { std::mem::zeroed() };

        match unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } {
            0 => break 'serving,
            -1 => {
                return Err(io::Error::last_os_error()).context("waiting on the tray's messages");
            }
            _ => {}
        }

        tracing::trace!(
            message = format!("0x{:04x}", message.message),
            w = message.wParam,
            l = message.lParam,
            "The window was sent a message"
        );

        if message.message == TRAY_MESSAGE {
            let said = (message.lParam as u32) & 0xffff;

            tracing::trace!(
                said = format!("0x{said:04x}"),
                "The shell said something about the icon"
            );

            let pressed = match said {
                WM_LBUTTONUP => Some(Action::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    if devices.has_changed().unwrap_or(false)
                        || widgets.has_changed().unwrap_or(false)
                    {
                        let shown = devices.borrow_and_update().clone();
                        let pinned = widgets.borrow_and_update().clone();

                        match Menu::new(owned.logs, &shown, &pinned) {
                            Ok(fresh) => menu = fresh,
                            Err(error) => {
                                tracing::warn!("Could not rebuild the tray menu: {error:#}");
                            }
                        }
                    }

                    show(menu.handle, window.0);
                    None
                }
                _ => None,
            };

            if let Some(pressed) = pressed
                && actions.try_send(pressed).is_err()
            {
                tracing::debug!("Nobody is listening for tray presses");
            }
        } else if message.message == restored {
            tracing::debug!("The shell restarted; adding the tray icon again");

            unsafe {
                Shell_NotifyIconW(NIM_ADD, &data);
            }
        } else if message.message == STATUS_MESSAGE {
            let mut latest = None;

            loop {
                match statuses.try_recv() {
                    Ok(status) => latest = Some(status),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'serving,
                }
            }

            if let Some(next) = latest {
                if next.level() != current.level() {
                    drawn = owned.pick(next.level());
                }

                current = next;
                data = notify_data(window.0, drawn.as_ref(), &current);

                if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
                    tracing::debug!("The shell would not update the tray icon");
                }
            }
        } else if message.message == WM_MENUCOMMAND && message.lParam == menu.handle as LPARAM {
            let pressed = menu.action_at(message.wParam).cloned();

            if let Some(pressed) = pressed
                && actions.try_send(pressed).is_err()
            {
                tracing::debug!("Nobody is listening for tray presses");
            }
        }

        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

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
    devices: &mut watch::Receiver<Vec<Device>>,
    widgets: &mut watch::Receiver<Vec<Widget>>,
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
    let devices = devices.clone();
    let widgets = widgets.clone();

    let thread = std::thread::Builder::new()
        .name("systray".to_owned())
        .spawn(move || {
            serve(
                owned,
                first,
                statuses,
                devices,
                widgets,
                send_action,
                send_window,
            )
        })
        .context("spawning the tray thread")?;

    let window = window.await.ok();

    loop {
        tokio::select! {
            changed = status.changed() => {
                if changed.is_err() {
                    break;
                }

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
                    Some(Action::Device { id, active }) => {
                        tray.command(Command::SetDeviceActive { id, active });
                    }
                    Some(Action::Widget { id, position }) => {
                        tray.command(Command::SetWidget { id, position });
                    }
                    None => break,
                }
            }
            _ = closing.changed() => break,
        }
    }

    drop(send_status);
    wake(window);

    match thread.join() {
        Ok(result) => result,
        Err(..) => anyhow::bail!("the tray thread panicked"),
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMenuItemCount, GetMenuState, MF_BYPOSITION, MF_CHECKED, MF_GRAYED,
    };

    use super::{Menu, icon, tooltip, wide};
    use crate::{Device, Pixmap, Status};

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

    /// The lines are drawn as the model says: the heading greyed, each device
    /// checked as it is active, and nothing left out that would shift the
    /// positions a press is reported by.
    #[test]
    fn a_device_line_is_checked_as_the_device_is_active() {
        let devices = [
            Device {
                id: String::from("hdmi"),
                name: String::from("HDMI speakers"),
                active: true,
            },
            Device {
                id: String::from("headset"),
                name: String::from("Headset"),
                active: false,
            },
        ];

        let menu = Menu::new(false, &devices, &[]).expect("a menu");

        assert_eq!(
            unsafe { GetMenuItemCount(menu.handle) },
            menu.lines.len() as i32
        );

        let state = |at: u32| unsafe { GetMenuState(menu.handle, at, MF_BYPOSITION) };

        assert_ne!(state(2) & MF_GRAYED, 0, "the heading should be greyed");
        assert_ne!(
            state(3) & MF_CHECKED,
            0,
            "an active device should be checked"
        );
        assert_eq!(state(4) & MF_CHECKED, 0, "an inactive device should not be");
        assert_eq!(state(3) & MF_GRAYED, 0, "a device should be pressable");
    }

    /// **A pixmap is A, R, G, B and a Windows bitmap is B, G, R, A**, so an icon
    /// made without the swap is one drawn with its red and blue exchanged. This
    /// builds a real icon from a known pixel, which is as far as the conversion
    /// can be followed without asking the shell to draw it.
    #[test]
    fn an_icon_is_made_from_a_pixmap() {
        let pixmap = Pixmap {
            width: 2,
            height: 2,
            data: [255, 255, 0, 0].repeat(4),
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
fn wake(window: Option<isize>) {
    let Some(window) = window else {
        return;
    };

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
    #[test]
    fn the_tray_answers_its_window_without_polling() {
        let (send_status, statuses) = mpsc::channel();
        let (send_action, mut actions) = tokio::sync::mpsc::channel(8);
        let (send_window, window) = tokio::sync::oneshot::channel();
        let (_devices, devices) = tokio::sync::watch::channel(Vec::new());
        let (_widgets, widgets) = tokio::sync::watch::channel(Vec::new());

        let thread = std::thread::spawn(move || {
            serve(
                Owned {
                    icons: Vec::new(),
                    logs: false,
                },
                Status::default(),
                statuses,
                devices,
                widgets,
                send_action,
                send_window,
            )
        });

        let window = window
            .blocking_recv()
            .expect("the thread should report a window") as super::HWND;

        let mut found = (window, false);
        unsafe { EnumWindows(Some(count), &mut found as *mut _ as isize) };
        assert!(found.1, "the tray window should be a top-level window");

        assert_eq!(
            unsafe { IsWindowVisible(window) },
            0,
            "the tray window must never be shown"
        );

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

        drop(send_status);
        unsafe { PostMessageW(window, STATUS_MESSAGE, 0, 0) };

        assert!(thread.join().expect("the thread should not panic").is_ok());
    }
}
