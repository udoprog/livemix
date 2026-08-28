use std::io;

/// A doorbell for a platform that has no audio backend to ring.
pub struct Wake;

impl Wake {
    pub fn new() -> io::Result<Self> {
        Ok(Self)
    }

    pub fn signal(&self) -> io::Result<()> {
        Ok(())
    }

    pub fn take(&self) -> io::Result<bool> {
        Ok(false)
    }
}
