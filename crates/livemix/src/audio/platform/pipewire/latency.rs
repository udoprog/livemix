//! The latency livemix hands back up the graph.
//!
//! PipeWire carries latency across a link on its own, but not across a node:
//! a node that takes the latency its output ports were told about has to add
//! its own and state the sum on the input ports that feed them (see PipeWire's
//! `doc/dox/internals/latency.dox`). A player reads what arrives at its stream
//! as the delay to the device, and holds its picture back by it.
//!
//! Every livemix port states the latency in its own direction and echoes what
//! the graph told it about the other. Every port carrying an input strip, on a
//! capture stream or a virtual sink, states the latency of the outputs its
//! signal reaches where those hand it back, which is where the desk's latency
//! compensation and each output's override are decided.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use api::PortId as ApiPortId;
use client::{ClientNodeId, Direction, PortId, Stream};
use pod::Id;
use protocol::{id, param};

use crate::SharedClient;
use crate::mixer::Processor;

use super::Bridge;
use super::format::PROCESS_LATENCY_QUANTUM;

const NS_PER_MS: i64 = 1_000_000;

/// One direction's latency as PipeWire states it: a range in each of the
/// three units it can be counted in, which a reader adds up.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Span {
    pub(super) min_quantum: f32,
    pub(super) max_quantum: f32,
    pub(super) min_rate: i32,
    pub(super) max_rate: i32,
    pub(super) min_ns: i64,
    pub(super) max_ns: i64,
}

impl Span {
    /// What livemix adds itself, and what a port states where nothing more is
    /// known.
    pub(super) const PROCESS: Span = Span {
        min_quantum: PROCESS_LATENCY_QUANTUM,
        max_quantum: PROCESS_LATENCY_QUANTUM,
        min_rate: 0,
        max_rate: 0,
        min_ns: 0,
        max_ns: 0,
    };

    fn from_param(latency: &param::Latency) -> Self {
        Self {
            min_quantum: latency.min_quantum,
            max_quantum: latency.max_quantum,
            min_rate: latency.min_rate,
            max_rate: latency.max_rate,
            min_ns: latency.min_ns,
            max_ns: latency.max_ns,
        }
    }

    pub(super) fn to_param(self, direction: Direction) -> param::Latency {
        param::Latency {
            direction: Id(spa_direction(direction)),
            min_quantum: self.min_quantum,
            max_quantum: self.max_quantum,
            min_rate: self.min_rate,
            max_rate: self.max_rate,
            min_ns: self.min_ns,
            max_ns: self.max_ns,
        }
    }

    pub(super) fn to_api(self) -> api::LatencySpan {
        api::LatencySpan {
            min_quantum: self.min_quantum,
            max_quantum: self.max_quantum,
            min_rate: self.min_rate,
            max_rate: self.max_rate,
            min_ns: self.min_ns,
            max_ns: self.max_ns,
        }
    }

    fn max_ms(self, rate: u32, quantum: usize) -> f32 {
        let frames = self.max_quantum as f64 * quantum as f64 + self.max_rate as f64;
        (frames * 1000.0 / rate.max(1) as f64 + self.max_ns as f64 / 1_000_000.0).max(0.0) as f32
    }

    fn resolved(self, rate: u32, quantum: usize) -> Self {
        let ns = |q: f32, frames: i32, ns: i64| {
            (((q as f64 * quantum as f64 + frames as f64) * 1_000_000_000.0 / rate.max(1) as f64)
                + ns as f64)
                .round() as i64
        };
        Self {
            min_ns: ns(self.min_quantum, self.min_rate, self.min_ns),
            max_ns: ns(self.max_quantum, self.max_rate, self.max_ns),
            ..Self::default()
        }
    }

    fn delayed(self, ms: f32) -> Self {
        let ns = (f64::from(ms) * 1_000_000.0).round() as i64;
        Self {
            min_ns: self.min_ns.saturating_add(ns),
            max_ns: self.max_ns.saturating_add(ns),
            ..self
        }
    }

