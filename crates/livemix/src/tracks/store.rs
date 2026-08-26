//! The disk side of recording: rings in, files out, and back again.
//!
//! Driven from `Application::run` like [`crate::GainSampler`] and
//! [`crate::SpectrumSampler`] — an `async fn work` in a `select!` arm — but the
//! waiting is the only part of it that is async. **Every byte of the actual
//! reading and writing goes through `blocking::spawn`**, which is the only
//! reason a filesystem that has stopped answering is a take that stalls rather
//! than a mixer that does. It is also what lets `blocking::shutdown` name this
//! work if it is still going when the process ends.
//!
//! The audio thread is never on this path at all. It writes a block into a ring
//! and walks away; see [`super::ring`].
//!
//! ## Why it runs on a clock rather than on a notification
//!
//! The audio thread does not wake this, and cannot: waking something is a
//! syscall, and the whole discipline of the process callback is that it makes
//! none. So the rings are polled — often enough that a couple of seconds of ring
//! is never close to full, and rarely enough that an idle mixer is not doing
//! filesystem work sixty times a second.
//!
//! ## What a crash costs
//!
//! `hound::WavWriter::flush` patches the header in place and leaves the file
//! readable by any decoder up to that point, so a take is checkpointed on every
//! tick. A `SIGKILL` therefore costs at most one interval of a take rather than
//! the whole of it, which is the same trade the database's own flush makes and
//! is stated the same way.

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
///
/// Four times a second: often enough that a two-second ring is never near full
/// and that a lane being recorded grows visibly rather than in jumps, and rarely
/// enough to leave an idle mixer doing nothing at all.
const INTERVAL: Duration = Duration::from_millis(250);

/// How much of a playback ring is kept full, in seconds.
///
/// Topped up to this on every tick from wherever the playhead is, *including
/// while the transport is stopped* — which is the answer to starting without an
/// underrun: it is always already filling, so pressing play finds the audio
/// already there.
const READAHEAD: f32 = 0.75;

/// One take being written.
struct Recording {
    /// The row the audio belongs to.
    recording_id: api::RecordingId,
    /// The row that plays it. One at the moment it is made; a cut or a copy adds
    /// more, none of which this side ever hears about.
    snippet_id: SnippetId,
    stem: String,
    writer: file::Writer,
    peaks: PeakWriter,
    /// How many frames have reached the disk. What the lane draws, and what is
    /// stored: a mixer killed mid-take comes back holding this much.
    frames: u64,
    /// How many buckets of the waveform have been published to shared state.
    ///
    /// The watermark that makes watching a take grow cost a tail rather than a
    /// copy: what is published each tick is the buckets that closed since this,
    /// and nothing before it is ever sent twice.
    published: usize,
    /// What a published bucket covered when it was published.
    ///
    /// A take long enough to be decimated coarsens its whole summary at once
    /// (see [`file::LIVE_MAX_BUCKETS`]), so every column already published now
    /// stands for half of what it did. There is no append that says that, so the
    /// watermark goes back to nothing and the lot is restated — which costs a
    /// memcpy into shared state, not a request, since a browser only ever
    /// receives what it asks for.
    published_bucket: u32,
    /// Where on the transport this take begins.
    ///
    /// **What anchors it in time.** A take's length is what the transport has
    /// covered since here, not how many frames happened to arrive — a strip that
    /// is not being fed is not walked at all, so it delivers nothing rather than
    /// silence, and a take that counted only what arrived would stay at nothing
    /// while the tape rolled. See [`capture`], which fills the difference.
    at: u64,
    /// Which seek this take was opened under.
    ///
    /// **A take is one contiguous stretch of the transport**, and a seek is the
    /// playhead ceasing to be contiguous — so it ends the take exactly as
    /// disarming does, and the pass after it opens another at the new playhead.
    ///
    /// It has to, because `at` is the only thing anchoring a take in time and
    /// the length is measured from it: seek an hour forward while the tape is
    /// rolling and the gap-filling below would write an hour of silence into the
    /// file, in one blocking pass, and call the take an hour long. Backwards is
    /// the same fault the other way round — no gap, and everything captured
    /// after the seek laid down where the audio before it left off.
    generation: u32,
}

