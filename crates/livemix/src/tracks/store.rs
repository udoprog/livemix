//! The disk side of recording: rings in, files out, and back again.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result};
use api::{MAX_CHANNELS, SnippetId, TrackId};
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::shared::Shared;

use super::Formats;
use super::file::{self, PeakWriter};
use super::{Consumer, Files, Producer};

/// How often the rings are drained and topped up.
const INTERVAL: Duration = Duration::from_millis(250);

/// How much of a playback ring is kept full, in seconds.
const READAHEAD: f32 = 0.75;

/// One take being written.
struct Recording {
    recording_id: api::RecordingId,
    snippet_id: SnippetId,
    stem: String,
    writer: file::Writer,
    peaks: PeakWriter,
    frames: u64,
    published: usize,
    published_bucket: u32,
    at: u64,
    generation: u32,
}

/// One track's disk state.
struct Lane {
    formats: Formats,
    capture: Option<Consumer>,
    playback: Option<Producer>,
    recording: Option<Recording>,
    generation: u32,
    played: u64,
    read_to: u64,
    /// **The file most recently read, kept open across ticks**, keyed by name
    /// rather than by take: a crossfade reads two files in one tick, and a cache
    /// of one keyed by the take would have each evict the other every time.
    readers: HashMap<String, file::Reader>,
}

/// The disk side of every track.
pub(crate) struct Store {
    shared: Shared,
    interval: Interval,
    lanes: HashMap<TrackId, Lane>,
    scratch: Scratchpad,
}

/// The buffers a pass reuses.
#[derive(Default)]
struct Scratchpad {
    samples: Vec<f32>,
    /// One part, read on its own before it is laid over the lane. Kept here for
    /// the reason everything else is: a crossfade would otherwise allocate one
    /// of these per part per tick.
    faded: Vec<f32>,
    planar: [Vec<f32>; MAX_CHANNELS],
    folding: Vec<f32>,
    plan: HashMap<TrackId, LanePlan>,
}

impl Store {
    pub(crate) fn new(shared: Shared) -> Self {
        let mut interval = time::interval(INTERVAL);
        // Behind is behind: catching up by bursting would drain the same rings
        // several times in a row, which is work rather than progress.
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

        Self {
            shared,
            interval,
            lanes: HashMap::new(),
            scratch: Scratchpad::default(),
        }
    }

    /// Wait for the next tick.
    pub(crate) async fn tick(&mut self) {
        self.interval.tick().await;
    }

    /// Move audio between the rings and the disk.
    pub(crate) async fn work(&mut self) -> Result<()> {
        let files = self.shared.shared().track_files();

        if files.is_unset() {
            // Nowhere to write. Said once at startup rather than every quarter
            // second; here it is simply nothing to do.
            return Ok(());
        }

        // Claiming rings and dropping dead lanes touches only shared state, so
        // it stays on this side; everything below it opens files.
        self.sync_lanes();

        self.offload("track-io", move |shared, lanes, scratch| {
            capture(shared, &files, lanes, scratch)?;
            play(shared, &files, lanes, scratch)
        })
        .await
    }

    /// Start a take on every armed lane, at the playhead.
    pub(crate) async fn begin(&mut self) -> Result<()> {
        let files = self.shared.shared().track_files();

        if files.is_unset() {
            tracing::warn!("Nowhere to write recordings; nothing was captured");
            return Ok(());
        }

        self.sync_lanes();

        self.offload("track-begin", move |shared, lanes, _| {
            begin(shared, &files, lanes)
        })
        .await
    }

    /// Finish every take in progress, writing what is left in the rings.
    pub(crate) async fn finish_all(&mut self) -> Result<()> {
        let files = self.shared.shared().track_files();

        self.offload("track-finish", move |shared, lanes, scratch| {
            // Drained one last time first: the audio thread stopped a moment
            // ago, and what it left in the rings is the tail of the take.
            if !files.is_unset() {
                capture(shared, &files, lanes, scratch)?;
            }

            let state = shared.shared();

            for lane in lanes.values_mut() {
                if let Some(recording) = lane.recording.take() {
                    finish_take(&state, &files, recording);
                }
            }

            Ok(())
        })
        .await
    }

    /// Set aside recordings nothing names any more; see [`reap`]. `pass` is
    /// which of the two callers this is, which is written into the note beside
    /// every take the pass collects.
    pub(crate) async fn reap(&self, pass: api::RetiredPass) -> Result<()> {
        let shared = self.shared.clone();
        blocking::spawn("track-reap", move || reap(&shared, pass)).await?
    }

