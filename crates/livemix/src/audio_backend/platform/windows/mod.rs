//! The mixer over WASAPI.
//!
//! **The cycle runs; the desk is not wired up yet.** What works here is the COM
//! plumbing, endpoint enumeration, opening event-driven shared-mode streams, a
//! [`Transport`](crate::mixer::Transport) over their buffers, and a wait that
//! drives [`Processor::process`] from the device's own clock. What is missing is
//! the control plane: nothing yet binds a livemix strip to an endpoint, so the
//! mixer runs cycles over an empty desk and every one of them is silence. See
//! [`AudioBackend::run`], which says so out loud on the way in.
//!
//! # How this differs from the PipeWire backend, which is the whole difficulty
//!
//! Under PipeWire livemix is a *node in a graph*. It publishes a port per strip,
//! anything on the machine may link to it, and the daemon owns the clock and says
//! when to run. Almost everything in `super::pipewire` follows from that: the
//! device nodes it publishes so a desktop's device list has somewhere to send
//! audio, the link reconciler that keeps stored wiring standing against a graph
//! that changes underneath it, the patchbay that shows it all.
//!
//! WASAPI has none of that. There is no graph, no patchbay, and no way to offer
//! the system a port; there are endpoints, and a process either opens one or does
//! not. So **what a livemix strip is on Windows is an open design question, not a
//! porting exercise** — and it is a question with real answers to choose between:
//!
//! - Loopback capture (`AUDCLNT_STREAMFLAGS_LOOPBACK`) takes what is being played
//!   to an endpoint, which gets the desktop's audio in without a driver, but
//!   gets *all* of it as one stream rather than per application.
//! - Per-application capture (`ActivateAudioInterfaceAsync` with a process loop-
//!   back activation) does separate one application from another, at the cost of
//!   a newer API and an asynchronous activation path.
//! - A virtual device would let applications send to livemix by name, the way the
//!   PipeWire backend's device nodes do — and needs a driver, which is a
//!   different kind of project.
//!
//! Whichever it is, the *binding* it produces — this strip reads that endpoint —
//! is what the control plane would then reconcile, and that is the piece the two
//! backends will end up sharing. See `super`'s note on it.
//!
//! # The wait
//!
//! One `WaitForMultipleObjects` over three kinds of handle: the shutdown
//! doorbell, the notify doorbell, and one event per open stream. The doorbells
//! are manual-reset and cleared by [`Wake::take`]; the stream events are
//! auto-reset and consumed by the wait itself. That is the whole reason
//! [`crate::wake`] exists as a platform type rather than a channel: on Linux both
//! doorbells go into the same poller as the graph, and here they go into the same
//! wait as the device.
//!
//! **Which handle fired is deliberately not asked.** The wait reports one index,
//! but a wake means *something* moved, and both doorbells answer for themselves
//! through `take`. Pumping the endpoints unconditionally costs two cheap calls
//! and removes a whole class of bug where a second stream signalled while the
//! first was being reported and its block sat until the next wake.

mod com;
mod device;
mod notify;
mod publish;
mod stream;
mod transport;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::WAIT_FAILED;
use windows_sys::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};

use crate::mixer::{PROCESS_ARENA_BYTES, Processor};
use crate::{SharedClient, Wake};

use self::com::Apartment;
use self::device::{Devices, Flow};
use self::stream::Stream;
use self::transport::Endpoints;

/// How many handles one wait may cover, which the kernel fixes at 64.
///
/// Two of them are the doorbells, so this is 62 streams — far past anything a
/// desk will open, and checked rather than assumed because going over it is a
/// failed wait rather than a truncated one.
const MAXIMUM_WAIT: usize = 64;

/// The mixer as a WASAPI client.
pub(crate) struct AudioBackend<'a> {
    /// Dropped last of the COM state, and only because it is declared last: the
    /// apartment has to outlive every interface pointer taken inside it.
    #[expect(dead_code, reason = "held for its lifetime, not read")]
    apartment: Apartment,
    devices: Devices,
    /// What has been put into the patchbay, so a later pass can take back what
    /// is no longer there. See `publish`.
    publisher: publish::Publisher,
    inner: Processor,
    shutdown: &'a Wake,
    notify: &'a Wake,
    client: &'a SharedClient,
    /// Unused here, and it is not clear it ever will be: an icon is something a
    /// device published to a desktop's device list, and livemix does not publish
    /// devices on Windows. Kept so the platform contract is one signature rather
    /// than one per target.
    #[expect(dead_code, reason = "part of the contract, not of this platform")]
    icon: Option<String>,
}

impl<'a> AudioBackend<'a> {
    pub(crate) fn new(
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        icon: Option<String>,
    ) -> Result<Self> {
        // Before anything else, and on this thread: an apartment is a property
        // of the thread that entered it, and every interface below is reached
        // from inside this one.
        let apartment = Apartment::enter()?;
        let devices = Devices::new()?;

        // Said once, at the level a fault is looked for at. What Windows is
        // offering is the first question asked of a desk that will not make a
        // sound, and it is a question this can answer today.
        for flow in [Flow::Render, Flow::Capture] {
            for endpoint in devices.endpoints(flow)? {
                tracing::debug!(?flow, id = %endpoint.id, name = %endpoint.name, "Endpoint");
            }
        }

        // Into the patchbay, in the same vocabulary the PipeWire graph uses, so
        // the linking logic above this does not have to know which one it is
        // looking at. See `publish`.
        let mut publisher = publish::Publisher::default();

        publisher
            .publish(client, &devices)
            .context("publishing the endpoints")?;

        Ok(Self {
            apartment,
            devices,
            publisher,
            inner: Processor::new(),
            shutdown,
            notify,
            client,
            icon,
        })
    }

