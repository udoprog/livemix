//! What a take plays, and the edits that change it.

use musli::{Decode, Encode};

use crate::{SnippetPart, Value, ValueExt};

/// The first complete-list format replaces unversioned indexed part rows.
const VERSION: u32 = 1;

#[derive(Encode, Decode)]
struct Stored<T> {
    version: u32,
    parts: T,
}

/// Store the complete collection in one value so a shorter list replaces it.
pub fn encode(parts: &[SnippetPart]) -> Option<Value> {
    crate::value_of(&Stored {
        version: VERSION,
        parts,
    })
}

/// Reject unsupported collections as a whole; no indexed-row fallback exists.
pub fn decode(value: &Value) -> Option<Vec<SnippetPart>> {
    let stored: Stored<Vec<SnippetPart>> = value.decode()?;
    (stored.version == VERSION).then_some(stored.parts)
}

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
#[inline]
pub fn len(parts: &[SnippetPart]) -> u64 {
    parts.iter().map(SnippetPart::end).max().unwrap_or(0)
}

/// The recording the take begins in, which for a take of one part is the only
/// one it plays.
#[inline]
pub fn recording_id(parts: &[SnippetPart]) -> crate::RecordingId {
    parts
        .first()
        .map(|part| part.recording_id)
        .unwrap_or_default()
}

/// Where the take begins inside the recording it begins in.
#[inline]
pub fn offset(parts: &[SnippetPart]) -> u64 {
    parts.first().map(|part| part.offset).unwrap_or(0)
}

/// **Where two parts cross**, as `(the later part, from, to)` in frames from the
/// take's start, one for every seam that overlaps.
pub fn crossings(parts: &[SnippetPart]) -> impl Iterator<Item = (usize, u64, u64)> + '_ {
    parts.windows(2).enumerate().filter_map(|(at, pair)| {
        let [before, after] = pair else {
            return None;
        };

        (after.start < before.end()).then_some((at + 1, after.start, before.end()))
    })
}

/// **Where a take's material sits inside it**, which a take of one part can
/// say and a crossfade cannot: `lead` is empty stretch before the material
/// begins, and the take is that much longer than what it plays.
///
/// A take of more than one part answers to [`set_stretch`] instead. Its parts
/// already stand at their own offsets inside it, and a lead over the whole
/// would have to decide what happened to every seam.
pub fn set_placement(parts: &mut [SnippetPart], lead: u64, offset: u64, len: u64) {
    let [only] = parts else {
        set_stretch(parts, offset, len);
        return;
    };

    only.start = lead;
    only.offset = offset;
    only.len = len;
}

/// **What the take plays, moved and trimmed as one.**
pub fn set_stretch(parts: &mut [SnippetPart], offset: u64, len: u64) {
    let one = parts.len() == 1;

    let Some(first) = parts.first_mut() else {
        return;
    };

    let was = first.offset;
    first.offset = offset;

    let forward = offset.saturating_sub(was);
    let back = was.saturating_sub(offset);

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

/// What cutting a take to a recording's new end did to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    /// Nothing of the take reached past the end.
    Untouched,
    /// A part ran past the end and now stops at it.
    Shortened,
    /// A part starts at or past the end, so it has nothing left to play. It is
    /// left as it was, for somebody to move or remove.
    Stranded,
}

/// **Cut every part playing `recording_id` to end by `frames`**, the length
/// that recording now has. A part that starts past it is left alone and
/// answered [`Clip::Stranded`], which wins over a shortened part of the same
/// take.
pub fn clip(parts: &mut [SnippetPart], recording_id: crate::RecordingId, frames: u64) -> Clip {
    let mut clip = Clip::Untouched;

    for part in parts.iter_mut().filter(|p| p.recording_id == recording_id) {
        if part.offset >= frames {
            clip = Clip::Stranded;
            continue;
        }

        if part.offset.saturating_add(part.len) > frames {
            part.len = frames - part.offset;
            part.fade_in = part.fade_in.min(part.len);
            part.fade_out = part.fade_out.min(part.len - part.fade_in);

            if clip == Clip::Untouched {
                clip = Clip::Shortened;
            }
        }
    }

    clip
}

/// Whether any part playing `recording_id` starts at or past `frames`, so has
/// nothing of that recording left to play.
pub fn stranded(parts: &[SnippetPart], recording_id: crate::RecordingId, frames: u64) -> bool {
    parts
        .iter()
        .any(|p| p.recording_id == recording_id && p.offset >= frames)
}

#[cfg(test)]
mod tests {
    use crate::{FadeShape, RecordingId, SnippetPart};

    use super::{Clip, clip, crossings, len, split, stranded};

    /// A shorter file cuts the takes that run past its end and leaves the ones
    /// that start past it where they are, to be marked.
    #[test]
    fn a_shorter_recording_cuts_takes_to_its_end() {
        let id = RecordingId::new(1);

        let mut whole = vec![part(0, 0, 1000)];
        whole[0].fade_out = 300;
        assert_eq!(clip(&mut whole, id, 600), Clip::Shortened);
        assert_eq!(whole[0].len, 600);
        assert_eq!(whole[0].fade_out, 300);

        let mut faded = vec![part(0, 0, 1000)];
        faded[0].fade_in = 400;
        faded[0].fade_out = 400;
        assert_eq!(clip(&mut faded, id, 500), Clip::Shortened);
        assert!(faded[0].fade_in + faded[0].fade_out <= faded[0].len);

        let mut inside = vec![part(0, 100, 200)];
        assert_eq!(clip(&mut inside, id, 600), Clip::Untouched);
        assert_eq!(inside[0].len, 200);

        let mut late = vec![part(0, 700, 200)];
        assert_eq!(clip(&mut late, id, 600), Clip::Stranded);
        assert_eq!(late[0].len, 200, "a stranded part is left as it was");
        assert!(stranded(&late, id, 600));
        assert!(!stranded(&inside, id, 600));

        let mut other = vec![part(0, 0, 1000)];
        assert_eq!(clip(&mut other, RecordingId::new(2), 10), Clip::Untouched);
        assert_eq!(other[0].len, 1000);
    }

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

    #[test]
    fn stored_parts_replace_the_complete_collection() {
        for parts in [
            vec![part(0, 64, 1000), part(800, 128, 1000)],
            vec![part(0, 64, 400)],
            vec![],
        ] {
            let value = super::encode(&parts).unwrap();
            let json = crate::ValueExt::to_json(&value).unwrap();
            let read = crate::value_from_json(&json).unwrap();
            assert_eq!(super::decode(&read), Some(parts));
        }
    }

    #[test]
    fn unsupported_parts_envelopes_are_rejected_as_a_whole() {
        for json in [
            r#"{"version":0,"parts":[]}"#,
            r#"{"version":2,"parts":[]}"#,
            r#"{"parts":[]}"#,
            r#"{"version":1}"#,
            r#"{"version":1,"parts":[{}]}"#,
            "[]",
        ] {
            let value = crate::value_from_json(json).unwrap();
            assert!(super::decode(&value).is_none(), "accepted {json}");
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

        assert_eq!(crossings(&parts).count(), 1);

        assert_eq!(tail.len(), 2, "and the tail keeps the rest of each");
        assert_eq!(tail[0].fade_in, 0, "the other side of the edge is hard too");
        assert_eq!(tail[1].fade_in, 0);
        assert_eq!(tail[0].offset, 900, "each plays on from where it left off");
        assert_eq!(tail[1].offset, 100);
    }
}
