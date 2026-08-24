//! Putting livemix into the Start menu, and taking it out again.
//!
//! **One file, and it is a shortcut.** Windows has no equivalent of a desktop
//! entry — nothing declaring that a program exists, what it is called and how to
//! start it — because the Start menu *is* that declaration: a folder of
//! shortcuts, one per program, and a shortcut is a file anybody may write. So
//! `--install` writes `livemix.lnk` into the current user's `Programs` folder
//! and `--uninstall` removes it, and there is nothing else to keep in step.
//!
//! Per-user rather than for the machine, for the reason the freedesktop backend
//! is: this is a command somebody runs as themselves, and the machine's Start
//! menu needs rights livemix has no business asking for.
//!
//! # Why the folder is asked for rather than built
//!
//! `%APPDATA%\Microsoft\Windows\Start Menu\Programs` is what it almost always
//! is, and building that path by hand is wrong on exactly the machines where
//! being wrong matters: the folder can be redirected by policy, which is
//! ordinary in a managed estate. [`FOLDERID_Programs`] is the question actually
//! being asked, so it is the one that gets asked.
//!
//! # A shortcut is a COM object
//!
//! There is no "write a .lnk" call. The format is the shell's, and the only
//! supported way to produce one is to make an `IShellLink`, tell it what it
//! points at, and ask its `IPersistFile` to save it — which is why this file
//! declares two vtables. They are hand-written for the same reason
//! `audio_backend`'s are: `windows-sys` has every constant and no interfaces,
//! and reaching two of them is not worth a second binding generator.
//!
//! **The slots are the ABI.** Both tables below list every method the header
//! declares, in the order it declares them, because a slot in the wrong place is
//! a call into the wrong function. The ones livemix never calls are declared as
//! plain pointers, which documents the layout and makes calling them impossible.

use std::ffi::{OsString, c_void};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::{Context, Result, anyhow, bail};
use windows_sys::Win32::Foundation::S_OK;
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_Programs, SHGetKnownFolderPath, ShellLink};
use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR, PWSTR};

use crate::install::Report;

/// `RPC_E_CHANGED_MODE`: the thread is already in an apartment, and not the one
/// asked for. Not a failure — the apartment it is in will do — but it does mean
/// this is not the call that has to undo it.
const RPC_E_CHANGED_MODE: HRESULT = 0x80010106_u32 as HRESULT;

const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// What the shortcut is called, and so what it reads as in the Start menu.
const LINK: &str = "livemix.lnk";

/// The shortcut's comment, which is what the Start menu shows beside it.
///
/// Its own rather than the freedesktop entry's, which says PipeWire - true of
/// the desktop that reads it and not of this one.
const COMMENT: &str = "Low-latency audio mixer";

/// `IShellLinkW`, as `shobjidl_core.h` declares it.
#[repr(C)]
struct IShellLinkW {
    base: IUnknown_Vtbl,
    get_path: *const c_void,
    get_id_list: *const c_void,
    set_id_list: *const c_void,
    get_description: *const c_void,
    set_description: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_working_directory: *const c_void,
    set_working_directory: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_arguments: *const c_void,
    set_arguments: *const c_void,
    get_hotkey: *const c_void,
    set_hotkey: *const c_void,
    get_show_cmd: *const c_void,
    set_show_cmd: *const c_void,
    get_icon_location: *const c_void,
    set_icon_location: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
    set_relative_path: *const c_void,
    resolve: *const c_void,
    /// Last, and the one that matters most. A slot missing above puts this
    /// somewhere else and the call lands in whatever is there instead.
    set_path: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

/// `IPersistFile`, which begins with `IPersist`'s one method.
#[repr(C)]
struct IPersistFile {
    base: IUnknown_Vtbl,
    get_class_id: *const c_void,
    is_dirty: *const c_void,
    load: *const c_void,
    save: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
    save_completed: *const c_void,
    get_cur_file: *const c_void,
}

/// One reference to a COM object, released when it goes.
struct Ptr(*mut c_void);

impl Ptr {
    /// The vtable, as the interface this pointer was asked for.
    ///
    /// # Safety
    ///
    /// `V` must be the table of the interface this pointer actually holds. Every
    /// call below names the same IID it asked for.
    unsafe fn vtbl<V>(&self) -> &V {
        // SAFETY: A COM object is a pointer to a pointer to its table, and the
        // caller has promised which table that is.
        unsafe { &**(self.0 as *mut *mut V) }
    }
}

impl Drop for Ptr {
    fn drop(&mut self) {
        // SAFETY: Held since it was created, and nothing reads it after this.
        unsafe {
            let vtbl = &**(self.0 as *mut *mut IUnknown_Vtbl);
            (vtbl.Release)(self.0);
        }
    }
}

/// The COM apartment this call runs in.
struct Apartment {
    /// Whether this is what put the thread in one, and so whether it is this
    /// that has to take it back out.
    owned: bool,
}

impl Apartment {
    fn enter() -> Result<Self> {
        // Single-threaded, which is what the shell is written for.
        //
        // SAFETY: No reserved pointer is wanted, which is what null means here.
        let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };

