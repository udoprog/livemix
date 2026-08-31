//! Generate the client half of the tray's own interface, which is how a mixer
//! that was given a port by the operating system is found at all.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=../systray/interfaces");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    tokio_dbus_codegen::Builder::new()
        .file("../systray/interfaces/se.tedro.Livemix.Tray.xml")
        .client("se.tedro.Livemix.Tray")
        .generate("tray.rs")?;

    Ok(())
}
