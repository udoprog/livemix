//! Where livemix's files live, as something that can be answered more than one
//! way.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One open file, however it is being kept.
pub trait Handle: Read + Write + Seek + Send + Sync + 'static {}

impl<T> Handle for T where T: Read + Write + Seek + Send + Sync + 'static {}

/// Where a take's audio is kept.
pub trait Storage: Send + Sync + 'static {
    /// Open `path` for reading.
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>>;

    /// Create `path`, truncating whatever was there, and make any directories it
    /// needs on the way.
    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>>;

    /// Every file directly in `directory`.
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>>;

    /// Every directory directly in `directory`, not following links.
    fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>>;

    /// Whether `path` is a directory.
    fn is_dir(&self, path: &Path) -> bool;

    /// Make the directory `path`, and any it needs on the way.
    fn create_dir(&self, path: &Path) -> io::Result<()>;

    /// Remove the directory `path`, which has to be empty.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;

    /// Move the directory `from` and everything in it to `to`, which must not
    /// be there already: nothing is ever replaced.
    fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Remove `path`.
    fn remove(&self, path: &Path) -> io::Result<()>;

    /// Move `from` to `to`, making any directories `to` needs on the way.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Read the whole of `path`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut file = self.open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Write the whole of `bytes` to `path`, replacing whatever was there.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.create(path)?;
        file.write_all(bytes)?;
        file.flush()
    }

    /// Whether `path` is there at all -- the same question [`Self::open`]
    /// answers, without keeping the handle it opens.
    fn exists(&self, path: &Path) -> bool {
        self.open(path).is_ok()
    }
}

/// An `Arc` over any storage reads through to what it wraps, so a caller that
/// kept its own handle to a test's `Memory` can go on writing through it after
/// handing an owned clone to whatever else needs one -- see
/// `crate::testing::seeded`.
impl<T> Storage for Arc<T>
where
    T: Storage + ?Sized,
{
    #[inline]
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        (**self).open(path)
    }

    #[inline]
    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        (**self).create(path)
    }

    #[inline]
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        (**self).list(directory)
    }

    #[inline]
    fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        (**self).directories(directory)
    }

    #[inline]
    fn is_dir(&self, path: &Path) -> bool {
        (**self).is_dir(path)
    }

    #[inline]
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        (**self).create_dir(path)
    }

    #[inline]
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        (**self).remove_dir(path)
    }

    #[inline]
    fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()> {
        (**self).rename_dir(from, to)
    }

    #[inline]
    fn remove(&self, path: &Path) -> io::Result<()> {
        (**self).remove(path)
    }

    #[inline]
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        (**self).rename(from, to)
    }
}

/// The filesystem, which is what a mixer somebody is actually using has.
///
/// In a confined process every path is checked against the sandbox first, and
/// one outside it is refused before the filesystem is asked anything; see
/// [`crate::sandbox`].
#[derive(Debug, Default, Clone, Copy)]
pub struct Disk;

/// Refuse `path` when a confined process reaches outside its sandbox for it.
fn confined(path: &Path) -> io::Result<()> {
    match crate::sandbox::admit(path, "a take") {
        true => Ok(()),
        false => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is outside this process's sandbox", path.display()),
        )),
    }
}

impl Storage for Disk {
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        confined(path)?;
        Ok(Box::new(std::fs::File::open(path)?))
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        confined(path)?;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        Ok(Box::new(
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)?,
        ))
    }

    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        confined(directory)?;

        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };

        Ok(entries.flatten().map(|entry| entry.path()).collect())
    }

    fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        confined(directory)?;

        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };

        Ok(entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect())
    }

    fn is_dir(&self, path: &Path) -> bool {
        confined(path).is_ok()
            && std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        confined(path)?;
        std::fs::create_dir_all(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        confined(path)?;
        std::fs::remove_dir(path)
    }

    fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()> {
        confined(from)?;
        confined(to)?;

        if std::fs::symlink_metadata(to).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is already there", to.display()),
            ));
        }

        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::rename(from, to)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        confined(path)?;
        std::fs::remove_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        confined(from)?;
        confined(to)?;

        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::rename(from, to)
    }
}

/// Memory, which is what a test has.
#[derive(Debug, Default)]
pub struct Memory {
    files: Mutex<BTreeMap<PathBuf, Arc<Mutex<Vec<u8>>>>>,
    /// Directories made on purpose, which are there even with nothing in
    /// them; every file's own ancestors are directories besides.
    dirs: Mutex<std::collections::BTreeSet<PathBuf>>,
    read_gates: Mutex<BTreeMap<PathBuf, std::sync::Weak<ReadGateState>>>,
}

