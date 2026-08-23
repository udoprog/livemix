//! The addresses this machine can be reached at.
//!
//! What it is *for* is the settings page. livemix binds to `localhost` unless it
//! is told otherwise, and being told otherwise means naming an interface, which
//! nobody should have to do from memory, or by running `ip addr` beside the
//! window that is asking. So the choices are offered, and the machine is the one
//! that knows them.
//!
//! There is no answer in `std`, so this is a platform question — and one with
//! nothing to do with audio: it is here rather than in `system` because `system`
//! is where livemix talks to libc, and half the targets livemix builds for do not
//! have one.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one item:
//!
//! ```ignore
//! pub(crate) fn interfaces() -> Vec<Interface>;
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

#[cfg(target_os = "linux")]
#[path = "interfaces/linux.rs"]
mod imp;

#[cfg(target_os = "windows")]
#[path = "interfaces/windows.rs"]
mod imp;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[path = "interfaces/unsupported.rs"]
mod imp;

pub(crate) use self::imp::interfaces;

/// One address on one interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Interface {
    /// What the system calls the interface: `lo`, `wlan0`, `Ethernet`.
    pub(crate) name: String,
    /// The address itself.
    pub(crate) address: IpAddr,
}
