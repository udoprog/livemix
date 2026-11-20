//! A MIDI take's notes, drawn where a waveform would be.
//!
//! **A note is an element rather than a shape in one drawing**, which a
//! waveform is. The reason is that a note is a thing you point at: it is
//! selected, dragged, resized and deleted, it wants a tooltip saying how hard
//! it was struck, and a browser test has to be able to name one. A single path
//! hit-tested by arithmetic would be cheaper to paint and impossible to aim at
//! or to assert about.
//!
//! **The velocity lane is the same notes drawn a second time**, as a stem each
//! standing on the floor of a strip under the roll, and it is drawn only where
//! the take has room for one. It is the only gesture of the roll a hand can see
//! without holding a modifier first, which is why it is here rather than left to
//! the colour a note is drawn in.

use crate::class;
use std::collections::HashSet;
use std::rc::Rc;

use yew::prelude::*;

/// **The most notes one take draws.** A take past this is being read rather
/// than edited, and the browser is better off drawing a thousand notes quickly
/// than every note slowly.
const MAX_NOTES: usize = 4096;

/// The pitches within an octave that a keyboard draws black.
const BLACK: [u8; 5] = [1, 3, 6, 8, 10];

/// The twelve pitches, named the way a keyboard is.
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Whether a pitch is one a keyboard draws black. The roll's rows and the
/// virtual instrument's keys are the same keyboard seen from two sides, so
/// they answer this once.
#[inline]
pub(crate) fn is_black(pitch: u8) -> bool {
    BLACK.contains(&(pitch % 12))
}

/// **Where one pitch's row sits and how tall it is**, as percentages of a lane
/// showing `span` semitones upward from `low`. Pitch runs up the drawing, so the
/// highest note is at the top.
///
/// The roll's shaded rows, the notes drawn over them and the editor's keyboard
/// down the left are the same keyboard seen three times, and a row that agreed
/// with the keys about which pitches are black but not about where they are
/// would be exactly as wrong as one that had the colours backwards. So a pitch
/// is placed here once and every drawing asks.
pub(crate) fn row_of(low: u8, span: u8, pitch: u8) -> (f64, f64) {
    (
        row_top(low, span, f64::from(pitch)),
        100.0 / f64::from(span.max(1)),
    )
}

/// **How far down a lane a pitch falls**, as a percentage, for a pitch that need
/// not be a whole semitone.
///
/// A sweep is drawn where the pointer was let go rather than snapped to a row,
/// and [`row_of`] is this same placement asked about a whole pitch: a pitch's
/// own row begins here and runs down to the semitone below it, which is what
/// says that a reading of `60.5` is halfway through the row that 61 is drawn in.
pub(crate) fn row_top(low: u8, span: u8, pitch: f64) -> f64 {
    let span = span.max(1);
    let high = f64::from(low.saturating_add(span.saturating_sub(1)));

    (high - pitch) * (100.0 / f64::from(span))
}

/// What a pitch is called, name and octave, the way a keyboard is labelled.
/// Not a sentence, so it is the same in every language; see [`is_black`].
pub(crate) fn pitch_name(pitch: u8) -> String {
    let name = NAMES
        .get(usize::from(pitch % 12))
        .copied()
        .unwrap_or_default();

    format!("{name}{}", octave_of(pitch))
}

/// The octave a pitch is in, counted so that C4 is middle C.
#[inline]
pub(crate) fn octave_of(pitch: u8) -> i32 {
    i32::from(pitch / 12) - 1
}

/// **What a note is called, and how hard it was struck**, which is what a note
/// says about itself when you rest on it. Not a sentence, so it is the same in
/// every language and asks the catalogue for nothing.
fn said(note: &api::Note) -> String {
    format!("{} {}", pitch_name(note.note), note.velocity)
}

/// The lowest and the highest note there is.
pub(crate) const MIN_PITCH: u8 = 0;
pub(crate) const MAX_PITCH: u8 = 127;

/// What names one note of a take and nothing else; see [`api::Note::key`].
pub(crate) type NoteKey = (u8, u8, u64);

