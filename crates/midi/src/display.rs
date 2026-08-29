//! What the desk tells an MCU surface's screen.
//!
//! [`crate::mcu`] is the other direction: which named control a message *was*.
//! Nothing there is about the displays, because a surface never sends them —
//! they are what the desk says rather than what somebody did.
//!
//! Three surfaces, and they are three different messages rather than one family:
//! the scribble strips are sysex, the meters are channel pressure, and the
//! timecode readout is a run of controllers. They share only who they are
//! addressed to.
//!
//! # What is asserted here and what is not
//!
//! The byte layouts are the protocol's and the tests pin them. What no test
//! here can tell you is whether a given surface agrees: the device id below is
//! the Mackie Control's, and a unit in Logic Control mode answers to a different
//! one. That is a fact about the hardware in the room, so it is a parameter
//! rather than a constant baked into a message.

use crate::mcu::STRIPS;

/// The manufacturer header every MCU sysex message opens with.
const HEADER: [u8; 4] = [0xf0, 0x00, 0x00, 0x66];

/// End of exclusive.
const EOX: u8 = 0xf7;

/// Set the text of the scribble strips.
const CMD_LCD: u8 = 0x12;

/// How many characters one strip gets on one row. The display is 56 wide over
/// eight strips, and the protocol gives each of them exactly its share.
pub const SCRIBBLE_WIDTH: usize = 7;

/// Where the bottom row starts, the top row being the 56 before it.
const BOTTOM_ROW: u8 = 56;

/// Channel pressure, which is what a meter reading is sent as.
const CHANNEL_PRESSURE: u8 = 0xd0;

/// The controller the rightmost timecode digit is written to. The readout runs
/// right to left, so the leftmost is `TIMECODE_FIRST + 9`.
const TIMECODE_FIRST: u8 = 0x40;

/// How many digits the timecode readout has.
pub const TIMECODE_DIGITS: usize = 10;

/// Which unit a message is addressed to.
///
/// A surface in Logic Control mode answers to a different id than the same
/// surface in Mackie Control mode, and an extender answers to its own. Held as
/// a value because it is a fact about the hardware rather than about the
/// protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McuDevice(u8);

impl McuDevice {
    /// A Mackie Control unit, which is what a surface calling itself an MCU is.
    pub const MACKIE_CONTROL: Self = Self(0x14);

    /// A Logic Control unit, which is the same hardware answering to the id
    /// Logic asks for.
    pub const LOGIC_CONTROL: Self = Self(0x10);

    /// Some other unit, for a surface that documents its own id.
    pub const fn new(id: u8) -> Self {
        Self(id & 0x7f)
    }
}

/// Which row of a strip's scribble a text goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Top,
    Bottom,
}

impl Row {
    const fn offset(self) -> u8 {
        match self {
            Row::Top => 0,
            Row::Bottom => BOTTOM_ROW,
        }
    }
}

/// Write the sysex that puts `text` on one strip's scribble row.
///
/// **Padded to the strip's own seven columns rather than sent as it is.** The
/// display holds what it was last told, so a short name written over a long one
/// leaves the tail of the long one standing beside it — which reads as a strip
/// called something nobody named.
///
/// Returns `false` for a strip that is not on this unit, having written nothing.
pub fn scribble(out: &mut Vec<u8>, device: McuDevice, strip: u8, row: Row, text: &str) -> bool {
    if strip >= STRIPS {
        return false;
    }

    out.extend_from_slice(&HEADER);
    out.push(device.0);
    out.push(CMD_LCD);
    out.push(row.offset() + strip * SCRIBBLE_WIDTH as u8);

    let mut written = 0;

    // Seven bits and printable: the display has no glyph for anything else, and
    // a byte with its top bit set would end the message early -- a name with an
    // accent in it would be a truncated sysex rather than a wrong character.
    for byte in text.bytes() {
        if written == SCRIBBLE_WIDTH {
            break;
        }

        out.push(match byte {
            0x20..=0x7e => byte,
            _ => b'?',
        });

        written += 1;
    }

    for _ in written..SCRIBBLE_WIDTH {
        out.push(b' ');
    }

    out.push(EOX);
    true
}

/// What one strip's meter is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meter {
    /// Lit to a level, where `0` is silence and [`Meter::SEGMENTS`] is the top
    /// segment.
    Level(u8),
    /// The clip light on, which latches until it is cleared.
    Clip,
    /// The clip light off.
    ClearClip,
}

