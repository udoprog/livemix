//! Generate the D-Bus bindings the StatusNotifierItem backend is written
//! against. Everything lands in `OUT_DIR` and is pulled in with an `include!`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=interfaces");

    // Nothing outside the Linux backend refers to the bindings, and the crates
    // which generate them are not worth building for a target which cannot use
    // them.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    // A tray item is mostly a server: the host calls us. The one call going the
    // other way is the registration which makes the host aware of us at all.
    tokio_dbus_codegen::Builder::new()
        .file("interfaces/org.kde.StatusNotifierItem.xml")
        .file("interfaces/com.canonical.dbusmenu.xml")
        .file("interfaces/se.tedro.Livemix.Tray.xml")
        .server("org.kde.StatusNotifierItem")
        .server("com.canonical.dbusmenu")
        .server("se.tedro.Livemix.Tray")
        .client("org.kde.StatusNotifierWatcher")
        .generate("systray.rs")?;

    Ok(())
}