    /// Run the audio backend, returning when it is asked to shut down.
    pub(crate) fn run(&mut self) -> Result<()> {
        // **On this thread, and only this thread can ask.** MMCSS is what buys a
        // guaranteed share of each scheduling period rather than merely a high
        // priority, and it is registered against whoever calls it — so it cannot
        // come through `realtime::promote`, which the control plane calls about
        // a thread it is not. Held for the whole run and given back on the way
        // out; see `realtime::ProAudio`.
        let _pro_audio = realtime::ProAudio::join();

        // Registered before the endpoints are opened, so a device that arrives
        // during startup is not one nobody was listening for. Unregistered when
        // this returns, by its own drop.
        let notifications =
            notify::Notifications::register(self.devices.enumerator(), self.notify.handle())
                .context("listening for device changes")?;

        let changed = notifications.changed().clone();

        let mut endpoints = self.open()?;

        // **Built before anything is started.** A running stream is one the
        // device is already signalling, and events raised before there is a wait
        // to hear them are events nobody is listening for.
        let mut handles = vec![self.shutdown.handle(), self.notify.handle()];
        handles.extend(endpoints.events());

        anyhow::ensure!(
            handles.len() <= MAXIMUM_WAIT,
            "a wait covers at most {MAXIMUM_WAIT} handles, and this one wants {}",
            handles.len()
        );

        endpoints.start().context("starting the endpoints")?;

        // Provisioned up front so the cycle's own scratch never grows the system
        // heap, exactly as the PipeWire backend does.
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        // Reported once rather than per cycle, and only when it changes.
        let mut said_drift = (0, 0);

        loop {
            // SAFETY: Every handle is owned by something that outlives this
            // loop — the two doorbells by the caller, the stream events by
            // `endpoints`.
            let signalled = unsafe {
                WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE)
            };

            if signalled == WAIT_FAILED {
                return Err(std::io::Error::last_os_error()).context("waiting on the audio stack");
            }

            if self.shutdown.take()? {
                break;
            }

            if self.notify.take()? {
                // Where a control-plane pass will go. Taken rather than left
                // standing so the doorbell does not spin the loop; what it is
                // ringing about is queued in shared state and will still be
                // there when there is something here to read it.
            }

            // **Read on this thread, whatever thread set it.** A notification
            // callback does nothing but mark and ring; re-enumerating and
            // republishing allocate and take locks, so they happen here.
            if changed.take() {
                tracing::debug!("Audio devices changed");

                if let Err(error) = self.publisher.publish(self.client, &self.devices) {
                    // Reported, not fatal: the patchbay being briefly out of date
                    // is worth less than the cycle that is still running.
                    tracing::warn!("Could not republish the endpoints: {error:#}");
                }
            }

            endpoints.pump_in().context("reading the endpoints")?;

            // A wake can carry more than one block when the scheduler was late,
            // and a loop that ran one cycle per wake would never catch up.
            while endpoints.ready() {
                alloc.reset();

                self.inner
                    .process(&alloc, &mut endpoints)
                    .context("processing a cycle")?;
            }

            endpoints.pump_out().context("writing the endpoints")?;

            // What the web layer labels spectrum frequencies with, and the
            // latency it reports. Cheap relaxed stores.
            self.client.shared().set_graph_rate(self.inner.graph_rate);
            self.client
                .shared()
                .set_graph_quantum(self.inner.duration as u32);

            let drift = endpoints.drift();

            if drift != said_drift {
                let (dropped, starved) = drift;
                tracing::warn!(dropped, starved, "Endpoint clocks have drifted");
                said_drift = drift;
            }
        }

        Ok(())
    }

    /// Open the endpoints the mixer will run over.
    ///
    /// The default pair for now, because binding a strip to a named endpoint is
    /// the design question this backend is still missing an answer to. Opening is
    /// what proves the plumbing: a format the engine will not give, an endpoint
    /// another process holds exclusively, or a mix format that is not float all
    /// fail here and nowhere later.
    fn open(&mut self) -> Result<Endpoints> {
        let render = self.devices.default(Flow::Render)?;

        // Opened at whatever the engine is already mixing at. The render endpoint
        // owns the clock — it has to be one of the two, and making it the side the
        // listener hears means the cycle is paced by what is being played rather
        // than by what happens to be plugged in.
        let render = Stream::open(&render, None)?;

        let rate = render.layout().rate;
        let duration = render.period().context("asking the render period")? as usize;

        let mut endpoints = Endpoints::new(rate, duration);

        // **Asked for the render rate rather than accepted at its own.** A line-in
        // at 44.1k beside speakers at 48k is what a stock desktop reports, not an
        // exotic setup, so the two agreeing by luck is not something to wait for.
        // The engine resamples; see [`Stream::open`].
        match self.devices.default(Flow::Capture) {
            Ok(capture) => match Stream::open(&capture, Some(rate)) {
                Ok(capture) => {
                    endpoints.add_input(capture);
                }
                Err(error) => {
                    tracing::warn!("Default capture endpoint would not open: {error:#}");
                }
            },
            Err(error) => {
                tracing::warn!("No default capture endpoint: {error:#}");
            }
        }

        endpoints.add_output(render);

        tracing::info!(
            rate,
            duration = endpoints.duration(),
            "Endpoints opened, and the cycle is running over them"
        );

        // **Said plainly, because the alternative is a desk that looks alive and
        // is not.** Faders will move, meters will sit at zero, and this is the
        // one line that explains why.
        tracing::warn!(
            "No strip is bound to an endpoint yet, so every cycle is silence. \
             What a strip means on Windows is still an open question; see the \
             module documentation."
        );

        Ok(endpoints)
    }
}
