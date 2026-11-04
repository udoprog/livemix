//! Putting right a FLAC take a crash left unfinished.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result};

use crate::storage::Storage;

use super::frames::{self, Walk};

/// What putting a FLAC take right found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recovered {
    /// Audio frames the take now holds.
    pub(crate) frames: u64,
    /// Bytes past the last whole frame that were dropped.
    pub(crate) lost_bytes: u64,
}

/// **Put right a FLAC take whose writer never finished**: cut it back to its
/// last whole frame and make its stream info count exactly those frames.
/// `None` when there is nothing to put right.
///
/// Only for a take this desk marked as recording straight to FLAC; see
/// [`crate::tracks::unfinished`]. As a second guard, a stream whose checksum
/// was written, which every finished take has, is never changed. The take
/// is written again under
/// a temporary name beside it and moved over it once that is complete, the
/// same way a WAV repair does.
pub(crate) fn recover(storage: &dyn Storage, path: &Path) -> Result<Option<Recovered>> {
    let mut file = storage
        .open(path)
        .with_context(|| anyhow::anyhow!("Opening {}", path.display()))?;
    let size = file.seek(SeekFrom::End(0))?;

    let head = frames::read_head(&mut *file, size)?
        .with_context(|| anyhow::anyhow!("{} ends inside its FLAC header", path.display()))?;

    if head.info[18..].iter().any(|&byte| byte != 0) {
        return Ok(None);
    }

    let mut walk = Walk::new(&head);
    walk.advance(&mut *file, size, |_| {})?;

    if walk.next == size && walk.frames == head.total() {
        return Ok(None);
    }

    let mut info = head.info;
    frames::set_total(&mut info, walk.frames);

    let file_name = path
        .file_name()
        .context("A take with no file name")?
        .to_string_lossy();
    let tmp = path.with_file_name(format!("{file_name}.repair"));

    {
        let mut out = io::BufWriter::new(
            storage
                .create(&tmp)
                .with_context(|| anyhow::anyhow!("Creating {}", tmp.display()))?,
        );

        file.seek(SeekFrom::Start(0))?;
        io::copy(&mut (&mut *file).take(head.info_at), &mut out)?;
        out.write_all(&info)?;
        file.seek(SeekFrom::Start(head.info_at + info.len() as u64))?;
        io::copy(
            &mut (&mut *file).take(walk.next - head.info_at - info.len() as u64),
            &mut out,
        )?;

        let mut handle = out.into_inner().map_err(|error| error.into_error())?;
        handle.flush()?;
    }

    drop(file);

    storage
        .rename(&tmp, path)
        .with_context(|| anyhow::anyhow!("Replacing {} with its repair", path.display()))?;

    Ok(Some(Recovered {
        frames: walk.frames,
        lost_bytes: size - walk.next,
    }))
}
