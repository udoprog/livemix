//! The strips the desktop is offered as volume controls, and what it does with
//! them.
//!
//! **A tray is not a mixing surface.** What a panel is for is the handful of
//! things somebody thinks of as "the sound" — a microphone, the speakers, a
//! group — so what crosses this boundary is a name, a slider position and the
//! two switches a volume widget has always had. No meter, no channel layout, no
//! insertion point: everything a mixer knows that a panel cannot draw is left on
//! the other side of it.
//!
//! Which is also why the value is a *position* rather than a gain. The taper a
//! fader travels on is livemix's (`api::fader`), and a panel drawing a linear
//! gain against a surface drawing that curve would put the same channel in two
//! places at once. The mixer resolves it in both directions; a backend only ever
//! sees `0.0..=1.0`.

/// One strip the desktop is being offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// What names this strip when a press comes back. Opaque here: it is the
    /// mixer's own word for the strip, and this crate's only job is to hand it
    /// back unchanged.
    pub id: String,
    /// What the strip is called.
    pub name: String,
    /// Where its fader is, as the fraction of its travel a slider stands at.
    pub volume: f64,
    /// Whether it is muted.
    pub mute: bool,
    /// Whether it is soloed.
    pub solo: bool,
}

/// What the desktop has asked of one of them.
///
/// One enum rather than three channels, because the three arrive from the same
/// press-and-drag and are acted on in the same place; and by value rather than
/// as a callback, so a backend never touches the mixer's state itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Move a strip's fader to this fraction of its travel.
    SetVolume { id: String, volume: f64 },
    /// Mute a strip, or unmute it.
    SetMute { id: String, mute: bool },
    /// Solo a strip, or take it out of solo.
    SetSolo { id: String, solo: bool },
}

impl Command {
    /// Which strip this is about.
    pub fn id(&self) -> &str {
        match self {
            Command::SetVolume { id, .. }
            | Command::SetMute { id, .. }
            | Command::SetSolo { id, .. } => id,
        }
    }
}