impl Memory {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold reads at a byte boundary so tests can observe work in flight.
    pub fn hold_reads(&self, path: &Path, limit: u64) -> ReadGate {
        let state = Arc::new(ReadGateState {
            state: Mutex::new((limit, false)),
            changed: std::sync::Condvar::new(),
        });
        self.read_gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path.to_owned(), Arc::downgrade(&state));
        ReadGate(state)
    }
}

#[derive(Debug)]
struct ReadGateState {
    state: Mutex<(u64, bool)>,
    changed: std::sync::Condvar,
}

/// A test's read barrier. Dropping it releases every waiting file handle.
pub struct ReadGate(Arc<ReadGateState>);

impl ReadGate {
    pub fn allow_through(&self, limit: u64) {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner()).0 = limit;
        self.0.changed.notify_all();
    }

    pub fn fail(&self) {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.0.changed.notify_all();
    }
}

impl Drop for ReadGate {
    fn drop(&mut self) {
        self.allow_through(u64::MAX);
    }
}

impl Storage for Memory {
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        let Some(bytes) = files.get(path) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} not found", path.display()),
            ));
        };

        let gate = self
            .read_gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .and_then(std::sync::Weak::upgrade);
        let mut file = MemoryFile::new(bytes.clone());
        file.gate = gate;
        Ok(Box::new(file))
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        let bytes = files.entry(path.to_owned()).or_default().clone();
        bytes.lock().unwrap_or_else(|e| e.into_inner()).clear();

        Ok(Box::new(MemoryFile::new(bytes)))
    }

    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        Ok(files
            .keys()
            .filter(|path| path.parent() == Some(directory))
            .cloned()
            .collect())
    }

    fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        let dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());

        let mut found = files
            .keys()
            .chain(dirs.iter())
            .filter_map(|path| {
                path.ancestors()
                    .find(|ancestor| ancestor.parent() == Some(directory))
                    .filter(|ancestor| *ancestor != path.as_path() || dirs.contains(*ancestor))
            })
            .map(Path::to_owned)
            .collect::<Vec<_>>();

        found.sort();
        found.dedup();
        Ok(found)
    }

    fn is_dir(&self, path: &Path) -> bool {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());

        dirs.contains(path)
            || files
                .keys()
                .chain(dirs.iter())
                .any(|file| file != path && file.starts_with(path))
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        if files.contains_key(path) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is a file", path.display()),
            ));
        }

        drop(files);

        self.dirs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path.to_owned());

        Ok(())
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        if !self.is_dir(path) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} not found", path.display()),
            ));
        }

        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());

        if files
            .keys()
            .chain(dirs.iter())
            .any(|inside| inside != path && inside.starts_with(path))
        {
            return Err(io::Error::new(
                io::ErrorKind::DirectoryNotEmpty,
                format!("{} is not empty", path.display()),
            ));
        }

        dirs.remove(path);
        Ok(())
    }

    fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()> {
        if !self.is_dir(from) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} not found", from.display()),
            ));
        }

        if self.is_dir(to) || self.exists(to) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is already there", to.display()),
            ));
        }

        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let mut dirs = self.dirs.lock().unwrap_or_else(|e| e.into_inner());

        let moving = files
            .keys()
            .filter(|path| path.starts_with(from))
            .cloned()
            .collect::<Vec<_>>();

        for path in moving {
            if let (Some(bytes), Ok(rest)) = (files.remove(&path), path.strip_prefix(from)) {
                files.insert(to.join(rest), bytes);
            }
        }

        let moving = dirs
            .iter()
            .filter(|path| path.starts_with(from))
            .cloned()
            .collect::<Vec<_>>();

        for path in moving {
            dirs.remove(&path);

            if let Ok(rest) = path.strip_prefix(from) {
                dirs.insert(to.join(rest));
            }
        }

        dirs.insert(to.to_owned());
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        if files.remove(path).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} not found", path.display()),
            ));
        }

        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        let Some(bytes) = files.remove(from) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} not found", from.display()),
            ));
        };

        files.insert(to.to_owned(), bytes);
        Ok(())
    }
}

