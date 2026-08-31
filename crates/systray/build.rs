//! Generate the D-Bus bindings the StatusNotifierItem backend is written
//! against. Everything lands in `OUT_DIR` and is pulled in with an `include!`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=interfaces");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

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
