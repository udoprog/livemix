//! The piano roll: asking for a MIDI take's notes, and every gesture over them.
//!
//! **The two axes have two owners on purpose.** Time is the window's: the
//! timeline already zooms it about the pointer and pans it, and every take on
//! every lane shares it, so a MIDI take stays in register with the audio beside
//! it. Pitch is the lane's own, because two takes on one lane are the same
//! instrument and want the same keyboard.
//!
//! **A modifier decides which axis a gesture is about, before anything else
//! does.** No modifier is time and is the window's; `alt` is pitch and is the
//! roll's. That is why the two cannot fight: nothing is taken away from the
//! timeline, and a person who never holds `alt` never meets the roll's
//! gestures at all.

use super::*;

use crate::components::{Grab, MAX_PITCH, MAX_VELOCITY, MIN_LEN, NoteKey, Nudge, Pitch};
use musli_web::web03::prelude::ws;

/// How many pixels of drag one step of velocity is worth, where the drag has no
/// extent of its own to read it off. See [`velocity_steps`].
const VELOCITY_PIXELS: f64 = 2.0;

/// **How hard a drawn note is struck when the take has nothing to copy.** The
/// middle of the range, so that the louder press and the softer press both have
/// somewhere to go; a take that already carries notes lends its last one's
/// velocity instead.
const DRAWN_VELOCITY: u8 = MAX_VELOCITY / 2 + 1;

/// How far one press of the menu's louder or softer moves a velocity.
pub(crate) const VELOCITY_STEP: i32 = 8;

/// Where the roll a gesture began in is drawn, measured once when the press
/// arrives. A drag that worked the pitch out from the lane's height would be
/// wrong wherever takes are stacked or a lane has been resized mid-gesture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RollBox {
    top: f64,
    row: f64,
    high: u8,
}

impl RollBox {
    /// Which pitch is drawn at `y` pixels down the lanes.
    fn pitch_at(&self, y: f64) -> f64 {
        f64::from(self.high) - (y - self.top) / self.row.max(f64::EPSILON)
    }
}

/// A drag over the notes of one take. `span` is where the notes it holds begin
/// and end on the transport, measured once when the press arrives: it is what
/// the snap reads, and working it out again on every pointer event would walk
/// the take's notes at pointer rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NoteDrag {
    snippet: SnippetId,
    part: usize,
    grab: Grab,
    from_at: f64,
    from_y: f64,
    roll: RollBox,
    span: Option<(u64, u64)>,
    lane: Option<f64>,
    nudge: Nudge,
}

/// A sweep over the notes of one take, selecting whatever it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NoteBand {
    snippet: SnippetId,
    part: usize,
    from_at: u64,
    to_at: u64,
    from_pitch: f64,
    to_pitch: f64,
    extend: bool,
}

impl NoteBand {
    /// **The whole semitones the sweep covers**, low to high.
    ///
    /// A sweep is measured where the pointer is, and [`RollBox::pitch_at`]
    /// reads a lane's top as the pitch drawn there: a pitch's own row runs from
    /// that reading down to the semitone beneath it, so a reading of `60.5` is
    /// halfway through the row 61 is drawn in. Taking the two readings as they
    /// stand would ask for the pitches between them and cover nothing at all
    /// until the sweep had crossed a whole row, which is a sweep that visibly
    /// stands over a note and does not pick it.
    fn pitches(&self) -> (f64, f64) {
        (
            self.from_pitch.min(self.to_pitch),
            self.from_pitch.max(self.to_pitch) + 1.0,
        )
    }
}

/// **A paint drag under way**, and the note it is drawing. `from` is where the
/// press landed, which is the end the drag does not move; `least` is how long
/// the press alone drew it, which is as short as the drag can pull it back to.
///
/// The note is drawn from here rather than from the take's own notes until the
/// release, so that a gesture nobody has finished writes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NotePaint {
    snippet: SnippetId,
    part: usize,
    from: u64,
    least: u64,
    note: api::Note,
}

/// **What a press with the brush turned out to be**: a note the gesture will go
/// on to draw, or a press the roll has already answered for.
enum Painting {
    Note(NotePaint),
    Done(bool),
}

/// **A key of the pane's keyboard being held**, and what it will write when it
/// is let go. `held_from` is a reading of the browser's clock in milliseconds,
/// which is what says how long the note is: the playhead does not move while
/// the transport is stopped, and a note of no length is not what a held key
/// means. While the transport is rolling the two agree, since a second of wall
/// clock is a second of tape.
///
/// `track` is carried even though the pane is open on one lane, because the
/// release of a pitch belongs to the lane it was struck on: the pane can be
/// closed, or opened on another lane, between the two halves of one press.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KeyNote {
    track: TrackId,
    snippet: SnippetId,
    part: usize,
    at: u64,
    pitch: u8,
    held_from: f64,
}

/// The notes of one take that are picked, and which take they are of.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Roll {
    pub(crate) snippet: SnippetId,
    pub(crate) part: usize,
    pub(crate) picked: Rc<HashSet<NoteKey>>,
}

/// What a copy of a take's notes was asked for. An edit does not move anything
/// the take says about itself, so the recording's revision is what makes the
/// question a different one; see [`api::RecordingUpdatedEvent::revision`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NotesAsk {
    recording_id: api::RecordingId,
    offset: u64,
    len: u64,
    revision: u64,
}

/// **The note fetches that are out**, and what each one asked for.
///
/// An answer is taken only when it answers the ask a take still holds. The
/// desk answers every request on a task of its own, so two answers about one
/// take can come back in either order, and an older one carries the notes as
/// they were before an edit that has already landed. `History::finish` in the
/// traffic window drops an overtaken answer the same way.
#[derive(Default)]
pub(crate) struct Asks {
    asked: HashMap<(SnippetId, usize), NotesAsk>,
    pending: HashMap<(SnippetId, usize), ws::Request>,
}

impl Asks {
    /// Whether a take still has to be asked about, which it does until the ask
    /// it would make is the one already made.
    pub(crate) fn wanted(&self, key: (SnippetId, usize), ask: &NotesAsk) -> bool {
        self.asked.get(&key) != Some(ask)
    }

    /// Record a fetch that has just gone out. The handle takes the place of
    /// any earlier one for the take, which cancels it.
    pub(crate) fn start(&mut self, key: (SnippetId, usize), ask: NotesAsk, request: ws::Request) {
        self.asked.insert(key, ask);
        self.pending.insert(key, request);
    }

    /// Take an answer, reporting whether it is the one being waited for.
    pub(crate) fn finish(&mut self, key: (SnippetId, usize), ask: &NotesAsk) -> bool {
        if self.asked.get(&key) != Some(ask) {
            return false;
        }

        self.pending.remove(&key);
        true
    }

    /// Forget what a take was asked, so that the next pass asks again.
    pub(crate) fn forget(&mut self, key: (SnippetId, usize)) {
        self.asked.remove(&key);
        self.pending.remove(&key);
    }

    /// Drop everything held about takes that are no longer on screen.
    pub(crate) fn retain(&mut self, keep: impl Fn(&(SnippetId, usize)) -> bool) {
        self.asked.retain(|key, _| keep(key));
        self.pending.retain(|key, _| keep(key));
    }

    /// Forget every take, which is what a reconnect costs.
    pub(crate) fn clear(&mut self) {
        self.asked.clear();
        self.pending.clear();
    }
}

