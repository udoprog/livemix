//! A PipeWire client that records what it is sent.
//!
//! **Linux only, like the crate it is written against.** `client` is gated at its
//! own root — everything in it is a unix socket, the descriptors passed over it
//! and the memory they name — so on any other target there is nothing here to
//! call. See `client`'s crate documentation.
//!
//! The example is a directory with this shim in front of it rather than one file
//! because an example still has to *link* on a target it cannot run on, and a
//! file with everything conditioned away is one with no `main` at all. So the
//! real thing is `imp`, brought in only where it compiles, and the stub below is
//! what a `cargo check --workspace` on Windows walks into instead.

#[cfg(target_os = "linux")]
mod imp;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    imp::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("capture_sine records from PipeWire, which this platform has not got");
}
