//! What a MIDI message says, and what a control surface means by it.
//!
//! Split out of `api` rather than living beside the wire types, because none of
//! this is a wire type: a decoder is an argument about bytes, and the four
//! things that read one — the server's fold, the mapping that answers to a
//! message, the window that draws the traffic, and the surface being told where
//! its motors should be — must agree to the byte or the desk lies about its own
//! hardware. One decoder, in one crate, with the tests beside it.
//!
//! - [`message`] is MIDI 1.0 itself: what any message says, whoever sent it.
//! - [`mcu`] is the Mackie Control vocabulary laid over that: which *named*
//!   control a message is, on a connection somebody said speaks it.
//! - [`binding`] is what a mixer does with the number once it has one.

pub mod binding;
pub mod display;
pub mod mcu;
pub mod message;

pub use self::binding::{Grip, MIDI_MAX, MidiMode, MidiRange, Takeover};
pub use self::mcu::{McuControl, McuGroup, McuKind};
pub use self::message::{BEND_CENTRE, MidiControl, MidiControlKind, MidiMessage, note_name};
