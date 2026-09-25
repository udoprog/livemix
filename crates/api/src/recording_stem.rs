//! The file stem livemix writes a recording under.

use crate::RecordingId;

/// **The recording a stem names and the source that follows its identifier**,
/// if the stem still has the shape livemix writes: a sortable stamp
/// `YYYYMMDDTHHMMSS`, a dash, the recording's identifier, and optionally a
/// dash and the source it was recorded from. The source is empty when there is
/// none. `None` for anything else, such as a file somebody renamed.
pub fn written_stem(stem: &str) -> Option<(RecordingId, &str)> {
    let (stamp, rest) = stem.split_once('-')?;
    let (id, suffix) = rest.get(..11).zip(rest.get(11..))?;

    let source = match suffix.strip_prefix('-') {
        Some(source) => source,
        None if suffix.is_empty() => suffix,
        None => return None,
    };

    let stamp = stamp.as_bytes();

    if stamp.len() != 15 || stamp[8] != b'T' {
        return None;
    }

    if !stamp
        .iter()
        .enumerate()
        .all(|(at, byte)| at == 8 || byte.is_ascii_digit())
    {
        return None;
    }

    Some((id.parse().ok()?, source))
}

#[cfg(test)]
mod tests {
    use super::written_stem;
    use crate::RecordingId;

    #[test]
    fn a_written_stem_gives_its_recording_and_source() {
        let id = RecordingId::new(7);
        let stem = format!("20260921T052646-{id}");

        assert_eq!(written_stem(&stem), Some((id, "")));
        assert_eq!(
            written_stem(&format!("{stem}-Vocals")),
            Some((id, "Vocals"))
        );
        assert_eq!(written_stem(&format!("{stem}x")), None);
        assert_eq!(written_stem("Chorus take"), None);
        assert_eq!(written_stem(&format!("2026092xT052646-{id}")), None);
    }
}
