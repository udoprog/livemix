//! Recording tracks: capturing what the mixer is doing, and playing it back.

mod ring;
pub(crate) use self::ring::{
    Consumer, EVENT_RING_BYTES, EventConsumer, EventProducer, EventRing, Producer, RING_SECONDS,
    Ring,
};

pub(crate) mod compress;
pub(crate) mod file;
pub(crate) mod flac;

pub(crate) mod wav;

pub(crate) mod player;

pub(crate) mod midi;

pub(crate) mod store;
pub(crate) use self::store::Store;

pub(crate) mod export;

pub(crate) mod import;

pub(crate) mod operations;
pub(crate) mod peaks;

pub(crate) mod presence;

pub(crate) mod retired;

/// Moving recordings into the identifier layout at startup.
pub(crate) mod migrate;

/// Giving every recording of an older desk a project, at startup.
pub(crate) mod owners;

/// Putting right FLAC takes a crash left unfinished, at startup.
pub(crate) mod unfinished;

/// Paths under the takes folder, and how to walk it.
pub(crate) mod tree;

/// Naming and filing recordings, and the Library's folders.
pub(crate) mod library_files;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::{RecordingId, TrackId};
use parking_lot::Mutex;

use crate::storage::Storage;

/// Audio files and independent, identifier-keyed waveform summaries.
#[derive(Clone)]
pub(crate) struct Files {
    pub(crate) directory: PathBuf,
    pub(crate) peaks_directory: PathBuf,
    pub(crate) storage: Arc<dyn Storage>,
}

impl Files {
    pub(crate) fn peaks_path(&self, recording_id: RecordingId) -> Option<PathBuf> {
        if self.peaks_directory.as_os_str().is_empty() {
            return None;
        }

        Some(peaks_path(&self.peaks_directory, recording_id))
    }

