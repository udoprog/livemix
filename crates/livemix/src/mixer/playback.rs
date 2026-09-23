//! Takes summed back into the mixer, where they were captured from.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use api::{ChannelMap, Insertion, TrackId, TrackTarget};

use crate::audio_math as math;
use crate::gain_smoother::GainSmoother;
use crate::shared::AtomicTrack;
use crate::tracks::{Consumer, EVENT_RING_BYTES, EventConsumer};

use super::buffers::{PortChannel, Scratch};
use super::events::{Event, Events};
use super::notes::{MIDI_1_0, Notes};

/// One track's playback, as the audio thread holds it.
pub(crate) struct Playback {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    control: Arc<AtomicTrack>,
    arrangement: Arc<AtomicU64>,
    ring: Option<Consumer>,
    events: Option<EventConsumer>,
    gain: GainSmoother,
    block: Scratch,
    ready: bool,
    width: usize,
    fold: api::Fold,
    interleaved: Vec<f32>,
    generation: u32,
    waiting: bool,
    played: u64,
    pending: Vec<u8>,
    taken: usize,
    out: Events,
    sounding: Notes,
}

impl Playback {
    /// **Whether this lane sums a block in this cycle.** `ready` alone is not
    /// the whole question: a lane keeps the block it last filled, and a lane
    /// re-fed from an audio strip to a MIDI one is the same lane with the same
    /// id, so the block outlives the signal it was read for.
    #[inline]
    fn sums(&self) -> bool {
        self.ready && self.audio
    }

    /// **Whether this lane has messages to push in this cycle.** The other half
    /// of [`Playback::sums`], and kept apart from `ready` because a lane doing
    /// both fills a block and a run of messages in the same pass: one answer
    /// for the two would let the sample half say the note half was empty.
    #[inline]
    fn sends(&self) -> bool {
        self.notes && (!self.out.is_empty() || self.out.has_dropped() || self.sounding.pending())
    }

    /// The block this track contributes, if it has one.
    #[inline]
    pub(crate) fn blocks(&self) -> Option<&Scratch> {
        self.sums().then_some(&self.block)
    }

    /// The ramp its fader is at across this block.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Sum this track's block into a materialized signal.
    pub(crate) fn inject_scratch(&self, out: &mut Scratch, scale: f32) {
        let to = out.len;

        self.fold(to, scale, |d, input, start, end| {
            let Some(out) = out.channels.get_mut(d) else {
                return;
            };

            let len = out.len().min(input.len());
            math::add_ramp(&mut out[..len], &input[..len], start, end);
        });
    }

    /// Sum this track's block into a port's channels.
    pub(crate) fn inject_channels(&self, out: &mut [PortChannel], scale: f32) {
        let to = out.len();

        self.fold(to, scale, |d, input, start, end| {
            let Some(out) = out.get_mut(d).filter(|c| c.active) else {
                return;
            };

            let len = out.buffer.len().min(input.len());
            math::add_ramp(&mut out.buffer[..len], &input[..len], start, end);
        });
    }

    /// **This cycle's messages**, for a lane playing back into a MIDI point.
    ///
    /// A lane's fader is not in this: a message has no level to scale, so a MIDI
    /// lane's gain says nothing and its mute is what decides whether it is heard
    /// - and a mute has to finish what it started rather than cutting mid-note,
    /// which is what [`Notes`] is for.
    ///
    /// **A muted lane still reads its ring and still comes due**, and only the
    /// sending is skipped. Nothing about a mute moves the arrangement, so
    /// nothing would otherwise tell the lane to start again from the playhead,
    /// and what it sat out would still be queued in front of what is due -
    /// every message of it past due, which is offset zero.
    fn poll_events(
        &mut self,
        playing: bool,
        moved: bool,
        duration: usize,
        position: u64,
        audible: bool,
    ) {
        self.out.begin();

        if moved {
            self.pending.clear();
            self.taken = 0;

            if let Some(ring) = self.events.as_mut() {
                ring.clear();
            }
        }

        if !audible && !self.sounding.is_empty() {
            self.sounding.queue_release();
        }

        if moved || !playing {
            if !self.sounding.is_empty() {
                self.sounding.queue_release();
            }

            return;
        }

        if self.taken > 0 && self.taken == self.pending.len() {
            self.pending.clear();
            self.taken = 0;
        }

        if let Some(ring) = self.events.as_mut() {
            let room = self.pending.capacity().saturating_sub(self.pending.len());
            ring.drain_bounded(&mut self.pending, room);
        }

        let until = position.saturating_add(duration as u64);

        let bytes = self.pending.get(self.taken..).unwrap_or_default();
        let mut records = crate::tracks::midi::records(bytes);
        let mut consumed = 0;

        while let Some(message) = records.next() {
            if message.frame >= until {
                break;
            }

            if audible {
                let offset = message
                    .frame
                    .saturating_sub(position)
                    .min(u64::from(u32::MAX)) as u32;

                let event = super::Event {
                    offset,
                    kind: message.kind,
                    data: message.data,
                };
                if event.data.len() > super::events::EVENT_BYTES {
                    // Waiting cannot make an oversized record fit. Count it
                    // once and let the records behind it progress.
                    self.out.discard(1);
                } else if !self.out.try_push(event) {
                    break;
                }
            }

            consumed = records.consumed();
        }

        self.taken = self.taken.saturating_add(consumed);
    }

