//! The strips the desktop is offered as volume controls, and what it does with
//! them.

/// One strip the desktop is being offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub id: String,
    pub name: String,
    /// Where the fader sits, where `1.0` is unity; see
    /// [`Systray::with_volume_limit`][crate::Systray::with_volume_limit].
    pub volume: f64,
    pub mute: bool,
}

/// What the desktop has asked of one of them.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    SetVolume {
        id: String,
        volume: f64,
    },
    SetMute {
        id: String,
        mute: bool,
    },
    /// Switch a latency device in or out of compensation, by its
    /// [`Device::id`][crate::Device::id].
    SetDeviceActive {
        id: String,
        active: bool,
    },
}

impl Command {
    /// Which strip or device this is about.
    pub fn id(&self) -> &str {
        match self {
            Command::SetVolume { id, .. }
            | Command::SetMute { id, .. }
            | Command::SetDeviceActive { id, .. } => id,
        }
    }
}
