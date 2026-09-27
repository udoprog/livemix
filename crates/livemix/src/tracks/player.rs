//! A channel's independent take player -- a bus's or an output port's. File
//! loading happens on a blocking worker; the processing callback reads only
//! prepared frames and atomic controls.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use anyhow::{Result, ensure};

use crate::mixer::{PortChannel, Scratch};

pub(crate) use super::file::incremental::ReadResult;

mod buffered;
pub(crate) use buffered::Buffered;

#[cfg(test)]
mod tests;

/// Prepared audio and the factory for one backend's playback cursor.
/// `open` runs on the control plane and must not perform file IO. Its initial
/// position avoids a seek handshake when monitoring or reconstructing a backend.
pub(crate) trait Source: Send + Sync {
    fn open(&self, position: u64) -> Box<dyn Frames>;

    /// Called only on the track IO worker, with authoritative recording IDs
    /// copied out of the model. In-memory sources need no polling.
    fn poll(&self, _active: &std::collections::HashSet<api::RecordingId>) {}

    fn frames(&self) -> Option<u64> {
        None
    }
}

/// Run on the track IO worker, after capture has flushed. No model guard
/// survives either snapshot, so a reader never holds up a writer's state update.
/// Unloaded sources are released here once every backend cursor has detached.
pub(crate) fn poll(shared: &crate::shared::Shared) {
    let state = shared.shared();
    let players: Vec<_> = state
        .buses()
        .lock()
        .values()
        .filter_map(|bus| bus.take_player.clone())
        .chain(
            state
                .ports()
                .lock()
                .values()
                .filter_map(|port| port.take_player.clone()),
        )
        .collect();
    if !players.is_empty() {
        let active = state
            .tracks()
            .lock()
            .values()
            .flat_map(|track| track.snippets.values())
            .filter(|snippet| snippet.recording)
            .flat_map(|snippet| snippet.parts.iter().map(|part| part.recording_id))
            .collect();
        for player in players {
            player.source.poll(&active);
        }
    }

    let retired = state.take_retired_take_players();
    let (still_attached, released): (Vec<_>, Vec<_>) = retired
        .into_iter()
        .partition(|player| Arc::strong_count(player) != 1);
    state.retain_retired_take_players(still_attached);
    drop(released);
}

/// A realtime frame source. Never allocate, lock, wait, or read a file here.
/// An incremental-reader adapter must buffer on a worker and return an empty,
/// unfinished result while waiting for data. `position` can return to zero
/// after Restart; advance only by the number of whole frames returned.
/// Fill the returned prefix with interleaved samples at the player's channel
/// width, returning no more frames than fit in `out`.
pub(crate) trait Frames: Send {
    fn read(&mut self, position: u64, out: &mut [f32]) -> ReadResult;
}

/// Loaded material survives backend reconstruction; each backend claims a
/// fresh cursor, starting at the last published frame. Nothing is persisted.
pub(crate) struct Player {
    path: String,
    rate: u32,
    channels: u8,
    frames: u64,
    source: Arc<dyn Source>,
    /// Low bit is playing, bits 1..31 revise commands, high bits count restarts.
    /// One atomic snapshot
    /// prevents an old EOF acknowledgement from stopping a newer command.
    command: AtomicU64,
    restarted: AtomicU64,
    position: AtomicU64,
    finished: AtomicBool,
    /// Where the last `Seek` wants the cursor, and a count that tells
    /// `Playback::inject` a new one arrived. Kept apart from `command` because
    /// a seek changes neither the playing bit nor the restart count.
    seek_target: AtomicU64,
    seek_revision: AtomicU64,
    /// Where on the destination's own chain this player sums in, as
    /// [`api::Insertion::to_stored`]. Read by the mixer each cycle to decide
    /// which of the four tap points delivers this player's audio, and
    /// changeable in place through [`Player::command`] without disturbing
    /// position or the playing/paused state.
    insertion: AtomicU8,
}

impl fmt::Debug for Player {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Player")
            .field("path", &self.path)
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl Player {
    pub(crate) fn new(
        path: String,
        rate: u32,
        channels: u8,
        frames: u64,
        source: Arc<dyn Source>,
        insertion: api::Insertion,
    ) -> Result<Arc<Self>> {
        ensure!(rate != 0, "WAV sample rate is zero");
        ensure!(
            (1..=api::MAX_CHANNELS).contains(&usize::from(channels)),
            "unsupported player channel count"
        );
        Ok(Arc::new(Self {
            path,
            rate,
            channels,
            frames,
            source,
            command: AtomicU64::new(0),
            restarted: AtomicU64::new(0),
            position: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            seek_target: AtomicU64::new(0),
            seek_revision: AtomicU64::new(0),
            insertion: AtomicU8::new(insertion.take_player().to_stored() as u8),
        }))
    }

    pub(crate) fn command(&self, command: api::TakePlayerCommand) {
        use api::TakePlayerCommand::*;

        // A seek touches neither the playing bit nor the restart count, so it
        // is published on its own pair of atomics rather than through the
        // packed `command` word below, which leaves the word untouched if a
        // seek ever reaches it.
        if let Seek(frame) = command {
            let frame = frame.min(self.source.frames().unwrap_or(self.frames));
            self.seek_target.store(frame, Ordering::Release);
            self.seek_revision.fetch_add(1, Ordering::Release);
            return;
        }

        // Where playback sums in in-place: independent of the packed command
        // word, so it takes effect without touching position or the
        // playing/paused state.
        if let SetInsertion(insertion) = command {
            self.insertion
                .store(insertion.take_player().to_stored() as u8, Ordering::Release);
            return;
        }

        let _ = self
            .command
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                let revision = (old as u32).wrapping_add(2) & !1;
                let restart = old >> 32;
                Some(match command {
                    Play => (restart << 32) | u64::from(revision) | 1,
                    Stop | Unload => (restart << 32) | u64::from(revision),
                    Restart => (restart.wrapping_add(1) << 32) | u64::from(revision) | 1,
                    Seek(_) | SetInsertion(_) => old,
                })
            });
    }

    /// Where on the destination's own chain this player currently sums in.
    #[inline]
    pub(crate) fn insertion(&self) -> api::Insertion {
        api::Insertion::from_stored(i64::from(self.insertion.load(Ordering::Acquire)))
    }

    pub(crate) fn state(&self, rate: u32, revision: u64) -> api::TakePlayerState {
        api::TakePlayerState {
            path: self.path.clone(),
            rate: self.rate,
            channels: self.channels,
            frames: self.source.frames().unwrap_or(self.frames),
            position: self.position.load(Ordering::Acquire),
            playing: self.command.load(Ordering::Acquire) & 1 != 0,
            rate_mismatch: rate != 0 && rate != self.rate,
            insertion: self.insertion(),
            revision,
        }
    }

    pub(crate) fn attach(self: &Arc<Self>) -> Playback {
        let position = self.position.load(Ordering::Acquire);
        Playback {
            player: self.clone(),
            source: self.source.open(position),
            command: self.restarted.load(Ordering::Acquire) << 32,
            position,
            finished: self.finished.load(Ordering::Acquire),
            seek_seen: self.seek_revision.load(Ordering::Acquire),
            block: vec![0.0; crate::MAX_BLOCK_FRAMES * usize::from(self.channels)],
        }
    }
}