/// One track's disk state.
struct Lane {
    /// What its two rings were built for; see [`Formats`]. The two are only the
    /// same width while the lane is heard where it is recorded.
    formats: Formats,
    /// Where captured audio arrives. `None` until the ring has been claimed.
    capture: Option<Consumer>,
    /// Where audio to be played is put.
    playback: Option<Producer>,
    /// The take in progress, if this lane is capturing.
    recording: Option<Recording>,
    /// Which seek the playback ring holds audio for.
    ///
    /// Compared against the transport's own generation: a mismatch means
    /// everything read ahead is from before a seek and is no longer what is
    /// wanted. See `shared::Transport::seek`.
    generation: u32,
    /// Which arrangement the playback ring holds audio for.
    ///
    /// The other reason everything read ahead stops being what is wanted, and
    /// asked exactly as the seek generation beside it is: a take moved, cut,
    /// resized or restacked changes audio that has already been read. See
    /// `shared::Track::arrangement`.
    played: u64,
    /// The next frame on the transport this lane has read up to.
    read_to: u64,
    /// The take being read, kept open across ticks so a minute of playback is
    /// one open rather than two hundred and forty.
    reader: Option<(SnippetId, file::Reader)>,
}

/// The disk side of every track.
pub(crate) struct Store {
    shared: Shared,
    interval: Interval,
    /// Every lane's files and rings.
    ///
    /// Moved *out* of here for the duration of each blocking pass and moved back
    /// afterwards; see [`Store::offload`]. While one is in flight this holds no
    /// lanes at all, which is what makes two passes overlapping impossible
    /// rather than merely unlikely.
    lanes: HashMap<TrackId, Lane>,
    /// Everything reused between ticks, so steady state never touches the
    /// allocator.
    scratch: Scratchpad,
}

/// The buffers a pass reuses.
///
/// One value rather than three parameters, because they travel together: they
/// are moved onto the blocking thread with the lanes and moved back with them,
/// and a pass that took them apart would be three things to remember to hand
/// back rather than one.
#[derive(Default)]
struct Scratchpad {
    /// Interleaved samples, on their way to or from a ring.
    samples: Vec<f32>,
    /// The same, de-interleaved on the way into a playback ring.
    planar: [Vec<f32>; MAX_CHANNELS],
    /// A take read at its *own* width, on its way to being folded into the
    /// lane's. Only touched by a take that does not fit, which is the uncommon
    /// case — but kept here rather than made per take, since it is a buffer and
    /// this side never allocates in steady state.
    folding: Vec<f32>,
    /// What each lane needs read this tick, copied out from under the tracks
    /// lock; see [`play`].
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
    ///
    /// **The only part of this that may go in a `select!`.** It is cancel-safe
    /// because [`Interval::tick`] is: a deadline that was not reached because
    /// another arm won is still the same deadline next time round.
    ///
    /// [`Interval::tick`]: time::Interval::tick
    pub(crate) async fn tick(&mut self) {
        self.interval.tick().await;
    }

    /// Move audio between the rings and the disk.
    ///
    /// **Not cancel-safe, and must be awaited in a `select!` *arm* rather than
    /// as one** — see [`Store::offload`], which carries the lanes out to a
    /// blocking thread and back. A future dropped in between takes the lanes
    /// with it: the ring ends they hold are claimed once and never handed out
    /// again, so every take after that was created and never written to. Which
    /// is exactly what it looked like — a recording that appeared on screen,
    /// stayed at zero length, and left a file of nothing but a header.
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
    ///
    /// Called on the rising edge of record. Every take one press starts is
    /// stamped with the same instant and begins at the same frame, which is what
    /// makes two channels armed together line up.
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
    ///
    /// The way out: called on shutdown, after the audio thread has stopped, so
    /// that a take that was running is a complete file rather than one missing
    /// its last interval.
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

    /// Delete recordings nothing names any more.
    pub(crate) async fn reap(&self) -> Result<()> {
        let shared = self.shared.clone();
        blocking::spawn("track-reap", move || reap(&shared)).await?
    }