/// Which part of a note a press landed on, which is what it means to drag it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grab {
    Body,
    Head,
    Tail,
    Velocity,
}

/// **What a drag has done to the notes it holds, before the desk has been told
/// anything.** The roll draws a picked note moved by this and everything else
/// where it is, so a drag is one number changing rather than a list of notes
/// being rebuilt on every pointer event.
///
/// A drag on a note's head is `at` forward and `len` back by the same amount,
/// which is why there is no third field saying which end was taken hold of.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Nudge {
    pub(crate) at: i64,
    pub(crate) pitch: i32,
    pub(crate) len: i64,
    pub(crate) velocity: i32,
}

impl Nudge {
    /// Keep the onset reachable in its owning part without truncating a held
    /// note at a razor cut. Head drags still leave the release where it was.
    pub(crate) fn in_part(&self, note: &api::Note, offset: u64, len: u64) -> api::Note {
        let mut moved = self.applied(note);
        moved.at = moved.at.clamp(
            offset,
            offset
                .saturating_add(len)
                .saturating_sub(MIN_LEN)
                .max(offset),
        );
        if self.len == 0 {
            moved.len = note.len;
        } else if self.len == self.at.saturating_neg() {
            moved.len = note.end().saturating_sub(moved.at).max(MIN_LEN);
        }
        moved
    }

    /// Whether this moves anything at all.
    #[inline]
    pub(crate) fn is_still(&self) -> bool {
        *self == Self::default()
    }

    /// One note as this drag would leave it, held to the keyboard and to a
    /// length that can still be seen.
    pub(crate) fn applied(&self, note: &api::Note) -> api::Note {
        let min = MIN_LEN as i64;

        // **Where the note ends is worked out first, and the start is held to
        // it.** `Grab::Head` sends `at` and `len` in equal and opposite
        // amounts, so the end is what it must not move - and clamping the two
        // independently let a head dragged past its own tail take the tail with
        // it, or a head dragged off the start stretch the note to five thousand
        // frames. A tail grab and a whole-note move both fall out of the same
        // arithmetic: the end travels by `at + len` either way.
        let end = (note.at as i64)
            .saturating_add(note.len as i64)
            .saturating_add(self.at)
            .saturating_add(self.len)
            .max(min);

        let at = (note.at as i64)
            .saturating_add(self.at)
            .clamp(0, end.saturating_sub(min));

        let len = end.saturating_sub(at).max(min) as u64;
        let at = at as u64;

        let pitch = (i32::from(note.note) + self.pitch).clamp(0, i32::from(MAX_PITCH)) as u8;

        let velocity =
            (i32::from(note.velocity) + self.velocity).clamp(1, i32::from(MAX_VELOCITY)) as u8;

        api::Note {
            at,
            len,
            channel: note.channel,
            note: pitch,
            velocity,
        }
    }
}

/// The shortest a note may be dragged to, in frames. A note of no length is one
/// that cannot be seen and cannot be taken hold of again.
pub(crate) const MIN_LEN: u64 = 1;

/// The hardest a note can be struck.
pub(crate) const MAX_VELOCITY: u8 = 127;

/// **A sweep under way over one part's notes**, in the coordinates the roll
/// already draws in: frames of the recording, as [`api::Note::at`] is, and
/// pitch as the pointer read it rather than as a whole semitone.
///
/// The roll is asked for this rather than left to measure the page, so the
/// rectangle is placed by the same arithmetic that placed the notes under it
/// and cannot drift from them when the keyboard is zoomed or panned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RollBand {
    pub(crate) from_at: f64,
    pub(crate) to_at: f64,
    pub(crate) from_pitch: f64,
    pub(crate) to_pitch: f64,
}

pub(crate) struct PianoRoll;

/// Derived for the builder alone; the comparison beneath it is the point of
/// this component and is written out by hand, the way [`crate::components::Waveform`]'s is.
#[derive(Properties)]
pub(crate) struct PianoRollProps {
    pub(crate) notes: Option<Rc<Vec<api::Note>>>,
    pub(crate) picked: Rc<HashSet<NoteKey>>,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) low: u8,
    pub(crate) span: u8,
    pub(crate) nudge: Nudge,
    pub(crate) lane: bool,
    #[prop_or_default]
    pub(crate) band: Option<RollBand>,
    pub(crate) press: Callback<(NoteKey, Grab, PointerEvent)>,
    pub(crate) continuation_title: AttrValue,
}