    /// Push this lane's messages into a destination that carries them.
    pub(crate) fn inject_events(&mut self, out: &mut Events) {
        out.discard(self.out.take_dropped());
        self.sounding.flush(out);
        for event in self.out.iter() {
            self.sounding.forward(event, out);
        }
    }

    /// Walk this track's block against `to` destination channels.
    fn fold(&self, to: usize, scale: f32, mut write: impl FnMut(usize, &[f32], f32, f32)) {
        let Some(block) = self.blocks() else {
            return;
        };

        let (start, end) = self.ramp();

        if start == 0.0 && end == 0.0 {
            return;
        }

        let from = block.len;
        if from != to && self.fold == api::Fold::Refuse {
            return;
        }
        let delivery = self.channels.resolve(from, to);

        for d in 0..to {
            for s in (0..from).filter(|&s| delivery.get(s, d)) {
                let Some(input) = block.get(s) else {
                    continue;
                };

                write(d, input, start * scale, end * scale);
            }
        }
    }
}

/// Every track playing back, and where each of them injects.
#[derive(Default)]
pub(crate) struct Playbacks {
    tracks: Vec<Playback>,
    starved: u64,
    /// Note-offs a lane owes a destination it has stopped feeding, held until
    /// the cycle can deliver them.
    ///
    /// A lane queues releases inside [`Playback::poll_events`],
    /// which only runs while the lane still carries notes and is still in the
    /// set. Deleting it, pointing it at something that carries audio, or moving
    /// it to another bus all take that path away with the notes still down, and
    /// a note left on with nothing on screen holding it is the worst kind of
    /// stuck. This is `Processor::midi_pending` for lanes, and the target is
    /// carried with the notes for the same reason the port is there: they are
    /// owed to the destination that was told about them.
    owed: Vec<(TrackTarget, Notes)>,
    /// Pitches the piano roll is holding, one entry per lane being played by
    /// hand. See [`Audition`].
    auditions: Vec<Audition>,
}

/// **A pitch pressed in the piano roll, sounding where its lane plays back.**
///
/// Beside the lanes rather than on one, because an audition is not the take
/// being read back and does not answer to the same things: it sounds with the
/// transport stopped, it survives the arrangement moving under it, and a lane
/// with no take provisioned still has a destination to be heard at. Sharing
/// [`Playback::sounding`] would have made a press and a playhead argue over
/// what is down.
///
/// It reaches the destination through the same [`Notes`] as everything else
/// here, which is what makes a release that the destination could not take this
/// cycle a debt rather than a stuck note.
struct Audition {
    /// **The connection holding it.** A press belongs to the browser that made
    /// it rather than to the lane it was made on: two browsers open on the same
    /// lane hold their own pitches, and one of them going releases its own and
    /// leaves the other's sounding.
    owner: usize,
    track: TrackId,
    /// Where the strike went. Held rather than looked up again, because a
    /// release belongs to the destination that was told about the strike and
    /// the lane may have been pointed elsewhere since.
    target: TrackTarget,
    sounding: Notes,
    /// Whole MIDI 1.0 messages waiting for a cycle at `target`. A press is a
    /// gesture, so these are queued rather than folded: a trill is notes, not a
    /// final position.
    pending: Vec<[u8; 3]>,
}