    /// Run `f` over the lanes on a blocking thread, and take them back.
    ///
    /// Moved out and moved back rather than shared, because a ring's ends are
    /// single-owner by construction and a lane holds one of each.
    ///
    /// **Which is what makes every caller of this cancel-unsafe.** Between the
    /// take and the restore the lanes exist only inside the blocking task, so a
    /// future dropped there drops them: the open WAV writer, the take in
    /// progress, and — worst — the ring ends, which [`Exchange::claim_disk`]
    /// hands out exactly once and answers `None` for ever after. Nothing put
    /// this right on the next tick; it simply never recorded again. Await these
    /// in a `select!` arm, never as one.
    ///
    /// [`Exchange::claim_disk`]: crate::tracks::Exchange::claim_disk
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
    ///
    /// Shared state only, with one exception: a lane being dropped closes
    /// whatever it was writing. That is a file operation, and it is accepted
    /// here because it happens when a track is *removed* — bounded work on a
    /// file already open, on a path a press is already waiting for.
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
                reader: None,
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
///
/// One place rather than three, because the *order* matters and is easy to get
/// subtly wrong. The summary goes down before the take is announced as
/// finished, so a lane that asks for a waveform the moment it hears the news
/// finds one; and the live copy is dropped after that, so there is never an
/// instant where neither the file nor shared state has it.
///
/// Nothing here returns an error. This runs on the way out of several paths,
/// shutdown among them, and a file that would not close is a take to report
/// rather than a reason to hold the exit open.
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
///
/// One place rather than two, because it is reached from both edges a take can
/// begin on: the press of record, and a lane armed part-way through a pass that
/// is already rolling. The second used to be no path at all — `begin` runs once,
/// on the rising edge — so arming a channel mid-pass recorded nothing until the
/// transport was stopped and started again.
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
///
/// A copy rather than a borrow because everything done with it opens files, and
/// the lock it would otherwise be borrowed from is one the audio thread takes on
/// its control-plane pass; see [`play`].
#[derive(Default)]
struct LanePlan {
    /// What the lane plays, as the audio thread reads it too.
    arrangement: u64,
    /// What it does with a take that is not as wide as where it feeds.
    fold: api::Fold,
    takes: Vec<TakePlan>,
}

/// One take, as the reader needs it: where it sits, what it plays, and what to
/// open.
struct TakePlan {
    id: SnippetId,
    file: String,
    at: u64,
    offset: u64,
    len: u64,
    rate: u32,
    /// How wide the recording is. **What decides whether the take fits**, and it
    /// is the recording's rather than the take's: a take is a stretch of one and
    /// has no width of its own.
    channels: u8,
    /// What its samples are, which is what says how to read them; see
    /// [`api::SampleFormat`].
    format: api::SampleFormat,
    /// Where it sits in the lane's stack; see `shared::Snippet::ord`.
    ord: u32,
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
                    .filter_map(|s| {
                        let (file, rate, channels, format) = recordings.get(&s.recording_id)?;

                        Some(TakePlan {
                            id: s.id,
                            file: file.clone(),
                            at: s.at,
                            offset: s.offset,
                            len: s.len,
                            rate: *rate,
                            channels: *channels,
                            format: *format,
                            ord: s.ord,
                        })
                    }),
            );