impl PartialEq for PianoRollProps {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.offset != other.offset
            || self.len != other.len
            || self.low != other.low
            || self.span != other.span
            || self.nudge != other.nudge
            || self.lane != other.lane
            || self.band != other.band
            || self.press != other.press
            || self.continuation_title != other.continuation_title
        {
            return false;
        }

        if !Rc::ptr_eq(&self.picked, &other.picked) {
            return false;
        }

        match (&self.notes, &other.notes) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Component for PianoRoll {
    type Message = ();
    type Properties = PianoRollProps;

    fn create(_: &Context<Self>) -> Self {
        Self
    }

    /// Yew hands every render's props to a struct component whether or not they
    /// differ, so this is where the skip is decided.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props() != old
    }

    /// A note stacks above `.tracks-edge`, the take's own resize grip, so a
    /// note's head and tail stay reachable at the row it stands in; the edge is
    /// what a hand reaches for at the rows a note does not cover. The velocity
    /// lane it stands on takes no pointer of its own: a press between two
    /// stems still drags the take, the way a press anywhere else on it does.
    /// Its stem draws the same fill, edge and picked state as the note it
    /// belongs to, so the two read as one thing.
    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();

        let span = props.span.max(1);
        let high = props.low.saturating_add(span.saturating_sub(1));

        let len = props.len.max(1) as f64;
        let press = &props.press;

        let rows = (0..span).filter_map(|step| {
            let pitch = props.low.checked_add(step)?;
            let black = is_black(pitch);
            let octave = pitch % 12 == 0;

            if !black && !octave {
                return None;
            }

            let (top, height) = row_of(props.low, span, pitch);

            Some(html! {
                <span
                    key={pitch}
                    class={classes!(
                        class::PIANO_ROW,
                        black.then_some(class::PIANO_ROW_BLACK),
                        octave.then_some(class::PIANO_ROW_OCTAVE),
                    )}
                    data-test="piano-row"
                    data-note={pitch.to_string()}
                    style={format!("top: {top:.4}%; height: {height:.4}%")}
                />
            })
        });

        let notes = props
            .notes
            .iter()
            .flat_map(|notes| notes.iter())
            .take(MAX_NOTES)
            .filter_map(|note| {
                let (key, picked, drawn) = shown(props, high, note)?;

                let owned = note.starts_in(props.offset, props.len);

                let left = (drawn.at as f64 - props.offset as f64) / len * 100.0;
                let width = (drawn.len as f64 / len * 100.0).max(0.4);
                let (top, row) = row_of(props.low, span, drawn.note);

                let press = press.clone();

                let grab = move |part: Grab| {
                    let press = press.clone();

                    Callback::from(move |e: PointerEvent| {
                        if e.button() != 0 {
                            return;
                        }

                        e.stop_propagation();
                        if !owned { return; }
                        press.emit((key, part, e));
                    })
                };

                Some(html! {
                    <span
                        key={format!("{}-{}-{}", note.channel, note.note, note.at)}
                        class={classes!(class::PIANO_NOTE, picked.then_some(class::PICKED), (!owned).then_some(class::PIANO_NOTE_CONTINUATION))}
                        aria-disabled={(!owned).to_string()}
                        data-test="note"
                        data-note={drawn.note.to_string()}
                        data-channel={drawn.channel.to_string()}
                        data-velocity={drawn.velocity.to_string()}
                        data-at={drawn.at.to_string()}
                        data-len={drawn.len.to_string()}
                        title={if owned { AttrValue::from(said(&drawn)) } else { props.continuation_title.clone() }}
                        style={format!(
                            "left: {left:.4}%; width: {width:.4}%; \
                             top: {top:.4}%; height: {row:.4}%; \
                             --velocity: {:.3}",
                            f64::from(drawn.velocity) / f64::from(MAX_VELOCITY),
                        )}
                        onpointerdown={grab(Grab::Body)}
                    >
                        <span class={class::PIANO_NOTE_HEAD} onpointerdown={grab(Grab::Head)} />
                        <span class={class::PIANO_NOTE_TAIL} onpointerdown={grab(Grab::Tail)} />
                    </span>
                })
            });