impl Audition {
    /// Whether this is still worth keeping: something to say, or something
    /// still down to be finished.
    #[inline]
    fn live(&self) -> bool {
        !self.pending.is_empty() || !self.sounding.is_empty() || self.sounding.pending()
    }

    /// Hand what the press has queued to the destination, in the order
    /// [`Playback::inject_events`] uses: what is owed goes out in front of what
    /// is new, so a release the destination could not take last cycle is not
    /// overtaken by the strike that follows it.
    fn inject(&mut self, out: &mut Events) {
        self.sounding.flush(out);

        for data in self.pending.drain(..) {
            self.sounding.forward(
                Event {
                    offset: 0,
                    kind: MIDI_1_0,
                    data: &data,
                },
                out,
            );
        }
    }
}

impl Playbacks {
    /// Declare the complete set of tracks that could play.
    pub(crate) fn want(&mut self, wanted: impl IntoIterator<Item = WantedPlayback>) {
        let mut kept: Vec<Playback> = Vec::new();

        for want in wanted {
            let existing = self
                .tracks
                .iter()
                .position(|p| p.id == want.id)
                .map(|at| self.tracks.remove(at));

            let mut playback = match existing {
                Some(playback) => playback,
                None => {
                    let gain = GainSmoother::new(want.control.load().gain);

                    Playback {
                        id: want.id,
                        target: want.target,
                        insertion: want.insertion,
                        channels: want.channels,
                        audio: want.audio,
                        notes: want.notes,
                        control: want.control.clone(),
                        played: want.arrangement.load(Ordering::Relaxed),
                        waiting: true,
                        arrangement: want.arrangement.clone(),
                        ring: None,
                        events: None,
                        gain,
                        block: Scratch::preallocated(),
                        ready: false,
                        width: want.width,
                        fold: want.fold,
                        interleaved: Vec::with_capacity(
                            crate::MAX_BLOCK_FRAMES * api::MAX_CHANNELS,
                        ),
                        generation: 0,
                        pending: Vec::new(),
                        taken: 0,
                        out: Events::default(),
                        sounding: Notes::default(),
                    }
                }
            };

            // Where it was pointed and whether it carried notes are both about
            // to be overwritten, and either one moving strands whatever it is
            // holding: the release path is gone with the notes still down, and
            // what it owes is owed to where it was, not to where it is going.
            let walked_away = playback.target != want.target || (playback.notes && !want.notes);

            if walked_away && !playback.sounding.is_empty() {
                self.owed
                    .push((playback.target, core::mem::take(&mut playback.sounding)));
            }

            playback.target = want.target;
            playback.insertion = want.insertion;
            playback.channels = want.channels;
            playback.audio = want.audio;
            playback.notes = want.notes;
            playback.control = want.control;

            if want.notes && playback.pending.capacity() < EVENT_RING_BYTES {
                playback
                    .pending
                    .reserve_exact(EVENT_RING_BYTES - playback.pending.len());
            }

            playback.arrangement = want.arrangement;
            playback.width = want.width;
            playback.fold = want.fold;

            if let Some(ring) = want.ring {
                playback.ring = Some(ring);
            }

            if let Some(events) = want.events {
                playback.events = Some(events);
            }

            kept.push(playback);
        }

        for gone in self.tracks.drain(..) {
            if gone.sounding.is_empty() {
                continue;
            }

            self.owed.push((gone.target, gone.sounding));
        }

        self.tracks = kept;

        // **A press does not follow its lane.** A lane repointed, stopped from
        // taking messages, or deleted while a pitch is held owes that pitch to
        // where it was struck -- the same debt a lane's own notes take, for the
        // same reason. What is not done is restriking it at the new
        // destination: the hand is holding a key, not asking for whatever the
        // feed becomes next.
        let Playbacks {
            tracks,
            owed,
            auditions,
            ..
        } = self;

        auditions.retain_mut(|audition| {
            let now = tracks
                .iter()
                .find(|p| p.id == audition.track && p.notes)
                .map(|p| p.target);

            if now == Some(audition.target) {
                return true;
            }

            if !audition.sounding.is_empty() {
                owed.push((audition.target, core::mem::take(&mut audition.sounding)));
            }

            false
        });
    }

