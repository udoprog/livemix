//! The mixer over WASAPI.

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
        let apartment = Apartment::enter(Threading::Multi)?;
        let devices = Devices::new()?;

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
            against: Against::default(),
            icon,
        })
    }

    /// Run the audio backend, returning when it is asked to shut down.
    pub(crate) fn run(&mut self) -> Result<()> {
        let mut scheduling = Scheduling::new();
        scheduling.sync(self.client);

        let notifications =
            notify::Notifications::register(self.devices.enumerator(), self.notify.handle())
                .context("listening for device changes")?;

        let changed = notifications.changed().clone();

        let mut control = control::Control::default();
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        self.client.initialize(false);

        control.update(self.client, &mut self.inner)?;

        let mut running: Option<Endpoints> = None;

        let mut prepared: HashMap<Key, Prepared> = HashMap::new();
        let mut pending: Option<HashSet<Key>> = None;
        let mut responses: Vec<Response> = Vec::new();

        'patching: loop {
            let (mut endpoints, bound) = self.bind(&control, running.take(), &mut prepared)?;

            control.rebind(&mut self.inner, endpoints.rate(), &bound);

            shared_control::publish_carries(&mut self.inner, self.client);

            let mut handles = vec![self.shutdown.handle(), self.notify.handle()];
            handles.extend(endpoints.events());

            anyhow::ensure!(
                handles.len() <= MAXIMUM_WAIT,
                "a wait covers at most {MAXIMUM_WAIT} handles, and this one wants {}",
                handles.len()
            );

            endpoints.start().context("starting the endpoints")?;

            if endpoints.retired() {
                tracing::debug!("An endpoint went away while being started; opening what is left");
                running = Some(endpoints);
                continue 'patching;
            }

            loop {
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

                let change = changed.take();

                if change.any() {
                    tracing::debug!(?change, "Audio devices changed");
                    repatch |= self.describe(change.endpoints);
                }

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

                            repatch |= moved || std::mem::take(&mut self.describe_repatch);
                        }
                        Response::Described(Err(error)) => {
                            self.describing = false;
                            self.describe_repatch = false;

                            tracing::warn!("Could not describe the endpoints: {error:#}");
                        }
                    }
                }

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

                if !alive && pending.is_some() {
                    tracing::warn!(
                        "The thread that opens endpoints has gone; opening on the audio thread"
                    );
                    pending = Some(HashSet::new());
                }

                if pending.as_ref().is_some_and(HashSet::is_empty) {
                    tracing::debug!("What the desk asked for has been opened; rebuilding the set");
                    pending = None;
                    running = Some(endpoints);
                    continue 'patching;
                }

                endpoints.pump_in().context("reading the endpoints")?;

                while endpoints.ready() {
                    alloc.reset();

                    self.inner
                        .process(&alloc, &mut endpoints)
                        .context("processing a cycle")?;
                }

                endpoints.pump_out().context("writing the endpoints")?;

                if endpoints.retired() {
                    tracing::debug!("An endpoint went away; opening what is left");
                    running = Some(endpoints);
                    continue 'patching;
                }

                self.client.shared().set_graph_rate(self.inner.graph_rate);
                self.client
                    .shared()
                    .set_graph_quantum(self.inner.duration as u32);

                if self.inner.publish_timings {
                    scheduling.sync(self.client);

                    let drained = endpoints.drain_trouble();

                    self.inner.window.drift_dropped += drained.inputs.dropped;
                    self.inner.window.drift_starved += drained.inputs.starved;

                    self.inner.window.input_xruns += drained.inputs.discontinuities;

                    self.inner.window.output_xruns += drained.outputs.starved;
                    self.inner.window.output_xruns += drained.outputs.dropped;
                    self.inner.window.output_xruns += drained.outputs.short;
                    self.inner.window.output_xruns += drained.outputs.late;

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

        let now = Against::wanted(self.client);
        let quantum = now.quantum;

        let wanted_rate = now.rate;

        let clock = open.as_ref().map(|e| (e.rate(), e.duration()));
        let mut spare = open.map(Endpoints::into_carried).unwrap_or_default();

        if self.against.moved_for_everything(&now) {
            tracing::debug!(
                was = ?(self.against.quantum, self.against.rate),
                now = ?(now.quantum, now.rate),
                "The wanted clock moved; reopening everything"
            );

            spare.clear();
        }

        let mut opened = HashSet::new();

        let mut clocked = None;

        for endpoint in self.clock_candidates(&bindings) {
            let ask = self.against.ask(&now, &endpoint.id, quantum);

            let spared = spare
                .remove(&(endpoint.id.clone(), api::Direction::Output))
                .filter(|_| ask.keep);

            let carried = match spared {
                Some(carried) => carried,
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
            Some((endpoint, carried, duration)) => {
                let rate = carried.stream.layout().rate;
                publish_desk(self.client, true);
                (rate, duration, Some((endpoint.id.clone(), carried)))
            }
            None => {
                publish_desk(self.client, false);
                (FALLBACK_RATE, FALLBACK_DURATION, None)
            }
        };

        let wanted = quantum.or_else(|| u32::try_from(duration).ok());

        if clock.is_some_and(|clock| clock != (rate, duration)) {
            tracing::debug!(
                ?clock,
                rate,
                duration,
                "The clock moved; reopening everything"
            );
            spare.clear();
        }

        tracing::debug!(
            rate,
            cycle = duration,
            wanted = ?quantum,
            "The desk is running at"
        );

        let mut endpoints = Endpoints::new(rate, duration);

        let mut open: HashMap<(String, api::Direction), usize> = HashMap::new();

        if let Some((id, carried)) = render {
            let at = endpoints.add_output(id.clone(), carried, true);
            opened.insert((id.clone(), api::Direction::Output));
            open.insert((id, api::Direction::Output), at);
        }

        let played_into = bindings
            .iter()
            .filter(|b| b.direction == api::Direction::Output)
            .map(|b| b.endpoint.as_str())
            .collect::<HashSet<_>>();

        for binding in &bindings {
            if !opened.insert((binding.endpoint.clone(), binding.direction)) {
                continue;
            }

            let (id, flow, loopback) = resolve(&binding.endpoint, binding.direction);
            let key = (binding.endpoint.clone(), binding.direction);

            if loopback && played_into.contains(id) {
                tracing::warn!(
                    endpoint = %binding.endpoint,
                    "A strip is patched to the loopback of a device the desk plays into, \
                     which would feed the desk its own output; leaving it unpatched"
                );
                continue;
            }

            let ask = self.against.ask(&now, &binding.endpoint, wanted);

            let spared = spare.remove(&key);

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

            let ahead = match prepared.remove(&key) {
                Some(Prepared {
                    rate: opened_at,
                    period,
                    stream,
                }) if period == asked && opened_at == Rate::Require(rate) => Some(stream),
                _ => None,
            };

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

            let at = match binding.direction {
                api::Direction::Input => endpoints.add_input(binding.endpoint.clone(), carried),
                api::Direction::Output => {
                    endpoints.add_output(binding.endpoint.clone(), carried, false)
                }
            };

            open.insert((binding.endpoint.clone(), binding.direction), at);
        }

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
            tracing::warn!(
                "No strip is patched to an endpoint, so every cycle is silence. \
                 Open the Graph window and wire one up."
            );
        }

        self.publisher.set_running(self.client, endpoints.running());

        prepared.clear();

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
            period: own.or(desk),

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

        for frames in [48, 128, 144, 240, 480, 1024, 4096] {
            assert_eq!(clamp_cycle(frames), frames as usize);
        }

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