        if hr == RPC_E_CHANGED_MODE {
            return Ok(Self { owned: false });
        }

        ok(hr).context("entering a COM apartment")?;
        Ok(Self { owned: true })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }

        // SAFETY: Balances exactly one successful `CoInitializeEx` above.
        unsafe {
            CoUninitialize();
        }
    }
}

/// Answer an `HRESULT`.
fn ok(hr: HRESULT) -> Result<()> {
    if hr >= S_OK {
        return Ok(());
    }

    bail!("HRESULT 0x{:08x}", hr as u32)
}

/// A nul-terminated wide string, which is what every call here takes.
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Write the Start menu shortcut, reporting where it went.
pub(crate) async fn install() -> Result<Report> {
    let exe = std::env::current_exe().context("asking what this binary is")?;
    let link = link_path()?;

    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).with_context(|| anyhow!("Creating {}", parent.display()))?;
    }

    write_link(&link, &exe).with_context(|| anyhow!("Writing {}", link.display()))?;

    Ok(Report {
        paths: vec![link],
        // The Start menu picks a new shortcut up by itself; there is nothing to
        // tell and nothing to reload.
        notes: Vec::new(),
    })
}

/// Remove it again, reporting what was actually there.
pub(crate) async fn uninstall() -> Result<Report> {
    let link = link_path()?;
    let mut paths = Vec::new();

    match fs::remove_file(&link) {
        Ok(()) => paths.push(link),
        // Already gone is the end state that was asked for.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| anyhow!("Removing {}", link.display()));
        }
    }

    Ok(Report {
        paths,
        notes: Vec::new(),
    })
}

/// No themed icon on Windows.
///
/// An icon name is an icon *theme* lookup, which is a freedesktop idea: here a
/// shortcut carries the path of the thing it draws, and the thing it draws is
/// the executable's own icon. So there is nothing to hand back, and an autostart
/// entry that asked is told none rather than a name nothing resolves.
pub(crate) fn installed_icon() -> Option<String> {
    None
}

/// Where the current user's Start menu entries live.
fn link_path() -> Result<PathBuf> {
    let mut raw: PWSTR = ptr::null_mut();

    // SAFETY: A known folder id that is always valid, no flags, and the calling
    // user's own token, which is what a null handle means. The output is written
    // only on success.
    let hr = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, 0, ptr::null_mut(), &mut raw) };

    ok(hr).context("asking where the Start menu is")?;

    if raw.is_null() {
        bail!("The Start menu has no path");
    }

    // SAFETY: A nul-terminated string the shell just allocated.
    let len = unsafe {
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        len
    };

    // SAFETY: `len` characters, exactly as counted above.
    let folder = unsafe { OsString::from_wide(std::slice::from_raw_parts(raw, len)) };

    // SAFETY: Allocated by the shell with the task allocator, which is what frees
    // it, and nothing reads it after this.
    unsafe {
        CoTaskMemFree(raw as *const c_void);
    }

    Ok(PathBuf::from(folder).join(LINK))
}

