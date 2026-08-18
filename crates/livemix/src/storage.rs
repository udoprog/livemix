//! Where livemix's *files* live, as something that can be answered more than one
//! way.
//!
//! Everything here is about recordings: a take's audio and the summary beside
//! it. Nothing else livemix writes goes through this — the database is the
//! database's own, and the desktop entry an install writes is a fact about the
//! desktop rather than about a mixer.
//!
//! # Why
//!
//! The browser suite runs a livemix per test, and a livemix that writes takes
//! writes them *somewhere*: a directory to make, a directory to remove, and a
//! run that was killed leaving both behind. None of that is what the suite is
//! testing. Nothing here doubts that a filesystem works.
//!
//! # How little there is of it
//!
//! **Four operations, deliberately.** Open, create, list, remove — everything a
//! take needs and nothing more. Reading a file whole and writing one whole are
//! *provided* on top of those two handles rather than asked of a backend; and
//! encoding and decoding WAV, building and folding a waveform summary, deciding
//! which files nothing names any more all stay in `tracks` and run the same
//! either way, which is the point. An abstraction that offered `read_wav` would
//! be one where the memory backend and the real one could disagree about what a
//! WAV is.
//!
//! A [`Handle`] is `Read + Write + Seek` whichever backend made it, because that
//! is what `hound` asks of a WAV: the reader seeks to a frame and the writer
//! goes back to patch the header once it knows how long the take turned out to
//! be. Buffering is the caller's (`BufReader`/`BufWriter`), as it was when this
//! was a `File`.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One open file, however it is being kept.
///
/// Blanket-implemented, so a backend hands back whatever it already has rather
/// than wrapping it in something of this module's own.
///
/// `Send + Sync` because a take's writer is held by [`crate::tracks::Store`]
/// across the blocking hops it makes, and the whole application future has to
/// stay `Send` — which a `File` gave for free and a handle behind a `Box` has to
/// promise. Both backends here are: a `File` is, and a buffer behind an
/// `Arc<Mutex<_>>` is.
pub trait Handle: Read + Write + Seek + Send + Sync + 'static {}

impl<T> Handle for T where T: Read + Write + Seek + Send + Sync + 'static {}

/// Where a take's audio is kept.
///
/// **A path is still a path.** Both backends are addressed the same way, by the
/// same names `tracks` builds, so nothing above here has to know which one it is
/// talking to — including the browser, which is shown the directory a take is in
/// whether or not that directory is anywhere.
pub trait Storage: Send + Sync + 'static {
    /// Open `path` for reading.
    ///
    /// The error is an [`io::Error`] rather than something of this crate's,
    /// because callers act on [`io::ErrorKind::NotFound`]: a summary that is not
    /// there is rebuilt, where one that will not open is a fault worth logging.
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>>;

    /// Create `path`, truncating whatever was there, and make any directories it
    /// needs on the way.
    ///
    /// Making the parents is this call's job rather than a fifth operation: a
    /// caller that had to ask separately is a caller that can forget, and there
    /// is no case here where a missing parent means anything but "make it".
    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>>;

    /// Every file directly in `directory`.
    ///
    /// A directory that does not exist is empty rather than an error: a mixer
    /// that has never recorded anything has nothing to tidy, which is not a
    /// problem to report.
    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>>;

    /// Remove `path`.
    fn remove(&self, path: &Path) -> io::Result<()>;

    /// Read the whole of `path`.
    ///
    /// **Provided, and a backend has no business replacing it**: it is `open`
    /// and a loop, and a second implementation of that is a second chance for
    /// two backends to disagree about something neither of them decides. The
    /// same goes for [`Storage::write`]. They are here rather than beside the
    /// trait because a caller wants them as methods — everything else it does
    /// with a storage is one.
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
}

/// The filesystem, which is what a mixer somebody is actually using has.
#[derive(Debug, Default, Clone, Copy)]
#[non_exhaustive]
pub struct Disk;

impl Storage for Disk {
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        Ok(Box::new(std::fs::File::open(path)?))
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Read as well as written, because a [`Handle`] is both and `hound`
        // reads back what it has written when it patches a header.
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
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };

        Ok(entries.flatten().map(|entry| entry.path()).collect())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// Memory, which is what a test has.
///
/// **The same file, not a copy of it.** A take being played while it is still
/// being recorded is two handles on one buffer, exactly as two file descriptors
/// on one file are: what a reader sees is whatever the writer has flushed, and
/// the flush is `hound`'s own. A backend that handed out snapshots would make
/// that case pass here and fail on a real disk.
///
/// Directories are not modelled at all. Nothing in `tracks` asks whether one
/// exists — it asks what is *in* one, and a prefix answers that.
#[derive(Debug, Default)]
pub struct Memory {
    files: Mutex<BTreeMap<PathBuf, Arc<Mutex<Vec<u8>>>>>,
}

impl Memory {
    #[inline]
    pub fn new() -> Self {
        Self::default()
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

        Ok(Box::new(MemoryFile::new(bytes.clone())))
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());

        // Truncated rather than replaced, so a handle somebody already holds
        // goes on naming the same file — which is what truncating a real one
        // does, and is the difference between a stale reader seeing an empty
        // file and seeing a file nobody can find.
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
}

/// One open handle on a file kept in memory: the bytes, shared, and where this
/// handle is in them.
struct MemoryFile {
    bytes: Arc<Mutex<Vec<u8>>>,
    at: u64,
}

impl MemoryFile {
    fn new(bytes: Arc<Mutex<Vec<u8>>>) -> Self {
        Self { bytes, at: 0 }
    }
}

impl Read for MemoryFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());

        let Ok(at) = usize::try_from(self.at) else {
            return Ok(0);
        };

        let Some(rest) = bytes.get(at..) else {
            return Ok(0);
        };

        let n = rest.len().min(out.len());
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

        // **A write past the end fills the gap with zeroes**, which is what a
        // real file does for a seek past its end followed by a write. `hound`
        // does not do it, but a backend that refused would be a backend the
        // caller has to know about.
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
    ///
    /// This is the case the whole backend exists to get right: a take is played
    /// back while it is still being recorded, and the reader is opened long after
    /// the writer was. Handing out a snapshot at `open` would pass every other
    /// test here and fail exactly there.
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

        // The reader stays where it was and sees what arrives after it.
        writer.write_all(b" and second").expect("a write");
        writer.flush().expect("a flush");

        seen.clear();
        reader.read_to_end(&mut seen).expect("a read");
        assert_eq!(seen, b" and second");
    }

    /// A header is patched by going back to the start once the take is over,
    /// which is the one thing `hound` needs a handle to be able to do.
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

    /// The reaper walks a directory and removes what nothing names, so a listing
    /// has to answer with what is *in* one and nothing below it.
    #[test]
    fn a_listing_is_one_directory_deep() {
        let memory = Memory::new();

        for path in ["/takes/one.wav", "/takes/deeper/two.wav", "/elsewhere.wav"] {
            memory.write(Path::new(path), b"x").expect("a write");
        }

        let mut listed = memory.list(Path::new("/takes")).expect("a listing");
        listed.sort();

        assert_eq!(listed, [PathBuf::from("/takes/one.wav")]);

        // And a directory nothing was ever written to is empty rather than an
        // error: a mixer that has never recorded has nothing to tidy.
        assert!(
            memory
                .list(Path::new("/nowhere"))
                .expect("a listing")
                .is_empty()
        );
    }

    /// Removing is what the reaper does with a file nothing names, and asking
    /// for one that has gone has to say so — the summary beside a take is
    /// removed with it, and may already have been.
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