    fn highest(self, enabled: bool) -> Self {
        if !enabled {
            return self;
        }
        Self {
            min_quantum: self.max_quantum,
            min_rate: self.max_rate,
            min_ns: self.max_ns,
            ..self
        }
    }

    /// Both ranges end to end.
    pub(super) fn after(self, other: Span) -> Span {
        Span {
            min_quantum: self.min_quantum + other.min_quantum,
            max_quantum: self.max_quantum + other.max_quantum,
            min_rate: self.min_rate.saturating_add(other.min_rate),
            max_rate: self.max_rate.saturating_add(other.max_rate),
            min_ns: self.min_ns.saturating_add(other.min_ns),
            max_ns: self.max_ns.saturating_add(other.max_ns),
        }
    }

    /// A fixed delay on top of this one.
    pub(super) fn delayed_ms(self, ms: u32) -> Span {
        let ns = i64::from(ms) * NS_PER_MS;

        Span {
            min_ns: self.min_ns.saturating_add(ns),
            max_ns: self.max_ns.saturating_add(ns),
            ..self
        }
    }

    /// The range covering every span, the way PipeWire merges the latencies of
    /// several links: the least of the minimums and the most of the maximums.
    pub(super) fn covering(spans: impl IntoIterator<Item = Span>) -> Option<Span> {
        spans.into_iter().reduce(|a, b| Span {
            min_quantum: a.min_quantum.min(b.min_quantum),
            max_quantum: a.max_quantum.max(b.max_quantum),
            min_rate: a.min_rate.min(b.min_rate),
            max_rate: a.max_rate.max(b.max_rate),
            min_ns: a.min_ns.min(b.min_ns),
            max_ns: a.max_ns.max(b.max_ns),
        })
    }
}

/// `enum spa_direction`, which is what the direction of a latency is counted
/// in.
fn spa_direction(direction: Direction) -> u32 {
    match direction {
        Direction::Input => 0,
        Direction::Output => 1,
    }
}

fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Input => Direction::Output,
        Direction::Output => Direction::Input,
    }
}

/// What one port currently holds of its latency: the span it states in its own
/// direction, and the one the graph told it about the other.
fn held(stream: &Stream, node: ClientNodeId, direction: Direction, port: PortId) -> Held {
    let mut held = Held::default();

    let Ok(port) = stream
        .node(node)
        .and_then(|node| node.ports.get(direction, port))
    else {
        return held;
    };

    for value in port.params.get(id::Param::LATENCY) {
        let Ok(latency) = value.value.as_ref().read::<param::Latency>() else {
            continue;
        };

        let span = Span::from_param(&latency);

        if latency.direction.0 == spa_direction(direction) {
            held.own = Some(span);
        } else {
            held.told = Some(span);
        }
    }

    held
}

#[derive(Default)]
struct Held {
    own: Option<Span>,
    told: Option<Span>,
}

/// What an output of the mixer hands back to the inputs that reach it, given
/// what its device ports were told and its own delay; `None` where it does not
/// hand anything back.
pub(super) fn output_span(report: bool, told: &[Option<Span>], delay_ms: u32) -> Option<Span> {
    if !report {
        return None;
    }

    // No linked device is not a zero-latency device. Including an unplugged
    // output would widen 200–200 ms to 0–200 ms; pw_stream_get_time_n uses
    // the midpoint, leaving a player compensating for only half the delay.
    let downstream = Span::covering(told.iter().flatten().copied())?;
    Some(downstream.delayed_ms(delay_ms))
}

/// What an input of the mixer states, given what the outputs it reaches hand
/// back.
pub(super) fn input_span(reached: impl IntoIterator<Item = Option<Span>>) -> Span {
    match Span::covering(reached.into_iter().flatten()) {
        Some(span) => span.after(Span::PROCESS),
        None => Span::PROCESS,
    }
}