    /// Run `f` over the lanes on a blocking thread, and take them back.
    async fn offload<F>(&mut self, name: &'static str, f: F) -> Result<()>
    where
        F: FnOnce(&Shared, &mut HashMap<TrackId, Lane>, &mut Scratchpad) -> Result<()>
            + Send
            + 'static,
    {
        let shared = self.shared.clone();
        let mut lanes = std::mem::take(&mut self.lanes);
        let mut scratch = std::mem::take(&mut self.scratch);

        let (lanes, scratch, result) = blocking::spawn(name, move || {
            let result = f(&shared, &mut lanes, &mut scratch);
            (lanes, scratch, result)
        })
        .await?;

        self.lanes = lanes;
        self.scratch = scratch;
        result
    }

    /// Pick up rings for tracks that have them, and drop lanes that are gone.
    fn sync_lanes(&mut self) {
        let state = self.shared.shared();
        let exchange = self.shared.exchange();
        let files = state.track_files();

        let live: HashSet<TrackId> = state.tracks().lock().keys().copied().collect();

        // A lane whose track has gone takes its take with it, finalized rather
        // than abandoned: what reached the disk is a recording, and the row that
        // named it is what went away.
        self.lanes.retain(|id, lane| {
            if live.contains(id) {
                return true;
            }

            if let Some(recording) = lane.recording.take() {
                finish_take(&state, &files, recording);
            }

            false
        });

        for &track_id in &live {
            let Some(formats) = exchange.formats(track_id) else {
                continue;
            };

            // A lane built for a different width or rate is not this track's any
            // more: the rings were remade, and holding the old ends would be
            // draining a buffer nothing writes to.
            if self
                .lanes
                .get(&track_id)
                .is_some_and(|l| l.formats != formats)
                && let Some(mut old) = self.lanes.remove(&track_id)
                && let Some(recording) = old.recording.take()
            {
                finish_take(&state, &files, recording);
            }

            let lane = self.lanes.entry(track_id).or_insert_with(|| Lane {
                formats,
                capture: None,
                playback: None,
                recording: None,
                generation: 0,
                // Zero rather than what the lane currently says, so a lane seen
                // for the first time reads from the playhead: its ring has
                // nothing in it, and `read_to` is about to be set from the
                // transport by the very comparison this feeds.
                played: 0,
                read_to: 0,
                readers: HashMap::new(),
            });

            if lane.capture.is_none() || lane.playback.is_none() {
                let (capture, playback) = exchange.claim_disk(track_id);
                lane.capture = lane.capture.take().or(capture);
                lane.playback = lane.playback.take().or(playback);
            }
        }
    }
}

/// Drain every capture ring into the take it belongs to.
fn capture(
    shared: &Shared,
    files: &Files,
    lanes: &mut HashMap<TrackId, Lane>,
    scratch: &mut Scratchpad,
) -> Result<()> {
    let state = shared.shared();
    let transport = state.transport().load();

    // A take ends when the tape stops, and it ends *after* whatever is still in
    // the ring has been written: the audio thread stopped producing a moment
    // before this ran, and abandoning what it left would clip the last quarter
    // second off every take.
    let rolling = transport.captures();

    let started = file::now_millis();

    // Which lanes are armed *now*, read out whole and the lock let go before any
    // file is touched. It is what decides both edges below: a lane that has
    // become armed opens a take, and one that has stopped being armed closes the
    // one it had.
    let armed: HashSet<TrackId> = {
        let tracks = state.tracks().lock();

        tracks
            .values()
            .filter(|t| t.state.armed)
            .map(|t| t.id)
            .collect()
    };

    for (&track_id, lane) in lanes.iter_mut() {
        // **A take is one armed stretch, and it covers the whole of it.**
        //
        // Two rules, and they are easy to mistake for one another:
        //
        // - Recording with a lane *disarmed* lays down no take at all; arming it
        //   part-way through opens one where the arm happened, and disarming and
        //   arming again opens a second. That is what a punch is.
        // - A lane that *is* armed has a take covering every frame from where it
        //   began to where the playhead is — including the frames the audio
        //   thread had nothing to give it. A strip that is not being fed is not
        //   walked at all, so it delivers no blocks, not even silent ones; a
        //   take that only counted what arrived would stay at nothing while the
        //   tape rolled, and anything captured later would land at the start of
        //   the file rather than where it was played.
        //
        // So: no take while disarmed, and silence for the gaps while armed.
        let capturing = rolling && armed.contains(&track_id);

        // Destructured, so that "is there audio to move" and "is there a take to
        // finish" are two separate borrows and therefore two separate questions.
        // They were one — a lane with no ring was skipped whole — which is a
        // lane that could never stop recording.
        let Lane {
            capture,
            recording,
            formats,
            ..
        } = lane;

        let width = usize::from(formats.capture.channels.max(1));
        let available = capture.as_ref().map_or(0, |ring| ring.available());

        // **A seek ends the take, exactly as disarming does.** A take covers one
        // contiguous stretch of the transport, and the playhead has just stopped
        // being contiguous; see `Recording::generation`. Read here and used in
        // three places below — the gap is not filled, nothing new is opened this
        // pass, and the take is closed at the foot of it — so what is still in
        // the ring is written into the take it was captured for, and the pass
        // after this one opens another at the new playhead.
        let seeked = recording
            .as_ref()
            .is_some_and(|take| take.generation != transport.generation);

        // A lane armed with no take yet: the press of record made takes for
        // everything armed then, so this is a lane armed *during* a pass — a
        // punch-in. It opens a take anchored where its audio starts rather than
        // where the pass did, which is `available` frames back: whatever is
        // already in the ring covers the frames up to now.
        if capturing && recording.is_none() {
            let at = transport
                .position
                .saturating_sub((available / width) as u64);

            *recording = start_take(
                &state,
                files,
                track_id,
                at,
                started,
                formats.capture,
                transport.generation,
            );
        }

        // Audio belonging to nothing — the tail of a take already closed below.
        // Dropped rather than written into the next take that starts.
        let Some(take) = recording.as_mut() else {
            if available > 0
                && let Some(ring) = capture.as_mut()
            {
                scratch.samples.resize(available, 0.0);
                ring.drain(&mut scratch.samples);
            }

            continue;
        };

        let arriving = if available > 0
            && let Some(ring) = capture.as_mut()
        {
            scratch.samples.resize(available, 0.0);
            let taken = ring.drain(&mut scratch.samples);
            (taken / width) as u64
        } else {
            scratch.samples.clear();
            0
        };

        // **Silence for everything the take missed.**
        //
        // Sized so that what arrived ends where the playhead is: the audio
        // covers the frames up to now, so the gap is everything before that this
        // take has not accounted for. Written *before* it, for the same reason.
        //
        // This is also what a dropped block becomes when the disk cannot keep
        // up — a hole of the right length rather than a take that shortens,
        // which is the honest way to lose audio: everything after the hole stays
        // where it was played.
        //
        // Only while capturing, and only while the playhead is still where this
        // take was measured from: a take the transport has seeked out from under
        // is finished below at the length it reached, and the distance the
        // playhead jumped is not silence anybody recorded.
        if capturing && !seeked {
            let elapsed = transport.position.saturating_sub(take.at);
            let want = elapsed.saturating_sub(arriving);

            if want > take.frames {
                let mut gap = want - take.frames;

                // In blocks rather than a frame at a time, because a gap is as
                // long as a strip was quiet for. The peaks are fed the same
                // silence, or the waveform would draw the take shorter than it
                // plays.
                const BLOCK: u64 = 4096;

                let silence = vec![0.0f32; BLOCK as usize * width];
                take.frames += gap;

                while gap > 0 {
                    let frames = BLOCK.min(gap);
                    let len = frames as usize * width;

                    for &sample in &silence[..len] {
                        take.writer.write_sample(sample)?;
                    }

                    take.peaks.push(&silence[..len]);
                    gap -= frames;
                }
            }
        }

        let block = &scratch.samples[..(arriving as usize) * width];

        for &sample in block {
            take.writer.write_sample(sample)?;
        }

        take.peaks.push(block);
        take.frames += arriving;

        // Checkpointed on the same clock the database uses, and for the same
        // reason: `flush` patches the header, so what is on the disk stays
        // readable to here whatever happens next.
        take.writer.flush()?;

        // The waveform is published as a run of *appends*, into shared state
        // rather than into the file beside the recording.
        //
        // The file is written once, when the take finishes. Rewriting it every
        // tick was quadratic in the length of the take — a ten-minute take would
        // have been writing a megabyte four times a second by the end of it —
        // and it bought nothing: a summary is rebuildable from the audio, so a
        // crash mid-take loses only work, not a recording.
        let (bucket, channels) = take.peaks.shape();

        if bucket != take.published_bucket {
            take.published_bucket = bucket;
            take.published = 0;
        }

        let closed = take.peaks.closed();

        if closed > take.published {
            let (min, max) = take.peaks.since(take.published);

            state.extend_peaks(take.snippet_id, bucket, channels, min, max);
            take.published = closed;
        }

        state.extend_take(take.recording_id, take.snippet_id, take.frames, true);

        // A take ends when the lane stops capturing — the tape stopping, or the
        // lane being disarmed under it, which are the same fact from two
        // directions. Ended *after* whatever was still in the ring has been
        // written above: the audio thread stopped producing a moment before this
        // ran, and abandoning what it left would clip the last quarter second
        // off every take.
        //
        // Disarming ends it rather than pausing it, which is what makes arming
        // again a second take rather than a continuation of the first. A seek is
        // the same answer for the same reason, one step along: the take stops
        // here and the next pass opens another where the playhead now is.
        if (!capturing || seeked)
            && let Some(recording) = lane.recording.take()
        {
            finish_take(&state, files, recording);
        }
    }

    Ok(())
}

/// Close a take: write its audio, write its summary, and say it has stopped
/// growing.
fn finish_take(state: &crate::shared::SharedState<'_>, files: &Files, recording: Recording) {
    let Recording {
        recording_id,
        snippet_id,
        stem,
        writer,
        peaks,
        frames,
        ..
    } = recording;

    // Consuming, and it closes whatever bucket was in progress: a take that
    // stopped mid-bucket keeps its last column, which the live path deliberately
    // does not publish.
    let peaks = peaks.finish();

    if let Err(error) = writer.finalize() {
        tracing::error!(stem, ?error, "Could not finish a take");
    }

    if let Err(error) = file::store_peaks(files.storage(), files.directory(), &stem, &peaks) {
        // Not fatal, and not much lost: a summary that is not there is rebuilt
        // by reading the recording, which is the same answer a summary that will
        // not decode gets.
        tracing::warn!(stem, ?error, "Could not store the waveform summary");
    }

    state.extend_take(recording_id, snippet_id, frames, false);
    state.forget_live_peaks(snippet_id);
}

/// Start a take on every armed lane.
fn begin(shared: &Shared, files: &Files, lanes: &mut HashMap<TrackId, Lane>) -> Result<()> {
    let state = shared.shared();
    let transport = state.transport().load();

    // Read once for the whole pass, so every take one press of record starts is
    // stamped with the same instant and begins at the same frame.
    let started = file::now_millis();
    let at = transport.position;

    let armed: Vec<(TrackId, super::Format)> = {
        let tracks = state.tracks().lock();

        tracks
            .values()
            .filter(|t| t.state.armed)
            .filter_map(|t| {
                // The *capture* format: a take is what arrived at the tap, and
                // where the lane is heard has nothing to say about it.
                let formats = shared.exchange().formats(t.id)?;
                Some((t.id, formats.capture))
            })
            .collect()
    };

    for (track_id, format) in armed {
        let Some(lane) = lanes.get_mut(&track_id) else {
            continue;
        };

        if lane.recording.is_some() {
            continue;
        }

        lane.recording = start_take(
            &state,
            files,
            track_id,
            at,
            started,
            format,
            transport.generation,
        );
    }

    Ok(())
}

/// Open a take on one lane, at `at` on the transport.
fn start_take(
    state: &crate::shared::SharedState<'_>,
    files: &Files,
    track_id: TrackId,
    at: u64,
    started: u64,
    // The *capture* format, as one value: a take is what arrived at the tap, and
    // the two halves of that are never asked apart.
    format: super::Format,
    generation: u32,
) -> Option<Recording> {
    let super::Format { rate, channels } = format;

    // Created before it is named, because the name is built from the identifier
    // and the identifier is the server's to give. Both rows at once: a recording
    // exists to be played, and a take being written has to have somewhere to
    // write; see `SharedState::begin_recording`.
    let (recording_id, snippet_id) =
        state.begin_recording(track_id, at, rate, channels, started)?;

    // Named after the *recording*, which is what the file is. A take is a
    // stretch of one and there may be several, so naming it after a take would
    // be naming a file after one of the things that plays it.
    let stem = file::stem(started, recording_id);
    let path = file::wav_path(files.directory(), &stem);

    let writer = match file::create(files.storage(), &path, rate, channels) {
        Ok(writer) => writer,
        Err(error) => {
            // Reported and dropped rather than fatal: a full disk stops the
            // recording, not the mixer.
            tracing::error!(?path, ?error, "Could not start a take");
            state.remove_snippet(snippet_id);
            state.remove_recording(recording_id);
            return None;
        }
    };

    state.name_recording(recording_id, file::wav_name(&stem));

    Some(Recording {
        recording_id,
        snippet_id,
        stem,
        writer,
        peaks: PeakWriter::new(channels),
        published_bucket: file::PEAK_BUCKET,
        frames: 0,
        published: 0,
        at,
        generation,
    })
}

/// What one lane needs read this tick, copied out from under the tracks lock.
#[derive(Default)]
struct LanePlan {
    arrangement: u64,
    fold: api::Fold,
    takes: Vec<TakePlan>,
}

/// One take, as the reader needs it: where it sits, what it plays, and what to
/// open.
/// **One stretch of one recording to render**, which is one part of one take.
///
/// A take of one part is one of these, which is what nearly every take is. A
/// crossfade is two that overlap on the transport, and the pair carry the fade
/// between them: `fade_in` on the later, `fade_out` on the earlier, each the
/// length of the overlap. See `shared::Part`.
struct TakePlan {
    id: SnippetId,
    file: String,
    /// Where this part begins on the transport: the take's own start plus where
    /// the part sits inside it.
    at: u64,
    offset: u64,
    len: u64,
    rate: u32,
    channels: u8,
    format: api::SampleFormat,
    ord: u32,
    /// How many frames the level takes to arrive at this part's head and to
    /// leave at its tail, and the shape it travels by. Zero is no fade, which is
    /// every take nobody has faded.
    fade_in: u64,
    fade_out: u64,
    shape_in: api::FadeShape,
    shape_out: api::FadeShape,
}

impl TakePlan {
    /// **What one frame of this part is worth**, `at` frames from its start.
    /// One for a part with no fades, which is the ordinary take and the path
    /// that must stay cheap.
    fn level(&self, at: u64) -> f32 {
        let mut level = 1.0;

        if self.fade_in > 0 && at < self.fade_in {
            level *= self.shape_in.level(at as f32 / self.fade_in as f32);
        }

        // Where the tail fade begins, which is nothing to do with the head one:
        // a part shorter than both fades is faded by both, and the two multiply.
        let tail = self.len.saturating_sub(self.fade_out);

        if self.fade_out > 0 && at >= tail {
            level *= self
                .shape_out
                .opposite((at - tail) as f32 / self.fade_out as f32);
        }

        level
    }
}

/// Top every playback ring up from wherever the playhead is.
fn play(
    shared: &Shared,
    files: &Files,
    lanes: &mut HashMap<TrackId, Lane>,
    scratch: &mut Scratchpad,
) -> Result<()> {
    let state = shared.shared();
    let transport = state.transport().load();

    // Read the model whole, then let go of it. **Nothing below this may hold the
    // tracks lock**: the audio thread takes it on its control-plane pass
    // (`refresh_tracks`), which runs on the same thread as the process callback
    // and between two of them. A file read held across it would be a stalled
    // disk turning into a late cycle — which is the one thing recording is not
    // allowed to cost, and the whole reason the ring is here.
    //
    // The takes are copied rather than borrowed for that reason. It is a handful
    // of small values and a filename per take four times a second, against the
    // audio read it is guarding.
    // A lane that has gone keeps neither its entry nor the storage under it.
    scratch.plan.retain(|id, _| lanes.contains_key(id));

    // What every recording is, read once for the whole pass. A take names one
    // rather than carrying its file, so this is where the two are put back
    // together — and it is read out from under its own lock before the tracks
    // lock is taken, because nothing on this side may hold either across a read.
    let recordings: HashMap<api::RecordingId, (String, u32, u8, api::SampleFormat)> = state
        .recordings()
        .lock()
        .values()
        .map(|r| (r.id, (r.file.clone(), r.rate, r.channels, r.format)))
        .collect();

    {
        let tracks = state.tracks().lock();

        for track in tracks.values() {
            if !lanes.contains_key(&track.id) {
                continue;
            }

            // Refilled rather than rebuilt, so the run of takes keeps its
            // storage from tick to tick. The one thing still allocated per take
            // is its filename, which is a short string against the audio read it
            // is about to name.
            let entry = scratch.plan.entry(track.id).or_default();

            entry.arrangement = track.arrangement.load(Ordering::Relaxed);
            entry.fold = track.fold;
            entry.takes.clear();

            entry.takes.extend(
                track
                    .snippets
                    .values()
                    // A take still being written has nothing to play back yet.
                    // Filtered here so the walk below is only over takes that
                    // can actually be read.
                    //
                    // **A silenced take is filtered in the same breath**, and
                    // that is what muting one *is*: the file is not read at
                    // all, where a muted lane is a fader pulled to nothing. It
                    // is the same question — whether this take is part of what
                    // the lane plays — so it is answered in the same place, and
                    // it is why `arrangement_of` hashes it.
                    .filter(|s| !s.recording && !s.muted)
                    // A take whose recording this build has never heard of plays
                    // nothing, which is what an absent row has to mean: the
                    // alternative is a take pointed at a file nobody can name.
                    // **A part at a time**, since that is what is read: a take
                    // of one part is one of these and a crossfade is two that
                    // overlap. The fade between two of them is the overlap, so
                    // it is worked out here rather than stored; see
                    // `shared::Part`.
                    .flat_map(|s| {
                        let parts = &s.parts;
                        let recordings = &recordings;

                        parts.iter().enumerate().filter_map(move |(at, part)| {
                            let (file, rate, channels, format) =
                                recordings.get(&part.recording_id)?;

                            // How far this part reaches back over the one before
                            // it, and forward over the one after: that overlap
                            // *is* the crossfade.
                            let over_before = at
                                .checked_sub(1)
                                .and_then(|before| parts.get(before))
                                .map(|before| before.end().saturating_sub(part.start))
                                .unwrap_or(0);

                            let over_after = parts
                                .get(at + 1)
                                .map(|after| part.end().saturating_sub(after.start))
                                .unwrap_or(0);

                            // A crossing's shape belongs to the part being
                            // crossed *into*, and the other side is its mirror.
                            let shape_out = match parts.get(at + 1) {
                                Some(after) if over_after > 0 => after.shape,
                                _ => part.shape,
                            };

                            Some(TakePlan {
                                id: s.id,
                                file: file.clone(),
                                at: s.at.saturating_add(part.start),
                                offset: part.offset,
                                len: part.len,
                                rate: *rate,
                                channels: *channels,
                                format: *format,
                                ord: s.ord,
                                // **The overlap wins where there is one.** A
                                // part with a neighbour takes its fade from the
                                // overlap and its own stored length is not
                                // consulted -- taking the longer of the two
                                // would let a fade left over from before the
                                // parts were moved outlast the crossing it was
                                // made for.
                                fade_in: match over_before {
                                    0 => part.fade_in,
                                    over => over,
                                }
                                .min(part.len),
                                fade_out: match over_after {
                                    0 => part.fade_out,
                                    over => over,
                                }
                                .min(part.len),
                                shape_in: part.shape,
                                shape_out,
                            })
                        })
                    }),
            );

            // **Where takes overlap, the top of the stack is the one heard.**
            //
            // The walk below writes each take over whatever is already there, so
            // the order it runs in is the stacking order. `ord` rather than
            // anything derived from where they sit, since which of two overlapping
            // takes you want is a decision; see `SharedState::reorder_snippet`.
            // Ties fall back to position and then identity.
            entry.takes.sort_by_key(|s| (s.ord, s.at, s.id));
        }
    }

    // Taken apart so the plan and the buffers are borrowed separately: the walk
    // below reads one while it writes the others.
    let Scratchpad {
        samples,
        faded,
        planar,
        folding,
        plan,
        ..
    } = scratch;

    for (&track_id, lane) in lanes.iter_mut() {
        let Some(ring) = lane.playback.as_mut() else {
            continue;
        };

        let Some(track) = plan.get(&track_id) else {
            continue;
        };

        let channels = usize::from(lane.formats.playback.channels.max(1));

        // A seek makes everything read ahead the wrong audio, and so does an edit to
        // what the lane plays. The ring is not drained from here — the audio thread
        // owns the reading end — so this starts reading again from the playhead. The
        // take being read is dropped with it, being very often the one that moved.
        if lane.generation != transport.generation || lane.played != track.arrangement {
            lane.generation = transport.generation;
            lane.played = track.arrangement;
            lane.read_to = transport.position;
            lane.readers.clear();
        }

        // A stopped transport is still topped up, from where the playhead is:
        // that is what makes pressing play immediate rather than a quarter
        // second of silence.
        if !transport.playing {
            lane.read_to = lane.read_to.max(transport.position);
        }

        // A muted lane is filled like any other: the audio thread goes on draining
        // the ring while a lane is muted, a lane's mute being its fader's target
        // rather than a branch (see `mixer::playback`), so a side that stopped
        // filling would run dry. A take's own mute is answered above, by not
        // reading the file at all.
        let wanted =
            ((lane.formats.playback.rate as f32 * READAHEAD) as usize * channels).max(channels);
        let room = ring.free().min(wanted);

        if room < channels {
            continue;
        }

        let frames = room / channels;
        samples.clear();
        samples.resize(frames * channels, 0.0);

        // Which take the last part written belonged to, which is what tells a
        // second part of the same take (sum: they are a crossfade) from the
        // first part of the next one (write over: the top of the stack wins).
        let mut last: Option<SnippetId> = None;

        // Silence where no take covers the transport, which is most of it: the
        // gaps between takes are as much a part of a lane as the takes are.
        for snippet in &track.takes {
            // Refused rather than played at the wrong speed, which is what the
            // lane draws it as.
            if snippet.rate != lane.formats.playback.rate {
                continue;
            }

            // A take not as wide as where the lane feeds is folded or refused: the
            // file is interleaved, so a stereo take read into a mono stride comes
            // out garbled and at half speed. Refusing is the default, as it is for a
            // take at the wrong rate.
            let width = usize::from(snippet.channels.max(1));

            if width != channels && track.fold == api::Fold::Refuse {
                continue;
            }

            let from = snippet.at.max(lane.read_to);
            let to = (snippet.at + snippet.len).min(lane.read_to + frames as u64);

            if from >= to {
                continue;
            }

            let into = ((from - lane.read_to) as usize) * channels;
            let len = ((to - from) as usize) * channels;

            // Kept open across ticks: a minute of playback is one open rather
            // than two hundred and forty.
            let mut reader = match lane.readers.remove(&snippet.file) {
                Some(reader) => reader,
                None => {
                    let path = files.directory().join(&snippet.file);

                    match file::open(files.storage(), &path) {
                        Ok(reader) => reader,
                        Err(error) => {
                            tracing::warn!(?path, ?error, "Could not read a take");
                            continue;
                        }
                    }
                }
            };

            let offset = snippet.offset + (from - snippet.at);

            // **Read apart from the lane, then laid over it.** Where two parts
            // of one take overlap they are a crossfade and have to *sum*; where
            // two takes overlap the top of the stack is the one heard, which is
            // a write over. So a part is read here and mixed below, which is the
            // one place that tells those two apart.
            faded.clear();
            faded.resize(len, 0.0);

            if let Some(out) = faded.get_mut(..len) {
                let read = if width == channels {
                    file::read_frames(&mut reader, offset, snippet.format, out)
                } else {
                    // Through a buffer at the *file's* width, because that is
                    // the stride the samples are actually in, and folded from
                    // there into the lane's. Reused across takes and ticks like
                    // everything else on this path.
                    file::fold_frames(&mut reader, offset, snippet.format, out, channels, folding)
                };

                if let Err(error) = read {
                    tracing::warn!(?error, "Could not read a take");
                }
            }

            // Where the level is unity all the way across -- every take nobody
            // has faded -- this is the write it always was, and the arithmetic
            // below is skipped entirely.
            let plain = snippet.fade_in == 0 && snippet.fade_out == 0;

            // Which frame of the part the first frame read is, since a fade is
            // measured from the part's own start and this is a window into it.
            let began = from - snippet.at;

            if let Some(out) = samples.get_mut(into..into + len) {
                if plain && last != Some(snippet.id) {
                    out.copy_from_slice(&faded[..len]);
                } else {
                    for (frame, block) in faded[..len].chunks_exact(channels).enumerate() {
                        let level = match plain {
                            true => 1.0,
                            false => snippet.level(began + frame as u64),
                        };

                        let at = frame * channels;

                        for (c, sample) in block.iter().enumerate() {
                            let Some(into) = out.get_mut(at + c) else {
                                break;
                            };

                            // Summed with what is already there where this is a
                            // second part of the same take, written over where
                            // it is a different take: the first part of a take
                            // clears what the take below it left.
                            *into = match last == Some(snippet.id) {
                                true => *into + sample * level,
                                false => sample * level,
                            };
                        }
                    }
                }
            }

            last = Some(snippet.id);
            lane.readers.insert(snippet.file.clone(), reader);
        }

        // Nothing is kept open for a take that has stopped being played, or a
        // lane would hold every file it had ever touched.
        lane.readers
            .retain(|file, _| track.takes.iter().any(|take| take.file == *file));

        // De-interleaved here rather than on the audio thread, this being the side
        // allowed to spend the time. Into buffers kept between ticks and a fixed
        // array of slices, since building both fresh was two allocations per lane
        // four times a second.
        for (c, out) in planar.iter_mut().take(channels).enumerate() {
            out.clear();
            out.extend(samples.iter().skip(c).step_by(channels).copied());
        }

        let blocks: [&[f32]; MAX_CHANNELS] =
            std::array::from_fn(|c| planar.get(c).map(Vec::as_slice).unwrap_or_default());

        ring.write(&blocks[..channels], frames);
        lane.read_to += frames as u64;
    }

    Ok(())
}

/// **Set aside recordings nothing names any more.**
///
/// Nothing here deletes audio. What the pass collects is moved into the
/// retired directory with a note saying it was this pass that took it, and it
/// stays there until somebody asks for it to go — see [`super::retired`], which
/// carries the argument for why a take going missing has to leave a record.
fn reap(shared: &Shared, pass: api::RetiredPass) -> Result<()> {
    let state = shared.shared();
    let files = state.track_files();

    if files.is_unset() {
        return Ok(());
    }

    let named = state.snippet_files();

    let entries = files
        .storage()
        .list(files.directory())
        .with_context(|| anyhow::anyhow!("Reading {}", files.directory().display()))?;

    let wav_suffix = format!(".{}", file::WAV);
    let peaks_suffix = format!(".{}", file::PEAKS);

    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        // Only the two extensions livemix writes. Anything else in the directory
        // is somebody's, and a reaper that removed files it did not recognise
        // would be a reaper nobody could keep anything beside.
        let is_wav = name.ends_with(&wav_suffix);
        let is_peaks = name.ends_with(&peaks_suffix);

        if !is_wav && !is_peaks {
            continue;
        }

        // A summary is kept exactly as long as the audio it summarises, which is
        // what keeps the two from drifting apart.
        let wav = if is_peaks {
            format!("{}{wav_suffix}", name.trim_end_matches(&peaks_suffix))
        } else {
            name.to_owned()
        };

        // **And only files livemix wrote**, which the extension does not say.
        // The tracks directory is a setting: point it at a folder that already
        // holds audio and every `.wav` in it is a file nothing here names,
        // which is the whole of the test this pass applies. See
        // `file::is_livemix_stem`.
        let stem = wav.trim_end_matches(&wav_suffix);

        if !file::is_livemix_stem(stem) {
            continue;
        }

        if named.contains(&wav) {
            continue;
        }

        if let Err(error) = super::retired::retire(
            files.storage(),
            files.directory(),
            &path,
            api::RetiredReason::Unnamed,
            pass,
        ) {
            tracing::warn!(
                ?path,
                ?error,
                "Could not set an unreferenced recording aside"
            );
        }
    }