    /// **Play one pitch where a lane plays back, or release one.** A velocity
    /// of zero is the release of the note it names, as it is on the wire.
    ///
    /// **The destination is read here rather than carried in.** A press and its
    /// release have to reach the same place, and what the editor knew about the
    /// feed is already old by the time the release crosses; so a strike takes
    /// the lane's destination as it stands now, and the release follows the
    /// strike. Only a strike opens an audition -- a release with nothing
    /// holding it is a release of nothing -- and only a lane whose destination
    /// takes messages has anywhere to be heard.
    pub(crate) fn audition(&mut self, owner: usize, track: TrackId, note: u8, velocity: u8) {
        let note = note & 0x7f;

        let data = match velocity {
            0 => [0x80, note, 0],
            velocity => [0x90, note, velocity.min(127)],
        };

        let at = match self
            .auditions
            .iter()
            .position(|a| a.owner == owner && a.track == track)
        {
            Some(at) => at,
            None => {
                if velocity == 0 {
                    return;
                }

                let Some(playback) = self.tracks.iter().find(|p| p.id == track && p.notes) else {
                    return;
                };

                self.auditions.push(Audition {
                    owner,
                    track,
                    target: playback.target,
                    sounding: Notes::default(),
                    pending: Vec::new(),
                });

                self.auditions.len() - 1
            }
        };

        self.auditions[at].pending.push(data);
    }

    /// **Let go of every pitch one connection is holding**, because the
    /// connection is gone.
    ///
    /// A browser closed, reloaded or dropped by the network while a key is down
    /// never sends the release, and nothing else here answers that: `want` lets
    /// go of a press whose *lane* moved out from under it, which a lost browser
    /// does not do. So the pitch stayed down until the lane next changed, which
    /// on a desk left alone is never.
    ///
    /// What is still sounding becomes debt at the destination that was told
    /// about the strike, exactly as a repointed lane's does, so a release the
    /// destination cannot take this cycle is owed rather than lost. What was
    /// only pending goes with the entry: a strike no cycle has played has
    /// nothing to release.
    pub(crate) fn release_auditions(&mut self, owner: usize) {
        let Playbacks {
            owed, auditions, ..
        } = self;

        auditions.retain_mut(|audition| {
            if audition.owner != owner {
                return true;
            }

            if !audition.sounding.is_empty() {
                owed.push((audition.target, core::mem::take(&mut audition.sounding)));
            }

            false
        });
    }

    /// Read every control cell, take this cycle's block from each ring, and
    /// advance the faders.
    pub(crate) fn poll(
        &mut self,
        playing: bool,
        generation: u32,
        duration: usize,
        cycle_nanos: u64,
        alpha: f32,
        position: u64,
    ) {
        self.starved = 0;

        let soloing = self.tracks.iter().any(|t| t.control.load().soloed);

        for track in &mut self.tracks {
            let state = track.control.load();

            let audible = !state.muted && (!soloing || state.soloed);

            track
                .gain
                .set_target(if audible { state.gain } else { 0.0 });

            track.gain.advance_with_default_alpha(cycle_nanos, alpha);
            track.ready = false;

            let arrangement = track.arrangement.load(Ordering::Relaxed);
            let moved = track.generation != generation || track.played != arrangement;

            track.generation = generation;
            track.played = arrangement;

            if track.notes {
                track.poll_events(playing, moved, duration, position, audible);
            }

            if !track.audio {
                continue;
            }

            let Some(ring) = track.ring.as_mut() else {
                continue;
            };

            if moved {
                track.waiting = true;
                ring.clear();
                continue;
            }

            if !playing {
                continue;
            }

            let width = track.width.clamp(1, api::MAX_CHANNELS);
            let wanted = duration * width;

            track.interleaved.resize(wanted, 0.0);

            if !ring.read(&mut track.interleaved[..wanted]) {
                if !track.waiting {
                    self.starved = self.starved.saturating_add(1);
                }

                continue;
            }

            track.waiting = false;

            track.block.begin_overwrite(width, duration);

            for channel in 0..width {
                let Some(out) = track.block.channels.get_mut(channel) else {
                    continue;
                };

                for (frame, d) in out.iter_mut().take(duration).enumerate() {
                    *d = track.interleaved[frame * width + channel];
                }
            }

            track.ready = true;
        }
    }

