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
    #[cfg(test)]
    disk_claim_pause: Mutex<Option<DiskClaimPause>>,
}

#[cfg(test)]
struct DiskClaimPause {
    entered: std::sync::mpsc::Sender<()>,
    resume: std::sync::mpsc::Receiver<()>,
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

        #[cfg(test)]
        if let Some(pause) = self.disk_claim_pause.lock().take() {
            let _ = pause.entered.send(());
            let _ = pause.resume.recv();
        }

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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn audio(
        format: Format,
        writer: &mut Option<Producer>,
        reader: &mut Option<Consumer>,
        marker: f32,
    ) {
        assert_eq!(writer.is_some(), format.audio);
        assert_eq!(reader.is_some(), format.audio);
        if let (Some(writer), Some(reader)) = (writer, reader) {
            let blocks: Vec<_> = (0..format.channels)
                .map(|channel| {
                    [
                        marker + f32::from(channel),
                        marker + 10.0 + f32::from(channel),
                    ]
                })
                .collect();
            let slices: Vec<_> = blocks.iter().map(|block| block.as_slice()).collect();
            assert!(writer.write(&slices, 2));
            let mut samples = vec![0.0; usize::from(format.channels) * 2];
            assert!(reader.read(&mut samples));
            let expected: Vec<_> = (0..2)
                .flat_map(|frame| blocks.iter().map(move |channel| channel[frame]))
                .collect();
            assert_eq!(samples, expected);
            assert_eq!(reader.available(), 0);
        }
    }

    fn notes(
        format: Format,
        writer: &mut Option<EventProducer>,
        reader: &mut Option<EventConsumer>,
        marker: u8,
    ) {
        assert_eq!(writer.is_some(), format.notes);
        assert_eq!(reader.is_some(), format.notes);
        if let (Some(writer), Some(reader)) = (writer, reader) {
            let message = [0x90, marker, 100];
            assert!(writer.write(u64::from(format.rate), 2, &message));
            let mut bytes = Vec::new();
            reader.drain(&mut bytes);
            let events: Vec<_> = midi::records(&bytes)
                .map(|event| (event.frame, event.kind, event.data.to_vec()))
                .collect();
            assert_eq!(events, [(u64::from(format.rate), 2, message.to_vec())]);
            assert_eq!(reader.available(), 0);
        }
    }

    fn roundtrip(formats: Formats, mut device: AudioEnds, mut disk: DiskEnds, marker: u8) {
        audio(
            formats.capture,
            &mut device.capture,
            &mut disk.capture,
            f32::from(marker),
        );
        audio(
            formats.playback,
            &mut disk.playback,
            &mut device.playback,
            f32::from(marker) + 20.0,
        );
        notes(
            formats.capture,
            &mut device.capture_events,
            &mut disk.capture_events,
            marker,
        );
        notes(
            formats.playback,
            &mut disk.playback_events,
            &mut device.playback_events,
            marker + 1,
        );
    }

    #[test]
    fn reprovision_cannot_split_a_disk_claims_formats_from_its_ring_ends() {
        let exchange = Exchange::default();
        let track = TrackId::new(1);
        let old = Formats {
            capture: Format {
                rate: 48_000,
                audio: true,
                notes: true,
                channels: 1,
            },
            playback: Format {
                rate: 48_000,
                audio: true,
                notes: false,
                channels: 2,
            },
        };
        let replacement = Formats {
            capture: Format {
                rate: 96_000,
                audio: true,
                notes: false,
                channels: 2,
            },
            playback: Format {
                rate: 96_000,
                audio: true,
                notes: true,
                channels: 1,
            },
        };
        exchange.provision(track, old);
        let old_audio = exchange.claim_audio(track);
        let (entered, reached) = mpsc::channel();
        let (resume, waiting) = mpsc::channel();
        *exchange.disk_claim_pause.lock() = Some(DiskClaimPause {
            entered,
            resume: waiting,
        });

        let (claimed, old_disk) = std::thread::scope(|scope| {
            // Owned by this scope so an assertion unwinding drops the sender
            // and releases the blocked claimant before scope joins it.
            let resume = resume;
            let claim = scope.spawn(|| exchange.claim_disk(track));
            reached
                .recv_timeout(Duration::from_secs(5))
                .expect("claim read its formats");
            assert!(
                exchange.tracks.try_lock().is_none(),
                "formats were read, but the guard protecting their ends was released"
            );
            let (started, provisioning) = mpsc::channel();
            let exchange = &exchange;
            let provision = scope.spawn(move || {
                started.send(()).unwrap();
                exchange.provision(track, replacement);
            });
            provisioning.recv_timeout(Duration::from_secs(5)).unwrap();
            resume.send(()).unwrap();
            let claimed = claim.join().expect("disk claim");
            provision.join().expect("reprovision");
            claimed
        });

        assert_eq!(claimed, Some(old));
        // The already-claimed generation still carries samples and messages
        // even after the map has published a replacement generation.
        roundtrip(old, old_audio, old_disk, 11);
        let (claimed, new_disk) = exchange.claim_disk(track);
        assert_eq!(claimed, Some(replacement));
        roundtrip(replacement, exchange.claim_audio(track), new_disk, 22);
        let (claimed, spent) = exchange.claim_disk(track);
        assert_eq!(claimed, Some(replacement));
        assert!(spent.capture.is_none() && spent.playback.is_none());
        assert!(spent.capture_events.is_none() && spent.playback_events.is_none());
        let spent = exchange.claim_audio(track);
        assert!(spent.capture.is_none() && spent.playback.is_none());
        assert!(spent.capture_events.is_none() && spent.playback_events.is_none());
    }
}
