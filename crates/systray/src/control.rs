//! The strips the desktop is offered as volume controls, and what it does with
//! them.

/// Which part of the mixer a strip belongs to, which is what a panel lists
/// them under: an input and an output may well share a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Input,
    Output,
    Bus,
    Dca,
}

impl Group {
    /// What the group is called on the bus.
    pub fn name(self) -> &'static str {
        match self {
            Group::Input => "input",
            Group::Output => "output",
            Group::Bus => "bus",
            Group::Dca => "dca",
        }
    }
}

/// One strip the desktop is being offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub id: String,
    pub name: String,
    /// Where the fader sits, where `1.0` is unity; see
    /// [`Systray::with_volume_limit`][crate::Systray::with_volume_limit].
    pub volume: f64,
    pub mute: bool,
    pub group: Group,
    /// Whether the strip offers to be disconnected at all, which only a few
    /// do (a headset's microphone); a panel offers [`Command::SetConnected`]
    /// only for those.
    pub disconnectable: bool,
    /// Whether an input or output strip makes its connections. A bus or DCA
    /// has none to make, and reads `true`.
    pub connected: bool,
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
    /// Connect or disconnect an input or output strip.
    SetConnected {
        id: String,
        connected: bool,
    },
    /// Switch a latency device in or out of compensation, by its
    /// [`Device::id`][crate::Device::id].
    SetDeviceActive {
        id: String,
        active: bool,
    },
    /// Move a pinned control to `position` along its travel, by its
    /// [`Widget::id`][crate::Widget::id].
    SetWidget {
        id: String,
        position: i32,
    },
}

impl Command {
    /// Which strip or device this is about.
    pub fn id(&self) -> &str {
        match self {
            Command::SetVolume { id, .. }
            | Command::SetMute { id, .. }
            | Command::SetConnected { id, .. }
            | Command::SetDeviceActive { id, .. }
            | Command::SetWidget { id, .. } => id,
        }
    }
}