    // The rows for the files that have just gone, after the files rather than
    // before: a row dropped first with a removal that then failed leaves audio
    // nothing names, where a file dropped first is noticed on the next play. A
    // recording with no file yet is skipped by `orphaned_recordings`.
    for (recording_id, _) in state.orphaned_recordings() {
        state.remove_recording(recording_id);
    }

    Ok(())
}

/// Where takes are written, resolved from what is stored and what the platform
/// offers.
pub(crate) fn resolve_directory(config: &api::TracksConfig) -> Option<PathBuf> {
    config.directory.clone().or_else(super::default_directory)
}

#[cfg(test)]
mod tests {
    use api::{Insertion, TrackId, TrackTarget};

    use crate::config::Config;
    use crate::shared::Shared;

    use super::super::{Format, Formats, RING_SECONDS, Ring};
    use super::{PeakWriter, Store, file};

    /// One part to render, with no fades on it: the ordinary take, and the
    /// thing the two sides of a crossing are built from below.
    fn plan(at: u64, len: u64) -> super::TakePlan {
        super::TakePlan {
            id: api::SnippetId::new(1),
            file: String::new(),
            at,
            offset: 0,
            len,
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            ord: 0,
            fade_in: 0,
            fade_out: 0,
            shape_in: api::FadeShape::default(),
            shape_out: api::FadeShape::default(),
        }
    }

