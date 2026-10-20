use std::path::PathBuf;

use parking_lot::Mutex as SyncMutex;

use crate::{Log, Recent, now_ms};

/// **A log of one application's own**, kept in memory. Its lines, level and
/// sequence numbers are its alone, so several applications in one process,
/// as a test suite runs them, never read each other's. Nothing reaches it
/// through `tracing`: [`Memory::record`] puts a line in.
pub struct Memory {
    ring: Recent,
    level: SyncMutex<api::LogLevel>,
    directory: PathBuf,
}

impl Memory {
    /// Start an isolated source at the ordinary INFO threshold.
    pub fn new() -> Self {
        Self {
            ring: Recent::new(),
            level: SyncMutex::new(api::LogLevel::Info),
            directory: PathBuf::from("/livemix-logs"),
        }
    }

    /// Put one deterministic fixture line in this source. Filtered lines have
    /// no sequence because they never reached the client-visible ring.
    pub fn record(&self, level: api::LogLevel, target: &str, message: &str) -> Option<u64> {
        if level > *self.level.lock() {
            return None;
        }
        Some(self.ring.push(now_ms(), level, target, message.to_owned()))
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl Log for Memory {
    fn directory(&self) -> Option<PathBuf> {
        Some(self.directory.clone())
    }
    fn set_level(&self, level: Option<api::LogLevel>) {
        *self.level.lock() = level.unwrap_or(api::LogLevel::Info);
    }
    fn since(&self, after: u64) -> api::LogsResponse {
        self.ring.since(after)
    }
    fn client_error(&self, message: &str) -> u64 {
        self.ring
            .push(now_ms(), api::LogLevel::Error, "web", message.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::Memory;
    use crate::Log;

    #[test]
    fn memories_keep_their_lines_levels_and_error_sequences_apart() {
        let left = Memory::new();
        let right = Memory::new();
        assert_eq!(left.record(api::LogLevel::Info, "left", "one"), Some(1));
        assert!(right.since(0).entries.is_empty());

        left.set_level(Some(api::LogLevel::Warn));
        assert_eq!(left.record(api::LogLevel::Info, "left", "quiet"), None);
        assert_eq!(right.record(api::LogLevel::Info, "right", "two"), Some(1));
        assert_eq!(left.client_error("broken"), 2);
        assert_eq!(right.since(0).entries[0].target, "right");
        assert_eq!(left.since(0).entries[1].message, "broken");
    }
}
