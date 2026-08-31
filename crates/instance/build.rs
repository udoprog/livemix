//! Generate the D-Bus bindings the activation backend is written against.
//! Everything lands in `OUT_DIR` and is pulled in with an `include!`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=interfaces");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    tokio_dbus_codegen::Builder::new()
        .file("interfaces/org.freedesktop.Application.xml")
        .server("org.freedesktop.Application")
        .client("org.freedesktop.Application")
        .generate("instance.rs")?;

    Ok(())
}
