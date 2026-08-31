//! What a take plays, and the edits that change it.
//!
//! **One implementation, used from both sides.** The browser applies an edit the
//! moment a hand finishes it and the desk applies the same edit when it hears
//! about it, so the two have to agree about what a resize or a cut *means* down
//! to the frame. Written twice they would agree until one of them was changed;
//! written here they cannot disagree at all.
//!
//! See [`SnippetPart`] for what a part is, and [`crate::FadeShape`] for what its
//! level does.

use crate::SnippetPart;

impl SnippetPart {
    /// Where this part ends inside the take.
    #[inline]
    pub fn end(&self) -> u64 {
        self.start.saturating_add(self.len)
    }
}

/// **The whole of one recording, as a take that has never been faded plays it.**
pub fn whole(recording_id: crate::RecordingId, offset: u64, len: u64) -> SnippetPart {
    SnippetPart {
        recording_id,
        start: 0,
        offset,
        len,
        fade_in: 0,
        fade_out: 0,
        shape: crate::FadeShape::default(),
        fade_shape: crate::FadeShape::default(),
    }
}

/// **How long a take is**: how far its longest part reaches.
///
/// Derived rather than stored beside the parts, because a stored length is one
/// that can disagree with them - and every edit here moves parts about.
#[inline]
pub fn len(parts: &[SnippetPart]) -> u64 {
    parts.iter().map(SnippetPart::end).max().unwrap_or(0)
}

/// **Where two parts cross**, as `(the later part, from, to)` in frames from the
/// take's start, one for every seam that overlaps.
///
/// The crossfade *is* the overlap, so this is read off the parts rather than
/// stored: a seam whose parts have been pulled apart answers nothing, which is
/// what makes a gap a gap rather than a crossfade of zero length.
pub fn crossings(parts: &[SnippetPart]) -> impl Iterator<Item = (usize, u64, u64)> + '_ {
    parts.windows(2).enumerate().filter_map(|(at, pair)| {
        let [before, after] = pair else {
            return None;
        };

        (after.start < before.end()).then_some((at + 1, after.start, before.end()))
    })
}

/// **What the take plays, moved and trimmed as one.**
///
/// The head part gives up or takes back frames of its own recording, and every
/// part after it is carried by the same amount so that a crossfade in the middle
/// keeps its overlap. The tail part then reaches exactly as far as the take now
/// does.
pub fn set_stretch(parts: &mut [SnippetPart], offset: u64, len: u64) {
    let one = parts.len() == 1;

    let Some(first) = parts.first_mut() else {
        return;
    };

    let was = first.offset;
    first.offset = offset;

    let forward = offset.saturating_sub(was);
    let back = was.saturating_sub(offset);

    // One part is the ordinary take, and then this is the whole of its stretch.
    if one {
        first.len = len;
        return;
    }

    first.len = first.len.saturating_add(back).saturating_sub(forward);

    for part in parts.iter_mut().skip(1) {
        part.start = part.start.saturating_add(back).saturating_sub(forward);
    }

    if let Some(last) = parts.last_mut() {
        last.len = len.saturating_sub(last.start);
    }
}

/// **Divide what a take plays at `at` frames from its start**, leaving the head
/// in `parts` and answering what the tail plays.
///
/// A part the cut falls inside is divided; the parts either side go whole to one
/// half or the other. So a razor through a crossfade leaves the crossfade on
/// whichever side still holds both of its parts.
///
/// **The cut is a hard edge.** The head gives up its closing fade and the tail
/// its opening one: a fade is a way of arriving at or leaving audio, and there
/// is none at a cut - what is on the other side is the same waveform, sample for
/// sample.
pub fn split(parts: &mut Vec<SnippetPart>, at: u64) -> Vec<SnippetPart> {
    let mut head = Vec::new();
    let mut tail = Vec::new();

    for mut part in parts.drain(..) {
        if part.end() <= at {
            head.push(part);
            continue;
        }

        if part.start >= at {
            part.start -= at;
            tail.push(part);
            continue;
        }

        let over = at - part.start;

        tail.push(SnippetPart {
            recording_id: part.recording_id,
            start: 0,
            offset: part.offset.saturating_add(over),
            len: part.len.saturating_sub(over),
            fade_in: 0,
            fade_out: part.fade_out,
            shape: part.shape,
            fade_shape: part.fade_shape,
        });

        part.len = over;
        part.fade_out = 0;
        head.push(part);
    }

    *parts = head;
    tail
}

