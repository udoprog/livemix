//! The mixer over WASAPI.
//!
//! **The cycle runs and the desk is wired to it.** The COM plumbing, endpoint
//! enumeration, event-driven shared-mode streams, a
//! [`Transport`](crate::mixer::Transport) over their buffers, a wait that drives
//! [`Processor::process`] from the device's own clock, and a control plane that
//! binds a livemix strip to an endpoint through the same patchbay rules the
//! PipeWire backend uses — see `super::control`.
//!
//! The other direction is **half** answered. livemix opens endpoints; it does
//! not yet *offer* one, so nothing on the machine can send audio to livemix by
//! name the way it can under PipeWire — but every render endpoint is also
//! published as a source carrying what is being played to it, which gets the
//! desktop's audio in without a driver. See the open question below for what
//! that does not do.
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
//! WASAPI has none of that. There are endpoints, and a process either opens one
//! or does not. The patchbay is answered anyway: `super::publish` puts every
//! endpoint into the graph model in the vocabulary the rules are written in, so
//! a rule drawn on Windows matches an endpoint the same way it matches a
//! PipeWire node, and `super::control` opens what it matched.
//!
//! The other direction was the open design question, and **the first of its
//! three answers is in**:
//!
//! - Loopback capture (`AUDCLNT_STREAMFLAGS_LOOPBACK`) takes what is being played
//!   to an endpoint. **Done**: every render endpoint is published a second time
//!   as a source (see `publish::LOOPBACK_SUFFIX`), so a strip can be fed by
//!   whatever the desktop is playing, with no driver. What it does not do is
//!   separate one application from another — it is all of it, as one stream per
//!   device.
//! - Per-application capture (`ActivateAudioInterfaceAsync` with a process loop-
//!   back activation) does separate them, at the cost of a newer API and an
//!   asynchronous activation path. Additive to the above rather than a
//!   replacement for it.
//! - A virtual device would let applications send to livemix by name, the way the
//!   PipeWire backend's device nodes do — and needs a driver, which is a
//!   different kind of project.
//!
//! Whichever it is, the *binding* it produces — this strip reads that endpoint —
//! is what `super::control` already reconciles, which is why the first of them
//! cost almost nothing above the endpoint itself.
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
mod control;
mod device;
mod notify;
mod publish;
mod stream;
mod transport;

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::WAIT_FAILED;
use windows_sys::Win32::System::Threading::WaitForMultipleObjects;

use crate::audio::control as shared_control;
use crate::mixer::{PROCESS_ARENA_BYTES, PortIndex, Processor};
use crate::shared::ClockSettings;
use crate::{SharedClient, Wake};

use self::com::{Apartment, Threading};
use self::control::{Binding, Control};
use self::device::{Devices, Flow};
use self::stream::Stream;
use self::transport::{Carried, Endpoints};

/// How many handles one wait may cover, which the kernel fixes at 64.
///
/// Two of them are the doorbells, so this is 62 streams — far past anything a
/// desk will open, and checked rather than assumed because going over it is a
/// failed wait rather than a truncated one.
const MAXIMUM_WAIT: usize = 64;

