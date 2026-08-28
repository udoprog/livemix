//! The mixer over WASAPI.
//!
//! COM plumbing, endpoint enumeration, event-driven shared-mode streams, a
//! [`Transport`](crate::mixer::Transport) over their buffers, a wait that drives
//! [`Processor::process`] from the device's own clock, and a control plane that
//! binds a strip to an endpoint through the same patchbay rules the PipeWire
//! backend uses; see `super::control`.
//!
//! # How this differs from the PipeWire backend
//!
//! Under PipeWire livemix is a node in a graph: it publishes a port per strip,
//! anything may link to it, and the daemon owns the clock. WASAPI has none of
//! that — there are endpoints, and a process either opens one or does not.
//! `super::publish` puts every endpoint into the graph model in the vocabulary
//! the rules are written in, so a rule matches an endpoint the way it matches a
//! PipeWire node, and `super::control` opens what it matched.
//!
//! The other direction — something on the machine sending audio *to* livemix by
//! name — has three possible answers, of which the first is in:
//!
//! - Loopback capture (`AUDCLNT_STREAMFLAGS_LOOPBACK`) takes what is played to an
//!   endpoint. Done: every render endpoint is published a second time as a source
//!   (`api::graph::LOOPBACK_SUFFIX`). It does not separate one application from
//!   another.
//! - Per-application capture does separate them, at the cost of a newer API and
//!   an asynchronous activation path. Additive rather than a replacement.
//! - A virtual device would let applications send by name, and needs a driver.
//!
//! The binding each produces is what `super::control` already reconciles.
//!
//! # The wait
//!
//! One `WaitForMultipleObjects` over three kinds of handle: the shutdown
//! doorbell, the notify doorbell, and one event per open stream. The doorbells
//! are manual-reset and cleared by [`Wake::take`]; the stream events are
//! auto-reset and consumed by the wait. That is why [`crate::wake`] is a platform
//! type rather than a channel. Which handle fired is deliberately not asked: a
//! wake means something moved, and pumping the endpoints unconditionally costs
//! two cheap calls and removes a class of bug where a second stream signalled
//! while the first was being reported.

mod com;
mod control;
mod device;
mod notify;
mod opener;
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
use self::device::{Devices, Endpoint, Flow};
use self::opener::{Key, Opener, Request, Response};
use self::stream::{Rate, Stream};
use self::transport::{Carried, Endpoints};

/// How many handles one wait may cover, which the kernel fixes at 64.
const MAXIMUM_WAIT: usize = 64;

/// What to run at when there is no render endpoint to take a clock from.
const FALLBACK_RATE: u32 = 48_000;
const FALLBACK_DURATION: usize = 480;

