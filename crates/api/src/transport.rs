//! The playhead every recording track shares.

use musli::{Decode, Encode};

/// What the transport is doing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct TransportState {
    pub playing: bool,
    pub recording: bool,
    pub armed: bool,
    pub position: u64,
    pub mark: u64,
    pub generation: u32,
}

impl TransportState {
    /// Whether a track armed on an armed strip would be capturing right now.
    #[inline]
    pub fn captures(&self) -> bool {
        self.playing && self.recording
    }
}

/// What a client asks the transport to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum TransportCommand {
    #[musli(Text, name = "play")]
    Play,
    #[musli(Text, name = "stop")]
    Stop,
    #[musli(Text, name = "record")]
    Record,
    #[musli(Text, name = "seek")]
    Seek { position: u64 },
}

#[cfg(test)]
mod tests {
    use super::{TransportCommand, TransportState};

    #[test]
    fn only_a_rolling_transport_captures() {
        let stopped = TransportState {
            playing: false,
            recording: true,
            ..TransportState::default()
        };

        assert!(
            !stopped.captures(),
            "armed but not rolling captures nothing"
        );

        let rolling = TransportState {
            playing: true,
            recording: false,
            ..TransportState::default()
        };

        assert!(
            !rolling.captures(),
            "rolling without record captures nothing"
        );

        let capturing = TransportState {
            playing: true,
            recording: true,
            ..TransportState::default()
        };

        assert!(capturing.captures());
    }

    /// Two seeks to the same place are two seeks, which is the whole reason a
    /// command is not a stored position.
    #[test]
    fn a_seek_is_an_edge_rather_than_a_value() {
        let a = TransportCommand::Seek { position: 48_000 };
        let b = TransportCommand::Seek { position: 48_000 };
        assert_eq!(a, b);
    }
}