        let stems = props
            .notes
            .iter()
            .flat_map(|notes| notes.iter())
            .take(MAX_NOTES)
            .filter(|note| note.starts_in(props.offset, props.len))
            .filter_map(|note| {
                let (key, picked, drawn) = shown(props, high, note)?;

                let left = (drawn.at as f64 - props.offset as f64) / len * 100.0;
                let stem = f64::from(drawn.velocity) / f64::from(MAX_VELOCITY) * 100.0;

                let press = press.clone();

                let grab = Callback::from(move |e: PointerEvent| {
                    if e.button() != 0 {
                        return;
                    }

                    e.stop_propagation();
                    press.emit((key, Grab::Velocity, e));
                });

                Some(html! {
                    <span
                        key={format!("{}-{}-{}", note.channel, note.note, note.at)}
                        class={classes!(class::PIANO_STEM, picked.then_some(class::PICKED))}
                        data-test="stem"
                        data-note={drawn.note.to_string()}
                        data-channel={drawn.channel.to_string()}
                        data-at={drawn.at.to_string()}
                        data-velocity={drawn.velocity.to_string()}
                        title={said(&drawn)}
                        style={format!("left: {left:.4}%; height: {stem:.4}%")}
                        onpointerdown={grab}
                    />
                })
            });

        html! {
            <>
                <span
                    class={classes!(class::PIANO_ROLL, props.lane.then_some(class::PIANO_ROLL_LINED))}
                    data-test="piano-roll"
                >
                    {for rows}
                    {for notes}
                    {band_mark(props, span)}
                </span>
                if props.lane {
                    <span class={class::PIANO_VELOCITY} data-test="velocity-lane">
                        {for stems}
                    </span>
                }
            </>
        }
    }
}

/// **The sweep, drawn.** It carries the list's own selection band rather than a
/// second rectangle that looks like one, so a sweep over the notes and a sweep
/// over the takes are the same mark.
///
/// The rectangle is the one the pointer swept and is not rounded to whole rows
/// or whole frames: what it covers is what it picks, and a mark that stopped on
/// a row's edge would be claiming a selection nobody made.
fn band_mark(props: &PianoRollProps, span: u8) -> Html {
    let Some(band) = props.band else {
        return Html::default();
    };

    let len = props.len.max(1) as f64;
    let offset = props.offset as f64;

    let left = (band.from_at.min(band.to_at) - offset) / len * 100.0;
    let right = (band.from_at.max(band.to_at) - offset) / len * 100.0;

    let top = row_top(props.low, span, band.from_pitch.max(band.to_pitch));
    let bottom = row_top(props.low, span, band.from_pitch.min(band.to_pitch));

    html! {
        <span
            class={class::TRACKS_BAND}
            data-test="note-band"
            style={format!(
                "left: {left:.4}%; width: {:.4}%; top: {top:.4}%; height: {:.4}%",
                (right - left).max(0.0),
                (bottom - top).max(0.0),
            )}
        />
    }
}

/// **One note as the roll draws it**, which is the note itself until a drag is
/// under way and it is picked. `None` where it falls outside the keyboard the
/// lane is showing, so the roll and the velocity lane below it draw the same
/// notes without asking twice.
fn shown(props: &PianoRollProps, high: u8, note: &api::Note) -> Option<(NoteKey, bool, api::Note)> {
    let key = note.key();
    let picked = note.starts_in(props.offset, props.len) && props.picked.contains(&key);

    let drawn = match picked && !props.nudge.is_still() {
        true => props.nudge.in_part(note, props.offset, props.len),
        false => *note,
    };

    (drawn.note >= props.low && drawn.note <= high).then_some((key, picked, drawn))
}

