//! Generate the client half of the tray's own interface, which is how a mixer
//! that was given a port by the operating system is found at all.
//!
//! **The description is `crates/systray`'s and is read from there**, rather than
//! copied: it is one interface, and the two ends of it are generated from the
//! one file. A copy is a second answer to what livemix publishes, and the first
//! thing to drift.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=../systray/interfaces");

    // Nothing outside the Linux path refers to the bindings, and the crate that
    // generates them is not worth building for a target with no session bus to
    // ask.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    // Purely a client: the tray is asked where livemix is and answers. Nothing
    // here is ever called back, and the tray is not told this exists.
    tokio_dbus_codegen::Builder::new()
        .file("../systray/interfaces/se.tedro.Livemix.Tray.xml")
        .client("se.tedro.Livemix.Tray")
        .generate("tray.rs")?;

    Ok(())
}