impl Tracks {
    /// Ask for the notes of every MIDI take on screen this copy has not got.
    pub(crate) fn want_notes(&mut self, ctx: &Context<Self>) {
        let mut wanted = Vec::new();

        {
            let recordings = self.global.recordings();
            let recordings = recordings.borrow();
            let tracks = self.global.tracks().borrow();

            let live = tracks
                .values()
                .flat_map(|track| track.snippets.values())
                .flat_map(|snippet| (0..snippet.parts.len()).map(move |at| (snippet.id, at)))
                .collect::<HashSet<_>>();

            self.notes.retain(|key, _| live.contains(key));
            self.asks.retain(|key| live.contains(key));

            for track in tracks.values() {
                for snippet in track.snippets.values() {
                    for (at, part) in snippet.parts.iter().enumerate() {
                        let key = (snippet.id, at);

                        let Some(recording) = recordings.get(&part.recording_id) else {
                            continue;
                        };

                        if !recording.signal.is_midi() {
                            continue;
                        }

                        let ask = NotesAsk {
                            recording_id: part.recording_id,
                            offset: part.offset,
                            len: part.len,
                            revision: recording.revision,
                        };

                        if !self.asks.wanted(key, &ask) {
                            continue;
                        }

                        wanted.push((key, ask));
                    }
                }
            }
        }

        for (key, ask) in wanted {
            let on_notes = ctx
                .link()
                .callback(move |notes| Msg::Notes(key, ask, notes));

            let Some(request) = self.global.snippet_notes(
                key.0,
                key.1,
                ask.recording_id,
                ask.offset,
                ask.len,
                on_notes,
            ) else {
                continue;
            };

            self.asks.start(key, ask, request);
        }
    }

    /// Whether a take plays MIDI, which is what decides whether it draws as a
    /// roll or as a waveform.
    pub(crate) fn is_midi(&self, snippet: &Snippet) -> bool {
        self.global
            .recordings()
            .borrow()
            .get(&snippet.recording_id())
            .is_some_and(|recording| recording.signal.is_midi())
    }