/// What the graph told one output of the mixer, and what is asked of it.
pub(super) struct OutputFacts {
    pub(super) port: ApiPortId,
    pub(super) slot: usize,
    /// Whether it hands its latency back, once its override and the desk's
    /// switch have been settled.
    pub(super) report: bool,
    /// What each of its audio channels was told by what it is linked to.
    pub(super) told: Vec<Option<Span>>,
    pub(super) delay_ms: u32,
    pub(super) automatic_ms: f32,
    pub(super) automatic_available: bool,
}

/// Where one input of the mixer is heard.
pub(super) struct InputFacts {
    pub(super) port: ApiPortId,
    /// The mixer slots of every output it reaches.
    pub(super) reached: Vec<usize>,
}

/// **What every strip states**, worked out from what the graph told the
/// outputs and where the inputs are heard.
///
/// A strip nothing is handed back through states exactly what livemix stated
/// before it passed latency along at all, device node included, so switching
/// compensation off leaves the graph as it was.
pub(super) struct Plan {
    /// What each input of the mixer states.
    pub(super) stated: HashMap<ApiPortId, Span>,
    /// Every strip's latency, for the desk to show.
    pub(super) shown: Vec<api::PortLatency>,
}

impl Plan {
    pub(super) fn new(outputs: &[OutputFacts], inputs: &[InputFacts], highest: bool) -> Self {
        let mut handed_back = HashMap::new();
        let mut stated = HashMap::new();
        let mut shown = Vec::new();

        for output in outputs {
            if let Some(span) = output_span(output.report, &output.told, output.delay_ms) {
                handed_back.insert(
                    output.slot,
                    span.delayed(output.automatic_ms).highest(highest),
                );
            }

            shown.push(api::PortLatency {
                port_id: output.port,
                automatic_delay_ms: output.automatic_ms,
                automatic_delay_available: output.automatic_available,
                device: Span::covering(output.told.iter().flatten().copied()).map(Span::to_api),
                reported: output.report,
                stated: handed_back.get(&output.slot).copied().map(Span::to_api),
                devices: Vec::new(),
            });
        }

        for input in inputs {
            let reached = input
                .reached
                .iter()
                .filter_map(|slot| handed_back.get(slot).copied())
                .collect::<Vec<_>>();

            let span = input_span(reached.iter().copied().map(Some)).highest(highest);

            stated.insert(input.port, span);

            shown.push(api::PortLatency {
                port_id: input.port,
                automatic_delay_ms: 0.0,
                automatic_delay_available: false,
                device: None,
                reported: false,
                stated: Some(span.to_api()),
                devices: Vec::new(),
            });
        }

        shown.sort_by_key(|latency| latency.port_id.get());

        Self { stated, shown }
    }
}

/// The upper bound, in milliseconds, every automatic delay brings its output up
/// to: the slowest device any reporting output is linked to. An output linked
/// to nothing, a disconnected strip's included, sets none.
fn compensation_target(outputs: &[OutputFacts], rate: u32, quantum: usize) -> Option<f32> {
    Span::covering(
        outputs
            .iter()
            .filter(|output| output.report)
            .filter_map(|output| output_span(true, &output.told, 0)),
    )
    .map(|span| span.max_ms(rate, quantum))
}

/// Match device upper bounds, then let the manual delay add an independent
/// offset. Only the delay line's capacity limits their sum.
fn automatic_delay(enabled: bool, target: Option<f32>, device: Option<f32>, manual: u32) -> f32 {
    if !enabled {
        return 0.0;
    }
    target.zip(device).map_or(0.0, |(target, device)| {
        (target - device).clamp(0.0, api::MAX_OUTPUT_DELAY_MS as f32 - manual as f32)
    })
}

