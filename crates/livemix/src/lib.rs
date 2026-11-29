//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-livemix-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/livemix)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//!
//! **Push the faders. Hear it now.** 🎚️
//!
//! livemix is a low-latency audio and MIDI mixer you play from the browser — on
//! Linux with PipeWire and on Windows with WASAPI. Plug in microphones,
//! instruments and applications, mix them on buses with effects, record what
//! you hear, and reach for a MIDI controller when a mouse won't do.
//!
//! **[Visit the site 🎛️][site]** · **[Read the manual 📖][manual]** · **[Download releases][releases]**
//!
//! ![The livemix mixer with Vocal and Guitar playing into the main bus](https://raw.githubusercontent.com/udoprog/livemix/main/crates/web/assets/help/intro-mixer.webp)
//!
//! <br>
//!
//! ## Why livemix
//!
//! * **Low latency, all the way.** A real-time Rust audio engine on PipeWire or
//!   WASAPI, with buffer size, sample rate and per-device latency compensation
//!   under your control.
//! * **A whole desk in a tab.** Channels, buses, sends, DCAs, solo and tap-point
//!   metering, drawn in your browser. Close the tab and the audio keeps flowing.
//! * **Effects built in.** Compressors, de-essers, saturation, chorus, phaser,
//!   stereo width and synthesizers on every strip, pre or post fader.
//! * **Record and edit.** Record audio and MIDI takes from any tap, then trim,
//!   crossfade, quantize and play them back on the timeline.
//! * **Hands on.** Map MIDI controllers to faders and parameters with motorised
//!   feedback, or gather what you touch most on an on-screen control surface.
//! * **Plays well with others.** Share controllers, MIDI and audio with livemix
//!   on other machines, and drive it from scripts with `livemixctl` or the HTTP
//!   API.
//!
//! <br>
//!
//! ## Follow the signal
//!
//! Every source lands on a channel strip, strips send to buses, and buses feed
//! whatever is listening: speakers, headphones, or another application. Connect
//! them all in one routing matrix.
//!
//! ```text
//! Inputs  (Microphone, Guitar, Browser, A peer)
//!   → Buses   (main, monitor, stream)
//!     → Outputs (Speakers, Headphones, Streaming app)
//! ```
//!
//! Read [Concepts and vocabulary][concepts] to see how channels, buses, sends
//! and taps fit together.
//!
//! <br>
//!
//! ## Take the tour
//!
//! The [manual] covers every part of the desk, and is built right into livemix
//! under **Help** in the toolbar's windows menu:
//!
//! * **[The mixer][mixer]** — Strips, sends, DCAs, solo and where to tap a meter.
//! * **[Effects][effects]** — Build a chain, edit parameters, key a compressor
//!   from another signal.
//! * **[Tracks][tracks]** — Record takes, edit them and MIDI notes, and export
//!   the result.
//! * **[MIDI][midi]** — Route notes and map controllers to anything with a value.
//! * **[Control surfaces][control-surfaces]** — An on-screen grid of exactly the
//!   controls you need.
//! * **[Networking][peers]** — Connect two machines and share what is plugged
//!   into them.
//!
//! <br>
//!
//! ## Install
//!
//! On Linux x86_64, install the latest release:
//!
//! ```sh
//! curl -fsSL https://udoprog.github.io/livemix/install.sh | sh
//! ```
//!
//! It installs `livemix` and `livemixctl` into `~/.local/bin` (set
//! `LIVEMIX_INSTALL_DIR` to change that, or `LIVEMIX_VERSION` to pin a
//! release). On Windows, download the zip from [releases]. Later,
//! `livemix update` replaces `livemix` with the latest release.
//!
//! Run `livemix --open` to start livemix and open the mixer in your browser;
//! the tray icon reopens it. On Linux, `livemix --install` adds a desktop
//! launcher. Follow [Welcome to livemix][introduction] to connect your first
//! source, or see [Running livemix][running] for startup, storage and network
//! access.
//!
//! <br>
//!
//! ### Build from source
//!
//! Build a self-contained binary with `cargo` and [trug]:
//!
//! ```sh
//! git clone https://github.com/udoprog/livemix
//! cd livemix
//! trug build --release
//! cargo install --path crates/livemix --locked --features bundle
//! cargo install --path crates/cli --locked
//! ```
//!
//! <br>
//!
//! Interested in contributing or developing livemix? See
//! [CONTRIBUTING.md][contributing].
//!
//! [site]: https://udoprog.github.io/livemix/
//! [manual]: https://udoprog.github.io/livemix/#/manual/
//! [introduction]: https://udoprog.github.io/livemix/#/manual/introduction
//! [concepts]: https://udoprog.github.io/livemix/#/manual/concepts
//! [mixer]: https://udoprog.github.io/livemix/#/manual/mixer
//! [effects]: https://udoprog.github.io/livemix/#/manual/effects
//! [tracks]: https://udoprog.github.io/livemix/#/manual/tracks
//! [midi]: https://udoprog.github.io/livemix/#/manual/midi
//! [control-surfaces]: https://udoprog.github.io/livemix/#/manual/control-surfaces
//! [peers]: https://udoprog.github.io/livemix/#/manual/peers
//! [running]: https://udoprog.github.io/livemix/#/manual/running
//! [releases]: https://github.com/udoprog/livemix/releases
//! [trug]: https://github.com/udoprog/trug
//! [contributing]: https://github.com/udoprog/livemix/blob/main/CONTRIBUTING.md