/// What to run at when there is no render endpoint to take a clock from.
///
/// Only reached on a machine with no playback device at all, where the desk
/// still has to run: strips still meter, tracks still record, and a rate has to
/// be some number for any of that to be true. Nothing signals on such a desk, so
/// these two are also what the wait times out at and what paces the cycles it
/// wakes for — see [`transport::Endpoints::timeout`].
const FALLBACK_RATE: u32 = 48_000;
const FALLBACK_DURATION: usize = 480;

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
    /// The block size the last pass opened its streams at, so a different one
    /// being wanted is noticed as a *change*.
    ///
    /// A stream carries the period it was opened at for as long as it is open, so
    /// this is what says the running ones are no longer what the desk is asking
    /// for. `None` both before anything has been opened and where nothing in
    /// particular is wanted, which is the same answer either way: whatever the
    /// devices themselves want.
    quantum: Option<u32>,
    /// As [`AudioBackend::quantum`], for the rate.
    ///
    /// A stream negotiates its format when it is opened and carries it for as
    /// long as it is open, so a rate that has been asked for since is one only a
    /// reopen can reach.
    rate: Option<u32>,
    /// As [`AudioBackend::quantum`], for what each device was asked for in its
    /// own right.
    ///
    /// **Per endpoint rather than one flag, because that is what changing one
    /// buys.** A desk-level size that moves invalidates every open stream at
    /// once; one device's own size moving invalidates that device's stream and
    /// nothing else, and reopening the rest would take every other device from
    /// whatever is sharing it for no reason at all.
    periods: api::DevicePeriods,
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
        //
        // Multithreaded, which is what WASAPI wants and what a thread with no
        // message pump can honestly claim: a single-threaded apartment promises
        // to dispatch window messages, and the audio thread is precisely the
        // thread that will never do that.
        let apartment = Apartment::enter(Threading::Multi)?;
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
            // Nothing has been opened, so nothing has been opened at a size or a
            // rate.
            quantum: None,
            rate: None,
            periods: api::DevicePeriods::default(),
            icon,
        })
    }

    /// Run the audio backend, returning when it is asked to shut down.
    /// Run the audio backend, returning when it is asked to shut down.
    ///
    /// **Two loops, because patching changes what is open.** A binding names an
    /// endpoint, and an endpoint is a stream with an event the wait is built
    /// over — so a strip patched somewhere new means different streams and a
    /// different wait. The outer loop opens what the desk currently asks for; the
    /// inner one runs cycles until that answer changes.
    pub(crate) fn run(&mut self) -> Result<()> {
        // **On this thread, and only this thread can ask.** See [`Scheduling`],
        // which is what follows the setting; held across the patching loop so a
        // repatch does not hand the registration back and take it again.
        let mut scheduling = Scheduling::new();
        scheduling.sync(self.client);

        // Registered before anything is opened, so a device that arrives during
        // startup is not one nobody was listening for.
        let notifications =
            notify::Notifications::register(self.devices.enumerator(), self.notify.handle())
                .context("listening for device changes")?;

        let changed = notifications.changed().clone();

        let mut control = control::Control::default();
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        // **Asked for the desk before it is drained, or there is no desk.** A
        // client is told about changes from the moment it exists, and everything
        // stored was already true before that — the strips, and the rules saying
        // which endpoint each of them is patched to. Without this the only events
        // to drain are the ones this backend just published for its own
        // endpoints, so every rule is a rule about a strip nothing has heard of
        // and nothing binds. The PipeWire backend asks at the moment its node
        // binds, which is the same moment for it: the first point it has a desk
        // to hang the state on.
        self.client.initialize();

        // Drained once before the first open, so what gets opened for is the desk
        // as it actually stands rather than an empty one.
        control.update(self.client, &mut self.inner)?;

        // Carried from one patching pass to the next, so an endpoint the desk
        // still asks for keeps the stream it already had. See
        // [`Endpoints::into_streams`].
        let mut running: Option<Endpoints> = None;

        'patching: loop {
            let (mut endpoints, bound) = self.bind(&control, running.take())?;

            control.rebind(&mut self.inner, endpoints.rate(), &bound);

            // **Built before anything is started.** A running stream is one the
            // device is already signalling, and events raised before there is a
            // wait to hear them are events nobody is listening for.
            let mut handles = vec![self.shutdown.handle(), self.notify.handle()];
            handles.extend(endpoints.events());

            anyhow::ensure!(
                handles.len() <= MAXIMUM_WAIT,
                "a wait covers at most {MAXIMUM_WAIT} handles, and this one wants {}",
                handles.len()
            );

            endpoints.start().context("starting the endpoints")?;

            // Reported once rather than per cycle, and only when it changes.
            let mut said_drift = transport::Faults::default();

            loop {
                // SAFETY: Every handle is owned by something that outlives this
                // loop — the two doorbells by the caller, the stream events by
                // `endpoints`.
                // **A block, where nothing here is going to signal.** Every
                // handle past the two doorbells belongs to an endpoint that says
                // when the next block is due; a desk with none of them has only
                // the wall clock, and a wait with no timeout would sit on it for
                // ever. See [`Endpoints::timeout`].
                let signalled = unsafe {
                    WaitForMultipleObjects(
                        handles.len() as u32,
                        handles.as_ptr(),
                        0,
                        endpoints.timeout(),
                    )
                };

                if signalled == WAIT_FAILED {
                    return Err(std::io::Error::last_os_error())
                        .context("waiting on the audio stack");
                }

                if self.shutdown.take()? {
                    break 'patching;
                }

                let mut repatch = false;

                if self.notify.take()? {
                    repatch |= control.update(self.client, &mut self.inner)?;
                }

                // **Read on this thread, whatever thread set it.** A notification
                // callback does nothing but mark and ring; re-enumerating and
                // republishing allocate and take locks, so they happen here.
                if changed.take() {
                    tracing::debug!("Audio devices changed");

                    if let Err(error) = self.publisher.publish(self.client, &self.devices) {
                        // Reported, not fatal: the patchbay being briefly out of
                        // date is worth less than the cycle that is still running.
                        tracing::warn!("Could not republish the endpoints: {error:#}");
                    }

                    // A device arriving is a rule that may now match something,
                    // and one leaving is a binding that has to come down.
                    repatch = true;
                }

                // **`repatch` is the whole question, and the control plane is
                // only one of the two ways it becomes true.** It used to have to
                // agree — and a device arriving is exactly the case where it has
                // nothing to say, since nothing about the desk changed, only what
                // is out there for its rules to match. So plugging in an
                // interface a rule names did nothing until something unrelated
                // happened to dirty the desk.
                if repatch {
                    // **The set is rebuilt; the devices are not.** Indices are
                    // positional, so every binding is worked out from scratch —
                    // but a stream the desk still asks for is handed straight
                    // back, and only the FIFO in front of it is new. Relinking
                    // one strip used to stop and start every endpoint, which was
                    // a gap in the audio of strips nobody had touched.
                    tracing::debug!("Patching changed; opening what the desk now asks for");
                    running = Some(endpoints);
                    continue 'patching;
                }

                endpoints.pump_in().context("reading the endpoints")?;

                // A wake can carry more than one block when the scheduler was
                // late, and a loop that ran one cycle per wake would never catch
                // up.
                while endpoints.ready() {
                    alloc.reset();

                    self.inner
                        .process(&alloc, &mut endpoints)
                        .context("processing a cycle")?;
                }

                endpoints.pump_out().context("writing the endpoints")?;

                // **One device going does not take the others with it.** An
                // endpoint that has been unplugged, disabled or reconfigured
                // answers every call with `AUDCLNT_E_DEVICE_INVALIDATED`, and
                // that used to come out of the pumps and end the audio thread.
                // It is the same answer as a device *arriving*: open what the
                // desk asks for against what the machine now has.
                if endpoints.retired() {
                    tracing::debug!("An endpoint went away; opening what is left");
                    running = Some(endpoints);
                    continue 'patching;
                }

                // What the web layer labels spectrum frequencies with, and the
                // latency it reports. Cheap relaxed stores.
                self.client.shared().set_graph_rate(self.inner.graph_rate);
                self.client
                    .shared()
                    .set_graph_quantum(self.inner.duration as u32);

                // What the DSP panel and the tray read. Published from here for
                // the same reason the rate is: it is a window the cycle filled,
                // and this is the first moment after it that is allowed to lock.
                //
                // Drift is folded in first, so what is published is the window
                // the cycles above filled *including* what the FIFOs in front of
                // them had to do to keep up.
                let drift = endpoints.faults();

                // **Only what it climbed by.** These counters live on the FIFOs,
                // and a FIFO goes away with the endpoint it stood in front of —
                // so the total can fall as well as rise, and a fall is a device
                // leaving rather than a fault being undone.
                let climbed = |now: u64, said: u64| now.saturating_sub(said);

                // **The two sides go to two readings.** The clock pair is a
                // *capture* reading — its own words on the panel are "a capture
                // device's clock" — and a render endpoint's numbers were being
                // added to it, so half of what it could ever report named the
                // wrong side of the desk.
                //
                // A render FIFO that could not answer the device is an output
                // xrun in exactly the sense the panel already means: the device
                // asked for a block and got nothing. One that filled instead is
                // the mixer having outrun `ready_for`'s output half, which is
                // the same fault seen from the other end and belongs in the same
                // counter rather than in a reading about capture clocks.
                self.inner.window.drift_dropped +=
                    climbed(drift.input_dropped, said_drift.input_dropped);
                self.inner.window.drift_starved +=
                    climbed(drift.input_starved, said_drift.input_starved);

                self.inner.window.output_xruns +=
                    climbed(drift.output_starved, said_drift.output_starved);
                self.inner.window.output_xruns +=
                    climbed(drift.output_dropped, said_drift.output_dropped);

                if drift != said_drift {
                    tracing::warn!(?drift, "Endpoint clocks have drifted");
                    said_drift = drift;
                }

                // On the same one-second tick, and read before the line below
                // consumes the flag. Polled rather than woken because a doorbell
                // would be one more thing that has to be rung from every place
                // the setting can move, and a second is far quicker than anybody
                // can read the reading it changes.
                if self.inner.publish_timings {
                    scheduling.sync(self.client);
                }

                shared_control::publish_timings(&mut self.inner, self.client);
            }
        }

        Ok(())
    }

    /// Open every endpoint the desk is currently patched to, and say where each
    /// channel of each one landed.
    ///
    /// **Only what is bound.** An endpoint nothing is patched to is one livemix
    /// has no business holding open: it would take the device from whatever else
    /// wants it, and carry nothing.
    fn bind(
        &mut self,
        control: &Control,
        open: Option<Endpoints>,
    ) -> Result<(Endpoints, Vec<(Binding, PortIndex)>)> {
        let (nodes, ports) = self.publisher.graph();
        let bindings = control.bindings(nodes, ports);

        // The block size the desk asks to run at, or `None` for nobody having
        // said — which is answered by the endpoint and livemix between them
        // rather than left at the engine's ten milliseconds. See
        // `stream::LOW_LATENCY_MS`.
        //
        // **`enforce` is not asked about, and that is not an oversight.** On
        // PipeWire it means "hold the graph here against whatever else moves it",
        // because the quantum there is one setting shared by every client. There
        // is no shared graph here: livemix opens its own endpoints, and the size
        // it opens them at is nobody else's. So a quantum that has been set is a
        // quantum that is used.
        let config = self.client.shared().graph_config();
        let quantum = config.quantum;

        // **And what each device has been asked for in its own right**, which
        // the desk's size is the fallback for rather than the whole of. Swapped
        // in now, so `was` below is the map these streams were actually opened
        // against and a device whose answer has not moved keeps the stream it
        // has.
        //
        // The clock endpoint is deliberately not asked: its period *is* the
        // desk's block size — the cycle is that many frames and every other
        // stream is squared against it — so there is one setting for it and it
        // is the one above. See `api::DevicePeriods`.
        let periods = self.client.shared().device_periods();
        let was = std::mem::replace(&mut self.periods, periods.clone());

        // **What the clock endpoint is asked to run the engine at.** Not a
        // conversion: `MATCH_FORMAT` moves the shared-mode engine itself, so
        // there is no resampler in front of livemix at all — and it is refused
        // outright (`AUDCLNT_E_ENGINE_FORMAT_LOCKED`) while another application
        // has the engine somewhere else, which is an ordinary answer rather than
        // a fault. Every *other* endpoint is asked for the rate the clock
        // actually settled at, which is what `rate` below is, so the desk stays
        // one rate whether or not the ask was taken.
        let wanted_rate = config.rate;

        // What the last pass left running, to be taken back below wherever the
        // desk still asks for the same endpoint. Whatever is not taken is
        // dropped at the end of this function, which closes it.
        let clock = open.as_ref().map(|e| (e.rate(), e.duration()));
        let mut spare = open.map(Endpoints::into_carried).unwrap_or_default();

        // **A stream is opened at a period, so a different one wanted means
        // opening them again.** Cleared here rather than after the clock is
        // known, because the render endpoint is the one that decides the clock:
        // carried over, it would go on reporting the period it was opened at and
        // the new quantum would never be reached.
        //
        // The same for the rate, and for the same reason one square along: a
        // stream negotiates its format when it is opened and carries it, so a
        // rate asked for since is one only a reopen can reach.
        if self.quantum != quantum || self.rate != wanted_rate {
            tracing::debug!(
                was = ?(self.quantum, self.rate),
                now = ?(quantum, wanted_rate),
                "The wanted clock moved; reopening everything"
            );

            spare.clear();
            self.quantum = quantum;
            self.rate = wanted_rate;
        }

        // The render endpoint owns the clock, so one has to be picked before
        // anything can be opened at its rate. Whichever the desk is patched to;
        // failing that the default, so a desk with nothing patched still runs
        // cycles at a sensible rate rather than at none.
        let render = bindings
            .iter()
            .find(|b| b.direction == api::Direction::Output)
            .and_then(|b| self.devices.by_id(&b.endpoint, Flow::Render).ok())
            .or_else(|| self.devices.default(Flow::Render).ok());

        let (rate, duration, render) = match render {
            // Bound below, where the clock endpoint has answered.
            Some(endpoint) => {
                // **Asked exactly as every other endpoint is**, which is the one
                // thing that makes this a per-device setting rather than a
                // per-device setting with a hole in it. The clock endpoint is a
                // device livemix opens, `IAudioClient3` takes a period for it
                // like any other, and its answer being *also* the desk's cycle
                // is a consequence of it being the clock rather than a reason to
                // take the choice away.
                //
                // The alternative, which this was: the desk's size straight in,
                // and a device's own answer silently ignored the moment
                // something was patched out to it — so a size set on an
                // interface disappeared when it became what the desk played
                // through, which is the point at which it mattered most.
                let ask = Ask::of(&endpoint.id, &periods, &was, quantum);

                let spared = spare
                    .remove(&(endpoint.id.clone(), api::Direction::Output))
                    .filter(|_| ask.keep);

                let carried = match spared {
                    Some(carried) => carried,
                    None => {
                        Carried::opened(Stream::open(&endpoint, wanted_rate, ask.period, false)?)
                    }
                };

                // **The clock endpoint answers for the whole desk.** It is the
                // one whose period every other stream is squared against, so
                // what the sizes are — and whether they can be chosen at all —
                // is its answer to give and nobody else's.
                //
                // Not to be confused with `periods` above, which is what has
                // been *asked* of each device; this is what this one device says
                // it will take.
                let reported = carried.stream.periods();

                let rate = carried.stream.layout().rate;

                // **What the mixer runs at, which is a setting and not a
                // device's answer.**
                //
                // It was this endpoint's period, which made the desk's cycle
                // whichever device happened to be picked as the clock — so
                // patching the main output somewhere else changed the block
                // size, the latency and the DSP load, and nothing said why. It
                // also meant a device that rounds a request put the whole mixer
                // on a size nobody chose.
                //
                // Almost nothing else had to change for this: the transport
                // already runs a cycle only when every input holds a whole block,
                // already runs several cycles for one wakeup that brought several
                // blocks' worth, and `pump_out` already gives a device however
                // much it asked for rather than a block. The two sizes were
                // *allowed* to disagree for every endpoint but this one.
                //
                // **The exception was how far ahead of the clock endpoint the
                // mixer may work**, which `ready_for` measured in cycles because
                // the cycle used to be that endpoint's period. Left that way, a
                // deck set below its playback device gated the desk at a fraction
                // of that device's period — 64 frames of the 512 a wake asked
                // for — so the endpoint was starved every period and the capture
                // FIFOs behind the throttled cycle overflowed and reported it as
                // clock drift. `pacing::lead` is where that is now answered.
                //
                // `Auto` still takes the clock endpoint's own period, and that
                // is not the old coupling coming back: `Auto` is livemix picking
                // the size, and the device the desk is played through is the
                // best thing to pick it from.
                let duration = match quantum {
                    Some(quantum) => clamp_cycle(quantum),
                    None => clamp_cycle(
                        carried
                            .stream
                            .period()
                            .context("asking the render period")?,
                    ),
                };

                // The clock is always a render endpoint opened the ordinary way
                // round, so the name it is published under is its own id — no
                // loopback suffix to account for. See `publish::describe`.
                publish_clock(
                    self.client,
                    rate,
                    carried.stream.chosen(),
                    reported,
                    Some(api::ClockDevice {
                        id: endpoint.id.clone(),
                        name: endpoint.name.clone(),
                    }),
                );

                (rate, duration, Some((endpoint.id.clone(), carried)))
            }
            // No render endpoint at all. The desk still runs, for the same reason
            // the null backend does; it simply has nowhere to play.
            //
            // **Published all the same, and that is the point of publishing it
            // here.** What was reported last was one device's answers; with that
            // device unplugged they are not about anything, and a page still
            // naming it would be naming hardware that has left the machine. So
            // the readings go back to unset, which is what "not known yet" is
            // for.
            None => {
                publish_clock(self.client, FALLBACK_RATE, None, None, None);
                (FALLBACK_RATE, FALLBACK_DURATION, None)
            }
        };

        // **What every other endpoint is asked for, which is the clock's answer
        // rather than the question the clock was asked.**
        //
        // `Ask::Low` — what `None` means here — is resolved *per endpoint*
        // against that endpoint's own fundamental and minimum, so under a
        // quantum of `Auto` two devices on one machine settle at two different
        // periods: an interface answering 144 frames beside a microphone that
        // will not go below 480 is the ordinary shape of a laptop with something
        // plugged into it. Every FIFO between them is then filled and drained in
        // lumps that disagree, which `audio::pacing` now sizes for — but sizing
        // for it is not the same as asking for it, and there is no reason to.
        //
        // So `Auto` picks one number, once, and every other endpoint is asked for
        // *that*. Each still fits it to what it can do, so a device that cannot
        // reach it lands where it lands; what changes is that they are all aiming
        // at the same place rather than each at its own floor.
        let wanted = quantum.or_else(|| u32::try_from(duration).ok());

        // **Everything else was opened against the old clock.** A stream is
        // opened asking the engine to convert to the render rate, and a cycle
        // measured in the render period — so if either moved, what is still
        // running is running to the wrong measure and has to be opened again.
        if clock.is_some_and(|clock| clock != (rate, duration)) {
            tracing::debug!(
                ?clock,
                rate,
                duration,
                "The clock moved; reopening everything"
            );
            spare.clear();
        }

        // **Said out loud because the two are now different numbers.** The cycle
        // is a setting and a device's period is the device's answer, so a log
        // that only printed the second would leave the first to be inferred from
        // a size that may have been rounded on the way in.
        tracing::debug!(
            rate,
            cycle = duration,
            wanted = ?quantum,
            "The desk is running at"
        );

        let mut endpoints = Endpoints::new(rate, duration);

        // Where each endpoint that actually opened sits, so a binding can be
        // given a port on it.
        let mut open: HashMap<(String, api::Direction), usize> = HashMap::new();

        // Every endpoint that has been tried, which is not the same set: one that
        // failed to open must not be tried again by the next binding naming it.
        let mut opened = HashSet::new();

        if let Some((id, carried)) = render {
            // The one the clock was taken from, and so the one the cycle is
            // paced by and written to unresampled.
            let at = endpoints.add_output(id.clone(), carried, true);
            opened.insert((id.clone(), api::Direction::Output));
            open.insert((id, api::Direction::Output), at);
        }

        // Every other endpoint a binding names, opened once however many strips
        // are patched to it.
        for binding in &bindings {
            if !opened.insert((binding.endpoint.clone(), binding.direction)) {
                continue;
            }

            // **A loopback names a render device and is read**, which is the one
            // case where the name has to be undecorated before the machine is
            // asked for it and the flow does not follow the direction. See
            // `publish::LOOPBACK_SUFFIX`.
            let loopback = publish::loopback_of(&binding.endpoint);
            let id = loopback.unwrap_or(binding.endpoint.as_str());

            // An output of the desk is played into a render endpoint, and an
            // input of it is fed by a capture one — or by a render one that is
            // being listened to rather than played into.
            let flow = match (binding.direction, loopback.is_some()) {
                (api::Direction::Input, false) => Flow::Capture,
                (api::Direction::Output, _) | (api::Direction::Input, true) => Flow::Render,
            };

            let Ok(endpoint) = self.devices.by_id(id, flow) else {
                tracing::warn!(
                    endpoint = %binding.endpoint,
                    "A strip is patched to an endpoint this machine does not have"
                );
                continue;
            };

            // **What this endpoint is asked for: its own answer where somebody
            // has given it one, and the desk's otherwise.** Its own is the
            // point of the setting — a microphone that will not go below 480
            // and an interface that will take 144 are the ordinary shape of a
            // laptop, and asking them both for one number leaves one of them
            // rounding — and the desk's is what every device without an answer
            // of its own goes on getting, which is what livemix did throughout.
            let ask = Ask::of(&binding.endpoint, &periods, &was, wanted);

            let spared = spare.remove(&(binding.endpoint.clone(), binding.direction));

            // **A device whose own answer moved is one the stream in hand is the
            // wrong size for.** A stream carries the period it was opened at for
            // as long as it is open, so the carried one is dropped — which closes
            // it — and the open below is against the size wanted now. Only this
            // endpoint's: the desk-level move above is what clears the rest.
            let spared = match ask.keep {
                true => spared,
                false => {
                    tracing::debug!(
                        endpoint = %endpoint.name,
                        was = ?was.get(&binding.endpoint),
                        now = ?periods.get(&binding.endpoint),
                        asked = ?ask.period,
                        "This device's own period moved; reopening it"
                    );
                    None
                }
            };

            let asked = ask.period;

            // Carried over where it is already running, and asked for the render
            // rate otherwise so the engine converts rather than livemix having
            // to; see `Stream::open`.
            let carried = match spared {
                Some(carried) => carried,
                None => match Stream::open(&endpoint, Some(rate), asked, loopback.is_some()) {
                    Ok(stream) => Carried::opened(stream),
                    Err(error) => {
                        tracing::warn!(
                            endpoint = %endpoint.name,
                            "Could not open a patched endpoint: {error:#}"
                        );
                        continue;
                    }
                },
            };

            // An input of the desk is fed by a capture endpoint, and an output of
            // the desk feeds a render one — the same inversion `publish` draws.
            let at = match binding.direction {
                api::Direction::Input => endpoints.add_input(binding.endpoint.clone(), carried),
                // Not the clock — that one was added above — so it is resampled
                // into against whatever its own crystal is doing.
                api::Direction::Output => {
                    endpoints.add_output(binding.endpoint.clone(), carried, false)
                }
            };

            open.insert((binding.endpoint.clone(), binding.direction), at);
        }

        // **One transport port per binding**, rather than one per endpoint
        // channel. That is what lets two strips share an endpoint channel: they
        // get a port each, and the mixer goes on resolving one port to one strip
        // channel — which is what it does on PipeWire, where each strip channel
        // has a graph port of its own. See `Endpoints::bind`.
        let mut bound = Vec::with_capacity(bindings.len());

        for binding in bindings {
            let Some(&at) = open.get(&(binding.endpoint.clone(), binding.direction)) else {
                continue;
            };

            let Some(index) = endpoints.bind(binding.direction, at, binding.endpoint_channel)
            else {
                tracing::warn!(
                    endpoint = %binding.endpoint,
                    channel = binding.endpoint_channel,
                    "A strip is patched to a channel this endpoint has not got"
                );

                continue;
            };

            bound.push((binding, index));
        }

        tracing::trace!(
            rate,
            duration = endpoints.duration(),
            bound = bound.len(),
            "Endpoints opened for what the desk is patched to"
        );

        if bound.is_empty() {
            // **Said plainly, because the alternative is a desk that looks alive
            // and is not.** Faders move, meters sit at zero, and this is the one
            // line that explains why.
            tracing::warn!(
                "No strip is patched to an endpoint, so every cycle is silence. \
                 Open the Graph window and wire one up."
            );
        }

        Ok((endpoints, bound))
    }
}