#[cfg(test)]
mod tests {
    use crate::{FadeShape, RecordingId, SnippetPart};

    use super::{crossings, len, split};

    fn part(start: u64, offset: u64, len: u64) -> SnippetPart {
        SnippetPart {
            recording_id: RecordingId::new(1),
            start,
            offset,
            len,
            fade_in: 0,
            fade_out: 0,
            shape: FadeShape::default(),
            fade_shape: FadeShape::default(),
        }
    }

    /// **A take is as long as its longest part reaches**, which for a crossfade
    /// is not the sum of the two: they share the stretch they overlap on.
    #[test]
    fn a_crossfade_is_shorter_than_its_parts_laid_end_to_end() {
        let parts = vec![part(0, 0, 1_000), part(800, 0, 1_000)];

        assert_eq!(len(&parts), 1_800, "the two share the 200 they overlap on");

        let [(at, from, to)] = crossings(&parts).collect::<Vec<_>>()[..] else {
            panic!("expected one crossing");
        };

        assert_eq!((at, from, to), (1, 800, 1_000));
    }

    /// Parts that do not reach each other are a gap, and a gap is not a
    /// crossfade of no length.
    #[test]
    fn parts_that_do_not_reach_each_other_do_not_cross() {
        let parts = vec![part(0, 0, 500), part(900, 0, 500)];
        assert_eq!(crossings(&parts).count(), 0);
    }

    /// **A cut inside one part divides that part**, and the halves name the same
    /// recording at the offsets they play.
    #[test]
    fn a_cut_inside_a_part_divides_it() {
        let mut parts = vec![part(0, 64, 1_000)];
        let tail = split(&mut parts, 400);

        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].len, 400);

        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].start, 0, "the tail begins where it begins");
        assert_eq!(tail[0].offset, 464, "and plays on from where the head left");
        assert_eq!(tail[0].len, 600);
    }

    /// **A cut past a crossfade leaves the crossfade whole**, on the side that
    /// still holds both of its parts.
    #[test]
    fn a_cut_past_a_crossfade_leaves_it_whole() {
        let mut parts = vec![part(0, 0, 1_000), part(800, 0, 1_000)];

        // Well past the overlap, which ends at 1000.
        let tail = split(&mut parts, 1_500);

        assert_eq!(parts.len(), 2, "both parts of the crossing stayed");
        assert_eq!(crossings(&parts).count(), 1, "and it is still a crossing");

        assert_eq!(tail.len(), 1, "what is past the cut is the tail alone");
        assert_eq!(tail[0].start, 0);
        assert_eq!(tail[0].len, 300);
    }

    /// **A cut through the middle of a crossfade divides both of its parts**,
    /// because the cut falls inside both: over the overlap the take is playing
    /// two recordings at once, so each side of the razor carries on playing the
    /// piece of each that is on its side.
    ///
    /// Neither side keeps a fade at the cut itself. What is on the other side is
    /// the same pair of waveforms, sample for sample, and a fade there would be
    /// fading out of audio that continues.
    #[test]
    fn a_cut_through_a_crossfade_divides_both_parts() {
        let mut parts = vec![part(0, 0, 1_000), part(800, 0, 1_000)];
        parts[0].fade_out = 200;
        parts[1].fade_in = 200;

        let tail = split(&mut parts, 900);

        assert_eq!(parts.len(), 2, "the head keeps a piece of each");
        assert_eq!(parts[0].len, 900);
        assert_eq!(parts[1].len, 100);
        assert_eq!(parts[0].fade_out, 0, "the cut is a hard edge");
        assert_eq!(parts[1].fade_out, 0);

        // And what is left of the crossing on the head's side is the 100 frames
        // of it that were before the cut.
        assert_eq!(crossings(&parts).count(), 1);

        assert_eq!(tail.len(), 2, "and the tail keeps the rest of each");
        assert_eq!(tail[0].fade_in, 0, "the other side of the edge is hard too");
        assert_eq!(tail[1].fade_in, 0);
        assert_eq!(tail[0].offset, 900, "each plays on from where it left off");
        assert_eq!(tail[1].offset, 100);
    }
}