impl Meter {
    /// How many segments a meter has above silence.
    pub const SEGMENTS: u8 = 0x0c;

    const fn nibble(self) -> u8 {
        match self {
            Meter::Level(level) => {
                if level > Self::SEGMENTS {
                    Self::SEGMENTS
                } else {
                    level
                }
            }
            Meter::Clip => 0x0e,
            Meter::ClearClip => 0x0f,
        }
    }
}

/// The channel-pressure message that sets one strip's meter.
///
/// Returns `None` for a strip that is not on this unit.
pub fn meter(strip: u8, meter: Meter) -> Option<[u8; 2]> {
    if strip >= STRIPS {
        return None;
    }

    Some([CHANNEL_PRESSURE, (strip << 4) | meter.nibble()])
}

/// Write the controller messages that put `text` on the timecode readout.
///
/// **Written right to left**, which is the order the readout is addressed in:
/// the rightmost digit is the first controller. A text shorter than the readout
/// leaves the digits past it blank rather than holding what was there before.
///
/// A `.` sets the decimal point of the digit it follows rather than taking a
/// digit of its own, which is what makes `00:00:00.00` fit a ten-digit readout.
pub fn timecode(out: &mut Vec<u8>, text: &str) {
    // Blank rather than zero, so a digit past the end of the text is dark
    // instead of reading as a `0` somebody might believe.
    let mut digits = [segment(b' '); TIMECODE_DIGITS];
    let mut at = 0;
    let mut point = false;

    // Right to left over the text as well, so the *last* character lands on the
    // rightmost digit: a readout is read from its low end, and a short text is
    // short at the high end the way a number is.
    for byte in text.bytes().rev() {
        if at == TIMECODE_DIGITS {
            break;
        }

        // Read backwards, a separator arrives *before* the digit it belongs to,
        // which is the next one written and not the last one.
        if byte == b'.' || byte == b':' {
            point = true;
            continue;
        }

        digits[at] = segment(byte) | if point { 0x40 } else { 0 };
        point = false;
        at += 1;
    }

    for (index, value) in digits.iter().enumerate() {
        out.extend_from_slice(&[0xb0, TIMECODE_FIRST + index as u8, *value]);
    }
}

