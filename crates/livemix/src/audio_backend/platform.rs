//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one type and two items:
//!
//! ```ignore
//! pub(crate) struct AudioBackend<'a>;
//!
//! impl<'a> AudioBackend<'a> {
//!     pub(crate) fn new(
//!         shutdown: &'a Wake,
//!         notify: &'a Wake,
//!         client: &'a SharedClient,
//!         icon: Option<String>,
//!     ) -> anyhow::Result<Self>;
//!
//!     pub(crate) fn run(&mut self) -> anyhow::Result<()>;
//! }
//! ```
//!
//! `new` is allowed to talk to the audio stack, and is expected to: it runs
//! before the thread has been given its scheduling policy, which is exactly when
//! a connection that takes a while to answer should be waited for. What it must
//! not do is *fail* for a reason that will pass — a stack that is not up yet is
//! something `run` reconnects to, not something that ends the mixer.
//!
//! `run` returns only when [`Wake::take`] on `shutdown` says so, or when it
//! cannot go on. Everything in between is its own: it waits however its stack
//! wants to be waited on, drives [`Processor::process`] once per cycle through a
//! [`Transport`] of its own, and answers `notify` by draining
//! [`SharedClient::next`] between cycles. **Both doorbells have to be inside that
//! wait rather than beside it**, which is what [`crate::wake`] exists to make
//! possible; a backend that only checks them when the graph happens to knock is a
//! desk that ignores its own faders while nothing is playing.
//!
//! `icon` is the theme name a device publishes, or `None` where livemix has not
//! installed one. Resolved by the caller because the answer is a question for the
//! file system and this is the thread that must not ask one — a backend whose
//! platform has no notion of a device icon simply ignores it.
//!
//! **What is *not* a backend's to decide**: what a cycle does, what a fader
//! means, what the plugins are, where a track records to. All of that is the
//! mixer's, and reaching it is the whole of the interface above.
//!
//! ## What is still to be shared
//!
//! One thing above is a promise this layer does not yet keep. Draining
//! `SharedClient::next` into the mixer — some two thousand lines of reconciling
//! strips, buses, plugins, DCAs and tracks — is not a PipeWire question, and it
//! currently lives inside the PipeWire backend because that is the only place it
//! has ever been asked. Only a handful of points in that pass touch the graph at
//! all.
//!
//! It is left there deliberately until a second backend is real. The shape of the
//! seam between "reconcile the mixer" and "tell the graph" is guessable from one
//! implementation and knowable from two, and a wrong guess is worse than the
//! duplication it was meant to prevent. See `pipewire::Bridge::update_from_client`,
//! which is what a second backend should be pulling *out* of, not copying.
//!
//! [`Processor::process`]: crate::mixer::Processor::process
//! [`SharedClient::next`]: crate::SharedClient::next
//! [`Transport`]: crate::mixer::Transport
//! [`Wake::take`]: crate::Wake::take

#[cfg(target_os = "linux")]
#[path = "platform/pipewire/mod.rs"]
mod imp;

#[cfg(target_os = "windows")]
#[path = "platform/windows/mod.rs"]
mod imp;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[path = "platform/unsupported.rs"]
mod imp;

pub(crate) use self::imp::AudioBackend;
