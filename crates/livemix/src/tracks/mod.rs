//! Recording tracks: capturing what the mixer is doing, and playing it back.
//!
//! A track is bound to a strip and to a point on it, and that one pair answers
//! both directions: it captures what arrives at that point, and it plays back by
//! being summed in at the same point. A take is therefore heard through exactly
//! what it was recorded through and nothing more, which is what makes an
//! overdub line up with the take under it.
//!
//! ## The three parts, and where each of them runs
//!
//! | | Runs on | Does |
//! | --- | --- | --- |
//! | `mixer::capture` / `mixer::playback` | the audio thread | copies a block into a ring, sums a block out of one |
//! | [`ring`] | both | carries the samples between them |
//! | [`Store`] | a blocking task | turns rings into files and back |
//!
//! A take's **waveform** is accumulated by the same pass that writes its audio.
//! While the take is being written it is published into shared state as a run of
//! appends, so a lane can watch it grow for the cost of a tail per tick; the
//! file beside the recording is written once, when the take stops.
//!
//! The audio thread never opens a file, never allocates and never waits. The
//! disk side never touches a fader. Between them is a ring holding a couple of
//! seconds, which is the whole budget the disk side has to be scheduled within.
//!
//! ## How the two ends find each other
//!
//! A ring cannot be cloned — that is the point of it — so the two halves have to
//! be handed out once each, and the two sides do not run at the same time or in
//! the same place. [`Exchange`] is that handover: the control plane makes a
//! ring when a track needs one and leaves both ends in it, and each side claims
//! its own the next time it looks. A side that has not claimed its end yet
//! simply does nothing, which for capture is a take that starts a cycle late and
//! for playback is a cycle of silence.

mod ring;
pub(crate) use self::ring::{Consumer, Producer, RING_SECONDS, Ring};

pub(crate) mod file;

pub(crate) mod store;
pub(crate) use self::store::Store;

pub(crate) mod export;

pub(crate) mod import;

pub(crate) mod peaks;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::TrackId;
use parking_lot::Mutex;

use crate::storage::Storage;

/// Where a mixer's recordings are kept: what a take is *called*, and where that
/// name means something.
///
/// The two travel together everywhere — a path is built from the directory and
/// then handed to the storage — so they are asked for together
/// (`SharedState::track_files`) rather than passed as a pair down every
/// signature. Cheap to clone, which is what lets a blocking task take one with
/// it: a `PathBuf` and an `Arc`.
#[derive(Clone)]
pub(crate) struct Files {
    /// The directory every take's path is built from. Empty until the server has
    /// resolved it, which is a mixer that cannot record yet.
    pub(crate) directory: PathBuf,
    /// What that path actually names: the filesystem, or somewhere a test can
    /// throw away. See [`crate::storage`].
    pub(crate) storage: Arc<dyn Storage>,
}

impl Files {
    /// Whether there is anywhere to record at all.
    ///
    /// A directory nobody has resolved, which is the one thing that stops a
    /// mixer recording. What is *behind* the directory always answers.
    #[inline]
    pub(crate) fn is_unset(&self) -> bool {
        self.directory.as_os_str().is_empty()
    }

    /// The storage, as the callee wants it.
    #[inline]
    pub(crate) fn storage(&self) -> &dyn Storage {
        &*self.storage
    }

    /// The directory, as the callee wants it.
    #[inline]
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }
}

/// Where takes are written when nothing has been chosen.
///
/// Resolved here rather than in `api` because it depends on the platform and on
/// the environment the process was started in, neither of which the browser
/// compiling that crate can know. `None` is a machine with no data directory at
/// all, where recording is simply not available — reported as such rather than
/// guessed at, since a guess would be a mixer writing somewhere nobody named.
pub(crate) fn default_directory() -> Option<std::path::PathBuf> {
    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")?;
    Some(dirs.data_dir().join(api::TracksConfig::DEFAULT_DIRECTORY))
}

/// What a track's ring was made for.
///
/// A ring is sized against a rate and a width, so it has to be thrown away and
/// remade when either moves — which is what happens when a track is pointed at a
/// different strip, or the graph renegotiates. Kept beside the ring so that
/// deciding whether to remake one is a comparison rather than a rebuild.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
}