/// What one character is on a seven-segment digit.
///
/// The readout takes the low seven bits of an ASCII character and lights the
/// segments for it, so a digit is its own byte less `0x30`. Anything the display
/// has no glyph for is blank rather than a guess.
const fn segment(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b' ' => 0x20,
        b'-' => 0x2d,
        b'A'..=b'Z' => byte - b'A' + 0x11,
        b'a'..=b'z' => byte - b'a' + 0x11,
        _ => 0x20,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A name shorter than the strip blanks the rest of it.** The display
    /// holds what it was last told, so writing `Kick` over `Overhead` without
    /// the padding leaves `Kickead` on the surface.
    #[test]
    fn a_scribble_row_is_padded_to_the_strips_width() {
        let mut out = Vec::new();
        assert!(scribble(
            &mut out,
            McuDevice::MACKIE_CONTROL,
            0,
            Row::Top,
            "Kick"
        ));

        assert_eq!(
            out,
            [
                0xf0, 0x00, 0x00, 0x66, 0x14, 0x12, 0x00, b'K', b'i', b'c', b'k', b' ', b' ', b' ',
                0xf7
            ]
        );
    }

    /// The strip decides the offset, and the row decides which half of the
    /// display it is in.
    #[test]
    fn a_row_and_a_strip_pick_the_offset() {
        let mut top = Vec::new();
        scribble(&mut top, McuDevice::MACKIE_CONTROL, 3, Row::Top, "x");
        assert_eq!(top[6], 21);

        let mut bottom = Vec::new();
        scribble(&mut bottom, McuDevice::MACKIE_CONTROL, 3, Row::Bottom, "x");
        assert_eq!(bottom[6], 56 + 21);
    }

    /// **A byte with its top bit set would end the message early**, so a name
    /// with an accent in it has to become a character the display has rather
    /// than a truncated sysex.
    #[test]
    fn a_scribble_never_carries_a_byte_that_would_end_it() {
        let mut out = Vec::new();
        scribble(&mut out, McuDevice::MACKIE_CONTROL, 0, Row::Top, "Café");

        assert_eq!(out.iter().filter(|&&b| b == 0xf7).count(), 1);
        assert!(out[7..14].iter().all(|&b| (0x20..=0x7e).contains(&b)));
    }

    /// A text longer than the strip is cut rather than running into the next
    /// one, which shares the same message and would be overwritten by it.
    #[test]
    fn a_scribble_is_cut_at_the_strips_width() {
        let mut out = Vec::new();
        scribble(
            &mut out,
            McuDevice::MACKIE_CONTROL,
            0,
            Row::Top,
            "Overheads",
        );

        assert_eq!(&out[7..14], b"Overhea");
        assert_eq!(out[14], 0xf7);
    }

    /// The strip is the high nibble and the reading the low one, which is what
    /// puts eight meters in one byte.
    #[test]
    fn a_meter_carries_its_strip_and_its_level_in_one_byte() {
        assert_eq!(meter(0, Meter::Level(0)), Some([0xd0, 0x00]));
        assert_eq!(meter(1, Meter::Level(6)), Some([0xd0, 0x16]));
        assert_eq!(meter(7, Meter::Clip), Some([0xd0, 0x7e]));
        assert_eq!(meter(7, Meter::ClearClip), Some([0xd0, 0x7f]));
    }

    /// A level past the top segment is the top segment, not a nibble that runs
    /// into the clip flag beside it.
    #[test]
    fn a_meter_level_cannot_overflow_into_the_clip_flag() {
        assert_eq!(meter(0, Meter::Level(0xff)), Some([0xd0, Meter::SEGMENTS]));
    }

    /// Nothing is addressed to a strip the unit does not have.
    #[test]
    fn a_strip_past_the_unit_is_not_addressed() {
        assert_eq!(meter(STRIPS, Meter::Level(1)), None);

        let mut out = Vec::new();
        assert!(!scribble(
            &mut out,
            McuDevice::MACKIE_CONTROL,
            STRIPS,
            Row::Top,
            "x"
        ));
        assert!(out.is_empty());
    }

    /// **The readout is addressed from its low end**, so the last character of
    /// the text lands on the rightmost digit and a short text is short at the
    /// left, the way a number is.
    #[test]
    fn a_timecode_is_written_right_to_left() {
        let mut out = Vec::new();
        timecode(&mut out, "12");

        assert_eq!(out.len(), TIMECODE_DIGITS * 3);
        // The rightmost digit is the first controller, and it holds the *last*
        // character.
        assert_eq!(&out[0..3], &[0xb0, 0x40, 2]);
        assert_eq!(&out[3..6], &[0xb0, 0x41, 1]);
        // And everything past the text is blank rather than what was there.
        assert_eq!(&out[6..9], &[0xb0, 0x42, 0x20]);
    }

    /// A separator sets the point on the digit it follows rather than taking a
    /// digit of its own, which is what makes a timecode fit ten digits.
    #[test]
    fn a_separator_is_a_point_on_the_digit_beside_it() {
        let mut out = Vec::new();
        timecode(&mut out, "1.2");

        // Rightmost digit is `2`; the digit left of it is `1` with its point.
        assert_eq!(&out[0..3], &[0xb0, 0x40, 2]);
        assert_eq!(&out[3..6], &[0xb0, 0x41, 1 | 0x40]);
    }

    /// Every digit is written every time, so nothing is left holding a reading
    /// from before.
    #[test]
    fn a_timecode_writes_the_whole_readout() {
        let mut out = Vec::new();
        timecode(&mut out, "00:00:00.00");

        assert_eq!(out.len(), TIMECODE_DIGITS * 3);

        for (index, message) in out.chunks_exact(3).enumerate() {
            assert_eq!(message[0], 0xb0);
            assert_eq!(message[1], TIMECODE_FIRST + index as u8);
        }
    }

    /// The device id is the caller's, since the same surface answers to a
    /// different one depending on the mode it was put in.
    #[test]
    fn the_unit_being_addressed_is_the_callers() {
        let mut mackie = Vec::new();
        scribble(&mut mackie, McuDevice::MACKIE_CONTROL, 0, Row::Top, "x");

        let mut logic = Vec::new();
        scribble(&mut logic, McuDevice::LOGIC_CONTROL, 0, Row::Top, "x");

        assert_eq!(mackie[4], 0x14);
        assert_eq!(logic[4], 0x10);
        assert_eq!(McuDevice::new(0xff), McuDevice::new(0x7f));
    }
}
