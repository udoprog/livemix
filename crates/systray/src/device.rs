//! The latency devices the menu offers to switch in and out of compensation.

/// One enabled latency device, and whether it counts toward compensation.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// What the device is remembered by, handed back untouched in
    /// [`Command::SetDeviceActive`][crate::Command::SetDeviceActive].
    pub id: String,
    /// What the menu calls it.
    pub name: String,
    pub active: bool,
}