    /// **A take nobody has faded is at unity all the way across.** The path that
    /// skips the arithmetic entirely reads this, so if it ever stopped being
    /// true every ordinary take would be played through a fade of ones.
    #[test]
    fn a_take_with_no_fade_is_at_unity() {
        let take = plan(0, 1_000);

        for at in [0, 1, 500, 999] {
            assert_eq!(take.level(at), 1.0, "at {at}");
        }
    }

    /// **The two sides of a crossing sum to a steady power**, which is the whole
    /// of what an equal-power crossfade is for and the one thing a listener
    /// would notice if it were wrong: a dip in the middle of every seam.
    ///
    /// Built the way the plan builds them -- the overlap is the fade, the later
    /// part rises across it and the earlier one falls -- so this pins the
    /// arithmetic that decides what a crossfade sounds like rather than the
    /// shape function on its own.
    #[test]
    fn the_two_sides_of_a_crossing_hold_their_power() {
        const OVER: u64 = 400;

        // One part ending at 1000, and one starting 400 frames before it does.
        let mut leaving = plan(0, 1_000);
        leaving.fade_out = OVER;

        let mut arriving = plan(1_000 - OVER, 1_000);
        arriving.fade_in = OVER;

        for step in 0..=OVER {
            // The same instant, counted from each part's own start.
            let out = leaving.level(1_000 - OVER + step);
            let into = arriving.level(step);

            let power = out * out + into * into;

            assert!(
                (power - 1.0).abs() < 1e-4,
                "the crossing summed to {power} at {step} of {OVER}"
            );
        }

        // And outside the crossing each part is simply itself.
        assert_eq!(leaving.level(0), 1.0);
        assert_eq!(arriving.level(OVER + 1), 1.0);
    }

