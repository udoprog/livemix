//! Generate the D-Bus bindings the rtkit fallback is written against.
//! Everything lands in `OUT_DIR` and is pulled in with an `include!`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=interfaces");

    // Nothing outside the Linux backend refers to the bindings, and the crates
    // which generate them are not worth building for a target which cannot use
    // them.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return Ok(());
    }

    // Purely a client: rtkit is asked for a grant and answers. Nothing here is
    // ever called back.
    tokio_dbus_codegen::Builder::new()
        .file("interfaces/org.freedesktop.RealtimeKit1.xml")
        .client("org.freedesktop.RealtimeKit1")
        .generate("realtime.rs")?;

    Ok(())
}
