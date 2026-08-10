//! Generate the D-Bus bindings the activation backend is written against.
//! Everything lands in `OUT_DIR` and is pulled in with an `include!`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=interfaces");

    // Nothing outside the Linux backend refers to the bindings, and the crates
    // which generate them are not worth building for a target which cannot use
    // them.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    // Both ends of one interface, which is unusual and is the whole shape of
    // this crate: whichever copy of livemix holds the name serves it, and every
    // copy that does not calls it.
    tokio_dbus_codegen::Builder::new()
        .file("interfaces/org.freedesktop.Application.xml")
        .server("org.freedesktop.Application")
        .client("org.freedesktop.Application")
        .generate("instance.rs")?;

    Ok(())
}