/// What a track's two rings are built for.
///
/// **Two, because the two ends of a lane need not be the same strip.** A lane
/// captures at its tap and plays back at its feed, and a feed pointed elsewhere
/// is a channel layout of its own — so a mono channel recorded into a stereo aux
/// is one ring a sample per frame wide and one two samples per frame wide. One
/// format for both was the same number said twice, and it stopped being true the
/// moment a feed could point anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Formats {
    /// What the tap hands the disk, which is the width of the strip tapped.
    pub(crate) capture: Format,
    /// What the disk hands the feed, which is the width of the strip fed. A take
    /// narrower or wider than this is folded into it, or refused; see
    /// `api::Fold`.
    pub(crate) playback: Format,
}

/// Both ends of one track's rings, waiting to be claimed.
///
/// Each end is claimed once, by whichever side wants it, and a side that has
/// already claimed finds `None` and carries on with what it has. That is what
/// lets the audio thread and a blocking task be handed halves of the same ring
/// without either of them waiting for the other to exist.
#[derive(Default)]
struct Ends {
    /// What these rings were built for. A claim against a different format is
    /// refused, so a stale end can never be picked up after a rebuild.
    formats: Option<Formats>,
    /// Audio thread writes, disk side reads.
    capture_tx: Option<Producer>,
    capture_rx: Option<Consumer>,
    /// Disk side writes, audio thread reads.
    playback_tx: Option<Producer>,
    playback_rx: Option<Consumer>,
}

/// The handover between the audio thread and the disk.
///
/// Locked, and deliberately: it is only ever touched when a track is created,
/// removed or repointed, which is a press rather than a cycle. The audio thread
/// reaches it from `update_from_client`, which is its control plane, and never
/// from `process`.
#[derive(Default)]
pub(crate) struct Exchange {
    tracks: Mutex<HashMap<TrackId, Ends>>,
}

impl Exchange {
    /// Make a pair of rings for one track, discarding whatever was there.
    ///
    /// Called when a track appears, or when what it taps changes shape. Anything
    /// still in the old rings goes: it was captured at a width or a rate that is
    /// no longer what the track is, so it is not audio this track can carry.
    pub(crate) fn provision(&self, track_id: TrackId, formats: Formats) {
        let ring = |format: Format| {
            Ring::with_seconds(
                format.rate,
                usize::from(format.channels.max(1)),
                RING_SECONDS,
            )
        };

        let (capture_tx, capture_rx) = ring(formats.capture);
        let (playback_tx, playback_rx) = ring(formats.playback);

        self.tracks.lock().insert(
            track_id,
            Ends {
                formats: Some(formats),
                capture_tx: Some(capture_tx),
                capture_rx: Some(capture_rx),
                playback_tx: Some(playback_tx),
                playback_rx: Some(playback_rx),
            },
        );
    }

    /// What a track's rings were built for, if it has any.
    pub(crate) fn formats(&self, track_id: TrackId) -> Option<Formats> {
        self.tracks.lock().get(&track_id)?.formats
    }

    /// Claim the audio thread's two ends: where it writes captures, and where it
    /// reads playback.
    ///
    /// `None` for either half means it has already been claimed, which is the
    /// ordinary case on every reconcile after the first.
    pub(crate) fn claim_audio(&self, track_id: TrackId) -> (Option<Producer>, Option<Consumer>) {
        let mut tracks = self.tracks.lock();

        let Some(ends) = tracks.get_mut(&track_id) else {
            return (None, None);
        };

        (ends.capture_tx.take(), ends.playback_rx.take())
    }

    /// Claim the disk side's two ends: where it reads captures, and where it
    /// writes playback.
    pub(crate) fn claim_disk(&self, track_id: TrackId) -> (Option<Consumer>, Option<Producer>) {
        let mut tracks = self.tracks.lock();

        let Some(ends) = tracks.get_mut(&track_id) else {
            return (None, None);
        };

        (ends.capture_rx.take(), ends.playback_tx.take())
    }

    /// Forget every track not in `keep`.
    ///
    /// Only what is left *unclaimed* goes with this: an end already handed out
    /// is owned by whoever took it, and stays alive until that side drops it.
    /// That is what stops a track removed mid-cycle from pulling a buffer out
    /// from under the block being written into it.
    pub(crate) fn retain(&self, keep: &std::collections::HashSet<TrackId>) {
        self.tracks.lock().retain(|id, _| keep.contains(id));
    }
}