    /// Blocks that were not ready this cycle, so a track played silence.
    #[inline]
    pub(crate) fn starved(&self) -> u64 {
        self.starved
    }

    /// Every track injecting into `target` at `at`. See [`Playback::sums`] for
    /// why a lane's readiness is not the whole of the question.
    #[inline]
    pub(crate) fn at(&self, target: TrackTarget, at: Insertion) -> impl Iterator<Item = &Playback> {
        self.tracks.iter().filter(move |p| {
            p.sums() && p.target == target && p.insertion.tap_index() == at.tap_index()
        })
    }

    /// Whether anything is injecting into `target` at `at` this cycle.
    #[inline]
    pub(crate) fn injects(&self, target: TrackTarget, at: Insertion) -> bool {
        self.tracks
            .iter()
            .any(|p| p.sums() && p.target == target && p.insertion.tap_index() == at.tap_index())
    }

    /// Whether anything is playing into `target` at all, wherever on it.
    #[inline]
    pub(crate) fn plays_into(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.sums() && p.target == target)
    }

    /// Whether any lane is *pointed* at `target`, whether or not it has audio to
    /// play this cycle.
    #[inline]
    pub(crate) fn points_at(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.target == target)
    }

    /// Whether any lane carrying samples is pointed at `target`. Like
    /// [`Playbacks::points_at`], this asks where a lane aims rather than
    /// whether it has anything to play, so what it answers does not flicker
    /// cycle to cycle.
    #[inline]
    pub(crate) fn points_audio_at(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.audio && p.target == target)
    }

    /// The same for a lane carrying messages. A lane carrying both answers
    /// yes to this and to [`Playbacks::points_audio_at`], which is what puts
    /// its bus in front of both passes.
    #[inline]
    pub(crate) fn points_events_at(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.notes && p.target == target)
    }

    /// Sum every track playing into a port at one point.
    pub(crate) fn play_channels(
        &self,
        track: TrackTarget,
        channels: &mut [PortChannel],
        at: Insertion,
        scale: f32,
    ) {
        for playback in self.at(track, at) {
            playback.inject_channels(channels, scale);
        }
    }

    /// **Push every MIDI lane feeding `target` into what it carries**, wherever
    /// on the strip the lane says it feeds. The tap point tells two audio
    /// injections apart because a fader stands between them; nothing stands
    /// between two points of a MIDI strip. See `Captures::capture_events`, which
    /// is the same argument on the way in.
    pub(crate) fn play_events(&mut self, target: TrackTarget, out: &mut Events) {
        // Retired lanes finish before a replacement can restrike the same
        // pitch. Retain debt until the destination actually admits its offs.
        self.owed.retain_mut(|(owed, notes)| {
            if *owed == target {
                notes.release(out);
            }
            !notes.is_empty()
        });

        for playback in self
            .tracks
            .iter_mut()
            .filter(|p| p.sends() && p.target == target)
        {
            playback.inject_events(out);
        }

        // A press is put in after the lanes, so that a pitch played by hand
        // lands over what the take is already saying rather than under it.
        // Emptied entries are reaped here because this is where one is finished
        // with: a release delivered leaves nothing else to hold on to.
        self.auditions.retain_mut(|audition| {
            if audition.target == target {
                audition.inject(out);
            }

            audition.live()
        });
    }

    /// Whether any MIDI lane has something to play into `target` this cycle.
    #[inline]
    pub(crate) fn plays_events_into(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.sends() && p.target == target)
            || self.owed.iter().any(|(owed, _)| *owed == target)
            || self
                .auditions
                .iter()
                .any(|a| a.target == target && a.live())
    }

    /// Sum every track playing into the bus at one point.
    pub(crate) fn play_at(&self, track: TrackTarget, scratch: &mut Scratch, at: Insertion) {
        for playback in self.at(track, at) {
            playback.inject_scratch(scratch, 1.0);
        }
    }
}

/// One track's playback, as the control plane declares it.
pub(crate) struct WantedPlayback {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) arrangement: Arc<AtomicU64>,
    pub(crate) width: usize,
    pub(crate) fold: api::Fold,
    pub(crate) ring: Option<Consumer>,
    pub(crate) events: Option<EventConsumer>,
}
