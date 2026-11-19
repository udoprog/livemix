//! The disk side of recording: rings in, files out, and back again.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context as _, Result};
use api::{MAX_CHANNELS, SnippetId, TrackId};
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::shared::Shared;

use super::Formats;
use super::file::{self, PeakWriter};
use super::midi;
use super::{Consumer, EventConsumer, EventProducer, Files, Producer};

/// How often the rings are drained and topped up.
const INTERVAL: Duration = Duration::from_millis(250);

/// How much of a playback ring is kept full, in seconds.
const READAHEAD: f32 = 0.75;

/// One take being written.
struct Recording {
    recording_id: api::RecordingId,
    snippet_id: SnippetId,
    stem: String,
    writing: Writing,
    frames: u64,
    at: u64,
    generation: u32,
    /// Compress to FLAC once finished, as the desk said when it started.
    compress: bool,
}

/// What a take being written is being written *into*, which is the one thing an
/// audio take and a MIDI take do not share.
#[allow(clippy::large_enum_variant)] // each is built once and moved, not stored in bulk
enum Writing {
    Audio {
        writer: file::TakeWriter,
        peaks: PeakWriter,
        published: usize,
        published_bucket: u32,
    },
    Midi {
        writer: midi::Writer,
    },
}

/// **Where one half of a lane's read-ahead has got to**, and what it read that
/// against. The two halves keep their own, because a lane doing both reads its
/// samples and its messages in separate passes that top up separate rings and
/// so run out at different places.
#[derive(Default)]
struct Cursor {
    generation: u32,
    played: u64,
    read_to: u64,
}

impl Cursor {
    /// Whether a seek or an edit says what was read is no longer what the lane
    /// plays, starting the read-ahead again from the playhead where it does.
    fn restart(&mut self, transport: &api::TransportState, arrangement: u64) -> bool {
        if self.generation == transport.generation && self.played == arrangement {
            return false;
        }

        self.generation = transport.generation;
        self.played = arrangement;
        self.read_to = transport.position;
        true
    }
}

/// A frame too large for an empty ring crosses in several passes. Its already
/// admitted prefix belongs to the same seek and arrangement as the read cursor.
#[derive(Default)]
struct NoteCursor {
    read: Cursor,
    written: usize,
}

/// One track's disk state. A lane capturing both kinds writes **two** takes at
/// once, one per kind, so each has a file, a snippet and a length of its own.
struct Lane {
    formats: Formats,
    capture: Option<Consumer>,
    capture_events: Option<EventConsumer>,
    playback: Option<Producer>,
    playback_events: Option<EventProducer>,
    writing_audio: Option<Recording>,
    writing_notes: Option<Recording>,
    /// Set once starting or writing the audio take just failed, so capture
    /// stops retrying the same broken writer every tick; cleared the moment
    /// this lane is not capturing, so the next take gets a fresh try. See
    /// [`capture_audio`].
    audio_failed: bool,
    /// The note-take counterpart of `audio_failed`. See [`capture_notes`].
    notes_failed: bool,
    audio: Cursor,
    notes: NoteCursor,
    readers: HashMap<String, file::Reader>,
    /// Take files already warned about as unreadable, so a missing file is
    /// logged once rather than on every tick; forgotten once the file reads
    /// again or no take on the lane plays it.
    unreadable: HashSet<String>,
    takes: HashMap<String, midi::Take>,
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
    events: Vec<u8>,
    faded: Vec<f32>,
    planar: [Vec<f32>; MAX_CHANNELS],
    folding: Vec<f32>,
    plan: HashMap<TrackId, LanePlan>,
    merge: Merge,
}

/// **One lane's read-ahead window, gathered from every take that overlaps it so
/// it can be put in frame order before it crosses.** The takes are walked in
/// recording order, which decides how the audio side layers a crossfade and
/// says nothing about when a message falls; the ring is read strictly in order
/// by a thread that stops at the first message it is not yet due to play, so
/// what crosses has to be sorted by frame or a punch-in stalls the take it
/// punched into.
#[derive(Default)]
struct Merge {
    spans: Vec<Span>,
    bytes: Vec<u8>,
}

/// Where one gathered message sits in [`Merge::bytes`], when it falls, and
/// which side of anything else on that frame it belongs on.
struct Span {
    frame: u64,
    rank: u8,
    kind: u32,
    start: u32,
    len: u32,
}

impl Merge {
    fn clear(&mut self) {
        self.spans.clear();
        self.bytes.clear();
    }

    fn push(&mut self, frame: u64, kind: u32, data: &[u8]) {
        let Ok(len) = u32::try_from(data.len()) else {
            return;
        };

        let Ok(start) = u32::try_from(self.bytes.len()) else {
            return;
        };

        let rank = midi::rank_of(kind, data);

        self.bytes.extend_from_slice(data);
        self.spans.push(Span {
            frame,
            rank,
            kind,
            start,
            len,
        });
    }

    fn data(&self, span: &Span) -> &[u8] {
        self.bytes
            .get(span.start as usize..)
            .and_then(|rest| rest.get(..span.len as usize))
            .unwrap_or_default()
    }
}

impl Store {
    pub(crate) fn new(shared: Shared) -> Self {
        let mut interval = time::interval(INTERVAL);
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
            let shared = self.shared.clone();
            blocking::spawn("take-player-io", move || super::player::poll(&shared)).await?;
            return Ok(());
        }

        self.sync_lanes();