impl Bridge {
    /// State every livemix port's latency afresh, where anything it depends on
    /// may have moved: the routing, a setting, or what the graph told a port.
    pub(super) fn sync_latency(
        &mut self,
        mixer: &mut Processor,
        client: &SharedClient,
        main: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        if main.is_none() {
            return Ok(());
        }

        if !std::mem::take(&mut self.latency_dirty) {
            return Ok(());
        }

        let shared = client.shared();
        let compensate = shared.graph_config().compensates_latency();
        let config = shared.latency_config();
        let mut devices_by_port = HashMap::new();
        let mut outputs = Vec::new();
        let mut physical = HashMap::new();
        let mut inputs = Vec::new();

        for (&port, mapping) in &self.to_port {
            match mapping.direction {
                Direction::Output => {
                    let Some(out) = mixer.outputs.get(mapping.slot) else {
                        continue;
                    };

                    if out.retiring {
                        continue;
                    }

                    let audio = mapping.audio_channels.min(mapping.channels.len());
                    let mut told = Vec::new();
                    let mut all_spans = Vec::new();
                    let mut peer_nodes = HashSet::new();
                    let mut devices = BTreeMap::<String, (String, Vec<Span>)>::new();
                    for channel in 0..audio {
                        let owns = self
                            .channel_globals(port, channel, stream)
                            .collect::<Vec<_>>();
                        let peers = carrying_peers(
                            stream.graph_connections().map(|link| {
                                (
                                    link.id,
                                    link.output_port,
                                    link.input_port,
                                    link.asynchronous,
                                )
                            }),
                            &owns,
                            |link| self.carrying(link),
                        );
                        for (peer, asynchronous) in peers {
                            stream.watch_port_latency(peer)?;
                            let Some(peer) = stream.graph_port(peer) else {
                                continue;
                            };
                            let Some(node) = stream.graph_node(peer.node) else {
                                continue;
                            };
                            peer_nodes.insert(node.id);
                            let name = node
                                .name()
                                .or_else(|| node.object_path())
                                .map(str::to_owned)
                                .unwrap_or_else(|| format!("node:{}", node.id.get()));
                            let description = node.description().unwrap_or(&name).to_owned();
                            let entry = devices
                                .entry(name.clone())
                                .or_insert_with(|| (description, Vec::new()));
                            let span = peer.latency.as_ref().map(Span::from_param);
                            entry.1.extend(span);
                            let quantum = f32::from(asynchronous);
                            let link_delay = Span {
                                min_quantum: quantum,
                                max_quantum: quantum,
                                ..Span::default()
                            };
                            all_spans.push(span.map(|span| span.after(link_delay)));
                            if config.counts(&name) {
                                told.push(Some(span.unwrap_or_default().after(link_delay)));
                            }
                        }
                    }
                    let dedicated = peer_nodes.len() == 1
                        && !all_spans.is_empty()
                        && all_spans.iter().all(Option::is_some);
                    physical.insert(
                        port,
                        dedicated
                            .then(|| {
                                Span::covering(
                                    all_spans.into_iter().flatten().map(|span| {
                                        span.resolved(mixer.graph_rate, mixer.duration)
                                    }),
                                )
                            })
                            .flatten(),
                    );
                    devices_by_port.insert(
                        port,
                        devices
                            .into_iter()
                            .map(|(name, (description, spans))| api::LatencyDevice {
                                name,
                                description,
                                latency: Span::covering(spans).map(Span::to_api),
                            })
                            .collect::<Vec<_>>(),
                    );

                    outputs.push(OutputFacts {
                        port,
                        slot: mapping.slot,
                        report: out.report_latency.unwrap_or(compensate),
                        told,
                        delay_ms: out.delay.ms(),
                        automatic_ms: 0.0,
                        automatic_available: dedicated,
                    });
                }
                Direction::Input => {
                    let mut reached = Vec::new();
                    mixer.reached_outputs(mapping.slot, &mut reached);
                    inputs.push(InputFacts { port, reached });
                }
            }
        }

        // Convert mixed quantum/frame/ns units before choosing a maximum;
        // taking the maximum of each component could invent a longer path.
        if config.highest {
            for output in &mut outputs {
                for span in output.told.iter_mut().flatten() {
                    *span = span.resolved(mixer.graph_rate, mixer.duration);
                }
            }
        }
        let target = compensation_target(&outputs, mixer.graph_rate, mixer.duration);
        for output in &mut outputs {
            let Some(out) = mixer.outputs.get_mut(output.slot) else {
                continue;
            };
            let device = physical.get(&output.port).copied().flatten();
            let delay = automatic_delay(
                compensate && config.highest && out.auto_output_delay,
                target,
                device.map(|span| span.max_ms(mixer.graph_rate, mixer.duration)),
                output.delay_ms,
            );
            out.delay.set_automatic(delay, out.audio_channels());
            output.automatic_ms = out.delay.automatic_ms();
        }
        let mut plan = Plan::new(&outputs, &inputs, config.highest);
        for port in &mut plan.shown {
            port.devices = devices_by_port.remove(&port.port_id).unwrap_or_default();
        }
        let mut wanted = HashMap::<(ClientNodeId, PortId), Span>::new();

        for (port, mapping) in &self.to_port {
            let Some(&span) = plan.stated.get(port) else {
                continue;
            };

            for channel in 0..mapping.channels.len() {
                let Some(index) = mapping.index(channel) else {
                    continue;
                };

                for &endpoint in self.endpoints.of(mapping.direction, index) {
                    wanted.insert(endpoint, span);
                }
            }
        }

        let nodes = self.own_nodes().collect::<Vec<_>>();

        for node in nodes {
            restate(stream, node, &wanted)?;
        }

        client.shared().set_port_latency(plan.shown);
        Ok(())
    }
}