/// The audio thread's own scheduling, kept in step with the stored setting.
///
/// **Only this thread can ask.** MMCSS registers whoever calls it and reverts on
/// whoever holds the handle, so neither half can be done to a thread from
/// somewhere else — which is why `realtime::promote`, a thing the control plane
/// does *to* a thread by id, is the wrong shape here. Worse than wrong:
/// `SetThreadPriority` on a thread MMCSS is managing overrides the band MMCSS
/// assigned, which is a way to hold the whole registration and get less out of it
/// than it was worth.
///
/// So the two sides split along what each actually knows. The control plane
/// resolves the *setting* — only it knows how the process was launched, which is
/// what an unset value defers to — and publishes it as `realtime_wanted`
/// (`realtime::SELF_MANAGED` is what tells it to stop there). This follows that
/// answer and reports what came of it.
///
/// It used to do neither: the join was unconditional and held for the whole run,
/// so a mixer started `--no-realtime`, or with the switch turned off in front of
/// somebody, went on running as `Pro Audio` regardless. The switch said one thing
/// and the scheduler did another.
struct Scheduling {
    /// The registration, where one is held. **Dropping it reverts**, on this
    /// thread, which is the whole reason it is a guard.
    joined: Option<realtime::ProAudio>,
    /// What was last acted on, so an ordinary tick is one comparison and the log
    /// says something only when the answer moves.
    applied: Option<bool>,
}