/// The source drops before the player handle, so the retirement worker cannot
/// release the backing samples while an audio-thread cursor still owns them.
pub(crate) struct Playback {
    source: Box<dyn Frames>,
    pub(crate) player: Arc<Player>,
    command: u64,
    position: u64,
    finished: bool,
    seek_seen: u64,
    block: Vec<f32>,
}

impl Playback {
    /// Command and seek bookkeeping, shared by every destination a take can
    /// play into. Runs whether or not there is anywhere to deliver this
    /// cycle -- a store not read now would otherwise resurface later as a
    /// state jump instead of the transition it actually was. Answers whether
    /// there is audio to read and deliver this cycle.
    fn advance(&mut self, rate: u32) -> bool {
        let command = self.player.command.load(Ordering::Acquire);
        if command != self.command {
            if command >> 32 != self.command >> 32 || (command & 1 != 0 && self.finished) {
                self.position = 0;
                self.finished = false;
                self.player.position.store(0, Ordering::Release);
                self.player.finished.store(false, Ordering::Release);
            }
            self.command = command;
            self.player
                .restarted
                .store(command >> 32, Ordering::Release);
        }
        // A seek is independent of the playing/restart command above: it
        // moves the cursor without itself starting, stopping, or restarting
        // playback. `self.source.read` below is what turns the new position
        // into a real seek on a streaming take's `Cursor`, the moment
        // playback is next injected -- see buffered.rs.
        let seek_revision = self.player.seek_revision.load(Ordering::Acquire);
        if seek_revision != self.seek_seen {
            self.seek_seen = seek_revision;
            self.position = self.player.seek_target.load(Ordering::Acquire);
            self.finished = false;
            self.player.position.store(self.position, Ordering::Release);
            self.player.finished.store(false, Ordering::Release);
        }
        command & 1 != 0 && rate == self.player.rate
    }

    /// Read one cycle from the source into `self.block`, advancing position
    /// and finished state. Only called once [`Playback::advance`] has said
    /// there is somewhere to deliver to. Returns the channel width read at
    /// and how many frames of it are valid.
    fn read(&mut self, duration: usize) -> (usize, usize) {
        let command = self.command;
        let channels = usize::from(self.player.channels);
        let count = duration.min(crate::MAX_BLOCK_FRAMES) * channels;
        let read = self.source.read(self.position, &mut self.block[..count]);
        let frames = read.frames.min(count / channels);
        self.position = self.position.saturating_add(frames as u64);
        self.player.position.store(self.position, Ordering::Release);
        self.finished = read.finished;
        self.player.finished.store(read.finished, Ordering::Release);
        if read.finished {
            let _ = self.player.command.compare_exchange(
                command,
                command & !1,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        (channels, frames)
    }

    /// Sum this cycle's audio into a bus's own scratch.
    pub(crate) fn inject_scratch(&mut self, out: &mut Scratch, rate: u32, duration: usize) {
        if !self.advance(rate) || out.len == 0 {
            return;
        }
        let (channels, frames) = self.read(duration);
        let delivery = api::ChannelMap::AUTO.resolve(channels, out.len);
        for d in 0..out.len {
            for s in (0..channels).filter(|&s| delivery.get(s, d)) {
                for (frame, sample) in out.channels[d].iter_mut().take(frames).enumerate() {
                    *sample += self.block[frame * channels + s];
                }
            }
        }
    }

    /// Sum this cycle's audio into an output port's own channels.
    pub(crate) fn inject_channels(&mut self, out: &mut [PortChannel], rate: u32, duration: usize) {
        if !self.advance(rate) || out.is_empty() {
            return;
        }
        let (channels, frames) = self.read(duration);
        let delivery = api::ChannelMap::AUTO.resolve(channels, out.len());
        for (d, dest) in out.iter_mut().enumerate().filter(|(_, c)| c.active) {
            for s in (0..channels).filter(|&s| delivery.get(s, d)) {
                for (frame, sample) in dest.buffer.iter_mut().take(frames).enumerate() {
                    *sample += self.block[frame * channels + s];
                }
            }
        }
    }
}