/// The mixer as a WASAPI client.
pub(crate) struct AudioBackend<'a> {
    #[expect(dead_code, reason = "held for its lifetime, not read")]
    apartment: Apartment,
    devices: Devices,
    publisher: publish::Publisher,
    inner: Processor,
    shutdown: &'a Wake,
    notify: &'a Wake,
    client: &'a SharedClient,
    against: Against,
    opener: Opener,
    describing: bool,
    describe_repatch: bool,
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
        // Before anything else and on this thread: an apartment belongs to the
        // thread that entered it. Multithreaded, which is what a thread with no
        // message pump can honestly claim.
        let apartment = Apartment::enter(Threading::Multi)?;
        let devices = Devices::new()?;

        // Into the patchbay, in the same vocabulary the PipeWire graph uses, so
        // the linking logic above this does not have to know which one it is
        // looking at. See `publish`. Asked here, on this thread, because this
        // runs before the thread has its scheduling policy and before there is
        // a cycle to be late for — every later ask is the opener's.
        let described = Stream::describe_all(&devices).context("describing the endpoints")?;

        let mut publisher = publish::Publisher::default();
        publisher.publish(client, &described);

        let opener = Opener::new(notify.handle())?;

        Ok(Self {
            apartment,
            devices,
            publisher,
            inner: Processor::new(),
            shutdown,
            notify,
            client,
            opener,
            describing: false,
            describe_repatch: false,
            // Nothing has been opened, so nothing has been opened against
            // anything.
            against: Against::default(),
            icon,
        })
    }

    /// Run the audio backend, returning when it is asked to shut down.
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

        // Asked for the desk before it is drained, or there is no desk: a client
        // hears about changes from the moment it exists, and everything stored was
        // already true. Without this every rule is about a strip nothing has heard
        // of. The PipeWire backend asks when its node binds, which is the same
        // moment for it.
        self.client.initialize();

        // Drained once before the first open, so what gets opened for is the desk
        // as it actually stands rather than an empty one.
        control.update(self.client, &mut self.inner)?;

        // Carried from one patching pass to the next, so an endpoint the desk
        // still asks for keeps the stream it already had. See
        // [`Endpoints::into_carried`].
        let mut running: Option<Endpoints> = None;

        // Streams the opener has opened ahead of a repatch, for `bind` to take
        // rather than open; and which of them are still being waited for. See
        // [`AudioBackend::plan`].
        let mut prepared: HashMap<Key, Prepared> = HashMap::new();
        let mut pending: Option<HashSet<Key>> = None;
        let mut responses: Vec<Response> = Vec::new();

        'patching: loop {
            let (mut endpoints, bound) = self.bind(&control, running.take(), &mut prepared)?;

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

            // A device that went away between being opened and being started
            // is retired exactly as one that goes away mid-stream, and for the
            // same reason: it is one endpoint's answer, not the desk's. Asked
            // now rather than after a wait, because a lost clock endpoint is
            // one that will never signal the wait it is built into.
            if endpoints.retired() {
                tracing::debug!("An endpoint went away while being started; opening what is left");
                running = Some(endpoints);
                continue 'patching;
            }

            loop {
                // A block, where nothing here is going to signal: a desk with no
                // endpoint handles has only the wall clock. See
                // [`Endpoints::timeout`].
                //
                // SAFETY: Every handle is owned by something that outlives this
                // loop — the two doorbells by the caller, the stream events by
                // `endpoints`.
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
                // callback does nothing but mark and ring; asking every endpoint
                // what it is now is a round of activations and is the opener's,
                // and publishing the answer allocates and takes locks and
                // happens here when it arrives.
                let change = changed.take();

                if change.any() {
                    tracing::debug!(?change, "Audio devices changed");
                    repatch |= self.describe(change.endpoints);
                }

                // What the opener has finished since the last wake: a stream
                // opened ahead of a repatch, or the machine described. Both
                // ring the notify doorbell, so this is reached on the wake they
                // caused.
                let alive = self.opener.take(&mut responses);

                for response in responses.drain(..) {
                    match response {
                        Response::Opened {
                            key,
                            rate,
                            period,
                            stream,
                        } => {
                            if let Some(awaiting) = &mut pending {
                                awaiting.remove(&key);
                            }

                            // Kept whether it opened or not, so `bind` neither
                            // opens it again nor warns twice.
                            prepared.insert(
                                key,
                                Prepared {
                                    rate,
                                    period,
                                    stream,
                                },
                            );
                        }
                        Response::Described(Ok(described)) => {
                            self.describing = false;
                            let moved = self.publisher.publish(self.client, &described);

                            // A device arriving is a rule that may now match
                            // something, and one leaving is a binding that has
                            // to come down; a property that changed is neither
                            // unless the patchbay shows something a rule could
                            // see has moved.
                            repatch |= moved || std::mem::take(&mut self.describe_repatch);
                        }
                        Response::Described(Err(error)) => {
                            self.describing = false;
                            self.describe_repatch = false;

                            // Reported, not fatal: the patchbay being briefly
                            // out of date is worth less than the cycle that is
                            // still running.
                            tracing::warn!("Could not describe the endpoints: {error:#}");
                        }
                    }
                }

                // **`repatch` is the whole question, and the control plane is
                // only one of the two ways it becomes true.** It used to have to
                // agree — and a device arriving is exactly the case where it has
                // nothing to say, since nothing about the desk changed, only what
                // is out there for its rules to match. So plugging in an
                // interface a rule names did nothing until something unrelated
                // happened to dirty the desk.
                //
                // **The set is rebuilt; the devices are not.** Indices are
                // positional, so every binding is worked out from scratch — but
                // a stream the desk still asks for is handed straight back, and
                // only the FIFO in front of it is new. Relinking one strip used
                // to stop and start every endpoint, which was a gap in the
                // audio of strips nobody had touched.
                //
                // **And what does have to be opened is opened first, elsewhere,
                // while this set goes on running.** Opening a device is tens of
                // milliseconds of activations and RPCs; done here, between two
                // waits, the carried streams were served by nobody meanwhile and
                // ran dry — the very gap carrying them exists to avoid. So where
                // the clock is one of the carried streams, the plan is worked out
                // now, the opens are handed to the opener, and the rebuild waits
                // for them with the desk still running. Where it is not, the
                // rate everything else is opened at is not known until the clock
                // has opened, and the rebuild is done here as it always was.
                if repatch && pending.is_none() {
                    match self.plan(&control, &endpoints) {
                        Some(requests) if !requests.is_empty() => {
                            tracing::debug!(
                                opening = requests.len(),
                                "Patching changed; opening what the desk now asks for ahead"
                            );

                            let mut awaiting = HashSet::new();

                            for (key, request) in requests {
                                if let Err(error) = self.opener.ask(request) {
                                    // The opener has gone, and nothing it was
                                    // sent is coming back. Opened here instead.
                                    tracing::warn!("{error:#}; opening on the audio thread");
                                    running = Some(endpoints);
                                    continue 'patching;
                                }

                                awaiting.insert(key);
                            }

                            pending = Some(awaiting);
                        }
                        _ => {
                            tracing::debug!("Patching changed; opening what the desk now asks for");
                            running = Some(endpoints);
                            continue 'patching;
                        }
                    }
                }

                // A helper that has gone answers nothing it was sent, so what
                // was being waited for is not coming; the rebuild opens it here
                // instead, as it would have before there was a helper.
                if !alive && pending.is_some() {
                    tracing::warn!(
                        "The thread that opens endpoints has gone; opening on the audio thread"
                    );
                    pending = Some(HashSet::new());
                }

                // A repatch that arrived while one was being prepared is
                // answered by the rebuild that follows it, which reads the desk
                // as it stands then; whatever was prepared and is no longer
                // wanted is dropped by it, which closes it.
                if pending.as_ref().is_some_and(HashSet::is_empty) {
                    tracing::debug!("What the desk asked for has been opened; rebuilding the set");
                    pending = None;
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

                // **Once a second, on the timings' own tick**, and read before
                // the line below consumes the flag. Polled rather than woken
                // because a doorbell would be one more thing that has to be
                // rung from every place the setting can move, and a second is
                // far quicker than anybody can read the reading it changes.
                //
                // Everything in here is what the DSP panel and the tray read,
                // published from here for the same reason the rate is: it is a
                // window the cycle filled, and this is the first moment after
                // it that is allowed to lock — or to allocate, or to write a
                // line to the log. The endpoints' troubles used to be folded
                // and reported on *every wake*, and the report was a `warn!`
                // whenever any counter had moved, which on a device that is
                // chronically behind is every cycle: a format of eight numbers
                // and a write to the log, hundreds of times a second, on the
                // audio thread, in exactly the situation where it was already
                // late.
                if self.inner.publish_timings {
                    scheduling.sync(self.client);

                    // What the endpoints have been through since the last
                    // tick, folded into the window the cycles filled so that
                    // what is published includes what the FIFOs in front of
                    // them had to do to keep up. Each endpoint answers with what
                    // climbed since it was last asked and says so in the log if
                    // it is anything, which is what makes this safe to do
                    // however often and across however many repatches; see
                    // `Endpoints::drain_trouble`. The window this lands in is
                    // the fresh one the report cycle just opened, so it is
                    // merged a second from now — the same lag it always had.
                    let drained = endpoints.drain_trouble();

                    // **The two sides go to two readings.** The clock pair is a
                    // *capture* reading — its own words on the panel are "a
                    // capture device's clock" — and a render endpoint's numbers
                    // were being added to it, so half of what it could ever
                    // report named the wrong side of the desk.
                    self.inner.window.drift_dropped += drained.inputs.dropped;
                    self.inner.window.drift_starved += drained.inputs.starved;

                    // And frames the engine overwrote because livemix did not
                    // read them in time. Windows is the only thing that can see
                    // this, and it says so on the packet that follows the gap.
                    // A cycle the device had no block for is *not* added: the
                    // mixer was told through `Delivery::Missed` and has counted
                    // it already.
                    self.inner.window.input_xruns += drained.inputs.discontinuities;

                    // A render FIFO that could not answer the device is an
                    // output xrun in exactly the sense the panel already means:
                    // the device asked for a block and got nothing. One that
                    // filled instead is the mixer having outrun `ready_for`'s
                    // output half, which is the same fault seen from the other
                    // end. `short` is the mixer not keeping the device fed and
                    // `late` is this thread not being scheduled before the
                    // device ran out — the two a render device is actually
                    // caught by, since the drain is never asked for more than
                    // the FIFO holds. All four belong in one counter rather
                    // than in a vocabulary of their own.
                    self.inner.window.output_xruns += drained.outputs.starved;
                    self.inner.window.output_xruns += drained.outputs.dropped;
                    self.inner.window.output_xruns += drained.outputs.short;
                    self.inner.window.output_xruns += drained.outputs.late;

                    // **Which device, which is what the desk-wide counters
                    // above cannot say.** They add every endpoint's troubles
                    // together and report a machine that is glitching; this
                    // says which endpoint could not keep up and whether livemix
                    // was late to it or it to livemix, which are different
                    // faults with different remedies.
                    self.client
                        .shared()
                        .set_device_health(endpoints.device_health());
                }

                shared_control::publish_timings(&mut self.inner, self.client);
            }
        }

        Ok(())
    }

    /// Open every endpoint the desk is currently patched to, and say where each
    /// channel of each one landed.
    fn bind(
        &mut self,
        control: &Control,
        open: Option<Endpoints>,
        prepared: &mut HashMap<Key, Prepared>,
    ) -> Result<(Endpoints, Vec<(Binding, PortIndex)>)> {
        let (nodes, ports) = self.publisher.graph();
        let bindings = control.bindings(self.client, nodes, ports);

        // What the desk asks for now, against what the open streams were
        // opened. Written back only once the set has opened, at the end, so a
        // pass that did not get that far leaves the record describing streams
        // that are actually open. See `Against`.
        let now = Against::wanted(self.client);
        let quantum = now.quantum;

        // **What the clock endpoint is asked to run the engine at.** Not a
        // conversion: `MATCH_FORMAT` moves the shared-mode engine itself, so
        // there is no resampler in front of livemix at all — and it is refused
        // outright (`AUDCLNT_E_ENGINE_FORMAT_LOCKED`) while another application
        // has the engine somewhere else, which is an ordinary answer rather than
        // a fault — and a refusal is answered with the engine's own rate, not
        // with a conversion into the wanted one, which would be a resampler on
        // the main output and a settings page told the rate was in force when
        // it was not. Every *other* endpoint is asked for the rate the clock
        // actually settled at, which is what `rate` below is, so the desk stays
        // one rate whether or not the ask was taken. See `stream::Rate`.
        let wanted_rate = now.rate;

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
        if self.against.moved_for_everything(&now) {
            tracing::debug!(
                was = ?(self.against.quantum, self.against.rate),
                now = ?(now.quantum, now.rate),
                "The wanted clock moved; reopening everything"
            );

            spare.clear();
        }

        // Every endpoint that has been tried, which is not the same set as the
        // ones that opened: one that failed to open must not be tried again by
        // the next binding naming it.
        let mut opened = HashSet::new();

        // The render endpoint owns the clock, so one has to be picked before
        // anything can be opened at its rate. Whichever the desk is patched to;
        // with none, the desk runs on the wall clock rather than on a device
        // nobody asked for. See `clock_candidates`.
        //
        // **Tried in turn, and none of them is fatal.** The clock is the one
        // endpoint that matters most and it used to be the only one whose
        // refusal ended the audio thread — a game holding the default output in
        // exclusive mode, or a device mixing in something other than float, and
        // livemix restarted eight times into the same answer and gave up with
        // no audio at all. Every other endpoint is warned about and skipped;
        // now so is this one, and the next candidate is asked. With none left
        // the desk runs on the wall clock, exactly as it does on a machine with
        // no playback device.
        let mut clocked = None;

        for endpoint in self.clock_candidates(&bindings) {
            // **Asked exactly as every other endpoint is**, which is the one
            // thing that makes this a per-device setting rather than a
            // per-device setting with a hole in it. The clock endpoint is a
            // device livemix opens, `IAudioClient3` takes a period for it like
            // any other, and its answer being *also* the desk's cycle is a
            // consequence of it being the clock rather than a reason to take
            // the choice away.
            //
            // The alternative, which this was: the desk's size straight in, and
            // a device's own answer silently ignored the moment something was
            // patched out to it — so a size set on an interface disappeared
            // when it became what the desk played through, which is the point
            // at which it mattered most.
            let ask = self.against.ask(&now, &endpoint.id, quantum);

            let spared = spare
                .remove(&(endpoint.id.clone(), api::Direction::Output))
                .filter(|_| ask.keep);

            let carried = match spared {
                Some(carried) => carried,
                // The wanted rate is a preference here and a requirement
                // everywhere else; see `Rate`, and the note on `wanted_rate`.
                None => match Stream::open(
                    &endpoint,
                    wanted_rate.map_or(Rate::Engine, Rate::Prefer),
                    ask.period,
                    false,
                ) {
                    Ok(stream) => Carried::opened(stream),
                    Err(error) => {
                        tracing::warn!(
                            endpoint = %endpoint.name,
                            "Could not open the render endpoint the desk would take its clock from: {error:#}"
                        );

                        opened.insert((endpoint.id.clone(), api::Direction::Output));
                        continue;
                    }
                },
            };

            // What the mixer runs at, which is a setting and not a device's answer:
            // taking this endpoint's period made the block size, the latency and
            // the DSP load follow whichever device happened to be the clock. The
            // two sizes are allowed to disagree — the transport already runs a
            // cycle only when every input holds a whole block. How far ahead of
            // the clock endpoint the mixer may work is answered in `pacing::lead`
            // rather than in cycles. `Auto` still takes this endpoint's own
            // period, that being livemix picking the size.
            let duration = match quantum {
                Some(quantum) => clamp_cycle(quantum),
                None => match carried.stream.period() {
                    Ok(period) => clamp_cycle(period),
                    Err(error) => {
                        tracing::warn!(
                            endpoint = %endpoint.name,
                            "Render endpoint would not say what its period is: {error:#}"
                        );

                        opened.insert((endpoint.id.clone(), api::Direction::Output));
                        continue;
                    }
                },
            };

            clocked = Some((endpoint, carried, duration));
            break;
        }

        let (rate, duration, render) = match clocked {
            // Bound below, where the clock endpoint has answered.
            Some((endpoint, carried, duration)) => {
                let rate = carried.stream.layout().rate;
                publish_desk(self.client, true);
                (rate, duration, Some((endpoint.id.clone(), carried)))
            }
            // No render endpoint the desk is patched to that would open. The
            // desk still runs, for the same reason the null backend does; it
            // simply has nowhere to play. Paced by its capture endpoints where
            // it has any, and by the wall clock otherwise — see
            // `Endpoints::ready`.
            None => {
                publish_desk(self.client, false);
                (FALLBACK_RATE, FALLBACK_DURATION, None)
            }
        };

        // What every other endpoint is asked for, which is the clock's answer rather
        // than the question the clock was asked. `Ask::Low` resolves per endpoint
        // against that endpoint's own fundamental and minimum, so `Auto` would leave
        // two devices at two periods and every FIFO between them filling in lumps
        // that disagree. So `Auto` picks one number once, and each device still fits
        // it to what it can do.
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

        if let Some((id, carried)) = render {
            // The one the clock was taken from, and so the one the cycle is
            // paced by and written to unresampled.
            let at = endpoints.add_output(id.clone(), carried, true);
            opened.insert((id.clone(), api::Direction::Output));
            open.insert((id, api::Direction::Output), at);
        }

        // Every render endpoint the desk plays into, so a loopback of one of
        // them can be refused below.
        let played_into = bindings
            .iter()
            .filter(|b| b.direction == api::Direction::Output)
            .map(|b| b.endpoint.as_str())
            .collect::<HashSet<_>>();

        // Every other endpoint a binding names, opened once however many strips
        // are patched to it.
        for binding in &bindings {
            if !opened.insert((binding.endpoint.clone(), binding.direction)) {
                continue;
            }

            let (id, flow, loopback) = resolve(&binding.endpoint, binding.direction);
            let key = (binding.endpoint.clone(), binding.direction);

            // A loopback of a device the desk plays into is the desk's own output a
            // cycle later, for ever: the stream carries livemix's own contribution,
            // and a strip fed by it would feed it straight back. Refused rather than
            // opened; see the note at the top of `publish`.
            if loopback && played_into.contains(id) {
                tracing::warn!(
                    endpoint = %binding.endpoint,
                    "A strip is patched to the loopback of a device the desk plays into, \
                     which would feed the desk its own output; leaving it unpatched"
                );
                continue;
            }

            // What this endpoint is asked for: its own answer where somebody has
            // given it one, and the desk's otherwise. Its own is the point of the
            // setting, a microphone that will not go below 480 beside an interface
            // that takes 144 being the ordinary shape of a laptop.
            let ask = self.against.ask(&now, &binding.endpoint, wanted);

            let spared = spare.remove(&key);

            // **A device whose own answer moved is one the stream in hand is the
            // wrong size for.** A stream carries the period it was opened at for
            // as long as it is open, so the carried one is dropped — which closes
            // it — and the open below is against the size wanted now. Only this
            // endpoint's: the desk-level move above is what clears the rest.
            let spared = match ask.keep {
                true => spared,
                false => {
                    tracing::debug!(
                        endpoint = %binding.endpoint,
                        was = ?self.against.periods.get(&binding.endpoint),
                        now = ?now.periods.get(&binding.endpoint),
                        asked = ?ask.period,
                        "This device's own period moved; reopening it"
                    );
                    None
                }
            };

            let asked = ask.period;

            // **Opened ahead, where it was.** The opener answered for this key
            // at a rate and a period; taken only where those are still what is
            // wanted, since the desk may have moved while it was being opened.
            // A refusal is kept too, so it is neither tried again nor warned
            // about twice.
            let ahead = match prepared.remove(&key) {
                Some(Prepared {
                    rate: opened_at,
                    period,
                    stream,
                }) if period == asked && opened_at == Rate::Require(rate) => Some(stream),
                _ => None,
            };

            // Carried over where it is already running, and asked for the render
            // rate otherwise so the engine converts rather than livemix having
            // to; see `Stream::open`.
            let carried = match (spared, ahead) {
                (Some(carried), _) => carried,
                (None, Some(Ok(stream))) => Carried::opened(stream),
                (None, Some(Err(error))) => {
                    tracing::warn!(
                        endpoint = %binding.endpoint,
                        "Could not open a patched endpoint: {error:#}"
                    );
                    continue;
                }
                (None, None) => {
                    let Ok(endpoint) = self.devices.by_id(id, flow) else {
                        tracing::warn!(
                            endpoint = %binding.endpoint,
                            "A strip is patched to an endpoint this machine does not have"
                        );
                        continue;
                    };

                    match Stream::open(&endpoint, Rate::Require(rate), asked, loopback) {
                        Ok(stream) => Carried::opened(stream),
                        Err(error) => {
                            tracing::warn!(
                                endpoint = %endpoint.name,
                                "Could not open a patched endpoint: {error:#}"
                            );
                            continue;
                        }
                    }
                }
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
        // has a graph port of its own. See `Endpoints::port_for`.
        let mut bound = Vec::with_capacity(bindings.len());

        for binding in bindings {
            let Some(&at) = open.get(&(binding.endpoint.clone(), binding.direction)) else {
                continue;
            };

            let Some(index) = endpoints.port_for(binding.direction, at, binding.endpoint_channel)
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

        // What each device is actually running, onto its own row. Here rather than in
        // `publish`, which asks every endpoint what it would do; this is what
        // happened when some were opened. An endpoint not named has the reading
        // taken off it; see `Publisher::set_running`.
        self.publisher.set_running(self.client, endpoints.running());

        // Whatever was opened ahead and not taken is for a desk that has moved
        // on; dropping it closes it.
        prepared.clear();

        // Now that the set is what was asked for, this is what it was opened
        // against.
        self.against = now;

        Ok((endpoints, bound))
    }

    /// What a repatch would have to open, worked out ahead of it — where that
    /// can be known without opening anything.
    fn plan(&self, control: &Control, running: &Endpoints) -> Option<Vec<(Key, Request)>> {
        let (nodes, ports) = self.publisher.graph();
        let bindings = control.bindings(self.client, nodes, ports);
        let now = Against::wanted(self.client);

        if self.against.moved_for_everything(&now) {
            return None;
        }

        // The clock as `clock_candidates` would pick it: the system default
        // where it is bound, and the first bound output otherwise.
        let default = self.devices.default(Flow::Render).ok().map(|e| e.id);

        let outputs = bindings
            .iter()
            .filter(|b| b.direction == api::Direction::Output)
            .map(|b| b.endpoint.as_str());

        let clock = outputs
            .clone()
            .find(|id| Some(*id) == default.as_deref())
            .or_else(|| outputs.clone().next())?;

        if !running.has(clock, api::Direction::Output) {
            return None;
        }

        if !self.against.ask(&now, clock, now.quantum).keep {
            return None;
        }

        let rate = running.rate();
        let wanted = now
            .quantum
            .or_else(|| u32::try_from(running.duration()).ok());

        let mut requests = Vec::new();
        let mut seen = HashSet::new();

        for binding in &bindings {
            let key = (binding.endpoint.clone(), binding.direction);

            if !seen.insert(key.clone()) {
                continue;
            }

            if binding.direction == api::Direction::Output && binding.endpoint == clock {
                continue;
            }

            let ask = self.against.ask(&now, &binding.endpoint, wanted);

            if ask.keep && running.has(&binding.endpoint, binding.direction) {
                continue;
            }

            let (id, flow, loopback) = resolve(&binding.endpoint, binding.direction);

            requests.push((
                key.clone(),
                Request::Open {
                    key,
                    id: id.to_owned(),
                    flow,
                    rate: Rate::Require(rate),
                    period: ask.period,
                    loopback,
                },
            ));
        }

        Some(requests)
    }

    /// Ask the machine what it has, off this thread, and answer whether the
    /// patchbay was brought up to date *now* instead.
    fn describe(&mut self, repatch: bool) -> bool {
        self.describe_repatch |= repatch;

        if self.describing {
            return false;
        }

        match self.opener.ask(Request::Describe) {
            Ok(()) => {
                self.describing = true;
                false
            }
            Err(error) => {
                tracing::warn!("{error:#}; describing on the audio thread");

                match Stream::describe_all(&self.devices) {
                    Ok(described) => {
                        let moved = self.publisher.publish(self.client, &described);
                        moved || std::mem::take(&mut self.describe_repatch)
                    }
                    Err(error) => {
                        tracing::warn!("Could not describe the endpoints: {error:#}");
                        std::mem::take(&mut self.describe_repatch)
                    }
                }
            }
        }
    }

    /// Every render endpoint the cycle could take its clock from, best first.
    fn clock_candidates(&self, bindings: &[Binding]) -> Vec<Endpoint> {
        let mut candidates: Vec<Endpoint> = Vec::new();
        let mut seen = HashSet::new();

        for binding in bindings {
            if binding.direction != api::Direction::Output {
                continue;
            }

            if !seen.insert(binding.endpoint.as_str()) {
                continue;
            }

            if let Ok(endpoint) = self.devices.by_id(&binding.endpoint, Flow::Render) {
                candidates.push(endpoint);
            }
        }

        if let Ok(default) = self.devices.default(Flow::Render) {
            if let Some(at) = candidates.iter().position(|e| e.id == default.id) {
                // To the front, with the rest left in the order they came.
                candidates[..=at].rotate_right(1);
            }
        }

        candidates
    }
}

/// The audio thread's own scheduling, kept in step with the stored setting.
struct Scheduling {
    joined: Option<realtime::ProAudio>,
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
        // Without waiting: this is the audio thread, and a reader holding the
        // clock is a reason to ask again next tick rather than to block on it.
        let Some(wanted) = client.shared().realtime_wanted() else {
            return;
        };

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

/// Say what the desk as a whole is running, in the terms the settings page
/// reads.
fn publish_desk(client: &SharedClient, open: bool) {
    tracing::debug!(open, "Desk format");

    client.shared().update_graph_clock(|clock| {
        clock.format = open.then_some("F32");

        // **Nothing here is negotiated with anybody**, so there is nothing to
        // enforce and nothing to write: `writable` asks whether the daemon's
        // settings object is bound, and there is no daemon. Assigned rather than
        // left, so that arriving from PipeWire does not leave the last daemon's
        // answers standing over a desk they are not about.
        clock.writable = false;
        clock.settings = ClockSettings::default();
    });
}

/// A stream the opener opened ahead of a repatch, and what it was asked for.
struct Prepared {
    rate: Rate,
    period: Option<u32>,
    stream: Result<Stream>,
}

/// The endpoint a published name stands for: what the machine is asked for,
/// which way it faces, and whether it is read rather than played into.
fn resolve(name: &str, direction: api::Direction) -> (&str, Flow, bool) {
    let loopback = api::graph::loopback_of(name);
    let id = loopback.unwrap_or(name);

    let flow = match (direction, loopback.is_some()) {
        (api::Direction::Input, false) => Flow::Capture,
        (api::Direction::Output, _) | (api::Direction::Input, true) => Flow::Render,
    };

    (id, flow, loopback.is_some())
}

/// Hold a cycle length inside what the mixer is actually provisioned for.
fn clamp_cycle(frames: u32) -> usize {
    frames.clamp(api::GraphConfig::MIN_QUANTUM, api::GraphConfig::MAX_QUANTUM) as usize
}

/// What the open streams were opened against: the desk's own two settings, and
/// each device's own answer.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Against {
    quantum: Option<u32>,
    rate: Option<u32>,
    periods: api::DevicePeriods,
}

impl Against {
    /// What the desk asks for now.
    fn wanted(client: &SharedClient) -> Self {
        let config = client.shared().graph_config();

        Self {
            quantum: config.quantum,
            rate: config.rate,
            periods: client.shared().device_periods(),
        }
    }

    /// Whether every open stream has to be opened again to reach `now`.
    fn moved_for_everything(&self, now: &Self) -> bool {
        self.quantum != now.quantum || self.rate != now.rate
    }

    /// What `device` is asked for under `now`, and whether a stream opened on it
    /// against this may be kept. See [`Ask::of`].
    fn ask(&self, now: &Self, device: &str, desk: Option<u32>) -> Ask {
        Ask::of(device, &now.periods, &self.periods, desk)
    }
}

/// What one endpoint is opened at, and whether the stream already open on it is
/// still the right size.
struct Ask {
    period: Option<u32>,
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
            // Its own answer where somebody has given it one, and the desk's
            // otherwise: asking a microphone that will not go below 480 and an
            // interface that takes 144 for one number leaves one rounding.
            period: own.or(desk),

            // Only this device's own answer: a desk-level move invalidates every open
            // stream at once and is dealt with by clearing the lot, so reading it
            // here would reopen a device whose override that change cannot reach.
            keep: own == was.get(device),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, clamp_cycle};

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
}
