//! livemix's icon, put into the executable.
//!
//! **A Windows binary carries its icon inside itself.** There is no file beside
//! it to point at: the shell reads the resource directory out of the PE and draws
//! whatever `RT_GROUP_ICON` it finds with the lowest identifier — in Explorer, on
//! the taskbar, in alt-tab, and on the Start menu shortcut `livemix --install`
//! writes. Without one it draws the blank sheet every unadorned executable gets.
//!
//! # Why the resource is written here rather than compiled
//!
//! The usual route is a `.rc` script handed to `rc.exe` from the Windows SDK, or
//! to `windres` from binutils. Both mean a build that works on the machine that
//! has the toolchain and fails on the one that does not, for an icon.
//!
//! A `.res` file is not compiled output in any real sense — it is a list of
//! resources with a fixed twelve-field header apiece, and `link.exe` takes one
//! directly. So it is written here, from the `.ico` that `cargo run -p tools --
//! icons` already draws, and nothing outside the Rust toolchain is needed. The
//! same trade `crates/livemix/src/audio_backend/platform/windows/com.rs` makes
//! against a COM binding generator.
//!
//! # What an icon actually is in a PE
//!
//! Not one resource but many. Each picture in the `.ico` becomes an `RT_ICON` of
//! its own, and a single `RT_GROUP_ICON` stands over them listing what is there
//! and which identifier each one has — the same directory the `.ico` file begins
//! with, with the four-byte file offset in each entry replaced by the two-byte
//! resource id. That is the whole conversion.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

/// Where the drawing lives, as `cargo run -p tools -- icons` writes it.
const ICO: &str = "assets/livemix.ico";

/// `RT_ICON`: one picture.
const RT_ICON: u16 = 3;

/// `RT_GROUP_ICON`: the directory standing over them.
const RT_GROUP_ICON: u16 = 14;

/// The identifier the group is given.
///
/// **The lowest one wins**, and that is not a convention but how the shell picks
/// an executable's icon, so a second group added later would have to be numbered
/// above this to leave it alone.
const GROUP_ID: u16 = 1;

/// `MOVEABLE | DISCARDABLE`, which is what a resource compiler writes for both
/// kinds here. Legacy 16-bit memory hints that nothing has acted on since, and
/// they are set to the customary values rather than zero so that a `.res` dumped
/// beside one `rc.exe` produced reads the same.
const MEMORY_FLAGS: u16 = 0x1010;

/// US English. Icons carry no text, so the language is only ever a key in the
/// resource directory; naming one is what every resource compiler does by
/// default.
const LANGUAGE: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICO}");

    // A build script runs on the host for whatever target is being built, so the
    // question is what is being built for and not what this is running on.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // `link.exe` takes a `.res` as an input file; the GNU linker does not, and
    // wants a COFF object from `windres` instead. Said rather than attempted, so
    // that a build for that target is an executable with no icon rather than a
    // link error about a file the linker cannot read.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!(
            "cargo:warning=livemix's icon is only embedded on the MSVC toolchain; \
             this build will have none"
        );

        return;
    }

    let ico = match fs::read(ICO) {
        Ok(ico) => ico,
        // Not fatal: an icon is not what makes a mixer work, and a checkout
        // missing a generated asset should still build and say what is missing.
        Err(error) => {
            println!("cargo:warning=could not read {ICO}, so this build has no icon: {error}");
            return;
        }
    };

    let res = match resource(&ico) {
        Ok(res) => res,
        Err(error) => {
            println!("cargo:warning=could not read {ICO} as an icon file: {error}");
            return;
        }
    };

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let path = out.join("livemix.res");

    if let Err(error) = fs::write(&path, res) {
        println!("cargo:warning=could not write {}: {error}", path.display());
        return;
    }

    // Binaries only. A resource is a property of an image the shell opens, and
    // an rlib has nothing to carry one into.
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// One picture in an icon file, as its directory describes it.
///
/// The first six bytes are copied into the group entry verbatim rather than
/// interpreted: a width of zero means 256, a PNG entry may say nothing useful
/// about planes or depth, and the shell reads all of that the same way from
/// either place. Reinterpreting it here could only introduce a disagreement.
struct Entry {
    /// Width, height, colour count, reserved, planes, bit count.
    described: [u8; 6],
    /// The picture itself: a DIB, or a PNG for the large sizes.
    image: Vec<u8>,
}