impl Scheduling {
    const fn new() -> Self {
        Self {
            joined: None,
            applied: None,
        }
    }

    /// Join or revert so that the registration matches what is wanted, and
    /// publish what was actually granted.
    fn sync(&mut self, client: &SharedClient) {
        let wanted = client.shared().graph_clock().realtime_wanted;

        if self.applied == Some(wanted) {
            return;
        }

        self.applied = Some(wanted);

        let report = if wanted {
            self.joined = realtime::ProAudio::join();

            match self.joined.is_some() {
                true => {
                    tracing::info!("Audio thread is running as MMCSS Pro Audio");
                    api::Realtime::ProAudio
                }
                // Refused, which is an outcome rather than an error — the same
                // trade the rest of the `realtime` crate makes. Warned about
                // because it is the one state nobody can do anything about from
                // inside livemix.
                false => {
                    tracing::warn!(
                        "Audio thread could not be registered with MMCSS and is running at \
                         ordinary priority; cycles may be late under load. Run with \
                         RUST_LOG=debug to see what refused it"
                    );

                    api::Realtime::Denied
                }
            }
        } else {
            // Reverted here, on the thread that joined it.
            self.joined = None;
            tracing::info!("Audio thread is running at ordinary priority");
            api::Realtime::Normal
        };

        client
            .shared()
            .update_graph_clock(|clock| clock.realtime = report);
    }
}

