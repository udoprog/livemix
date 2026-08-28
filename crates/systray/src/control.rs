//! The strips the desktop is offered as volume controls, and what it does with
//! them.

/// One strip the desktop is being offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub id: String,
    pub name: String,
    pub volume: f64,
    pub mute: bool,
    pub solo: bool,
}

/// What the desktop has asked of one of them.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    SetVolume { id: String, volume: f64 },
    SetMute { id: String, mute: bool },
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
