//! A PipeWire client that records what it is sent.

#[cfg(unix)]
mod imp;

#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    imp::main()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("capture_sine records from PipeWire, which this platform has not got");
}