/// **What of the keyboard a lane shows**, as the lowest note drawn and how many
/// semitones stand above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pitch {
    pub(crate) low: u8,
    pub(crate) span: u8,
}

/// **The closest the keyboard zooms**, which is a third of an octave. Nearer
/// than this a lane holds four rows and the drawing stops saying anything about
/// where a note sits.
pub(crate) const MIN_SPAN: u8 = 4;

/// The most, which is the whole keyboard.
pub(crate) const MAX_SPAN: u8 = 128;

/// **The narrowest a fit will make the keyboard**, which is an octave and is
/// deliberately not [`MIN_SPAN`]. A fit that landed on the zoom's own floor
/// would leave a lane nobody had touched already zoomed as far in as it goes,
/// and the wheel would then do nothing in the direction people try first.
const FIT_SPAN: u8 = 12;

/// How many semitones a lane shows before anybody has zoomed one.
pub(crate) const DEFAULT_SPAN: u8 = 24;

impl Default for Pitch {
    /// The two octaves either side of middle C, which is where a keyboard is
    /// played and so where a take with nothing in it is worth looking.
    #[inline]
    fn default() -> Self {
        Self {
            low: 48,
            span: DEFAULT_SPAN,
        }
    }
}

impl Pitch {
    /// The highest note shown.
    #[inline]
    pub(crate) fn high(&self) -> u8 {
        self.low.saturating_add(self.span.saturating_sub(1))
    }

    /// **What of the keyboard these notes need**, with a semitone of air either
    /// side and never narrower than [`MIN_SPAN`].
    ///
    /// This is what a lane shows until somebody zooms it, and it is why a take
    /// reads correctly the moment it is drawn rather than after a gesture.
    pub(crate) fn fitted(notes: impl IntoIterator<Item = u8>) -> Option<Self> {
        let mut low = MAX_PITCH;
        let mut high = MIN_PITCH;
        let mut any = false;

        for note in notes {
            low = low.min(note);
            high = high.max(note);
            any = true;
        }

        if !any {
            return None;
        }

        let low = low.saturating_sub(1);
        let high = high.saturating_add(1);

        let span = high.saturating_sub(low).saturating_add(1).max(FIT_SPAN);

        Some(Self { low, span }.held())
    }

    /// The window held to the keyboard: no wider than it, and not hanging off
    /// either end of it.
    pub(crate) fn held(self) -> Self {
        let span = self.span.clamp(MIN_SPAN, MAX_SPAN);
        let low = self
            .low
            .min(MAX_PITCH.saturating_sub(span.saturating_sub(1)));

        Self { low, span }
    }

    /// **Zoom about a point, keeping the pitch under it where it is.** `held` is
    /// how far down the drawing the pointer sits, 0 at the top; `steps` is
    /// notches of the wheel, positive to show more.
    ///
    /// This is the same arithmetic the timeline's own zoom does with seconds,
    /// and it is deliberately the same: a zoom that keeps the left edge rather
    /// than the pointer is the thing that makes an editor feel wrong.
    pub(crate) fn zoomed(self, steps: i32, held: f64) -> Self {
        let span = f64::from(self.span) * ZOOM_STEP.powi(steps);
        let span = span.round().clamp(f64::from(MIN_SPAN), f64::from(MAX_SPAN));

        let focus = f64::from(self.high()) - held * f64::from(self.span);
        let low = (focus - (1.0 - held) * span + 1.0).round();

        Self {
            low: low.clamp(0.0, f64::from(MAX_PITCH)) as u8,
            span: span as u8,
        }
        .held()
    }

    /// Move the window up or down the keyboard by `steps` semitones.
    pub(crate) fn panned(self, steps: i32) -> Self {
        let low = (i32::from(self.low) + steps).clamp(0, i32::from(MAX_PITCH)) as u8;
        Self { low, ..self }.held()
    }

    /// Which pitch is drawn `held` of the way down the window.
    #[allow(
        dead_code,
        reason = "the zoom's own test is what asks this, and an expect goes \
                  unfulfilled in a test build"
    )]
    pub(crate) fn at(&self, held: f64) -> f64 {
        f64::from(self.high()) - held * f64::from(self.span)
    }
}

