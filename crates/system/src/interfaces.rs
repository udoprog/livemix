//! The addresses this machine can be reached at.
//!
//! What it is *for* is the settings page. livemix binds to `localhost` unless it
//! is told otherwise, and being told otherwise means naming an interface, which
//! nobody should have to do from memory, or by running `ip addr` beside the
//! window that is asking. So the choices are offered, and the machine is the one
//! that knows them.
//!
//! There is no answer in `std`, so this is a platform question — and one with
//! nothing to do with audio, which is why it is here: `system` is where livemix
//! asks the machine about itself, whichever machine that is.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one item:
//!
//! ```ignore
//! pub fn interfaces() -> Vec<Interface>;
//! ```
//!
//! **It answers an empty list rather than an error.** There is nothing a caller
//! could do with the failure: this is a list of suggestions, and a settings page
//! that offered none because the kernel was busy would be indistinguishable from
//! a machine with no network, which is a state it has to be able to draw anyway.
//!
//! Two things are left out on every platform.
//!
//! * Interfaces that are down, because an address that cannot be bound is not a
//!   choice.
//! * IPv6 link-local addresses, because they only mean anything alongside the
//!   interface they were found on: `fe80::1` is a different host on every link,
//!   and livemix would be storing an address that means one thing here and
//!   another after a reboot.

use std::net::IpAddr;
use std::string::String;

cfg_select! {
    unix => {
        #[path = "interfaces/unix.rs"]
        mod imp;
    }
    windows => {
        #[path = "interfaces/windows.rs"]
        mod imp;
    }
    _ => {
        #[path = "interfaces/unsupported.rs"]
        mod imp;
    }
}

pub use self::imp::interfaces;

/// One address on one interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    /// What the system calls the interface: `lo`, `wlan0`, `Ethernet`.
    pub name: String,
    /// The address itself.
    pub address: IpAddr,
}