    /// **Whether a take plays notes**, named by its own id where the take
    /// itself is not already in hand. It is what decides whether the take may
    /// be longer than the material it holds; see [`super::resized`].
    pub(crate) fn plays_notes(&self, snippet_id: SnippetId) -> bool {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|track| track.snippets.get(&snippet_id))
            .is_some_and(|snippet| self.is_midi(snippet))
    }

    /// Whether a lane holds any MIDI at all, which is what decides whether its
    /// menu has any notes to say anything about.
    pub(crate) fn lane_is_midi(&self, track: &Track) -> bool {
        track.snippets.values().any(|snippet| self.is_midi(snippet))
    }

    /// **What of the keyboard a lane shows.** A lane nobody has zoomed fits the
    /// notes that are on it, so a take reads correctly the moment it is drawn.
    ///
    /// The fit is read here rather than worked out: this is asked once per take
    /// on every meter frame, and walking every note of a lane at that rate is
    /// the cost the window is most careful about. [`Tracks::refit_pitch`] is
    /// where it is computed, on the changes that can move it.
    pub(crate) fn pitch_of(&self, track: &Track) -> Pitch {
        if let Some(held) = self.pitch.get(&track.id) {
            return *held;
        }

        self.fitted.get(&track.id).copied().unwrap_or_default()
    }

    /// Work out what of the keyboard each lane's notes need. Called where the
    /// notes or the lanes have moved, and nowhere on the frame.
    pub(crate) fn refit_pitch(&mut self) {
        let tracks = self.global.tracks().borrow();

        self.fitted.retain(|id, _| tracks.get(id).is_some());

        for track in tracks.values() {
            let notes = track
                .snippets
                .values()
                .flat_map(|snippet| (0..snippet.parts.len()).map(move |at| (snippet.id, at)))
                .filter_map(|key| self.notes.get(&key))
                .flat_map(|notes| notes.iter().map(|note| note.note));

            match Pitch::fitted(notes) {
                Some(fitted) => {
                    self.fitted.insert(track.id, fitted);
                }
                None => {
                    self.fitted.remove(&track.id);
                }
            }
        }
    }

    /// **The notes one take's roll draws, and which of them are picked.** The
    /// note under the brush is not on the take until the release, so it is
    /// drawn from the gesture until then.
    pub(crate) fn roll_of(
        &self,
        snippet_id: SnippetId,
        part: usize,
    ) -> (Option<Rc<Vec<api::Note>>>, Rc<HashSet<NoteKey>>, Nudge) {
        let picked = match &self.roll {
            Some(roll) if roll.snippet == snippet_id && roll.part == part => roll.picked.clone(),
            _ => self.no_notes.clone(),
        };

        let nudge = match self.note_drag {
            Some(drag) if drag.snippet == snippet_id && drag.part == part => drag.nudge,
            _ => Nudge::default(),
        };

        let notes = self.notes.get(&(snippet_id, part)).cloned();

        let notes = match self.note_paint {
            Some(paint) if paint.snippet == snippet_id && paint.part == part => {
                let mut drawn = notes.map_or_else(Vec::new, |notes| (*notes).clone());

                drawn.push(paint.note);
                drawn.sort_by_key(api::Note::key);
                Some(Rc::new(drawn))
            }
            _ => notes,
        };

        (notes, picked, nudge)
    }

    /// One take's note press, made the first time its roll is drawn and kept
    /// until the take goes.
    pub(crate) fn note_press(
        &self,
        ctx: &Context<Self>,
        snippet_id: SnippetId,
        part: usize,
    ) -> Callback<(NoteKey, Grab, PointerEvent)> {
        self.note_presses
            .borrow_mut()
            .entry((snippet_id, part))
            .or_insert_with(|| {
                let lanes = self.lanes.clone();

                ctx.link()
                    .callback(move |(key, grab, e): (NoteKey, Grab, PointerEvent)| {
                        if let Some(lanes) = lanes.cast::<web_sys::Element>() {
                            let _ = lanes.set_pointer_capture(e.pointer_id());
                        }

                        Msg::PressNote {
                            snippet: snippet_id,
                            part,
                            key,
                            grab,
                            event: e,
                        }
                    })
            })
            .clone()
    }

    /// **Take a key of the pane's keyboard down**, opening a note at the
    /// playhead in whichever take the pane is showing that the playhead is
    /// inside.
    ///
    /// **Outside every take there is nothing to write into and nothing is
    /// opened.** A note has to belong to a take, and growing one to reach the
    /// playhead is a take edit that pressing a key did not ask for.
    ///
    /// **It is heard exactly where it is opened**, through the lane's own
    /// playback feed, so that what a pitch sounds like is the instrument the
    /// note being written will play through. A press that opens nothing makes
    /// no sound either: the key does not draw itself held, nothing is being
    /// written, and a pitch sounding with no gesture on screen holding it would
    /// be the odd one out.
    pub(crate) fn key_down(&mut self, pitch: u8) -> bool {
        if self.key_note.is_some() {
            return false;
        }

        let Some(editing) = self.editing else {
            return false;
        };

        let at = self.global.transport().borrow().transport.position;

        let Some((snippet, part, offset)) = self.take_at(editing, at) else {
            return false;
        };

        self.key_note = Some(KeyNote {
            track: editing.track,
            snippet,
            part,
            at: offset,
            pitch,
            held_from: now_ms(),
        });

        self.global
            .audition_note(editing.track, pitch, DRAWN_VELOCITY);

        true
    }

    /// **Let go of whatever pitch the keyboard is sounding, writing nothing.**
    ///
    /// The half of [`Tracks::key_up`] that is only about the sound, for the
    /// times a press ends without being let go of: the pane closing under it,
    /// the pane being opened on another lane, or the lane it was struck on
    /// going away. What it does *not* do is write the note, because none of
    /// those is a hand deciding a note is long enough - and the take it would
    /// be written into is the thing that just left.
    pub(crate) fn release_audition(&mut self) {
        let Some(held) = self.key_note.take() else {
            return;
        };

        self.global.audition_note(held.track, held.pitch, 0);
    }

    /// Whether a key of the pane's keyboard is being held, which is how it is
    /// drawn as held: a note being played in is a gesture with a length, and a
    /// key that looked the same throughout would say nothing about it.
    pub(crate) fn holding(&self, pitch: u8) -> bool {
        self.key_note.is_some_and(|held| held.pitch == pitch)
    }

    /// **Let the key go, which is what says how long the note is.** A press and
    /// a release that the clock cannot tell apart still writes a note, because
    /// a key that was struck was struck; [`MIN_LEN`] is what it lasts.
    ///
    /// **The pitch stops sounding before any of that is worked out**, because
    /// every way out of here below this point is one where the note is not
    /// written - and a release that only happened on the paths that succeeded
    /// would leave the note down on exactly the presses that went wrong. This
    /// is also what a cancelled press comes through: a pointer taken away
    /// mid-press is a release of the key, whatever it does about the note.
    pub(crate) fn key_up(&mut self, ctx: &Context<Self>) -> bool {
        let Some(held) = self.key_note.take() else {
            return false;
        };

        self.global.audition_note(held.track, held.pitch, 0);

        let Some((_, offset, span)) = self.part_place(held.snippet, held.part) else {
            return false;
        };

        let seconds = ((now_ms() - held.held_from).max(0.0)) / 1000.0;
        let len = (seconds * self.rate()).round() as u64;

        let last = offset.saturating_add(span);
        let (len, cut) = fitted(held.at, len, last);

        self.shortened = cut;

        let note = api::Note {
            at: held.at,
            len,
            channel: 0,
            note: held.pitch,
            velocity: DRAWN_VELOCITY,
        };

        self.roll = Some(Roll {
            snippet: held.snippet,
            part: held.part,
            picked: Rc::new(HashSet::from([note.key()])),
        });

        self.send_edit(ctx, held.snippet, held.part, Vec::new(), vec![note]);
        true
    }

    /// **Which take of the pane the playhead is inside**, and where it stands
    /// in that take's recording. A pane opened on one take answers for that
    /// take alone, the way everything else it draws does.
    fn take_at(&self, editing: Editing, at: u64) -> Option<(SnippetId, usize, u64)> {
        let tracks = self.global.tracks().borrow();
        let track = tracks.get(&editing.track)?;

        for snippet in track.snippets.values() {
            if !editing.shows(snippet.id) || !self.is_midi(snippet) {
                continue;
            }

            for (part, held) in snippet.parts.iter().enumerate() {
                let from = snippet.at.saturating_add(held.start);
                let to = from.saturating_add(held.len);

                if at >= from && at < to.saturating_sub(MIN_LEN).max(from) {
                    return Some((
                        snippet.id,
                        part,
                        at.saturating_sub(from).saturating_add(held.offset),
                    ));
                }
            }
        }

        None
    }

    /// **Put one note back to the velocity a drawn note is struck at**, which
    /// is what a double-click on its stem means: a stem dragged somewhere
    /// unhelpful has a way home that is not another careful drag.
    ///
    /// [`DRAWN_VELOCITY`] is the default it returns to. That is the roll's own
    /// and is not the Keyboard window's, which plays a different surface.
    ///
    /// **The stem is found under the pointer rather than handed over by
    /// itself.** A press on a stem captures the pointer so that a drag can
    /// leave the strip, and a captured pointer sends the double-click that
    /// follows to whatever holds the capture instead of to the stem - so a
    /// press of the stem's own could never hear it.
    fn reset_velocity(&mut self, ctx: &Context<Self>, stem: &web_sys::Element) -> bool {
        let (Some(snippet_id), Some(part)) = (snippet_of(stem), part_of(stem)) else {
            return false;
        };

        let (Some(channel), Some(pitch), Some(at)) = (
            said_as(stem, "data-channel"),
            said_as(stem, "data-note"),
            said_as(stem, "data-at"),
        ) else {
            return false;
        };

        let key = (channel, pitch, at);

        let Some(notes) = self.notes.get(&(snippet_id, part)) else {
            return false;
        };

        let Some(note) = notes.iter().find(|note| note.key() == key).copied() else {
            return false;
        };

        if note.velocity == DRAWN_VELOCITY {
            return false;
        }

        let put_back = api::Note {
            velocity: DRAWN_VELOCITY,
            ..note
        };

        self.send_edit(ctx, snippet_id, part, vec![note], vec![put_back]);
        true
    }

    /// Take hold of a note, picking it first if it was not already picked.
    pub(crate) fn press_note(
        &mut self,
        snippet_id: SnippetId,
        part: usize,
        key: NoteKey,
        grab: Grab,
        event: &PointerEvent,
    ) -> bool {
        let extend = event.ctrl_key() || event.shift_key() || event.meta_key();

        let Some((_, offset, len)) = self.part_place(snippet_id, part) else {
            return false;
        };
        if key.2 < offset || key.2 >= offset.saturating_add(len) {
            return false;
        }

        let grab = match event.alt_key() {
            true => Grab::Velocity,
            false => grab,
        };

        let mut picked = match &self.roll {
            Some(roll) if roll.snippet == snippet_id && roll.part == part && extend => {
                (*roll.picked).clone()
            }
            Some(roll) if roll.snippet == snippet_id && roll.part == part => {
                match roll.picked.contains(&key) {
                    true => (*roll.picked).clone(),
                    false => HashSet::new(),
                }
            }
            _ => HashSet::new(),
        };

        picked.insert(key);

        self.roll = Some(Roll {
            snippet: snippet_id,
            part,
            picked: Rc::new(picked),
        });

        let Some(roll) = self.roll_box(snippet_id, event) else {
            return true;
        };

        let Some(from_at) = fraction_of(&self.ruler, event) else {
            return true;
        };

        let Some(from_y) = down_of(&self.lanes, event) else {
            return true;
        };

        self.note_drag = Some(NoteDrag {
            snippet: snippet_id,
            part,
            grab,
            from_at,
            from_y,
            roll,
            span: self.picked_span(snippet_id, part),
            lane: velocity_lane(event),
            nudge: Nudge::default(),
        });

        true
    }

    /// Where the roll the press landed in is drawn, in pixels down the lanes.
    /// A press in the velocity lane is beside the roll rather than inside it,
    /// so the part the two share is what finds it.
    fn roll_box(&self, snippet_id: SnippetId, event: &MouseEvent) -> Option<RollBox> {
        let target = event.target_dyn_into::<web_sys::Element>()?;

        let roll = match target.closest(".piano-roll").ok().flatten() {
            Some(roll) => roll,
            None => target
                .closest(".tracks-part")
                .ok()
                .flatten()?
                .query_selector(".piano-roll")
                .ok()
                .flatten()?,
        };

        self.roll_box_of(snippet_id, &roll)
    }

    /// The same, where the roll is already in hand.
    ///
    /// **The lanes' own scroll is added back**, because that is what
    /// [`down_of`] does to every `y` this is compared against. Without it a
    /// roll in a scrolled list reads a semitone per scrolled row, and a roll in
    /// the editor pane - which does not scroll with the list at all - reads the
    /// list's whole scroll as pitch.
    fn roll_box_of(&self, snippet_id: SnippetId, roll: &web_sys::Element) -> Option<RollBox> {
        let lanes = self.lanes.cast::<web_sys::Element>()?;

        let rect = roll.get_bounding_client_rect();
        let outer = lanes.get_bounding_client_rect();
        let scrolled = f64::from(lanes.scroll_top());

        let track = self.global.track_of(snippet_id)?;

        let tracks = self.global.tracks().borrow();
        let pitch = self.pitch_of(tracks.get(&track)?);

        let span = f64::from(pitch.span.max(1));

        Some(RollBox {
            top: rect.top() - outer.top() + scrolled,
            row: rect.height() / span,
            high: pitch.high(),
        })
    }

    /// **Carry a note drag on.** Answers whether anything moved, so a pointer
    /// event that changes no whole semitone and no whole frame costs no render.
    pub(crate) fn drag_notes(&mut self, at: f64, y: f64) -> bool {
        let Some(drag) = self.note_drag else {
            return false;
        };

        let frames = ((at - drag.from_at) * self.span * self.rate()).round() as i64;
        let frames = self.landed(&drag, frames);
        let semitones = ((drag.from_y - y) / drag.roll.row.max(f64::EPSILON)).round() as i32;

        let nudge = match drag.grab {
            Grab::Body => Nudge {
                at: frames,
                pitch: semitones,
                len: 0,
                velocity: 0,
            },
            Grab::Head => Nudge {
                at: frames,
                pitch: 0,
                len: -frames,
                velocity: 0,
            },
            Grab::Tail => Nudge {
                at: 0,
                pitch: 0,
                len: frames,
                velocity: 0,
            },
            Grab::Velocity => Nudge {
                at: 0,
                pitch: 0,
                len: 0,
                velocity: velocity_steps(drag.from_y - y, drag.lane),
            },
        };

        if nudge == drag.nudge {
            return false;
        }

        self.note_drag = Some(NoteDrag { nudge, ..drag });
        true
    }

    /// **Where a note drag has reached once snapping has had its say**, which
    /// is the arithmetic a take's own drag does over the ends it moves: the
    /// head for a head, the tail for a tail, and whichever lands closer for a
    /// move.
    fn landed(&self, drag: &NoteDrag, raw: i64) -> i64 {
        let Some((head, tail)) = drag.span else {
            return raw;
        };

        let head = head.saturating_add_signed(raw);
        let tail = tail.saturating_add_signed(raw);

        let (on_head, on_tail) = match drag.grab {
            Grab::Body => (
                self.snap_point(head, Landing::Note),
                self.snap_point(tail, Landing::Note),
            ),
            Grab::Head => (self.snap_point(head, Landing::Note), None),
            Grab::Tail => (None, self.snap_point(tail, Landing::Note)),
            Grab::Velocity => (None, None),
        };

        match (on_head, on_tail) {
            (Some(on_head), Some(on_tail)) => {
                if on_head.abs_diff(head) <= on_tail.abs_diff(tail) {
                    raw + (on_head as i64 - head as i64)
                } else {
                    raw + (on_tail as i64 - tail as i64)
                }
            }
            (Some(on_head), None) => raw + (on_head as i64 - head as i64),
            (None, Some(on_tail)) => raw + (on_tail as i64 - tail as i64),
            (None, None) => raw,
        }
    }

    /// Where the picked notes of one take begin and end on the transport.
    fn picked_span(&self, snippet_id: SnippetId, part: usize) -> Option<(u64, u64)> {
        let roll = self.roll.as_ref()?;
        let notes = self.notes.get(&(snippet_id, part))?;
        let (start, offset, len) = self.part_place(snippet_id, part)?;

        let mut head = u64::MAX;
        let mut tail = 0;

        for note in notes
            .iter()
            .filter(|note| note.starts_in(offset, len) && roll.picked.contains(&note.key()))
        {
            let at = start.saturating_add(note.at.saturating_sub(offset));

            head = head.min(at);
            tail = tail.max(at.saturating_add(note.len));
        }

        (head <= tail).then_some((head, tail))
    }

    /// **The notes of the take being edited that are picked**, as the desk
    /// holds them. Every gesture that changes anything is a removal of exactly
    /// these, so it is one question with one answer.
    fn picked_notes(&self) -> Option<(Roll, Vec<api::Note>)> {
        let roll = self.roll.clone()?;
        let notes = self.notes.get(&(roll.snippet, roll.part))?;
        let (_, offset, len) = self.part_place(roll.snippet, roll.part)?;

        let picked = notes
            .iter()
            .filter(|note| note.starts_in(offset, len) && roll.picked.contains(&note.key()))
            .copied()
            .collect::<Vec<_>>();

        (!picked.is_empty()).then_some((roll, picked))
    }

    /// **Send one gesture's worth of notes**: the picked ones out, and the same
    /// notes as `nudge` leaves them in. The notes it makes are picked, so a
    /// second gesture carries on from where the first stopped.
    fn send_nudge(&mut self, ctx: &Context<Self>, nudge: Nudge) -> bool {
        let Some((roll, remove)) = self.picked_notes() else {
            return false;
        };

        let Some((_, offset, len)) = self.part_place(roll.snippet, roll.part) else {
            return false;
        };

        let add = remove
            .iter()
            .map(|note| nudge.in_part(note, offset, len))
            .collect::<Vec<_>>();

        self.roll = Some(Roll {
            picked: Rc::new(add.iter().map(|note| note.key()).collect()),
            ..roll.clone()
        });

        self.send_edit(ctx, roll.snippet, roll.part, remove, add);
        true
    }

    /// **Send one edit and listen for the answer**, so that a refusal is not
    /// silence. See [`Self::edit_refused`] for what a refusal costs.
    ///
    /// **The take shows the edit at once**, before the desk has answered for
    /// it. Nothing else writes the notes this copy draws, so a gesture that
    /// waited for the round trip would be undone on screen the moment the hand
    /// let go and land again once the answer came - which is the edit appearing
    /// to snap back. The desk still has the last word: its answer replaces
    /// these notes, and a refusal asks for them again.
    pub(crate) fn send_edit(
        &mut self,
        ctx: &Context<Self>,
        snippet_id: SnippetId,
        part: usize,
        remove: Vec<api::Note>,
        add: Vec<api::Note>,
    ) {
        let key = (snippet_id, part);

        if let Some(notes) = self.notes.get(&key) {
            self.notes
                .insert(key, Rc::new(edited(notes, &remove, &add)));
        }

        let on_taken = ctx.link().callback(move |taken| Msg::Edited(key, taken));

        self.global
            .edit_notes(snippet_id, part, remove, add, on_taken);
    }

    /// **What a refused edit costs.** Nothing was written, so the recording's
    /// revision has not moved and [`Self::want_notes`] would ask for nothing -
    /// which would leave the roll's pick on notes the take does not carry.
    /// Forgetting what was asked for is what makes the next pass ask again, and
    /// the pick goes with it because the notes it names may never have existed.
    pub(crate) fn edit_refused(&mut self, ctx: &Context<Self>, key: (SnippetId, usize)) -> bool {
        self.asks.forget(key);

        if let Some(roll) = self.roll.clone()
            && (roll.snippet, roll.part) == key
        {
            self.roll = Some(Roll {
                picked: Rc::new(HashSet::new()),
                ..roll
            });
        }

        self.want_notes(ctx);
        true
    }

    /// **Let a note drag go**, sending what it did as one edit.
    pub(crate) fn drop_notes(&mut self, ctx: &Context<Self>) -> bool {
        let Some(drag) = self.note_drag.take() else {
            return false;
        };

        if drag.nudge.is_still() {
            return true;
        }

        self.send_nudge(ctx, drag.nudge);
        true
    }

    /// Take the picked notes out of the take being edited.
    pub(crate) fn remove_notes(&mut self, ctx: &Context<Self>) -> bool {
        let Some((roll, remove)) = self.picked_notes() else {
            return false;
        };

        self.send_edit(ctx, roll.snippet, roll.part, remove, Vec::new());

        self.roll = Some(Roll {
            picked: Rc::new(HashSet::new()),
            ..roll
        });

        true
    }

    /// **Make the picked notes harder or softer to have been struck.** This is
    /// the route a menu and a keyboard reach velocity by; the drag is `alt` on
    /// the note itself, and the colour it is drawn in is how it is read back.
    pub(crate) fn nudge_velocity(&mut self, ctx: &Context<Self>, steps: i32) -> bool {
        self.send_nudge(
            ctx,
            Nudge {
                velocity: steps,
                ..Nudge::default()
            },
        )
    }

    /// Pick every note of the take the roll is on.
    pub(crate) fn pick_all_notes(&mut self) -> bool {
        let Some(roll) = self.roll.clone() else {
            return false;
        };

        let Some(notes) = self.notes.get(&(roll.snippet, roll.part)) else {
            return false;
        };

        let Some((_, offset, len)) = self.part_place(roll.snippet, roll.part) else {
            return false;
        };

        self.roll = Some(Roll {
            picked: Rc::new(
                notes
                    .iter()
                    .filter(|note| note.starts_in(offset, len))
                    .map(|note| note.key())
                    .collect(),
            ),
            ..roll
        });

        true
    }

    /// Begin a sweep over the notes of a take, which is what `alt` on the roll
    /// rather than on a note means.
    pub(crate) fn press_band(
        &mut self,
        snippet_id: SnippetId,
        event: &PointerEvent,
    ) -> Option<NoteBand> {
        let part = self.part_at(event)?;

        let extend = event.ctrl_key() || event.shift_key() || event.meta_key();

        self.roll = Some(Roll {
            snippet: snippet_id,
            part,
            picked: match (&self.roll, extend) {
                (Some(roll), true) if roll.snippet == snippet_id && roll.part == part => {
                    roll.picked.clone()
                }
                _ => Rc::new(HashSet::new()),
            },
        });

        let roll = self.roll_box(snippet_id, event)?;
        let at = self.frames_of(fraction_of(&self.ruler, event)?);
        let y = down_of(&self.lanes, event)?;

        self.note_box = Some(roll);

        Some(NoteBand {
            snippet: snippet_id,
            part,
            from_at: at,
            to_at: at,
            from_pitch: roll.pitch_at(y),
            to_pitch: roll.pitch_at(y),
            extend,
        })
    }

    /// Carry a sweep on, picking whatever it now covers.
    pub(crate) fn sweep_notes(&mut self, at: f64, y: f64) -> bool {
        let (Some(band), Some(roll)) = (self.note_band, self.note_box) else {
            return false;
        };

        let band = NoteBand {
            to_at: self.frames_of(at),
            to_pitch: roll.pitch_at(y),
            ..band
        };

        if self.note_band == Some(band) {
            return false;
        }

        self.note_band = Some(band);
        self.pick_swept(band);
        true
    }

    /// **The sweep a roll is to draw**, in that roll's own coordinates, and
    /// `None` for every roll the sweep is not over.
    ///
    /// A sweep is held in transport frames, because that is what it is compared
    /// against; a roll draws in frames of the recording it is showing. The list
    /// and the pane draw the same take from the same call, so both get the mark
    /// and neither has to measure the page to place it.
    pub(crate) fn note_band_of(&self, snippet_id: SnippetId, part: usize) -> Option<RollBand> {
        let band = self.note_band?;

        if band.snippet != snippet_id || band.part != part {
            return None;
        }

        let (start, offset, _) = self.part_place(snippet_id, part)?;
        let at = |frames: u64| frames as f64 - start as f64 + offset as f64;

        Some(RollBand {
            from_at: at(band.from_at),
            to_at: at(band.to_at),
            from_pitch: band.from_pitch,
            to_pitch: band.to_pitch,
        })
    }

    /// Which notes a sweep covers, added to whatever it began with.
    fn pick_swept(&mut self, band: NoteBand) {
        let Some(notes) = self.notes.get(&(band.snippet, band.part)) else {
            return;
        };

        let Some((start, offset, len)) = self.part_place(band.snippet, band.part) else {
            return;
        };

        let (from_at, to_at) = (band.from_at.min(band.to_at), band.from_at.max(band.to_at));

        let (low, high) = band.pitches();

        let mut picked = match (&self.roll, band.extend) {
            (Some(roll), true) => (*roll.picked).clone(),
            _ => HashSet::new(),
        };

        for note in notes.iter().filter(|note| note.starts_in(offset, len)) {
            let at = start.saturating_add(note.at.saturating_sub(offset));
            let end = at.saturating_add(note.len);

            let inside = at < to_at && end >= from_at;
            let pitched = f64::from(note.note) >= low && f64::from(note.note) <= high;

            if inside && pitched {
                picked.insert(note.key());
            }
        }

        self.roll = Some(Roll {
            snippet: band.snippet,
            part: band.part,
            picked: Rc::new(picked),
        });
    }

    /// The same, and how much of the recording the part plays, which is what a
    /// drawn note has to stay inside: the roll only asks for the notes over
    /// that stretch, so one written past it would not be drawn again.
    pub(crate) fn part_place(&self, snippet_id: SnippetId, part: usize) -> Option<(u64, u64, u64)> {
        let tracks = self.global.tracks().borrow();
        let snippet = tracks.values().find_map(|t| t.snippets.get(&snippet_id))?;
        let held = snippet.parts.get(part)?;

        Some((snippet.at.saturating_add(held.start), held.offset, held.len))
    }

    /// **A double-click on empty roll draws a note**, wherever the roll is
    /// drawn. On the lanes it is the list's hand that says so, because the
    /// razor and the take brush want the same press for something else.
    pub(crate) fn draw_note(&mut self, ctx: &Context<Self>, event: &MouseEvent) -> bool {
        matches!(self.tool, Tool::Hand) && self.paint_note(ctx, event)
    }

    /// **Draw a note onto a take.**
    ///
    /// A drawn note is one step of the grid long, which is the unit the snap
    /// that placed it works in, and is struck as hard as the take's last note
    /// was so that drawing into a part matches what is already there. This is
    /// the whole of a double-click, which has no release of its own left to
    /// wait for; the brush begins the same note and lets the drag have its say
    /// first.
    pub(crate) fn paint_note(&mut self, ctx: &Context<Self>, event: &MouseEvent) -> bool {
        let paint = match self.begin_paint(ctx, event) {
            Painting::Note(paint) => paint,
            Painting::Done(taken) => return taken,
        };

        self.send_edit(ctx, paint.snippet, paint.part, Vec::new(), vec![paint.note]);
        true
    }

    /// **The brush's own press, which is the head of a gesture.** Nothing is
    /// written yet: the note is drawn where the press landed and the release is
    /// what puts it on the take, so that one gesture is one edit and one step
    /// of the history however far the drag wandered.
    pub(crate) fn press_paint_note(&mut self, ctx: &Context<Self>, event: &MouseEvent) -> bool {
        let paint = match self.begin_paint(ctx, event) {
            Painting::Note(paint) => paint,
            Painting::Done(taken) => return taken,
        };

        self.note_paint = Some(paint);
        true
    }

    /// **What a press on the roll draws**, before anything is done with it.
    ///
    /// A press that is not on a take's roll at all is answered here rather than
    /// deferred: a stem is a velocity to put back, and empty pane is a take to
    /// make. Neither is a note being drawn, so neither leaves a gesture behind.
    fn begin_paint(&mut self, ctx: &Context<Self>, event: &MouseEvent) -> Painting {
        let Some(under) = element_at(event) else {
            return Painting::Done(false);
        };

        if let Some(stem) = under.closest(".piano-stem").ok().flatten() {
            return Painting::Done(self.reset_velocity(ctx, &stem));
        }

        if under.closest(".piano-note").ok().flatten().is_some() {
            return Painting::Done(false);
        }

        let (Some(snippet_id), Some(part)) = (snippet_of(&under), part_of(&under)) else {
            return Painting::Done(self.draw_editor_note(ctx, event, &under));
        };

        let Some(roll) = under.closest(".piano-roll").ok().flatten() else {
            return Painting::Done(false);
        };

        if !self.draggable(snippet_id) {
            return Painting::Done(false);
        }

        let (Some(roll), Some(y)) = (
            self.roll_box_of(snippet_id, &roll),
            down_of(&self.lanes, event),
        ) else {
            return Painting::Done(false);
        };

        let Some(fraction) = fraction_of(&self.ruler, event) else {
            return Painting::Done(false);
        };

        let Some((start, offset, span)) = self.part_place(snippet_id, part) else {
            return Painting::Done(false);
        };

        let note = self.drawn_note(snippet_id, part, roll.pitch_at(y), {
            let frame = self.frames_of(fraction);
            let frame = self.snap_point(frame, Landing::Note).unwrap_or(frame);

            frame.saturating_sub(start).saturating_add(offset)
        });

        let last = offset.saturating_add(span);

        let at = note
            .at
            .clamp(offset, last.saturating_sub(MIN_LEN).max(offset));

        let (len, cut) = fitted(at, note.len, last);

        self.shortened = cut;

        let note = api::Note { at, len, ..note };

        self.roll = Some(Roll {
            snippet: snippet_id,
            part,
            picked: Rc::new(HashSet::from([note.key()])),
        });

        Painting::Note(NotePaint {
            snippet: snippet_id,
            part,
            from: at,
            least: len,
            note,
        })
    }

    /// **Carry a paint drag on**, stretching the note the press began until it
    /// reaches wherever the pointer is.
    ///
    /// One press is one note: the press says where it starts and the release
    /// says where it ends, the way the list's own brush drags a take out. The
    /// pitch is the press's and is not the drag's to move - a drag that slid
    /// off its row would be a note nobody aimed at - and a drag back past the
    /// press turns the note around rather than writing nothing, which is what
    /// makes the gesture readable in either direction.
    ///
    /// A note is never shorter than the press alone drew, so a drag that goes
    /// nowhere leaves exactly what a double-click would have left.
    pub(crate) fn paint_drag(&mut self, at: f64) -> bool {
        let Some(paint) = self.note_paint else {
            return false;
        };

        let Some((start, offset, span)) = self.part_place(paint.snippet, paint.part) else {
            return false;
        };

        let frame = self.frames_of(at);
        let frame = self.snap_point(frame, Landing::Note).unwrap_or(frame);
        let to = frame.saturating_sub(start).saturating_add(offset);

        let last = offset.saturating_add(span);

        let at = paint
            .from
            .min(to)
            .clamp(offset, last.saturating_sub(MIN_LEN).max(offset));

        let (len, cut) = fitted(at, paint.from.abs_diff(to).max(paint.least), last);

        let note = api::Note {
            at,
            len,
            ..paint.note
        };

        if note == paint.note {
            return false;
        }

        self.shortened = cut;
        self.note_paint = Some(NotePaint { note, ..paint });

        self.roll = Some(Roll {
            snippet: paint.snippet,
            part: paint.part,
            picked: Rc::new(HashSet::from([note.key()])),
        });

        true
    }

    /// **Put the painted note on the take**, which is what the release of the
    /// brush is for. Until now it was only drawn.
    pub(crate) fn drop_paint(&mut self, ctx: &Context<Self>) -> bool {
        let Some(paint) = self.note_paint.take() else {
            return false;
        };

        self.send_edit(ctx, paint.snippet, paint.part, Vec::new(), vec![paint.note]);
        true
    }

    /// Empty space in the pane has no recording yet. Write the first note and
    /// its take together, so neither a failed write nor undo leaves a shell.
    fn draw_editor_note(
        &self,
        ctx: &Context<Self>,
        event: &MouseEvent,
        under: &web_sys::Element,
    ) -> bool {
        let Some(editing) = self.editing else {
            return false;
        };
        let Some(roll) = under.closest(".tracks-editor-roll").ok().flatten() else {
            return false;
        };
        let Some(fraction) = fraction_of(&self.ruler, event) else {
            return false;
        };
        let tracks = self.global.tracks().borrow();
        let Some(track) = tracks.get(&editing.track) else {
            return false;
        };
        let pitch = self.pitch_of(track);
        let rect = roll.get_bounding_client_rect();
        let row =
            ((f64::from(event.client_y()) - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let note = (f64::from(pitch.high()) - row * f64::from(pitch.span))
            .ceil()
            .clamp(0.0, f64::from(MAX_PITCH)) as u8;
        let at = self.frames_of(fraction);
        let at = self.snap_point(at, Landing::Note).unwrap_or(at);
        let len = ((self.global.tracks_config().grid() * self.rate()).round() as u64).max(MIN_LEN);
        self.global.draw_take(
            editing.track,
            at,
            len,
            vec![api::Note {
                at: 0,
                len,
                channel: 0,
                note,
                velocity: DRAWN_VELOCITY,
            }],
            ctx.link().callback(Msg::Painted),
        );
        true
    }

    /// What a note drawn at `pitch` and `at` is, before it is held inside the
    /// part it lands on.
    fn drawn_note(&self, snippet_id: SnippetId, part: usize, pitch: f64, at: u64) -> api::Note {
        let last = self
            .notes
            .get(&(snippet_id, part))
            .and_then(|notes| notes.iter().max_by_key(|note| (note.at, note.note)))
            .copied();

        let len = (self.global.tracks_config().grid() * self.rate()).round();

        api::Note {
            at,
            len: (len as u64).max(MIN_LEN),
            channel: last.map_or(0, |note| note.channel),
            note: pitch.ceil().clamp(0.0, f64::from(MAX_PITCH)) as u8,
            velocity: last.map_or(DRAWN_VELOCITY, |note| note.velocity),
        }
    }

    /// Which part of a take a press landed in.
    fn part_at(&self, event: &MouseEvent) -> Option<usize> {
        let target = event.target_dyn_into::<web_sys::Element>()?;
        part_of(&target)
    }

    /// **Zoom or pan the keyboard a lane shows.** Zooming keeps the pitch under
    /// the pointer where it is, the way the timeline's own zoom keeps the second
    /// under it.
    pub(crate) fn pitch_wheel(
        &mut self,
        track_id: TrackId,
        steps: i32,
        held: f64,
        pan: bool,
    ) -> bool {
        let was = {
            let tracks = self.global.tracks().borrow();

            match tracks.get(&track_id) {
                Some(track) => self.pitch_of(track),
                None => return false,
            }
        };

        let now = match pan {
            true => was.panned(-steps),
            false => was.zoomed(steps, held.clamp(0.0, 1.0)),
        };

        if self.pitch.get(&track_id) == Some(&now) {
            return false;
        }

        self.pitch.insert(track_id, now);
        true
    }

    /// Give a lane's keyboard back to the notes that are on it.
    pub(crate) fn fit_pitch(&mut self, track_id: TrackId) -> bool {
        self.pitch.remove(&track_id).is_some()
    }
}

/// The wheel over a MIDI take: `alt` for the pitch axis, and nothing at all for
/// the time axis, which stays the timeline's.
pub(crate) fn pitch_wheel(link: &html::Scope<Tracks>, track_id: TrackId) -> Callback<WheelEvent> {
    link.batch_callback(move |e: WheelEvent| {
        if !e.alt_key() {
            return None;
        }

        let delta = e.delta_y();

        if delta == 0.0 {
            return None;
        }

        e.prevent_default();
        e.stop_propagation();

        let held = held_in(&e).unwrap_or(0.5);

        Some(Msg::PitchWheel {
            track_id,
            steps: if delta > 0.0 { 1 } else { -1 },
            held,
            pan: e.shift_key(),
        })
    })
}

/// **The wheel over the note editor**, where the roll has both of the window's
/// axes under it and so has to answer for both.
///
/// A bare turn zooms time and a sideways one pans it, which is what the same
/// turn already does over the list. The pane draws the list's own time axis and
/// now its own ruler over it, so a wheel that meant anything else here would
/// leave the readings above the notes disagreeing with the notes. What the pane
/// adds is `ctrl`, which walks the pitch range up and down - pitch is the axis
/// the list has no room to offer - and `alt` stays the keyboard's own zoom, the
/// same gesture as over a lane's roll.
///
/// Every turn it answers is taken from the browser. The pane is a scrolling box
/// standing in a scrolling window, and a notch left to fall through would zoom
/// the roll and scroll the box under it in one gesture.
pub(crate) fn editor_wheel(
    link: &html::Scope<Tracks>,
    ruler: &NodeRef,
    track_id: TrackId,
) -> Callback<WheelEvent> {
    let ruler = ruler.clone();

    link.batch_callback(move |e: WheelEvent| {
        let across = e.delta_x();

        if across != 0.0 {
            e.prevent_default();
            e.stop_propagation();

            let width = ruler
                .cast::<web_sys::Element>()
                .map(|ruler| ruler.get_bounding_client_rect().width())
                .unwrap_or_default();

            if width <= 0.0 {
                return None;
            }

            return Some(Msg::PanAcross(across / width));
        }

        let delta = e.delta_y();

        if delta == 0.0 {
            return None;
        }

        e.prevent_default();
        e.stop_propagation();

        let steps = if delta > 0.0 { 1 } else { -1 };

        if e.ctrl_key() {
            return Some(Msg::PitchWheel {
                track_id,
                steps,
                held: 0.5,
                pan: true,
            });
        }

        if e.alt_key() {
            return Some(Msg::PitchWheel {
                track_id,
                steps,
                held: held_in(&e).unwrap_or(0.5),
                pan: e.shift_key(),
            });
        }

        Some(Msg::Zoom(steps, fraction_of(&ruler, &e).unwrap_or(0.5)))
    })
}

/// **How long a note drawn onto a take is left**, and whether that is shorter
/// than it was drawn.
///
/// **A note is cut to fit rather than growing the take under it.** Drawing a
/// note is about the notes; a take that quietly got longer because one was
/// drawn near its end would be a second edit nobody asked for. What it costs
/// is being told, which is what the second half of this answers.
fn fitted(at: u64, len: u64, last: u64) -> (u64, bool) {
    let held = len.min(last.saturating_sub(at)).max(MIN_LEN);

    (held, held < len)
}

/// One of an element's numbers, where a `data-` attribute is how the element
/// says which note it draws.
fn said_as<T: std::str::FromStr>(element: &web_sys::Element, name: &str) -> Option<T> {
    element.get_attribute(name)?.parse().ok()
}

/// The browser's own clock, in milliseconds, or zero where there is no window
/// to ask. See [`KeyNote`] for why a held key is timed by it.
fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now())
        .unwrap_or_default()
}

