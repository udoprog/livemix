//! livemix's icon, put into the executable.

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

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!(
            "cargo:warning=livemix's icon is only embedded on the MSVC toolchain; \
             this build will have none"
        );

        return;
    }

    let ico = match fs::read(ICO) {
        Ok(ico) => ico,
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

    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// One picture in an icon file, as its directory describes it.
struct Entry {
    described: [u8; 6],
    image: Vec<u8>,
}

/// Turn the contents of an `.ico` file into a `.res` the linker will take.
fn resource(ico: &[u8]) -> io::Result<Vec<u8>> {
    let entries = read_ico(ico)?;

    let mut res = Vec::new();
    write_entry(&mut res, 0, 0, &[]);

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(entries.len() as u16).to_le_bytes());

    for (at, entry) in entries.iter().enumerate() {
        let id = (at + 1) as u16;

        write_entry(&mut res, RT_ICON, id, &entry.image);

        group.extend_from_slice(&entry.described);
        group.extend_from_slice(&(entry.image.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }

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
fn write_entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    let mut head = Vec::new();
    head.extend_from_slice(&0xFFFFu16.to_le_bytes());
    head.extend_from_slice(&kind.to_le_bytes());
    head.extend_from_slice(&0xFFFFu16.to_le_bytes());
    head.extend_from_slice(&name.to_le_bytes());

    let header_size = 8 + head.len() + 16;

    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&(header_size as u32).to_le_bytes());
    res.extend_from_slice(&head);
    pad(res);

    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&MEMORY_FLAGS.to_le_bytes());
    res.extend_from_slice(&LANGUAGE.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());

    res.extend_from_slice(data);
    pad(res);
}

/// Round what has been written up to the next four-byte boundary.
fn pad(res: &mut Vec<u8>) {
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}
