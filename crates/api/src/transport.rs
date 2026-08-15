//! The playhead every recording track shares.
//!
//! One transport rather than one per track, and that is what makes the tracks
//! window a timeline rather than a list of unrelated takes: two strips armed
//! together produce two snippets that line up, and moving one against the other
//! means something because both are measured from the same zero.
//!
//! It is the one part of the model with **no row of its own**. Where the
//! playhead is, and whether it is rolling, are facts about what the mixer is
//! doing right now — the same kind of thing as the graph clock, and reported the
//! same way. A stored playhead would be a mixer that comes back mid-take with
//! nothing to say why.
//!
//! [`TransportState`] rather than `Transport`, because `mixer::Transport` in the
//! server is the seam the audio reaches the mixer through, and the two would sit
//! in scope together in every file that walks a cycle.

use musli::{Decode, Encode};

/// What the transport is doing.
///
/// `recording` is not independent of `playing`: a transport that is recording is
/// rolling, because a take has to be laid against a moving playhead to be laid
/// anywhere. The two are separate flags all the same, since the surface has to
/// draw the difference between rolling and rolling-while-armed, and a client
/// that had to infer one from the other would be inferring it differently in
/// each place it asked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct TransportState {
    /// Whether the playhead is moving.
    pub playing: bool,
    /// Whether armed tracks are capturing as it moves.
    pub recording: bool,
    /// Whether pressing play would record.
    ///
    /// **A mode rather than a state**, and the difference is the whole of how a
    /// desk works: you arm once, then roll and stop and roll again, and each
    /// pass records without arming being touched. So this survives everything
    /// `playing` does not — stopping, starting, and seeking — and `recording` is
    /// what this and rolling come to together.
    ///
    /// The audio thread never sees it. It reads `recording`, which is a decision
    /// rather than a question, exactly as it is handed a `SoloRouting` rather
    /// than a `SoloMode`.
    pub armed: bool,
    /// Where the playhead is, in frames from the start.
    ///
    /// Frames rather than seconds, because that is what a snippet's position and
    /// length are, and converting at the edges is one conversion rather than one
    /// per comparison. Which duration a frame is depends on the graph rate,
    /// which the client is already told for the analyzer.
    pub position: u64,
    /// Where the pass that is rolling — or the last one that rolled — began.
    ///
    /// What "return to start position on stop" goes back to. It rides the wire
    /// because the surface draws it: a mark you cannot see is one you cannot
    /// tell from the playhead having stopped somewhere unexpected.
    pub mark: u64,
    /// Bumped by every seek, and by nothing else.
    ///
    /// What it is *for* is on the server side: it is how the audio thread and
    /// the task filling its playback buffers agree that what has already been
    /// read ahead is no longer what is wanted. It rides the wire because a
    /// client comparing two reports of the same position cannot otherwise tell a
    /// playhead that never moved from one that went away and came back.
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
///
/// Commands rather than a settable [`TransportState`], because these are *edges* and
/// that is a state. Two browsers each writing a whole transport would each be
/// restating the other's fields, so the second press of stop would put the
/// playhead back where the first one found it; and a seek is a thing that
/// happens once, which a value cannot express — writing the same position twice
/// has to mean two seeks, or dropping a repeat would drop a real one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum TransportCommand {
    /// Roll the playhead, without arming anything.
    #[musli(Text, name = "play")]
    Play,
    /// Stop the playhead, leaving it where it is.
    ///
    /// Where it is rather than back at the start, because stopping is how a take
    /// ends and the position it ended at is the one worth keeping. Going back is
    /// a `Seek`, which is a separate press on the surface for that reason.
    #[musli(Text, name = "stop")]
    Stop,
    /// Arm the transport, or disarm it.
    ///
    /// A *toggle*, and it does not start the playhead: arming is a decision
    /// about what the next pass is for, and rolling is a separate press. It used
    /// to be "roll and record", which meant record and stop and record again
    /// rather than arm once and work — and worse, stopping disarmed, so the
    /// second take needed the same two presses as the first.
    ///
    /// Arming *while already rolling* does start capturing, which is the one
    /// thing that is not a separate press: it is a punch-in, and a press that
    /// waited for the next stop would be a punch-in that never lands.
    #[musli(Text, name = "record")]
    Record,
    /// Move the playhead.
    ///
    /// Ends any take in progress. A seek that punched a hole in the middle of a
    /// recording would leave a snippet whose frames are not contiguous with
    /// anything, which is not something the file it is being written to can
    /// express.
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