/// One open handle on a file kept in memory: the bytes, shared, and where this
/// handle is in them.
struct MemoryFile {
    bytes: Arc<Mutex<Vec<u8>>>,
    at: u64,
    gate: Option<Arc<ReadGateState>>,
}

impl MemoryFile {
    fn new(bytes: Arc<Mutex<Vec<u8>>>) -> Self {
        Self {
            bytes,
            at: 0,
            gate: None,
        }
    }
}

impl Read for MemoryFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let allowed = if let Some(gate) = &self.gate {
            let mut state = gate.state.lock().unwrap_or_else(|e| e.into_inner());
            while self.at >= state.0 && !state.1 {
                state = gate.changed.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.1 {
                return Err(io::Error::other("Read failed at the test barrier"));
            }
            usize::try_from(state.0 - self.at).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        let bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());

        let Ok(at) = usize::try_from(self.at) else {
            return Ok(0);
        };

        let Some(rest) = bytes.get(at..) else {
            return Ok(0);
        };

        let n = rest.len().min(out.len()).min(allowed);
        out[..n].copy_from_slice(&rest[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Write for MemoryFile {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());

        let Ok(at) = usize::try_from(self.at) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "position past what a file can hold",
            ));
        };

        if at > bytes.len() {
            bytes.resize(at, 0);
        }

        let end = at + data.len();

        if end > bytes.len() {
            bytes.resize(end, 0);
        }

        bytes[at..end].copy_from_slice(data);
        self.at = end as u64;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for MemoryFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let len = self
            .bytes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
            .try_into()
            .unwrap_or(u64::MAX);

        let at = match from {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(offset) => len.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.at.checked_add_signed(offset),
        };

        let Some(at) = at else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek to a position before the start of the file",
            ));
        };

        self.at = at;
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **What a reader sees is what the writer has flushed**, because both hold
    /// the same file rather than a copy of it.
    #[test]
    fn a_file_being_written_is_read_as_it_grows() {
        let memory = Memory::new();
        let path = Path::new("/takes/one.wav");

        let mut writer = memory.create(path).expect("a writer");
        writer.write_all(b"first").expect("a write");
        writer.flush().expect("a flush");

        let mut reader = memory.open(path).expect("a reader");
        let mut seen = Vec::new();
        reader.read_to_end(&mut seen).expect("a read");
        assert_eq!(seen, b"first");

        writer.write_all(b" and second").expect("a write");
        writer.flush().expect("a flush");

        seen.clear();
        reader.read_to_end(&mut seen).expect("a read");
        assert_eq!(seen, b" and second");
    }

    /// A header is patched by going back to the start once the take is over,
    /// which is the one thing a WAV writer needs a handle to be able to do.
    #[test]
    fn a_handle_seeks_and_overwrites_in_place() {
        let memory = Memory::new();
        let path = Path::new("/takes/two.wav");

        let mut file = memory.create(path).expect("a writer");
        file.write_all(b"LENGTH?data").expect("a write");
        file.seek(SeekFrom::Start(0)).expect("a seek");
        file.write_all(b"LENGTH!").expect("a write");

        assert_eq!(memory.read(path).expect("the file"), b"LENGTH!data");
    }

    /// The set-aside takes are listed by walking a directory, so a listing has
    /// to answer with what is *in* one and nothing below it.
    #[test]
    fn a_listing_is_one_directory_deep() {
        let memory = Memory::new();

        for path in ["/takes/one.wav", "/takes/deeper/two.wav", "/elsewhere.wav"] {
            memory.write(Path::new(path), b"x").expect("a write");
        }

        let mut listed = memory.list(Path::new("/takes")).expect("a listing");
        listed.sort();

        assert_eq!(listed, [PathBuf::from("/takes/one.wav")]);

        assert!(
            memory
                .list(Path::new("/nowhere"))
                .expect("a listing")
                .is_empty()
        );
    }

    /// Removing a set-aside take for good removes its file, and asking for one
    /// that has gone has to say so — the summary beside a take is removed with
    /// it, and may already have been.
    #[test]
    fn a_file_that_has_gone_is_not_found() {
        let memory = Memory::new();
        let path = Path::new("/takes/one.wav");

        memory.write(path, b"x").expect("a write");
        memory.remove(path).expect("a removal");

        assert_eq!(
            memory.remove(path).map_err(|e| e.kind()),
            Err(io::ErrorKind::NotFound)
        );

        assert_eq!(
            memory.open(path).err().map(|e| e.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }
}
