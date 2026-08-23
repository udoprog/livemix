use std::io;

/// A doorbell for a platform that has no audio backend to ring.
///
/// Constructing one is deliberately *not* an error: the runtime builds both of
/// these before it decides whether to start a mixer at all, and a target with no
/// backend is one where nothing will ever ring them. Failing here would turn
/// "livemix runs without audio" into "livemix does not run".
pub(crate) struct Wake;

impl Wake {
    pub(crate) fn new() -> io::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn signal(&self) -> io::Result<()> {
        Ok(())
    }

    pub(crate) fn take(&self) -> io::Result<bool> {
        Ok(false)
    }
}