        self.offload("track-io", move |shared, lanes, scratch| {
            capture(shared, &files, lanes, scratch)?;
            super::player::poll(shared);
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
            if !files.is_unset() {
                capture(shared, &files, lanes, scratch)?;
            }

            let state = shared.shared();

            for lane in lanes.values_mut() {
                for recording in [lane.writing_audio.take(), lane.writing_notes.take()]
                    .into_iter()
                    .flatten()
                {
                    finish_take(&state, &files, recording);
                }
            }

            Ok(())
        })
        .await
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
        super::compress::spawn_owed(&self.shared);
        result
    }

    /// Pick up rings for tracks that have them, and drop lanes that are gone.
    fn sync_lanes(&mut self) {
        let state = self.shared.shared();
        let exchange = self.shared.exchange();
        let files = state.track_files();

        let live: HashSet<TrackId> = state.tracks().lock().keys().copied().collect();

        self.lanes.retain(|id, lane| {
            if live.contains(id) {
                return true;
            }

            for recording in [lane.writing_audio.take(), lane.writing_notes.take()]
                .into_iter()
                .flatten()
            {
                finish_take(&state, &files, recording);
            }

            false
        });

        for &track_id in &live {
            // Claim under one lock even when the advertised format is equal:
            // a stream can be disabled and re-enabled between disk passes.
            let (formats, ends) = exchange.claim_disk(track_id);
            let Some(formats) = formats else {
                continue;
            };

            let lane = self.lanes.entry(track_id).or_insert_with(|| Lane {
                formats,
                capture: None,
                capture_events: None,
                playback: None,
                playback_events: None,
                writing_audio: None,
                writing_notes: None,
                audio_failed: false,
                notes_failed: false,
                audio: Cursor::default(),
                notes: NoteCursor::default(),
                readers: HashMap::new(),
                unreadable: HashSet::new(),
                takes: HashMap::new(),
            });

            let old = lane.formats;
            if old.capture.audio_format() != formats.capture.audio_format()
                || ends.capture.is_some()
            {
                if let Some(recording) = lane.writing_audio.take() {
                    finish_take(&state, &files, recording);
                }
                lane.capture = ends.capture;
            }
            if old.capture.notes_rate() != formats.capture.notes_rate()
                || ends.capture_events.is_some()
            {
                if let Some(recording) = lane.writing_notes.take() {
                    finish_take(&state, &files, recording);
                }
                lane.capture_events = ends.capture_events;
            }
            if old.playback.audio_format() != formats.playback.audio_format()
                || ends.playback.is_some()
            {
                lane.playback = ends.playback;
                lane.audio = Cursor::default();
                lane.readers.clear();
            }
            if old.playback.notes_rate() != formats.playback.notes_rate()
                || ends.playback_events.is_some()
            {
                lane.playback_events = ends.playback_events;
                lane.notes = NoteCursor::default();
                lane.takes.clear();
            }
            lane.formats = formats;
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

    let rolling = transport.captures();

    let started = file::now_millis();

    let armed: HashSet<TrackId> = {
        let tracks = state.tracks().lock();

        tracks
            .values()
            .filter(|t| t.state.armed)
            .map(|t| t.id)
            .collect()
    };

    for (&track_id, lane) in lanes.iter_mut() {
        let capturing = rolling && armed.contains(&track_id);

        if lane.formats.capture.audio {
            capture_audio(
                &state, files, track_id, lane, scratch, &transport, capturing, started,
            )?;
        }

        if lane.formats.capture.notes {
            capture_notes(
                &state, files, track_id, lane, scratch, &transport, capturing, started,
            )?;
        }
    }

    Ok(())
}

/// **Drain one lane's sample ring into the audio take it belongs to.** One half
/// of [`capture`]; the other is [`capture_notes`], and a lane capturing both
/// runs the two in turn against two takes that share nothing but a lane and a
/// playhead.
///
/// Also where a take too close to what a WAV's byte count can actually
/// describe is closed out and a fresh one opened in its place -- see
/// [`file::max_take_frames`] -- checked once per call against the take
/// already on the lane, before this call's own frames are added to it. Now
/// that RF64 can describe far more than the old 4 GiB, no ordinary session
/// reaches it; the check stays as the last-resort guard 47adc740 established,
/// not a routine occurrence. It is also enough for every frame that reaches a
/// take the ordinary way, one ring-bounded drain at a time, but not for the
/// unbounded run of silence the backdating below can write in a single call
/// if a take
/// falls far enough behind the playhead first; closing that gap too would
/// need the write to roll over mid-call, which nothing here does.
#[allow(clippy::too_many_arguments)]
fn capture_audio(
    state: &crate::shared::SharedState<'_>,
    files: &Files,
    track_id: TrackId,
    lane: &mut Lane,
    scratch: &mut Scratchpad,
    transport: &api::TransportState,
    capturing: bool,
    started: u64,
) -> Result<()> {
    let width = usize::from(lane.formats.capture.channels.max(1));
    let available = lane.capture.as_ref().map_or(0, |ring| ring.available());

    let seeked = lane
        .writing_audio
        .as_ref()
        .is_some_and(|take| take.generation != transport.generation);

    if !capturing {
        // A fresh take earns a fresh try, even if the last one on this lane
        // failed -- otherwise a single disk-full moment would silently stop
        // this track from ever recording again for the rest of the session.
        lane.audio_failed = false;
    }

    if let Some(take) = lane.writing_audio.as_ref()
        && let Writing::Audio { writer, .. } = &take.writing
        && take.frames >= writer.max_frames(lane.formats.capture.channels)
    {
        tracing::error!(
            stem = %take.stem,
            frames = take.frames,
            "A take reached its file's real size limit; closing it and \
             starting a new one on the same lane rather than let its header \
             wrap and corrupt the audio on read-back"
        );

        if let Some(recording) = lane.writing_audio.take() {
            finish_take(state, files, recording);
        }
    }

    if capturing && lane.writing_audio.is_none() && !lane.audio_failed {
        let at = transport
            .position
            .saturating_sub((available / width) as u64);

        lane.writing_audio = match start_take(
            state,
            files,
            track_id,
            at,
            started,
            lane.formats.capture,
            api::Signal::Audio,
            transport.generation,
        ) {
            Started::Recording(recording) => Some(recording),
            Started::Gone => None,
            Started::Failed => {
                lane.audio_failed = true;
                None
            }
        };
    }

    let Some(take) = lane.writing_audio.as_mut() else {
        if available > 0
            && let Some(ring) = lane.capture.as_mut()
        {
            scratch.samples.resize(available, 0.0);
            ring.drain(&mut scratch.samples);
        }

        return Ok(());
    };

    let Writing::Audio {
        writer,
        peaks,
        published,
        published_bucket,
    } = &mut take.writing
    else {
        return Ok(());
    };

    let arriving = if available > 0
        && let Some(ring) = lane.capture.as_mut()
    {
        scratch.samples.resize(available, 0.0);
        let taken = ring.drain(&mut scratch.samples);
        (taken / width) as u64
    } else {
        scratch.samples.clear();
        0
    };

    let block = &scratch.samples[..(arriving as usize) * width];

    if let Err(error) = write_capture(
        writer,
        peaks,
        &mut take.frames,
        width,
        transport,
        take.at,
        capturing,
        seeked,
        arriving,
        block,
    ) {
        lane.audio_failed = true;

        if let Some(recording) = lane.writing_audio.take() {
            fail_take(state, files, recording, error);
        }

        return Ok(());
    }

    let (bucket, channels) = peaks.shape();

    if bucket != *published_bucket {
        *published_bucket = bucket;
        *published = 0;
    }

    let closed = peaks.closed();

    if closed > *published {
        let (min, max) = peaks.since(*published);

        state.extend_peaks(take.snippet_id, bucket, channels, min, max);
        *published = closed;
    }

    state.extend_take(take.recording_id, take.snippet_id, take.frames, true);

    if (!capturing || seeked)
        && let Some(recording) = lane.writing_audio.take()
    {
        finish_take(state, files, recording);
    }

    Ok(())
}

/// **Write one capture pass to disk: the silence a punch-in backdates, then
/// the block just drained from the ring, then a flush.** The one place
/// [`capture_audio`] reaches storage, pulled out on its own so a write
/// failure -- disk full, EIO, permission -- is caught once here rather than
/// at three separate `?`s, none of which used to do anything but abort the
/// whole capture pass for every other lane too (see 9fe09084).
#[allow(clippy::too_many_arguments)]
fn write_capture(
    writer: &mut file::TakeWriter,
    peaks: &mut PeakWriter,
    frames: &mut u64,
    width: usize,
    transport: &api::TransportState,
    at: u64,
    capturing: bool,
    seeked: bool,
    arriving: u64,
    block: &[f32],
) -> Result<()> {
    if capturing && !seeked {
        let elapsed = transport.position.saturating_sub(at);
        let want = elapsed.saturating_sub(arriving);

        if want > *frames {
            let mut gap = want - *frames;

            const BLOCK: u64 = 4096;

            let silence = vec![0.0f32; BLOCK as usize * width];
            *frames += gap;

            while gap > 0 {
                let step = BLOCK.min(gap);
                let len = step as usize * width;

                writer.write(&silence[..len])?;

                peaks.push(&silence[..len]);
                gap -= step;
            }
        }
    }

    writer.write(block)?;
    peaks.push(block);
    *frames += arriving;

    writer.flush()
}

/// **Report or clear a live recording's problem**, logging only when it is
/// new or has changed kind -- the same "once per problem, not once per
/// retry" rule already applied to a persisting-configuration failure (see
/// `Shared::set_persist_problem` and its caller in `application.rs`), so a
/// disk that stays full logs one line rather than one every tick.
fn report_recording_problem(
    state: &crate::shared::SharedState<'_>,
    stem: &str,
    recording_id: api::RecordingId,
    problem: api::ActionRefusal,
    error: &anyhow::Error,
) {
    let previous = state.set_recording_problem(recording_id, Some(problem));

    if previous != Some(problem) {
        tracing::error!(stem, ?error, ?problem, "A take's recording failed");
    }
}

/// **Give up on a take whose writer just failed**, marking its recording
/// broken the same way a missing file already is (see
/// [`report_recording_problem`]) and closing it out, rather than retrying
/// the same broken writer every tick.
fn fail_take(
    state: &crate::shared::SharedState<'_>,
    files: &Files,
    recording: Recording,
    error: anyhow::Error,
) {
    report_recording_problem(
        state,
        &recording.stem,
        recording.recording_id,
        api::ActionRefusal::Failed,
        &error,
    );

    finish_take(state, files, recording);
}

/// **Drain one lane's event ring into the note take it belongs to.** The other
/// half of [`capture`]; see [`capture_audio`].
#[allow(clippy::too_many_arguments)]
fn capture_notes(
    state: &crate::shared::SharedState<'_>,
    files: &Files,
    track_id: TrackId,
    lane: &mut Lane,
    scratch: &mut Scratchpad,
    transport: &api::TransportState,
    capturing: bool,
    started: u64,
) -> Result<()> {
    let seeked = lane
        .writing_notes
        .as_ref()
        .is_some_and(|take| take.generation != transport.generation);

    if !capturing {
        lane.notes_failed = false;
    }

    // Drained before the take is opened: a take opens only once a drain holds
    // a message, at the earliest one's frame, so a pass in which nothing is
    // played leaves no take, and nothing stamped before the disk side's tick
    // reaches the lane is lost.
    scratch.events.clear();

    if let Some(ring) = lane.capture_events.as_mut() {
        ring.drain(&mut scratch.events);
    }

    if capturing
        && lane.writing_notes.is_none()
        && !lane.notes_failed
        && let Some(at) = midi::records(&scratch.events).map(|m| m.frame).min()
    {
        lane.writing_notes = match start_take(
            state,
            files,
            track_id,
            at,
            started,
            lane.formats.capture,
            api::Signal::Midi,
            transport.generation,
        ) {
            Started::Recording(recording) => Some(recording),
            Started::Gone => None,
            Started::Failed => {
                lane.notes_failed = true;
                None
            }
        };
    }

    let Some(take) = lane.writing_notes.as_mut() else {
        return Ok(());
    };

    if let Writing::Midi { writer } = &mut take.writing
        && let Err(error) = write_notes(writer, &scratch.events, take.at)
    {
        lane.notes_failed = true;

        if let Some(recording) = lane.writing_notes.take() {
            fail_take(state, files, recording, error);
        }

        return Ok(());
    }

    if capturing && !seeked {
        take.frames = transport.position.saturating_sub(take.at);
    }

    state.extend_take(take.recording_id, take.snippet_id, take.frames, true);

    if (!capturing || seeked)
        && let Some(recording) = lane.writing_notes.take()
    {
        finish_take(state, files, recording);
    }

    Ok(())
}

/// Write one drain of a lane's event ring into its note take, then flush --
/// the note-take counterpart of [`write_capture`].
fn write_notes(writer: &mut midi::Writer, events: &[u8], at: u64) -> Result<()> {
    for message in midi::records(events) {
        let Some(frame) = message.frame.checked_sub(at) else {
            continue;
        };

        writer.push(frame, message.kind, message.data)?;
    }

    writer.flush()
}

/// Close a take: write its audio, write its summary, and say it has stopped
/// growing. A failure finalizing the writer or storing the waveform summary
/// is marked the same way a failed start or write already is, rather than
/// only ever logged and dropped -- the take looked fine right up to the
/// moment it stopped, and finishing is the last chance to say otherwise.
fn finish_take(state: &crate::shared::SharedState<'_>, files: &Files, recording: Recording) {
    let Recording {
        recording_id,
        snippet_id,
        stem,
        writing,
        frames,
        compress,
        ..
    } = recording;

    let mut whole = true;

    match writing {
        Writing::Audio { writer, peaks, .. } => {
            let peaks = peaks.finish();

            if writer.clipped() {
                state.add_recording_history(
                    recording_id,
                    api::RecordingHistoryAction::Converted,
                    api::RecordingHistoryOutcome::Succeeded,
                    Some(api::RecordingHistoryDetail::Clipped),
                );
            }

            match writer.finalize() {
                Ok(()) => state.set_recording_unfinished(recording_id, false),
                Err(error) => {
                    whole = false;
                    report_recording_problem(
                        state,
                        &stem,
                        recording_id,
                        api::ActionRefusal::Failed,
                        &error,
                    );
                }
            }

            if let Err(error) = files
                .peaks_path(recording_id)
                .context("No waveform summary directory")
                .and_then(|path| file::store_peaks(files.storage(), &path, &peaks))
            {
                report_recording_problem(
                    state,
                    &stem,
                    recording_id,
                    api::ActionRefusal::Failed,
                    &error,
                );
            }
        }
        Writing::Midi { writer } => {
            if let Err(error) = writer.finalize() {
                report_recording_problem(
                    state,
                    &stem,
                    recording_id,
                    api::ActionRefusal::Failed,
                    &error,
                );
            }
        }
    }

    state.finish_recording(recording_id, snippet_id, frames);
    state.forget_live_peaks(snippet_id);

    if compress && whole && frames > 0 {
        state.owe_compression(recording_id);
    }
}

/// Start an audio take on every armed lane. A note take waits for its first
/// message; see [`capture_notes`].
fn begin(shared: &Shared, files: &Files, lanes: &mut HashMap<TrackId, Lane>) -> Result<()> {
    let state = shared.shared();
    let transport = state.transport().load();

    let started = file::now_millis();
    let at = transport.position;

    let armed: Vec<(TrackId, super::Format)> = {
        let tracks = state.tracks().lock();

        tracks
            .values()
            .filter(|t| t.state.armed)
            .filter_map(|t| {
                let formats = shared.exchange().formats(t.id)?;
                Some((t.id, formats.capture))
            })
            .collect()
    };

    for (track_id, format) in armed {
        let Some(lane) = lanes.get_mut(&track_id) else {
            continue;
        };

        // An explicit request to start recording earns a fresh try even if
        // an earlier attempt this same armed stretch failed.
        lane.audio_failed = false;
        lane.notes_failed = false;

        if format.audio && lane.writing_audio.is_none() {
            lane.writing_audio = match start_take(
                &state,
                files,
                track_id,
                at,
                started,
                format,
                api::Signal::Audio,
                transport.generation,
            ) {
                Started::Recording(recording) => Some(recording),
                Started::Gone => None,
                Started::Failed => {
                    lane.audio_failed = true;
                    None
                }
            };
        }
    }

    Ok(())
}

/// What trying to open a take found.
#[allow(clippy::large_enum_variant)] // each is built once and moved, not stored in bulk
enum Started {
    /// Recording under way.
    Recording(Recording),
    /// The track this would have gone on is gone -- not a failure, just
    /// lost the race with whatever removed it.
    Gone,
    /// The file itself could not be opened. Already marked broken through
    /// [`report_recording_problem`], and the recording and its take are
    /// left standing rather than removed, so an armed track that could not
    /// start looks broken instead of indistinguishable from one that never
    /// tried.
    Failed,
}

/// Open a take of one kind on one lane, at `at` on the transport. A lane
/// capturing both is called twice and gets two takes, because a take is one
/// file and the two kinds are not one file.
#[allow(clippy::too_many_arguments)]
fn start_take(
    state: &crate::shared::SharedState<'_>,
    files: &Files,
    track_id: TrackId,
    at: u64,
    started: u64,
    format: super::Format,
    signal: api::Signal,
    generation: u32,
) -> Started {
    let super::Format { rate, channels, .. } = format;

    let Some((recording_id, snippet_id)) =
        state.begin_recording(track_id, at, rate, signal, channels, started)
    else {
        return Started::Gone;
    };

    let source = state
        .recording(recording_id)
        .map(|recording| recording.name)
        .unwrap_or_default();
    let stem = file::named_stem(started, recording_id, &source);
    let take_format = state.tracks_config().take_format;
    let container = match take_format {
        api::TakeFormat::FlacRecorded => file::Container::Flac,
        api::TakeFormat::Wav | api::TakeFormat::FlacAfterStop => file::Container::Wav,
    };
    let name = super::take_file(recording_id, signal, container);
    let path = files.directory().join(&name);

    let opened = if signal.is_midi() {
        midi::create(files.storage(), &path, rate).map(|writer| Writing::Midi { writer })
    } else {
        file::create_take(files.storage(), &path, rate, channels, container).map(|writer| {
            Writing::Audio {
                writer,
                peaks: PeakWriter::new(channels),
                published: 0,
                published_bucket: file::PEAK_BUCKET,
            }
        })
    };

    let writing = match opened {
        Ok(writing) => writing,
        Err(error) => {
            // Named and finished rather than removed: an empty, finished
            // take with a problem mark already reads as broken (the same
            // way a take whose file turned out to hold no audio does), so
            // this looks like a failed recording instead of nothing having
            // happened at all.
            state.file_take(recording_id, name, stem.clone());
            report_recording_problem(
                state,
                &stem,
                recording_id,
                api::ActionRefusal::Failed,
                &error,
            );
            state.finish_recording(recording_id, snippet_id, 0);
            return Started::Failed;
        }
    };

    state.file_take(recording_id, name, stem.clone());

    if !signal.is_midi() && container == file::Container::Flac {
        state.set_recording_unfinished(recording_id, true);
    }

    Started::Recording(Recording {
        recording_id,
        snippet_id,
        stem,
        writing,
        frames: 0,
        at,
        generation,
        compress: !signal.is_midi() && take_format == api::TakeFormat::FlacAfterStop,
    })
}

/// What one lane needs read this tick, copied out from under the tracks lock.
#[derive(Default)]
struct LanePlan {
    arrangement: u64,
    fold: api::Fold,
    takes: Vec<TakePlan>,
}

/// What a recording is, as the reader needs it.
struct Source {
    file: String,
    rate: u32,
    signal: api::Signal,
    channels: u8,
    format: api::SampleFormat,
}

/// One take, as the reader needs it: where it sits, what it plays, and what to
/// open.
/// **One stretch of one recording to render**, which is one part of one take.
struct TakePlan {
    id: SnippetId,
    file: String,
    at: u64,
    offset: u64,
    len: u64,
    rate: u32,
    signal: api::Signal,
    channels: u8,
    format: api::SampleFormat,
    ord: u32,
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

    scratch.plan.retain(|id, _| lanes.contains_key(id));

    let recordings: HashMap<api::RecordingId, Source> = state
        .recordings()
        .lock()
        .values()
        .filter(|r| !r.removed)
        .map(|r| {
            (
                r.id,
                Source {
                    file: r.file.clone(),
                    rate: r.rate,
                    signal: r.signal,
                    channels: r.channels,
                    format: r.format,
                },
            )
        })
        .collect();

    {
        let tracks = state.tracks().lock();

        for track in tracks.values() {
            if !lanes.contains_key(&track.id) {
                continue;
            }

            let entry = scratch.plan.entry(track.id).or_default();

            entry.arrangement = track.arrangement.load(Ordering::Relaxed);
            entry.fold = track.fold;
            entry.takes.clear();

            entry.takes.extend(
                track
                    .snippets
                    .values()
                    .filter(|s| !s.recording && !s.muted)
                    .flat_map(|s| {
                        let parts = &s.parts;
                        let recordings = &recordings;

                        parts.iter().enumerate().filter_map(move |(at, part)| {
                            let source = recordings.get(&part.recording_id)?;

                            let over_before = at
                                .checked_sub(1)
                                .and_then(|before| parts.get(before))
                                .map(|before| before.end().saturating_sub(part.start))
                                .unwrap_or(0);

                            let over_after = parts
                                .get(at + 1)
                                .map(|after| part.end().saturating_sub(after.start))
                                .unwrap_or(0);

                            let shape_out = match parts.get(at + 1) {
                                Some(after) if over_after > 0 => after.shape,
                                _ => part.shape,
                            };

                            Some(TakePlan {
                                id: s.id,
                                file: source.file.clone(),
                                at: s.at.saturating_add(part.start),
                                offset: part.offset,
                                len: part.len,
                                rate: source.rate,
                                signal: source.signal,
                                channels: source.channels,
                                format: source.format,
                                ord: s.ord,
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

            entry.takes.sort_by_key(|s| (s.ord, s.at, s.id));
        }
    }

    let Scratchpad {
        samples,
        faded,
        planar,
        folding,
        plan,
        merge,
        ..
    } = scratch;

    for (&track_id, lane) in lanes.iter_mut() {
        let Some(track) = plan.get(&track_id) else {
            continue;
        };

        if lane.formats.playback.notes {
            play_events(files, lane, track, &transport, merge);
        }

        if !lane.formats.playback.audio {
            continue;
        }

        let Some(ring) = lane.playback.as_mut() else {
            continue;
        };

        let channels = usize::from(lane.formats.playback.channels.max(1));

        if lane.audio.restart(&transport, track.arrangement) {
            lane.readers.clear();
        }

        if !transport.playing {
            lane.audio.read_to = lane.audio.read_to.max(transport.position);
        }

        let wanted =
            ((lane.formats.playback.rate as f32 * READAHEAD) as usize * channels).max(channels);
        let room = ring.free().min(wanted);

        if room < channels {
            continue;
        }

        let frames = room / channels;
        samples.clear();
        samples.resize(frames * channels, 0.0);

        let mut last: Option<SnippetId> = None;

        for snippet in &track.takes {
            if snippet.signal.is_midi() || snippet.rate != lane.formats.playback.rate {
                continue;
            }

            let width = usize::from(snippet.channels.max(1));

            if width != channels && track.fold == api::Fold::Refuse {
                continue;
            }

            let from = snippet.at.max(lane.audio.read_to);
            let to = (snippet.at + snippet.len).min(lane.audio.read_to + frames as u64);

            if from >= to {
                continue;
            }

            let into = ((from - lane.audio.read_to) as usize) * channels;
            let len = ((to - from) as usize) * channels;

            let mut reader = match lane.readers.remove(&snippet.file) {
                Some(reader) => reader,
                None => {
                    let path = files.directory().join(&snippet.file);

                    match file::open(files.storage(), &path) {
                        Ok(reader) => reader,
                        Err(error) => {
                            if lane.unreadable.insert(snippet.file.clone()) {
                                tracing::warn!(?path, ?error, "Could not read a take");
                            }

                            continue;
                        }
                    }
                }
            };

            let offset = snippet.offset + (from - snippet.at);

            faded.clear();
            faded.resize(len, 0.0);

            if let Some(out) = faded.get_mut(..len) {
                let read = if width == channels {
                    file::read_frames(&mut reader, offset, snippet.format, out)
                } else {
                    file::fold_frames(&mut reader, offset, snippet.format, out, channels, folding)
                };

                match read {
                    Ok(_) => {
                        lane.unreadable.remove(&snippet.file);
                    }
                    Err(error) => {
                        if lane.unreadable.insert(snippet.file.clone()) {
                            let path = files.directory().join(&snippet.file);
                            tracing::warn!(?path, ?error, "Could not read a take");
                        }
                    }
                }
            }

            let plain = snippet.fade_in == 0 && snippet.fade_out == 0;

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

        lane.readers
            .retain(|file, _| track.takes.iter().any(|take| take.file == *file));
        lane.unreadable
            .retain(|file| track.takes.iter().any(|take| take.file == *file));

        for (c, out) in planar.iter_mut().take(channels).enumerate() {
            out.clear();
            out.extend(samples.iter().skip(c).step_by(channels).copied());
        }

        let blocks: [&[f32]; MAX_CHANNELS] =
            std::array::from_fn(|c| planar.get(c).map(Vec::as_slice).unwrap_or_default());

        ring.write(&blocks[..channels], frames);
        lane.audio.read_to += frames as u64;
    }

    Ok(())
}

/// **Top one MIDI lane's ring up from wherever the playhead is.**
///
/// The other half of [`play`], and shaped the same way: read ahead of the
/// playhead, never further ahead than [`READAHEAD`], and start again from the
/// playhead whenever a seek or an edit says what was read is no longer what the
/// lane plays. What crosses is the message stamped with the transport frame it
/// is due on, which is the same stamp a capture wrote.
///
/// Every take overlapping the window is gathered into `merge` and sorted before
/// anything crosses; see [`Merge`] for why the order the takes are walked in is
/// not the order their messages fall in.
///
/// A frame's messages cross together unless they exceed the entire ring. Only
/// that oversized case retains an in-frame cursor: waiting for room for the
/// whole frame could never progress, and retrying its prefix would double notes.
fn play_events(
    files: &Files,
    lane: &mut Lane,
    track: &LanePlan,
    transport: &api::TransportState,
    merge: &mut Merge,
) {
    let Lane {
        playback_events,
        takes,
        formats,
        notes,
        ..
    } = lane;

    let Some(ring) = playback_events.as_mut() else {
        return;
    };

    let NoteCursor {
        read: notes,
        written,
    } = notes;

    if notes.restart(transport, track.arrangement) {
        takes.clear();
        *written = 0;
    }

    if !transport.playing {
        // Do not abandon the unwritten suffix of a frame whose prefix already
        // crossed, even if the playhead passed it before playback was paused.
        if *written == 0 {
            notes.read_to = notes.read_to.max(transport.position);
        }
        return;
    }

    let ahead = ((formats.playback.rate as f32 * READAHEAD) as u64).max(1);
    let horizon = transport.position.saturating_add(ahead);

    if notes.read_to >= horizon {
        return;
    }

    let from = notes.read_to;

    merge.clear();

    for snippet in &track.takes {
        if !snippet.signal.is_midi() {
            continue;
        }

        let start = snippet.at.max(from);
        let end = snippet.at.saturating_add(snippet.len).min(horizon);

        if start >= end {
            continue;
        }

        let take = match takes.get(&snippet.file) {
            Some(take) => take,
            None => {
                let path = files.directory().join(&snippet.file);

                match midi::open(files.storage(), &path) {
                    Ok(take) => takes.entry(snippet.file.clone()).or_insert(take),
                    Err(error) => {
                        tracing::warn!(?path, ?error, "Could not read a MIDI take");
                        continue;
                    }
                }
            }
        };

        let offset = snippet.offset.saturating_add(start - snippet.at);
        let span = end - start;

        for message in take.range(offset, offset.saturating_add(span)) {
            let frame = start.saturating_add(message.frame.saturating_sub(offset));
            merge.push(frame, message.kind, message.data);
        }
    }

    merge.spans.sort_by_key(|s| (s.frame, s.rank));

    let mut reached = horizon;
    let mut at = 0;

    'frames: while let Some(rest) = merge.spans.get(at..).filter(|rest| !rest.is_empty()) {
        let Some(frame) = rest.first().map(|s| s.frame) else {
            break;
        };

        let group = rest.iter().take_while(|s| s.frame == frame).count();

        let wanted = rest
            .iter()
            .take(group)
            .map(|s| EventProducer::cost(s.len as usize))
            .fold(0usize, usize::saturating_add);

        if wanted <= ring.capacity() && ring.free() < wanted {
            reached = frame;
            break;
        }

        for (index, span) in rest.iter().take(group).enumerate().skip(*written) {
            if !ring.write(span.frame, span.kind, merge.data(span)) {
                reached = frame;
                break 'frames;
            }
            *written = index.saturating_add(1);
        }

        *written = 0;
        at = at.saturating_add(group);
    }

    notes.read_to = reached;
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

    use super::super::{Format, Formats, RING_SECONDS, Ring, wav};
    use super::{Store, file};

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
            signal: api::Signal::Audio,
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
    #[test]
    fn the_two_sides_of_a_crossing_hold_their_power() {
        const OVER: u64 = 400;

        let mut leaving = plan(0, 1_000);
        leaving.fade_out = OVER;

        let mut arriving = plan(1_000 - OVER, 1_000);
        arriving.fade_in = OVER;

        for step in 0..=OVER {
            let out = leaving.level(1_000 - OVER + step);
            let into = arriving.level(step);

            let power = out * out + into * into;

            assert!(
                (power - 1.0).abs() < 1e-4,
                "the crossing summed to {power} at {step} of {OVER}"
            );
        }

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
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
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
    #[tokio::test]
    async fn silencing_a_take_can_be_undone() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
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

        assert!(state.undo().await, "there was nothing to undo");
        assert!(!muted(&state), "undo did not bring the take back");

        assert!(state.redo().await, "there was nothing to redo");
        assert!(muted(&state), "redo did not silence it again");

        Ok(())
    }

    /// **Sliding a crossfade's seam clear of its neighbour does not part them.**
    #[tokio::test]
    async fn sliding_a_seam_clear_of_its_neighbour_keeps_the_take() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, _producer) = rig.track()?;
        let state = rig.shared.shared();

        let (first, second) = overlapping(&state, track_id);

        let joined = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join");

        assert_eq!(parts(&state, joined).len(), 2, "they did not join");

        state.slide_part(joined, 1, 1_000);

        assert_eq!(
            parts(&state, joined).len(),
            2,
            "sliding the seam clear parted them, and nothing asked it to"
        );

        assert_eq!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .map(|t| t.snippets.len()),
            Some(1),
            "one take became two without a press"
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

        assert!(parts(&state, second).is_empty());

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
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: 1_000,
        };

        let first = state
            .import_recording(api::RecordingId::random(), track_id, 0, &imported, 0)
            .expect("the first take");

        let second = state
            .import_recording(api::RecordingId::random(), track_id, 1_000, &imported, 0)
            .expect("the second take");

        state.move_snippet(second, 800, None);

        let kept = state
            .join_snippets(second, first, api::FadeShape::EqualPower)
            .expect("the two to join once they overlap");

        assert_eq!(parts(&state, kept), [(0, 1_000), (800, 1_000)]);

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
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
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
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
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
            audio: true,
            notes: false,
            channels: 2,
        };

        Formats {
            capture: format,
            playback: format,
        }
    }

    /// The audio thread's four ends of a lane that carries both kinds.
    struct Ends {
        capture: super::Producer,
        capture_events: super::EventProducer,
        playback: super::Consumer,
        playback_events: super::EventConsumer,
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
            let storage = std::sync::Arc::new(crate::storage::Memory::new());
            let shared = Shared::from_config(&config, storage)?;
            let state = shared.shared();

            state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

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

            self.shared.exchange().provision(track_id, stereo());

            let ends = self.shared.exchange().claim_audio(track_id);

            Ok((
                track_id,
                ends.capture.expect("the audio side's capture end"),
                ends.playback.expect("the audio side's playback end"),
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

        /// A lane whose point carries MIDI, and both ends of its message rings.
        fn midi_lane(
            &self,
        ) -> anyhow::Result<(TrackId, super::EventProducer, super::EventConsumer)> {
            let state = self.shared.shared();

            let track_id = state
                .add_track(Some(self.target), Insertion::PostFader)
                .expect("a track on the default bus");

            let format = Format {
                rate: 48_000,
                audio: false,
                notes: true,
                channels: 1,
            };

            self.shared.exchange().provision(
                track_id,
                Formats {
                    capture: format,
                    playback: format,
                },
            );

            let ends = self.shared.exchange().claim_audio(track_id);

            Ok((
                track_id,
                ends.capture_events.expect("the capture end"),
                ends.playback_events.expect("the playback end"),
            ))
        }

        /// **A lane that takes both kinds off its point and puts both back**,
        /// with all four ends the audio thread would hold.
        fn both_lane(&self) -> anyhow::Result<(TrackId, Ends)> {
            let state = self.shared.shared();

            let track_id = state
                .add_track(Some(self.target), Insertion::PostFader)
                .expect("a track on the default bus");

            let format = Format {
                rate: 48_000,
                audio: true,
                notes: true,
                channels: 2,
            };

            self.shared.exchange().provision(
                track_id,
                Formats {
                    capture: format,
                    playback: format,
                },
            );

            let ends = self.shared.exchange().claim_audio(track_id);

            Ok((
                track_id,
                Ends {
                    capture: ends.capture.expect("the sample capture end"),
                    capture_events: ends.capture_events.expect("the event capture end"),
                    playback: ends.playback.expect("the sample playback end"),
                    playback_events: ends.playback_events.expect("the event playback end"),
                },
            ))
        }

        /// What one file under the tracks directory holds, by extension.
        fn files_with(&self, extension: &str) -> anyhow::Result<Vec<std::path::PathBuf>> {
            let files = self.shared.shared().track_files();

            Ok(
                crate::tracks::tree::files(files.storage(), files.directory())
                    .into_iter()
                    .filter(|p| p.extension().is_some_and(|e| e == extension))
                    .collect(),
            )
        }

        /// Every WAV under the tracks directory.
        fn wavs(&self) -> anyhow::Result<Vec<std::path::PathBuf>> {
            self.files_with("wav")
        }
    }

    #[tokio::test]
    async fn capture_layout_writes_track_width_and_splits_active_audio_without_splitting_midi()
    -> anyhow::Result<()> {
        use crate::audio::control::{TrackScratch, refresh_tracks};
        use crate::mixer::testing::Rig as MixerRig;
        use api::{Direction, Fold, Kind, TrackAudioLayout};

        for kind in [Kind::Mono, Kind::Stereo] {
            for fold in [Fold::Refuse, Fold::Natural] {
                let mut rig = Rig::new()?;
                let client = rig.shared.notify_client();
                let state = rig.shared.shared();
                let port = state.add_port(Direction::Input, kind, true);
                let track = state
                    .add_track(Some(TrackTarget::Port { id: port }), Insertion::PreFader)
                    .unwrap();
                state.set_track_arm(track, true);
                state.set_track_capture(track, api::TrackCapture::Both);
                state.set_track_fold(track, fold);
                let mut mixer = MixerRig::builder().duration(64).mixed_input(kind).build();
                mixer.mixer.inputs[0].id = port;
                mixer.mixer.graph_rate = 48_000;
                mixer.set_transport(true, true);
                let mut scratch = TrackScratch::default();
                rig.rolling(true, true);
                rig.store.begin().await?;
                for (index, layout) in [
                    TrackAudioLayout::Mono,
                    TrackAudioLayout::Stereo,
                    TrackAudioLayout::None,
                ]
                .into_iter()
                .enumerate()
                {
                    state.set_track_config(
                        track,
                        api::ConfigField::AudioLayout.key(),
                        api::Value::i64(layout.to_stored()),
                    );
                    state.set_track_fold(track, fold);
                    refresh_tracks(&mut scratch, &mut mixer.mixer, &client, |_| {
                        Some((0, Direction::Input))
                    });
                    rig.store.work().await?;
                    mixer.feed(0, &[0.25; 64]);
                    mixer.feed_midi(0, &[(0, &[0x90, 60 + index as u8, 100])]);
                    mixer.cycle()?;
                    rig.at((index as u64 + 1) * 64);
                    rig.store.work().await?;
                }
                rig.rolling(false, false);
                rig.store.work().await?;
                let wavs = rig.wavs()?;
                assert_eq!(wavs.len(), 2);
                let files = state.track_files();
                let mut widths = Vec::new();
                for path in wavs {
                    let bytes = files.storage().read(&path)?;
                    let mut reader = wav::Reader::new(std::io::Cursor::new(bytes))?;
                    let width = usize::from(reader.spec().channels);
                    widths.push(width);
                    let samples = reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?;
                    assert_eq!(samples.len(), 64 * width);
                    let expected = if kind.channels() != width && fold == Fold::Refuse {
                        0.0
                    } else if kind.channels() == 2 && width == 1 {
                        0.5
                    } else {
                        0.25
                    };
                    assert!(
                        samples.iter().all(|&sample| sample == expected),
                        "{kind:?} -> {width}, {fold:?}: {samples:?}"
                    );
                }
                widths.sort();
                assert_eq!(widths, [1, 2]);
                let notes = rig.files_with(super::midi::MIDI)?;
                assert_eq!(notes.len(), 1);
                let take = super::midi::open(files.storage(), &notes[0])?;
                assert_eq!(
                    take.iter()
                        .map(|m| (m.frame, m.data.to_vec()))
                        .collect::<Vec<_>>(),
                    [
                        (0, vec![0x90, 60, 100]),
                        (64, vec![0x90, 61, 100]),
                        (128, vec![0x90, 62, 100])
                    ]
                );
            }
        }
        Ok(())
    }

    /// A take is created *and written to*.
    #[tokio::test]
    async fn a_take_is_written_and_not_merely_created() -> anyhow::Result<()> {
        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        shared.exchange().provision(track_id, stereo());

        let mut producer = shared.exchange().claim_audio(track_id).capture;
        let producer = producer.as_mut().expect("the audio side's end");

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        const FRAMES: usize = 512;
        let left = vec![0.25f32; FRAMES];
        let right = vec![-0.25f32; FRAMES];

        let mut written = 0u64;

        for _ in 0..8 {
            assert!(producer.write(&[&left, &right], FRAMES), "the ring took it");
            written += FRAMES as u64;
        }

        store.work().await?;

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

        let files = state.track_files();

        let mut wavs = crate::tracks::tree::files(files.storage(), files.directory())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "wav"))
            .collect::<Vec<_>>();

        assert_eq!(wavs.len(), 1, "one take, one file: {wavs:?}");

        let wav = wavs.pop().expect("the take's file");
        let size = files.storage().read(&wav)?.len() as u64;

        let audio = written * 2 * 4;

        assert!(
            size >= audio,
            "{} holds {size} bytes, which is less than the {audio} written",
            wav.display()
        );

        Ok(())
    }

    /// **A take passes the WAV format's old 4 GiB ceiling intact, upgraded to
    /// RF64, rather than being closed and rolled over.** Before RF64 existed
    /// this same fixture proved the opposite: a take had to be split before
    /// reaching 4 GiB, or `hound`'s header would wrap and corrupt the audio
    /// on read-back (47adc740). Now [`wav::Writer`] can describe a take of
    /// any size, so [`file::max_take_frames`] sits far above 4 GiB and never
    /// fires here -- this is the better test the card that raised it asked
    /// for. Drives an actual recording past 4 GiB the ordinary way, one
    /// ring-bounded drain at a time, the same path a multi-hour take on the
    /// live desk goes through.
    ///
    /// Writes past 4 GiB, so this is slow (tens of seconds) and needs a few
    /// GiB of scratch disk; run it explicitly.
    #[tokio::test]
    #[ignore = "writes several GiB to confirm a take passes 4 GiB intact as RF64; not part of the routine sweep"]
    async fn a_take_passes_four_gib_intact_as_rf64() -> anyhow::Result<()> {
        // `CARGO_TARGET_TMPDIR` is only set for integration test and bench
        // binaries, not a `--lib` unit test, and on this machine `temp_dir()`
        // (`/tmp`) is a tmpfs -- several GiB there is RAM, not disk. `/var/tmp`
        // is real disk wherever it exists; falling further back to
        // `temp_dir()` only costs RAM instead of failing outright.
        let base = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map(std::path::PathBuf::from)
            .or_else(|| Some(std::path::PathBuf::from("/var/tmp")).filter(|p| p.is_dir()))
            .unwrap_or_else(std::env::temp_dir);
        let dir = tempfile::Builder::new()
            .prefix("livemix-wav-rf64-fixture")
            .tempdir_in(base)?;

        let config = Config::new();
        let shared = Shared::for_fixture(
            &config,
            std::sync::Arc::new(crate::storage::Disk),
            dir.path().join("peaks"),
        )?;
        let state = shared.shared();

        state.set_tracks_directory(dir.path().to_path_buf());

        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        shared.exchange().provision(track_id, stereo());

        let mut producer = shared.exchange().claim_audio(track_id).capture;
        let producer = producer.as_mut().expect("the audio side's end");

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        let channels = 2u8;
        let bytes_per_frame = u64::from(channels) * 4;

        // Just past the WAV format's true 4 GiB ceiling -- the point at
        // which `hound` would have wrapped its header.
        let target_frames = u64::from(u32::MAX) / bytes_per_frame + 48_000 * 5;

        assert!(
            target_frames < file::max_take_frames(channels),
            "the fixture's own target should sit far under the raised cap, \
             or this test would be proving a split again, not the pass-through"
        );

        // One ring's worth per push -- the size a real capture ring ever
        // drains in one call, at RING_SECONDS.
        const CHUNK: usize = RING_SECONDS * 48_000;
        let left = vec![0.25f32; CHUNK];
        let right = vec![-0.25f32; CHUNK];

        let mut written = 0u64;

        while written <= target_frames {
            assert!(producer.write(&[&left, &right], CHUNK), "the ring took it");
            written += CHUNK as u64;
            store.work().await?;
        }

        state.transport().set_running(false, false);
        store.work().await?;

        let files = state.track_files();

        let mut wavs = crate::tracks::tree::files(files.storage(), files.directory())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "wav"))
            .collect::<Vec<_>>();

        assert_eq!(
            wavs.len(),
            1,
            "a take past the old 4 GiB ceiling should stay one file, not \
             split: {wavs:?}"
        );
        let wav = wavs.pop().expect("the take's file");

        let real_bytes = std::fs::metadata(&wav)?.len();
        assert!(
            real_bytes > u64::from(u32::MAX),
            "{wav:?} is {real_bytes} bytes, expected past the old 4 GiB \
             ceiling this test exists to cross"
        );

        let mut magic = [0u8; 4];
        {
            use std::io::Read;
            std::fs::File::open(&wav)?.read_exact(&mut magic)?;
        }
        assert_eq!(
            &magic, b"RF64",
            "{wav:?} is past 4 GiB and should have upgraded to RF64, not \
             stayed a plain RIFF file"
        );

        let mut reader = file::open(files.storage(), &wav)?;
        let declared_frames = reader.duration();
        let declared_bytes = declared_frames * bytes_per_frame;

        assert!(
            declared_frames >= target_frames,
            "{wav:?} declares {declared_frames} frames, short of the \
             {target_frames} this take was driven past"
        );

        assert!(
            real_bytes.abs_diff(declared_bytes) < 4096,
            "{wav:?} declares {declared_bytes} bytes of audio against \
             {real_bytes} actually on disk -- exactly the gap a wrapped \
             header would leave"
        );

        let mut buf = vec![0.0f32; 4_096 * usize::from(channels)];
        let mut read_frames = 0u64;

        loop {
            let read = file::read_frames(
                &mut reader,
                read_frames,
                api::SampleFormat::Float32,
                &mut buf,
            )?;

            if read == 0 {
                break;
            }

            read_frames += read as u64;
        }

        assert_eq!(
            read_frames, declared_frames,
            "{wav:?} read back short of its own declared length -- a take \
             this size should stay fully readable, not truncate the way a \
             wrapped header used to"
        );

        Ok(())
    }

    /// **A take stops being a take when the tape stops.**
    #[tokio::test]
    async fn a_take_ends_when_the_tape_stops() -> anyhow::Result<()> {
        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let state = shared.shared();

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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let state = shared.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let bus_id = *config.buses.keys().next().expect("a default bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), Insertion::PostFader)
            .expect("a track on the default bus");

        state.set_track_arm(track_id, true);
        state.set_strip_record(target, true);

        shared.exchange().provision(track_id, stereo());
        let mut producer = shared.exchange().claim_audio(track_id).capture;
        let producer = producer.as_mut().expect("the audio side's end");

        state.transport().set_running(true, true);

        let mut store = Store::new(shared.clone());
        store.begin().await?;

        let block = vec![0.5f32; 256];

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

        rig.rolling(true, true);
        rig.store.begin().await?;

        rig.at(48_000);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 0, "no take on a disarmed lane");
        assert!(rig.wavs()?.is_empty(), "and no file either");
        Ok(())
    }

    #[tokio::test]
    async fn recorded_audio_and_midi_takes_keep_their_starting_strip_name() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let rig = Rig::new()?;
        let (audio_track, mut samples) = rig.track()?;
        let (midi_track, mut events, _out) = rig.midi_lane()?;
        let mut rig = rig;
        let state = rig.shared.shared();
        let TrackTarget::Bus { id } = rig.target else {
            unreachable!()
        };
        state.set_bus_config(
            id,
            api::ConfigField::Name.key(),
            api::Value::from(String::from("Vocal")),
        );
        for track_id in [audio_track, midi_track] {
            state.set_track_tap(
                track_id,
                Some(rig.target),
                Insertion::PreFaderEffects,
                api::ChannelMap::AUTO,
            );
            state.set_track_arm(track_id, true);
        }

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed(&mut samples, 480);
        assert!(events.write(0, MIDI, &[0x90, 60, 100]));
        assert!(events.write(240, MIDI, &[0x80, 60, 0]));
        rig.at(480);
        rig.store.work().await?;

        state.set_bus_config(
            id,
            api::ConfigField::Name.key(),
            api::Value::from(String::from("Renamed")),
        );
        state.set_track_tap(
            audio_track,
            Some(rig.target),
            Insertion::PostFader,
            api::ChannelMap::AUTO,
        );
        rig.rolling(false, false);
        rig.store.work().await?;

        let names = state.library_recordings();
        assert_eq!(names.len(), 2, "one finished file of each kind");
        for recording in &names {
            assert!(recording.name.ends_with("-Vocal"), "{}", recording.name);
            assert_eq!(
                api::written_stem(&recording.name),
                Some((recording.recording_id, "Vocal")),
                "the name is the stamp, the id and the strip alone"
            );
        }
        assert_eq!(rig.wavs()?.len(), 1);
        assert_eq!(rig.files_with(super::midi::MIDI)?.len(), 1);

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

        rig.at(24_000);
        rig.store.work().await?;
        assert_eq!(rig.take(track_id), Some((24_000, true)));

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

        rig.at(24_000);
        rig.store.work().await?;
        assert_eq!(rig.take(track_id), Some((24_000, true)));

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

        assert_eq!(at, 480_000 - 1_000, "anchored where the audio begins");
        Ok(())
    }

    /// **A note take opens where its earliest message was stamped**, not at the
    /// playhead the disk side happened to reach. The audio thread stamps from
    /// the moment `Captures::poll` sees the lane armed; the store does not open
    /// the take until its next tick, 250 ms later. A take opened at the
    /// playhead dropped everything in between through
    /// `message.frame.checked_sub(take.at)` - and dropped it asymmetrically, so
    /// a note struck inside the window and released after it kept the release
    /// and lost the strike, which `Take::paired` reads as a note that is not
    /// there. This is `arming_during_a_pass_opens_a_take_there` for notes.
    #[tokio::test]
    async fn a_note_take_opens_where_its_earliest_message_was_stamped() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let mut rig = Rig::new()?;
        let (track_id, mut into, _out) = rig.midi_lane()?;

        let state = rig.shared.shared();

        rig.rolling(true, true);
        rig.store.begin().await?;

        rig.at(480_000);
        state.set_track_arm(track_id, true);

        // Stamped before the store's tick reaches the lane, which is every
        // message of the first quarter second of any take.
        assert!(into.write(479_000, MIDI, &[0x90, 60, 100]));
        assert!(into.write(479_500, MIDI, &[0x80, 60, 0]));

        rig.store.work().await?;

        let at = state
            .tracks()
            .lock()
            .get(&track_id)
            .and_then(|t| t.snippets.values().next().map(|s| s.at))
            .expect("a take");

        assert_eq!(
            at, 479_000,
            "the take was anchored at the playhead, so everything stamped \
             before the store got to it was thrown away"
        );

        Ok(())
    }

    /// **An armed pass in which nothing is played leaves no note take**, on a
    /// lane taking notes alone and on one taking both, whose audio take still
    /// opens at record start.
    #[tokio::test]
    async fn an_armed_pass_with_no_messages_leaves_no_note_take() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (notes, _into, _out) = rig.midi_lane()?;
        let (both, _ends) = rig.both_lane()?;

        let state = rig.shared.shared();
        state.set_track_arm(notes, true);
        state.set_track_arm(both, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        for seconds in 1..=3 {
            rig.at(seconds * 48_000);
            rig.store.work().await?;
        }

        assert!(rig.store.lanes[&notes].writing_notes.is_none());
        assert!(rig.store.lanes[&both].writing_notes.is_none());
        assert!(rig.store.lanes[&both].writing_audio.is_some());

        rig.rolling(false, false);
        rig.store.work().await?;

        assert_eq!(rig.takes(notes), 0, "no take on the notes-only lane");
        assert_eq!(rig.takes(both), 1, "only the audio take on the both lane");

        let midi = state
            .recordings()
            .lock()
            .values()
            .filter(|r| r.signal == api::Signal::Midi)
            .count();

        assert_eq!(midi, 0, "no note recording");
        assert!(rig.files_with(super::midi::MIDI)?.is_empty(), "no .lmid");
        assert_eq!(rig.wavs()?.len(), 1);

        Ok(())
    }

    /// **A message played seconds into an armed pass opens the note take
    /// there**, on both kinds of lane, and is recorded at the take's start.
    #[tokio::test]
    async fn a_note_take_opens_at_a_message_played_seconds_into_the_pass() -> anyhow::Result<()> {
        const MIDI: u32 = 2;
        const PLAYED: u64 = 2 * 48_000 + 1_000;

        let mut rig = Rig::new()?;
        let (notes, mut into, _out) = rig.midi_lane()?;
        let (both, mut ends) = rig.both_lane()?;

        let state = rig.shared.shared();
        state.set_track_arm(notes, true);
        state.set_track_arm(both, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        for seconds in 1..=2 {
            rig.at(seconds * 48_000);
            rig.store.work().await?;
        }

        assert_eq!(rig.takes(notes), 0);
        assert_eq!(rig.takes(both), 1);

        for ring in [&mut into, &mut ends.capture_events] {
            assert!(ring.write(PLAYED, MIDI, &[0x90, 60, 100]));
            assert!(ring.write(PLAYED + 2_400, MIDI, &[0x80, 60, 0]));
        }

        rig.at(3 * 48_000);
        rig.store.work().await?;

        let places = |track_id: TrackId| {
            let tracks = state.tracks().lock();
            let mut at = tracks[&track_id]
                .snippets
                .values()
                .map(|s| s.at)
                .collect::<Vec<_>>();
            at.sort();
            at
        };

        assert_eq!(places(notes), [PLAYED]);
        assert_eq!(places(both), [0, PLAYED], "audio at record start");

        rig.rolling(false, false);
        rig.store.work().await?;

        let written = rig.files_with(super::midi::MIDI)?;
        assert_eq!(written.len(), 2, "one .lmid per lane");

        for path in &written {
            let take = super::midi::open(state.track_files().storage(), path)?;

            assert_eq!(
                take.iter()
                    .map(|m| (m.frame, m.data.to_vec()))
                    .collect::<Vec<_>>(),
                [(0, vec![0x90, 60, 100]), (2_400, vec![0x80, 60, 0])],
                "{path:?} did not record what was played from its start"
            );
        }

        Ok(())
    }

    #[tokio::test]
    async fn disabling_midi_capture_preserves_the_audio_take_and_queued_samples()
    -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track, mut ends) = rig.both_lane()?;
        rig.shared.shared().set_track_arm(track, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut ends.capture, 512, 0.25);
        rig.at(512);
        rig.store.work().await?;
        let original = rig.store.lanes[&track]
            .writing_audio
            .as_ref()
            .unwrap()
            .snippet_id;

        // Samples queued before the toggle and written after it must reach
        // the same consumer. Keeping only the file would silently lose these.
        Rig::feed_with(&mut ends.capture, 256, 0.5);
        let mut formats = rig.store.lanes[&track].formats;
        formats.capture.notes = false;
        rig.shared.exchange().provision(track, formats);
        let replacement = rig.shared.exchange().claim_audio(track);
        assert!(replacement.capture.is_none(), "audio producer was replaced");
        assert!(
            replacement.playback.is_none(),
            "audio playback was replaced"
        );
        assert!(
            replacement.playback_events.is_none(),
            "MIDI playback was replaced"
        );
        Rig::feed_with(&mut ends.capture, 256, 0.5);
        rig.at(1024);
        rig.store.work().await?;
        let lane = &rig.store.lanes[&track];
        assert_eq!(lane.writing_audio.as_ref().unwrap().snippet_id, original);
        assert!(lane.writing_notes.is_none());
        assert_eq!(rig.takes(track), 1);

        rig.rolling(false, false);
        rig.store.work().await?;
        assert!(rig.store.lanes[&track].writing_audio.is_none());
        let files = rig.shared.shared().track_files();
        let state = rig.shared.shared();
        let audio_id = state
            .recordings()
            .lock()
            .values()
            .find(|recording| recording.signal == api::Signal::Audio)
            .unwrap()
            .id;
        assert!(
            files.storage().exists(&files.peaks_path(audio_id).unwrap()),
            "finishing live audio stores its identifier summary"
        );
        let wavs = rig.files_with("wav")?;
        assert_eq!(wavs.len(), 1);
        let bytes = files.storage().read(&wavs[0])?;
        let mut reader = wav::Reader::new(std::io::Cursor::new(bytes))?;
        let samples = reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?;
        assert_eq!(samples.len(), 2048);
        assert!(samples[..1024].iter().all(|&sample| sample == 0.25));
        assert!(samples[1024..].iter().all(|&sample| sample == 0.5));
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

    /// **With the desk set to FLAC, a take is compressed once it stops**, and
    /// the lane plays it from the FLAC. With the setting left alone it stays a
    /// WAV.
    #[tokio::test]
    async fn a_take_is_compressed_after_stop_when_the_desk_says_flac() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let shared = rig.shared.clone();
        let state = shared.shared();
        let (wav_lane, mut wav_in, _) = rig.lane()?;

        state.set_track_arm(wav_lane, true);
        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;
        Rig::feed_with(&mut wav_in, 4_800, 0.25);
        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;
        state.set_track_arm(wav_lane, false);

        let config = api::TracksConfig {
            take_format: api::TakeFormat::FlacAfterStop,
            ..state.tracks_config()
        };
        state.set_config(api::TracksConfig::KEY, config.encode().expect("encodes"));

        let (flac_lane, mut flac_in, mut flac_out) = rig.lane()?;
        state.set_track_arm(flac_lane, true);
        rig.seek(0);
        rig.rolling(true, true);
        rig.store.begin().await?;
        Rig::feed_with(&mut flac_in, 4_800, 0.25);
        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let file_of = |lane| {
            let snippet = rig.snippet(lane).expect("a take");
            let (_, file, ..) = state.snippet_export(snippet).expect("a finished take");
            file
        };

        let mut file = file_of(flac_lane);

        for _ in 0..200 {
            if file.ends_with(".flac") {
                break;
            }

            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            file = file_of(flac_lane);
        }

        assert!(file.ends_with(".flac"), "still {file}");
        assert!(file_of(wav_lane).ends_with(".wav"));

        let files = state.track_files();
        assert!(files.storage().exists(&files.directory().join(&file)));
        assert!(
            !files
                .storage()
                .exists(&files.directory().join(&file).with_extension("wav")),
            "its WAV is gone"
        );

        state.set_track_arm(flac_lane, false);
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;
        assert!(Rig::heard(&mut flac_out), "the lane plays the FLAC");
        Ok(())
    }

    /// **With the desk set to record FLAC, a take is written as a FLAC from
    /// its first frame**, an over is cut off at full scale and noted on the
    /// recording, and the lane plays it back.
    #[tokio::test]
    async fn a_take_is_recorded_straight_to_flac_and_its_overs_clipped() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let shared = rig.shared.clone();
        let state = shared.shared();

        let config = api::TracksConfig {
            take_format: api::TakeFormat::FlacRecorded,
            ..state.tracks_config()
        };
        state.set_config(api::TracksConfig::KEY, config.encode().expect("encodes"));

        let (lane, mut input, mut output) = rig.lane()?;
        state.set_track_arm(lane, true);
        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;
        Rig::feed_with(&mut input, 6_000, 0.25);
        rig.at(6_000);
        rig.store.work().await?;

        let (recording_id, file) = state
            .recordings()
            .lock()
            .values()
            .map(|recording| (recording.id, recording.file.clone()))
            .next()
            .expect("a recording");
        assert!(file.ends_with(".flac"), "recording into {file}");
        assert!(
            state.recording(recording_id).unwrap().unfinished,
            "marked unfinished while it records"
        );

        let snippet = rig.snippet(lane).expect("a take");
        let (_, _, _, _, max) = state
            .live_peaks(snippet, file::PEAK_BUCKET, 0, 4)
            .expect("live peaks while recording");
        assert!(
            max.iter().any(|&peak| peak == 0.25),
            "the waveform grows while it records: {max:?}"
        );

        Rig::feed_with(&mut input, 4_000, 1.5);
        rig.at(10_000);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let files = state.track_files();
        let path = files.directory().join(&file);
        let mut reader = file::open(files.storage(), &path)?;
        assert_eq!(reader.duration(), 10_000);

        let mut samples = vec![0.0; 10_000 * 2];
        let read = file::read_frames(&mut reader, 0, api::SampleFormat::Float32, &mut samples)?;
        assert_eq!(read, 10_000);
        assert_eq!(samples[0], 0.25);
        assert_eq!(samples[6_000 * 2 - 1], 0.25);
        let full = ((1 << 23) - 1) as f32 / (1 << 23) as f32;
        assert_eq!(samples[6_000 * 2], full, "an over is cut off at full scale");
        assert_eq!(samples[10_000 * 2 - 1], full);

        let listed = state
            .library_recordings()
            .into_iter()
            .find(|recording| recording.recording_id == recording_id)
            .expect("listed");
        assert!(listed.clipped, "the take says it was clipped");
        assert!(
            !state.recording(recording_id).unwrap().unfinished,
            "finished, it is no longer marked"
        );
        assert!(!listed.too_loud);
        assert!(
            !files.storage().exists(&path.with_extension("wav")),
            "no WAV is ever written"
        );

        state.set_track_arm(lane, false);
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;
        assert!(Rig::heard(&mut output), "the lane plays the FLAC");
        Ok(())
    }

    /// **A take recorded straight to FLAC that never goes over is not noted
    /// as clipped.**
    #[tokio::test]
    async fn a_flac_take_within_full_scale_is_not_noted_as_clipped() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let shared = rig.shared.clone();
        let state = shared.shared();

        let config = api::TracksConfig {
            take_format: api::TakeFormat::FlacRecorded,
            ..state.tracks_config()
        };
        state.set_config(api::TracksConfig::KEY, config.encode().expect("encodes"));

        let (lane, mut input, _) = rig.lane()?;
        state.set_track_arm(lane, true);
        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;
        Rig::feed_with(&mut input, 4_800, 1.0);
        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let recording = state
            .recordings()
            .lock()
            .values()
            .next()
            .cloned()
            .expect("a recording");
        assert!(recording.file.ends_with(".flac"));
        assert!(!recording.clipped(), "full scale itself is not an over");
        assert!(recording.history.is_empty());
        Ok(())
    }

    /// **A take dragged to another lane plays back on that lane.**
    #[tokio::test]
    async fn a_take_moved_between_lanes_plays_on_the_new_one() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (first, mut one, mut from_first) = rig.lane()?;
        let (second, _two, mut from_second) = rig.lane()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(first, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut one, 4_800, 0.5);
        rig.at(4_800);
        rig.store.work().await?;

        rig.rolling(false, false);
        rig.store.work().await?;

        let snippet_id = rig.snippet(first).expect("a take on the first lane");

        rig.shared
            .shared()
            .move_snippet(snippet_id, 0, Some(second));
        assert_eq!(rig.snippet(second), Some(snippet_id), "it moved");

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

    #[tokio::test]
    async fn take_mapping_follows_playback_layout_for_matching_refused_and_natural_widths()
    -> anyhow::Result<()> {
        for source_width in [1u8, 2] {
            let mut rig = Rig::new()?;
            let (id, mut capture, playback) = rig.lane()?;
            let mut formats = stereo();
            formats.capture.channels = source_width;
            rig.shared.exchange().provision(id, formats);
            if let Some(new) = rig.shared.exchange().claim_audio(id).capture {
                capture = new;
            }
            rig.shared.shared().set_track_arm(id, true);
            rig.rolling(true, true);
            rig.store.begin().await?;
            let samples = vec![0.5; 4800];
            let channels = vec![samples.as_slice(); usize::from(source_width)];
            assert!(capture.write(&channels, samples.len()));
            rig.at(4800);
            rig.store.work().await?;
            rig.rolling(false, false);
            rig.store.work().await?;
            let mut playback = Some(playback);
            for layout in [
                api::TrackAudioLayout::Stereo,
                api::TrackAudioLayout::Mono,
                api::TrackAudioLayout::None,
                api::TrackAudioLayout::Stereo,
            ] {
                rig.shared.shared().set_track_config(
                    id,
                    api::ConfigField::AudioLayout.key(),
                    api::Value::i64(layout.to_stored()),
                );
                formats.playback.channels = layout.channels();
                formats.playback.audio = layout.channels() != 0;
                rig.shared.exchange().provision(id, formats);
                if let Some(new) = rig.shared.exchange().claim_audio(id).playback {
                    playback = Some(new);
                }
                if !formats.playback.audio {
                    playback = None;
                }
                for fold in [api::Fold::Refuse, api::Fold::Natural] {
                    rig.shared.shared().set_track_fold(id, fold);
                    rig.seek(0);
                    rig.rolling(true, false);
                    rig.store.work().await?;
                    let audible = playback.as_mut().is_some_and(Rig::heard);
                    assert_eq!(
                        audible,
                        layout.channels() != 0
                            && (layout.channels() == source_width || fold == api::Fold::Natural),
                        "source {source_width}, layout {layout:?}, fold {fold:?}"
                    );
                }
            }
        }
        Ok(())
    }

    /// **A take that does not fit where the lane is heard is refused while the
    /// lane is set not to fold, and folded once it is told to fold.**
    #[tokio::test]
    async fn a_take_wider_than_its_lane_is_refused_until_it_is_folded() -> anyhow::Result<()> {
        let rig = Rig::new()?;
        let (track_id, mut into, mut out) = rig.lane()?;
        let mut rig = rig;

        rig.shared.shared().set_track_arm(track_id, true);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut into, 4_800, 0.5);
        rig.at(4_800);
        rig.store.work().await?;

        rig.rolling(false, false);
        rig.store.work().await?;

        rig.shared
            .shared()
            .set_track_fold(track_id, api::Fold::Refuse);

        rig.shared.exchange().provision(
            track_id,
            Formats {
                capture: Format {
                    rate: 48_000,
                    audio: true,
                    notes: false,
                    channels: 2,
                },
                playback: Format {
                    rate: 48_000,
                    audio: true,
                    notes: false,
                    channels: 1,
                },
            },
        );

        let mono = rig.shared.exchange().claim_audio(track_id).playback;
        let mut out_mono = mono.expect("the audio side's playback end for the new ring");

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        assert!(
            !Rig::heard(&mut out_mono),
            "a take twice the width of its lane is not played at all"
        );

        rig.shared
            .shared()
            .set_track_fold(track_id, api::Fold::Natural);

        rig.seek(0);
        rig.store.work().await?;

        assert!(
            Rig::heard(&mut out_mono),
            "and is summed down once the lane has been told to fold"
        );

        assert!(!Rig::heard(&mut out));

        Ok(())
    }

    /// **A take whose file is gone is reported once, not on every tick**, however
    /// long the transport plays over it or wherever it seeks to.
    #[tokio::test]
    async fn a_missing_take_is_reported_once() -> anyhow::Result<()> {
        let tap = logging::tap();

        let rig = Rig::new()?;
        let (track_id, _into, mut out) = rig.lane()?;
        let mut rig = rig;
        let state = rig.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: 480_000,
        };

        let recording_id = api::RecordingId::random();
        state
            .import_recording(recording_id, track_id, 0, &imported, 0)
            .expect("a take on the lane");

        let file = state
            .recording(recording_id)
            .map(|r| r.file)
            .expect("the take's recording");

        rig.seek(0);
        rig.rolling(true, false);

        for tick in 0..8u64 {
            if tick == 4 {
                rig.seek(0);
            } else {
                rig.at(tick * 4_800);
            }

            rig.store.work().await?;
            Rig::heard(&mut out);
        }

        let reported = tap
            .entries()
            .iter()
            .filter(|entry| {
                entry.message.contains("Could not read a take") && entry.message.contains(&file)
            })
            .count();

        assert_eq!(
            reported, 1,
            "the missing take {file} was reported {reported} times"
        );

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

        let (recording_id, snippet_id) = state
            .begin_recording(first, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let was_first = arrangement(first);
        let was_second = arrangement(second);

        state.move_snippet(snippet_id, 0, Some(second));

        assert_ne!(arrangement(first), was_first, "the lane it left");
        assert_ne!(arrangement(second), was_second, "and the one it arrived on");

        Ok(())
    }

    /// **A lane on a MIDI point records to a file of messages, and plays it
    /// back**: one file rather than a WAV and a summary, stamped in the frames
    /// of the take rather than the frames of the tape.
    #[tokio::test]
    async fn a_midi_lane_records_a_take_and_plays_it_back() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let mut rig = Rig::new()?;
        let (track_id, mut into, mut out) = rig.midi_lane()?;

        let state = rig.shared.shared();
        state.set_track_arm(track_id, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        assert!(into.write(0, MIDI, &[0x90, 60, 100]));
        assert!(into.write(2_400, MIDI, &[0x80, 60, 0]));

        rig.at(4_800);
        rig.store.work().await?;

        assert_eq!(rig.take(track_id), Some((4_800, true)));
        assert!(rig.wavs()?.is_empty(), "no audio was written");

        rig.rolling(false, false);
        rig.store.work().await?;

        assert_eq!(rig.take(track_id), Some((4_800, false)));

        let written = rig.files_with(super::midi::MIDI)?;
        assert_eq!(written.len(), 1);

        let take = super::midi::open(
            state.track_files().storage(),
            written.first().expect("the take that was written"),
        )?;

        assert_eq!(
            take.iter()
                .map(|m| (m.frame, m.data.to_vec()))
                .collect::<Vec<_>>(),
            [(0, vec![0x90, 60, 100]), (2_400, vec![0x80, 60, 0])],
            "stamped from the start of the take, not the start of the tape"
        );

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        assert_eq!(
            super::midi::records(&bytes)
                .map(|m| (m.frame, m.data.to_vec()))
                .collect::<Vec<_>>(),
            [(0, vec![0x90, 60, 100]), (2_400, vec![0x80, 60, 0])],
            "and back out stamped where the take sits on the tape"
        );

        Ok(())
    }

    /// **One armed lane taking both kinds writes two takes, and plays both of
    /// them back at the same position.** They are two takes rather than one
    /// take of two files: a take is one recording, and the two kinds are two
    /// files, two lengths and two rows.
    #[tokio::test]
    async fn a_lane_taking_both_writes_a_take_of_each_and_plays_them() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let mut rig = Rig::new()?;
        let (track_id, mut ends) = rig.both_lane()?;

        let state = rig.shared.shared();
        state.set_track_arm(track_id, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed(&mut ends.capture, 4_800);
        assert!(ends.capture_events.write(0, MIDI, &[0x90, 60, 100]));
        assert!(ends.capture_events.write(2_400, MIDI, &[0x80, 60, 0]));

        rig.at(4_800);
        rig.store.work().await?;

        rig.rolling(false, false);
        rig.store.work().await?;

        assert_eq!(rig.takes(track_id), 2, "one take of each kind");
        assert_eq!(rig.wavs()?.len(), 1, "one WAV");
        assert_eq!(rig.files_with(super::midi::MIDI)?.len(), 1, "one .lmid");

        let signals = {
            let recordings = state.recordings().lock();
            let mut signals = recordings.values().map(|r| r.signal).collect::<Vec<_>>();
            signals.sort();
            signals
        };

        assert_eq!(signals, [api::Signal::Audio, api::Signal::Midi]);

        let places = {
            let tracks = state.tracks().lock();
            let track = tracks.get(&track_id).expect("the lane");
            let mut at = track.snippets.values().map(|s| s.at).collect::<Vec<_>>();
            at.sort();
            at
        };

        assert_eq!(
            places,
            [0, 0],
            "both takes sit at the playhead they opened at"
        );

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        assert!(
            Rig::heard(&mut ends.playback),
            "the audio take was not played back"
        );

        let mut bytes = Vec::new();
        ends.playback_events.drain(&mut bytes);

        assert_eq!(
            super::midi::records(&bytes)
                .map(|m| (m.frame, m.data.to_vec()))
                .collect::<Vec<_>>(),
            [(0, vec![0x90, 60, 100]), (2_400, vec![0x80, 60, 0])],
            "the note take was not played back beside it"
        );

        Ok(())
    }

    /// **A render reads the audio a lane holds and nothing else, and says so
    /// where that is none of it.** A `.lmid` is not a WAV, so counting one
    /// would hand back a file of silence and call it the take. Dropping it is
    /// right where audio remains beside it; where it was the whole lane there
    /// is nothing to hand back and the lane is refused by name, because
    /// "nothing recorded" is a false thing to say about a lane somebody has
    /// recorded onto.
    #[tokio::test]
    async fn rendering_a_lane_reads_the_audio_it_holds_and_no_notes() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let mut rig = Rig::new()?;
        let (notes_only, mut into, _) = rig.midi_lane()?;
        let (both, mut ends) = rig.both_lane()?;

        let state = rig.shared.shared();
        state.set_track_arm(notes_only, true);
        state.set_track_arm(both, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        assert!(into.write(0, MIDI, &[0x90, 60, 100]));
        Rig::feed_with(&mut ends.capture, 4_800, 0.25);
        assert!(ends.capture_events.write(0, MIDI, &[0x90, 60, 100]));

        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let refused = super::super::export::render(&rig.shared, notes_only)
            .err()
            .expect("a lane of notes is refused rather than answered empty");

        assert!(
            refused.is::<super::super::export::MidiTakeUnsupported>(),
            "a lane of notes rendered a WAV of something: {refused}"
        );

        assert!(
            refused
                .to_string()
                .ends_with("MIDI takes cannot be exported as WAV"),
            "the refusal did not say what it was: {refused}"
        );

        let rendered = super::super::export::render(&rig.shared, both)?
            .expect("a lane holding an audio take renders it");

        let spec = wav::Reader::new(std::io::Cursor::new(rendered.bytes))?.spec();

        assert_eq!(spec.sample_rate, 48_000);
        assert_eq!(spec.channels, 2);

        Ok(())
    }

    /// **A selection is not all-or-nothing.** Asking for a MIDI take beside an
    /// audio one used to answer with neither: `take` returned the refusal
    /// through `?`, so the whole loop ended on it and the WAV that had already
    /// rendered went out with it. What rendered is the person's work and is
    /// kept whatever is refused beside it.
    ///
    /// The MIDI take is named first on purpose - that is the order the defect
    /// needed, and a selection that happens to render everything before it
    /// fails would pass either way.
    #[tokio::test]
    async fn a_refused_take_does_not_take_the_rendered_ones_with_it() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track, mut ends) = rig.both_lane()?;
        let state = rig.shared.shared();

        state.set_track_arm(track, true);
        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        Rig::feed_with(&mut ends.capture, 4_800, 0.25);
        assert!(ends.capture_events.write(0, 2, &[0x90, 60, 100]));
        assert!(ends.capture_events.write(2_400, 2, &[0x80, 60, 0]));

        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let all: Vec<_> = state.tracks().lock()[&track]
            .snippets
            .keys()
            .copied()
            .collect();

        assert_eq!(all.len(), 2, "the lane did not take one of each kind");

        let mut notes = Vec::new();
        let mut audio = Vec::new();

        for snippet in all {
            let (_, _, _, _, _, _, _, signal) =
                state.snippet_export(snippet).expect("finished take");

            if signal.is_midi() {
                notes.push(snippet);
            } else {
                audio.push(snippet);
            }
        }

        assert_eq!((notes.len(), audio.len()), (1, 1));

        let selection = [notes[0], audio[0]];
        let files = state.track_files();
        let (rendered, refused) = crate::web::gather_to_files(
            &rig.shared,
            files.storage(),
            files.directory(),
            &[],
            &selection,
        );

        assert_eq!(
            rendered.len(),
            1,
            "the audio take was dropped along with the refusal"
        );

        assert!(rendered[0].name.ends_with(".wav"));

        let bytes = files.storage().read(&rendered[0].path)?;
        let mut reader = wav::Reader::new(std::io::Cursor::new(bytes))?;
        assert_eq!(reader.spec().sample_rate, 48_000);
        assert_eq!(
            reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
            vec![0.25; 9_600],
            "the take that rendered is not the one that was asked for"
        );

        assert_eq!(refused.len(), 1, "the MIDI take was not accounted for");

        let said = crate::web::Refused::answer(&refused).expect("a reason worth quoting");

        assert!(
            said.ends_with("MIDI takes cannot be exported as WAV"),
            "the refusal did not say what it was: {said}"
        );

        Ok(())
    }

    #[tokio::test]
    async fn exporting_a_take_refuses_midi_but_preserves_audio_results() -> anyhow::Result<()> {
        use super::super::export::{MidiTakeUnsupported, take};

        let mut rig = Rig::new()?;
        let (track, mut ends) = rig.both_lane()?;
        let state = rig.shared.shared();
        state.set_track_arm(track, true);
        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;
        Rig::feed_with(&mut ends.capture, 4_800, 0.25);
        assert!(ends.capture_events.write(0, 2, &[0x90, 60, 100]));
        assert!(ends.capture_events.write(2_400, 2, &[0x80, 60, 0]));
        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let snippets: Vec<_> = state.tracks().lock()[&track]
            .snippets
            .keys()
            .copied()
            .collect();
        assert_eq!(snippets.len(), 2);
        let files = state.track_files();
        for snippet in snippets {
            let (_, name, _, _, _, _, _, signal) =
                state.snippet_export(snippet).expect("finished take");
            let path = files.directory().join(name);
            let original = files.storage().read(&path)?;
            if signal.is_midi() {
                let error = take(&rig.shared, snippet)
                    .err()
                    .expect("explicit MIDI refusal");
                assert!(error.is::<MidiTakeUnsupported>());
                assert!(
                    error
                        .to_string()
                        .ends_with("MIDI takes cannot be exported as WAV"),
                    "the refusal did not say what it was: {error}"
                );
                assert_eq!(files.storage().read(&path)?, original);
            } else {
                let rendered = take(&rig.shared, snippet)?.expect("audio WAV");
                assert!(rendered.name.ends_with(".wav"));
                let mut reader = wav::Reader::new(std::io::Cursor::new(rendered.bytes))?;
                assert_eq!(reader.spec().sample_rate, 48_000);
                assert_eq!(reader.spec().channels, 2);
                let samples = reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?;
                assert_eq!(samples, vec![0.25; 9_600]);

                // The WAV header remains valid, but its declared last sample
                // is truncated. An audio read failure must remain an error,
                // not be mistaken for unsupported MIDI or an absent take.
                files
                    .storage()
                    .write(&path, &original[..original.len() - 1])?;
                let error = take(&rig.shared, snippet)
                    .err()
                    .expect("audio read failure");
                assert!(!error.is::<MidiTakeUnsupported>());
                assert!(format!("{error:#}").contains("Reading a sample"));
            }
        }
        Ok(())
    }

    /// **A MIDI take that has been moved plays from where it now sits.** Its
    /// edits are the same arithmetic an audio take's are, which is the whole
    /// reason a MIDI take is measured in frames.
    #[tokio::test]
    async fn a_moved_midi_take_plays_from_where_it_sits() -> anyhow::Result<()> {
        const MIDI: u32 = 2;

        let mut rig = Rig::new()?;
        let (track_id, mut into, mut out) = rig.midi_lane()?;

        rig.shared.shared().set_track_arm(track_id, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        assert!(into.write(0, MIDI, &[0x90, 64, 100]));
        assert!(into.write(480, MIDI, &[0x80, 64, 0]));

        rig.at(4_800);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let snippet_id = rig.snippet(track_id).expect("the take");
        rig.shared.shared().move_snippet(snippet_id, 9_600, None);

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        assert_eq!(
            super::midi::records(&bytes)
                .map(|m| m.frame)
                .collect::<Vec<_>>(),
            [9_600, 10_080],
            "the take moved and its messages moved with it"
        );

        Ok(())
    }

    /// **A note edit is heard, not only drawn.** The disk side holds every
    /// `.lmid` it has read against what the lane says it plays, and a note edit
    /// moves nothing a take says about itself - so without a revision in that
    /// number, a lane already rolling goes on handing out the copy it had.
    ///
    /// **The edit has to land past the read-ahead and without a seek**, which
    /// is the only way this can go red: a seek moves the transport's generation
    /// and that clears the held take on its own. The first version of this test
    /// seeked, passed, and passed just as well with the revision taken out.
    #[tokio::test]
    async fn an_edit_reaches_a_lane_that_is_already_rolling() -> anyhow::Result<()> {
        const MIDI: u32 = 2;
        const RATE: u64 = 48_000;
        const LATER: u64 = 72_000;

        let mut rig = Rig::new()?;
        let (track_id, mut into, mut out) = rig.midi_lane()?;

        let ahead = (RATE as f32 * super::READAHEAD) as u64;
        assert!(LATER > ahead, "the second note is inside the read-ahead");

        rig.shared.shared().set_track_arm(track_id, true);

        rig.at(0);
        rig.rolling(true, true);
        rig.store.begin().await?;

        assert!(into.write(0, MIDI, &[0x90, 64, 100]));
        assert!(into.write(480, MIDI, &[0x80, 64, 0]));
        assert!(into.write(LATER, MIDI, &[0x90, 60, 100]));
        assert!(into.write(LATER + 480, MIDI, &[0x80, 60, 0]));

        rig.at(96_000);
        rig.store.work().await?;
        rig.rolling(false, false);
        rig.store.work().await?;

        let snippet_id = rig.snippet(track_id).expect("the take");

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        assert_eq!(
            played(&bytes),
            [64, 64],
            "the read-ahead reached the first note and not the second"
        );

        let was = api::Note {
            at: LATER,
            len: 480,
            channel: 0,
            note: 60,
            velocity: 100,
        };

        assert!(
            rig.shared
                .shared()
                .edit_notes(snippet_id, 0, &[was], &[api::Note { note: 67, ..was }])
                .await,
            "the edit was taken"
        );

        rig.at(60_000);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        assert_eq!(
            played(&bytes),
            [67, 67],
            "the lane is still playing the copy of the take it read before the edit"
        );

        Ok(())
    }

    /// A finished MIDI take on a lane, written straight to storage: the
    /// messages it holds, where it sits on the tape, and how long it runs.
    fn midi_take(
        rig: &Rig,
        track_id: TrackId,
        at: u64,
        len: u64,
        messages: &[(u64, &[u8])],
    ) -> anyhow::Result<api::SnippetId> {
        const MIDI: u32 = 2;
        const RATE: u32 = 48_000;

        let state = rig.shared.shared();
        let files = state.track_files();

        let recording_id = api::RecordingId::random();
        let path = files.directory().join(crate::tracks::recording_file(
            recording_id,
            api::Signal::Midi,
        ));

        let mut writer = super::midi::create(files.storage(), &path, RATE)?;

        for &(frame, data) in messages {
            writer.push(frame, MIDI, data)?;
        }

        writer.finalize()?;

        let imported = crate::tracks::import::Imported {
            rate: RATE,
            channels: 1,
            signal: api::Signal::Midi,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Float32,
            frames: len,
        };

        Ok(state
            .import_recording(recording_id, track_id, at, &imported, 0)
            .expect("the take"))
    }

    /// **Two takes that overlap reach the ring in frame order.** An ordinary
    /// punch-in is two takes on one lane, the second starting inside the first,
    /// and the disk side walks them in recording order — so without a merge the
    /// window's messages cross the ring take by take and the stamps go
    /// backwards partway through. The audio thread reads that ring strictly in
    /// order and stops at the first message it is not yet due to play, so a
    /// stamp that goes backwards is either a stall or a burst, and neither is
    /// what was played.
    #[tokio::test]
    async fn two_overlapping_takes_reach_the_ring_in_frame_order() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track_id, _into, mut out) = rig.midi_lane()?;

        midi_take(
            &rig,
            track_id,
            0,
            48_000,
            &[
                (0, &[0x90, 60, 100]),
                (24_000, &[0x80, 60, 0]),
                (30_000, &[0x90, 62, 100]),
            ],
        )?;

        midi_take(
            &rig,
            track_id,
            24_000,
            24_000,
            &[(0, &[0x90, 67, 100]), (2_400, &[0x80, 67, 0])],
        )?;

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        let crossed = super::midi::records(&bytes)
            .map(|m| (m.frame, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            crossed,
            [
                (0, vec![0x90, 60, 100]),
                (24_000, vec![0x80, 60, 0]),
                (24_000, vec![0x90, 67, 100]),
                (26_400, vec![0x80, 67, 0]),
                (30_000, vec![0x90, 62, 100]),
            ],
            "the later take's window was appended after the earlier one's rather than merged into it"
        );

        Ok(())
    }

    /// **A release from a later take goes before a strike from an earlier one
    /// on the same frame.** Sorting the window by frame alone is stable, so the
    /// takes keep the order the disk side walked them in - which is right for a
    /// punch-in, where the earlier take releases and the later one strikes, and
    /// wrong the other way round. A strike written before the release that
    /// belongs in front of it is a note struck and immediately cancelled.
    #[tokio::test]
    async fn a_later_takes_release_goes_before_an_earlier_takes_strike() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track_id, _into, mut out) = rig.midi_lane()?;

        midi_take(
            &rig,
            track_id,
            0,
            48_000,
            &[(30_000, &[0x90, 60, 100]), (34_000, &[0x80, 60, 0])],
        )?;

        midi_take(
            &rig,
            track_id,
            0,
            30_001,
            &[(0, &[0x90, 60, 100]), (30_000, &[0x80, 60, 0])],
        )?;

        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;

        let mut bytes = Vec::new();
        out.drain(&mut bytes);

        let crossed = super::midi::records(&bytes)
            .map(|m| (m.frame, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            crossed,
            [
                (0, vec![0x90, 60, 100]),
                (30_000, vec![0x80, 60, 0]),
                (30_000, vec![0x90, 60, 100]),
                (34_000, vec![0x80, 60, 0]),
            ],
            "the strike on the shared frame was written before the release it should follow"
        );

        Ok(())
    }

    /// **A window that does not fit in one go is picked up where it left off,
    /// and not a message earlier.** The ring is topped up ahead of the playhead
    /// and stops at whatever did not fit, and where it stops is where the next
    /// pass starts again from. That frame's messages are not all written
    /// together unless something says so: the ones that did fit crossed, and
    /// starting again from that frame writes them a second time. A duplicated
    /// note-on has one note-off to its name, which is a note that never stops.
    #[tokio::test]
    async fn a_window_too_large_for_the_ring_is_not_written_twice() -> anyhow::Result<()> {
        const FRAMES: u64 = 4_000;
        const PER_FRAME: u8 = 4;

        let mut rig = Rig::new()?;
        let (track_id, _into, mut out) = rig.midi_lane()?;

        let mut written = Vec::new();

        for frame in 0..FRAMES {
            for k in 0..PER_FRAME {
                written.push((frame * 2, vec![0xb0, 1, k]));
            }
        }

        let messages = written
            .iter()
            .map(|(frame, data)| (*frame, data.as_slice()))
            .collect::<Vec<_>>();

        midi_take(&rig, track_id, 0, 48_000, &messages)?;

        rig.seek(0);
        rig.rolling(true, false);

        let mut crossed = Vec::new();

        for _ in 0..8 {
            rig.store.work().await?;

            let mut bytes = Vec::new();
            out.drain(&mut bytes);

            crossed.extend(super::midi::records(&bytes).map(|m| (m.frame, m.data.to_vec())));
        }

        let divergence = crossed
            .iter()
            .zip(written.iter())
            .position(|(had, want)| had != want);

        assert_eq!(
            divergence.map(|at| (at, crossed.get(at).cloned(), written.get(at).cloned())),
            None,
            "the ring filled part way through a frame and the pass after it started again from that frame"
        );

        assert_eq!(
            crossed.len(),
            written.len(),
            "what the read-ahead reached is not what the take holds"
        );

        Ok(())
    }

    // These guards measure disk-to-ring admission, not sample-accurate output:
    // a frame this large can still overload the realtime merge downstream.
    fn frame_messages(frame: u64, count: usize) -> Vec<(u64, Vec<u8>)> {
        (0..count)
            .map(|index| {
                (
                    frame,
                    vec![0x90, (index / 127) as u8, (index % 127 + 1) as u8],
                )
            })
            .collect()
    }

    fn oversized_messages() -> Vec<(u64, Vec<u8>)> {
        let count = super::super::EVENT_RING_BYTES / super::EventProducer::cost(3) + 5;
        let mut messages = frame_messages(0, count);
        messages.push((64, vec![0x80, 60, 0]));
        messages
    }

    fn import_messages(
        rig: &Rig,
        track: TrackId,
        messages: &[(u64, Vec<u8>)],
    ) -> anyhow::Result<api::SnippetId> {
        let borrowed = messages
            .iter()
            .map(|(frame, data)| (*frame, data.as_slice()))
            .collect::<Vec<_>>();
        midi_take(rig, track, 0, 48_000, &borrowed)
    }

    fn drain_messages(out: &mut super::EventConsumer) -> Vec<(u64, Vec<u8>)> {
        let mut bytes = Vec::new();
        out.drain(&mut bytes);
        super::midi::records(&bytes)
            .map(|event| (event.frame, event.data.to_vec()))
            .collect()
    }

    #[tokio::test]
    async fn an_oversized_frame_crosses_once_and_does_not_strand_the_next_frame()
    -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track, _into, mut out) = rig.midi_lane()?;
        let mut expected = oversized_messages();
        import_messages(&rig, track, &expected)?;
        // The later take's release still leads the earlier take's huge chord.
        midi_take(&rig, track, 0, 48_000, &[(0, &[0x80, 60, 0])])?;
        expected.insert(0, (0, vec![0x80, 60, 0]));
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;
        let available = out.available();
        assert!(
            available > 0,
            "waiting for an impossible whole-frame reservation"
        );
        assert!(rig.store.lanes[&track].notes.written > 0);
        for _ in 0..3 {
            rig.store.work().await?;
            assert_eq!(
                out.available(),
                available,
                "a full ring must retain its progress"
            );
        }
        let mut delivered = drain_messages(&mut out);
        assert!(delivered.len() < expected.len());
        assert!(delivered.iter().all(|(frame, _)| *frame == 0));
        for _ in 0..3 {
            rig.store.work().await?;
            delivered.extend(drain_messages(&mut out));
        }
        assert_eq!(delivered, expected);
        assert_eq!(rig.store.lanes[&track].notes.written, 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_frame_that_can_fit_an_empty_ring_still_crosses_atomically() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track, _into, mut out) = rig.midi_lane()?;
        let count = super::super::EVENT_RING_BYTES / super::EventProducer::cost(3) - 8;
        let mut expected = frame_messages(0, count);
        expected.extend(frame_messages(64, 16));
        import_messages(&rig, track, &expected)?;
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;
        let mut delivered = drain_messages(&mut out);
        assert_eq!(
            delivered.len(),
            count,
            "the next normal frame crossed only partly"
        );
        assert!(delivered.iter().all(|(frame, _)| *frame == 0));
        assert_eq!(rig.store.lanes[&track].notes.written, 0);
        for _ in 0..3 {
            rig.store.work().await?;
            delivered.extend(drain_messages(&mut out));
        }
        assert_eq!(delivered, expected);
        Ok(())
    }

    #[tokio::test]
    async fn a_partial_frame_survives_playhead_advance_and_pause_resume() -> anyhow::Result<()> {
        for pause in [false, true] {
            let mut rig = Rig::new()?;
            let (track, _into, mut out) = rig.midi_lane()?;
            let expected = oversized_messages();
            import_messages(&rig, track, &expected)?;
            rig.seek(0);
            rig.rolling(true, false);
            rig.store.work().await?;
            let written = rig.store.lanes[&track].notes.written;
            assert!(written > 0);
            rig.at(1_000);
            if pause {
                rig.rolling(false, false);
            }
            rig.store.work().await?;
            assert_eq!(rig.store.lanes[&track].notes.written, written);
            assert_eq!(rig.store.lanes[&track].notes.read.read_to, 0);
            let mut delivered = drain_messages(&mut out);
            rig.rolling(true, false);
            for _ in 0..3 {
                rig.store.work().await?;
                delivered.extend(drain_messages(&mut out));
            }
            assert_eq!(delivered, expected, "pause={pause}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_seek_or_arrangement_edit_discards_the_old_partial_frame_cursor() -> anyhow::Result<()>
    {
        for edit in [false, true] {
            let mut rig = Rig::new()?;
            let (track, _into, mut out) = rig.midi_lane()?;
            let mut expected = oversized_messages();
            let snippet = import_messages(&rig, track, &expected)?;
            rig.seek(0);
            rig.rolling(true, false);
            rig.store.work().await?;
            assert!(rig.store.lanes[&track].notes.written > 0);
            // The audio side discards queued old-arrangement data on restart.
            assert!(!drain_messages(&mut out).is_empty());
            if edit {
                rig.shared.shared().move_snippet(snippet, 128, None);
                for (frame, _) in &mut expected {
                    *frame += 128;
                }
            } else {
                rig.seek(0);
            }
            let mut delivered = Vec::new();
            for _ in 0..3 {
                rig.store.work().await?;
                delivered.extend(drain_messages(&mut out));
            }
            assert_eq!(delivered, expected, "edit={edit}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_reprovisioned_lane_does_not_skip_an_old_rings_partial_frame() -> anyhow::Result<()> {
        let mut rig = Rig::new()?;
        let (track, _into, mut old) = rig.midi_lane()?;
        let expected = oversized_messages();
        import_messages(&rig, track, &expected)?;
        rig.seek(0);
        rig.rolling(true, false);
        rig.store.work().await?;
        assert!(rig.store.lanes[&track].notes.written > 0);
        assert!(!drain_messages(&mut old).is_empty());
        let mut formats = rig.store.lanes[&track].formats;
        formats.playback.rate = 44_100;
        rig.shared.exchange().provision(track, formats);
        let mut out = rig
            .shared
            .exchange()
            .claim_audio(track)
            .playback_events
            .expect("new ring");
        let mut delivered = Vec::new();
        for _ in 0..3 {
            rig.store.work().await?;
            delivered.extend(drain_messages(&mut out));
        }
        assert_eq!(delivered, expected);
        assert_eq!(old.available(), 0, "retired ring received another prefix");
        Ok(())
    }

    /// Which pitches a run of messages carries, in the order they fall.
    fn played(bytes: &[u8]) -> Vec<u8> {
        super::midi::records(bytes)
            .filter_map(|m| m.data.get(1).copied())
            .collect()
    }
}