#[cfg(feature = "bundle")]
mod bundle;

mod serve_dir;

mod audio;
pub(crate) use audio::{
    AudioBackend, audio_backend_is_compiled, audio_backend_statuses, preferred_audio_backend,
};

pub(crate) use system::Wake;

mod audio_math;

mod mixer;

#[cfg(test)]
mod panic_ban;

#[cfg(test)]
mod alloc_guard;

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: alloc_guard::Counting = alloc_guard::Counting;

/// The synthetic transport, for benchmarks that link this crate externally.
#[cfg(feature = "bench")]
#[doc(hidden)]
pub mod bench {
    pub use crate::mixer::testing::{Availability, Builder, Rig, Target};
    pub use crate::plugins::WARM_UNSELECTED;
    pub use crate::plugins::bench::{Adoption, Dsp, Instance};
}

mod plugins;

/// Recording tracks: capturing what the mixer is doing, and playing it back.
mod tracks;

mod folder_list;

/// Largest graph quantum for which realtime buffers are provisioned ahead of
/// processing. This matches PipeWire's default `clock.quantum-limit`.
pub(crate) const MAX_BLOCK_FRAMES: usize = 8192;

const _: () = assert!(MAX_BLOCK_FRAMES == api::GraphConfig::MAX_QUANTUM as usize);

pub(crate) mod web;

mod peer;

mod network;

mod shared;
pub(crate) use shared::{Shared, SharedClient, SpectraFrame};

mod config;

mod db;
/// A handle on the configuration database. Public for the one caller outside
/// this crate that wants to see what a *running* livemix has written down:
/// `Application::with_db` hands it the same handle, and it reads the rows
/// through `Db::session_settings`.
pub use db::Db;

mod raw;

mod gain_sampler;
pub(crate) use gain_sampler::GainSampler;

mod spectrum_sampler;
pub(crate) use spectrum_sampler::SpectrumSampler;

mod gain_smoother;

mod meter;

mod spectrum;

/// Where a take's audio is kept, as something that can be answered more than one
/// way. Public because a run says which it wants, and because a test is a run
/// that wants memory; see [`testing`].
pub mod storage;
pub use self::storage::Storage;

mod application;
pub use self::application::{
    Application, ArmedChannels, DeferrableChannels, Exit, GraphLinkFixture, LatencyFixture,
    LibraryFixture,
};

/// How a test starts one of these without recording into, and reaping, the
/// tracks directory of whoever ran the suite.
pub mod testing;

/// Putting livemix into the desktop's menu, and taking it back out.
pub mod install;

/// The tray icons, which are livemix's to decide rather than `systray`'s. Public
/// because `main` is what starts a tray, and generated because the same drawing
/// is also the frontend's favicon.
pub mod tray_icons;

/// The directories livemix keeps its data, logs and configuration in.
pub mod dirs;

/// Where livemix writes its logs, or `None` where this user has no data
/// directory to write them in. See the `logging` crate for the rest.
pub fn log_directory() -> Option<std::path::PathBuf> {
    Some(dirs::project()?.data_local.join("logs"))
}