/// Turn the contents of an `.ico` file into a `.res` the linker will take.
fn resource(ico: &[u8]) -> io::Result<Vec<u8>> {
    let entries = read_ico(ico)?;

    // A `.res` begins with a resource that is nothing: a header of the ordinary
    // size describing no data, with both its type and its name the ordinal zero.
    // It is what marks the file as 32-bit rather than the 16-bit format that
    // shares the extension, and a linker handed a file without it reads the first
    // real resource as that marker and rejects the lot.
    let mut res = Vec::new();
    write_entry(&mut res, 0, 0, &[]);

    // The directory the shell actually reads, built as the pictures are written
    // so that the identifiers cannot drift apart from them.
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // Reserved.
    group.extend_from_slice(&1u16.to_le_bytes()); // An icon, not a cursor.
    group.extend_from_slice(&(entries.len() as u16).to_le_bytes());

    for (at, entry) in entries.iter().enumerate() {
        // Numbered from one: zero is a valid ordinal but is what the null header
        // above uses, and every resource compiler starts these at one.
        let id = (at + 1) as u16;

        write_entry(&mut res, RT_ICON, id, &entry.image);

        group.extend_from_slice(&entry.described);
        group.extend_from_slice(&(entry.image.len() as u32).to_le_bytes());
        // **Where the file held a four-byte offset, the group holds a two-byte
        // id.** That difference is the whole of what distinguishes a `GRPICONDIR`
        // from the `ICONDIR` it was copied from.
        group.extend_from_slice(&id.to_le_bytes());
    }

    // After the pictures, though nothing requires it: a directory that named
    // resources the linker had not yet seen would still resolve, and reading it
    // last is how it is written.
    write_entry(&mut res, RT_GROUP_ICON, GROUP_ID, &group);

    Ok(res)
}

/// Read an `.ico` file's directory and the pictures it points at.
fn read_ico(ico: &[u8]) -> io::Result<Vec<Entry>> {
    let malformed = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());

    let header = ico.get(..6).ok_or_else(|| malformed("no icon directory"))?;

    if u16::from_le_bytes([header[2], header[3]]) != 1 {
        return Err(malformed("not an icon file"));
    }

    let count = usize::from(u16::from_le_bytes([header[4], header[5]]));

    if count == 0 {
        return Err(malformed("an icon file with no pictures in it"));
    }

    let mut entries = Vec::with_capacity(count);

    for at in 0..count {
        // Fixed-width directory entries, immediately after the six-byte header.
        let start = 6 + at * 16;

        let entry = ico
            .get(start..start + 16)
            .ok_or_else(|| malformed("an icon directory that runs off the end"))?;

        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;

        let image = ico
            .get(offset..offset + size)
            .ok_or_else(|| malformed("an icon pointing outside its own file"))?;

        entries.push(Entry {
            described: [entry[0], entry[1], entry[2], entry[3], entry[4], entry[5]],
            image: image.to_vec(),
        });
    }

    Ok(entries)
}

/// Write one resource: the twelve-field header, then the data.
///
/// **Everything is aligned to four bytes**, both the header and the data after
/// it, and a reader walks the file by adding those padded lengths. A resource
/// written a byte short therefore does not read as one bad resource, it reads as
/// a file that stops making sense from that point on.
fn write_entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    // Type and name, each as an ordinal: the escape `0xFFFF` and then the number.
    // The alternative is a null-terminated UTF-16 string, which nothing here
    // wants — the shell looks these up by number.
    let mut head = Vec::new();
    head.extend_from_slice(&0xFFFFu16.to_le_bytes());
    head.extend_from_slice(&kind.to_le_bytes());
    head.extend_from_slice(&0xFFFFu16.to_le_bytes());
    head.extend_from_slice(&name.to_le_bytes());

    // The two sizes ahead of it and the five fields after it, with the type and
    // name in between. Both ordinals, so this is always 32 — computed rather than
    // written as a number so that it stays true of a name that is not.
    let header_size = 8 + head.len() + 16;

    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&(header_size as u32).to_le_bytes());
    res.extend_from_slice(&head);
    pad(res);

    res.extend_from_slice(&0u32.to_le_bytes()); // Data version.
    res.extend_from_slice(&MEMORY_FLAGS.to_le_bytes());
    res.extend_from_slice(&LANGUAGE.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes()); // Version.
    res.extend_from_slice(&0u32.to_le_bytes()); // Characteristics.

    res.extend_from_slice(data);
    pad(res);
}

/// Round what has been written up to the next four-byte boundary.
fn pad(res: &mut Vec<u8>) {
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}
