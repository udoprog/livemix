//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/livemix.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/livemix)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-livemix-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/livemix)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//! Push the faders, hear it now. 🎚️
//!
//! livemix is a low-latency audio and MIDI mixer you play from the browser. Plug
//! in microphones, instruments and applications, mix them on buses with effects,
//! record what you hear, and reach for a MIDI controller when a mouse won't do.
//! It runs on Linux with PipeWire and on Windows with WASAPI.
//!
//! * **Low latency, all the way.** A real-time Rust audio engine, with buffer
//!   size, sample rate and per-device latency compensation under your control.
//! * **A whole desk in a tab.** Channels, buses, sends, DCAs, solo and tap-point
//!   metering in your browser. Close the tab and the audio keeps flowing.
//! * **Effects built in.** Compressors, de-essers, saturation, chorus, phaser,
//!   stereo width and synthesizers on every strip, pre or post fader.
//! * **Record and edit.** Record audio and MIDI takes from any tap, then trim,
//!   crossfade, quantize and play them back on the timeline.
//! * **Hands on.** Map MIDI controllers to faders and parameters with motorised
//!   feedback, or gather what you touch most on an on-screen control surface.
//! * **Plays well with others.** Share controllers, MIDI and audio with livemix
//!   on other machines, and drive it from scripts or the HTTP API.
//!
//! **[Visit the site 🎛️][site]** and **[read the manual 📖][manual]**, the same
//! one livemix shows under **Help** in the toolbar's windows menu.
//!
//! <br>
//!
//! ## Getting started
//!
//! Install the latest release on Linux x86_64:
//!
//! ```sh
//! curl -fsSL https://udoprog.github.io/livemix/install.sh | sh
//! ```
//!
//! It installs into `~/.local/bin`; set `LIVEMIX_INSTALL_DIR` to change that and
//! `LIVEMIX_VERSION` to pin a release. On Windows, download the zip from
//! [releases]. To build from source, see [Shipping a single
//! binary](#shipping-a-single-binary).
//!
//! Then run `livemix --open` to start the mixer and open it in your browser, and
//! follow [Welcome to livemix][introduction] to connect your first source. On
//! Linux, `livemix --install` adds a desktop launcher.
//!
//! [site]: https://udoprog.github.io/livemix/
//! [manual]: https://udoprog.github.io/livemix/#/manual/
//! [introduction]: https://udoprog.github.io/livemix/#/manual/introduction
//! [releases]: https://github.com/udoprog/livemix/releases
//!
//! <br>
//!
//! ## Development
//!
//! The server and the web frontend run as two processes. In separate terminals:
//!
//! ```sh
//! # Backend: use the fixed address expected by trug's proxies.
//! LIVEMIX_DEV_ORIGIN=http://localhost:8080 cargo run -p livemix -- --bind localhost:8140
//!
//! # The frontend: serves the UI and proxies `/ws` to the backend (see Trug.toml).
//! trug serve
//! ```
//!
//! Then open `http://localhost:8080`. Set `LIVEMIX_DEV_ORIGIN` to the exact frontend
//! origin if you change its hostname or port. This optional development exception
//! only accepts loopback origins over loopback connections; forwarded headers are
//! not trusted. The dev build does not embed the frontend, so no
//! `trug build` is needed first; edit and reload.
//!
//! Only one livemix runs per desktop session. A second launch opens the existing
//! instance. For a secondary development desk on Linux, use `--no-single-instance`,
//! a private database, and private XDG data, config, state and cache directories.
//! Changing `--db` alone still shares recording and log directories: startup can
//! move recordings unknown to the new database and rotate the existing desk's logs.
//!
//! Check `ss -ltnp` for unused backend and frontend ports first. The example below
//! uses 8141 and 8081; change both the backend address and proxy URL if needed.
//! Run the backend from the repository root:
//!
//! ```sh
//! scratch_desk=$(mktemp -d /tmp/livemix-desk.XXXXXX)
//! mkdir -p "$scratch_desk/xdg/data" "$scratch_desk/xdg/config" \
//!     "$scratch_desk/xdg/state" "$scratch_desk/xdg/cache"
//! XDG_DATA_HOME="$scratch_desk/xdg/data" \
//! XDG_CONFIG_HOME="$scratch_desk/xdg/config" \
//! XDG_STATE_HOME="$scratch_desk/xdg/state" \
//! XDG_CACHE_HOME="$scratch_desk/xdg/cache" \
//! LIVEMIX_DEV_ORIGIN=http://localhost:8081 \
//! cargo run -p livemix -- --bind localhost:8141 --no-single-instance \
//!     --db "$scratch_desk/desk.db"
//! ```
//!
//! In another terminal at the repository root, copy the trug config and point its
//! `/ws` and `/tracks` proxies at the secondary backend:
//!
//! ```sh
//! sed 's|localhost:8140|localhost:8141|' Trug.toml > Trug.secondary.toml
//! trug serve --config Trug.secondary.toml --port 8081 --no-watch
//! ```
//!
//! Stop both processes when finished and remove `Trug.secondary.toml`. Keep the
//! scratch directory if you want to retain that desk's database and recordings.
//!
//! <br>
//!
//! ## Shipping a single binary
//!
//! The `bundle` feature embeds the compiled frontend (`crates/web/dist`) into the
//! server so it ships as one self-contained executable. Build the frontend first,
//! then the binary with the feature:
//!
//! ```sh
//! trug build --release
//! cargo build -p livemix --release --features bundle
//! ```
//!
//! To install it from a checkout instead, build the frontend and run `cargo
//! install --path crates/livemix --locked --features bundle`. `kick install`
//! does both, as configured in the `[install]` section of `Kick.toml`.
//!
//! The binary serves the UI and `/ws` on localhost at an automatically selected
//! port, logged at startup. Change it in **Settings > Address**.
//!
//! On Linux, `livemix --install` installs the desktop launcher and D-Bus
//! activation files. The launcher, tray icon and subsequent `livemix` commands
//! open the running interface.
//!
//! <br>
//!
//! ## Documentation
//!
//! The manual lives in
//! [crates/web/assets/help/](https://github.com/udoprog/livemix/tree/main/crates/web/assets/help),
//! with one Markdown file per page. It is embedded in the frontend. Add a file to
//! add a page; the filename's numeric prefix determines its position in the
//! contents.
//!
//! Write labels as short names or actions. Use hints to explain the choice or next
//! step, and the manual for procedures and reference material. Keep UI terms
//! consistent across all three.
//!
//! <br>
//!
//! ## Examples
//!
//! * [capture_sine](https://github.com/udoprog/livemix/blob/main/crates/client/examples/capture_sine/main.rs)
//!   is a PipeWire client that records its input to a WAV file.
//!
//! <br>
//!
//! ## Timing diagnostics
//!
//! To include detailed timing logs:
//!
//! ```sh
//! cargo run --bin livemix --features timings --release
//! ```
//!
//! <br>
//!
//! ## Project history
//!
//! * [First ever recorded sample](https://github.com/udoprog/livemix/blob/main/docs/sample.ogg).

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
