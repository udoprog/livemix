//! livemix's tray icons, drawn by `cargo run -p tools -- icons`.
//!
//! Generated; do not edit. The drawing is `crates/tools/src/icon.rs`,
//! which renders the same faders to the frontend's favicon in the same
//! pass. `systray` holds no opinion about what an icon looks like, so
//! this is where livemix states its own.

use systray::{Icons, Level, Pixmap};

/// The icon set to hand [`systray::Systray::with_icons`].
pub fn icons() -> Icons {
    Icons::new()
        .with(Level::Unknown, decode("unknown", &UNKNOWN))
        .with(Level::Clear, decode("clear", &CLEAR))
        .with(Level::Tight, decode("tight", &TIGHT))
        .with(Level::Over, decode("over", &OVER))
}

/// A PNG which does not decode is logged and left out rather than fatal.
/// These are compiled in, so a failure is a mistake made at build time
/// and not a condition to handle; and a mixer which refused to start
/// over a picture would be the worst answer available to it.
fn decode(level: &str, pngs: &[&'static [u8]]) -> Vec<Pixmap> {
    pngs.iter()
        .filter_map(|png| match Pixmap::from_png(png) {
            Ok(pixmap) => Some(pixmap),
            Err(error) => {
                tracing::warn!("Tray icon for {level} did not decode: {error}");
                None
            }
        })
        .collect()
}

static UNKNOWN: [&[u8]; 2] = [
    include_bytes!("../assets/tray/unknown-22.png"),
    include_bytes!("../assets/tray/unknown-44.png"),
];

static CLEAR: [&[u8]; 2] = [
    include_bytes!("../assets/tray/clear-22.png"),
    include_bytes!("../assets/tray/clear-44.png"),
];

static TIGHT: [&[u8]; 2] = [
    include_bytes!("../assets/tray/tight-22.png"),
    include_bytes!("../assets/tray/tight-44.png"),
];

static OVER: [&[u8]; 2] = [
    include_bytes!("../assets/tray/over-22.png"),
    include_bytes!("../assets/tray/over-44.png"),
];