/// Say what this machine's clock is, in the terms the settings page reads.
///
/// **The same six readings PipeWire publishes about the graph, answered about
/// one device.** There is no graph here for them to be anything else's: the
/// render endpoint owns the clock, every other stream is opened against it, and
/// what it will accept is the whole of what a wanted quantum can be answered
/// with. Left entirely unset before this, so the page showed nothing where it
/// shows numbers on Linux.
///
/// A machine older than [`IAudioClient3`](com::IAudioClient3) has no periods to
/// report and cannot be told one either, which is the same answer to both
/// questions and why `writable` is read off the same value.
fn publish_clock(
    client: &SharedClient,
    rate: u32,
    chosen: Option<u32>,
    periods: Option<stream::Periods>,
    device: Option<api::ClockDevice>,
) {
    tracing::debug!(rate, ?chosen, ?periods, ?device, "Endpoint clock");

    let reading = Reading::of(rate, chosen, periods, device);

    client.shared().update_graph_clock(|clock| {
        clock.device = reading.device;
        clock.format = reading.format;
        clock.writable = reading.writable;
        clock.settings = reading.settings;
    });
}

/// Hold a cycle length inside what the mixer is actually provisioned for.
///
/// **The one bound that is not about a device.** `MAX_BLOCK_FRAMES` is how much
/// realtime buffer every strip on the control plane has, and a cycle past it is
/// one the mixer would write off the end of its own arrays — so it is a hard
/// ceiling rather than a preference. A stored size is already held to it by
/// `GraphConfig`; a *device's* period is not held to anything livemix decided,
/// which is what this is for.
///
/// The floor is [`GraphConfig::MIN_QUANTUM`] for the reason it is the floor
/// there: below it the cycle is shorter than the wakeup jitter of a
/// general-purpose kernel, and the only thing that grows is the xrun count.
fn clamp_cycle(frames: u32) -> usize {
    frames.clamp(api::GraphConfig::MIN_QUANTUM, api::GraphConfig::MAX_QUANTUM) as usize
}