/// The input ports `owns` plays to over links that carry data, and whether
/// each of those links is async. A link standing without a format (stuck in
/// init after its peer failed, say) carries nothing, so its peer's latency
/// says nothing about what livemix is heard through.
/// Each connection is `(link, output port, input port, async)`.
fn carrying_peers(
    connections: impl IntoIterator<Item = (client::GlobalId, client::GlobalId, client::GlobalId, bool)>,
    owns: &[client::GlobalId],
    carrying: impl Fn(client::GlobalId) -> bool,
) -> Vec<(client::GlobalId, bool)> {
    connections
        .into_iter()
        .filter(|&(link, output, _, _)| owns.contains(&output) && carrying(link))
        .map(|(_, _, input, asynchronous)| (input, asynchronous))
        .collect()
}

/// Restate the latency of every port on one node that does not already say
/// what is wanted of it, echoing what the graph told each one.
fn restate(
    stream: &mut Stream,
    node: ClientNodeId,
    wanted: &HashMap<(ClientNodeId, PortId), Span>,
) -> Result<()> {
    let Ok(client_node) = stream.node(node) else {
        return Ok(());
    };

    let ports = client_node
        .ports
        .input_ports()
        .map(|port| (Direction::Input, port.id))
        .chain(
            client_node
                .ports
                .output_ports()
                .map(|port| (Direction::Output, port.id)),
        )
        .collect::<Vec<_>>();

    let mut changed = false;

    for (direction, port) in ports {
        let own = match direction {
            Direction::Input => wanted.get(&(node, port)).copied(),
            Direction::Output => None,
        }
        .unwrap_or(Span::PROCESS);

        let held = held(stream, node, direction, port);

        if held.own == Some(own) {
            continue;
        }

        let mut first = pod::array();
        let mut second = pod::array();
        let own = first.clear_mut().embed(own.to_param(direction))?;
        let told = held
            .told
            .map(|told| second.clear_mut().embed(told.to_param(opposite(direction))))
            .transpose()?;

        let values = Some(own).into_iter().chain(told).collect::<Vec<_>>();
        let port = stream.node_mut(node)?.ports.get_mut(direction, port)?;
        port.params.set(id::Param::LATENCY, values)?;
        changed = true;
    }

    if changed {
        stream.node_updated(node);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use api::PortId as ApiPortId;

    use super::{InputFacts, OutputFacts, Plan, Span, input_span, output_span};

    fn ms(ms: i64) -> Span {
        Span {
            min_ns: ms * 1_000_000,
            max_ns: ms * 1_000_000,
            ..Span::default()
        }
    }

    #[test]
    fn automatic_delay_matches_upper_bounds_without_feedback() {
        let device = Span {
            min_ns: 10_000_000,
            max_ns: 20_000_000,
            ..Span::default()
        };
        let extra = super::automatic_delay(true, Some(200.0), Some(device.max_ms(48000, 128)), 0);
        assert_eq!(extra, 180.0);
        assert_eq!(
            device.delayed(extra),
            Span {
                min_ns: 190_000_000,
                max_ns: 200_000_000,
                ..Span::default()
            }
        );
        assert_eq!(
            super::automatic_delay(true, Some(200.0), Some(20.0), 50),
            180.0
        );
        assert_eq!(
            super::automatic_delay(true, Some(200.0), Some(20.0), 190),
            180.0
        );
        assert_eq!(
            super::automatic_delay(false, Some(200.0), Some(20.0), 0),
            0.0
        );
        assert_eq!(super::automatic_delay(true, Some(200.0), None, 0), 0.0);
        assert_eq!(super::automatic_delay(true, None, Some(20.0), 0), 0.0);
        assert_eq!(
            super::automatic_delay(true, Some(5000.0), Some(20.0), 150),
            1850.0
        );
    }

    #[test]
    fn mixed_units_do_not_invent_a_higher_latency() {
        let slow = ms(200);
        let buffered = Span {
            max_quantum: 1.0,
            min_quantum: 1.0,
            ..ms(190)
        };
        let range =
            Span::covering([slow.resolved(48000, 128), buffered.resolved(48000, 128)]).unwrap();
        assert_eq!(range.max_ns, 200_000_000);
        assert_eq!(buffered.max_ms(48000, 480), 200.0);
    }

    /// A Bluetooth sink states its delay in nanoseconds, and an input routed
    /// to it states that delay on top of what livemix itself adds.
    #[test]
    fn an_input_states_the_latency_of_the_device_it_reaches() {
        let speaker = output_span(true, &[Some(ms(200)), Some(ms(200))], 0);
        let span = input_span([speaker]);

        assert_eq!(span, ms(200).after(Span::PROCESS));
    }

    /// Switched off, an output hands nothing back and the input is left
    /// stating only what livemix adds.
    #[test]
    fn an_output_that_does_not_report_hands_nothing_back() {
        let speaker = output_span(false, &[Some(ms(200))], 0);

        assert_eq!(speaker, None);
        assert_eq!(input_span([speaker]), Span::PROCESS);
    }

    /// A delay set on the output is latency like any other.
    #[test]
    fn an_output_delay_is_part_of_what_is_handed_back() {
        let speaker = output_span(true, &[Some(ms(200))], 50);

        assert_eq!(speaker, Some(ms(250)));
    }

    /// An output with no downstream connection must not lower the minimum of another
    /// output's latency, even if a delay is configured on it.
    #[test]
    fn an_unlinked_output_does_not_dilute_a_connected_device() {
        let speaker = output_span(true, &[Some(ms(200))], 0);
        for delay in [0, 30] {
            let unplugged = output_span(true, &[None, None], delay);
            assert_eq!(unplugged, None);
            assert_eq!(
                input_span([speaker, unplugged]),
                ms(200).after(Span::PROCESS)
            );
        }
        // A linked device explicitly reporting zero is still a real path.
        assert_eq!(output_span(true, &[Some(ms(0))], 30), Some(ms(30)));
    }

    #[test]
    fn highest_latency_follows_only_the_outputs_each_input_reaches() {
        let outputs = [5, 200]
            .into_iter()
            .enumerate()
            .map(|(slot, latency)| OutputFacts {
                port: ApiPortId::new(slot as u64 + 1),
                slot,
                report: true,
                told: vec![Some(ms(latency))],
                delay_ms: 0,
                automatic_ms: 0.0,
                automatic_available: true,
            })
            .collect::<Vec<_>>();
        let inputs = [
            InputFacts {
                port: ApiPortId::new(3),
                reached: vec![0, 1],
            },
            InputFacts {
                port: ApiPortId::new(4),
                reached: vec![0],
            },
        ];
        let range = Plan::new(&outputs, &inputs, false);
        assert_eq!(range.stated[&ApiPortId::new(3)].min_ns, 5_000_000);
        assert_eq!(range.stated[&ApiPortId::new(3)].max_ns, 200_000_000);
        let highest = Plan::new(&outputs, &inputs, true);
        assert_eq!(
            highest.stated[&ApiPortId::new(3)],
            ms(200).after(Span::PROCESS)
        );
        assert_eq!(
            highest.stated[&ApiPortId::new(4)],
            ms(5).after(Span::PROCESS)
        );
    }

    /// **Disconnecting the slowest output releases the compensation it
    /// imposed.** Its links are taken down, so it is told nothing, and the
    /// other output's automatic delay and the input heard at both fall back to
    /// the faster device; connecting it again brings both back.
    #[test]
    fn disconnecting_the_slowest_output_releases_its_compensation() {
        let facts = |slow: Option<Span>| {
            [(1, Some(ms(5))), (2, slow)]
                .into_iter()
                .enumerate()
                .map(|(slot, (port, told))| OutputFacts {
                    port: ApiPortId::new(port),
                    slot,
                    report: true,
                    told: told.into_iter().map(Some).collect(),
                    delay_ms: 0,
                    automatic_ms: 0.0,
                    automatic_available: true,
                })
                .collect::<Vec<_>>()
        };
        let inputs = [InputFacts {
            port: ApiPortId::new(3),
            reached: vec![0, 1],
        }];
        let fast_delay = |outputs: &[OutputFacts]| {
            super::automatic_delay(
                true,
                super::compensation_target(outputs, 48000, 128),
                Some(5.0),
                0,
            )
        };

        for (slow, delay, stated) in [
            (Some(ms(200)), 195.0, ms(200)),
            (None, 0.0, ms(5)),
            (Some(ms(200)), 195.0, ms(200)),
        ] {
            let outputs = facts(slow);
            assert_eq!(fast_delay(&outputs), delay);
            assert_eq!(
                Plan::new(&outputs, &inputs, true).stated[&ApiPortId::new(3)],
                stated.after(Span::PROCESS)
            );
        }
    }

    /// Two outputs fed a Bluetooth speaker's latency and nothing, and two
    /// inputs, one heard at the speaker and one heard nowhere.
    fn desk(report: bool) -> Plan {
        let speaker = Some(ms(200));

        Plan::new(
            &[
                OutputFacts {
                    port: ApiPortId::new(1),
                    slot: 0,
                    report,
                    told: vec![speaker, speaker],
                    delay_ms: 30,
                    automatic_ms: 0.0,
                    automatic_available: true,
                },
                OutputFacts {
                    port: ApiPortId::new(2),
                    slot: 1,
                    report,
                    told: vec![Some(ms(0))],
                    delay_ms: 0,
                    automatic_ms: 0.0,
                    automatic_available: true,
                },
            ],
            &[
                InputFacts {
                    port: ApiPortId::new(3),
                    reached: vec![0],
                },
                InputFacts {
                    port: ApiPortId::new(4),
                    reached: Vec::new(),
                },
            ],
            false,
        )
    }

    /// **Switched off, the desk states what it stated before it passed any
    /// latency along**: its own processing on every input, whatever the graph
    /// tells its outputs.
    #[test]
    fn compensation_off_states_what_the_desk_always_stated() {
        let plan = desk(false);

        for input in [3, 4] {
            assert_eq!(plan.stated[&ApiPortId::new(input)], Span::PROCESS);
        }
    }

    /// Switched on, an input heard at the speaker states it, on every port
    /// that carries it, its virtual device's included; an input heard nowhere
    /// is left as it was.
    #[test]
    fn compensation_on_hands_the_speaker_back() {
        let plan = desk(true);

        assert_eq!(
            plan.stated[&ApiPortId::new(3)],
            ms(230).after(Span::PROCESS)
        );
        assert_eq!(plan.stated[&ApiPortId::new(4)], Span::PROCESS);
    }

    /// **livemix adds no quantum of its own**: its output side delivers the
    /// cycle's own mix, so a path through it is as long as its devices.
    #[test]
    fn the_desk_adds_no_quantum() {
        assert_eq!(Span::PROCESS, Span::default());
    }

    /// Reaching two devices, an input states the range between them, which is
    /// how PipeWire itself merges two links.
    #[test]
    fn an_input_reaching_two_devices_states_the_range_between_them() {
        let headphones = output_span(true, &[Some(ms(5))], 0);
        let speaker = output_span(true, &[Some(ms(200))], 0);
        let muted = output_span(false, &[Some(ms(900))], 0);

        let span = input_span([headphones, speaker, muted]);

        assert_eq!(span.min_ns, ms(5).min_ns);
        assert_eq!(span.max_ns, ms(200).max_ns);
        assert_eq!(span.min_quantum, Span::PROCESS.min_quantum);
    }

    /// **A link that carries nothing hands no latency back.** One of ours
    /// left in init after its peer failed, or broken, is not followed to its
    /// peer; once it carries it is, and somebody else's link always is.
    #[test]
    fn a_link_that_carries_nothing_is_not_followed() {
        use client::{GlobalId, GraphLinkObjectId, LinkState};

        use super::super::graph::LiveLink;

        let mut bridge = super::super::Bridge::new(std::sync::Arc::default(), None);
        let rule = api::GraphLinkId::new(1);
        let object = GraphLinkObjectId::new(1);
        let own = GlobalId::new(41);

        bridge.graph.created.entry(rule).or_default().insert(
            (0, GlobalId::new(11)),
            LiveLink {
                object,
                global: Some(GlobalId::new(70)),
                own,
                peer: GlobalId::new(10),
                state: None,
                since: None,
                broken: false,
            },
        );
        bridge
            .graph
            .by_object
            .insert(object, (rule, (0, GlobalId::new(11))));

        let link =
            |id: u32, input_port: u32| (GlobalId::new(id), own, GlobalId::new(input_port), false);

        let links = [link(70, 11), link(71, 12)];
        let peers = |bridge: &super::super::Bridge| {
            super::carrying_peers(links, &[own], |id| bridge.carrying(id))
                .into_iter()
                .map(|(port, _)| port.get())
                .collect::<Vec<_>>()
        };

        bridge.latency_dirty = false;
        bridge.note_graph_link_state(object, LinkState::Init);
        assert!(bridge.latency_dirty, "a state change restates latency");
        assert_eq!(
            peers(&bridge),
            [12],
            "ours sits in init; the other is foreign"
        );

        bridge.note_graph_link_state(object, LinkState::Active);
        assert_eq!(peers(&bridge), [11, 12]);

        bridge.note_peer_node_state(GlobalId::new(10), client::NodeState::Error);
        assert_eq!(peers(&bridge), [12], "its peer failed");
    }
}
