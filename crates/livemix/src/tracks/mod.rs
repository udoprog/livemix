//! Recording tracks: capturing what the mixer is doing, and playing it back.

mod ring;
pub(crate) use self::ring::{
    Consumer, EVENT_RING_BYTES, EventConsumer, EventProducer, EventRing, Producer, RING_SECONDS,
    Ring,
};

pub(crate) mod file;

pub(crate) mod midi;

pub(crate) mod store;
pub(crate) use self::store::Store;

pub(crate) mod export;

pub(crate) mod import;

pub(crate) mod peaks;

pub(crate) mod retired;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::TrackId;
use parking_lot::Mutex;

use crate::storage::Storage;

/// Where a mixer's recordings are kept: what a take is *called*, and where that
/// name means something.
#[derive(Clone)]
pub(crate) struct Files {
    pub(crate) directory: PathBuf,
    pub(crate) storage: Arc<dyn Storage>,
}

impl Files {
    /// Whether there is anywhere to record at all.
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
pub(crate) fn default_directory() -> Option<std::path::PathBuf> {
    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")?;
    Some(dirs.data_dir().join(api::TracksConfig::DEFAULT_DIRECTORY))
}

/// **What one direction of a track was made for**: the rate and width its
/// samples are in, and which of the two kinds it carries at all. Both can be
/// true at once, which is a lane on a bus taking a take of each; neither is a
/// lane pointed at nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) rate: u32,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    pub(crate) channels: u8,
}

/// What a track's rings are built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Formats {
    pub(crate) capture: Format,
    pub(crate) playback: Format,
}

/// Both ends of one track's rings, waiting to be claimed.
#[derive(Default)]
struct Ends {
    formats: Option<Formats>,
    capture_tx: Option<Producer>,
    capture_rx: Option<Consumer>,
    playback_tx: Option<Producer>,
    playback_rx: Option<Consumer>,
    capture_events_tx: Option<EventProducer>,
    capture_events_rx: Option<EventConsumer>,
    playback_events_tx: Option<EventProducer>,
    playback_events_rx: Option<EventConsumer>,
}

/// The audio thread's ends of one track's rings.
#[derive(Default)]
pub(crate) struct AudioEnds {
    pub(crate) capture: Option<Producer>,
    pub(crate) capture_events: Option<EventProducer>,
    pub(crate) playback: Option<Consumer>,
    pub(crate) playback_events: Option<EventConsumer>,
}

/// The disk side's ends of one track's rings.
#[derive(Default)]
pub(crate) struct DiskEnds {
    pub(crate) capture: Option<Consumer>,
    pub(crate) capture_events: Option<EventConsumer>,
    pub(crate) playback: Option<Producer>,
    pub(crate) playback_events: Option<EventProducer>,
}

/// The handover between the audio thread and the disk.
#[derive(Default)]
pub(crate) struct Exchange {
    tracks: Mutex<HashMap<TrackId, Ends>>,
}

impl Exchange {
    /// Make a pair of rings for one track, discarding whatever was there.
    pub(crate) fn provision(&self, track_id: TrackId, formats: Formats) {
        let ring = |format: Format| match format.audio {
            true => {
                let (tx, rx) = Ring::with_seconds(
                    format.rate,
                    usize::from(format.channels.max(1)),
                    RING_SECONDS,
                );
                (Some(tx), Some(rx))
            }
            false => (None, None),
        };

        let events = |format: Format| match format.notes {
            true => {
                let (tx, rx) = EventRing::with_bytes(EVENT_RING_BYTES);
                (Some(tx), Some(rx))
            }
            false => (None, None),
        };

        let (capture_tx, capture_rx) = ring(formats.capture);
        let (playback_tx, playback_rx) = ring(formats.playback);
        let (capture_events_tx, capture_events_rx) = events(formats.capture);
        let (playback_events_tx, playback_events_rx) = events(formats.playback);

        self.tracks.lock().insert(
            track_id,
            Ends {
                formats: Some(formats),
                capture_tx,
                capture_rx,
                playback_tx,
                playback_rx,
                capture_events_tx,
                capture_events_rx,
                playback_events_tx,
                playback_events_rx,
            },
        );
    }

    /// What a track's rings were built for, if it has any.
    pub(crate) fn formats(&self, track_id: TrackId) -> Option<Formats> {
        self.tracks.lock().get(&track_id)?.formats
    }

    /// Claim the audio thread's ends: where it writes captures, and where it
    /// reads playback.
    pub(crate) fn claim_audio(&self, track_id: TrackId) -> AudioEnds {
        let mut tracks = self.tracks.lock();

        let Some(ends) = tracks.get_mut(&track_id) else {
            return AudioEnds::default();
        };

        AudioEnds {
            capture: ends.capture_tx.take(),
            capture_events: ends.capture_events_tx.take(),
            playback: ends.playback_rx.take(),
            playback_events: ends.playback_events_rx.take(),
        }
    }

    /// **Claim the disk side's ends - where it reads captures and where it
    /// writes playback - and the formats they were built for, under one lock.**
    ///
    /// `Store::sync_lanes` used to ask [`Exchange::formats`] and then
    /// `claim_disk`, stamping the lane from the first. They run on the store
    /// task while [`Exchange::provision`] runs on the backend thread, and
    /// nothing serializes them - so a lane's capture setting, target, feed,
    /// width or rate changing between the two left a lane carrying old formats
    /// and new ends. The next tick removed it for disagreeing, and the fresh
    /// lane's claim came back empty because ends are handed out once: that lane
    /// recorded nothing and played nothing back, silently, for the rest of the
    /// process. Asking both questions of one guard is the whole fix.
    pub(crate) fn claim_disk(&self, track_id: TrackId) -> (Option<Formats>, DiskEnds) {
        let mut tracks = self.tracks.lock();

        let Some(ends) = tracks.get_mut(&track_id) else {
            return (None, DiskEnds::default());
        };

        let formats = ends.formats;

        (
            formats,
            DiskEnds {
                capture: ends.capture_rx.take(),
                capture_events: ends.capture_events_rx.take(),
                playback: ends.playback_tx.take(),
                playback_events: ends.playback_events_tx.take(),
            },
        )
    }

    /// Forget every track not in `keep`.
    pub(crate) fn retain(&self, keep: &std::collections::HashSet<TrackId>) {
        self.tracks.lock().retain(|id, _| keep.contains(id));
    }
}