/// How far down the roll under the pointer the pointer is, 0 at the top.
fn held_in(e: &WheelEvent) -> Option<f64> {
    let target = e.target_dyn_into::<web_sys::Element>()?;
    let roll = target.closest(".piano-roll").ok().flatten()?;

    let rect = roll.get_bounding_client_rect();
    let height = rect.height();

    if height <= 0.0 {
        return None;
    }

    Some(((f64::from(e.client_y()) - rect.top()) / height).clamp(0.0, 1.0))
}

/// **A take's notes as one edit leaves them.** A note is named by where it
/// starts, so a note an edit moves is renamed by the move and can pass its
/// neighbours; the order the desk hands notes back in is put back rather than
/// assumed.
fn edited(notes: &[api::Note], remove: &[api::Note], add: &[api::Note]) -> Vec<api::Note> {
    let gone = remove.iter().map(api::Note::key).collect::<HashSet<_>>();

    let mut next = notes
        .iter()
        .filter(|note| !gone.contains(&note.key()))
        .chain(add)
        .copied()
        .collect::<Vec<_>>();

    next.sort_by_key(api::Note::key);
    next
}

/// **What a drag upwards is worth in velocity.** A drag that began on a stem in
/// the velocity lane reads its whole range off the lane's own height, so the top
/// of the strip is the hardest a note is struck however short the strip is
/// drawn and a stem follows the pointer. A drag on the note itself has no
/// extent to read, and moves one step every [`VELOCITY_PIXELS`], which is the
/// fine way at the cost of having to know it is there.
pub(crate) fn velocity_steps(up: f64, lane: Option<f64>) -> i32 {
    let per = match lane {
        Some(height) if height > 0.0 => height / f64::from(MAX_VELOCITY),
        _ => VELOCITY_PIXELS,
    };

    (up / per).round() as i32
}