    /// **A part shorter than its own fades is faded by both**, which is what
    /// dragging a crossfade wider than the audio it joins would otherwise turn
    /// into a level above unity.
    #[test]
    fn a_part_shorter_than_its_fades_is_faded_by_both() {
        let mut take = plan(0, 100);
        take.fade_in = 100;
        take.fade_out = 100;

        for at in 0..100 {
            let level = take.level(at);

            assert!(
                (0.0..=1.0).contains(&level),
                "a doubly faded part reached {level} at {at}"
            );
        }
    }

    /// Two takes on one lane, the second starting inside the first, which is the
    /// arrangement a crossfade is made from.
    fn overlapping(
        state: &crate::shared::SharedState<'_>,
        track_id: TrackId,
    ) -> (api::SnippetId, api::SnippetId) {
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let first = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("the first take");

        let second = state
            .import_recording(api::RecordingId::random(), track_id, 800, &imported, 0)
            .expect("the second take");

        (first, second)
    }

    /// What one take on a lane is playing, as `(start, len)` per part.
    fn parts(
        state: &crate::shared::SharedState<'_>,
        snippet_id: api::SnippetId,
    ) -> Vec<(u64, u64)> {
        state
            .tracks()
            .lock()
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == snippet_id)
            .map(|s| s.parts.iter().map(|p| (p.start, p.len)).collect())
            .unwrap_or_default()
    }

    /// **Silencing a take steps back like any other edit.**
    ///
    /// It was the one thing you could do to a take that the undo stack did not
    /// know about: `set_snippet_mute` wrote the flag and remembered nothing, and
    /// `Undo::PlaceSnippet` -- the step every other take edit records -- did not
    /// carry it, so even a step taken for a different reason put the take back
    /// with whatever silence it had now.
    ///
    /// A stack that covers most of what a person does is worse than no stack:
    /// it teaches them to trust it.
    #[tokio::test]
    async fn silencing_a_take_can_be_undone() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let snippet_id = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("a take on the lane");

        let muted = |state: &crate::shared::SharedState<'_>| {
            state
                .tracks()
                .lock()
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.muted))
                .expect("the take")
        };

        assert!(!muted(&state), "a take arrives audible");

        state.set_snippet_mute(snippet_id, true);
        assert!(muted(&state), "the take was not silenced");

        assert!(state.undo(), "there was nothing to undo");
        assert!(!muted(&state), "undo did not bring the take back");

        // And forward again, so the step is a step rather than a one-way door.
        assert!(state.redo(), "there was nothing to redo");
        assert!(muted(&state), "redo did not silence it again");

        Ok(())
    }

    /// **Sliding a crossfade's seam clear of the take before it parts them.**
    ///
    /// The other half of the rule a resize follows: the overlap *is* the
    /// crossfade, so a gesture that ends the overlap ends the crossfade.
    ///
    /// **It is the seam that parts them and not the take's far edge.**
    /// `api::parts::set_stretch` shortens only a take's last part, so pulling
    /// the far edge in collapses that part toward nothing while the first keeps
    /// its length -- the two overlap at every position of that edge and never
    /// come apart. Sliding the later part is what "resizing the crossfade"
    /// actually moves, and it invents no length: each part keeps its own.
    #[tokio::test]
    async fn sliding_a_seam_clear_of_its_neighbour_parts_the_take() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let (first, second) = overlapping(&state, track_id);

        let joined = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join");

        assert_eq!(parts(&state, joined).len(), 2, "they did not join");

        // The later part slid clear of the end of the earlier one. The first
        // part runs 0..1000, so a start at 1000 is the frame it stops covering.
        state.slide_part(joined, 1, 1_000);

        assert_eq!(
            parts(&state, joined).len(),
            1,
            "sliding the seam clear did not part them"
        );

        let takes = state
            .tracks()
            .lock()
            .values()
            .map(|t| t.snippets.len())
            .sum::<usize>();

        assert_eq!(takes, 2, "parting did not leave two takes");

        Ok(())
    }

    /// **The browser's own scenario**: a take cut in two, and the head grown    /// **The browser's own scenario**: a take cut in two, and the head grown
    /// back across the tail.
    ///
    /// The e2e test does exactly this and the join did not happen, where the
    /// imported-takes version below passes -- so this is the difference being
    /// hunted. Both halves of a cut name the *same* recording, which is the one
    /// thing this arrangement has that the other does not.
    #[tokio::test]
    async fn a_cut_takes_head_grown_over_its_tail_crossfades() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let head = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("a take on the lane");

        let tail = state.cut_snippet(head, 500).expect("the take to cut");

        assert_eq!(parts(&state, head), [(0, 500)], "the head after the cut");
        assert_eq!(parts(&state, tail), [(0, 500)], "the tail after the cut");

        // The head grown back across the tail, which is the gesture.
        state.resize_snippet(head, 0, 0, 800);

        assert_eq!(
            parts(&state, head).len(),
            2,
            "the head grown over the tail did not crossfade them"
        );

        Ok(())
    }

    /// **A resize settles what a take crosses into, both ways.**
    ///
    /// Growing a take into its neighbour joins them and pulling it back out
    /// parts them again, with nothing chosen in either direction: the overlap
    /// *is* the crossfade, so a resize that changes the overlap changes what
    /// the takes are.
    ///
    /// **The desk decides it, and that is the point.** A browser that sent a
    /// resize and then a join would be sending two requests, handled a task
    /// each in no order anyone promised -- the join would be judged against the
    /// take as it was before the resize and refused. This test is what says the
    /// decision is where the state is.
    #[tokio::test]
    async fn a_resize_joins_and_parts_what_it_overlaps() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        // Two takes that merely meet: the first ends exactly where the second
        // begins, so nothing crosses yet.
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let first = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("the first take");

        let second = state
            .import_recording(api::RecordingId::random(), track_id, 500, &imported, 0)
            .expect("the second take");

        // **Trimmed back so there is room to grow.** A take cannot be pulled out
        // past its own recording -- `resize_snippet` clamps to what was
        // written -- so a take already playing all of its audio has nothing to
        // grow into and this would test nothing.
        state.resize_snippet(first, 0, 0, 400);

        assert_eq!(parts(&state, first).len(), 1, "they cross already");

        // **Grown into the second**, which is the whole gesture.
        state.resize_snippet(first, 0, 0, 800);

        assert_eq!(
            parts(&state, first).len(),
            2,
            "growing a take into its neighbour did not crossfade them"
        );

        assert!(
            state
                .tracks()
                .lock()
                .values()
                .all(|t| !t.snippets.contains_key(&second)),
            "the take that was crossed into is still on the lane"
        );

        // **Pulling the far edge back does not part them, and cannot.**
        // `api::parts::set_stretch` shortens only the *last* part of a take, so
        // the far edge collapses that part to nothing and leaves the first one
        // exactly as long as it was -- the two go on crossing whatever the edge
        // is pulled to. Asserted rather than wished away, because it is why the
        // *seam* is what parts a crossfade rather than the take's own edge; see
        // `sliding_a_seam_clear_of_its_neighbour_parts_the_take`.
        state.resize_snippet(first, 0, 0, 400);

        assert_eq!(
            parts(&state, first).len(),
            2,
            "the far edge parted the take, so the note above is out of date"
        );

        Ok(())
    }

    /// **Two overlapping takes become one take of two parts**, and what they
    /// share is the crossfade. The one that starts first keeps its identity, so
    /// afterwards there is one row where there were two -- which is what makes
    /// the pair one thing to select, drag and open a menu on.
    #[tokio::test]
    async fn joining_two_takes_leaves_one_take_of_two_parts() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let (first, second) = overlapping(&state, track_id);

        let kept = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join");

        assert_eq!(kept, first, "the take that starts first keeps its identity");

        // One row, and the other is gone from the lane entirely.
        assert!(parts(&state, second).is_empty());

        // Two parts, the second placed where its take began: the 200 they share
        // is the crossfade, and it is not stored anywhere.
        assert_eq!(parts(&state, kept), [(0, 1_000), (800, 1_000)]);

        let held = state.tracks().lock();

        let snippet = held
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == kept)
            .expect("the joined take");

        assert_eq!(snippet.len(), 1_800, "the two share what they overlap on");
        assert_eq!(api::parts::crossings(&snippet.parts).count(), 1);

        Ok(())
    }

    /// **Moved together, then joined**, which is the order the drop gesture does
    /// it in: the browser moves the take and then asks for the join, and the two
    /// arrive as separate requests. If the join were read against where the take
    /// was *before* the move it would find a gap and refuse.
    #[tokio::test]
    async fn a_take_moved_into_another_can_then_be_joined() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let first = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("the first take");

        // Butted up against it, as the two halves of a cut are.
        let second = state
            .import_recording(api::RecordingId::random(), track_id, 1_000, &imported, 0)
            .expect("the second take");

        // Dragged back over the first, which is what the gesture does.
        state.move_snippet(second, 800, None);

        let kept = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join once they overlap");

        assert_eq!(parts(&state, kept), [(0, 1_000), (800, 1_000)]);

        // And apart again, which is the other half of the gesture.
        let made = state.part_snippet(kept).expect("the take to come apart");
        assert_eq!(made.len(), 2);

        Ok(())
    }

    /// **A join of a join is a chain**, which is what makes three takes work
    /// without a case of its own: the parts of the take being consumed are
    /// carried across and placed, however many it has.
    #[tokio::test]
    async fn joining_a_third_take_makes_a_chain() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let (first, second) = overlapping(&state, track_id);

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let third = state
            .import_recording(api::RecordingId::random(), track_id, 1_600, &imported, 0)
            .expect("the third take");

        let kept = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the first pair to join");

        let kept = state
            .join_snippets(third, kept, api::FadeShape::Linear)
            .expect("the third to join the chain");

        assert_eq!(
            parts(&state, kept),
            [(0, 1_000), (800, 1_000), (1_600, 1_000)]
        );

        let held = state.tracks().lock();

        let snippet = held
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == kept)
            .expect("the chain");

        assert_eq!(
            api::parts::crossings(&snippet.parts).count(),
            2,
            "a chain of three has two seams"
        );

        Ok(())
    }

    /// **Takes that do not reach each other cannot be joined.** A crossfade
    /// between them would have to invent the audio it fades across.
    #[tokio::test]
    async fn takes_with_a_gap_between_them_do_not_join() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 100,
        };

        let first = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("the first take");

        let far = state
            .import_recording(api::RecordingId::random(), track_id, 5_000, &imported, 0)
            .expect("a take well past it");

        assert!(
            state
                .join_snippets(far, first, api::FadeShape::EqualPower)
                .is_none()
        );

        // And both are still there, which is what says the refusal cost nothing.
        assert_eq!(parts(&state, first).len(), 1);
        assert_eq!(parts(&state, far).len(), 1);

        Ok(())
    }

    /// **Taking a crossfade apart leaves a take where each part played**, back
    /// where they were: a join and a split are each other's undoing.
    #[tokio::test]
    async fn parting_a_crossfade_puts_the_takes_back() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let (first, second) = overlapping(&state, track_id);

        let kept = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join");

        let made = state.part_snippet(kept).expect("the take to come apart");

        assert_eq!(made.len(), 2);
        assert_eq!(parts(&state, made[0]), [(0, 1_000)]);
        assert_eq!(parts(&state, made[1]), [(0, 1_000)]);

        let held = state.tracks().lock();

        let at = |id: api::SnippetId| {
            held.values()
                .flat_map(|t| t.snippets.values())
                .find(|s| s.id == id)
                .map(|s| s.at)
        };

        assert_eq!(at(made[0]), Some(0));
        assert_eq!(at(made[1]), Some(800), "and back where it was playing");

        Ok(())
    }

    /// A lane tapping and feeding one stereo strip, which is what the control
    /// plane provisions for a track nobody has repointed.
    fn stereo() -> Formats {
        let format = Format {
            rate: 48_000,
            channels: 2,
        };

        Formats {
            capture: format,
            playback: format,
        }
    }

    /// Everything a recording test needs: a mixer with a bus to tap, a place to
    /// write, and the audio thread's end of one track's ring.
    struct Rig {
        shared: Shared,
        target: TrackTarget,
        store: Store,
    }

    /// Where a test's takes go: a name that means nothing to the filesystem,
    /// because nothing here goes near one. See [`Rig::new`].
    const DIRECTORY: &str = "/takes";

    impl Rig {
        fn new() -> anyhow::Result<Self> {
            let config = Config::new();
            let shared = Shared::from_config(&config)?;
            let state = shared.shared();

            // **In memory, not in a temporary directory.** Everything these
            // tests are about — a take opened, written, finished, played back,
            // reaped — runs the same either way, and none of it is a claim about
            // whether a filesystem works. What goes with the directory is a
            // directory to make, one to remove, and a killed run leaving both.
            state.set_storage(std::sync::Arc::new(crate::storage::Memory::new()));
            state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

            // The bus every fresh configuration comes with, which is a strip a
            // track can tap without a graph having to exist.
            let bus_id = *config.buses.keys().next().expect("a default bus");

            let store = Store::new(shared.clone());

            Ok(Self {
                shared,
                target: TrackTarget::Bus { id: bus_id },
                store,
            })
        }

        /// Make a lane on the bus, and hand back the audio thread's end of its
        /// ring — which is what the process callback would hold.
        fn track(&self) -> anyhow::Result<(TrackId, super::Producer)> {
            let (track_id, producer, _) = self.lane()?;
            Ok((track_id, producer))
        }

        /// The same, keeping the reading end as well — which is where a lane's
        /// playback arrives.
        fn lane(&self) -> anyhow::Result<(TrackId, super::Producer, super::Consumer)> {
            let state = self.shared.shared();

            let track_id = state
                .add_track(Some(self.target), Insertion::PostFader)
                .expect("a track on the default bus");

            // What the control plane does on the first pass that sees a track.
            self.shared.exchange().provision(track_id, stereo());

            let (producer, consumer) = self.shared.exchange().claim_audio(track_id);

            Ok((
                track_id,
                producer.expect("the audio side's capture end"),
                consumer.expect("the audio side's playback end"),
            ))
        }

        /// What the lane holds: how long its take is, and whether it is still
        /// being written. `None` when it has no take at all.
        fn take(&self, track_id: TrackId) -> Option<(u64, bool)> {
            self.shared
                .shared()
                .tracks()
                .lock()
                .get(&track_id)
                .and_then(|t| t.snippets.values().next().map(|s| (s.len(), s.recording)))
        }

        /// How many takes are on the lane.
        fn takes(&self, track_id: TrackId) -> usize {
            self.shared
                .shared()
                .tracks()
                .lock()
                .get(&track_id)
                .map(|t| t.snippets.len())
                .unwrap_or(0)
        }

        /// Where the playhead is, as the audio thread would have left it.
        fn at(&self, frames: u64) {
            self.shared.shared().transport().publish(frames);
        }

        fn rolling(&self, playing: bool, recording: bool) {
            self.shared
                .shared()
                .transport()
                .set_running(playing, recording);
        }

        /// One block of audio into a lane's ring, as the callback would write it.
        fn feed(producer: &mut super::Producer, frames: usize) {
            Self::feed_with(producer, frames, 0.5);
        }

        fn feed_with(producer: &mut super::Producer, frames: usize, level: f32) {
            let block = vec![level; frames];
            assert!(
                producer.write(&[&block, &block], frames),
                "the ring took it"
            );
        }

        /// Whether anything other than silence has been put in a lane's playback
        /// ring, which is what "this lane is playing the take" means from the
        /// audio thread's side of it.
        fn heard(consumer: &mut super::Consumer) -> bool {
            let mut block = vec![0.0f32; 2_048];
            let mut heard = false;

            // Everything waiting, since the take may not be at the very front:
            // a lane is topped up from the playhead and what is before the take
            // is silence, which is exactly what this is telling apart.
            while consumer.read(&mut block) {
                heard |= block.iter().any(|s| s.abs() > 1e-6);
            }

            heard
        }

        /// Which take is on a lane, if any.
        fn snippet(&self, track_id: TrackId) -> Option<api::SnippetId> {
            self.shared
                .shared()
                .tracks()
                .lock()
                .get(&track_id)?
                .snippets
                .keys()
                .next()
                .copied()
        }

        fn seek(&self, frames: u64) {
            self.shared.shared().transport().seek(frames);
            self.shared.shared().transport().publish(frames);
        }

        /// Every WAV under the tracks directory.
        fn wavs(&self) -> anyhow::Result<Vec<std::path::PathBuf>> {
            let files = self.shared.shared().track_files();

            Ok(files
                .storage()
                .list(files.directory())?
                .into_iter()
                .filter(|p| p.extension().is_some_and(|e| e == "wav"))
                .collect())
        }
    }

    /// A take is created *and written to*.
    #[tokio::test]
    async fn a_take_is_written_and_not_merely_created() -> anyhow::Result<()> {
        let config = Config::new();
        let shared = Shared::from_config(&config)?;
        let state = shared.shared();

        // In memory; see [`Rig::new`].
        state.set_storage(std::sync::Arc::new(crate::storage::Memory::new()));
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        // The bus every fresh configuration comes with, which is a strip a track
        // can tap without a graph having to exist.
        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        // What the control plane does on the first pass that sees this track,
        // and what the audio thread would then claim.
        shared.exchange().provision(track_id, stereo());

        let (mut producer, _) = shared.exchange().claim_audio(track_id);
        let producer = producer.as_mut().expect("the audio side's end");

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        // A second of a ramp, in the blocks a cycle would hand over.
        const FRAMES: usize = 512;
        let left = vec![0.25f32; FRAMES];
        let right = vec![-0.25f32; FRAMES];

        let mut written = 0u64;

        for _ in 0..8 {
            assert!(producer.write(&[&left, &right], FRAMES), "the ring took it");
            written += FRAMES as u64;
        }

        store.work().await?;

        // The row says how long the take is, which is what the lane draws.
        let recorded = state
            .tracks()
            .lock()
            .get(&track_id)
            .and_then(|t| t.snippets.values().next().map(|s| s.len()))
            .expect("a take on the armed track");

        assert_eq!(
            recorded, written,
            "every frame handed over reached the take"
        );

        // And the file is the audio rather than a header on its own.
        let files = state.track_files();

        let mut wavs = files
            .storage()
            .list(files.directory())?
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "wav"))
            .collect::<Vec<_>>();

        assert_eq!(wavs.len(), 1, "one take, one file: {wavs:?}");

        let wav = wavs.pop().expect("the take's file");
        let size = files.storage().read(&wav)?.len() as u64;

        // `f32` stereo: four bytes a sample, two samples a frame, and a header
        // of well under a kilobyte on top.
        let audio = written * 2 * 4;

        assert!(
            size >= audio,
            "{} holds {size} bytes, which is less than the {audio} written",
            wav.display()
        );

        Ok(())
    }

    /// **A take stops being a take when the tape stops.**
    #[tokio::test]
    async fn a_take_ends_when_the_tape_stops() -> anyhow::Result<()> {
        let config = Config::new();
        let shared = Shared::from_config(&config)?;
        let state = shared.shared();

        // In memory; see [`Rig::new`].
        state.set_storage(std::sync::Arc::new(crate::storage::Memory::new()));
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        shared.exchange().provision(track_id, stereo());

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        let recording = |state: &crate::shared::SharedState| {
            state
                .tracks()
                .lock()
                .get(&track_id)
                .and_then(|t| t.snippets.values().next().map(|s| s.recording))
        };

        assert_eq!(recording(&state), Some(true), "the take began");

        // Nothing was ever recorded into it — the audio side never claimed its
        // end — so this is the emptiest a take can be. It still has to stop.
        state.transport().set_running(false, false);
        store.work().await?;

        assert_eq!(
            recording(&state),
            Some(false),
            "the take stopped when the tape did"
        );

        Ok(())
    }

    /// A ring the disk side never drained is a ring that fills, which is the
    /// shape the bug above had: the take existed, the audio thread went on
    /// producing, and nothing was ever taken out.
    #[tokio::test]
    async fn a_take_that_is_drained_leaves_the_ring_empty() -> anyhow::Result<()> {
        let config = Config::new();
        let shared = Shared::from_config(&config)?;
        let state = shared.shared();

        // In memory; see [`Rig::new`].
        state.set_storage(std::sync::Arc::new(crate::storage::Memory::new()));
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        shared.exchange().provision(track_id, stereo());
        let (mut producer, _) = shared.exchange().claim_audio(track_id);
        let producer = producer.as_mut().expect("the audio side's end");

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        let block = vec![0.5f32; 256];

        // Several ticks, as the loop would run them. The ring must not be
        // creeping up: a drain that only appeared to work would fill it over
        // `RING_SECONDS` and then start reporting overruns.
        for _ in 0..4 {
            for _ in 0..4 {
                assert!(producer.write(&[&block, &block], 256));
            }

            store.work().await?;

            assert_eq!(
                producer.free(),
                Ring::with_seconds(stereo().capture.rate, 2, RING_SECONDS)
                    .0
                    .free(),
                "the ring is empty again after a tick"
            );
        }

        Ok(())
    }

    /// **A disarmed lane lays down nothing at all**, however long the tape rolls.
    #[tokio::test]
    async fn a_disarmed_lane_records_nothing() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let mut rig = rig;

        // Deliberately not armed.
        rig.rolling(true, true);
        rig.store.begin().await?;

        rig.at(48_000);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 0, "no take on a disarmed lane");
        assert!(rig.wavs()?.is_empty(), "and no file either");
        Ok(())
    }

    /// **An armed take covers every frame of the pass, fed or not.**
    #[tokio::test]
    async fn an_armed_take_is_padded_to_the_playhead() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        assert_eq!(rig.take(track_id), Some((0, true)), "a take, and empty");

        // A second of tape, and not one frame delivered.
        rig.at(48_000);
        rig.store.work().await?;

        assert_eq!(
            rig.take(track_id),
            Some((48_000, true)),
            "the take covers the second that passed"
        );

        Ok(())
    }

    /// **A seek ends the take, and the next pass opens another.**
    #[tokio::test]
    async fn a_seek_ends_the_take_it_seeked_out_of() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        // Half a second of tape.
        rig.at(24_000);
        rig.store.work().await?;
        assert_eq!(rig.take(track_id), Some((24_000, true)));

        // And an hour further on, which is a place the tape never covered.
        rig.shared.shared().transport().seek(48_000 * 3_600);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 1, "still the one take");

        let takes = rig
            .shared
            .shared()
            .tracks()
            .lock()
            .get(&track_id)
            .map(|t| {
                t.snippets
                    .values()
                    .map(|s| (s.at, s.len(), s.recording))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        assert_eq!(
            takes,
            vec![(0, 24_000, false)],
            "closed at what it reached, not padded to the seek"
        );

        // The pass after it opens another where the playhead now is.
        rig.store.work().await?;
        assert_eq!(rig.takes(track_id), 2, "a second take");

        let opened = rig
            .shared
            .shared()
            .tracks()
            .lock()
            .get(&track_id)
            .map(|t| t.snippets.values().map(|s| s.at).max())
            .unwrap_or_default();

        assert_eq!(opened, Some(48_000 * 3_600), "at the new playhead");

        Ok(())
    }

    /// Audio that *does* arrive lands where it was played, on top of the silence
    /// that stands for what did not.
    #[tokio::test]
    async fn what_arrives_is_placed_after_what_did_not() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, mut producer) = rig.track()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        // Half a second of nothing.
        rig.at(24_000);
        rig.store.work().await?;
        assert_eq!(rig.take(track_id), Some((24_000, true)));

        // Then a thousand frames actually delivered, and the playhead a thousand
        // frames further on.
        Rig::feed(&mut producer, 1_000);
        rig.at(25_000);
        rig.store.work().await?;

        assert_eq!(
            rig.take(track_id),
            Some((25_000, true)),
            "the take is as long as the pass, not as long as what arrived"
        );

        Ok(())
    }

    /// **Arming part-way through a pass opens a take where the arm happened**,
    /// not where the pass began.
    #[tokio::test]
    async fn arming_during_a_pass_opens_a_take_there() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, mut producer) = rig.track()?;
        let mut rig = rig;

        rig.rolling(true, true);
        rig.store.begin().await?;
        assert_eq!(rig.takes(track_id), 0, "nothing while disarmed");

        // Ten seconds in, the lane is armed and starts delivering.
        rig.at(480_000);
        rig.shared.shared().set_track_arm(track_id, true);
        Rig::feed(&mut producer, 1_000);
        rig.store.work().await?;

        let at = rig
            .shared
            .shared()
            .tracks()
            .lock()
            .get(&track_id)
            .and_then(|t| t.snippets.values().next().map(|s| s.at))
            .expect("a take");

        // Anchored where its audio starts — the frames already in the ring cover
        // the run up to the playhead — rather than at zero, which would play the
        // whole take ten seconds early.
        assert_eq!(at, 480_000 - 1_000, "anchored where the audio begins");
        Ok(())
    }

    /// **Disarming ends the take, and arming again opens a second.**
    #[tokio::test]
    async fn a_punch_out_and_back_in_is_two_takes() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, mut producer) = rig.track()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed(&mut producer, 1_000);
        rig.at(1_000);
        rig.store.work().await?;
        assert_eq!(rig.takes(track_id), 1);

        // Punched out. The take ends here rather than pausing.
        rig.shared.shared().set_track_arm(track_id, false);
        rig.at(2_000);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 1, "still the one, now finished");

        let finished = rig
            .shared
            .shared()
            .tracks()
            .lock()
            .get(&track_id)
            .and_then(|t| t.snippets.values().next().map(|s| s.recording))
            .expect("a take");

        assert!(!finished, "punching out finishes the take");

        // And back in.
        rig.shared.shared().set_track_arm(track_id, true);
        Rig::feed(&mut producer, 1_000);
        rig.at(3_000);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 2, "arming again is a second take");
        assert_eq!(rig.wavs()?.len(), 2, "and a second recording");
        Ok(())
    }

    /// Two lanes armed together both record.
    #[tokio::test]
    async fn two_armed_lanes_both_record() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (first, mut one) = rig.track()?;
        let (second, mut two) = rig.track()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(first, true);
        rig.shared.shared().set_track_arm(second, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed(&mut one, 1_000);
        Rig::feed(&mut two, 1_000);
        rig.at(1_000);
        rig.store.work().await?;

        assert_eq!(rig.take(first), Some((1_000, true)));
        assert_eq!(rig.take(second), Some((1_000, true)));
        assert_eq!(rig.wavs()?.len(), 2, "a recording each");
        Ok(())
    }

    /// **A take dragged to another lane plays back on that lane.**
    #[tokio::test]
    async fn a_take_moved_between_lanes_plays_on_the_new_one() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (first, mut one, mut from_first) = rig.lane()?;
        let (second, _two, mut from_second) = rig.lane()?;
        let mut rig = rig;

        // A take with something in it, so silence and audio can be told apart.
        rig.shared.shared().set_track_arm(first, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut one, 4_800, 0.5);
        rig.at(4_800);
        rig.store.work().await?;

        // Stopped, and the take finished, which is what makes it playable.
        rig.rolling(false, false);
        rig.store.work().await?;

        let snippet_id = rig.snippet(first).expect("a take on the first lane");

        rig.shared
            .shared()
            .move_snippet(snippet_id, 0, Some(second));
        assert_eq!(rig.snippet(second), Some(snippet_id), "it moved");

        // Played from the start, which is where the take now sits.
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        assert!(
            Rig::heard(&mut from_second),
            "the lane it was moved to plays it"
        );

        assert!(
            !Rig::heard(&mut from_first),
            "and the lane it left plays nothing"
        );

        Ok(())
    }

    /// **A take that does not fit where the lane is heard is refused, and
    /// folded once it is told to fold.**
    #[tokio::test]
    async fn a_take_wider_than_its_lane_is_refused_until_it_is_folded() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, mut into, mut out) = rig.lane()?;
        let mut rig = rig;

        // A stereo take, recorded as every take on this lane is.
        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut into, 4_800, 0.5);
        rig.at(4_800);
        rig.store.work().await?;

        rig.rolling(false, false);
        rig.store.work().await?;

        // And now heard through something mono, which is what pointing a lane's
        // feed at a mono channel does — and what repointing its tap has always
        // been able to do.
        rig.shared.exchange().provision(
            track_id,
            Formats {
                capture: Format {
                    rate: 48_000,
                    channels: 2,
                },
                playback: Format {
                    rate: 48_000,
                    channels: 1,
                },
            },
        );

        let (_, mono) = rig.shared.exchange().claim_audio(track_id);
        let mut out_mono = mono.expect("the audio side's playback end for the new ring");

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        assert!(
            !Rig::heard(&mut out_mono),
            "a take twice the width of its lane is not played at all"
        );

        // Told what to do about it, the same take is heard.
        rig.shared
            .shared()
            .set_track_fold(track_id, api::Fold::Natural);

        rig.seek(0);
        rig.store.work().await?;

        assert!(
            Rig::heard(&mut out_mono),
            "and is summed down once the lane has been told to fold"
        );

        // The ring the old width was read into is not part of this at all; it
        // went with the rings when they were remade.
        assert!(!Rig::heard(&mut out));

        Ok(())
    }

    /// **The lane a take leaves stops holding it.**
    #[tokio::test]
    async fn moving_a_take_away_restates_the_lane_it_left() -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;

        let rig = Rig::new()?;
        let (first, _one, _) = rig.lane()?;
        let (second, _two, _) = rig.lane()?;

        let state = rig.shared.shared();
        let arrangement = |id: TrackId| {
            state
                .tracks()
                .lock()
                .get(&id)
                .map(|t| t.arrangement.load(Ordering::Relaxed))
                .unwrap()
        };

        let (recording_id, snippet_id) = state.begin_recording(first, 0, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let was_first = arrangement(first);
        let was_second = arrangement(second);

        state.move_snippet(snippet_id, 0, Some(second));

        assert_ne!(arrangement(first), was_first, "the lane it left");
        assert_ne!(arrangement(second), was_second, "and the one it arrived on");

        Ok(())
    }

    /// **A file is kept while anything names it, and removed once nothing
    /// does.**
    #[tokio::test]
    async fn a_file_nothing_names_is_reaped() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;

        let state = rig.shared.shared();
        let files = state.track_files();

        // Both written the way a take that stopped leaves them: the audio, and
        // the summary beside it.
        let lay_down = |stem: &str| -> anyhow::Result<()> {
            drop(file::create(
                files.storage(),
                &file::wav_path(files.directory(), stem),
                48_000,
                2,
            )?);

            file::store_peaks(
                files.storage(),
                files.directory(),
                stem,
                &PeakWriter::new(2).finish(),
            )
        };

        // One a lane plays.
        let (recording_id, _) = state
            .begin_recording(track_id, 0, 48_000, 2, 0)
            .expect("a recording");

        let named = file::stem(0, recording_id);
        state.name_recording(recording_id, file::wav_name(&named));
        lay_down(&named)?;

        // And one left behind by a run that ended badly: a file on the disk that
        // no row has ever named.
        let orphan = file::stem(0, api::RecordingId::random());
        lay_down(&orphan)?;

        assert_eq!(
            files.storage().list(files.directory())?.len(),
            4,
            "two takes, audio and summary each"
        );

        rig.store.reap(api::RetiredPass::AfterRecording).await?;

        let left = files.storage().list(files.directory())?;

        assert_eq!(left.len(), 2, "the orphan's pair went and nothing else did");

        assert!(
            left.iter()
                .all(|p| p.to_string_lossy().contains(named.as_str())),
            "what is left is the take something names: {left:?}"
        );

        // **And the orphan was set aside rather than deleted.** The audio is
        // still on the disk with a note saying which pass took it, which is the
        // whole of what makes a recording going missing something that can be
        // chased afterwards; see `tracks::retired`.
        let retired = crate::tracks::retired::list(files.storage(), files.directory())?;

        assert_eq!(retired.len(), 1, "the orphan is kept: {retired:?}");
        assert_eq!(retired[0].file, file::wav_name(&orphan));
        assert_eq!(retired[0].reason, api::RetiredReason::Unnamed);
        assert_eq!(retired[0].pass, api::RetiredPass::AfterRecording);

        Ok(())
    }

    /// **Audio livemix did not write is not the pass's to touch.**
    ///
    /// The tracks directory is a setting. Point it at a folder that already
    /// holds audio and every file in it is one nothing here names, which is
    /// precisely the test the pass applies — so the whole folder went on the
    /// next stop of record. The extension was the only guard and it is not one:
    /// what makes a file livemix's is the name it wrote.
    #[tokio::test]
    async fn audio_livemix_did_not_write_is_left_alone() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let state = rig.shared.shared();
        let files = state.track_files();

        // A bounce, somebody's samples, a take from another program: none of
        // them wearing the stamp livemix names its own takes with.
        for name in ["mixdown.wav", "kick.wav", "20260829T120000-nonsense.wav"] {
            files.storage().write(&files.directory().join(name), b"x")?;
        }

        rig.store.reap(api::RetiredPass::Startup).await?;

        let left = files.storage().list(files.directory())?;

        assert_eq!(left.len(), 3, "somebody else's audio was taken: {left:?}");

        assert!(
            crate::tracks::retired::list(files.storage(), files.directory())?.is_empty(),
            "nothing of somebody else's should have been set aside"
        );

        Ok(())
    }
}