/// Make a shortcut at `link` pointing at `exe`.
fn write_link(link: &Path, exe: &Path) -> Result<()> {
    let _apartment = Apartment::enter()?;

    let mut raw: *mut c_void = ptr::null_mut();

    // SAFETY: A well-known class, no aggregation, and an output written only on
    // success.
    let hr = unsafe {
        CoCreateInstance(
            &ShellLink,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut raw,
        )
    };

    ok(hr).context("making a shortcut")?;
    let shell_link = Ptr(raw);

    let target = wide(exe);
    let name = wide(Path::new(COMMENT));

    // SAFETY: The interface asked for above, and strings that outlive the calls —
    // a shortcut copies what it is given.
    unsafe {
        let vtbl = shell_link.vtbl::<IShellLinkW>();

        ok((vtbl.set_path)(shell_link.0, target.as_ptr())).context("setting what it points at")?;
        ok((vtbl.set_description)(shell_link.0, name.as_ptr())).context("describing it")?;

        // The icon is the executable's own first one, which is what a shortcut
        // with no icon of its own would draw anyway — said explicitly so it
        // stays right if livemix ever ships an `.ico` beside the binary.
        ok((vtbl.set_icon_location)(shell_link.0, target.as_ptr(), 0))
            .context("pointing it at an icon")?;

        // Where it starts, which is the directory the binary is in. A shortcut
        // with none starts in whatever the shell's own directory happens to be.
        if let Some(parent) = exe.parent() {
            let dir = wide(parent);
            ok((vtbl.set_working_directory)(shell_link.0, dir.as_ptr()))
                .context("setting where it starts")?;
        }
    }

    let mut raw: *mut c_void = ptr::null_mut();

    // SAFETY: The same object, asked for another of its interfaces.
    let hr = unsafe {
        let vtbl = shell_link.vtbl::<IShellLinkW>();
        (vtbl.base.QueryInterface)(shell_link.0, &IID_IPERSIST_FILE, &mut raw)
    };

    ok(hr).context("asking a shortcut how to save itself")?;
    let persist = Ptr(raw);

    let path = wide(link);

    // SAFETY: `IPersistFile` as asked for, and a path that outlives the call.
    // `TRUE` is what makes this the file the shortcut now remembers itself as.
    unsafe {
        let vtbl = persist.vtbl::<IPersistFile>();
        ok((vtbl.save)(persist.0, path.as_ptr(), 1)).context("saving it")?;
    }

    tracing::debug!(link = %link.display(), exe = %exe.display(), "Wrote a shortcut");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{link_path, write_link};

    /// The shortcut goes beside the user's other Start menu entries, under a name
    /// somebody scanning the menu would recognise.
    #[test]
    fn the_shortcut_lands_in_the_start_menu() {
        let path = link_path().expect("the Start menu should have a path");

        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("livemix.lnk")
        );

        assert!(
            path.parent().is_some_and(|p| p.ends_with("Programs")),
            "expected the Programs folder, got {}",
            path.display()
        );

        assert!(path.is_absolute(), "{} is not absolute", path.display());
    }

    /// **A shortcut is only a shortcut once the shell has written one.** Nothing
    /// about the COM above fails loudly when a vtable slot is out of place — the
    /// call simply lands somewhere else — so what is checked here is that a real
    /// one comes out the other end.
    #[test]
    fn a_shortcut_is_written_and_points_somewhere() {
        let dir = std::env::temp_dir().join("livemix-install-test");
        std::fs::create_dir_all(&dir).expect("a directory to write into");

        let link = dir.join("livemix-test.lnk");
        _ = std::fs::remove_file(&link);

        let exe = std::env::current_exe().expect("this test binary");
        write_link(&link, &exe).expect("writing a shortcut");

        let written = std::fs::read(&link).expect("the shortcut should be on disk");

        // Every `.lnk` begins with the same header: a length of 0x4c and the
        // shell link class id.
        assert!(written.len() > 76, "a shortcut is longer than its header");
        assert_eq!(
            &written[..4],
            &[0x4c, 0x00, 0x00, 0x00],
            "not a shell link header"
        );

        _ = std::fs::remove_file(&link);
    }
}