/// What one endpoint is opened at, and whether the stream already open on it is
/// still the right size.
///
/// **Two answers to one question, which is why they are worked out together.**
/// A stream carries the period it was opened at for as long as it is open, so
/// "what should this be" and "is what I am holding still that" are the same
/// comparison read twice — and getting them out of step is a device that is
/// asked for one size and left running at another, with nothing anywhere saying
/// so.
struct Ask {
    /// What to open at, or `None` for livemix picking; see
    /// [`stream::LOW_LATENCY_MS`].
    period: Option<u32>,
    /// Whether a stream already open on this endpoint may be carried over.
    keep: bool,
}

impl Ask {
    /// What `device` is asked for, given what is stored for it now (`periods`),
    /// what was stored when the open streams were opened (`was`), and what the
    /// desk is asking of everything without an answer of its own (`desk`).
    fn of(
        device: &str,
        periods: &api::DevicePeriods,
        was: &api::DevicePeriods,
        desk: Option<u32>,
    ) -> Self {
        let own = periods.get(device);

        Self {
            // **Its own answer where somebody has given it one, and the desk's
            // otherwise.** Its own is the point of the setting — a microphone
            // that will not go below 480 beside an interface that will take 144
            // is the ordinary shape of a laptop, and asking them both for one
            // number leaves one of them rounding. The desk's is what every
            // device without an answer of its own goes on getting, which is what
            // livemix did throughout.
            period: own.or(desk),

            // **Only this device's own answer, and not the desk's.** A desk-level
            // move invalidates every open stream at once and is dealt with where
            // it is read, by clearing the lot; if it were also read here, a
            // device carrying an override would be reopened for a change that
            // cannot reach it — its own answer is what it is opened at either
            // way.
            keep: own == was.get(device),
        }
    }
}