    pub(crate) fn remove_peaks(&self, recording_id: RecordingId) -> std::io::Result<()> {
        let Some(path) = self.peaks_path(recording_id) else {
            return Ok(());
        };
        match self.storage.remove(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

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
    Some(
        crate::dirs::project()?
            .data
            .join(api::TracksConfig::DEFAULT_DIRECTORY),
    )
}

pub(crate) fn peaks_path(directory: &Path, recording_id: RecordingId) -> PathBuf {
    directory.join(sharded(recording_id, "peaks"))
}

/// **Where a recording's file is, relative to the takes folder**: its
/// identifier under a directory named for the identifier's first byte, the
/// same layout [`peaks_path`] keeps. What it is called and which Library folder
/// it is filed in are rows in the database; nothing on the disk carries them.
pub(crate) fn recording_file(recording_id: RecordingId, signal: api::Signal) -> String {
    let ending = match signal {
        api::Signal::Audio => file::WAV,
        api::Signal::Midi => midi::MIDI,
    };

    sharded(recording_id, ending)
}

/// Where a recording's file is, for a take kept in `container`.
pub(crate) fn take_file(
    recording_id: RecordingId,
    signal: api::Signal,
    container: file::Container,
) -> String {
    match (signal, container) {
        (api::Signal::Audio, file::Container::Flac) => flac_file(recording_id),
        (signal, _) => recording_file(recording_id, signal),
    }
}

/// Where a recording's audio is once it is kept as FLAC.
pub(crate) fn flac_file(recording_id: RecordingId) -> String {
    sharded(recording_id, flac::FLAC)
}

/// **Where a recording's file belongs**, keeping the container `current`
/// already names: a FLAC take stays a FLAC wherever it is moved to.
pub(crate) fn canonical_file(
    recording_id: RecordingId,
    signal: api::Signal,
    current: &str,
) -> String {
    match signal {
        api::Signal::Audio if file::is_flac(Path::new(current)) => flac_file(recording_id),
        signal => recording_file(recording_id, signal),
    }
}

/// Whether a file name in the takes folder is a take's audio or notes.
pub(crate) fn is_take_name(name: &str) -> bool {
    [file::WAV, flac::FLAC, midi::MIDI]
        .iter()
        .any(|ending| name.ends_with(&format!(".{ending}")))
}

/// Where `recording_id` keeps a file of the same kind as `like`, which is
/// what a recording gets when it stops sharing `like` with another.
pub(crate) fn own_file(recording_id: RecordingId, like: &str) -> String {
    let ending = tree::file_name_of(like)
        .rsplit_once('.')
        .map_or(file::WAV, |(_, ending)| ending);
    sharded(recording_id, ending)
}

fn sharded(recording_id: RecordingId, ending: &str) -> String {
    let [first, ..] = recording_id.get().to_be_bytes();
    format!("{first:02x}/{recording_id}.{ending}")
}

pub(crate) fn default_peaks_directory() -> Option<PathBuf> {
    Some(crate::dirs::project()?.data.join("peaks"))
}

/// What decides where waveform summaries are kept, short of the setting.
#[derive(Debug, Clone, Default)]
pub(crate) struct PeaksFolder {
    /// The command line's choice, which the setting cannot change.
    pub(crate) pinned: Option<PathBuf>,
    /// Where they go when nothing is chosen: under `--data`, or the platform's
    /// data directory. Empty when there is neither.
    pub(crate) fallback: PathBuf,
}

impl PeaksFolder {
    /// The command line first, then the setting, then the fallback.
    pub(crate) fn resolve(&self, stored: Option<&api::TracksConfig>) -> PathBuf {
        let stored = stored
            .and_then(|config| config.peaks_directory.as_deref())
            .filter(|path| !path.as_os_str().is_empty());

        self.pinned
            .as_deref()
            .or(stored)
            .unwrap_or(&self.fallback)
            .to_owned()
    }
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

impl Format {
    fn audio_format(self) -> Option<(u32, u8)> {
        self.audio.then_some((self.rate, self.channels))
    }

    fn notes_rate(self) -> Option<u32> {
        self.notes.then_some(self.rate)
    }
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
    /// Replace only streams whose format changed. The other rings may hold
    /// queued capture or playback and must remain connected to their owners.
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

        let mut tracks = self.tracks.lock();
        let ends = tracks.entry(track_id).or_default();
        let old = ends.formats;

        if old.map(|f| f.capture.audio_format()) != Some(formats.capture.audio_format()) {
            (ends.capture_tx, ends.capture_rx) = ring(formats.capture);
        }
        if old.map(|f| f.playback.audio_format()) != Some(formats.playback.audio_format()) {
            (ends.playback_tx, ends.playback_rx) = ring(formats.playback);
        }
        if old.map(|f| f.capture.notes_rate()) != Some(formats.capture.notes_rate()) {
            (ends.capture_events_tx, ends.capture_events_rx) = events(formats.capture);
        }
        if old.map(|f| f.playback.notes_rate()) != Some(formats.playback.notes_rate()) {
            (ends.playback_events_tx, ends.playback_events_rx) = events(formats.playback);
        }
        ends.formats = Some(formats);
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

    #[test]
    fn default_tracks_and_peaks_roots_are_app_data_siblings() {
        let data = crate::dirs::project()
            .expect("application directories")
            .data;
        assert_eq!(default_directory(), Some(data.join("tracks")));
        assert_eq!(default_peaks_directory(), Some(data.join("peaks")));
    }

    #[test]
    fn peaks_path_uses_the_identifier_and_its_first_byte_shard() {
        let root = tempfile::tempdir().expect("isolated roots");
        let files = Files {
            directory: root.path().join("tracks"),
            peaks_directory: root.path().join("peaks"),
            storage: Arc::new(crate::storage::Memory::new()),
        };

        for (raw, expected) in [
            (0, "00/AAAAAAAAAAA.peaks"),
            (0x0123456789abcdef, "01/ASNFZ4mrze8.peaks"),
            (0xff23456789abcdef, "ff/_yNFZ4mrze8.peaks"),
        ] {
            assert_eq!(
                files.peaks_path(RecordingId::new(raw)),
                Some(root.path().join("peaks").join(expected)),
            );
        }
    }

    #[test]
    fn recording_file_uses_the_identifier_and_its_first_byte_shard() {
        for (raw, signal, expected) in [
            (0, api::Signal::Audio, "00/AAAAAAAAAAA.wav"),
            (0x0123456789abcdef, api::Signal::Audio, "01/ASNFZ4mrze8.wav"),
            (0xff23456789abcdef, api::Signal::Midi, "ff/_yNFZ4mrze8.lmid"),
        ] {
            assert_eq!(recording_file(RecordingId::new(raw), signal), expected);
        }
    }

    #[test]
    fn peaks_root_is_independent_of_custom_audio_directory() {
        let root = tempfile::tempdir().expect("isolated application data");
        let external = tempfile::tempdir().expect("isolated external audio");
        let peaks = root.path().join("peaks");
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::for_fixture(
            &config,
            Arc::new(crate::storage::Memory::new()),
            peaks.clone(),
        )
        .expect("a fixture desk");
        let tracks = api::TracksConfig {
            directory: Some(external.path().join("audio")),
            ..Default::default()
        };
        let state = shared.shared();
        state.set_tracks_directory(store::resolve_directory(&tracks).expect("custom audio"));
        let files = state.track_files();
        let id = RecordingId::new(0x0123456789abcdef);
        let expected = peaks.join("01/ASNFZ4mrze8.peaks");
        assert_eq!(files.directory(), external.path().join("audio"));
        assert_eq!(files.peaks_directory, peaks);
        assert_eq!(files.peaks_path(id), Some(expected.clone()));

        state.set_tracks_directory(root.path().join("different-audio"));
        assert_eq!(state.track_files().peaks_path(id), Some(expected));
    }

    #[test]
    fn the_command_line_outranks_the_setting_which_outranks_the_fallback() {
        let stored = api::TracksConfig {
            peaks_directory: Some("/stored".into()),
            ..Default::default()
        };
        let empty = api::TracksConfig {
            peaks_directory: Some(PathBuf::new()),
            ..Default::default()
        };

        let free = PeaksFolder {
            pinned: None,
            fallback: "/data/peaks".into(),
        };
        let pinned = PeaksFolder {
            pinned: Some("/flag".into()),
            ..free.clone()
        };

        assert_eq!(pinned.resolve(Some(&stored)), PathBuf::from("/flag"));
        assert_eq!(pinned.resolve(None), PathBuf::from("/flag"));
        assert_eq!(free.resolve(Some(&stored)), PathBuf::from("/stored"));
        assert_eq!(free.resolve(Some(&empty)), PathBuf::from("/data/peaks"));
        assert_eq!(
            free.resolve(Some(&api::TracksConfig::default())),
            PathBuf::from("/data/peaks")
        );
        assert_eq!(free.resolve(None), PathBuf::from("/data/peaks"));
    }

    /// Changing the setting moves the summaries at once, and a pin holds
    /// against it.
    #[test]
    fn the_peaks_setting_applies_without_a_restart() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::for_fixture(
            &config,
            Arc::new(crate::storage::Memory::new()),
            "/fallback".into(),
        )
        .expect("a fixture desk");
        let state = shared.shared();
        let id = RecordingId::new(1);
        let set = |peaks: Option<&str>| {
            let config = api::TracksConfig {
                peaks_directory: peaks.map(PathBuf::from),
                ..Default::default()
            };
            state.set_config(api::TracksConfig::KEY, config.encode().unwrap());
        };

        assert_eq!(state.peaks_directory(), PathBuf::from("/fallback"));

        set(Some("/moved"));
        assert_eq!(state.peaks_directory(), PathBuf::from("/moved"));
        assert_eq!(
            state.track_files().peaks_path(id),
            Some(peaks_path(Path::new("/moved"), id))
        );

        set(None);
        assert_eq!(state.peaks_directory(), PathBuf::from("/fallback"));

        state.pin_peaks("/flag".into());
        set(Some("/moved"));
        assert!(state.peaks_pinned());
        assert_eq!(state.peaks_directory(), PathBuf::from("/flag"));
    }

    #[test]
    fn an_unavailable_peaks_root_never_yields_a_relative_write_path() {
        let files = Files {
            directory: "/takes".into(),
            peaks_directory: PathBuf::new(),
            storage: Arc::new(crate::storage::Memory::new()),
        };
        assert_eq!(files.peaks_path(RecordingId::new(1)), None);
    }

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

    /// Run explicitly to measure live ring backing storage, counted once per
    /// producer/consumer pair. This excludes allocator overhead and mixer/disk
    /// scratch buffers; it is not a measurement of process RSS.
    #[test]
    #[ignore = "allocates rings for up to 128 lanes; run for provisioning measurements"]
    fn measure_lane_ring_provisioning() {
        println!("rate,lanes,format,capture_bytes,playback_bytes,total_bytes");
        for rate in [48_000, 96_000] {
            for lanes in [1, 16, 64, 128] {
                for (
                    name,
                    capture_audio,
                    capture_notes,
                    playback_audio,
                    playback_notes,
                    channels,
                ) in [
                    ("mono", true, false, true, false, 1),
                    ("stereo", true, false, true, false, 2),
                    ("midi", false, true, false, true, 2),
                    ("stereo+midi", true, true, true, true, 2),
                    ("audio-capture/mixed-playback", true, false, true, true, 2),
                    ("midi-capture/mixed-playback", false, true, true, true, 2),
                    ("no-capture/mixed-playback", false, false, true, true, 2),
                ] {
                    // Each measurement owns fresh rings; unchanged streams
                    // otherwise stay with the endpoints claimed last time.
                    let exchange = Exchange::default();
                    let formats = Formats {
                        capture: Format {
                            rate,
                            audio: capture_audio,
                            notes: capture_notes,
                            channels,
                        },
                        playback: Format {
                            rate,
                            audio: playback_audio,
                            notes: playback_notes,
                            channels,
                        },
                    };
                    for id in 1..=lanes {
                        exchange.provision(TrackId::new(id), formats);
                    }
                    let mut capture_bytes = 0;
                    let mut playback_bytes = 0;
                    let mut claimed = Vec::new();
                    for id in 1..=lanes {
                        let device = exchange.claim_audio(TrackId::new(id));
                        let (held, disk) = exchange.claim_disk(TrackId::new(id));
                        assert_eq!(held, Some(formats));
                        // Fresh audio producers are empty, so free() is their
                        // allocated sample count. The other end shares it.
                        capture_bytes += device
                            .capture
                            .as_ref()
                            .map_or(0, |p| p.free() * size_of::<f32>())
                            + device
                                .capture_events
                                .as_ref()
                                .map_or(0, EventProducer::capacity);
                        playback_bytes += disk
                            .playback
                            .as_ref()
                            .map_or(0, |p| p.free() * size_of::<f32>())
                            + disk
                                .playback_events
                                .as_ref()
                                .map_or(0, EventProducer::capacity);
                        claimed.push((device, disk));
                    }
                    println!(
                        "{rate},{lanes},{name},{capture_bytes},{playback_bytes},{}",
                        capture_bytes + playback_bytes
                    );
                    // All lanes remain allocated together until measured.
                    // Check both directions of every measured format.
                    for (device, disk) in claimed {
                        roundtrip(formats, device, disk, 60);
                    }
                }
            }
        }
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