/// How tall the velocity lane a press landed in is drawn, if it landed in one.
fn velocity_lane(event: &MouseEvent) -> Option<f64> {
    let target = event.target_dyn_into::<web_sys::Element>()?;
    let lane = target.closest(".piano-velocity").ok().flatten()?;

    let height = lane.get_bounding_client_rect().height();
    (height > 0.0).then_some(height)
}

/// Which part of a take `element` is inside.
fn part_of(element: &web_sys::Element) -> Option<usize> {
    let part = element.closest(".tracks-part").ok().flatten()?;

    Some(
        part.get_attribute("data-part")
            .and_then(|at| at.parse::<usize>().ok())
            .unwrap_or_default(),
    )
}

/// Which take `element` is inside. The lanes draw every take at once and a
/// gesture the pointer capture has taken away from its own element has nothing
/// else to say which one it was on.
pub(crate) fn snippet_of(element: &web_sys::Element) -> Option<SnippetId> {
    let take = element.closest(".tracks-take").ok().flatten()?;
    take.get_attribute("data-snippet")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use api::{RecordingId, SnippetId};
    use musli_web::web03::prelude::ws;

    use crate::components::{MAX_VELOCITY, MIN_LEN};

    use super::{Asks, NotesAsk, VELOCITY_PIXELS, edited, fitted, velocity_steps};

    /// **The velocity lane's whole range is inside the lane.** However short the
    /// strip is drawn, a drag from its floor to its ceiling is a note going from
    /// silent to as hard as it is struck - otherwise a stem does not follow the
    /// pointer and the lane reads as broken.
    #[test]
    fn a_stem_drag_reaches_the_whole_range_inside_the_lane() {
        for height in [16.0, 30.0, 48.0, 120.0] {
            let up = velocity_steps(height, Some(height));

            assert!(
                up >= i32::from(MAX_VELOCITY),
                "a drag up the whole of a {height}px lane was worth {up} of \
                 {MAX_VELOCITY}"
            );

            assert_eq!(
                velocity_steps(0.0, Some(height)),
                0,
                "a press that has not moved"
            );
            assert_eq!(velocity_steps(-height, Some(height)), -up, "and back down");
        }
    }

    /// **A drag on the note itself is the fine one**, because it has no strip to
    /// read a range off and would otherwise be as coarse as the shortest lane.
    #[test]
    fn a_drag_on_the_note_moves_a_step_every_few_pixels() {
        assert_eq!(velocity_steps(VELOCITY_PIXELS, None), 1);
        assert_eq!(velocity_steps(VELOCITY_PIXELS * 10.0, None), 10);

        assert!(
            velocity_steps(30.0, None) < velocity_steps(30.0, Some(30.0)),
            "a drag on a note is finer than the same drag on its stem"
        );

        assert_eq!(
            velocity_steps(10.0, Some(0.0)),
            velocity_steps(10.0, None),
            "a lane that has not been laid out yet is not a divide by nothing"
        );
    }

    /// One take's notes as they stand at `revision`.
    fn ask(revision: u64) -> NotesAsk {
        NotesAsk {
            recording_id: RecordingId::new(1),
            offset: 0,
            len: 100,
            revision,
        }
    }

    /// A take that has been answered is settled until something moves it, and
    /// forgetting it is what puts the question back.
    #[test]
    fn an_answered_take_is_not_asked_again() {
        let key = (SnippetId::new(7), 0);
        let mut asks = Asks::default();
        let one = ask(1);

        assert!(asks.wanted(key, &one));
        asks.start(key, one, ws::Request::new());
        assert!(!asks.wanted(key, &one));

        assert!(asks.finish(key, &one));
        assert!(!asks.wanted(key, &one));

        asks.forget(key);
        assert!(asks.wanted(key, &one));
    }

    /// **The answer to a fetch made before an edit does not undo the edit.**
    /// The desk answers each request on a task of its own, so the older answer
    /// can arrive last, carrying the notes as they were. A browser test cannot
    /// reach this: the test desk answers in the order it was asked.
    #[test]
    fn a_stale_note_answer_is_dropped() {
        let key = (SnippetId::new(7), 0);
        let mut asks = Asks::default();

        let before = ask(1);
        asks.start(key, before, ws::Request::new());

        let after = ask(2);
        assert!(asks.wanted(key, &after));
        asks.start(key, after, ws::Request::new());

        assert!(!asks.finish(key, &before));
        assert!(asks.finish(key, &after));
    }

    /// A refused edit forgets what the take was asked, so the answer still on
    /// its way is no longer the one being waited for.
    #[test]
    fn a_forgotten_take_drops_the_answer_it_was_waiting_for() {
        let key = (SnippetId::new(7), 0);
        let mut asks = Asks::default();
        let one = ask(1);

        asks.start(key, one, ws::Request::new());
        asks.forget(key);

        assert!(!asks.finish(key, &one));
    }

    /// One note, named by where it starts.
    fn note(at: u64, pitch: u8) -> api::Note {
        api::Note {
            at,
            len: 10,
            channel: 0,
            note: pitch,
            velocity: 100,
        }
    }

    /// **A note drawn past the end of its take is cut to fit, and says so.**
    ///
    /// The take is not grown to hold it: drawing a note is about the notes, and
    /// a take that quietly got longer would be a second edit nobody asked for.
    /// Nor is the note left reaching past the take, where it would be a note
    /// nothing on screen could be aimed at.
    ///
    /// [`MIN_LEN`] is the floor, because a note of no length is a note that was
    /// not drawn at all.
    #[test]
    fn a_note_drawn_past_the_end_of_a_take_is_cut_to_fit() {
        assert_eq!(fitted(0, 100, 1_000), (100, false), "a note well inside");
        assert_eq!(
            fitted(900, 100, 1_000),
            (100, false),
            "and one that just fits"
        );

        assert_eq!(
            fitted(950, 100, 1_000),
            (50, true),
            "a note drawn over the end is cut to the room there is"
        );

        assert_eq!(
            fitted(1_000, 100, 1_000),
            (MIN_LEN, true),
            "and one drawn at the very end is as short as a note can be"
        );

        assert_eq!(
            fitted(2_000, 100, 1_000),
            (MIN_LEN, true),
            "as is one drawn past it altogether"
        );
    }

    /// **A gesture is on screen before the desk has answered for it**, and the
    /// note it moved is where it was put rather than where it was.
    #[test]
    fn an_edit_is_shown_before_the_desk_answers() {
        let notes = [note(0, 60), note(100, 62)];
        let moved = note(300, 62);

        assert_eq!(
            edited(&notes, &[note(100, 62)], &[moved]),
            [note(0, 60), moved],
            "the note is at its new place, and in order"
        );
    }

    /// A removal takes the notes it names and leaves the rest, including a
    /// note of the same pitch that starts somewhere else.
    #[test]
    fn a_removal_takes_only_the_notes_it_names() {
        let notes = [note(0, 60), note(100, 60), note(200, 62)];

        assert_eq!(
            edited(&notes, &[note(100, 60)], &[]),
            [note(0, 60), note(200, 62)]
        );

        assert_eq!(
            edited(&notes, &[], &[]),
            notes,
            "an edit that names nothing"
        );
    }
}