/// What one notch of the wheel multiplies or divides the pitch window by. The
/// timeline's own step, so the two axes travel at the same rate.
const ZOOM_STEP: f64 = 1.25;

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::rc::Rc;

    use yew::{AttrValue, Callback};

    use super::{
        DEFAULT_SPAN, FIT_SPAN, MAX_PITCH, MAX_SPAN, MIN_SPAN, Nudge, PianoRollProps, Pitch,
        is_black, pitch_name, row_of,
    };

    /// **The shaded rows are the black keys and nothing else.** The complaint
    /// that started this was that the banding looked inverted, and a name is the
    /// only thing that says which pitch a row is meant to be: `is_black` is
    /// asserted against the sharps of every octave of the keyboard rather than
    /// against the same five numbers it is written from.
    #[test]
    fn the_shaded_pitches_are_the_ones_a_keyboard_draws_black() {
        for pitch in 0..=MAX_PITCH {
            let named = pitch_name(pitch);
            let sharp = named.contains('#');

            assert_eq!(
                is_black(pitch),
                sharp,
                "{named} is drawn {} and named {}",
                match is_black(pitch) {
                    true => "black",
                    false => "white",
                },
                match sharp {
                    true => "sharp",
                    false => "natural",
                }
            );

            assert!(
                !(is_black(pitch) && pitch % 12 == 0),
                "{named} is both a black key and the C an octave is counted from"
            );
        }
    }

    /// **One pitch is placed once**, so the roll's shaded rows, the notes over
    /// them and the pane's keyboard cannot drift apart. Hand-tracing the two
    /// call sites proves they agree today; this proves the arithmetic itself,
    /// and the browser regression beside it proves the drawing does.
    ///
    /// What is asserted is what a misalignment would break: rows run downward
    /// from the highest pitch, they tile the lane exactly, an octave is always
    /// twelve rows, and no row hangs outside the drawing at any zoom.
    #[test]
    fn a_pitch_is_placed_in_the_same_row_by_everything_that_draws_it() {
        for (low, span) in [
            (0, MAX_SPAN),
            (48, DEFAULT_SPAN),
            (60, MIN_SPAN),
            (36, FIT_SPAN),
            (116, 12),
        ] {
            let high = low + span - 1;
            let (_, height) = row_of(low, span, low);

            assert!(
                (height * f64::from(span) - 100.0).abs() < 1e-9,
                "{span} rows of {height}% do not fill the lane"
            );

            let (top_of_high, _) = row_of(low, span, high);
            assert!(
                top_of_high.abs() < 1e-9,
                "the highest pitch is not at the top of the drawing"
            );

            let (top_of_low, _) = row_of(low, span, low);
            assert!(
                (top_of_low + height - 100.0).abs() < 1e-9,
                "the lowest pitch does not reach the floor of the drawing"
            );

            for pitch in low..=high {
                let (top, _) = row_of(low, span, pitch);

                assert!(
                    (0.0..=100.0 - height + 1e-9).contains(&top),
                    "{} sits at {top}% of a lane showing {low}..={high}",
                    pitch_name(pitch)
                );

                if pitch < high {
                    let (above, _) = row_of(low, span, pitch + 1);

                    assert!(
                        (top - above - height).abs() < 1e-9,
                        "{} and the semitone above it do not sit one row apart",
                        pitch_name(pitch)
                    );
                }

                if pitch + 12 <= high {
                    let (octave, _) = row_of(low, span, pitch + 12);

                    assert!(
                        (top - octave - height * 12.0).abs() < 1e-9,
                        "{} is not twelve rows below its own octave",
                        pitch_name(pitch)
                    );
                }
            }
        }
    }

    /// **A fit shows every note and a little air**, and never less than an
    /// octave however few notes there are.
    #[test]
    fn a_fit_shows_every_note_with_air_around_it() {
        let fitted = Pitch::fitted([60, 64, 67]).expect("notes to fit to");

        assert!(fitted.low <= 59, "a semitone below the lowest");
        assert!(fitted.high() >= 68, "a semitone above the highest");
        assert!(fitted.span >= FIT_SPAN);

        let one = Pitch::fitted([60]).expect("one note still fits");
        assert_eq!(
            one.span, FIT_SPAN,
            "one note is still an octave of keyboard"
        );
        assert!(one.low <= 60 && one.high() >= 60);

        const {
            assert!(
                FIT_SPAN > MIN_SPAN,
                "a fit that lands on the zoom's floor leaves the wheel nothing to do"
            )
        };

        assert_eq!(Pitch::fitted([]), None, "nothing to fit to");

        let whole = Pitch::fitted([0, 127]).expect("the whole keyboard");
        assert_eq!(whole.span, MAX_SPAN);
        assert_eq!(whole.low, 0);
    }

    /// **A zoom keeps the pitch under the pointer under the pointer.** This is
    /// the property the whole gesture exists for, so it is asserted at the top
    /// of the drawing, at the bottom and in the middle.
    #[test]
    fn a_zoom_holds_the_pitch_under_the_pointer() {
        for held in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for steps in [-3, -1, 1, 3] {
                let was = Pitch {
                    low: 48,
                    span: DEFAULT_SPAN,
                };

                let under = was.at(held);
                let now = was.zoomed(steps, held);

                if now.span == was.span {
                    continue;
                }

                let moved = (now.at(held) - under).abs();

                assert!(
                    moved <= 1.0,
                    "{held} of the way down, {steps} notches: {under} became {}",
                    now.at(held)
                );
            }
        }
    }

    /// **A window never hangs off the end of the keyboard**, however far it is
    /// zoomed or panned.
    #[test]
    fn a_window_stays_on_the_keyboard() {
        let mut pitch = Pitch::default();

        for steps in [40, -200, 400, -1, 1] {
            pitch = pitch.panned(steps);

            assert!(pitch.span >= MIN_SPAN && pitch.span <= MAX_SPAN);
            assert!(pitch.high() <= MAX_PITCH, "{pitch:?}");
        }

        for steps in [-20, 20, -1, 1] {
            pitch = pitch.zoomed(steps, 0.5);

            assert!(pitch.span >= MIN_SPAN && pitch.span <= MAX_SPAN);
            assert!(pitch.high() <= MAX_PITCH, "{pitch:?}");
        }
    }

    /// **Dragging a note's head leaves its tail where it is.** `Grab::Head`
    /// sends `at` and `len` in equal and opposite amounts, and clamping the two
    /// independently meant the tail travelled: a head dragged past its own tail
    /// pushed the end forward, and a head dragged off the start stretched the
    /// note rather than stopping at zero. Both were visible live. The shape the
    /// test beside this one uses - `at` and `len` both negative - is one no
    /// grab produces, which is why it never saw either.
    #[test]
    fn a_head_drag_leaves_the_tail_where_it_is() {
        let note = api::Note {
            at: 1_000,
            len: 100,
            channel: 0,
            note: 60,
            velocity: 100,
        };

        let end = |n: &api::Note| n.at + n.len;

        // A head dragged well past its own tail: the note collapses to the
        // shortest it may be, against the tail rather than beyond it.
        let past = Nudge {
            at: 500,
            len: -500,
            pitch: 0,
            velocity: 0,
        }
        .applied(&note);

        assert_eq!(
            end(&past),
            end(&note),
            "the tail moved when only the head was dragged"
        );

        assert_eq!(past.len, super::MIN_LEN, "the note did not collapse");

        // A head dragged off the start: it stops at zero and the tail stays.
        let short = api::Note { at: 100, ..note };

        let off = Nudge {
            at: -5_000,
            len: 5_000,
            pitch: 0,
            velocity: 0,
        }
        .applied(&short);

        assert_eq!(off.at, 0, "a note cannot start before the recording does");

        assert_eq!(
            end(&off),
            end(&short),
            "the note stretched to meet a start it was not allowed to reach"
        );

        // A whole-note move takes the tail with it, which is the other half of
        // the same arithmetic.
        let moved = Nudge {
            at: 250,
            len: 0,
            pitch: 0,
            velocity: 0,
        }
        .applied(&note);

        assert_eq!(moved.at, 1_250);
        assert_eq!(moved.len, note.len, "a move changed the length");
    }

    #[test]
    fn a_note_cannot_be_nudged_out_of_its_owning_part() {
        let note = api::Note {
            at: 120,
            len: 240,
            channel: 0,
            note: 60,
            velocity: 100,
        };
        assert!(note.starts_in(100, 140));
        assert!(
            !note.starts_in(240, 140),
            "the clipped tail is not another editable note"
        );
        for (delta, at) in [(-10_000, 100), (10_000, 239)] {
            let moved = Nudge {
                at: delta,
                ..Nudge::default()
            }
            .in_part(&note, 100, 140);
            assert_eq!((moved.at, moved.len), (at, note.len));
            let head = Nudge {
                at: delta,
                len: -delta,
                ..Nudge::default()
            }
            .in_part(&note, 100, 140);
            assert!(head.starts_in(100, 140));
            assert_eq!(head.end(), note.end());
        }
    }

    /// **A drag holds a note to the keyboard, to a length and to a velocity**,
    /// rather than letting one wrap round or vanish.
    #[test]
    fn a_drag_is_held_to_what_a_note_can_be() {
        let note = api::Note {
            at: 100,
            len: 200,
            channel: 0,
            note: 2,
            velocity: 4,
        };

        let down = Nudge {
            at: -1_000,
            pitch: -12,
            len: -1_000,
            velocity: -100,
        }
        .applied(&note);

        assert_eq!(down.at, 0, "a note cannot start before the recording does");
        assert_eq!(down.note, 0);
        assert_eq!(down.len, super::MIN_LEN);
        assert_eq!(down.velocity, 1, "a velocity of nothing is a release");

        let up = Nudge {
            at: 0,
            pitch: 127,
            len: 0,
            velocity: 127,
        }
        .applied(&note);

        assert_eq!(up.note, MAX_PITCH);
        assert_eq!(up.velocity, super::MAX_VELOCITY);
    }

    /// **A note under a drag is one note everywhere it is drawn.** `shown` is
    /// what both the roll and the velocity lane below it draw from, and it
    /// answers with the note the drag is making rather than the one on file.
    /// Everything read off the element has to come from that one answer: the
    /// stem is positioned from its onset, so a stem that named the stored onset
    /// instead would stand at one place and say another, and disagree with the
    /// note body above it, which names the drawn one.
    #[test]
    fn a_note_under_a_drag_is_drawn_and_named_from_the_same_note() {
        let note = api::Note {
            at: 1_000,
            len: 100,
            channel: 0,
            note: 60,
            velocity: 100,
        };

        let props = |nudge: Nudge, picked: bool| PianoRollProps {
            notes: None,
            picked: Rc::new(match picked {
                true => HashSet::from([note.key()]),
                false => HashSet::new(),
            }),
            offset: 0,
            len: 10_000,
            low: 0,
            span: MAX_SPAN,
            nudge,
            lane: true,
            band: None,
            press: Callback::noop(),
            continuation_title: AttrValue::default(),
        };

        let moved = Nudge {
            at: 400,
            len: 0,
            pitch: 0,
            velocity: 0,
        };

        let high = MAX_PITCH;

        let (_, picked, drawn) =
            super::shown(&props(moved, true), high, &note).expect("the note is on the keyboard");

        assert!(picked, "a drag draws the note it is holding");

        assert_eq!(
            drawn.at,
            note.at + 400,
            "the drawn note did not take the drag's onset"
        );

        assert_ne!(
            drawn.at, note.at,
            "the drawn onset and the stored one have to differ, or this proves nothing"
        );

        // A note nothing is dragging is itself, so the two readings agree and
        // there is nothing to get wrong.
        let (_, picked, still) =
            super::shown(&props(Nudge::default(), false), high, &note).expect("still on it");

        assert!(!picked);
        assert_eq!(still.at, note.at);
    }
}