            // **Where takes overlap, the top of the stack is the one heard.**
            //
            // The walk below writes each take into the block over whatever is
            // already there, so the order it runs in *is* the stacking order:
            // the take on top covers the ones under it for exactly as long as it
            // lasts, and they are heard either side of it. That is what punching
            // in over a passage means.
            //
            // `ord` rather than anything derived from where they sit, because
            // which of two overlapping takes you want is a decision — see
            // `SharedState::reorder_snippet`. Ties fall back to position and
            // then identity, so a lane nobody has restacked still has one
            // answer rather than whatever order a map handed them out in.
            entry.takes.sort_by_key(|s| (s.ord, s.at, s.id));
        }
    }

    // Taken apart so the plan and the buffers are borrowed separately: the walk
    // below reads one while it writes the others.
    let Scratchpad {
        samples,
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

        // A seek makes everything already read ahead the wrong audio, and so
        // does an edit to what the lane plays: a take that has moved, been cut,
        // resized or restacked is audio that was read from an arrangement which
        // no longer exists. The ring is not drained from here — the audio thread
        // owns the reading end, and is discarding it for the same two reasons —
        // so this simply starts reading again from the playhead.
        //
        // The take being read is dropped with it. It is very often the take that
        // moved, and one held open across the edit would go on being read at the
        // offset it had before.
        if lane.generation != transport.generation || lane.played != track.arrangement {
            lane.generation = transport.generation;
            lane.played = track.arrangement;
            lane.read_to = transport.position;
            lane.reader = None;
        }

        // A stopped transport is still topped up, from where the playhead is:
        // that is what makes pressing play immediate rather than a quarter
        // second of silence.
        if !transport.playing {
            lane.read_to = lane.read_to.max(transport.position);
        }

        // **A muted lane is filled like any other**, and this is where it used
        // to be skipped: a `mute` on the plan that nothing ever wrote to, so the
        // branch had never once been taken. Which is the only reason it was
        // harmless — the audio thread goes on *draining* the ring while a lane
        // is muted, because a lane's mute is its fader's target and not a
        // branch (see `mixer::playback`), so a side that stopped filling would
        // have run the ring dry and then handed back audio from before the mute
        // the moment it was let go. A take's own mute is a different question
        // and is answered above, by not reading the file at all.
        let wanted =
            ((lane.formats.playback.rate as f32 * READAHEAD) as usize * channels).max(channels);
        let room = ring.free().min(wanted);

        if room < channels {
            continue;
        }

        let frames = room / channels;
        samples.clear();
        samples.resize(frames * channels, 0.0);

        // Silence where no take covers the transport, which is most of it: the
        // gaps between takes are as much a part of a lane as the takes are.
        for snippet in &track.takes {
            // Refused rather than played at the wrong speed, which is what the
            // lane draws it as.
            if snippet.rate != lane.formats.playback.rate {
                continue;
            }

            // **A take that is not as wide as where the lane feeds is folded, or
            // refused.** Reading it as it stands is not a mix of it: the file is
            // interleaved, so a stereo take read into a mono stride comes out
            // garbled and at half speed, and a mono take into a stereo one at
            // double. Refusing is the default, and it is the same answer a take
            // at the wrong sample rate already gets — silence with a reason on
            // the surface beats audio that is quietly wrong.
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
            let held = match lane.reader.take() {
                Some((id, reader)) if id == snippet.id => Some(reader),
                _ => None,
            };

            let mut reader = match held {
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

            if let Some(out) = samples.get_mut(into..into + len) {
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

            lane.reader = Some((snippet.id, reader));
        }

        // De-interleaved here rather than on the audio thread, since this is the
        // side that is allowed to spend the time.
        //
        // Into a buffer per channel that is kept between ticks, and a fixed
        // array of slices rather than a `Vec` of them. Building both fresh each
        // tick was two allocations per lane four times a second, which is the
        // kind of steady-state churn everything else on this path is careful not
        // to do.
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

/// Delete recordings nothing names any more.
///
/// Asked in one place rather than wherever a snippet is dropped, so that every
/// path which loses one — a cut whose half was removed, a track removed, a strip
/// unplugged — arrives at the same answer. A file is kept while *anything* names
/// it, which after a cut is two things.
fn reap(shared: &Shared) -> Result<()> {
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

        if named.contains(&wav) {
            continue;
        }

        if let Err(error) = files.storage().remove(&path) {
            tracing::warn!(?path, ?error, "Could not remove an unreferenced recording");
        }
    }

    // The rows for the files that have just gone. **After the files, not
    // before**: a row dropped first and a removal that then failed would leave
    // audio nothing names and nothing will ever come back for, where a file
    // dropped first and a row left behind is noticed the moment anything tries
    // to play it.
    //
    // A recording with no file yet is skipped by `orphaned_recordings` itself —
    // that is one being opened this very moment, whose take is a few
    // milliseconds from existing.
    for (recording_id, _) in state.orphaned_recordings() {
        state.remove_recording(recording_id);
    }

    Ok(())
}

/// Where takes are written, resolved from what is stored and what the platform
/// offers.
///
/// The setting overrules; an absent one is the data directory livemix picks for
/// itself. Answered here rather than in `api` because only the server can ask
/// the platform, and reported to clients rather than derived by them for the
/// same reason.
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
    ///
    /// A rig rather than the same twenty lines in every test, because what each
    /// of them is actually *about* is two or three of the lines after this.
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
                .and_then(|t| t.snippets.values().next().map(|s| (s.len, s.recording)))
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
    ///
    /// The one thing this feature is for, and it was broken in a way nothing
    /// else could have caught: `Store::work` was awaited as a `select!` arm, and
    /// [`Store::offload`] carries the lanes out to a blocking thread and back,
    /// so every time another arm won the race the WAV writer and the ring ends
    /// went with the dropped future. A ring end is handed out once, so it never
    /// came back — every take after the first tick was a row on screen and a
    /// file holding nothing but a header.
    ///
    /// This drives the disk side directly, with no audio thread and no graph:
    /// what the callback would have written into the ring is written here, which
    /// is all that end of it is.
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
            .and_then(|t| t.snippets.values().next().map(|s| s.len))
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
    ///
    /// This is the property the red lanes violated. A take is drawn as
    /// recording — tinted, and undraggable, because where it started is where
    /// the frames still arriving belong — until the disk side says it has
    /// stopped growing, and the only place that is said is the pass below. So a
    /// pass that does not run is a take that stays red for as long as the
    /// process does, which is what a dropped future left behind.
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
    ///
    /// The first of the two rules a take is governed by. It is worth a test of
    /// its own because the obvious implementation of the *second* rule — a take
    /// covers every frame from where it began — reaches for a take that should
    /// not exist.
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
    ///
    /// The second rule, and the one that is easy to get wrong: a strip that is
    /// not being fed is not walked at all, so it delivers no blocks — not even
    /// silent ones. A take that counted only what arrived stayed at nothing
    /// while the tape rolled, and anything captured later landed at the start of
    /// the file rather than where it was played.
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
    ///
    /// A take covers one contiguous stretch of the transport, and its length is
    /// measured from where it began: seek an hour forward while the tape is
    /// rolling and the rule that pads a take to the playhead would write an hour
    /// of silence into the file — in one blocking pass — and call the take an
    /// hour long. Backwards is the same fault the other way round: no padding at
    /// all, and everything captured after the seek laid down where the audio
    /// before it left off.
    ///
    /// So the playhead ceasing to be contiguous ends the take, exactly as
    /// disarming does, and what follows is a second take where the playhead now
    /// is. Which is also what a lane already does with what it has *read* ahead;
    /// see `Lane::generation`.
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
                    .map(|s| (s.at, s.len, s.recording))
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
    ///
    /// The two halves added rather than one replacing the other, which is what
    /// keeps a take aligned when a strip is fed intermittently.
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
    ///
    /// A punch-in. `begin` runs once, on the rising edge of record, so before
    /// this there was no path at all for a lane armed later — it recorded
    /// nothing until the transport had been stopped and started again.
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
    ///
    /// Which is what makes a punch a punch: two takes with a hole between them,
    /// rather than one take with a hole in it.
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
    ///
    /// The obvious property, and one worth pinning: the plumbing is a ring per
    /// track handed out once, so anything that mixes up which end belongs to
    /// which lane shows up here as one take filled and one empty.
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
    ///
    /// The lane decides where a take is heard — its target strip and its tap
    /// point — so a take that moved and went on being read into the lane it
    /// left is one playing through the wrong point of the wrong channel. This
    /// walks the whole disk side of that: record on one lane, move the take,
    /// and see which lane's ring the audio arrives in.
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
    ///
    /// The bug: a stereo take read into a mono lane is not a mix of it. The file
    /// is interleaved, so left and right land alternately down one channel and
    /// it plays garbled and at half speed — which is what feeding a lane into a
    /// channel of the wrong width used to do without a word anywhere.
    ///
    /// Both halves matter and are asserted together, because refusing is only
    /// the right default if there *is* a way through: silence with nothing to be
    /// done about it would be a feature that had taken something away.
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
    ///
    /// The disk fills a ring seconds ahead of the playhead, so a lane goes on
    /// playing what it was told to read until something says otherwise — and
    /// what says so is the lane's published arrangement. A move resolves a
    /// take's lane by looking it up, which can only answer the lane it is now
    /// in, so the one it came from has to be restated by name. Without that the
    /// take was heard from *both* lanes, at two different tap points, for as
    /// long as the read-ahead lasted.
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
    ///
    /// The one operation on the storage that *destroys* something, and the only
    /// thing standing between a mixer and a recordings directory that grows
    /// forever. Worth a test of its own because nothing else reaches it: it runs
    /// at startup and on the falling edge of record, so every other test here
    /// meets it with nothing to collect and passes without it having done
    /// anything at all.
    ///
    /// **A summary goes with the audio it summarises**, which is the other half
    /// of it: the two are kept for exactly as long as each other, or they drift
    /// apart.
    ///
    /// The case is the one the reaper is called for at startup — a run that
    /// ended badly enough to leave files behind — rather than a take somebody
    /// removed. A removed take is *still named*: it is one press from coming
    /// back, so `snippet_files` counts what the undo history can reach, and a
    /// reaper that collected it would make undo restore a row naming a file that
    /// had gone.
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

        rig.store.reap().await?;

        let left = files.storage().list(files.directory())?;

        assert_eq!(left.len(), 2, "the orphan's pair went and nothing else did");

        assert!(
            left.iter()
                .all(|p| p.to_string_lossy().contains(named.as_str())),
            "what is left is the take something names: {left:?}"
        );

        Ok(())
    }
}