/// The four fields of [`GraphClock`](crate::shared::GraphClock) this backend
/// owns, worked out apart from the state they are written into.
///
/// Split off so the rule that ties them together can be checked without a desk:
/// **they are one device's answers and they arrive and leave together.** The
/// clock is taken off a single endpoint, so with no endpoint there is nothing
/// for any of them to describe, and a page still holding the last device's
/// numbers would be reporting hardware that has left the machine.
///
/// The realtime and backend fields beside them are deliberately not here. They
/// are written by the control plane and by the audio thread's own scheduling,
/// which is why `publish_clock` assigns rather than replaces.
struct Reading {
    device: Option<api::ClockDevice>,
    format: Option<&'static str>,
    writable: bool,
    settings: ClockSettings,
}

impl Reading {
    /// What to say about a clock taken off `device`, or about none.
    ///
    /// A machine older than [`IAudioClient3`](com::IAudioClient3) has no periods
    /// to report and cannot be told one either, which is the same answer to both
    /// questions and why `writable` is read off the same value.
    fn of(
        rate: u32,
        chosen: Option<u32>,
        periods: Option<stream::Periods>,
        device: Option<api::ClockDevice>,
    ) -> Self {
        // Whether there is a device at all, which is what every reading below
        // hangs on. Read before the name is moved into place.
        let open = device.is_some();

        Self {
            // **Which device every other reading came from**, which is a
            // question this backend has an answer to and a graph does not: the
            // clock is one endpoint's, picked without anybody being asked, and
            // until it was said out loud the page reported a block size and a
            // range with nothing naming what they belonged to.
            device,

            // **Not a guess wherever there is a stream at all.** Shared mode
            // *is* 32-bit float: the engine mixes in it and converts at the
            // edges, and a stream that negotiated anything else was refused back
            // in `read_layout`.
            format: open.then_some("F32"),

            writable: periods.is_some(),

            settings: ClockSettings {
                // The endpoint's own rate, so it goes with the endpoint. A desk
                // with nowhere to play still runs cycles at `FALLBACK_RATE`, but
                // that is livemix's number rather than a device's, and this row
                // is drawn as one device's default.
                rate: open.then_some(rate),
                // Nothing forces a rate here. livemix asks the engine to convert
                // to the render endpoint's rate and the engine obliges, which is
                // a conversion rather than the machine being pinned.
                force_rate: None,
                quantum: periods.map(|p| p.default),
                // **What livemix actually opened the endpoints at**, and `None`
                // where it took whatever they wanted — which is what "forced"
                // means on a backend that owns its own streams rather than
                // sharing a graph with everybody else. Not the size that was
                // *asked* for: a request the endpoint would not take falls back
                // to its own period, and reporting the ask there would be
                // reporting something that is not happening.
                force_quantum: chosen,
                min_quantum: periods.map(|p| p.min),
                max_quantum: periods.map(|p| p.max),
                // The largest it will run at all, which for one endpoint is the
                // same number as the ceiling a request is clamped to.
                quantum_limit: periods.map(|p| p.max),
                // **What a graph has no answer for.** It is what makes a request
                // for a power of two come back as something else, so it is the
                // whole of why a size in force can differ from the one asked
                // for.
                fundamental: periods.map(stream::Periods::fundamental),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stream::Periods;
    use super::{Ask, FALLBACK_RATE, Reading, clamp_cycle};

    /// **The cycle is held to what the mixer is provisioned for, wherever it
    /// came from.** A stored size is already held there by `GraphConfig`; a
    /// device's own period, which is what `Auto` runs the desk at, is held to
    /// nothing livemix decided — and a cycle past `MAX_BLOCK_FRAMES` is one the
    /// mixer writes off the end of its own arrays.
    #[test]
    fn a_cycle_is_held_to_what_the_mixer_is_provisioned_for() {
        let (min, max) = (
            api::GraphConfig::MIN_QUANTUM as usize,
            api::GraphConfig::MAX_QUANTUM as usize,
        );

        assert_eq!(clamp_cycle(1), min);
        assert_eq!(clamp_cycle(u32::MAX), max);

        // And an ordinary size is passed through, which is every real one.
        for frames in [48, 128, 144, 240, 480, 1024, 4096] {
            assert_eq!(clamp_cycle(frames), frames as usize);
        }

        // The ceiling is the buffer the control plane actually has; `lib.rs`
        // asserts the two are one number, and this is the other end of it.
        assert_eq!(max, crate::MAX_BLOCK_FRAMES);
    }

    /// A stored map, as the configuration row holds it.
    fn periods(entries: impl IntoIterator<Item = (&'static str, u32)>) -> api::DevicePeriods {
        let mut periods = api::DevicePeriods::default();

        for (device, period) in entries {
            periods.set(device, Some(period));
        }

        periods
    }

    /// **A device nobody has said anything about is asked for the desk's size**,
    /// which is what livemix did for every device before any of this and is
    /// still what all but a handful of them get.
    #[test]
    fn a_device_with_no_answer_of_its_own_takes_the_desks() {
        let none = api::DevicePeriods::default();

        let ask = Ask::of("mic", &none, &none, Some(480));
        assert_eq!(ask.period, Some(480));
        assert!(ask.keep);

        // And where the desk has no opinion either, neither has livemix: the
        // endpoint is left to `LOW_LATENCY_MS` exactly as it was.
        assert_eq!(Ask::of("mic", &none, &none, None).period, None);
    }

    /// **Its own answer beats the desk's, which is the whole of the setting.**
    /// An interface that will take 144 beside a microphone that will not go
    /// below 480 is the ordinary shape of a laptop, and one number for both
    /// leaves one of them rounding.
    #[test]
    fn a_device_with_an_answer_of_its_own_is_asked_for_it() {
        let stored = periods([("mic", 480)]);

        assert_eq!(
            Ask::of("mic", &stored, &stored, Some(144)).period,
            Some(480)
        );

        // And it reaches no further than the device it names.
        assert_eq!(
            Ask::of("interface", &stored, &stored, Some(144)).period,
            Some(144)
        );
    }

    /// **An answer that has not moved keeps the stream it has.** Reopening is
    /// taking a device away from whatever else is sharing it and giving it back,
    /// so it has to be something a change actually asked for — and a write about
    /// one device arrives as a change to the whole map.
    #[test]
    fn only_the_device_whose_answer_moved_is_reopened() {
        let was = periods([("mic", 480), ("interface", 144)]);
        let now = periods([("mic", 256), ("interface", 144)]);

        let moved = Ask::of("mic", &now, &was, Some(1024));
        assert_eq!(moved.period, Some(256));
        assert!(
            !moved.keep,
            "the device whose answer moved was not reopened"
        );

        let still = Ask::of("interface", &now, &was, Some(1024));
        assert_eq!(still.period, Some(144));
        assert!(still.keep, "a device nobody touched was reopened anyway");

        // Including one that was never in either map, which is every other
        // device on the machine.
        assert!(Ask::of("speakers", &now, &was, Some(1024)).keep);
    }

    /// **Taking an answer back is a move like any other.** It puts the device on
    /// the desk's size, and that is a different size from the one it is running
    /// at — so the stream in hand is as wrong as it would be for a change.
    #[test]
    fn taking_an_answer_back_reopens_the_device() {
        let was = periods([("mic", 480)]);
        let now = api::DevicePeriods::default();

        let ask = Ask::of("mic", &now, &was, Some(144));

        assert_eq!(ask.period, Some(144));
        assert!(!ask.keep);
    }

    /// **The desk's own size is not read here**, and that is deliberate: a
    /// desk-level move invalidates every open stream at once and is answered
    /// where it is read, by clearing the lot. Read here as well, a device
    /// carrying an answer of its own would be reopened for a change that cannot
    /// reach what it is opened at.
    #[test]
    fn the_desks_size_moving_does_not_reopen_a_device_that_has_its_own() {
        let stored = periods([("mic", 480)]);

        for desk in [None, Some(144), Some(4096)] {
            let ask = Ask::of("mic", &stored, &stored, desk);

            assert_eq!(ask.period, Some(480), "the desk moved what it cannot reach");
            assert!(ask.keep);
        }
    }

    /// A device as the enumerator would have answered with it: the stable
    /// string Windows knows it by, and what a person calls it.
    fn device(id: &str, name: &str) -> Option<api::ClockDevice> {
        Some(api::ClockDevice {
            id: id.to_owned(),
            name: name.to_owned(),
        })
    }

    /// **A clock taken off a device says which one, and so do its numbers.**
    /// The readings on the settings page are one endpoint's — its default, its
    /// range, what it counts in — and a page that listed them without naming it
    /// was reporting a machine's numbers when they were a device's.
    #[test]
    fn a_clock_off_a_device_names_it() {
        let periods = Periods::new(480, 480, 480, 1440).expect("a device that answered");

        let reading = Reading::of(
            48_000,
            Some(480),
            Some(periods),
            device("{0.0.0.00000000}.{abcd}", "Speakers"),
        );

        // **Both names, because they are read two ways.** The page prints the
        // friendly one; the patchbay has to recognise the row whose period is
        // already the desk's block size, and recognising is by identifier.
        let named = reading.device.as_ref().expect("a device");
        assert_eq!(named.id, "{0.0.0.00000000}.{abcd}");
        assert_eq!(named.name, "Speakers");

        assert_eq!(reading.format, Some("F32"));
        assert!(reading.writable);

        assert_eq!(reading.settings.rate, Some(48_000));
        assert_eq!(reading.settings.quantum, Some(480));
        assert_eq!(reading.settings.force_quantum, Some(480));
        assert_eq!(reading.settings.min_quantum, Some(480));
        assert_eq!(reading.settings.max_quantum, Some(1440));
        assert_eq!(reading.settings.fundamental, Some(480));
    }

    /// **With no device, every reading goes with it.** A desk whose last
    /// playback device was unplugged still runs cycles — at `FALLBACK_RATE`,
    /// on a clock of livemix's own — and if any of these survived that, the
    /// page would go on describing hardware that has left the machine. Which is
    /// worse than saying nothing, because there is no way to tell it from a
    /// device that is still there.
    #[test]
    fn no_device_leaves_nothing_of_the_last_one() {
        let reading = Reading::of(FALLBACK_RATE, None, None, None);

        assert_eq!(reading.device, None);
        assert_eq!(reading.format, None);
        assert!(!reading.writable);

        // The rate especially: the desk really is running at it, but it is
        // livemix's answer rather than a device's, and this row is drawn as a
        // device's default.
        assert_eq!(reading.settings.rate, None);
        assert_eq!(reading.settings.quantum, None);
        assert_eq!(reading.settings.force_quantum, None);
        assert_eq!(reading.settings.min_quantum, None);
        assert_eq!(reading.settings.max_quantum, None);
        assert_eq!(reading.settings.fundamental, None);
    }

    /// **A machine too old to be asked is a device that cannot be told, either.**
    /// No `IAudioClient3` means no periods to report, and the same absence is
    /// what makes the buffer size unsettable — so the device is still named and
    /// still has a rate, and everything that would have come from a period is
    /// unset.
    #[test]
    fn a_device_that_reported_no_periods_is_still_a_device() {
        let reading = Reading::of(
            44_100,
            None,
            None,
            device("{0.0.1.00000000}.{ef01}", "Line In"),
        );

        assert_eq!(
            reading.device.as_ref().map(|d| d.name.as_str()),
            Some("Line In")
        );
        assert_eq!(reading.settings.rate, Some(44_100));
        assert!(!reading.writable);

        assert_eq!(reading.settings.quantum, None);
        assert_eq!(reading.settings.fundamental, None);
    }
}
